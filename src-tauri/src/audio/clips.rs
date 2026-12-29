//! Lock-free timeline audio clip player, one-shot/region WAV preview player,
//! WAV loader, waveform peak extractor, and latency-offset alignment math.

use serde::Deserialize;
use std::path::Path;
use std::sync::Arc;

/// Metadata sent from the frontend when syncing timeline audio clips to Rust.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScheduledAudioClipInput {
    #[serde(default)]
    pub clip_id: String,
    pub file_path: String,
    pub start_beat: f64,
    pub trim_start_secs: f64,
    pub duration_secs: f64,
    #[serde(default)]
    pub loop_total_secs: Option<f64>,
    #[serde(default)]
    pub loop_phase_offset_secs: f64,
    #[serde(default)]
    pub fade_in_secs: f64,
    #[serde(default)]
    pub fade_out_secs: f64,
    pub gain: f32,
    #[serde(default)]
    pub track_bus: u8,
    #[serde(default)]
    pub original_bpm: Option<f32>,
    #[serde(default)]
    pub sync_to_bpm: bool,
    #[serde(default)]
    pub pitch_semitones: f32,
}

impl ScheduledAudioClipInput {
    /// Returns `clip_id` when present, falling back to `file_path` for legacy callers.
    #[inline]
    pub fn resolved_clip_id(&self) -> &str {
        if self.clip_id.is_empty() {
            &self.file_path
        } else {
            &self.clip_id
        }
    }

    /// Returns total played source duration (including any loop iterations).
    #[inline]
    pub fn effective_total_secs(&self) -> f64 {
        match self.loop_total_secs {
            Some(total) if total.is_finite() && total > 0.0 => total,
            _ => {
                if self.duration_secs.is_finite() {
                    self.duration_secs.max(0.0)
                } else {
                    0.0
                }
            }
        }
    }
}

/// Computes an equal-power (quarter-sine) fade gain in `[0.0, 1.0]` at position `pos`
/// within a clip of `total_len`. If `fade_in + fade_out > total_len`, both fade durations
/// are proportionally normalized so the curve stays smooth and finite.
#[inline]
pub fn equal_power_fade_gain(pos: f64, total_len: f64, fade_in: f64, fade_out: f64) -> f32 {
    if !pos.is_finite() || !total_len.is_finite() || total_len <= 1e-9 {
        return 1.0;
    }
    let mut fi = if fade_in.is_finite() {
        fade_in.max(0.0)
    } else {
        0.0
    };
    let mut fo = if fade_out.is_finite() {
        fade_out.max(0.0)
    } else {
        0.0
    };
    if fi <= 1e-9 && fo <= 1e-9 {
        return 1.0;
    }
    let sum = fi + fo;
    if sum > total_len {
        let scale = total_len / sum;
        fi *= scale;
        fo *= scale;
    }
    let clamped_pos = pos.clamp(0.0, total_len);
    let mut gain = 1.0f64;
    if fi > 1e-9 && clamped_pos < fi {
        let t = (clamped_pos / fi).clamp(0.0, 1.0);
        gain *= (t * std::f64::consts::FRAC_PI_2).sin();
    }
    if fo > 1e-9 {
        let rem = total_len - clamped_pos;
        if rem < fo {
            let t = (rem / fo).clamp(0.0, 1.0);
            gain *= (t * std::f64::consts::FRAC_PI_2).sin();
        }
    }
    if gain.is_finite() {
        gain.clamp(0.0, 1.0) as f32
    } else {
        1.0
    }
}

/// Result of preparing (and optionally time-stretching / pitch-shifting) an audio clip
/// for timeline playback or offline mixdown.
#[derive(Debug, Clone)]
pub struct StretchedClipResult {
    pub samples: Arc<Vec<f32>>,
    pub sample_rate: u32,
    pub tempo_rate: f64,
    pub playback_trim_start_secs: f64,
    pub playback_duration_secs: f64,
}

/// Computes the effective tempo rate (`project_bpm / original_bpm`) for a clip.
/// Returns `1.0` when `sync_to_bpm` is false or `original_bpm` is missing/invalid.
#[inline]
pub fn effective_tempo_rate(
    original_bpm: Option<f32>,
    sync_to_bpm: bool,
    project_bpm: f32,
) -> f64 {
    if !sync_to_bpm {
        return 1.0;
    }
    let Some(orig) = original_bpm else {
        return 1.0;
    };
    if !orig.is_finite() || orig <= 1.0 || !project_bpm.is_finite() || project_bpm <= 1.0 {
        return 1.0;
    }
    (project_bpm as f64 / orig as f64).clamp(0.25, 4.0)
}

/// Computes a clip's visual & musical duration in timeline beats.
/// When `sync_to_bpm` is enabled with a valid `original_bpm`, the clip stays locked
/// to its original beat count regardless of `project_bpm`.
#[inline]
pub fn clip_duration_beats(
    duration_secs: f64,
    original_bpm: Option<f32>,
    sync_to_bpm: bool,
    project_bpm: f32,
) -> f64 {
    let ref_bpm = if sync_to_bpm {
        match original_bpm {
            Some(orig) if orig.is_finite() && orig > 1.0 => orig as f64,
            _ => (project_bpm as f64).max(1.0),
        }
    } else {
        (project_bpm as f64).max(1.0)
    };
    duration_secs.max(0.0) * (ref_bpm / 60.0)
}

