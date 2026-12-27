//! End-to-end pure-MIDI Full MIDI (AI Studio) benchmark & offline renderer.
//!
//! Usage:
//!   cargo run --release --example midi_studio_bench -- <stems_dir> <mix_wav> <sf2_path> <out_dir>
//!
//! Reads Demucs-isolated WAV stems (`drums.wav`, `bass.wav`), optional pre-transcribed
//! stem MIDIs (`adtof_isolated_drums.mid`, `yourmt3_guitar.mid`, `yourmt3_piano.mid`,
//! `yourmt3_other.mid`, `yourmt3_vocals.mid`), runs Project Harp's exact Rust hybrid drum,
//! 808 sub-bass, enhancement, FDN reverb, Studio 808 synth, and Master Bus mastering
//! pipeline with `MuseScore_General.sf2`, and writes:
//!   - `<out_dir>/rendered_pure_midi.wav`
//!   - `<out_dir>/tracks_summary.json`

use project_harp_lib::audio::analysis::{analyze_audio_file, TranscribedNote};
use project_harp_lib::audio::clips::{load_wav_mono, ScheduledAudioClipInput};
use project_harp_lib::audio::dynamics::{AudioDynamicsEnvelope, StemDynamicsMap};
use project_harp_lib::audio::export::{
    render_mixdown_to_wav_with_sfz, MixdownRequest, MixdownTrack,
};
use project_harp_lib::audio::fx::{FxEffectType, FxParams, FxSlot};
use project_harp_lib::audio::sequencer::{ScheduledControlEvent, ScheduledNote};
use project_harp_lib::audio::sfz::SfzRegistry;
use project_harp_lib::audio::stem_midi::{
    classify_guitar_stem_timbre, detect_drum_active_window, transcribe_bass_stem,
    transcribe_drum_stem_hybrid, GuitarTimbre,
};
use project_harp_lib::audio::stem_scorer::{
    render_stem_midi_preview_mono, score_stem_midi_against_wav, DEFAULT_SMART_HYBRID_THRESHOLD,
    PREVIEW_SAMPLE_RATE,
};
use project_harp_lib::audio::studio_synth::{
    HARP_STUDIO_SYNTH_BANK, STUDIO_808_BASS_PROGRAM, STUDIO_TRAP_DRUMS_PROGRAM,
};
use project_harp_lib::midi_import::{
    apply_installed_sfz_routing, enhance_ai_midi_tracks_with_stems, fuse_guitar_transcriptions,
    fuse_hybrid_drums_with_env, parse_midi_file, MidiPostProcessOptions, ParsedMidiTrack,
};
use project_harp_lib::stems::{clamp_smart_hybrid_threshold, select_primary_stem_midi_track};
use project_harp_lib::sfz_packs::{
    install_sfz_pack_to_dir, list_installed_sfz_instrument_ids, list_sfz_packs_in_dir,
    resolve_sfz_instrument, SfzPackQuality, SfzPackStatus,
};
use rustysynth::SoundFont;
use serde::Serialize;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::{atomic::AtomicBool, Arc};

#[derive(Serialize)]
struct TrackSummary {
    name: String,
    preset: String,
    is_drum: bool,
    bank: u16,
    program: u8,
    fx_preset: Option<String>,
    sfz_instrument_id: Option<String>,
    volume: u8,
    pan: i8,
    note_count: usize,
    control_event_count: usize,
    verse_1_notes: usize,
    drop_1_notes: usize,
}

#[derive(Serialize)]
struct BenchSummary {
    bpm: f32,
    key: Option<String>,
    first_downbeat_sec: f64,
    rendered_duration_secs: f64,
    is_electronic_trap_drums: bool,
    is_808_sub_bass: bool,
    guitar_timbre: String,
    total_notes: usize,
    pitch_bend_events: usize,
    stuck_pitch_bends: usize,
    poly_overlap_bends: usize,
    drum_hits_0_15s: usize,
    drum_hits_16_33s: usize,
    drum_hits_34_47s: usize,
    drum_hits_48_78s: usize,
    intro_melodic_notes_0_15s: usize,
    outro_melodic_notes_last_20s: usize,
    saxophone_tracks: usize,
    tracks: Vec<TrackSummary>,
}

fn slot(id: &str, effect: FxEffectType, mix: u8, p1: u8, p2: u8, p3: u8) -> FxSlot {
    FxSlot {
        id: id.to_string(),
        effect,
        enabled: true,
        mix,
        param1: p1,
        param2: p2,
        param3: p3,
    }
}

