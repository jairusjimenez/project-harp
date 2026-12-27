//! Pure-Rust per-stem MIDI preview renderer and confidence gate scorer for Smart Hybrid Mode.

use crate::audio::{
    beats_per_frame, clamp_bpm,
    fx::TrackFxChain,
    sequencer::{ScheduledControlEvent, ScheduledNote, TimelineSequencer},
    sfz::SfzRegistry,
    soundfont::{SoundFontBank, SynthBackend},
};
use crate::midi_import::ParsedMidiTrack;
use rustysynth::SoundFont;
use std::f32::consts::{PI, TAU};
use std::sync::Arc;

pub const DEFAULT_SMART_HYBRID_THRESHOLD: f32 = 82.0;
pub const PREVIEW_SAMPLE_RATE: u32 = 22_050;
const CHUNK_FRAMES: usize = 64;
const CHROMA_WIN: usize = 4096;
const CHROMA_HOP: usize = 512;
const SILENCE_RMS_FLOOR: f32 = 0.0056; // ~ -45 dBFS

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StemConfidenceScore {
    pub chroma_score: f32,
    pub onset_score: f32,
    pub dynamics_score: f32,
    pub fragmentation_penalty: f32,
    pub overall_score: f32,
    pub active_frame_ratio: f32,
}

impl StemConfidenceScore {
    pub fn zero() -> Self {
        Self {
            chroma_score: 0.0,
            onset_score: 0.0,
            dynamics_score: 0.0,
            fragmentation_penalty: 0.0,
            overall_score: 0.0,
            active_frame_ratio: 0.0,
        }
    }

    pub fn should_use_midi(&self, stem_kind: &str, threshold: f32) -> bool {
        if stem_kind.eq_ignore_ascii_case("vocals") {
            return false;
        }
        let safe_thresh = if threshold.is_finite() {
            threshold.clamp(50.0, 99.0)
        } else {
            DEFAULT_SMART_HYBRID_THRESHOLD
        };
        self.overall_score.is_finite() && self.overall_score >= safe_thresh
    }
}

/// Renders a single `ParsedMidiTrack` deterministically into an in-memory mono preview buffer
/// at `sample_rate` (typically `22_050 Hz`), applying SoundFont/SFZ playback and track FX.
pub fn render_stem_midi_preview_mono(
    track: &ParsedMidiTrack,
    bpm: f32,
    duration_secs: f64,
    sample_rate: u32,
    soundfont: Option<Arc<SoundFont>>,
    sfz_registry: Option<Arc<SfzRegistry>>,
) -> Vec<f32> {
    let sr = sample_rate.clamp(16_000, 96_000);
    let safe_bpm = clamp_bpm(bpm);
    let total_secs = duration_secs.clamp(0.25, 900.0);
    let total_frames = ((total_secs * sr as f64).ceil() as usize).max(sr as usize / 4);

    if track.notes.is_empty() {
        return vec![0.0; total_frames];
    }

    let mut backend = match soundfont {
        Some(sf) => match SoundFontBank::new(&sf, sr) {
            Ok(bank) => SynthBackend::from_bank(Box::new(bank)),
            Err(_) => SynthBackend::fallback(),
        },
        None => SynthBackend::fallback(),
    };

    let mut fx_chain = TrackFxChain::new();
    let fx_params = track.suggested_fx_params.clone().unwrap_or_default();
    fx_chain.set_params(&fx_params, sr as f32);
    backend.set_bus_fx_has_reverb(0, fx_chain.config().has_reverb() || track.default_hall_send > 5);

    if let (Some(reg), Some(sfz_id)) = (&sfz_registry, &track.sfz_instrument_id) {
        if let Some(inst) = reg.get_cached(sfz_id) {
            let _ = backend.set_bus_sfz(0, Some(inst));
        }
    }

    let mut notes: Vec<ScheduledNote> = track
        .notes
        .iter()
        .map(|n| ScheduledNote {
            channel: 0,
            bank: track.bank,
            program: track.program,
            is_drum: track.is_drum,
            note: n.pitch,
            velocity: n.velocity,
            start_beat: n.start_beat,
            duration_beats: n.duration_beats,
        })
        .collect();
    crate::audio::sequencer::sort_scheduled_notes(&mut notes);

    let mut controls: Vec<ScheduledControlEvent> = track
        .control_events
        .iter()
        .map(|c| ScheduledControlEvent {
            channel: 0,
            beat: c.beat,
            kind: c.kind,
        })
        .collect();
    crate::audio::sequencer::sort_scheduled_controls(&mut controls);

    let mut sequencer = TimelineSequencer::new();
    sequencer.replace_notes(notes);
    sequencer.replace_controls(controls);

    let sr_f32 = sr as f32;
    let step_beat = beats_per_frame(safe_bpm, sr as f64);
    let mut beat = 0.0f64;
    let mut out = Vec::with_capacity(total_frames);

    let mut bus_l = [0.0f32; CHUNK_FRAMES];
    let mut bus_r = [0.0f32; CHUNK_FRAMES];
    let mut rendered = 0usize;

    while rendered < total_frames {
        let frames = (total_frames - rendered).min(CHUNK_FRAMES);
        let next_beat = beat + step_beat * (frames as f64);
        sequencer.process_window(beat, next_beat, rendered == 0, sr_f32, &mut backend);
        beat = next_beat;

        bus_l[..frames].fill(0.0);
        bus_r[..frames].fill(0.0);
        let synth_active =
            backend.render_bus_stereo(0, &mut bus_l[..frames], &mut bus_r[..frames], sr_f32);
        if synth_active || fx_chain.config().has_tail() {
            fx_chain.process_block(&mut bus_l[..frames], &mut bus_r[..frames], sr_f32, safe_bpm);
        }

        for i in 0..frames {
            let sample = 0.5 * (bus_l[i] + bus_r[i]);
            out.push(if sample.is_finite() { sample } else { 0.0 });
        }
        rendered += frames;
    }

    out
}

fn resample_linear(samples: &[f32], src_sr: u32, dst_sr: u32) -> Vec<f32> {
    if samples.is_empty() || src_sr == 0 || dst_sr == 0 {
        return Vec::new();
    }
    if src_sr == dst_sr {
        return samples.to_vec();
    }
    let ratio = src_sr as f64 / dst_sr as f64;
    let out_len = ((samples.len() as f64) / ratio).floor() as usize;
    let mut out = Vec::with_capacity(out_len);
    let last = samples.len() - 1;
    for i in 0..out_len {
        let pos = i as f64 * ratio;
        let idx = (pos as usize).min(last);
        let next = (idx + 1).min(last);
        let frac = (pos - idx as f64) as f32;
        out.push(samples[idx] * (1.0 - frac) + samples[next] * frac);
    }
    out
}