/// Returns `(applied_tempo, safe_pitch, needs_dsp)` after clamping to `timestretch` bounds.
/// Used by both `stretch_clip_samples` and `StretchCache` so disk hits know the exact applied tempo.
pub fn resolve_stretch_params(tempo_rate: f64, pitch_semitones: f32) -> (f64, f64, bool) {
    let safe_pitch = if pitch_semitones.is_finite() {
        (pitch_semitones as f64).clamp(-12.0, 12.0)
    } else {
        0.0
    };
    let clamped_tempo = match timestretch::PitchRatio::from_semitones(safe_pitch) {
        Ok(pitch_ratio) => {
            let (min_t, max_t) = pitch_ratio.tempo_bounds();
            tempo_rate.clamp(min_t.get().max(0.25), max_t.get().min(4.0))
        }
        Err(_) => tempo_rate.clamp(0.25, 4.0),
    };
    let needs_stretch = (clamped_tempo - 1.0).abs() >= 0.0001;
    let needs_pitch = safe_pitch.abs() >= 0.01;
    let applied_tempo = if needs_stretch || needs_pitch {
        clamped_tempo
    } else {
        1.0
    };
    (applied_tempo, safe_pitch, needs_stretch || needs_pitch)
}

/// Renders pitch-preserving time-stretching and/or semitone pitch-shifting using the
/// `timestretch` crate (`Backend::Portable`). Short-circuits with zero allocation when
/// `tempo_rate ≈ 1.0` and `pitch_semitones ≈ 0.0`.
pub fn stretch_clip_samples(
    source_samples: &Arc<Vec<f32>>,
    sample_rate: u32,
    tempo_rate: f64,
    pitch_semitones: f32,
) -> Result<(Arc<Vec<f32>>, f64), String> {
    let (clamped_tempo, safe_pitch, needs_dsp) = resolve_stretch_params(tempo_rate, pitch_semitones);
    if !needs_dsp || source_samples.is_empty() {
        return Ok((Arc::clone(source_samples), 1.0));
    }

    let pitch_ratio = timestretch::PitchRatio::from_semitones(safe_pitch)
        .map_err(|e| format!("Invalid pitch ratio ({safe_pitch} st): {e}"))?;
    let needs_pitch = safe_pitch.abs() >= 0.01;

    let tempo = timestretch::TempoRate::new(clamped_tempo)
        .map_err(|e| format!("Invalid tempo rate ({clamped_tempo}): {e}"))?;

    let parameters = if needs_pitch {
        timestretch::Parameters {
            tempo,
            pitch: pitch_ratio,
            ..timestretch::Parameters::default()
        }
    } else {
        timestretch::Parameters::keylock(tempo)
    };

    let safe_sr = sample_rate.clamp(32_000, 192_000);
    let config = timestretch::SessionConfig {
        source_sample_rate: safe_sr,
        output_sample_rate: safe_sr,
        channels: 1,
        backend: timestretch::Backend::Portable,
        parameters,
        ..timestretch::SessionConfig::default()
    };

    // Ensure finite inputs so timestretch never rejects NaN/Inf samples.
    let mut rendered = if source_samples.iter().all(|s| s.is_finite()) {
        timestretch::render(source_samples.as_slice(), config)
    } else {
        let clean: Vec<f32> = source_samples
            .iter()
            .map(|&s| if s.is_finite() { s } else { 0.0 })
            .collect();
        timestretch::render(&clean, config)
    }
    .map_err(|e| format!("Time-stretch render failed: {e}"))?;

    for s in &mut rendered.samples {
        if !s.is_finite() {
            *s = 0.0;
        }
    }

    Ok((Arc::new(rendered.samples), clamped_tempo))
}

/// Prepares a clip's stretched audio buffer and scaled trim/duration bounds for playback.
#[allow(clippy::too_many_arguments)]
pub fn prepare_stretched_clip(
    source_samples: &Arc<Vec<f32>>,
    sample_rate: u32,
    trim_start_secs: f64,
    duration_secs: f64,
    original_bpm: Option<f32>,
    sync_to_bpm: bool,
    pitch_semitones: f32,
    project_bpm: f32,
) -> StretchedClipResult {
    let raw_tempo = effective_tempo_rate(original_bpm, sync_to_bpm, project_bpm);
    match stretch_clip_samples(source_samples, sample_rate, raw_tempo, pitch_semitones) {
        Ok((samples, applied_tempo)) => StretchedClipResult {
            samples,
            sample_rate,
            tempo_rate: applied_tempo,
            playback_trim_start_secs: trim_start_secs / applied_tempo,
            playback_duration_secs: duration_secs / applied_tempo,
        },
        Err(_) => StretchedClipResult {
            samples: Arc::clone(source_samples),
            sample_rate,
            tempo_rate: 1.0,
            playback_trim_start_secs: trim_start_secs,
            playback_duration_secs: duration_secs,
        },
    }
}