fn fx_from_preset_id(preset_id: Option<&str>) -> FxParams {
    let slots = match preset_id {
        Some("trap-808-drums") => vec![
            slot("s1", FxEffectType::Saturator, 70, 32, 48, 54),
            slot("s2", FxEffectType::Compressor, 100, 58, 50, 50),
            slot("s3", FxEffectType::Reverb, 12, 28, 46, 50),
        ],
        Some("cinematic-drums") => vec![
            slot("s1", FxEffectType::Saturator, 90, 42, 74, 52),
            slot("s2", FxEffectType::Compressor, 100, 68, 50, 50),
            slot("s3", FxEffectType::Reverb, 24, 50, 52, 50),
        ],
        Some("sub-bass-glue") => vec![
            slot("s1", FxEffectType::Saturator, 100, 44, 62, 36),
            slot("s2", FxEffectType::Filter, 100, 44, 18, 15),
            slot("s3", FxEffectType::Compressor, 100, 58, 50, 50),
        ],
        Some("nylon-oud-pluck") => vec![
            slot("s1", FxEffectType::Eq3, 100, 44, 54, 60),
            slot("s2", FxEffectType::PingPongDelay, 8, 38, 24, 50),
            slot("s3", FxEffectType::Reverb, 20, 40, 62, 50),
        ],
        Some("rock-lead-amp") => vec![
            slot("s1", FxEffectType::GuitarAmp, 100, 52, 52, 42),
            slot("s2", FxEffectType::Eq3, 100, 48, 48, 44),
            slot("s3", FxEffectType::PingPongDelay, 18, 42, 30, 50),
            slot("s4", FxEffectType::Reverb, 30, 66, 58, 50),
        ],
        Some("electric-bass-punch") => vec![
            slot("s1", FxEffectType::Eq3, 100, 72, 42, 32),
            slot("s2", FxEffectType::Saturator, 100, 32, 82, 32),
            slot("s3", FxEffectType::Compressor, 100, 62, 50, 50),
        ],
        Some("orchestral-staccato") => vec![
            slot("s1", FxEffectType::Eq3, 100, 48, 58, 60),
            slot("s2", FxEffectType::Compressor, 100, 42, 50, 50),
            slot("s3", FxEffectType::Reverb, 38, 68, 56, 50),
            slot("s4", FxEffectType::StereoWidener, 100, 74, 50, 50),
        ],
        Some("cinematic-strings") => vec![
            slot("s1", FxEffectType::Chorus, 28, 42, 24, 50),
            slot("s2", FxEffectType::Reverb, 44, 74, 58, 50),
            slot("s3", FxEffectType::StereoWidener, 100, 72, 50, 50),
        ],
        Some("epic-brass") => vec![
            slot("s1", FxEffectType::Saturator, 80, 35, 32, 58),
            slot("s2", FxEffectType::Compressor, 100, 50, 50, 50),
            slot("s3", FxEffectType::Reverb, 36, 68, 52, 50),
        ],
        Some("warm-piano-hall") => vec![
            slot("s1", FxEffectType::Eq3, 100, 54, 50, 46),
            slot("s2", FxEffectType::Reverb, 32, 48, 38, 50),
        ],
        Some("lush-synth-space") => vec![
            slot("s1", FxEffectType::Filter, 100, 78, 12, 15),
            slot("s2", FxEffectType::Chorus, 30, 45, 28, 50),
            slot("s3", FxEffectType::Reverb, 36, 58, 44, 50),
        ],
        _ => Vec::new(),
    };
    FxParams {
        bypassed: false,
        slots: Some(slots),
        ..FxParams::default()
    }
}

fn load_sf2(path: &Path) -> Arc<SoundFont> {
    let mut f = File::open(path).expect("failed to open SoundFont");
    Arc::new(SoundFont::new(&mut f).expect("invalid SoundFont"))
}

struct AudioMetrics {
    rms_db: f64,
    peak_db: f64,
    nans: usize,
    bands: [f64; 5],
    intro_db: f64,
    verse1_db: f64,
    drop1_db: f64,
}

fn compute_audio_metrics(wav_path: &Path) -> AudioMetrics {
    let (mono, sr_u32) = load_wav_mono(wav_path).expect("load wav");
    let sr = sr_u32.max(8_000) as f64;
    let mut sum_sq = 0.0f64;
    let mut peak = 0.0f32;
    let mut nans = 0usize;
    for &s in &mono {
        if !s.is_finite() {
            nans += 1;
            continue;
        }
        let a = s.abs();
        if a > peak {
            peak = a;
        }
        sum_sq += (s as f64) * (s as f64);
    }
    let rms = (sum_sq / mono.len().max(1) as f64).sqrt();
    let rms_db = if rms > 1e-9 { 20.0 * rms.log10() } else { -120.0 };
    let peak_db = if peak > 1e-9 { 20.0 * (peak as f64).log10() } else { -120.0 };

    let section_db = |s0: f64, s1: f64| -> f64 {
        let i0 = (s0 * sr).round() as usize;
        let i1 = ((s1 * sr).round() as usize).min(mono.len());
        if i1 <= i0 {
            return -120.0;
        }
        let mut sq = 0.0f64;
        for &s in &mono[i0..i1] {
            if s.is_finite() {
                sq += (s as f64) * (s as f64);
            }
        }
        let r = (sq / (i1 - i0) as f64).sqrt();
        if r > 1e-9 { 20.0 * r.log10() } else { -120.0 }
    };

    let alpha = |fc: f64| -> f64 { 1.0 - (-2.0 * std::f64::consts::PI * fc / sr).exp() };
    let (a80, a200, a800, a4k) = (alpha(80.0), alpha(200.0), alpha(800.0), alpha(4000.0));
    let (mut l80, mut l200, mut l800, mut l4k) = (0.0, 0.0, 0.0, 0.0);
    let (mut e_sub, mut e_low, mut e_lowmid, mut e_mid, mut e_high) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for &x in &mono {
        let v = if x.is_finite() { x as f64 } else { 0.0 };
        l80 += a80 * (v - l80);
        l200 += a200 * (v - l200);
        l800 += a800 * (v - l800);
        l4k += a4k * (v - l4k);
        let b_sub = l80;
        let b_low = l200 - l80;
        let b_lowmid = l800 - l200;
        let b_mid = l4k - l800;
        let b_high = v - l4k;
        e_sub += b_sub * b_sub;
        e_low += b_low * b_low;
        e_lowmid += b_lowmid * b_lowmid;
        e_mid += b_mid * b_mid;
        e_high += b_high * b_high;
    }
    let e_tot = (e_sub + e_low + e_lowmid + e_mid + e_high).max(1e-12);
    AudioMetrics {
        rms_db,
        peak_db,
        nans,
        bands: [
            100.0 * e_sub / e_tot,
            100.0 * e_low / e_tot,
            100.0 * e_lowmid / e_tot,
            100.0 * e_mid / e_tot,
            100.0 * e_high / e_tot,
        ],
        intro_db: section_db(0.0, 15.0),
        verse1_db: section_db(16.0, 33.0),
        drop1_db: section_db(48.0, 78.0),
    }
}