fn signal_rms(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum_sq: f64 = samples
        .iter()
        .map(|&x| {
            let v = if x.is_finite() { x as f64 } else { 0.0 };
            v * v
        })
        .sum();
    (sum_sq / samples.len() as f64).sqrt() as f32
}

/// Downsamples by 2x with a gentle 1-pole lowpass so low-octave Goertzel windows achieve
/// ~2.7 Hz pitch resolution (cleanly separating semitones down to E1 = 41.2 Hz).
fn decimate_2x(samples: &[f32]) -> Vec<f32> {
    let mut out = Vec::with_capacity(samples.len() / 2);
    let mut lp = 0.0f32;
    for pair in samples.as_chunks::<2>().0 {
        lp += 0.45 * (pair[0] - lp);
        lp += 0.45 * (pair[1] - lp);
        out.push(lp);
    }
    out
}

/// Computes 12-bin pitch-class chromagram + per-frame RMS using a Goertzel resonator bank
/// over the target MIDI pitch range (`min_midi..=max_midi`).
fn compute_chromagram(
    samples: &[f32],
    sr: u32,
    min_midi: u8,
    max_midi: u8,
    win: usize,
    hop: usize,
) -> (Vec<[f32; 12]>, Vec<f32>) {
    if samples.len() < win {
        return (Vec::new(), Vec::new());
    }
    let n_frames = (samples.len() - win) / hop + 1;
    let hann: Vec<f32> = (0..win)
        .map(|i| 0.5 * (1.0 - (TAU * i as f32 / win as f32).cos()))
        .collect();

    let coeffs: Vec<(usize, f32)> = (min_midi..=max_midi)
        .map(|midi| {
            let freq = 440.0 * 2.0f32.powf((midi as f32 - 69.0) / 12.0);
            let omega = TAU * freq / sr as f32;
            ((midi % 12) as usize, 2.0 * omega.cos())
        })
        .collect();

    let mut chromas = Vec::with_capacity(n_frames);
    let mut rms_frames = Vec::with_capacity(n_frames);
    let mut windowed = vec![0.0f32; win];

    for frame_idx in 0..n_frames {
        let start = frame_idx * hop;
        let slice = &samples[start..start + win];
        let mut sq = 0.0f32;
        for i in 0..win {
            let s = slice[i];
            sq += s * s;
            windowed[i] = s * hann[i];
        }
        rms_frames.push((sq / win as f32).sqrt());

        let mut bins = [0.0f32; 12];
        for &(pc, coeff) in &coeffs {
            let mut s1 = 0.0f32;
            let mut s2 = 0.0f32;
            for &x in &windowed {
                let s0 = x + coeff * s1 - s2;
                s2 = s1;
                s1 = s0;
            }
            // Magnitude (matching CQT chroma) preserves pitch similarity across instrument timbres.
            let power = (s1 * s1 + s2 * s2 - coeff * s1 * s2).max(0.0);
            bins[pc] += power.sqrt();
        }
        let norm = bins.iter().map(|v| v * v).sum::<f32>().sqrt();
        if norm > 1e-12 {
            for b in &mut bins {
                *b /= norm;
            }
        }
        chromas.push(bins);
    }

    (chromas, rms_frames)
}

fn best_chroma_similarity(
    ref_chroma: &[[f32; 12]],
    midi_chroma: &[[f32; 12]],
    ref_frame_rms: &[f32],
    active_mask: &[bool],
    monophonic_bass: bool,
) -> f32 {
    let n = ref_chroma
        .len()
        .min(midi_chroma.len())
        .min(active_mask.len())
        .min(ref_frame_rms.len());
    if n == 0 {
        return 0.0;
    }
    let argmax12 = |v: &[f32; 12]| -> (usize, f32) {
        let mut idx = 0usize;
        let mut best_v = v[0];
        for (k, &val) in v.iter().enumerate().skip(1) {
            if val > best_v {
                best_v = val;
                idx = k;
            }
        }
        (idx, best_v)
    };
    let mut best = 0.0f32;
    for lag in -2i32..=2i32 {
        let mut weighted_cos = 0.0f64;
        let mut weighted_top1 = 0.0f64;
        let mut weight_total = 0.0f64;
        for (i, &active) in active_mask.iter().enumerate().take(n) {
            if !active {
                continue;
            }
            let j = i as i32 + lag;
            if j < 0 || (j as usize) >= n {
                continue;
            }
            let a = &ref_chroma[i];
            let b = &midi_chroma[j as usize];
            let dot: f32 = (0..12).map(|k| a[k] * b[k]).sum();
            let w = ref_frame_rms[i].max(1e-6) as f64;
            weighted_cos += dot.clamp(0.0, 1.0) as f64 * w;
            if monophonic_bass {
                let (ra, rv) = argmax12(a);
                let (ma, mv) = argmax12(b);
                if rv > 0.25 && mv > 0.25 && ra == ma {
                    weighted_top1 += w;
                }
            }
            weight_total += w;
        }
        if weight_total > 0.0 {
            let cos_avg = (weighted_cos / weight_total) as f32;
            let combined = if monophonic_bass {
                let top1_avg = (weighted_top1 / weight_total) as f32;
                0.50 * cos_avg + 0.50 * top1_avg
            } else {
                cos_avg
            };
            if combined > best {
                best = combined;
            }
        }
    }
    (best * 100.0).clamp(0.0, 100.0)
}

/// Computes a ~92 ms harmonic pitch-change flux from a 12-bin chromagram so legato
/// bass lines show crisp note-change peaks without letting quarter-beat shifts match.
fn compute_chroma_change_flux(chroma: &[[f32; 12]]) -> Vec<f32> {
    if chroma.len() < 8 {
        return Vec::new();
    }
    let step = 4usize; // ~92 ms
    let n_blocks = chroma.len() / step;
    let mut blocks = Vec::with_capacity(n_blocks);
    for b in 0..n_blocks {
        let mut avg = [0.0f32; 12];
        for frame in &chroma[b * step..(b + 1) * step] {
            for k in 0..12 {
                avg[k] += frame[k];
            }
        }
        let norm = avg.iter().map(|v| v * v).sum::<f32>().sqrt();
        if norm > 1e-8 {
            for v in &mut avg {
                *v /= norm;
            }
        }
        blocks.push(avg);
    }
    let mut flux = Vec::with_capacity(blocks.len());
    flux.push(0.0);
    for w in blocks.windows(2) {
        let diff: f32 = (0..12).map(|k| (w[1][k] - w[0][k]).max(0.0)).sum();
        flux.push(diff);
    }
    flux
}