/// Ready-to-render audio clip owned by the real-time audio callback.
#[derive(Debug, Clone)]
pub struct ScheduledAudioClip {
    pub samples: Arc<Vec<f32>>,
    pub sample_rate: u32,
    pub start_beat: f64,
    pub trim_start_secs: f64,
    /// Total played duration in stretched playback seconds (including all loop iterations).
    pub duration_secs: f64,
    /// Single-iteration source length in stretched playback seconds.
    pub loop_unit_secs: f64,
    /// Initial phase offset into the loop unit (used when splitting a looped clip mid-iteration).
    pub loop_phase_offset_secs: f64,
    pub fade_in_secs: f64,
    pub fade_out_secs: f64,
    pub gain: f32,
    pub track_bus: u8,
}

/// Mixes recorded/FX `.wav` clips in sample-accurate sync with the timeline playhead,
/// isolated per `track_bus` so per-track FX chains apply cleanly.
/// Zero heap allocations and zero locks inside `render_bus_chunk`.
pub struct AudioClipPlayer {
    clips: Vec<ScheduledAudioClip>,
}

impl AudioClipPlayer {
    pub fn new() -> Self {
        Self { clips: Vec::new() }
    }

    pub fn replace_clips(&mut self, clips: Vec<ScheduledAudioClip>) -> Vec<ScheduledAudioClip> {
        std::mem::replace(&mut self.clips, clips)
    }

    /// Renders all clips assigned to `track_bus` into `left`/`right`, returning `true`
    /// if any clip on that bus contributed samples.
    #[inline]
    pub fn render_bus_chunk(
        &self,
        track_bus: u8,
        start_beat: f64,
        bpm: f32,
        output_sample_rate: f32,
        left: &mut [f32],
        right: &mut [f32],
    ) -> bool {
        if self.clips.is_empty() || left.is_empty() {
            return false;
        }

        let frames = left.len().min(right.len());
        let bpm_f64 = (bpm as f64).max(1.0);
        let secs_per_beat = 60.0 / bpm_f64;
        let beat_step = bpm_f64 / (60.0 * (output_sample_rate as f64).max(1.0));
        let chunk_beats = beat_step * (frames as f64);

        const EDGE_FADE_SECS: f64 = 0.0025;
        let mut rendered_any = false;

        for clip in &self.clips {
            if clip.track_bus != track_bus
                || clip.samples.is_empty()
                || clip.duration_secs <= 0.0
                || clip.gain <= 0.0001
            {
                continue;
            }

            let chunk_start_rel = (start_beat - clip.start_beat) * secs_per_beat;
            let chunk_end_rel = (start_beat + chunk_beats - clip.start_beat) * secs_per_beat;
            if chunk_end_rel <= 0.0 || chunk_start_rel >= clip.duration_secs {
                continue;
            }

            let src_sr = clip.sample_rate.max(1) as f64;
            let sample_len = clip.samples.len();
            let is_looping = clip.loop_unit_secs > 1e-6
                && (clip.duration_secs > clip.loop_unit_secs + 1e-6
                    || clip.loop_phase_offset_secs.abs() > 1e-6);
            rendered_any = true;

            for i in 0..frames {
                let rel_secs =
                    (start_beat + beat_step * (i as f64) - clip.start_beat) * secs_per_beat;
                if rel_secs < 0.0 || rel_secs >= clip.duration_secs {
                    continue;
                }

                let iter_secs = if is_looping {
                    (rel_secs + clip.loop_phase_offset_secs).rem_euclid(clip.loop_unit_secs)
                } else {
                    rel_secs
                };

                let src_secs = iter_secs + clip.trim_start_secs;
                if src_secs < 0.0 {
                    continue;
                }

                let src_pos = src_secs * src_sr;
                let idx = src_pos as usize;
                if idx >= sample_len {
                    continue;
                }

                let frac = (src_pos - (idx as f64)) as f32;
                let s0 = clip.samples[idx];
                let s1 = if idx + 1 < sample_len {
                    clip.samples[idx + 1]
                } else {
                    s0
                };
                let mut sample = s0 + (s1 - s0) * frac;

                // Subtle 2.5ms anti-click seam ramp on loop iteration boundaries when looping.
                if is_looping {
                    if iter_secs < EDGE_FADE_SECS {
                        sample *= (iter_secs / EDGE_FADE_SECS).clamp(0.0, 1.0) as f32;
                    } else {
                        let iter_rem = clip.loop_unit_secs - iter_secs;
                        if iter_rem < EDGE_FADE_SECS {
                            sample *= (iter_rem / EDGE_FADE_SECS).clamp(0.0, 1.0) as f32;
                        }
                    }
                }

                // Subtle 2.5ms anti-click edge ramp on outer clip boundaries when no user fade covers them.
                if clip.fade_in_secs < EDGE_FADE_SECS && rel_secs < EDGE_FADE_SECS {
                    sample *= (rel_secs / EDGE_FADE_SECS).clamp(0.0, 1.0) as f32;
                }
                let remaining = clip.duration_secs - rel_secs;
                if clip.fade_out_secs < EDGE_FADE_SECS && remaining < EDGE_FADE_SECS {
                    sample *= (remaining / EDGE_FADE_SECS).clamp(0.0, 1.0) as f32;
                }

                // User equal-power fade-in / fade-out envelope across the full clip span.
                if clip.fade_in_secs > 1e-6 || clip.fade_out_secs > 1e-6 {
                    sample *= equal_power_fade_gain(
                        rel_secs,
                        clip.duration_secs,
                        clip.fade_in_secs,
                        clip.fade_out_secs,
                    );
                }

                let out = sample * clip.gain;
                left[i] += out;
                right[i] += out;
            }
        }

        rendered_any
    }