fn print_audio_gates(
    out_wav: &Path,
    mix_wav: &Path,
    drum_hits_0_15s: usize,
    stuck_pitch_bends: usize,
    poly_overlap_bends: usize,
) {
    let orig = compute_audio_metrics(mix_wav);
    let rend = compute_audio_metrics(out_wav);
    println!(
        "[GATES] drum_hits_0_15s={drum_hits_0_15s} | stuck_bends={stuck_pitch_bends} | poly_bends={poly_overlap_bends} | RMS={:.2} dBFS (orig {:.2}) | Peak={:.2} dBFS | NaNs={}",
        rend.rms_db, orig.rms_db, rend.peak_db, rend.nans
    );
    println!(
        "[BANDS] Rendered: Sub={:.2}% | Low={:.2}% | LowMid={:.2}% | Mid={:.2}% | High={:.2}%",
        rend.bands[0], rend.bands[1], rend.bands[2], rend.bands[3], rend.bands[4]
    );
    println!(
        "[BANDS] Original: Sub={:.2}% | Low={:.2}% | LowMid={:.2}% | Mid={:.2}% | High={:.2}%",
        orig.bands[0], orig.bands[1], orig.bands[2], orig.bands[3], orig.bands[4]
    );
    println!(
        "[SECTIONS] Intro(0-15s): rend={:.2} vs orig={:.2} dBFS | Verse1(16-33s): rend={:.2} vs orig={:.2} dBFS | Drop1(48-78s): rend={:.2} vs orig={:.2} dBFS",
        rend.intro_db, orig.intro_db, rend.verse1_db, orig.verse1_db, rend.drop1_db, orig.drop1_db
    );
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 5 {
        eprintln!(
            "Usage: midi_studio_bench <stems_dir> <mix_wav> <sf2_path> <out_dir> [--sfz-dir <dir>] [--install-lean-packs]"
        );
        std::process::exit(1);
    }
    let stems_dir = PathBuf::from(&args[1]);
    let mix_wav = PathBuf::from(&args[2]);
    let sf2_path = PathBuf::from(&args[3]);
    let out_dir = PathBuf::from(&args[4]);
    let mut sfz_dir: Option<PathBuf> = None;
    let mut install_lean_packs = false;
    let mut smart_hybrid_threshold: Option<f32> = None;
    let mut i = 5usize;
    while i < args.len() {
        match args[i].as_str() {
            "--sfz-dir" if i + 1 < args.len() => {
                sfz_dir = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--install-lean-packs" => {
                install_lean_packs = true;
                i += 1;
            }
            "--smart-hybrid" => {
                if i + 1 < args.len() {
                    if let Ok(val) = args[i + 1].parse::<f32>() {
                        smart_hybrid_threshold = Some(clamp_smart_hybrid_threshold(val));
                        i += 2;
                        continue;
                    }
                }
                smart_hybrid_threshold = Some(DEFAULT_SMART_HYBRID_THRESHOLD);
                i += 1;
            }
            _ => i += 1,
        }
    }
    std::fs::create_dir_all(&out_dir).expect("create out_dir");

    if install_lean_packs {
        let target_dir = sfz_dir.clone().unwrap_or_else(|| out_dir.join("sfz_packs"));
        sfz_dir = Some(target_dir.clone());
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        rt.block_on(async {
            let existing = list_sfz_packs_in_dir(&target_dir);
            for pack_id in [
                "rock-band",
                "vpo3-orchestra",
                "vsco2-orchestra",
                "meta-guitars-piano",
                "studio-drums",
                "salamander-grand",
            ] {
                let already = existing
                    .iter()
                    .any(|p| p.id == pack_id && p.status == SfzPackStatus::Installed);
                if already {
                    println!("[bench] SFZ pack '{pack_id}' already installed.");
                    continue;
                }
                println!("[bench] Installing Lean SFZ pack '{pack_id}'...");
                let cancel = Arc::new(AtomicBool::new(false));
                match install_sfz_pack_to_dir(
                    &target_dir,
                    pack_id,
                    SfzPackQuality::Lean,
                    cancel,
                    |ev| {
                        if let Some(line) = ev.log_line {
                            println!("[bench][sfz:{pack_id}] {line}");
                        }
                    },
                )
                .await
                {
                    Ok(item) => println!(
                        "[bench] Installed '{pack_id}' -> {} instruments",
                        item.instruments.len()
                    ),
                    Err(e) => eprintln!("[bench] Failed installing '{pack_id}': {e}"),
                }
            }
        });
    }

    let analysis = analyze_audio_file(&mix_wav).expect("analyze mix_wav");
    let bpm = if analysis.bpm > 0.0 {
        analysis.bpm
    } else {
        120.0
    };
    let db_sec = analysis.first_downbeat_sec;
    println!(
        "[bench] BPM={bpm:.2} Key={:?} FirstDownbeat={db_sec:.3}s",
        analysis.key
    );

    let mut collected_tracks: Vec<ParsedMidiTrack> = Vec::new();
    let mut is_electronic_trap = false;
    let mut is_808_sub = false;
    let drums_wav = stems_dir.join("drums.wav");
    if drums_wav.is_file() {
        let (samples, sr) = load_wav_mono(&drums_wav).expect("load drums.wav");
        let win = detect_drum_active_window(&samples, sr);
        println!("[bench] drum_active_window={win:?}");
        let rust_drums = transcribe_drum_stem_hybrid(&samples, sr, bpm, db_sec);
        is_electronic_trap = rust_drums.is_electronic_trap;
        println!(
            "[bench] Rust hybrid drums: {} hits (kick={}, snare/clap={}, hat={}, trap={is_electronic_trap})",
            rust_drums.notes.len(),
            rust_drums.kick_count,
            rust_drums.snare_clap_count,
            rust_drums.hat_count
        );

        let adtof_mid = stems_dir.join("adtof_isolated_drums.mid");
        let mut adtof_hits: Vec<TranscribedNote> = Vec::new();
        if adtof_mid.is_file() {
            let adtof_opts = MidiPostProcessOptions {
                target_bpm: Some(bpm.clamp(40.0, 240.0)),
                first_downbeat_sec: db_sec.max(0.0),
                min_note_duration_ms: 20.0,
                dedup_window_ms: 20.0,
                min_track_notes: 1,
                smart_bass_split: false,
                quantize_grid_beats: None,
            };
            if let Ok(ap) = parse_midi_file(&adtof_mid, &adtof_opts) {
                adtof_hits = ap.tracks.into_iter().flat_map(|t| t.notes).collect();
                println!("[bench] ADTOF isolated drums: {} hits", adtof_hits.len());
            }
        }

        let drums_env = AudioDynamicsEnvelope::from_samples(&samples, sr);
        let mut fused = fuse_hybrid_drums_with_env(
            &adtof_hits,
            &rust_drums.notes,
            &[],
            Some(&drums_env),
            bpm,
            db_sec,
            is_electronic_trap,
        );
        if let Some((w0, w1)) = win {
            let secs_per_beat = 60.0 / bpm.clamp(40.0, 240.0) as f64;
            fused.retain(|n| {
                let t_sec = n.start_beat * secs_per_beat + db_sec;
                t_sec >= (w0 - 0.15) && t_sec <= (w1 + 0.25)
            });
        }
        if !fused.is_empty() {
            let (bank, program, name, fx) = if is_electronic_trap {
                (
                    HARP_STUDIO_SYNTH_BANK,
                    STUDIO_TRAP_DRUMS_PROGRAM,
                    "Trap / 808 Drums",
                    "trap-808-drums",
                )
            } else {
                (128, 0, "Drum Kit", "cinematic-drums")
            };
            collected_tracks.push(ParsedMidiTrack {
                name: name.to_string(),
                preset: "drums".to_string(),
                is_drum: true,
                bank,
                program,
                suggested_fx_preset: Some(fx.to_string()),
                suggested_fx_params: None,
                sfz_instrument_id: None,
                default_sidechain_duck: 0,
                default_hall_send: 0,
                source_stem: Some("drums".to_string()),
                notes: fused,
                control_events: Vec::new(),
                default_volume: 86,
                default_pan: 0,
            });
        }
    }

    // 2. Bass stem
    let bass_wav = stems_dir.join("bass.wav");
    if bass_wav.is_file() {
        let (samples, sr) = load_wav_mono(&bass_wav).expect("load bass.wav");
        let prefer_discrete = !is_electronic_trap
            && collected_tracks
                .iter()
                .any(|t| t.is_drum && t.notes.len() >= 16);
        let bass_res = transcribe_bass_stem(&samples, sr, bpm, db_sec, prefer_discrete);
        is_808_sub = bass_res.is_808_sub;
        println!(
            "[bench] Rust 808 bass: {} notes, {} bends, is_808_sub={is_808_sub}",
            bass_res.notes.len(),
            bass_res.control_events.len()
        );
        if !bass_res.notes.is_empty() {
            let (bank, program, name, fx_preset, vol) = if is_808_sub {
                (
                    HARP_STUDIO_SYNTH_BANK,
                    STUDIO_808_BASS_PROGRAM,
                    "808 Sub Bass",
                    "sub-bass-glue",
                    82,
                )
            } else if bass_res.is_picked {
                (0, 34, "Picked Bass", "electric-bass-punch", 78)
            } else {
                (0, 33, "Finger Bass", "electric-bass-punch", 78)
            };
            collected_tracks.push(ParsedMidiTrack {
                name: name.to_string(),
                preset: "bass".to_string(),
                is_drum: false,
                bank,
                program,
                suggested_fx_preset: Some(fx_preset.to_string()),
                suggested_fx_params: None,
                sfz_instrument_id: None,
                default_sidechain_duck: 0,
                default_hall_send: 0,
                source_stem: Some("bass".to_string()),
                notes: bass_res.notes,
                control_events: bass_res.control_events,
                default_volume: vol,
                default_pan: 0,
            });
        }
    }

    let guitar_wav = stems_dir.join("guitar.wav");
    let guitar_timbre = if guitar_wav.is_file() {
        load_wav_mono(&guitar_wav)
            .map(|(s, sr)| classify_guitar_stem_timbre(&s, sr))
            .unwrap_or(GuitarTimbre::AcousticNylon)
    } else {
        GuitarTimbre::AcousticNylon
    };
    println!("[bench] Guitar timbre: {guitar_timbre:?}");

    // 3. Melodic stem MIDIs from YourMT3+
    for (stem_kind, mid_name, min_notes) in [
        ("guitar", "yourmt3_guitar.mid", 6usize),
        ("piano", "yourmt3_piano.mid", 6usize),
        ("other", "yourmt3_other.mid", 6usize),
        ("vocals", "yourmt3_vocals.mid", 12usize),
    ] {
        let mid_path = stems_dir.join(mid_name);
        if !mid_path.is_file() {
            continue;
        }
        let parse_opts = MidiPostProcessOptions {
            target_bpm: Some(bpm.clamp(40.0, 240.0)),
            first_downbeat_sec: db_sec.max(0.0),
            min_note_duration_ms: 35.0,
            dedup_window_ms: 25.0,
            min_track_notes: min_notes,
            smart_bass_split: false,
            quantize_grid_beats: None,
        };
        if let Ok(parsed) = parse_midi_file(&mid_path, &parse_opts) {
            let has_distorted_guitar_lead = stem_kind == "guitar"
                && guitar_timbre == GuitarTimbre::DistortedElectric
                && parsed.tracks.iter().any(|t| {
                    !t.is_drum && matches!(t.program, 24..=31 | 56..=67 | 80..=81)
                });
            for mut tr in parsed.tracks {
                if tr.is_drum || (stem_kind == "guitar" && tr.preset == "bass") {
                    continue;
                }
                if has_distorted_guitar_lead {
                    if matches!(tr.program, 24..=31 | 56..=67 | 80..=81) {
                        tr.program = 30;
                        tr.preset = "guitar".to_string();
                        tr.name = "Rock Electric Guitar".to_string();
                        tr.suggested_fx_preset = Some("rock-lead-amp".to_string());
                    } else {
                        continue;
                    }
                } else if stem_kind == "guitar"
                    && guitar_timbre == GuitarTimbre::AcousticNylon
                    && matches!(tr.program, 0..=7 | 24..=25)
                {
                    tr.program = 24;
                    tr.preset = "guitar".to_string();
                    tr.name = "Nylon Guitar".to_string();
                    tr.suggested_fx_preset = Some("nylon-oud-pluck".to_string());
                } else if stem_kind == "guitar"
                    && guitar_timbre == GuitarTimbre::CleanElectric
                    && matches!(tr.program, 0..=7 | 24..=28)
                {
                    tr.program = 27;
                    tr.preset = "guitar".to_string();
                    tr.name = "Clean Electric Guitar".to_string();
                    tr.suggested_fx_preset = Some("dreamy-guitar".to_string());
                } else if stem_kind == "guitar"
                    && guitar_timbre == GuitarTimbre::DistortedElectric
                    && matches!(tr.program, 0..=7 | 24..=31 | 56..=67 | 80..=81)
                {
                    tr.program = 30;
                    tr.preset = "guitar".to_string();
                    tr.name = "Rock Electric Guitar".to_string();
                    tr.suggested_fx_preset = Some("rock-lead-amp".to_string());
                } else if stem_kind == "piano" && !tr.name.to_ascii_lowercase().contains("bell") {
                    tr.name = format!("Piano / {}", tr.name);
                } else if stem_kind == "vocals" {
                    tr.name = format!("Lead / {}", tr.name);
                }
                tr.source_stem = Some(stem_kind.to_string());
                collected_tracks.push(tr);
            }
        }
    }

    // Optional Basic Pitch guitar fusion if basic_pitch_guitar.mid exists in stems_dir
    let bp_mid = stems_dir.join("basic_pitch_guitar.mid");
    if bp_mid.is_file() {
        let bp_opts = MidiPostProcessOptions {
            target_bpm: Some(bpm.clamp(40.0, 240.0)),
            first_downbeat_sec: db_sec.max(0.0),
            min_note_duration_ms: 30.0,
            dedup_window_ms: 20.0,
            min_track_notes: 4,
            smart_bass_split: false,
            quantize_grid_beats: None,
        };
        if let Ok(bp_parsed) = parse_midi_file(&bp_mid, &bp_opts) {
            if bp_parsed.tracks.iter().any(|t| !t.is_drum && !t.notes.is_empty()) {
                let mut ym_guitar = Vec::new();
                let mut others = Vec::new();
                for t in collected_tracks {
                    if !t.is_drum && t.source_stem.as_deref() == Some("guitar") {
                        ym_guitar.push(t);
                    } else {
                        others.push(t);
                    }
                }
                let fused_guitar = fuse_guitar_transcriptions(ym_guitar, &bp_parsed.tracks, bpm, guitar_timbre);
                println!("[bench] Fused Basic Pitch guitar -> {} track(s)", fused_guitar.len());
                collected_tracks = others;
                collected_tracks.extend(fused_guitar);
            }
        }
    }

    // Enhance with per-stem StemDynamicsMap profiling, bleed gating, cross-stem arbitration & Reference Auto-Mix
    let stem_paths_owned: Vec<(&str, PathBuf)> = ["drums", "bass", "guitar", "piano", "other", "vocals"]
        .into_iter()
        .map(|k| (k, stems_dir.join(format!("{k}.wav"))))
        .collect();
    let stem_refs: Vec<(&str, &Path)> = stem_paths_owned
        .iter()
        .map(|(k, p)| (*k, p.as_path()))
        .collect();
    let stem_map = StemDynamicsMap::from_mix_and_stems(&mix_wav, &stem_refs).expect("stem_map");
    let mut enhanced = enhance_ai_midi_tracks_with_stems(
        collected_tracks,
        &stem_map,
        bpm,
        db_sec,
        analysis.key.as_deref(),
    );

    let sfz_registry = Arc::new(SfzRegistry::new());
    if let Some(ref sdir) = sfz_dir {
        let installed = list_installed_sfz_instrument_ids(sdir);
        println!("[bench] Installed SFZ voices: {}", installed.len());
        apply_installed_sfz_routing(&mut enhanced, &installed, is_electronic_trap);
        for tr in &enhanced {
            if let Some(ref sfz_id) = tr.sfz_instrument_id {
                if let Some(entry) = resolve_sfz_instrument(sdir, sfz_id) {
                    match sfz_registry.get_or_load(
                        &entry.id,
                        &entry.name,
                        &entry.sfz_path,
                        &entry.pack_root,
                    ) {
                        Ok(inst) => println!(
                            "[bench] Loaded SFZ '{}' ({} regions, {:.1} MB RAM) -> track '{}'",
                            inst.id,
                            inst.regions.len(),
                            inst.approx_ram_bytes as f64 / 1_048_576.0,
                            tr.name
                        ),
                        Err(e) => eprintln!("[bench] SFZ load error for '{sfz_id}': {e}"),
                    }
                }
            }
        }
    }

    if let Some(threshold) = smart_hybrid_threshold {
        #[derive(Serialize)]
        struct SmartHybridStemReport {
            stem: String,
            mode: String,
            midi_name: Option<String>,
            note_count: usize,
            chroma_score: f32,
            onset_score: f32,
            dynamics_score: f32,
            fragmentation_penalty: f32,
            overall_score: f32,
            active_frame_ratio: f32,
        }
        #[derive(Serialize)]
        struct SmartHybridReport {
            bpm: f32,
            project_bpm: f32,
            key: Option<String>,
            first_downbeat_sec: f64,
            threshold: f32,
            rendered_duration_secs: f64,
            stems: Vec<SmartHybridStemReport>,
        }

        let sf = load_sf2(&sf2_path);
        let project_bpm = bpm.round();
        let mut hybrid_tracks: Vec<MixdownTrack> = Vec::new();
        let mut reports: Vec<SmartHybridStemReport> = Vec::new();
        println!(
            "[smart-hybrid] Evaluating 6 stems against threshold={threshold:.1}% (detected_bpm={bpm:.4}, project_bpm={project_bpm:.1})"
        );
        println!(
            "[smart-hybrid] {:<8} | {:>6} | {:>6} | {:>6} | {:>6} | {:>7} | {:<10} | notes",
            "stem", "chroma", "onset", "dyn", "frag", "overall", "mode"
        );

        for (idx, kind) in ["drums", "bass", "vocals", "guitar", "piano", "other"]
            .iter()
            .enumerate()
        {
            let wav_path = stems_dir.join(format!("{kind}.wav"));
            if !wav_path.is_file() {
                continue;
            }
            let (samples, sr) = load_wav_mono(&wav_path).expect("load stem wav");
            let total_secs = samples.len() as f64 / sr.max(1) as f64;
            let trim_start_secs = if db_sec > 0.005 && db_sec < total_secs - 0.25 {
                db_sec
            } else {
                0.0
            };
            let duration_secs = (total_secs - trim_start_secs).max(0.1);
            let bus = idx as u8;

            let stem_candidates: Vec<ParsedMidiTrack> = enhanced
                .iter()
                .filter(|t| t.source_stem.as_deref() == Some(*kind))
                .cloned()
                .collect();

            let primary = select_primary_stem_midi_track(kind, stem_candidates);
            let (score, use_midi) = if let Some(ref tr) = primary {
                let preview = render_stem_midi_preview_mono(
                    tr,
                    bpm,
                    duration_secs,
                    PREVIEW_SAMPLE_RATE,
                    Some(Arc::clone(&sf)),
                    Some(Arc::clone(&sfz_registry)),
                );
                let s = score_stem_midi_against_wav(
                    kind,
                    &samples,
                    sr,
                    trim_start_secs,
                    &preview,
                    PREVIEW_SAMPLE_RATE,
                    tr,
                    bpm,
                );
                (s, s.should_use_midi(kind, threshold))
            } else {
                (
                    project_harp_lib::audio::stem_scorer::StemConfidenceScore::zero(),
                    false,
                )
            };

            let mode_str = if use_midi { "MIDI" } else { "Audio Stem" };
            let note_count = primary.as_ref().map(|t| t.notes.len()).unwrap_or(0);
            println!(
                "[smart-hybrid] {:<8} | {:>6.2} | {:>6.2} | {:>6.2} | {:>6.2} | {:>7.2} | {:<10} | {}",
                kind,
                score.chroma_score,
                score.onset_score,
                score.dynamics_score,
                score.fragmentation_penalty,
                score.overall_score,
                mode_str,
                note_count
            );

            if use_midi {
                let tr = primary.as_ref().expect("primary exists when use_midi");
                let notes = tr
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
                    .collect();
                let control_events = tr
                    .control_events
                    .iter()
                    .map(|c| ScheduledControlEvent {
                        channel: bus,
                        beat: c.beat,
                        kind: c.kind,
                    })
                    .collect();
                hybrid_tracks.push(MixdownTrack {
                    bus,
                    volume: tr.default_volume as f32,
                    pan: tr.default_pan as f32,
                    muted: false,
                    solo: false,
                    fx: tr
                        .suggested_fx_params
                        .clone()
                        .unwrap_or_else(|| fx_from_preset_id(tr.suggested_fx_preset.as_deref())),
                    sfz_instrument_id: tr.sfz_instrument_id.clone(),
                    sidechain_duck: tr.default_sidechain_duck as f32 / 100.0,
                    hall_send: tr.default_hall_send as f32 / 100.0,
                    notes,
                    control_events,
                    audio_clips: Vec::new(),
                });
            } else {
                hybrid_tracks.push(MixdownTrack {
                    bus,
                    volume: 85.0,
                    pan: 0.0,
                    muted: false,
                    solo: false,
                    fx: FxParams::default(),
                    sfz_instrument_id: None,
                    sidechain_duck: 0.0,
                    hall_send: 0.0,
                    notes: Vec::new(),
                    control_events: Vec::new(),
                    audio_clips: vec![ScheduledAudioClipInput {
                        clip_id: format!("clip-{kind}"),
                        file_path: wav_path.to_string_lossy().to_string(),
                        start_beat: 0.0,
                        trim_start_secs,
                        duration_secs,
                        gain: 1.0,
                        track_bus: bus,
                        original_bpm: Some(bpm),
                        sync_to_bpm: true,
                        pitch_semitones: 0.0,
                    }],
                });
            }

            reports.push(SmartHybridStemReport {
                stem: (*kind).to_string(),
                mode: mode_str.to_string(),
                midi_name: primary.as_ref().map(|t| t.name.clone()),
                note_count,
                chroma_score: score.chroma_score,
                onset_score: score.onset_score,
                dynamics_score: score.dynamics_score,
                fragmentation_penalty: score.fragmentation_penalty,
                overall_score: score.overall_score,
                active_frame_ratio: score.active_frame_ratio,
            });
        }

        let out_wav = out_dir.join("generated_hybrid.wav");
        let req = MixdownRequest {
            bpm: project_bpm,
            master_volume: 88.0,
            bitrate_kbps: Some(320),
            tracks: hybrid_tracks,
        };
        let rendered_duration_secs = render_mixdown_to_wav_with_sfz(
            &req,
            Some(sf),
            Some(sfz_registry),
            None,
            &out_wav,
            48_000,
            |pct| {
                if pct % 25 == 0 {
                    println!("[smart-hybrid] rendering {pct}%");
                }
            },
        )
        .expect("render smart hybrid mixdown");

        print_audio_gates(&out_wav, &mix_wav, 0, 0, 0);
        let report = SmartHybridReport {
            bpm,
            project_bpm,
            key: analysis.key,
            first_downbeat_sec: db_sec,
            threshold,
            rendered_duration_secs,
            stems: reports,
        };
        let json = serde_json::to_string_pretty(&report).expect("serialize smart hybrid report");
        std::fs::write(out_dir.join("smart_hybrid_summary.json"), json)
            .expect("write smart hybrid summary");
        println!("[smart-hybrid] Done! Wrote {}", out_wav.display());
        return;
    }

    let beats_per_sec = bpm as f64 / 60.0;
    let count_in_secs = |tr: &ParsedMidiTrack, s0: f64, s1: f64| -> usize {
        tr.notes
            .iter()
            .filter(|n| {
                let t = n.start_beat / beats_per_sec + db_sec;
                t >= s0 && t <= s1
            })
            .count()
    };

    let song_end_sec = enhanced
        .iter()
        .flat_map(|t| t.notes.iter())
        .map(|n| (n.start_beat + n.duration_beats) / beats_per_sec + db_sec)
        .fold(0.0f64, f64::max);

    let mut drum_hits_0_15s = 0usize;
    let mut drum_hits_16_33s = 0usize;
    let mut drum_hits_34_47s = 0usize;
    let mut drum_hits_48_78s = 0usize;
    let mut intro_melodic_notes_0_15s = 0usize;
    let mut outro_melodic_notes_last_20s = 0usize;
    let mut pitch_bend_events = 0usize;
    let mut stuck_pitch_bends = 0usize;
    let mut poly_overlap_bends = 0usize;
    let mut sax_tracks = 0usize;
    let mut total_notes = 0usize;
    let mut track_summaries = Vec::new();
    let mut mix_tracks = Vec::new();

    for (idx, tr) in enhanced.iter().enumerate() {
        let bus = (idx % 32) as u8;
        total_notes += tr.notes.len();
        pitch_bend_events += tr
            .control_events
            .iter()
            .filter(|c| matches!(c.kind, project_harp_lib::audio::sequencer::ControlEventKind::PitchBend { .. }))
            .count();
        if !tr.is_drum {
            let mut last_bend = 8192u16;
            for ev in &tr.control_events {
                if let project_harp_lib::audio::sequencer::ControlEventKind::PitchBend { value } = ev.kind {
                    last_bend = value;
                    if value != 8192 {
                        let active_cnt = tr
                            .notes
                            .iter()
                            .filter(|n| n.start_beat <= ev.beat + 1e-4 && ev.beat < n.start_beat + n.duration_beats - 0.005)
                            .count();
                        if active_cnt >= 2 {
                            poly_overlap_bends += 1;
                        }
                    }
                }
            }
            if last_bend != 8192 {
                stuck_pitch_bends += 1;
            }
            for n in &tr.notes {
                let mut cur_bend = 8192u16;
                for ev in &tr.control_events {
                    if ev.beat < n.start_beat - 1e-6 {
                        if let project_harp_lib::audio::sequencer::ControlEventKind::PitchBend { value } = ev.kind {
                            cur_bend = value;
                        }
                    }
                }
                if cur_bend != 8192 {
                    stuck_pitch_bends += 1;
                }
            }
        }
        if tr.is_drum {
            drum_hits_0_15s += count_in_secs(tr, 0.0, 15.0);
            drum_hits_16_33s += count_in_secs(tr, 16.0, 33.0);
            drum_hits_34_47s += count_in_secs(tr, 34.0, 47.0);
            drum_hits_48_78s += count_in_secs(tr, 48.0, 78.0);
        } else {
            intro_melodic_notes_0_15s += count_in_secs(tr, 0.0, 15.0);
            outro_melodic_notes_last_20s += count_in_secs(tr, (song_end_sec - 20.0).max(0.0), song_end_sec + 1.0);
            if matches!(tr.program, 64..=67) {
                sax_tracks += 1;
            }
        }
        track_summaries.push(TrackSummary {
            name: tr.name.clone(),
            preset: tr.preset.clone(),
            is_drum: tr.is_drum,
            bank: tr.bank,
            program: tr.program,
            fx_preset: tr.suggested_fx_preset.clone(),
            sfz_instrument_id: tr.sfz_instrument_id.clone(),
            volume: tr.default_volume,
            pan: tr.default_pan,
            note_count: tr.notes.len(),
            control_event_count: tr.control_events.len(),
            verse_1_notes: count_in_secs(tr, 16.0, 33.0),
            drop_1_notes: count_in_secs(tr, 48.0, 78.0),
        });

        let notes = tr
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
            .collect();
        let control_events = tr
            .control_events
            .iter()
            .map(|c| ScheduledControlEvent {
                channel: bus,
                beat: c.beat,
                kind: c.kind,
            })
            .collect();

        mix_tracks.push(MixdownTrack {
            bus,
            volume: tr.default_volume as f32,
            pan: tr.default_pan as f32,
            muted: false,
            solo: false,
            fx: tr
                .suggested_fx_params
                .clone()
                .unwrap_or_else(|| fx_from_preset_id(tr.suggested_fx_preset.as_deref())),
            sfz_instrument_id: tr.sfz_instrument_id.clone(),
            sidechain_duck: tr.default_sidechain_duck as f32 / 100.0,
            hall_send: tr.default_hall_send as f32 / 100.0,
            notes,
            control_events,
            audio_clips: Vec::new(),
        });
    }

    let sf = load_sf2(&sf2_path);
    let out_wav = out_dir.join("rendered_pure_midi.wav");
    let req = MixdownRequest {
        bpm,
        master_volume: 88.0,
        bitrate_kbps: Some(256),
        tracks: mix_tracks,
    };
    let rendered_duration_secs = render_mixdown_to_wav_with_sfz(
        &req,
        Some(sf),
        Some(sfz_registry),
        None,
        &out_wav,
        48_000,
        |pct| {
            if pct % 20 == 0 {
                println!("[bench] rendering {pct}%");
            }
        },
    )
    .expect("render_mixdown_to_wav_with_sfz");

    print_audio_gates(
        &out_wav,
        &mix_wav,
        drum_hits_0_15s,
        stuck_pitch_bends,
        poly_overlap_bends,
    );

    let summary = BenchSummary {
        bpm,
        key: analysis.key,
        first_downbeat_sec: db_sec,
        rendered_duration_secs,
        is_electronic_trap_drums: is_electronic_trap,
        is_808_sub_bass: is_808_sub,
        guitar_timbre: format!("{guitar_timbre:?}"),
        total_notes,
        pitch_bend_events,
        stuck_pitch_bends,
        poly_overlap_bends,
        drum_hits_0_15s,
        drum_hits_16_33s,
        drum_hits_34_47s,
        drum_hits_48_78s,
        intro_melodic_notes_0_15s,
        outro_melodic_notes_last_20s,
        saxophone_tracks: sax_tracks,
        tracks: track_summaries,
    };
    let json = serde_json::to_string_pretty(&summary).expect("serialize summary");
    std::fs::write(out_dir.join("tracks_summary.json"), json).expect("write summary");
    println!("[bench] Done! Wrote {}", out_wav.display());
}