/// Computes temporal activity F1 (0..100) between reference and MIDI RMS contours: verifies that
/// MIDI is active when the reference stem is active and quiet when the reference stem rests.
fn compute_active_coverage_f1(ref_dyn: &[f32], midi_dyn: &[f32]) -> f32 {
    let n = ref_dyn.len().min(midi_dyn.len());
    if n == 0 {
        return 0.0;
    }
    let ref_max = ref_dyn[..n].iter().copied().fold(0.0f32, f32::max);
    let midi_max = midi_dyn[..n].iter().copied().fold(0.0f32, f32::max);
    if ref_max < 1e-6 || midi_max < 1e-6 {
        return 0.0;
    }
    let r_th = ref_max * 0.18;
    let m_th = midi_max * 0.18;
    let mut tp = 0usize;
    let mut fp = 0usize;
    let mut fn_ = 0usize;
    for i in 0..n {
        let ra = ref_dyn[i] >= r_th;
        let ma = midi_dyn[i] >= m_th;
        match (ra, ma) {
            (true, true) => tp += 1,
            (false, true) => fp += 1,
            (true, false) => fn_ += 1,
            (false, false) => {}
        }
    }
    let denom = 2 * tp + fp + fn_;
    if denom == 0 {
        0.0
    } else {
        (200.0 * tp as f32 / denom as f32).clamp(0.0, 100.0)
    }
}

/// Computes a smoothed multi-band log-energy spectral flux onset envelope at `CHROMA_HOP`.
/// When `bass_only` is true, focuses on low-band (`< 500 Hz`) energy so high-frequency bow rosin
/// or Demucs bleed does not pollute bass onset correlation.
fn compute_multiband_onset_envelope(samples: &[f32], sr: u32, bass_only: bool) -> Vec<f32> {
    if samples.len() < CHROMA_HOP * 2 {
        return Vec::new();
    }
    let sr_f = sr as f32;
    let alpha_low = 1.0 - (-2.0 * PI * 180.0 / sr_f).exp();
    let alpha_bass = 1.0 - (-2.0 * PI * 500.0 / sr_f).exp();
    let alpha_mid = 1.0 - (-2.0 * PI * 2000.0 / sr_f).exp();

    let n_frames = samples.len() / CHROMA_HOP;
    let mut flux = Vec::with_capacity(n_frames);
    let mut lp_low = 0.0f32;
    let mut lp_bass = 0.0f32;
    let mut lp_mid = 0.0f32;
    let mut prev_e = [0.0f32; 3];

    for frame in 0..n_frames {
        let start = frame * CHROMA_HOP;
        let mut e = [0.0f32; 3];
        for &x in &samples[start..start + CHROMA_HOP] {
            lp_low += alpha_low * (x - lp_low);
            lp_bass += alpha_bass * (x - lp_bass);
            lp_mid += alpha_mid * (x - lp_mid);
            if bass_only {
                let low = lp_low;
                let upper_bass = lp_bass - lp_low;
                e[0] += low * low;
                e[1] += upper_bass * upper_bass;
            } else {
                let low = lp_low;
                let mid = lp_mid - lp_low;
                let high = x - lp_mid;
                e[0] += low * low;
                e[1] += mid * mid;
                e[2] += high * high;
            }
        }
        let bands = if bass_only { 2 } else { 3 };
        let mut frame_flux = 0.0f32;
        for b in 0..bands {
            let log_e = (1.0 + 1000.0 * (e[b] / CHROMA_HOP as f32)).ln();
            let diff = (log_e - prev_e[b]).max(0.0);
            prev_e[b] = log_e;
            frame_flux += diff;
        }
        flux.push(frame_flux);
    }

    // 3-frame Gaussian smoothing [0.25, 0.5, 0.25] absorbs ~15-20ms synth attack variance.
    let mut smoothed = vec![0.0f32; n_frames];
    for i in 0..n_frames {
        let l = if i > 0 { flux[i - 1] } else { flux[i] };
        let c = flux[i];
        let r = if i + 1 < n_frames { flux[i + 1] } else { flux[i] };
        smoothed[i] = 0.25 * l + 0.5 * c + 0.25 * r;
    }
    smoothed
}

fn pearson_correlation(a: &[f32], b: &[f32]) -> f32 {
    let n = a.len().min(b.len());
    if n < 2 {
        return 0.0;
    }
    let mean_a: f64 = a[..n].iter().map(|&v| v as f64).sum::<f64>() / n as f64;
    let mean_b: f64 = b[..n].iter().map(|&v| v as f64).sum::<f64>() / n as f64;
    let mut num = 0.0f64;
    let mut da = 0.0f64;
    let mut db = 0.0f64;
    for i in 0..n {
        let xa = a[i] as f64 - mean_a;
        let xb = b[i] as f64 - mean_b;
        num += xa * xb;
        da += xa * xa;
        db += xb * xb;
    }
    let denom = (da * db).sqrt();
    if denom <= 1e-12 {
        0.0
    } else {
        (num / denom).clamp(0.0, 1.0) as f32
    }
}

fn best_lagged_correlation(a: &[f32], b: &[f32], max_lag: i32) -> f32 {
    let n = a.len().min(b.len());
    if n < 4 {
        return 0.0;
    }
    let mut best = 0.0f32;
    for lag in -max_lag..=max_lag {
        let corr = if lag >= 0 {
            let l = lag as usize;
            if l + 2 >= n {
                0.0
            } else {
                pearson_correlation(&a[..n - l], &b[l..n])
            }
        } else {
            let l = (-lag) as usize;
            if l + 2 >= n {
                0.0
            } else {
                pearson_correlation(&a[l..n], &b[..n - l])
            }
        };
        if corr > best {
            best = corr;
        }
    }
    (best * 100.0).clamp(0.0, 100.0)
}

fn compute_rms_contour(samples: &[f32], sr: u32) -> Vec<f32> {
    let win = (sr as usize / 4).max(256); // 0.25s windows
    let n = samples.len() / win;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let slice = &samples[i * win..(i + 1) * win];
        // Log-compressed RMS matches perceptual dB loudness contour.
        out.push((1.0 + 30.0 * signal_rms(slice)).ln());
    }
    out
}