    /// Convenience helper rendering all buses together (used in unit tests).
    #[cfg(test)]
    pub fn render_chunk(
        &self,
        start_beat: f64,
        bpm: f32,
        output_sample_rate: f32,
        left: &mut [f32],
        right: &mut [f32],
    ) {
        for bus in 0..16u8 {
            self.render_bus_chunk(bus, start_beat, bpm, output_sample_rate, left, right);
        }
    }
}

impl Default for AudioClipPlayer {
    fn default() -> Self {
        Self::new()
    }
}

/// Lock-free command to audition an extracted or FX library WAV clip.
pub enum PreviewCommand {
    Play {
        samples: Arc<Vec<f32>>,
        sample_rate: u32,
        start_secs: f64,
        end_secs: f64,
        gain: f32,
    },
    Stop,
}

/// Zero-allocation one-shot/region WAV preview player inside the real-time audio callback.
pub struct PreviewPlayer {
    active: bool,
    samples: Option<Arc<Vec<f32>>>,
    sample_rate: f64,
    pos_secs: f64,
    end_secs: f64,
    gain: f32,
}

impl PreviewPlayer {
    pub fn new() -> Self {
        Self {
            active: false,
            samples: None,
            sample_rate: 48_000.0,
            pos_secs: 0.0,
            end_secs: 0.0,
            gain: 0.9,
        }
    }

    pub fn apply(&mut self, cmd: PreviewCommand) -> Option<Arc<Vec<f32>>> {
        match cmd {
            PreviewCommand::Play {
                samples,
                sample_rate,
                start_secs,
                end_secs,
                gain,
            } => {
                let sr = (sample_rate.max(1)) as f64;
                let max_secs = samples.len() as f64 / sr;
                let s = start_secs.clamp(0.0, max_secs);
                let e = end_secs.clamp(s, max_secs);
                if e - s < 0.005 {
                    self.active = false;
                    return Some(samples);
                }
                let old = self.samples.replace(samples);
                self.sample_rate = sr;
                self.pos_secs = s;
                self.end_secs = e;
                self.gain = gain.clamp(0.0, 1.5);
                self.active = true;
                old
            }
            PreviewCommand::Stop => {
                self.active = false;
                None
            }
        }
    }

    #[inline]
    pub fn next_sample(&mut self, output_sample_rate: f32) -> f32 {
        if !self.active {
            return 0.0;
        }
        let Some(ref buf) = self.samples else {
            self.active = false;
            return 0.0;
        };
        if self.pos_secs >= self.end_secs || buf.is_empty() {
            self.active = false;
            return 0.0;
        }

        let src_pos = self.pos_secs * self.sample_rate;
        let idx = src_pos as usize;
        if idx >= buf.len() {
            self.active = false;
            return 0.0;
        }

        let frac = (src_pos - (idx as f64)) as f32;
        let s0 = buf[idx];
        let s1 = if idx + 1 < buf.len() {
            buf[idx + 1]
        } else {
            s0
        };
        let sample = (s0 + (s1 - s0) * frac) * self.gain;

        self.pos_secs += 1.0 / (output_sample_rate.max(1.0) as f64);
        sample
    }
}

impl Default for PreviewPlayer {
    fn default() -> Self {
        Self::new()
    }
}

/// Applies a user-configured latency offset in milliseconds to a newly recorded clip.
/// Negative offsets pull the recording earlier (compensating for input/output delay);
/// positive offsets nudge it later. If shifted earlier than beat 0, the leading audio is trimmed.
pub fn apply_latency_offset(
    raw_start_beat: f64,
    total_duration_secs: f64,
    latency_offset_ms: f64,
    bpm: f32,
) -> (f64, f64, f64) {
    let safe_dur = total_duration_secs.max(0.05);
    let clamped_offset_ms = latency_offset_ms.clamp(-500.0, 500.0);
    let bpm_f64 = (bpm as f64).max(1.0);
    let offset_beats = (clamped_offset_ms / 1000.0) * (bpm_f64 / 60.0);
    let shifted = raw_start_beat + offset_beats;

    if shifted < 0.0 {
        let trim_beats = -shifted;
        let max_trim = (safe_dur - 0.05).max(0.0);
        let trim_secs = (trim_beats * 60.0 / bpm_f64).clamp(0.0, max_trim);
        let visible_dur = (safe_dur - trim_secs).max(0.05);
        (0.0, trim_secs, visible_dur)
    } else {
        (shifted, 0.0, safe_dur)
    }
}

