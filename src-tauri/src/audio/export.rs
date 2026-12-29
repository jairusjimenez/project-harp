//! Offline deterministic stereo mixdown renderer + FFmpeg sidecar MP3 encoder.
//! Renders all active MIDI notes (`rustysynth` SoundFont or built-in fallback synth)
//! and `.wav` audio clips through per-track FX chains, Volume, Pan, Mute/Solo, and Master Volume.

use crate::audio::{
    automation::{sanitize_automation_points, AutomationLane, BusAutomationProcessor},
    beats_per_frame, clamp_bpm,
    clips::{
        clip_duration_beats, effective_tempo_rate, load_wav_mono, prepare_stretched_clip,
        resolve_stretch_params, AudioClipPlayer, ScheduledAudioClip, ScheduledAudioClipInput,
    },
    fx::{ConcertHallBus, FxParams, TrackFxChain, MAX_FX_BUSES},
    master::MasterBusChain,
    mixer::{pan_gains, sidechain_gain_from_env, SidechainEnvelopeFollower},
    sequencer::{
        MidiFadePlayer, ScheduledControlEvent, ScheduledMidiFadeRegion, ScheduledNote,
        TimelineSequencer,
    },
    sfz::SfzRegistry,
    soundfont::{SoundFontBank, SynthBackend},
    stretch_cache::{StretchCache, StretchKey},
    AudioEngine,
};
use rustysynth::SoundFont;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter};