fn count_envelope_peaks(env: &[f32]) -> usize {
    if env.len() < 3 {
        return 0;
    }
    let mean: f32 = env.iter().sum::<f32>() / env.len() as f32;
    let peak_max = env.iter().copied().fold(0.0f32, f32::max);
    let thresh = (mean * 1.4).max(peak_max * 0.14);
    let mut count = 0usize;
    let mut last_peak = 0usize;
    for i in 1..env.len() - 1 {
        if env[i] >= thresh && env[i] >= env[i - 1] && env[i] > env[i + 1] && i >= last_peak + 3 {
            count += 1;
            last_peak = i;
        }
    }
    count
}

fn compute_fragmentation_penalty(
    stem_kind: &str,
    track: &ParsedMidiTrack,
    bpm: f32,
    ref_onset_env: &[f32],
    active_secs: f32,
) -> f32 {
    if track.notes.is_empty() || active_secs <= 0.1 {
        return 0.0;
    }
    let spb = 60.0 / clamp_bpm(bpm) as f64;
    let total_notes = track.notes.len() as f32;
    let ref_peaks = count_envelope_peaks(ref_onset_env).max(1) as f32;
    let midi_rate = total_notes / active_secs;
    let ref_rate = ref_peaks / active_secs;

    if stem_kind.eq_ignore_ascii_case("drums") {
        let excess = (midi_rate - ref_rate * 2.2).max(0.0);
        return (excess * 1.8).clamp(0.0, 15.0);
    }

    let mut short_notes = 0usize;
    for n in &track.notes {
        if n.duration_beats * spb < 0.090 {
            short_notes += 1;
        }
    }
    let short_ratio = short_notes as f32 / total_notes;

    // Count rapid same-pitch re-triggers (< 120 ms gap between note-off and next note-on)
    let mut by_pitch: std::collections::HashMap<u8, Vec<(f64, f64)>> =
        std::collections::HashMap::new();
    for n in &track.notes {
        let s = n.start_beat * spb;
        let e = s + n.duration_beats * spb;
        by_pitch.entry(n.pitch).or_default().push((s, e));
    }
    let mut retriggers = 0usize;
    for intervals in by_pitch.values_mut() {
        intervals.sort_by(|a, b| a.0.total_cmp(&b.0));
        for pair in intervals.windows(2) {
            let gap = pair[1].0 - pair[0].1;
            if (-0.02..0.120).contains(&gap) {
                retriggers += 1;
            }
        }
    }
    let retrigger_ratio = retriggers as f32 / total_notes;
    let excess_density = (midi_rate - ref_rate * 1.6).max(0.0);

    ((short_ratio - 0.18).max(0.0) * 28.0
        + (retrigger_ratio - 0.12).max(0.0) * 24.0
        + excess_density * 2.5)
        .clamp(0.0, 25.0)
}