/// Downsamples a mono sample slice into `bucket_count` peak amplitudes (`0.0..=1.0`)
/// for crisp waveform rendering at any timeline zoom level.
pub fn compute_waveform_peaks(samples: &[f32], bucket_count: usize) -> Vec<f32> {
    if samples.is_empty() || bucket_count == 0 {
        return Vec::new();
    }
    let count = bucket_count.min(samples.len()).max(1);
    let mut peaks = Vec::with_capacity(count);
    let step = samples.len() as f64 / count as f64;

    for i in 0..count {
        let start = (i as f64 * step).floor() as usize;
        let end = (((i + 1) as f64 * step).ceil() as usize)
            .max(start + 1)
            .min(samples.len());
        let mut peak = 0.0f32;
        for &s in &samples[start..end] {
            let a = s.abs();
            if a > peak {
                peak = a;
            }
        }
        peaks.push(peak.min(1.0));
    }

    peaks
}

/// Decodes a non-WAV audio file (`.flac`, `.ogg`, etc.) to mono `f32` samples via `symphonia`.
fn decode_audio_mono_symphonia(path: &Path) -> Result<(Vec<f32>, u32), String> {
    use symphonia::core::audio::SampleBuffer;
    use symphonia::core::codecs::{DecoderOptions, CODEC_TYPE_NULL};
    use symphonia::core::errors::Error as SymphoniaError;
    use symphonia::core::formats::FormatOptions;
    use symphonia::core::io::MediaSourceStream;
    use symphonia::core::meta::MetadataOptions;
    use symphonia::core::probe::Hint;

    let file = std::fs::File::open(path)
        .map_err(|e| format!("Failed to open audio file {:?}: {e}", path))?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }

    let probed = symphonia::default::get_probe()
        .format(
            &hint,
            mss,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )
        .map_err(|e| format!("Failed probing audio file {:?}: {e}", path))?;

    let mut format = probed.format;
    let track = format
        .tracks()
        .iter()
        .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
        .ok_or_else(|| format!("No decodable audio track in {:?}", path))?;
    let track_id = track.id;
    let mut sample_rate = track.codec_params.sample_rate.unwrap_or(44_100).max(1);
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|e| format!("Failed creating decoder for {:?}: {e}", path))?;

    let mut mono = Vec::new();
    let mut sample_buf: Option<SampleBuffer<f32>> = None;

    loop {
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(SymphoniaError::IoError(ref err))
                if err.kind() == std::io::ErrorKind::UnexpectedEof =>
            {
                break;
            }
            Err(SymphoniaError::ResetRequired) => {
                decoder.reset();
                continue;
            }
            Err(e) => {
                if !mono.is_empty() {
                    break;
                }
                return Err(format!("Failed decoding audio {:?}: {e}", path));
            }
        };
        if packet.track_id() != track_id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(d) => d,
            Err(SymphoniaError::DecodeError(_)) => continue,
            Err(SymphoniaError::IoError(ref err))
                if err.kind() == std::io::ErrorKind::UnexpectedEof =>
            {
                break;
            }
            Err(e) => {
                if !mono.is_empty() {
                    break;
                }
                return Err(format!("Failed decoding packet in {:?}: {e}", path));
            }
        };

        let spec = *decoded.spec();
        sample_rate = spec.rate.max(1);
        let ch = spec.channels.count().max(1);
        let need_new = sample_buf
            .as_ref()
            .map(|b| b.capacity() < decoded.capacity())
            .unwrap_or(true);
        if need_new {
            sample_buf = Some(SampleBuffer::<f32>::new(decoded.capacity() as u64, spec));
        }
        let Some(buf) = sample_buf.as_mut() else {
            continue;
        };
        buf.copy_interleaved_ref(decoded);
        let samples = buf.samples();
        if ch == 1 {
            mono.extend(samples.iter().map(|&s| {
                if s.is_finite() {
                    s.clamp(-1.0, 1.0)
                } else {
                    0.0
                }
            }));
        } else {
            let inv = 1.0 / (ch as f32);
            for frame in samples.chunks_exact(ch) {
                let mut sum = 0.0f32;
                for &s in frame {
                    if s.is_finite() {
                        sum += s;
                    }
                }
                mono.push((sum * inv).clamp(-1.0, 1.0));
            }
        }
    }

    Ok((mono, sample_rate))
}