pub const EXPORT_SAMPLE_RATE: u32 = 48_000;
const EXPORT_CHUNK_FRAMES: usize = 64;
const EXPORT_TAIL_SECS: f64 = 3.2;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MixdownTrack {
    pub bus: u8,
    pub volume: f32, // 0..100
    pub pan: f32,    // -100..100
    pub muted: bool,
    pub solo: bool,
    pub fx: FxParams,
    #[serde(default)]
    pub sfz_instrument_id: Option<String>,
    #[serde(default)]
    pub sidechain_duck: f32,
    #[serde(default)]
    pub hall_send: f32,
    pub notes: Vec<ScheduledNote>,
    #[serde(default)]
    pub control_events: Vec<ScheduledControlEvent>,
    #[serde(default)]
    pub midi_fade_regions: Vec<ScheduledMidiFadeRegion>,
    #[serde(default)]
    pub automation_lanes: Vec<AutomationLane>,
    pub audio_clips: Vec<ScheduledAudioClipInput>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MixdownRequest {
    pub bpm: f32,
    pub master_volume: f32, // 0..100
    pub bitrate_kbps: Option<u32>,
    pub tracks: Vec<MixdownTrack>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportProgressEvent {
    pub stage: String, // "rendering" | "encoding" | "done" | "error"
    pub percent: u8,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportResult {
    pub output_path: String,
    pub duration_secs: f64,
    pub size_bytes: u64,
    pub format: String,
}

#[derive(Clone, Copy)]
struct OfflineBusMix {
    left_gain: f32,
    right_gain: f32,
    audible: bool,
}

fn emit_progress(app: Option<&AppHandle>, stage: &str, percent: u8, message: impl Into<String>) {
    if let Some(handle) = app {
        let _ = handle.emit(
            "export-mp3-progress",
            ExportProgressEvent {
                stage: stage.to_string(),
                percent: percent.min(100),
                message: message.into(),
            },
        );
    }
}

/// Computes the total song length in beats from all audible notes & clips (minimum 4 beats).
fn compute_song_end_beat(tracks: &[MixdownTrack], bpm: f32, any_solo: bool) -> f64 {
    let mut max_beat = 0.0f64;

    for t in tracks {
        if t.muted || (any_solo && !t.solo) {
            continue;
        }
        for n in &t.notes {
            let end = n.start_beat + n.duration_beats.max(0.05);
            if end > max_beat {
                max_beat = end;
            }
        }
        for c in &t.audio_clips {
            let dur_beats = clip_duration_beats(
                c.effective_total_secs(),
                c.original_bpm,
                c.sync_to_bpm,
                bpm,
            );
            let end = c.start_beat + dur_beats;
            if end > max_beat {
                max_beat = end;
            }
        }
    }

    if max_beat <= 0.0 {
        4.0
    } else {
        // Round up slightly so the final bar/beat never cuts abruptly before the FX tail.
        max_beat.max(4.0)
    }
}

/// Renders the complete multi-track mixdown deterministically to a 16-bit stereo PCM `.wav` file.
#[cfg(test)]
pub fn render_mixdown_to_wav(
    request: &MixdownRequest,
    soundfont: Option<Arc<SoundFont>>,
    output_wav: &Path,
    sample_rate: u32,
    on_progress: impl FnMut(u8),
) -> Result<f64, String> {
    render_mixdown_to_wav_with_cache(
        request,
        soundfont,
        None,
        output_wav,
        sample_rate,
        on_progress,
    )
}

/// Renders the complete multi-track mixdown using an optional 2-tier `StretchCache`
/// so already-stretched stems are reused without re-running `timestretch`.
#[cfg(test)]
pub fn render_mixdown_to_wav_with_cache(
    request: &MixdownRequest,
    soundfont: Option<Arc<SoundFont>>,
    stretch_cache: Option<Arc<StretchCache>>,
    output_wav: &Path,
    sample_rate: u32,
    on_progress: impl FnMut(u8),
) -> Result<f64, String> {
    render_mixdown_to_wav_with_sfz(
        request,
        soundfont,
        None,
        stretch_cache,
        output_wav,
        sample_rate,
        on_progress,
    )
}

pub fn render_mixdown_to_wav_with_sfz(
    request: &MixdownRequest,
    soundfont: Option<Arc<SoundFont>>,
    sfz_registry: Option<Arc<SfzRegistry>>,
    stretch_cache: Option<Arc<StretchCache>>,
    output_wav: &Path,
    sample_rate: u32,
    mut on_progress: impl FnMut(u8),
) -> Result<f64, String> {
    let bpm = clamp_bpm(request.bpm);
    let sr = sample_rate.clamp(16_000, 96_000);
    let sr_f32 = sr as f32;
    let any_solo = request.tracks.iter().any(|t| t.solo);
    let master_vol = (request.master_volume / 100.0).clamp(0.0, 1.25);

    let song_end_beat = compute_song_end_beat(&request.tracks, bpm, any_solo);
    let song_secs = song_end_beat * 60.0 / (bpm as f64);
    let total_secs = song_secs + EXPORT_TAIL_SECS;
    let total_frames = ((total_secs * (sr as f64)).ceil() as usize).max(sr as usize);

    // Prepare bus mix gains & per-bus FX chains
    let mut bus_mix = [OfflineBusMix {
        left_gain: 0.0,
        right_gain: 0.0,
        audible: false,
    }; MAX_FX_BUSES];
    let mut bus_sidechain_duck = [0.0f32; MAX_FX_BUSES];
    let mut bus_hall_send = [0.0f32; MAX_FX_BUSES];
    let mut bus_sfz_ids: [Option<String>; MAX_FX_BUSES] = std::array::from_fn(|_| None);

    let mut fx_chains: Vec<TrackFxChain> = (0..MAX_FX_BUSES).map(|_| TrackFxChain::new()).collect();
    let mut bus_automation: [BusAutomationProcessor; MAX_FX_BUSES] =
        std::array::from_fn(|_| BusAutomationProcessor::new());
    let mut all_notes: Vec<ScheduledNote> = Vec::new();
    let mut all_controls: Vec<ScheduledControlEvent> = Vec::new();
    let mut all_midi_fades: Vec<ScheduledMidiFadeRegion> = Vec::new();
    let mut all_clips: Vec<ScheduledAudioClip> = Vec::new();

    for track in &request.tracks {
        let bus = (track.bus as usize) % MAX_FX_BUSES;
        let audible = !track.muted && (!any_solo || track.solo);
        let vol = (track.volume / 100.0).clamp(0.0, 1.25);
        let pan = (track.pan / 100.0).clamp(-1.0, 1.0);
        let (pl, pr) = pan_gains(pan);

        bus_mix[bus] = OfflineBusMix {
            left_gain: if audible { vol * pl } else { 0.0 },
            right_gain: if audible { vol * pr } else { 0.0 },
            audible,
        };
        bus_sidechain_duck[bus] = if track.sidechain_duck.is_finite() {
            track.sidechain_duck.clamp(0.0, 1.0)
        } else {
            0.0
        };
        bus_hall_send[bus] = if track.hall_send.is_finite() {
            track.hall_send.clamp(0.0, 1.0)
        } else {
            0.0
        };
        bus_sfz_ids[bus] = track.sfz_instrument_id.clone();
        fx_chains[bus].set_params(&track.fx, sr_f32);
        for lane in &track.automation_lanes {
            let cleaned = sanitize_automation_points(lane.target, lane.points.clone());
            bus_automation[bus].set_lane(lane.target, Arc::new(cleaned));
        }

        if audible {
            for note in &track.notes {
                all_notes.push(note.clone());
            }
            for ctrl in &track.control_events {
                all_controls.push(*ctrl);
            }
            for fade in &track.midi_fade_regions {
                all_midi_fades.push(*fade);
            }
            for clip_in in &track.audio_clips {
                let raw_tempo =
                    effective_tempo_rate(clip_in.original_bpm, clip_in.sync_to_bpm, bpm);
                let (_, _, needs_dsp) =
                    resolve_stretch_params(raw_tempo, clip_in.pitch_semitones);
                let cache_key = StretchKey::from_source_path(
                    Path::new(&clip_in.file_path),
                    raw_tempo,
                    clip_in.pitch_semitones,
                );

                // Fast path: reuse RAM/disk StretchCache if available
                if needs_dsp {
                    if let Some(ref cache) = stretch_cache {
                        if let Some(hit) = cache.get_ram(&cache_key) {
                            all_clips.push(ScheduledAudioClip {
                                samples: hit.samples,
                                sample_rate: hit.sample_rate,
                                start_beat: clip_in.start_beat,
                                trim_start_secs: clip_in.trim_start_secs / hit.applied_tempo,
                                duration_secs: clip_in.effective_total_secs() / hit.applied_tempo,
                                loop_unit_secs: clip_in.duration_secs / hit.applied_tempo,
                                loop_phase_offset_secs: clip_in.loop_phase_offset_secs
                                    / hit.applied_tempo,
                                fade_in_secs: clip_in.fade_in_secs / hit.applied_tempo,
                                fade_out_secs: clip_in.fade_out_secs / hit.applied_tempo,
                                gain: clip_in.gain,
                                track_bus: bus as u8,
                            });
                            continue;
                        }
                    }
                }

                let (samples, clip_sr) = load_wav_mono(Path::new(&clip_in.file_path)).map_err(|err| {
                    format!(
                        "Could not read audio clip '{}' for export: {err}",
                        clip_in.file_path
                    )
                })?;
                let raw_arc = Arc::new(samples);
                if needs_dsp {
                    if let Some(ref cache) = stretch_cache {
                        if let Ok(entry) = cache.get_or_render(
                            &cache_key,
                            &raw_arc,
                            clip_sr,
                            raw_tempo,
                            clip_in.pitch_semitones,
                        ) {
                            all_clips.push(ScheduledAudioClip {
                                samples: entry.samples,
                                sample_rate: entry.sample_rate,
                                start_beat: clip_in.start_beat,
                                trim_start_secs: clip_in.trim_start_secs / entry.applied_tempo,
                                duration_secs: clip_in.effective_total_secs() / entry.applied_tempo,
                                loop_unit_secs: clip_in.duration_secs / entry.applied_tempo,
                                loop_phase_offset_secs: clip_in.loop_phase_offset_secs
                                    / entry.applied_tempo,
                                fade_in_secs: clip_in.fade_in_secs / entry.applied_tempo,
                                fade_out_secs: clip_in.fade_out_secs / entry.applied_tempo,
                                gain: clip_in.gain,
                                track_bus: bus as u8,
                            });
                            continue;
                        }
                    }
                }

                let stretched = prepare_stretched_clip(
                    &raw_arc,
                    clip_sr,
                    clip_in.trim_start_secs,
                    clip_in.duration_secs,
                    clip_in.original_bpm,
                    clip_in.sync_to_bpm,
                    clip_in.pitch_semitones,
                    bpm,
                );
                let applied = stretched.tempo_rate.max(1e-6);
                all_clips.push(ScheduledAudioClip {
                    samples: stretched.samples,
                    sample_rate: stretched.sample_rate,
                    start_beat: clip_in.start_beat,
                    trim_start_secs: stretched.playback_trim_start_secs,
                    duration_secs: clip_in.effective_total_secs() / applied,
                    loop_unit_secs: stretched.playback_duration_secs,
                    loop_phase_offset_secs: clip_in.loop_phase_offset_secs / applied,
                    fade_in_secs: clip_in.fade_in_secs / applied,
                    fade_out_secs: clip_in.fade_out_secs / applied,
                    gain: clip_in.gain,
                    track_bus: bus as u8,
                });
            }
        }
    }

    let mut backend = match soundfont {
        Some(sf) => match SoundFontBank::new(&sf, sr) {
            Ok(bank) => SynthBackend::from_bank(Box::new(bank)),
            Err(_) => SynthBackend::fallback(),
        },
        None => SynthBackend::fallback(),
    };
    for (bus, chain) in fx_chains.iter().enumerate().take(MAX_FX_BUSES) {
        backend.set_bus_fx_has_reverb(
            bus,
            chain.config().has_reverb() || bus_hall_send[bus] > 0.05,
        );
        if let (Some(reg), Some(sfz_id)) = (&sfz_registry, &bus_sfz_ids[bus]) {
            if let Some(inst) = reg.get_cached(sfz_id) {
                let _ = backend.set_bus_sfz(bus, Some(inst));
            }
        }
    }

    let mut sequencer = TimelineSequencer::new();
    crate::audio::sequencer::sort_scheduled_notes(&mut all_notes);
    sequencer.replace_notes(all_notes);
    crate::audio::sequencer::sort_scheduled_controls(&mut all_controls);
    sequencer.replace_controls(all_controls);

    let mut midi_fades = MidiFadePlayer::new();
    midi_fades.replace_regions(all_midi_fades);

    let mut clip_player = AudioClipPlayer::new();
    clip_player.replace_clips(all_clips);

    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: sr,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(output_wav, spec)
        .map_err(|e| format!("Failed to create temporary mixdown WAV: {e}"))?;

    let step_beat = beats_per_frame(bpm, sr as f64);
    let mut concert_hall = ConcertHallBus::new();
    let mut master_chain = MasterBusChain::new(sr_f32);
    let mut sidechain_follower = SidechainEnvelopeFollower::new();
    let mut local_beat = 0.0f64;
    let mut frame_offset = 0usize;
    let mut left_chunk = [0.0f32; EXPORT_CHUNK_FRAMES];
    let mut right_chunk = [0.0f32; EXPORT_CHUNK_FRAMES];
    let mut bus_left = [0.0f32; EXPORT_CHUNK_FRAMES];
    let mut bus_right = [0.0f32; EXPORT_CHUNK_FRAMES];
    let mut kick_left = [0.0f32; EXPORT_CHUNK_FRAMES];
    let mut kick_right = [0.0f32; EXPORT_CHUNK_FRAMES];
    let mut hall_left = [0.0f32; EXPORT_CHUNK_FRAMES];
    let mut hall_right = [0.0f32; EXPORT_CHUNK_FRAMES];
    let mut last_pct = 0u8;

    while frame_offset < total_frames {
        let chunk = (total_frames - frame_offset).min(EXPORT_CHUNK_FRAMES);
        let chunk_start_beat = local_beat;
        let chunk_end_beat = chunk_start_beat + step_beat * (chunk as f64);

        sequencer.process_window(
            chunk_start_beat,
            chunk_end_beat,
            frame_offset == 0,
            sr_f32,
            &mut backend,
        );

        left_chunk[..chunk].fill(0.0);
        right_chunk[..chunk].fill(0.0);
        kick_left[..chunk].fill(0.0);
        kick_right[..chunk].fill(0.0);
        hall_left[..chunk].fill(0.0);
        hall_right[..chunk].fill(0.0);

        for pass in 0..2 {
            let kick_env = if pass == 1 {
                sidechain_follower.process_kick_chunk(
                    &kick_left[..chunk],
                    &kick_right[..chunk],
                    sr_f32,
                )
            } else {
                0.0
            };
            for bus in 0..MAX_FX_BUSES {
                if !bus_mix[bus].audible {
                    continue;
                }
                let is_drum = backend.bus_is_drum(bus);
                if (pass == 0 && !is_drum) || (pass == 1 && is_drum) {
                    continue;
                }
                bus_left[..chunk].fill(0.0);
                bus_right[..chunk].fill(0.0);

                let synth_active = backend.render_bus_stereo(
                    bus,
                    &mut bus_left[..chunk],
                    &mut bus_right[..chunk],
                    sr_f32,
                );
                if synth_active {
                    midi_fades.apply_bus_chunk(
                        bus as u8,
                        chunk_start_beat,
                        step_beat,
                        &mut bus_left[..chunk],
                        &mut bus_right[..chunk],
                    );
                }
                let clip_active = clip_player.render_bus_chunk(
                    bus as u8,
                    chunk_start_beat,
                    bpm,
                    sr_f32,
                    &mut bus_left[..chunk],
                    &mut bus_right[..chunk],
                );

                if synth_active || clip_active || fx_chains[bus].config().has_tail() {
                    fx_chains[bus].process_block(
                        &mut bus_left[..chunk],
                        &mut bus_right[..chunk],
                        sr_f32,
                        bpm,
                    );
                    bus_automation[bus].process_block(
                        true,
                        chunk_start_beat,
                        step_beat,
                        None,
                        sr_f32,
                        &mut bus_left[..chunk],
                        &mut bus_right[..chunk],
                    );
                    if pass == 0 {
                        for i in 0..chunk {
                            kick_left[i] += bus_left[i];
                            kick_right[i] += bus_right[i];
                        }
                    }
                    let duck = if pass == 1 {
                        sidechain_gain_from_env(kick_env, bus_sidechain_duck[bus])
                    } else {
                        1.0
                    };
                    let gl = bus_mix[bus].left_gain * duck;
                    let gr = bus_mix[bus].right_gain * duck;
                    let hs = bus_hall_send[bus];
                    for i in 0..chunk {
                        let out_l = bus_left[i] * gl;
                        let out_r = bus_right[i] * gr;
                        left_chunk[i] += out_l;
                        right_chunk[i] += out_r;
                        if hs > 0.001 {
                            hall_left[i] += out_l * hs;
                            hall_right[i] += out_r * hs;
                        }
                    }
                } else if bus_automation[bus].has_active_lanes() {
                    bus_automation[bus].process_block(
                        true,
                        chunk_start_beat,
                        step_beat,
                        None,
                        sr_f32,
                        &mut bus_left[..chunk],
                        &mut bus_right[..chunk],
                    );
                }
            }
        }

        concert_hall.process_block(&mut hall_left[..chunk], &mut hall_right[..chunk], sr_f32);
        for i in 0..chunk {
            left_chunk[i] += hall_left[i];
            right_chunk[i] += hall_right[i];
        }

        master_chain.process_block(
            &mut left_chunk[..chunk],
            &mut right_chunk[..chunk],
            sr_f32,
        );

        for i in 0..chunk {
            let l = (left_chunk[i] * master_vol).clamp(-0.98, 0.98);
            let r = (right_chunk[i] * master_vol).clamp(-0.98, 0.98);
            let l_pcm = (l.clamp(-1.0, 1.0) * (i16::MAX as f32)) as i16;
            let r_pcm = (r.clamp(-1.0, 1.0) * (i16::MAX as f32)) as i16;
            writer
                .write_sample(l_pcm)
                .map_err(|e| format!("Failed writing left sample: {e}"))?;
            writer
                .write_sample(r_pcm)
                .map_err(|e| format!("Failed writing right sample: {e}"))?;
        }

        local_beat = chunk_end_beat;
        frame_offset += chunk;

        let pct = ((frame_offset as f64 / total_frames as f64) * 78.0) as u8;
        if pct >= last_pct.saturating_add(4) {
            last_pct = pct;
            on_progress(pct);
        }
    }

    writer
        .finalize()
        .map_err(|e| format!("Failed finalizing temporary mixdown WAV: {e}"))?;

    Ok(total_frames as f64 / (sr as f64))
}

#[cfg(desktop)]
async fn encode_wav_to_mp3(
    app: &AppHandle,
    temp_wav: &Path,
    dest_mp3: &Path,
    bitrate_kbps: u32,
) -> Result<(), String> {
    let bitrate_arg = format!("{}k", bitrate_kbps.clamp(128, 320));
    let wav_str = temp_wav.to_string_lossy().to_string();
    let mp3_str = dest_mp3.to_string_lossy().to_string();

    crate::stems::run_ffmpeg_sidecar_with_timeout(
        app,
        &[
            "-y",
            "-hide_banner",
            "-loglevel",
            "error",
            "-i",
            &wav_str,
            "-vn",
            "-codec:a",
            "libmp3lame",
            "-b:a",
            &bitrate_arg,
            &mp3_str,
        ],
        std::time::Duration::from_secs(300),
        "MP3 encoding",
    )
    .await?;
    if !dest_mp3.is_file() {
        return Err("FFmpeg did not create the destination MP3 file.".to_string());
    }
    Ok(())
}

/// Full offline mixdown + MP3 export pipeline invoked from Tauri IPC.
pub async fn export_project_to_mp3(
    app: AppHandle,
    engine: &AudioEngine,
    dest_path: String,
    request: MixdownRequest,
) -> Result<ExportResult, String> {
    let dest = PathBuf::from(&dest_path);
    if let Some(parent) = dest.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Failed to prepare output folder: {e}"))?;
        }
    }

    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    struct TempFileGuard(PathBuf);
    impl Drop for TempFileGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    let temp_wav = std::env::temp_dir().join(format!("project-harp-mixdown-{stamp}.wav"));
    let _temp_guard = TempFileGuard(temp_wav.clone());
    let sf_rom = engine.active_soundfont_rom();
    let sfz_registry = engine.sfz_registry();
    let stretch_cache = engine.stretch_cache();
    if let Ok((sfz_storage, _)) = crate::sfz_packs::resolve_pack_storage_dir(&app) {
        for track in &request.tracks {
            if let Some(ref sfz_id) = track.sfz_instrument_id {
                if sfz_registry.get_cached(sfz_id).is_none() {
                    if let Some(entry) = crate::sfz_packs::resolve_sfz_instrument(&sfz_storage, sfz_id) {
                        let _ = sfz_registry.get_or_load(
                            &entry.id,
                            &entry.name,
                            &entry.sfz_path,
                            &entry.pack_root,
                        );
                    }
                }
            }
        }
    }
    #[cfg(desktop)]
    let bitrate = request.bitrate_kbps.unwrap_or(320);

    emit_progress(Some(&app), "rendering", 2, "Rendering tracks & FX...");

    let app_for_render = app.clone();
    let temp_wav_clone = temp_wav.clone();
    let render_res = tokio::task::spawn_blocking(move || {
        render_mixdown_to_wav_with_sfz(
            &request,
            sf_rom,
            Some(sfz_registry),
            Some(stretch_cache),
            &temp_wav_clone,
            EXPORT_SAMPLE_RATE,
            |pct| {
                emit_progress(
                    Some(&app_for_render),
                    "rendering",
                    pct,
                    format!("Rendering mixdown ({pct}%)..."),
                );
            },
        )
    })
    .await
    .map_err(|e| format!("Mixdown task failed: {e}"))
    .and_then(|inner| inner);

    let duration_secs = match render_res {
        Ok(secs) => secs,
        Err(err) => {
            emit_progress(Some(&app), "error", 0, err.clone());
            return Err(err);
        }
    };

    #[cfg(desktop)]
    {
        emit_progress(
            Some(&app),
            "encoding",
            85,
            format!("Encoding {bitrate} kbps MP3 via FFmpeg..."),
        );
        let encode_res = encode_wav_to_mp3(&app, &temp_wav, &dest, bitrate).await;
        let _ = std::fs::remove_file(&temp_wav);
        if let Err(err) = encode_res {
            emit_progress(Some(&app), "error", 0, err.clone());
            return Err(err);
        }

        let size_bytes = std::fs::metadata(&dest).map(|m| m.len()).unwrap_or(0);
        emit_progress(Some(&app), "done", 100, "MP3 export complete!");
        Ok(ExportResult {
            output_path: dest.to_string_lossy().to_string(),
            duration_secs,
            size_bytes,
            format: "mp3".to_string(),
        })
    }

    #[cfg(mobile)]
    {
        // Mobile targets do not bundle the desktop FFmpeg .exe sidecar; save lossless WAV instead.
        let wav_dest = dest.with_extension("wav");
        std::fs::copy(&temp_wav, &wav_dest)
            .map_err(|e| format!("Failed saving mobile WAV mixdown: {e}"))?;
        let _ = std::fs::remove_file(&temp_wav);
        let size_bytes = std::fs::metadata(&wav_dest).map(|m| m.len()).unwrap_or(0);
        emit_progress(Some(&app), "done", 100, "WAV export complete!");
        Ok(ExportResult {
            output_path: wav_dest.to_string_lossy().to_string(),
            duration_secs,
            size_bytes,
            format: "wav".to_string(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offline_mixdown_respects_pan_and_produces_stereo_wav() {
        let dir = std::env::temp_dir().join("project_harp_test_mixdown");
        let _ = std::fs::create_dir_all(&dir);
        let out_wav = dir.join("panned_mix.wav");

        let req = MixdownRequest {
            bpm: 120.0,
            master_volume: 90.0,
            bitrate_kbps: Some(320),
            tracks: vec![
                // Hard-panned LEFT piano note
                MixdownTrack {
                    bus: 0,
                    volume: 100.0,
                    pan: -100.0,
                    muted: false,
                    solo: false,
                    fx: FxParams::default(),
                    sfz_instrument_id: None,
                    sidechain_duck: 0.0,
                    hall_send: 0.0,
                    notes: vec![ScheduledNote {
                        channel: 0,
                        bank: 0,
                        program: 0,
                        is_drum: false,
                        note: 60,
                        velocity: 110,
                        start_beat: 0.0,
                        duration_beats: 1.0,
                    }],
                    control_events: vec![],
                    midi_fade_regions: vec![],
                    automation_lanes: vec![],
                    audio_clips: vec![],
                },
                // Muted track that must NOT bleed into right channel
                MixdownTrack {
                    bus: 1,
                    volume: 100.0,
                    pan: 100.0,
                    muted: true,
                    solo: false,
                    fx: FxParams::default(),
                    sfz_instrument_id: None,
                    sidechain_duck: 0.0,
                    hall_send: 0.0,
                    notes: vec![ScheduledNote {
                        channel: 1,
                        bank: 0,
                        program: 0,
                        is_drum: false,
                        note: 67,
                        velocity: 110,
                        start_beat: 0.0,
                        duration_beats: 1.0,
                    }],
                    control_events: vec![],
                    midi_fade_regions: vec![],
                    automation_lanes: vec![],
                    audio_clips: vec![],
                },
            ],
        };

        let dur = render_mixdown_to_wav(&req, None, &out_wav, 48_000, |_| {}).unwrap();
        assert!(dur >= 4.0, "expected >= 4s mixdown (min 4 beats + tail), got {dur}");

        let mut reader = hound::WavReader::open(&out_wav).unwrap();
        assert_eq!(reader.spec().channels, 2);
        let samples: Vec<i16> = reader.samples::<i16>().map(|s| s.unwrap()).collect();
        let mut peak_l = 0i32;
        let mut peak_r = 0i32;
        for frame in samples.as_chunks::<2>().0 {
            peak_l = peak_l.max((frame[0] as i32).abs());
            peak_r = peak_r.max((frame[1] as i32).abs());
        }
        assert!(peak_l > 1000, "expected audible left channel, got {peak_l}");
        assert!(
            peak_r < peak_l / 12,
            "expected strong hard-left pan separation (>22 dB), got peak_l={peak_l}, peak_r={peak_r}"
        );

        let _ = std::fs::remove_file(&out_wav);
    }

    #[test]
    fn offline_mixdown_stretches_bpm_synced_audio_clip() {
        let dir = std::env::temp_dir().join("project_harp_test_mixdown_stretch");
        let _ = std::fs::create_dir_all(&dir);
        let src_wav = dir.join("loop_100bpm.wav");
        let out_wav = dir.join("stretched_125bpm.wav");

        // 2.4s audio at 100 BPM = 4 beats
        let sr = 48_000u32;
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: sr,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        {
            let mut writer = hound::WavWriter::create(&src_wav, spec).unwrap();
            let total = (sr as f64 * 2.4) as usize;
            for i in 0..total {
                let s = (2.0 * std::f32::consts::PI * 330.0 * (i as f32) / (sr as f32)).sin() * 0.5;
                writer.write_sample((s * i16::MAX as f32) as i16).unwrap();
            }
            writer.finalize().unwrap();
        }

        let req = MixdownRequest {
            bpm: 125.0,
            master_volume: 100.0,
            bitrate_kbps: Some(320),
            tracks: vec![MixdownTrack {
                bus: 0,
                volume: 100.0,
                pan: 0.0,
                muted: false,
                solo: false,
                fx: FxParams::default(),
                sfz_instrument_id: None,
                sidechain_duck: 0.0,
                hall_send: 0.0,
                notes: vec![],
                control_events: vec![],
                midi_fade_regions: vec![],
                automation_lanes: vec![],
                audio_clips: vec![ScheduledAudioClipInput {
                    clip_id: "clip-loop-100bpm".to_string(),
                    file_path: src_wav.to_string_lossy().to_string(),
                    start_beat: 0.0,
                    trim_start_secs: 0.0,
                    duration_secs: 2.4,
                    loop_total_secs: None,
                    loop_phase_offset_secs: 0.0,
                    fade_in_secs: 0.0,
                    fade_out_secs: 0.0,
                    gain: 1.0,
                    track_bus: 0,
                    original_bpm: Some(100.0),
                    sync_to_bpm: true,
                    pitch_semitones: -2.0,
                }],
            }],
        };

        // 4 beats at 125 BPM = 1.92s + 2.5s FX tail = ~4.42s
        let dur = render_mixdown_to_wav(&req, None, &out_wav, sr, |_| {}).unwrap();
        assert!(
            (dur - (1.92 + EXPORT_TAIL_SECS)).abs() < 0.15,
            "expected ~4.42s stretched mixdown, got {dur}"
        );

        let mut reader = hound::WavReader::open(&out_wav).unwrap();
        let peak = reader
            .samples::<i16>()
            .map(|s| (s.unwrap() as i32).abs())
            .max()
            .unwrap_or(0);
        assert!(peak > 2000, "expected audible stretched mixdown, got {peak}");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn offline_export_honors_cc11_expression_controls() {
        use crate::audio::sequencer::{ControlEventKind, ScheduledControlEvent};

        let dir = std::env::temp_dir().join("project_harp_test_mixdown_cc11");
        let _ = std::fs::create_dir_all(&dir);
        let loud_wav = dir.join("cc11_127.wav");
        let soft_wav = dir.join("cc11_40.wav");
        let sr = 48_000u32;

        let make_req = |cc11: u8| MixdownRequest {
            bpm: 120.0,
            master_volume: 100.0,
            bitrate_kbps: Some(320),
            tracks: vec![MixdownTrack {
                bus: 0,
                volume: 100.0,
                pan: 0.0,
                muted: false,
                solo: false,
                fx: FxParams::default(),
                sfz_instrument_id: None,
                sidechain_duck: 0.0,
                hall_send: 0.0,
                notes: vec![ScheduledNote {
                    channel: 0,
                    bank: 0,
                    program: 48,
                    is_drum: false,
                    note: 60,
                    velocity: 100,
                    start_beat: 0.0,
                    duration_beats: 2.0,
                }],
                control_events: vec![ScheduledControlEvent {
                    channel: 0,
                    beat: 0.0,
                    kind: ControlEventKind::Cc {
                        controller: 11,
                        value: cc11,
                    },
                }],
                midi_fade_regions: vec![],
                automation_lanes: vec![],
                audio_clips: vec![],
            }],
        };

        render_mixdown_to_wav(&make_req(127), None, &loud_wav, sr, |_| {}).unwrap();
        render_mixdown_to_wav(&make_req(40), None, &soft_wav, sr, |_| {}).unwrap();

        let rms_of = |p: &Path| -> f64 {
            let mut r = hound::WavReader::open(p).unwrap();
            let samples: Vec<f64> = r
                .samples::<i16>()
                .take((sr as usize) * 2) // first 1 second (stereo)
                .map(|s| s.unwrap() as f64 / i16::MAX as f64)
                .collect();
            let sum_sq: f64 = samples.iter().map(|s| s * s).sum();
            (sum_sq / samples.len().max(1) as f64).sqrt()
        };

        let rms_loud = rms_of(&loud_wav);
        let rms_soft = rms_of(&soft_wav);
        assert!(rms_loud > 0.01, "expected audible loud render, got {rms_loud}");
        assert!(
            rms_soft < rms_loud * 0.55,
            "expected CC 11=40 ({rms_soft}) to be < 0.55x of CC 11=127 ({rms_loud})"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn expressive_ai_midi_pipeline_renders_dynamic_non_clipping_wav() {
        use crate::audio::analysis::TranscribedNote;
        use crate::audio::dynamics::AudioDynamicsEnvelope;
        use crate::midi_import::{enhance_ai_midi_tracks, ParsedMidiTrack};

        let dir = std::env::temp_dir().join("project_harp_test_e2e_expressive");
        let _ = std::fs::create_dir_all(&dir);
        let out_wav = dir.join("expressive_mixdown.wav");
        let sr = 48_000u32;
        let bpm = 120.0f32; // 1 beat = 0.5s

        // 1. Synthesize 4s audio with quiet intro (0..2s = beats 0..4) and loud drop (2..4s = beats 4..8)
        let mut samples = vec![0.0f32; sr as usize * 4];
        for (i, s) in samples.iter_mut().enumerate() {
            let t = i as f32 / sr as f32;
            let amp = if t < 2.0 { 0.05 } else { 0.72 };
            *s = (std::f32::consts::TAU * 440.0 * t).sin() * amp;
        }
        let env = AudioDynamicsEnvelope::from_samples(&samples, sr);

        // 2. Build raw AI MIDI tracks: fragmented Strings + Piano chords + noisy intro Drum hit + drop Drums
        let raw_tracks = vec![
            ParsedMidiTrack {
                name: "Drum Kit".into(),
                preset: "drums".into(),
                is_drum: true,
                bank: 128,
                program: 0,
                suggested_fx_preset: Some("cinematic-drums".into()),
                suggested_fx_params: None,
                sfz_instrument_id: None,
                default_sidechain_duck: 0,
                default_hall_send: 0,
                source_stem: None,
                notes: vec![
                    // Stray intro hit in quiet floor -> pruned
                    TranscribedNote { pitch: 36, start_beat: 0.5, duration_beats: 0.25, velocity: 110, label: "Kick".into() },
                    // Drop kicks at beats 4.0, 5.0, 6.0, 7.0
                    TranscribedNote { pitch: 36, start_beat: 4.0, duration_beats: 0.25, velocity: 110, label: "Kick".into() },
                    TranscribedNote { pitch: 38, start_beat: 5.0, duration_beats: 0.25, velocity: 110, label: "Snare".into() },
                    TranscribedNote { pitch: 36, start_beat: 6.0, duration_beats: 0.25, velocity: 110, label: "Kick".into() },
                    TranscribedNote { pitch: 38, start_beat: 7.0, duration_beats: 0.25, velocity: 110, label: "Snare".into() },
                ],
                control_events: vec![],
                default_volume: 80,
                default_pan: 0,
            },
            ParsedMidiTrack {
                name: "String Ensemble".into(),
                preset: "strings".into(),
                is_drum: false,
                bank: 0,
                program: 48,
                suggested_fx_preset: Some("cinematic-strings".into()),
                suggested_fx_params: None,
                sfz_instrument_id: None,
                default_sidechain_duck: 0,
                default_hall_send: 0,
                source_stem: None,
                notes: vec![
                    // Quiet intro sustained note (fragmented across 80ms gap)
                    TranscribedNote { pitch: 60, start_beat: 0.0, duration_beats: 1.5, velocity: 100, label: "C4".into() },
                    TranscribedNote { pitch: 60, start_beat: 1.66, duration_beats: 1.5, velocity: 100, label: "C4".into() },
                    // Loud drop chord
                    TranscribedNote { pitch: 60, start_beat: 4.0, duration_beats: 3.5, velocity: 100, label: "C4".into() },
                    TranscribedNote { pitch: 67, start_beat: 4.0, duration_beats: 3.5, velocity: 100, label: "G4".into() },
                ],
                control_events: vec![],
                default_volume: 80,
                default_pan: 0,
            },
            ParsedMidiTrack {
                name: "Grand Piano".into(),
                preset: "piano".into(),
                is_drum: false,
                bank: 0,
                program: 0,
                suggested_fx_preset: None,
                suggested_fx_params: None,
                sfz_instrument_id: None,
                default_sidechain_duck: 0,
                default_hall_send: 0,
                source_stem: None,
                notes: vec![
                    TranscribedNote { pitch: 48, start_beat: 0.0, duration_beats: 1.0, velocity: 100, label: "C3".into() },
                    TranscribedNote { pitch: 48, start_beat: 4.0, duration_beats: 2.0, velocity: 100, label: "C3".into() },
                    TranscribedNote { pitch: 64, start_beat: 4.0, duration_beats: 2.0, velocity: 100, label: "E4".into() },
                ],
                control_events: vec![],
                default_volume: 80,
                default_pan: 0,
            },
        ];

        // 3. Run AI enhancement pass
        let enhanced = enhance_ai_midi_tracks(raw_tracks, &env, bpm, 0.0);

        // 4. Feed enhanced tracks + control_events into offline mixdown renderer
        let mix_tracks: Vec<MixdownTrack> = enhanced
            .iter()
            .enumerate()
            .map(|(idx, tr)| {
                let bus = if tr.is_drum { 9 } else { idx as u8 };
                MixdownTrack {
                    bus,
                    volume: tr.default_volume as f32,
                    pan: tr.default_pan as f32,
                    muted: false,
                    solo: false,
                    fx: FxParams::default(),
                    sfz_instrument_id: None,
                    sidechain_duck: 0.0,
                    hall_send: 0.0,
                    notes: tr
                        .notes
                        .iter()
                        .map(|n| ScheduledNote {
                            channel: bus,
                            bank: tr.bank,
                            program: tr.program,
                            is_drum: tr.is_drum,
                            note: n.pitch,
                            velocity: n.velocity,
                            start_beat: n.start_beat,
                            duration_beats: n.duration_beats,
                        })
                        .collect(),
                    control_events: tr
                        .control_events
                        .iter()
                        .map(|c| ScheduledControlEvent {
                            channel: bus,
                            beat: c.beat,
                            kind: c.kind,
                        })
                        .collect(),
                    midi_fade_regions: vec![],
                    automation_lanes: vec![],
                    audio_clips: vec![],
                }
            })
            .collect();

        let req = MixdownRequest {
            bpm,
            master_volume: 88.0,
            bitrate_kbps: Some(320),
            tracks: mix_tracks,
        };
        let dur = render_mixdown_to_wav(&req, None, &out_wav, sr, |_| {}).unwrap();
        assert!(dur >= 4.0);

        // 5. Measure intro (0.2s..1.8s) vs drop (2.2s..3.8s) RMS and verify non-clipping
        let mut reader = hound::WavReader::open(&out_wav).unwrap();
        let pcm: Vec<f32> = reader
            .samples::<i16>()
            .map(|s| s.unwrap() as f32 / i16::MAX as f32)
            .collect();
        assert!(pcm.iter().all(|s| s.is_finite()));
        let max_peak = pcm.iter().fold(0.0f32, |a, &x| a.max(x.abs()));
        assert!(max_peak > 0.05 && max_peak <= 1.0, "unexpected peak={max_peak}");

        let slice_rms = |start_sec: f64, end_sec: f64| -> f64 {
            let i0 = ((start_sec * sr as f64) as usize) * 2;
            let i1 = (((end_sec * sr as f64) as usize) * 2).min(pcm.len());
            let slice = &pcm[i0..i1];
            let sum_sq: f64 = slice.iter().map(|&s| (s as f64) * (s as f64)).sum();
            (sum_sq / slice.len().max(1) as f64).sqrt()
        };

        let intro_rms = slice_rms(0.2, 1.8);
        let drop_rms = slice_rms(2.2, 3.8);
        assert!(intro_rms > 0.002, "intro should remain audible, got {intro_rms}");
        assert!(
            drop_rms > intro_rms * 1.5,
            "drop RMS ({drop_rms}) should be > 1.5x intro RMS ({intro_rms})"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn offline_export_renders_sfz_track_and_falls_back_when_missing() {
        let dir = std::env::temp_dir().join(format!("harp_sfz_export_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let wav_in = dir.join("tone.wav");
        let spec = hound::WavSpec {
            channels: 2,
            sample_rate: 48_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut w = hound::WavWriter::create(&wav_in, spec).unwrap();
        for i in 0..4800 {
            let s = ((2.0 * std::f32::consts::PI * 220.0 * i as f32 / 48_000.0).sin() * 14000.0) as i16;
            w.write_sample(s).unwrap();
            w.write_sample(s).unwrap();
        }
        w.finalize().unwrap();

        let sfz_path = dir.join("pluck.sfz");
        std::fs::write(&sfz_path, "<region> lokey=0 hikey=127 pitch_keycenter=60 sample=tone.wav\n").unwrap();

        let reg = Arc::new(crate::audio::sfz::SfzRegistry::new());
        reg.get_or_load("test:pluck", "Pluck", &sfz_path, &dir).unwrap();

        let out_wav = dir.join("out.wav");
        let req = MixdownRequest {
            bpm: 120.0,
            master_volume: 88.0,
            bitrate_kbps: None,
            tracks: vec![
                MixdownTrack {
                    bus: 0,
                    volume: 90.0,
                    pan: 0.0,
                    muted: false,
                    solo: false,
                    fx: FxParams::default(),
                    sfz_instrument_id: Some("test:pluck".into()),
                    sidechain_duck: 0.0,
                    hall_send: 0.0,
                    notes: vec![ScheduledNote {
                        channel: 0,
                        bank: crate::audio::soundfont::HARP_SFZ_BANK,
                        program: 24,
                        is_drum: false,
                        note: 60,
                        velocity: 100,
                        start_beat: 0.0,
                        duration_beats: 1.0,
                    }],
                    control_events: vec![],
                    midi_fade_regions: vec![],
                    automation_lanes: vec![],
                    audio_clips: vec![],
                },
                MixdownTrack {
                    bus: 1,
                    volume: 80.0,
                    pan: 0.0,
                    muted: false,
                    solo: false,
                    fx: FxParams::default(),
                    sfz_instrument_id: Some("missing:pack".into()),
                    sidechain_duck: 0.28,
                    hall_send: 0.0,
                    notes: vec![ScheduledNote {
                        channel: 1,
                        bank: crate::audio::soundfont::HARP_SFZ_BANK,
                        program: 48,
                        is_drum: false,
                        note: 64,
                        velocity: 95,
                        start_beat: 0.0,
                        duration_beats: 1.0,
                    }],
                    control_events: vec![],
                    midi_fade_regions: vec![],
                    automation_lanes: vec![],
                    audio_clips: vec![],
                },
            ],
        };

        let dur = render_mixdown_to_wav_with_sfz(
            &req,
            None,
            Some(reg),
            None,
            &out_wav,
            48_000,
            |_| {},
        )
        .unwrap();
        assert!(dur >= 4.0);
        let mut reader = hound::WavReader::open(&out_wav).unwrap();
        let pcm: Vec<f32> = reader
            .samples::<i16>()
            .map(|s| s.unwrap() as f32 / i16::MAX as f32)
            .collect();
        assert!(pcm.iter().all(|s| s.is_finite()));
        assert!(pcm.iter().any(|&s| s.abs() > 0.02));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn offline_render_applies_shared_concert_hall_reverb_send_tail() {
        let dir = std::env::temp_dir().join(format!("harp_hall_export_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let make_req = |hall_send: f32| MixdownRequest {
            bpm: 120.0,
            master_volume: 88.0,
            bitrate_kbps: None,
            tracks: vec![MixdownTrack {
                bus: 0,
                volume: 85.0,
                pan: 0.0,
                muted: false,
                solo: false,
                fx: FxParams::default(),
                sfz_instrument_id: None,
                sidechain_duck: 0.0,
                hall_send,
                notes: vec![ScheduledNote {
                    channel: 0,
                    bank: 0,
                    program: 48,
                    is_drum: false,
                    note: 69,
                    velocity: 105,
                    start_beat: 0.0,
                    duration_beats: 0.5, // 0.25s short note
                }],
                control_events: vec![],
                midi_fade_regions: vec![],
                automation_lanes: vec![],
                audio_clips: vec![],
            }],
        };

        let dry_wav = dir.join("dry.wav");
        let wet_wav = dir.join("wet.wav");
        render_mixdown_to_wav(&make_req(0.0), None, &dry_wav, 48_000, |_| {}).unwrap();
        render_mixdown_to_wav(&make_req(0.35), None, &wet_wav, 48_000, |_| {}).unwrap();

        let tail_rms = |path: &Path| -> f32 {
            let mut r = hound::WavReader::open(path).unwrap();
            let samples: Vec<f32> = r
                .samples::<i16>()
                .map(|s| s.unwrap() as f32 / i16::MAX as f32)
                .collect();
            // Stereo interleaved: inspect 1.0s..2.0s (well after the 0.25s note ended)
            let a = 48_000 * 2;
            let b = (48_000 * 4).min(samples.len());
            let slice = &samples[a..b];
            (slice.iter().map(|x| x * x).sum::<f32>() / slice.len().max(1) as f32).sqrt()
        };

        let dry_tail = tail_rms(&dry_wav);
        let wet_tail = tail_rms(&wet_wav);
        assert!(
            wet_tail > dry_tail + 0.002,
            "shared Concert Hall send (35%) must produce an audible 1.0-2.0s hall tail: dry={dry_tail:.5}, wet={wet_tail:.5}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn offline_mixdown_renders_looped_audio_clip_with_fades() {
        let dir = std::env::temp_dir().join(format!(
            "harp_loop_audio_export_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let sr = 48_000u32;
        let src_wav = dir.join("one_sec.wav");
        let out_wav = dir.join("looped_audio.wav");

        // 1.0s steady sine wave
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: sr,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        {
            let mut w = hound::WavWriter::create(&src_wav, spec).unwrap();
            for i in 0..sr {
                let s =
                    (2.0 * std::f32::consts::PI * 330.0 * (i as f32) / (sr as f32)).sin() * 0.5;
                w.write_sample((s * i16::MAX as f32) as i16).unwrap();
            }
            w.finalize().unwrap();
        }

        let req = MixdownRequest {
            bpm: 120.0, // 2 beats/sec
            master_volume: 100.0,
            bitrate_kbps: None,
            tracks: vec![MixdownTrack {
                bus: 0,
                volume: 90.0,
                pan: 0.0,
                muted: false,
                solo: false,
                fx: FxParams::default(),
                sfz_instrument_id: None,
                sidechain_duck: 0.0,
                hall_send: 0.0,
                notes: vec![],
                control_events: vec![],
                midi_fade_regions: vec![],
                automation_lanes: vec![],
                audio_clips: vec![ScheduledAudioClipInput {
                    clip_id: "looped-clip".to_string(),
                    file_path: src_wav.to_string_lossy().to_string(),
                    start_beat: 0.0,
                    trim_start_secs: 0.0,
                    duration_secs: 1.0,
                    loop_total_secs: Some(2.0),
                    loop_phase_offset_secs: 0.0,
                    fade_in_secs: 0.4,
                    fade_out_secs: 0.4,
                    gain: 1.0,
                    track_bus: 0,
                    original_bpm: None,
                    sync_to_bpm: false,
                    pitch_semitones: 0.0,
                }],
            }],
        };

        let dur = render_mixdown_to_wav(&req, None, &out_wav, sr, |_| {}).unwrap();
        assert!(
            dur >= 2.0 + EXPORT_TAIL_SECS - 0.1,
            "expected >= 5.2s mixdown for 2.0s looped clip + tail, got {dur}"
        );

        let mut reader = hound::WavReader::open(&out_wav).unwrap();
        let pcm: Vec<f32> = reader
            .samples::<i16>()
            .map(|s| s.unwrap() as f32 / i16::MAX as f32)
            .collect();

        let rms_window = |t0: f64, t1: f64| -> f32 {
            let a = ((t0 * sr as f64) as usize) * 2;
            let b = (((t1 * sr as f64) as usize) * 2).min(pcm.len());
            let slice = &pcm[a..b];
            (slice.iter().map(|x| x * x).sum::<f32>() / slice.len().max(1) as f32).sqrt()
        };

        let start_rms = rms_window(0.0, 0.12);
        let iter2_mid_rms = rms_window(1.1, 1.45); // clearly inside loop iteration 2
        let end_rms = rms_window(1.88, 2.0);
        assert!(
            iter2_mid_rms > 0.08,
            "expected audible loop iteration 2, got {iter2_mid_rms}"
        );
        assert!(
            start_rms < iter2_mid_rms * 0.5,
            "expected audio fade-in start ({start_rms}) < 0.5x mid ({iter2_mid_rms})"
        );
        assert!(
            end_rms < iter2_mid_rms * 0.5,
            "expected audio fade-out end ({end_rms}) < 0.5x mid ({iter2_mid_rms})"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn offline_mixdown_renders_midi_clip_equal_power_fades() {
        use crate::audio::sequencer::ScheduledMidiFadeRegion;

        let dir = std::env::temp_dir().join(format!(
            "harp_midi_fade_export_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let sr = 48_000u32;
        let out_wav = dir.join("midi_faded.wav");

        let req = MixdownRequest {
            bpm: 120.0, // 2 beats/sec -> 4 beats = 2.0s
            master_volume: 100.0,
            bitrate_kbps: None,
            tracks: vec![MixdownTrack {
                bus: 1,
                volume: 90.0,
                pan: 0.0,
                muted: false,
                solo: false,
                fx: FxParams::default(),
                sfz_instrument_id: None,
                sidechain_duck: 0.0,
                hall_send: 0.0,
                notes: vec![ScheduledNote {
                    channel: 1,
                    bank: 0,
                    program: 48,
                    is_drum: false,
                    note: 60,
                    velocity: 110,
                    start_beat: 0.0,
                    duration_beats: 4.0,
                }],
                control_events: vec![],
                midi_fade_regions: vec![ScheduledMidiFadeRegion {
                    bus: 1,
                    start_beat: 0.0,
                    end_beat: 4.0,
                    fade_in_beats: 1.0,
                    fade_out_beats: 1.0,
                }],
                automation_lanes: vec![],
                audio_clips: vec![],
            }],
        };

        render_mixdown_to_wav(&req, None, &out_wav, sr, |_| {}).unwrap();

        let mut reader = hound::WavReader::open(&out_wav).unwrap();
        let pcm: Vec<f32> = reader
            .samples::<i16>()
            .map(|s| s.unwrap() as f32 / i16::MAX as f32)
            .collect();

        let rms_window = |t0: f64, t1: f64| -> f32 {
            let a = ((t0 * sr as f64) as usize) * 2;
            let b = (((t1 * sr as f64) as usize) * 2).min(pcm.len());
            let slice = &pcm[a..b];
            (slice.iter().map(|x| x * x).sum::<f32>() / slice.len().max(1) as f32).sqrt()
        };

        let start_rms = rms_window(0.0, 0.12);
        let mid_rms = rms_window(0.8, 1.2);
        let end_rms = rms_window(1.88, 2.0);
        let post_gap_rms = rms_window(2.05, 2.25);

        assert!(mid_rms > 0.05, "expected audible mid-clip MIDI note, got {mid_rms}");
        assert!(
            start_rms < mid_rms * 0.5,
            "expected MIDI fade-in start ({start_rms}) < 0.5x mid ({mid_rms})"
        );
        assert!(
            end_rms < mid_rms * 0.5,
            "expected MIDI fade-out end ({end_rms}) < 0.5x mid ({mid_rms})"
        );
        assert!(
            post_gap_rms < 0.005,
            "expected post-fade-out silence gap (< 0.005), got {post_gap_rms}"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn offline_mixdown_applies_volume_and_filter_automation_parity() {
        use crate::audio::automation::{AutomationPoint, AutomationTarget};
        use std::f32::consts::PI;

        let dir = std::env::temp_dir().join(format!(
            "harp_automation_export_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let sr = 48_000u32;
        // Write a 2.5s 6 kHz sine clip so both Volume dip and 120 Hz LPF are cleanly measurable
        let src_wav = dir.join("sine6k.wav");
        {
            let spec = hound::WavSpec {
                channels: 1,
                sample_rate: sr,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            };
            let mut w = hound::WavWriter::create(&src_wav, spec).unwrap();
            for i in 0..(sr * 3) {
                let s = (2.0 * PI * 6_000.0 * i as f32 / sr as f32).sin() * 0.6;
                w.write_sample((s * i16::MAX as f32) as i16).unwrap();
            }
            w.finalize().unwrap();
        }

        let make_clip = || ScheduledAudioClipInput {
            clip_id: "c1".into(),
            file_path: src_wav.to_string_lossy().to_string(),
            start_beat: 0.0,
            trim_start_secs: 0.0,
            duration_secs: 2.5,
            loop_total_secs: None,
            loop_phase_offset_secs: 0.0,
            fade_in_secs: 0.0,
            fade_out_secs: 0.0,
            gain: 1.0,
            track_bus: 0,
            original_bpm: None,
            sync_to_bpm: false,
            pitch_semitones: 0.0,
        };

        let render_and_rms = |wav_name: &str, lanes: Vec<AutomationLane>| -> (f32, f32) {
            let out_wav = dir.join(wav_name);
            let req = MixdownRequest {
                bpm: 120.0, // 2 beats/sec
                master_volume: 100.0,
                bitrate_kbps: None,
                tracks: vec![MixdownTrack {
                    bus: 0,
                    volume: 100.0,
                    pan: 0.0,
                    muted: false,
                    solo: false,
                    fx: FxParams::default(),
                    sfz_instrument_id: None,
                    sidechain_duck: 0.0,
                    hall_send: 0.0,
                    notes: vec![],
                    control_events: vec![],
                    midi_fade_regions: vec![],
                    automation_lanes: lanes,
                    audio_clips: vec![make_clip()],
                }],
            };
            render_mixdown_to_wav(&req, None, &out_wav, sr, |_| {}).unwrap();
            let mut reader = hound::WavReader::open(&out_wav).unwrap();
            let pcm: Vec<f32> = reader
                .samples::<i16>()
                .map(|s| s.unwrap() as f32 / i16::MAX as f32)
                .collect();
            let rms = |t0: f64, t1: f64| -> f32 {
                let a = ((t0 * sr as f64) as usize) * 2;
                let b = (((t1 * sr as f64) as usize) * 2).min(pcm.len());
                let slice = &pcm[a..b];
                (slice.iter().map(|x| x * x).sum::<f32>() / slice.len().max(1) as f32).sqrt()
            };
            (rms(0.2, 0.8), rms(1.2, 1.8)) // beats 0.4..1.6 vs beats 2.4..3.6
        };

        // 1. Volume automation dip to 0.0 at beats 2..4
        let (vol_early, vol_dip) = render_and_rms(
            "vol_dip.wav",
            vec![AutomationLane {
                target: AutomationTarget::Volume,
                points: vec![
                    AutomationPoint { beat: 0.0, value: 1.0 },
                    AutomationPoint { beat: 1.9, value: 1.0 },
                    AutomationPoint { beat: 2.0, value: 0.0 },
                    AutomationPoint { beat: 4.0, value: 0.0 },
                ],
            }],
        );
        assert!(vol_early > 0.1, "early un-dipped RMS should be loud, got {vol_early}");
        assert!(
            vol_dip < 0.01,
            "volume=0.0 dip during beats 2..4 should silence export, got {vol_dip}"
        );

        // 2. Filter Cutoff: 20 kHz (1.0) vs 120 Hz (0.0) on 6 kHz tone
        let (open_rms, _) = render_and_rms(
            "filt_open.wav",
            vec![AutomationLane {
                target: AutomationTarget::FilterCutoff,
                points: vec![AutomationPoint { beat: 0.0, value: 1.0 }],
            }],
        );
        let (muffled_rms, _) = render_and_rms(
            "filt_muffled.wav",
            vec![AutomationLane {
                target: AutomationTarget::FilterCutoff,
                points: vec![AutomationPoint { beat: 0.0, value: 0.0 }],
            }],
        );
        assert!(open_rms > 0.1, "20 kHz open filter should pass 6 kHz tone, got {open_rms}");
        assert!(
            muffled_rms < open_rms * 0.1,
            "120 Hz LPF should attenuate 6 kHz tone >20 dB (open={open_rms}, muffled={muffled_rms})"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