/// Scores a single stem's rendered MIDI preview buffer against its Demucs `.wav` stem.
/// Returns chroma similarity, onset envelope correlation, RMS dynamics correlation,
/// note-fragmentation penalty, and overall confidence (`0..=100`).
#[allow(clippy::too_many_arguments)]
pub fn score_stem_midi_against_wav(
    stem_kind: &str,
    ref_samples: &[f32],
    ref_sr: u32,
    first_downbeat_sec: f64,
    midi_preview: &[f32],
    preview_sr: u32,
    track: &ParsedMidiTrack,
    bpm: f32,
) -> StemConfidenceScore {
    if stem_kind.eq_ignore_ascii_case("vocals") || track.notes.is_empty() {
        return StemConfidenceScore::zero();
    }

    let trim_samples = ((first_downbeat_sec.max(0.0) * ref_sr as f64).round() as usize)
        .min(ref_samples.len());
    let trimmed_ref = &ref_samples[trim_samples..];
    let ref_22k = resample_linear(trimmed_ref, ref_sr, PREVIEW_SAMPLE_RATE);
    let midi_22k = resample_linear(midi_preview, preview_sr, PREVIEW_SAMPLE_RATE);

    let common_len = ref_22k.len().min(midi_22k.len());
    if common_len < CHROMA_WIN * 2 {
        return StemConfidenceScore::zero();
    }
    let ref_sig = &ref_22k[..common_len];
    let midi_sig = &midi_22k[..common_len];

    let ref_rms = signal_rms(ref_sig);
    let midi_rms = signal_rms(midi_sig);
    if ref_rms < SILENCE_RMS_FLOOR || midi_rms < 1e-5 {
        return StemConfidenceScore::zero();
    }

    let is_bass = stem_kind.eq_ignore_ascii_case("bass");
    let ref_onset = compute_multiband_onset_envelope(ref_sig, PREVIEW_SAMPLE_RATE, is_bass);
    let midi_onset = compute_multiband_onset_envelope(midi_sig, PREVIEW_SAMPLE_RATE, is_bass);
    let onset_lag = if is_bass { 5 } else { 3 };
    let onset_score = best_lagged_correlation(&ref_onset, &midi_onset, onset_lag);

    let ref_dyn = compute_rms_contour(ref_sig, PREVIEW_SAMPLE_RATE);
    let midi_dyn = compute_rms_contour(midi_sig, PREVIEW_SAMPLE_RATE);
    let dynamics_score = best_lagged_correlation(&ref_dyn, &midi_dyn, 1);

    if stem_kind.eq_ignore_ascii_case("drums") {
        let peak_dyn = ref_dyn.iter().copied().fold(0.0f32, f32::max);
        let active_wins = ref_dyn
            .iter()
            .filter(|&&r| r > peak_dyn * 0.05 && r > SILENCE_RMS_FLOOR * 0.5)
            .count();
        let active_ratio = if ref_dyn.is_empty() {
            0.0
        } else {
            active_wins as f32 / ref_dyn.len() as f32
        };
        if active_ratio < 0.03 {
            return StemConfidenceScore::zero();
        }
        let active_secs = (active_wins as f32 * 0.25).max(0.5);
        let frag_pen =
            compute_fragmentation_penalty(stem_kind, track, bpm, &ref_onset, active_secs);
        let overall = (0.70 * onset_score + 0.30 * dynamics_score - frag_pen).clamp(0.0, 100.0);
        return StemConfidenceScore {
            chroma_score: 0.0,
            onset_score,
            dynamics_score,
            fragmentation_penalty: frag_pen,
            overall_score: overall,
            active_frame_ratio: active_ratio,
        };
    }

    let (ref_chroma, ref_frame_rms, midi_chroma) = if stem_kind.eq_ignore_ascii_case("bass") {
        // 4x decimation (~5.5 kHz) with 4096-sample Hann window (1.35 Hz bin spacing)
        // resolves sub-octave semitones C1..E3 (24..=52) cleanly while excluding upper pick/fret
        // overtones (> 165 Hz) that vary across bass instruments.
        let ref_5k = decimate_2x(&decimate_2x(ref_sig));
        let midi_5k = decimate_2x(&decimate_2x(midi_sig));
        let bass_sr = PREVIEW_SAMPLE_RATE / 4;
        let bass_hop = CHROMA_HOP / 4;
        let (rc, rrms) = compute_chromagram(&ref_5k, bass_sr, 24, 52, CHROMA_WIN, bass_hop);
        let (mc, _) = compute_chromagram(&midi_5k, bass_sr, 24, 52, CHROMA_WIN, bass_hop);
        (rc, rrms, mc)
    } else {
        let (rc, rrms) =
            compute_chromagram(ref_sig, PREVIEW_SAMPLE_RATE, 36, 92, CHROMA_WIN, CHROMA_HOP);
        let (mc, _) =
            compute_chromagram(midi_sig, PREVIEW_SAMPLE_RATE, 36, 92, CHROMA_WIN, CHROMA_HOP);
        (rc, rrms, mc)
    };

    let peak_frame_rms = ref_frame_rms.iter().copied().fold(0.0f32, f32::max);
    if peak_frame_rms < SILENCE_RMS_FLOOR {
        return StemConfidenceScore::zero();
    }
    let active_thresh = (peak_frame_rms * 0.03).max(SILENCE_RMS_FLOOR * 0.4);
    let active_mask: Vec<bool> = ref_frame_rms.iter().map(|&r| r >= active_thresh).collect();
    let active_count = active_mask.iter().filter(|&&a| a).count();
    let active_ratio = active_count as f32 / active_mask.len().max(1) as f32;
    if active_ratio < 0.03 {
        return StemConfidenceScore::zero();
    }

    let chroma_score = best_chroma_similarity(
        &ref_chroma,
        &midi_chroma,
        &ref_frame_rms,
        &active_mask,
        is_bass,
    );
    let ref_cflux = if is_bass {
        compute_chroma_change_flux(&ref_chroma)
    } else {
        Vec::new()
    };
    let final_onset_score = if is_bass {
        let midi_cflux = compute_chroma_change_flux(&midi_chroma);
        let cflux_score = best_lagged_correlation(&ref_cflux, &midi_cflux, 0);
        let coverage_f1 = compute_active_coverage_f1(&ref_dyn, &midi_dyn);
        (0.35 * cflux_score + 0.55 * coverage_f1 + 0.10 * onset_score).clamp(0.0, 100.0)
    } else {
        onset_score
    };
    let active_secs =
        (active_count as f32 * CHROMA_HOP as f32 / PREVIEW_SAMPLE_RATE as f32).max(0.5);
    let frag_env = if is_bass && !ref_cflux.is_empty() {
        &ref_cflux
    } else {
        &ref_onset
    };
    let frag_pen = compute_fragmentation_penalty(stem_kind, track, bpm, frag_env, active_secs);

    let overall = if is_bass {
        (0.70 * chroma_score + 0.20 * final_onset_score + 0.10 * dynamics_score - frag_pen)
            .clamp(0.0, 100.0)
    } else {
        (0.55 * chroma_score + 0.30 * final_onset_score + 0.15 * dynamics_score - frag_pen)
            .clamp(0.0, 100.0)
    };

    StemConfidenceScore {
        chroma_score,
        onset_score: final_onset_score,
        dynamics_score,
        fragmentation_penalty: frag_pen,
        overall_score: overall,
        active_frame_ratio: active_ratio,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::analysis::TranscribedNote;

    fn midi_to_hz(midi: u8) -> f32 {
        440.0 * 2.0f32.powf((midi as f32 - 69.0) / 12.0)
    }

    fn synth_harmonic_sequence(
        pitches: &[(u8, f64, f64)],
        bpm: f32,
        sr: u32,
        total_secs: f64,
    ) -> Vec<f32> {
        let n_samples = (total_secs * sr as f64).ceil() as usize;
        let mut out = vec![0.0f32; n_samples];
        let spb = 60.0 / bpm as f64;
        for &(pitch, start_beat, dur_beats) in pitches {
            let f0 = midi_to_hz(pitch);
            let s0 = (start_beat * spb * sr as f64).round() as usize;
            let len = (dur_beats * spb * sr as f64).round() as usize;
            for i in 0..len {
                let idx = s0 + i;
                if idx >= n_samples {
                    break;
                }
                let t = i as f32 / sr as f32;
                let atk = (i as f32 / (0.015 * sr as f32)).min(1.0);
                let rel = ((len.saturating_sub(i)) as f32 / (0.03 * sr as f32)).min(1.0);
                let env = atk * rel * (-1.4 * t).exp();
                let sig = 0.65 * (TAU * f0 * t).sin()
                    + 0.25 * (TAU * 2.0 * f0 * t).sin()
                    + 0.10 * (TAU * 3.0 * f0 * t).sin();
                out[idx] += 0.45 * env * sig;
            }
        }
        out
    }

    fn synth_perc_train(beats: &[f64], bpm: f32, sr: u32, total_secs: f64) -> Vec<f32> {
        let n_samples = (total_secs * sr as f64).ceil() as usize;
        let mut out = vec![0.0f32; n_samples];
        let spb = 60.0 / bpm as f64;
        for (k, &b) in beats.iter().enumerate() {
            let s0 = (b * spb * sr as f64).round() as usize;
            let len = (0.14 * sr as f64) as usize;
            let is_kick = k % 2 == 0;
            for i in 0..len {
                let idx = s0 + i;
                if idx >= n_samples {
                    break;
                }
                let t = i as f32 / sr as f32;
                let env = (-22.0 * t).exp();
                let sig = if is_kick {
                    let freq = 55.0 + 90.0 * (-35.0 * t).exp();
                    (TAU * freq * t).sin()
                } else {
                    let noise = ((idx.wrapping_mul(1103515245).wrapping_add(12345) >> 16) as f32
                        / 32768.0)
                        - 1.0;
                    0.55 * noise + 0.45 * (TAU * 210.0 * t).sin()
                };
                out[idx] += 0.7 * env * sig;
            }
        }
        out
    }

    fn make_track(stem: &str, is_drum: bool, notes: Vec<(u8, f64, f64)>) -> ParsedMidiTrack {
        ParsedMidiTrack {
            name: stem.to_string(),
            preset: if is_drum { "drums" } else { stem }.to_string(),
            is_drum,
            bank: if is_drum { 128 } else { 0 },
            program: if is_drum { 0 } else { 33 },
            suggested_fx_preset: None,
            suggested_fx_params: None,
            sfz_instrument_id: None,
            default_sidechain_duck: 0,
            default_hall_send: 0,
            source_stem: Some(stem.to_string()),
            notes: notes
                .into_iter()
                .map(|(pitch, start_beat, duration_beats)| TranscribedNote {
                    pitch,
                    start_beat,
                    duration_beats,
                    velocity: 100,
                    label: format!("N{pitch}"),
                })
                .collect(),
            control_events: Vec::new(),
            default_volume: 82,
            default_pan: 0,
        }
    }

    #[test]
    fn preview_renderer_produces_finite_audible_mono_buffer() {
        let track = make_track("bass", false, vec![(43, 0.0, 1.5), (46, 2.0, 1.5)]);
        let buf = render_stem_midi_preview_mono(&track, 120.0, 2.5, PREVIEW_SAMPLE_RATE, None, None);
        assert!(buf.len() >= PREVIEW_SAMPLE_RATE as usize * 2);
        assert!(buf.iter().all(|v| v.is_finite()));
        assert!(signal_rms(&buf) > 0.005, "rms={}", signal_rms(&buf));
    }

    #[test]
    fn identical_harmonic_signal_scores_above_threshold() {
        let bpm = 120.0;
        let seq = vec![
            (43, 0.0, 1.8),
            (46, 2.0, 1.8),
            (48, 4.0, 1.8),
            (50, 6.0, 1.8),
            (43, 8.0, 1.8),
            (46, 10.0, 1.8),
        ];
        let wav = synth_harmonic_sequence(&seq, bpm, PREVIEW_SAMPLE_RATE, 6.5);
        let track = make_track("bass", false, seq);

        let score = score_stem_midi_against_wav(
            "bass",
            &wav,
            PREVIEW_SAMPLE_RATE,
            0.0,
            &wav,
            PREVIEW_SAMPLE_RATE,
            &track,
            bpm,
        );
        assert!(score.chroma_score >= 95.0, "chroma={}", score.chroma_score);
        assert!(score.onset_score >= 90.0, "onset={}", score.onset_score);
        assert!(score.overall_score >= 90.0, "overall={}", score.overall_score);
        assert!(score.should_use_midi("bass", DEFAULT_SMART_HYBRID_THRESHOLD));
    }

    #[test]
    fn same_bass_notes_with_different_harmonic_timbre_score_above_threshold() {
        let bpm = 120.0;
        let seq = vec![
            (43, 0.0, 3.8),
            (46, 4.0, 3.8),
            (48, 8.0, 3.8),
            (50, 12.0, 3.8),
        ];
        // Reference: warm sub-heavy bass (mostly fundamental + 2nd harmonic)
        let ref_wav = synth_harmonic_sequence(&seq, bpm, PREVIEW_SAMPLE_RATE, 8.5);
        // Preview: bowed/picked bass with strong 2nd & 3rd harmonics and slower attack
        let n_samples = (8.5 * PREVIEW_SAMPLE_RATE as f64).ceil() as usize;
        let mut preview_wav = vec![0.0f32; n_samples];
        let spb = 60.0 / bpm as f64;
        for &(pitch, start_beat, dur_beats) in &seq {
            let f0 = midi_to_hz(pitch);
            let s0 = (start_beat * spb * PREVIEW_SAMPLE_RATE as f64).round() as usize;
            let len = (dur_beats * spb * PREVIEW_SAMPLE_RATE as f64).round() as usize;
            for i in 0..len {
                let idx = s0 + i;
                if idx >= n_samples {
                    break;
                }
                let t = i as f32 / PREVIEW_SAMPLE_RATE as f32;
                let atk = (i as f32 / (0.09 * PREVIEW_SAMPLE_RATE as f32)).min(1.0);
                let rel = ((len.saturating_sub(i)) as f32 / (0.05 * PREVIEW_SAMPLE_RATE as f32)).min(1.0);
                let env = atk * rel * (-0.7 * t).exp();
                let sig = 0.35 * (TAU * f0 * t).sin()
                    + 0.45 * (TAU * 2.0 * f0 * t).sin()
                    + 0.40 * (TAU * 3.0 * f0 * t).sin();
                preview_wav[idx] += 0.45 * env * sig;
            }
        }
        let track = make_track("bass", false, seq);
        let score = score_stem_midi_against_wav(
            "bass",
            &ref_wav,
            PREVIEW_SAMPLE_RATE,
            0.0,
            &preview_wav,
            PREVIEW_SAMPLE_RATE,
            &track,
            bpm,
        );
        assert!(score.chroma_score >= 80.0, "chroma={}", score.chroma_score);
        assert!(score.overall_score >= 82.0, "overall={}", score.overall_score);
        assert!(score.should_use_midi("bass", DEFAULT_SMART_HYBRID_THRESHOLD));
    }

    #[test]
    fn bass_scorer_tolerates_high_freq_bow_noise_and_strong_fifth_overtone() {
        let bpm = 120.0;
        let seq = vec![
            (43, 0.0, 3.8),
            (46, 4.0, 3.8),
            (48, 8.0, 3.8),
            (50, 12.0, 3.8),
        ];
        let ref_wav = synth_harmonic_sequence(&seq, bpm, PREVIEW_SAMPLE_RATE, 8.5);
        let n_samples = (8.5 * PREVIEW_SAMPLE_RATE as f64).ceil() as usize;
        let mut bowed_wav = vec![0.0f32; n_samples];
        let spb = 60.0 / bpm as f64;
        for &(pitch, start_beat, dur_beats) in &seq {
            let f0 = midi_to_hz(pitch);
            let s0 = (start_beat * spb * PREVIEW_SAMPLE_RATE as f64).round() as usize;
            let len = (dur_beats * spb * PREVIEW_SAMPLE_RATE as f64).round() as usize;
            for i in 0..len {
                let idx = s0 + i;
                if idx >= n_samples {
                    break;
                }
                let t = i as f32 / PREVIEW_SAMPLE_RATE as f32;
                let atk = (i as f32 / (0.12 * PREVIEW_SAMPLE_RATE as f32)).min(1.0);
                let rel = ((len.saturating_sub(i)) as f32 / (0.05 * PREVIEW_SAMPLE_RATE as f32)).min(1.0);
                let env = atk * rel * (-0.7 * t).exp();
                // Strong 3rd harmonic (fifth) + >2.5kHz rosin burst at random mid-note times
                let rosin = if (i / 1100) % 3 == 1 {
                    0.12 * (TAU * 3400.0 * t).sin()
                } else {
                    0.0
                };
                let sig = 0.42 * (TAU * f0 * t).sin()
                    + 0.48 * (TAU * 3.0 * f0 * t).sin()
                    + rosin;
                bowed_wav[idx] += 0.45 * env * sig;
            }
        }
        let track = make_track("bass", false, seq);
        let score = score_stem_midi_against_wav(
            "bass",
            &ref_wav,
            PREVIEW_SAMPLE_RATE,
            0.0,
            &bowed_wav,
            PREVIEW_SAMPLE_RATE,
            &track,
            bpm,
        );
        assert!(score.chroma_score >= 80.0, "chroma={}", score.chroma_score);
        assert!(score.overall_score >= 82.0, "overall={}", score.overall_score);
    }

    #[test]
    fn sub_octave_d1_and_eb1_bass_notes_score_accurately() {
        let bpm = 120.0;
        // Pure fundamental D1 (26 = 36.7Hz) and D#1 (27 = 38.9Hz) below E1 (28)
        let seq = vec![(26, 0.0, 2.0), (27, 2.0, 2.0), (26, 4.0, 2.0), (27, 6.0, 2.0)];
        let wrong_seq = vec![(27, 0.0, 2.0), (26, 2.0, 2.0), (27, 4.0, 2.0), (26, 6.0, 2.0)];
        let make_sub = |s: &[(u8, f64, f64)]| {
            let n = (4.5 * PREVIEW_SAMPLE_RATE as f64) as usize;
            let mut out = vec![0.0f32; n];
            let spb = 60.0 / bpm as f64;
            for &(p, sb, db) in s {
                let f0 = midi_to_hz(p);
                let s0 = (sb * spb * PREVIEW_SAMPLE_RATE as f64) as usize;
                let len = (db * spb * PREVIEW_SAMPLE_RATE as f64) as usize;
                for i in 0..len {
                    if s0 + i >= n { break; }
                    let t = i as f32 / PREVIEW_SAMPLE_RATE as f32;
                    out[s0 + i] += 0.6 * (TAU * f0 * t).sin();
                }
            }
            out
        };
        let ref_wav = make_sub(&seq);
        let wrong_wav = make_sub(&wrong_seq);
        let track = make_track("bass", false, seq);
        let wrong_track = make_track("bass", false, wrong_seq);

        let good = score_stem_midi_against_wav(
            "bass",
            &ref_wav,
            PREVIEW_SAMPLE_RATE,
            0.0,
            &ref_wav,
            PREVIEW_SAMPLE_RATE,
            &track,
            bpm,
        );
        let bad = score_stem_midi_against_wav(
            "bass",
            &ref_wav,
            PREVIEW_SAMPLE_RATE,
            0.0,
            &wrong_wav,
            PREVIEW_SAMPLE_RATE,
            &wrong_track,
            bpm,
        );
        assert!(good.chroma_score >= 95.0, "good chroma={}", good.chroma_score);
        assert!(bad.chroma_score < 45.0, "bad chroma={}", bad.chroma_score);
    }

    #[test]
    fn legato_bass_pitch_changes_achieve_high_onset_correlation() {
        let bpm = 120.0;
        let seq = vec![
            (31, 0.0, 2.0),
            (27, 2.0, 2.0),
            (26, 4.0, 2.0),
            (29, 6.0, 2.0),
            (31, 8.0, 2.0),
            (34, 10.0, 2.0),
        ];
        let shifted_seq: Vec<(u8, f64, f64)> = seq.iter().map(|&(p, s, d)| (p, s + 1.0, d)).collect();
        let sr = PREVIEW_SAMPLE_RATE;
        let n = (6.8 * sr as f64) as usize;
        let spb = 60.0 / bpm as f64;

        // Reference: continuous constant-amplitude legato sub-bass (zero amplitude dips at note changes)
        let mut ref_wav = vec![0.0f32; n];
        let mut phase = 0.0f32;
        for (i, sample) in ref_wav
            .iter_mut()
            .enumerate()
            .take((6.0 * sr as f64) as usize)
        {
            let beat = (i as f64 / sr as f64) / spb;
            let pitch = seq
                .iter()
                .find(|&&(_, s, d)| beat >= s && beat < s + d)
                .map(|&(p, _, _)| p)
                .unwrap_or(31);
            let f0 = midi_to_hz(pitch);
            phase += TAU * f0 / sr as f32;
            *sample = 0.55 * phase.sin() + 0.15 * (2.0 * phase).sin();
        }

        // Preview: plucked bass with decaying envelope on each note attack
        let make_plucked = |s: &[(u8, f64, f64)]| {
            let mut out = vec![0.0f32; n];
            for &(p, sb, db) in s {
                let f0 = midi_to_hz(p);
                let s0 = (sb * spb * sr as f64) as usize;
                let len = (db * spb * sr as f64) as usize;
                for i in 0..len {
                    if s0 + i >= n { break; }
                    let t = i as f32 / sr as f32;
                    let env = (t / 0.01).min(1.0) * (0.35 + 0.65 * (-2.2 * t).exp());
                    out[s0 + i] += 0.5 * env * ((TAU * f0 * t).sin() + 0.4 * (TAU * 2.0 * f0 * t).sin());
                }
            }
            out
        };

        let aligned_wav = make_plucked(&seq);
        let misaligned_wav = make_plucked(&shifted_seq);
        let track = make_track("bass", false, seq);
        let bad_track = make_track("bass", false, shifted_seq);

        let good = score_stem_midi_against_wav("bass", &ref_wav, sr, 0.0, &aligned_wav, sr, &track, bpm);
        let bad = score_stem_midi_against_wav("bass", &ref_wav, sr, 0.0, &misaligned_wav, sr, &bad_track, bpm);

        assert!(good.onset_score >= 70.0, "good onset={}", good.onset_score);
        assert!(good.chroma_score >= 88.0, "good chroma={}", good.chroma_score);
        assert!(good.overall_score >= 82.0, "good overall={}", good.overall_score);
        assert!(good.should_use_midi("bass", DEFAULT_SMART_HYBRID_THRESHOLD));
        assert!(
            !bad.should_use_midi("bass", DEFAULT_SMART_HYBRID_THRESHOLD),
            "bad overall={}",
            bad.overall_score
        );
        assert!(
            good.overall_score - bad.overall_score >= 12.0,
            "good={} bad={}",
            good.overall_score,
            bad.overall_score
        );
    }

    #[test]
    fn wrong_pitch_melodic_signal_scores_below_threshold() {
        let bpm = 120.0;
        let ref_seq = vec![
            (43, 0.0, 1.8),
            (46, 2.0, 1.8),
            (48, 4.0, 1.8),
            (50, 6.0, 1.8),
        ];
        let wrong_seq: Vec<(u8, f64, f64)> = ref_seq.iter().map(|&(p, s, d)| (p + 1, s, d)).collect();
        let ref_wav = synth_harmonic_sequence(&ref_seq, bpm, PREVIEW_SAMPLE_RATE, 4.5);
        let wrong_wav = synth_harmonic_sequence(&wrong_seq, bpm, PREVIEW_SAMPLE_RATE, 4.5);
        let track = make_track("bass", false, wrong_seq);

        let score = score_stem_midi_against_wav(
            "bass",
            &ref_wav,
            PREVIEW_SAMPLE_RATE,
            0.0,
            &wrong_wav,
            PREVIEW_SAMPLE_RATE,
            &track,
            bpm,
        );
        assert!(score.chroma_score < 40.0, "chroma={}", score.chroma_score);
        assert!(score.overall_score < 70.0, "overall={}", score.overall_score);
        assert!(!score.should_use_midi("bass", DEFAULT_SMART_HYBRID_THRESHOLD));
    }

    #[test]
    fn fragmented_notes_receive_penalty() {
        let bpm = 120.0;
        let clean_seq = vec![
            (55, 0.0, 1.8),
            (58, 2.0, 1.8),
            (60, 4.0, 1.8),
            (62, 6.0, 1.8),
        ];
        let mut frag_seq = Vec::new();
        for &(p, s, _) in &clean_seq {
            for k in 0..16 {
                frag_seq.push((p, s + k as f64 * 0.11, 0.06));
            }
        }
        let wav = synth_harmonic_sequence(&clean_seq, bpm, PREVIEW_SAMPLE_RATE, 4.5);
        let clean_track = make_track("guitar", false, clean_seq);
        let frag_track = make_track("guitar", false, frag_seq);

        let clean = score_stem_midi_against_wav(
            "guitar",
            &wav,
            PREVIEW_SAMPLE_RATE,
            0.0,
            &wav,
            PREVIEW_SAMPLE_RATE,
            &clean_track,
            bpm,
        );
        let frag = score_stem_midi_against_wav(
            "guitar",
            &wav,
            PREVIEW_SAMPLE_RATE,
            0.0,
            &wav,
            PREVIEW_SAMPLE_RATE,
            &frag_track,
            bpm,
        );
        assert!(
            frag.fragmentation_penalty >= 10.0,
            "frag_pen={}",
            frag.fragmentation_penalty
        );
        assert!(
            clean.overall_score - frag.overall_score >= 10.0,
            "clean={} frag={}",
            clean.overall_score,
            frag.overall_score
        );
    }

    #[test]
    fn drum_onset_alignment_vs_misaligned() {
        let bpm = 120.0;
        let beats: Vec<f64> = (0..12).map(|i| i as f64 * 1.0).collect();
        let shifted_beats: Vec<f64> = beats.iter().map(|&b| b + 0.5).collect();
        let ref_wav = synth_perc_train(&beats, bpm, PREVIEW_SAMPLE_RATE, 6.5);
        let shifted_wav = synth_perc_train(&shifted_beats, bpm, PREVIEW_SAMPLE_RATE, 6.5);

        let good_track = make_track(
            "drums",
            true,
            beats.iter().map(|&b| (36, b, 0.25)).collect(),
        );
        let bad_track = make_track(
            "drums",
            true,
            shifted_beats.iter().map(|&b| (36, b, 0.25)).collect(),
        );

        let good = score_stem_midi_against_wav(
            "drums",
            &ref_wav,
            PREVIEW_SAMPLE_RATE,
            0.0,
            &ref_wav,
            PREVIEW_SAMPLE_RATE,
            &good_track,
            bpm,
        );
        let bad = score_stem_midi_against_wav(
            "drums",
            &ref_wav,
            PREVIEW_SAMPLE_RATE,
            0.0,
            &shifted_wav,
            PREVIEW_SAMPLE_RATE,
            &bad_track,
            bpm,
        );
        assert!(good.overall_score >= 85.0, "good={}", good.overall_score);
        assert!(bad.overall_score < 60.0, "bad={}", bad.overall_score);
    }

    #[test]
    fn silent_stem_returns_zero_and_stays_audio() {
        let bpm = 120.0;
        let silent = vec![1e-4f32; (4.0 * PREVIEW_SAMPLE_RATE as f64) as usize];
        let track = make_track("piano", false, vec![(60, 0.0, 1.0)]);

        let score = score_stem_midi_against_wav(
            "piano",
            &silent,
            PREVIEW_SAMPLE_RATE,
            0.0,
            &silent,
            PREVIEW_SAMPLE_RATE,
            &track,
            bpm,
        );
        assert_eq!(score.overall_score, 0.0);
        assert!(!score.should_use_midi("piano", DEFAULT_SMART_HYBRID_THRESHOLD));
    }

    #[test]
    fn vocals_and_threshold_boundary() {
        let perfect = StemConfidenceScore {
            chroma_score: 100.0,
            onset_score: 100.0,
            dynamics_score: 100.0,
            fragmentation_penalty: 0.0,
            overall_score: 100.0,
            active_frame_ratio: 1.0,
        };
        assert!(!perfect.should_use_midi("vocals", DEFAULT_SMART_HYBRID_THRESHOLD));

        let at_edge = StemConfidenceScore {
            overall_score: 82.0,
            ..perfect
        };
        let just_below = StemConfidenceScore {
            overall_score: 81.99,
            ..perfect
        };
        assert!(at_edge.should_use_midi("bass", 82.0));
        assert!(!just_below.should_use_midi("bass", 82.0));
    }
}