/// Loads a `.wav` or lossless `.flac`/`.ogg` file from disk into mono `f32` samples + sample rate.
pub fn load_wav_mono(path: &Path) -> Result<(Vec<f32>, u32), String> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase());
    if matches!(ext.as_deref(), Some("flac") | Some("ogg")) {
        return decode_audio_mono_symphonia(path);
    }

    let mut reader = match hound::WavReader::open(path) {
        Ok(r) => r,
        Err(wav_err) => {
            if let Ok(decoded) = decode_audio_mono_symphonia(path) {
                return Ok(decoded);
            }
            return Err(format!("Failed to open WAV {:?}: {wav_err}", path));
        }
    };
    let spec = reader.spec();
    let channels = (spec.channels as usize).max(1);
    let sr = spec.sample_rate.max(1);

    let interleaved: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => reader
            .samples::<f32>()
            .map(|res| {
                res.map(|s| if s.is_finite() { s.clamp(-1.0, 1.0) } else { 0.0 })
            })
            .collect::<Result<Vec<f32>, _>>()
            .map_err(|e| format!("Corrupt or truncated float WAV data in {:?}: {e}", path))?,
        hound::SampleFormat::Int => {
            if spec.bits_per_sample == 0 || spec.bits_per_sample > 32 {
                return Err(format!(
                    "Unsupported integer WAV bit depth ({} bits) in {:?}",
                    spec.bits_per_sample, path
                ));
            }
            let max_val = ((1i64 << (spec.bits_per_sample - 1)) as f32).max(1.0);
            reader
                .samples::<i32>()
                .map(|res| res.map(|s| (s as f32 / max_val).clamp(-1.0, 1.0)))
                .collect::<Result<Vec<f32>, _>>()
                .map_err(|e| format!("Corrupt or truncated integer WAV data in {:?}: {e}", path))?
        }
    };

    if channels == 1 {
        return Ok((interleaved, sr));
    }

    let frame_count = interleaved.len() / channels;
    let mut mono = Vec::with_capacity(frame_count);
    let inv_ch = 1.0 / (channels as f32);
    for frame in 0..frame_count {
        let base = frame * channels;
        let mut sum = 0.0f32;
        for ch in 0..channels {
            sum += interleaved[base + ch];
        }
        mono.push(sum * inv_ch);
    }

    Ok((mono, sr))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_clip_player_renders_in_sync_with_resampling_and_trim() {
        let clip_sr = 44_100u32;
        let samples: Vec<f32> = (0..clip_sr)
            .map(|i| (2.0 * std::f32::consts::PI * 440.0 * (i as f32) / (clip_sr as f32)).sin())
            .collect();

        let mut player = AudioClipPlayer::new();
        player.replace_clips(vec![ScheduledAudioClip {
            samples: Arc::new(samples),
            sample_rate: clip_sr,
            start_beat: 2.0,
            trim_start_secs: 0.1,
            duration_secs: 0.5,
            loop_unit_secs: 0.5,
            loop_phase_offset_secs: 0.0,
            fade_in_secs: 0.0,
            fade_out_secs: 0.0,
            gain: 0.9,
            track_bus: 3,
        }]);

        // Bus 0 should be silent; bus 3 should have audio at beat 2.0
        let mut l0 = [0.0f32; 256];
        let mut r0 = [0.0f32; 256];
        player.render_bus_chunk(0, 2.0, 120.0, 48_000.0, &mut l0, &mut r0);
        assert_eq!(l0.iter().fold(0.0f32, |a, &s| a.max(s.abs())), 0.0);

        let mut l3 = [0.0f32; 256];
        let mut r3 = [0.0f32; 256];
        player.render_bus_chunk(3, 2.0, 120.0, 48_000.0, &mut l3, &mut r3);
        let active_peak = l3.iter().fold(0.0f32, |acc, &s| acc.max(s.abs()));
        assert!(active_peak > 0.5, "expected audible clip on bus 3, got {active_peak}");
        assert_eq!(l3[100], r3[100]);

        // Past clip end -> silent again
        let mut l_end = [0.0f32; 256];
        let mut r_end = [0.0f32; 256];
        player.render_chunk(3.1, 120.0, 48_000.0, &mut l_end, &mut r_end);
        assert_eq!(l_end.iter().fold(0.0f32, |acc, &s| acc.max(s.abs())), 0.0);
    }

    #[test]
    fn preview_player_plays_region_and_stops_cleanly() {
        let sr = 48_000u32;
        let samples: Vec<f32> = (0..sr)
            .map(|i| (2.0 * std::f32::consts::PI * 440.0 * (i as f32) / (sr as f32)).sin())
            .collect();
        let mut preview = PreviewPlayer::new();
        preview.apply(PreviewCommand::Play {
            samples: Arc::new(samples),
            sample_rate: sr,
            start_secs: 0.1,
            end_secs: 0.12, // 20ms = 960 samples
            gain: 1.0,
        });

        let mut peak = 0.0f32;
        for _ in 0..962 {
            peak = peak.max(preview.next_sample(sr as f32).abs());
        }
        assert!(peak > 0.5, "expected audible preview peak, got {peak}");

        // After 20ms region finishes, next samples should be silent
        let mut tail_peak = 0.0f32;
        for _ in 0..64 {
            tail_peak = tail_peak.max(preview.next_sample(sr as f32).abs());
        }
        assert_eq!(tail_peak, 0.0);
    }

    #[test]
    fn latency_offset_shifts_and_trims_cleanly_at_zero() {
        let (start, trim, dur) = apply_latency_offset(4.0, 2.0, -100.0, 120.0);
        assert!((start - 3.8).abs() < 1e-6);
        assert_eq!(trim, 0.0);
        assert!((dur - 2.0).abs() < 1e-6);

        let (start0, trim0, dur0) = apply_latency_offset(0.0, 2.0, -150.0, 120.0);
        assert_eq!(start0, 0.0);
        assert!((trim0 - 0.15).abs() < 1e-6);
        assert!((dur0 - 1.85).abs() < 1e-6);
    }

    #[test]
    fn wav_roundtrip_and_waveform_peaks() {
        let dir = std::env::temp_dir().join("project_harp_test_wav");
        let _ = std::fs::create_dir_all(&dir);
        let wav_path = dir.join("roundtrip_test.wav");

        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 48_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        {
            let mut writer = hound::WavWriter::create(&wav_path, spec).unwrap();
            for i in 0..4800 {
                let s = (2.0 * std::f32::consts::PI * 220.0 * (i as f32) / 48_000.0).sin() * 0.75;
                writer.write_sample((s * i16::MAX as f32) as i16).unwrap();
            }
            writer.finalize().unwrap();
        }

        let (loaded, sr) = load_wav_mono(&wav_path).unwrap();
        assert_eq!(sr, 48_000);
        assert_eq!(loaded.len(), 4800);
        let peaks = compute_waveform_peaks(&loaded, 48);
        assert_eq!(peaks.len(), 48);
        assert!(peaks.iter().all(|&p| p > 0.6 && p <= 0.8));

        let _ = std::fs::remove_file(&wav_path);
    }

    #[test]
    fn stretch_clip_samples_bypasses_unity_and_stretches_keylock_and_pitch() {
        let sr = 44_100u32;
        let samples = Arc::new(
            (0..sr)
                .map(|i| {
                    (2.0 * std::f32::consts::PI * 220.0 * (i as f32) / (sr as f32)).sin() * 0.6
                })
                .collect::<Vec<f32>>(),
        );

        // Unity tempo + 0 semitones must short-circuit without reallocating
        let (same, rate) = stretch_clip_samples(&samples, sr, 1.0, 0.0).unwrap();
        assert!(Arc::ptr_eq(&samples, &same));
        assert_eq!(rate, 1.0);

        // Keylock tempo 1.25x (e.g. 100 BPM -> 125 BPM): output should be ~0.8x length
        let prepared_fast =
            prepare_stretched_clip(&samples, sr, 0.2, 0.8, Some(100.0), true, 0.0, 125.0);
        assert!((prepared_fast.tempo_rate - 1.25).abs() < 1e-6);
        assert!((prepared_fast.playback_trim_start_secs - 0.16).abs() < 1e-6);
        assert!((prepared_fast.playback_duration_secs - 0.64).abs() < 1e-6);
        let expected_fast_len = sr as f64 / 1.25;
        assert!(
            ((prepared_fast.samples.len() as f64) - expected_fast_len).abs() < 4096.0,
            "expected ~{expected_fast_len} samples, got {}",
            prepared_fast.samples.len()
        );
        assert!(prepared_fast.samples.iter().all(|s| s.is_finite()));
        let fast_peak = prepared_fast
            .samples
            .iter()
            .fold(0.0f32, |a, &s| a.max(s.abs()));
        assert!(fast_peak > 0.2, "expected audible stretched audio, got {fast_peak}");

        // Pitch shift +5 semitones at 0.8x tempo
        let prepared_pitched =
            prepare_stretched_clip(&samples, sr, 0.0, 1.0, Some(125.0), true, 5.0, 100.0);
        assert!((prepared_pitched.tempo_rate - 0.8).abs() < 1e-6);
        assert!(prepared_pitched.samples.len() > samples.len());
        assert!(prepared_pitched.samples.iter().all(|s| s.is_finite()));
        let pitch_peak = prepared_pitched
            .samples
            .iter()
            .fold(0.0f32, |a, &s| a.max(s.abs()));
        assert!(
            pitch_peak > 0.2,
            "expected audible pitch-shifted audio, got {pitch_peak}"
        );
    }

    #[test]
    fn clip_duration_beats_locks_to_original_bpm_when_synced() {
        // 4 seconds at 120 BPM = 8 beats regardless of project BPM when synced
        let synced_at_90 = clip_duration_beats(4.0, Some(120.0), true, 90.0);
        let synced_at_150 = clip_duration_beats(4.0, Some(120.0), true, 150.0);
        assert!((synced_at_90 - 8.0).abs() < 1e-6);
        assert!((synced_at_150 - 8.0).abs() < 1e-6);

        // When not synced, 4 seconds = 6 beats at 90 BPM and 10 beats at 150 BPM
        let unsynced_at_90 = clip_duration_beats(4.0, Some(120.0), false, 90.0);
        let unsynced_at_150 = clip_duration_beats(4.0, Some(120.0), false, 150.0);
        assert!((unsynced_at_90 - 6.0).abs() < 1e-6);
        assert!((unsynced_at_150 - 10.0).abs() < 1e-6);
    }

    #[test]
    fn resolve_stretch_params_stretches_small_fractional_bpm_offset() {
        // 130.0 / 130.0427 = 0.999672 (diff 0.000328) — must stretch to avoid Bar 60 drift
        let tempo_rate = 130.0f64 / 130.0427f64;
        let (applied, _pitch, needs_dsp) = resolve_stretch_params(tempo_rate, 0.0);
        assert!(
            needs_dsp,
            "fractional BPM ratio {tempo_rate:.6} must activate StretchCache DSP"
        );
        assert!((applied - tempo_rate).abs() < 1e-6);

        // Identical tempo still short-circuits cleanly
        let (exact_applied, _, exact_needs_dsp) = resolve_stretch_params(1.0, 0.0);
        assert!(!exact_needs_dsp);
        assert!((exact_applied - 1.0).abs() < 1e-9);
    }

    #[test]
    fn equal_power_fade_gain_handles_endpoints_midpoints_and_overlap() {
        let g0 = equal_power_fade_gain(0.0, 4.0, 1.0, 1.0);
        assert!(g0.abs() < 1e-5, "expected 0.0 at fade-in start, got {g0}");

        let g_half_in = equal_power_fade_gain(0.5, 4.0, 1.0, 1.0);
        let expected_half = std::f32::consts::FRAC_PI_4.sin();
        assert!(
            (g_half_in - expected_half).abs() < 1e-4,
            "expected sin(PI/4)={expected_half} at fade-in midpoint, got {g_half_in}"
        );

        let g_mid = equal_power_fade_gain(2.0, 4.0, 1.0, 1.0);
        assert!((g_mid - 1.0).abs() < 1e-5, "expected 1.0 in clip body, got {g_mid}");

        let g_end = equal_power_fade_gain(4.0, 4.0, 1.0, 1.0);
        assert!(g_end.abs() < 1e-5, "expected 0.0 at fade-out end, got {g_end}");

        // Overlapping fades (fade_in + fade_out > total_len) must normalize proportionally & stay finite
        let g_ov_mid = equal_power_fade_gain(1.0, 2.0, 1.5, 1.5);
        assert!(g_ov_mid.is_finite() && (g_ov_mid - 1.0).abs() < 1e-4);
        let g_nan = equal_power_fade_gain(f64::NAN, 2.0, 0.5, 0.5);
        assert!(g_nan.is_finite());
    }

    #[test]
    fn audio_clip_player_loops_seamlessly_with_phase_offset_and_fades() {
        let sr = 48_000u32;
        // 0.5s sine wave (24,000 samples)
        let samples: Vec<f32> = (0..(sr / 2))
            .map(|i| (2.0 * std::f32::consts::PI * 440.0 * (i as f32) / (sr as f32)).sin())
            .collect();

        let mut player = AudioClipPlayer::new();
        player.replace_clips(vec![ScheduledAudioClip {
            samples: Arc::new(samples.clone()),
            sample_rate: sr,
            start_beat: 0.0,
            trim_start_secs: 0.0,
            duration_secs: 1.5, // 3x loop of 0.5s source
            loop_unit_secs: 0.5,
            loop_phase_offset_secs: 0.0,
            fade_in_secs: 0.25,
            fade_out_secs: 0.25,
            gain: 1.0,
            track_bus: 0,
        }]);

        // At beat 0.0 (rel=0.0s), fade-in starts near zero
        let (mut l0, mut r0) = ([0.0f32; 64], [0.0f32; 64]);
        player.render_bus_chunk(0, 0.0, 120.0, sr as f32, &mut l0, &mut r0);
        let peak_start = l0.iter().fold(0.0f32, |a, &s| a.max(s.abs()));
        assert!(peak_start < 0.05, "expected near-zero fade-in start, got {peak_start}");

        // At beat 1.5 (rel=0.75s = middle of iteration 2), full amplitude
        let (mut l_mid, mut r_mid) = ([0.0f32; 256], [0.0f32; 256]);
        player.render_bus_chunk(0, 1.5, 120.0, sr as f32, &mut l_mid, &mut r_mid);
        let peak_mid = l_mid.iter().fold(0.0f32, |a, &s| a.max(s.abs()));
        assert!(peak_mid > 0.85, "expected full amplitude in loop iteration 2, got {peak_mid}");

        // Near end (rel=1.495s -> beat 2.99), fade-out near zero
        let (mut l_tail, mut r_tail) = ([0.0f32; 64], [0.0f32; 64]);
        player.render_bus_chunk(0, 2.99, 120.0, sr as f32, &mut l_tail, &mut r_tail);
        let peak_tail = l_tail.iter().fold(0.0f32, |a, &s| a.max(s.abs()));
        assert!(peak_tail < 0.1, "expected faded tail near end, got {peak_tail}");

        // Past end (beat 3.1 -> rel=1.55s), silent
        let (mut l_past, mut r_past) = ([0.0f32; 128], [0.0f32; 128]);
        player.render_bus_chunk(0, 3.1, 120.0, sr as f32, &mut l_past, &mut r_past);
        assert_eq!(l_past.iter().fold(0.0f32, |a, &s| a.max(s.abs())), 0.0);

        // Verify phase offset shifts read head into the second half of the 0.5s buffer
        let mut ramp_samples = vec![0.2f32; (sr / 4) as usize];
        ramp_samples.extend(vec![0.8f32; (sr / 4) as usize]);
        player.replace_clips(vec![ScheduledAudioClip {
            samples: Arc::new(ramp_samples),
            sample_rate: sr,
            start_beat: 0.0,
            trim_start_secs: 0.0,
            duration_secs: 1.0,
            loop_unit_secs: 0.5,
            loop_phase_offset_secs: 0.25,
            fade_in_secs: 0.0,
            fade_out_secs: 0.0,
            gain: 1.0,
            track_bus: 0,
        }]);
        let (mut lp, mut rp) = ([0.0f32; 256], [0.0f32; 256]);
        // At beat 0.1 (rel=0.05s + phase 0.25s = 0.30s -> 0.8 plateau)
        player.render_bus_chunk(0, 0.1, 120.0, sr as f32, &mut lp, &mut rp);
        assert!(
            (lp[128] - 0.8).abs() < 0.05,
            "expected phase-shifted sample ~0.8, got {}",
            lp[128]
        );
    }
}
