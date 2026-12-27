//! Pure-Rust Stem-Guided Drum & 808 Sub-Bass MIDI Transcribers.
//!
//! Designed to run on Demucs-isolated `drums.wav` and `bass.wav` stems so that:
//! - Quiet verse trap drums (kicks, claps, crisp 16th hi-hats) are recovered cleanly
//!   even when full-mix models like YourMT3+ miss them under dense guitar arpeggios.
//! - Deep 808 sub-bass notes (`28–190 Hz`) and continuous pitch-bend glides are
//!   captured as 100% pure editable MIDI notes + 14-bit `PitchBend` events.
//! - Electronic/Trap timbre detection selects Project Harp's built-in Studio 808
//!   synth (`bank = 129`) automatically when appropriate.
//!
//! Pure Rust with zero external DSP dependencies — compiles on desktop and mobile.

use crate::audio::analysis::{midi_to_label, TranscribedNote};
use crate::audio::sequencer::ControlEventKind;
use crate::midi_import::{drum_note_to_label, TranscribedControlEvent};
use std::f32::consts::TAU;

#[derive(Debug, Clone)]
pub struct DrumStemTranscription {
    pub notes: Vec<TranscribedNote>,
    pub is_electronic_trap: bool,
    pub kick_count: usize,
    pub snare_clap_count: usize,
    pub hat_count: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuitarTimbre {
    AcousticNylon,
    CleanElectric,
    DistortedElectric,
}

/// Classifies an isolated `guitar.wav` stem into `DistortedElectric`, `CleanElectric`,
/// or `AcousticNylon` using active-frame crest factor and 1.4–4.8 kHz harmonic density.
pub fn classify_guitar_stem_timbre(samples: &[f32], sample_rate: u32) -> GuitarTimbre {
    if samples.len() < 1024 || sample_rate < 8_000 {
        return GuitarTimbre::AcousticNylon;
    }
    let sr = sample_rate as f32;
    let frame_len = (sample_rate / 10).max(64) as usize; // 100 ms non-overlapping
    let mut low_bp = Biquad::bandpass(320.0, 0.70, sr);
    let mut hi_bp = Biquad::bandpass(2600.0, 0.75, sr);

    struct FrameStat {
        rms: f32,
        crest_db: f32,
        low_sq: f64,
        hi_sq: f64,
    }

    let mut stats: Vec<FrameStat> = Vec::with_capacity(samples.len() / frame_len + 1);
    let mut all_rms: Vec<f32> = Vec::with_capacity(samples.len() / frame_len + 1);

    for chunk in samples.chunks_exact(frame_len) {
        let mut sq = 0.0f64;
        let mut peak = 0.0f32;
        let mut low_sq = 0.0f64;
        let mut hi_sq = 0.0f64;
        for &raw in chunk {
            let x = if raw.is_finite() { raw } else { 0.0 };
            sq += (x * x) as f64;
            peak = peak.max(x.abs());
            let l = low_bp.process(x);
            let h = hi_bp.process(x);
            low_sq += (l * l) as f64;
            hi_sq += (h * h) as f64;
        }
        let rms = (sq / frame_len as f64).sqrt() as f32;
        let crest_db = if rms > 1e-6 {
            20.0 * (peak / rms).max(1.0).log10()
        } else {
            20.0
        };
        all_rms.push(rms);
        stats.push(FrameStat {
            rms,
            crest_db,
            low_sq,
            hi_sq,
        });
    }

    let p95_rms = percentile(&all_rms, 0.95);
    if p95_rms < 1e-4 {
        return GuitarTimbre::AcousticNylon;
    }

    let mut active_crests: Vec<f32> = Vec::new();
    let mut sum_low = 0.0f64;
    let mut sum_hi = 0.0f64;
    for st in &stats {
        if st.rms > 0.20 * p95_rms {
            active_crests.push(st.crest_db);
            sum_low += st.low_sq;
            sum_hi += st.hi_sq;
        }
    }
    if active_crests.len() < 3 {
        return GuitarTimbre::AcousticNylon;
    }

    let median_crest_db = percentile(&active_crests, 0.50);
    let hi_mid_ratio = (sum_hi.sqrt() / sum_low.sqrt().max(1e-6)) as f32;

    if median_crest_db <= 12.5 && hi_mid_ratio >= 0.60 {
        GuitarTimbre::DistortedElectric
    } else if median_crest_db <= 15.0 && hi_mid_ratio >= 0.46 {
        GuitarTimbre::CleanElectric
    } else {
        GuitarTimbre::AcousticNylon
    }
}

#[derive(Debug, Clone)]
pub struct BassStemTranscription {
    pub notes: Vec<TranscribedNote>,
    pub control_events: Vec<TranscribedControlEvent>,
    pub is_808_sub: bool,
    pub is_picked: bool,
}

#[derive(Clone, Copy)]
struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}

impl Biquad {
    fn lowpass(freq_hz: f32, q: f32, sr: f32) -> Self {
        let safe_sr = sr.max(8_000.0);
        let fc = freq_hz.clamp(20.0, safe_sr * 0.45);
        let w0 = TAU * fc / safe_sr;
        let cos_w0 = w0.cos();
        let alpha = w0.sin() / (2.0 * q.max(0.2));
        let inv_a0 = 1.0 / (1.0 + alpha).max(1e-6);
        Self {
            b0: ((1.0 - cos_w0) * 0.5) * inv_a0,
            b1: (1.0 - cos_w0) * inv_a0,
            b2: ((1.0 - cos_w0) * 0.5) * inv_a0,
            a1: (-2.0 * cos_w0) * inv_a0,
            a2: (1.0 - alpha) * inv_a0,
            z1: 0.0,
            z2: 0.0,
        }
    }

    fn highpass(freq_hz: f32, q: f32, sr: f32) -> Self {
        let safe_sr = sr.max(8_000.0);
        let fc = freq_hz.clamp(20.0, safe_sr * 0.45);
        let w0 = TAU * fc / safe_sr;
        let cos_w0 = w0.cos();
        let alpha = w0.sin() / (2.0 * q.max(0.2));
        let inv_a0 = 1.0 / (1.0 + alpha).max(1e-6);
        Self {
            b0: ((1.0 + cos_w0) * 0.5) * inv_a0,
            b1: (-(1.0 + cos_w0)) * inv_a0,
            b2: ((1.0 + cos_w0) * 0.5) * inv_a0,
            a1: (-2.0 * cos_w0) * inv_a0,
            a2: (1.0 - alpha) * inv_a0,
            z1: 0.0,
            z2: 0.0,
        }
    }

    fn bandpass(freq_hz: f32, q: f32, sr: f32) -> Self {
        let safe_sr = sr.max(8_000.0);
        let fc = freq_hz.clamp(20.0, safe_sr * 0.45);
        let w0 = TAU * fc / safe_sr;
        let cos_w0 = w0.cos();
        let alpha = w0.sin() / (2.0 * q.max(0.2));
        let inv_a0 = 1.0 / (1.0 + alpha).max(1e-6);
        Self {
            b0: alpha * inv_a0,
            b1: 0.0,
            b2: -alpha * inv_a0,
            a1: (-2.0 * cos_w0) * inv_a0,
            a2: (1.0 - alpha) * inv_a0,
            z1: 0.0,
            z2: 0.0,
        }
    }

    #[inline]
    fn process(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        if y.is_finite() {
            y
        } else {
            self.z1 = 0.0;
            self.z2 = 0.0;
            0.0
        }
    }
}

fn percentile(vals: &[f32], q: f32) -> f32 {
    let mut active: Vec<f32> = vals.iter().copied().filter(|&v| v > 1e-6 && v.is_finite()).collect();
    if active.is_empty() {
        return 0.0;
    }
    active.sort_unstable_by(|a, b| a.total_cmp(b));
    let idx = ((active.len() - 1) as f32 * q.clamp(0.0, 1.0)).round() as usize;
    active[idx.min(active.len() - 1)]
}

fn local_mean_window(curve: &[f32], idx: usize, radius: usize) -> f32 {
    let start = idx.saturating_sub(radius);
    let end = (idx + radius + 1).min(curve.len());
    if end <= start {
        return 0.0;
    }
    let sum: f32 = curve[start..end].iter().sum();
    sum / (end - start) as f32
}

/// Detects drum onsets on a single band RMS envelope using adaptive local-mean thresholding
/// and half-wave novelty peak picking with refractory periods.
fn pick_band_onsets(
    rms: &[f32],
    hop_secs: f64,
    refractory_secs: f64,
    min_global_ratio: f32,
    novelty_mult: f32,
    novelty_floor: f32,
) -> Vec<(usize, f32)> {
    let n = rms.len();
    if n < 4 {
        return Vec::new();
    }
    let p95 = percentile(rms, 0.95);
    if p95 < 1e-4 {
        return Vec::new();
    }

    let mut nov = vec![0.0f32; n];
    for i in 1..n {
        nov[i] = (rms[i] - rms[i - 1]).max(0.0);
    }
    let nov_p95 = percentile(&nov, 0.95).max(1e-5);
    let local_radius = ((0.25 / hop_secs).round() as usize).max(4);
    let refractory_frames = ((refractory_secs / hop_secs).round() as usize).max(1);
    let global_floor = p95 * min_global_ratio;
    let abs_nov_floor = (nov_p95 * novelty_floor).max(1e-5);

    let mut hits: Vec<(usize, f32)> = Vec::new();
    let mut last_hit: Option<usize> = None;

    for i in 1..n - 1 {
        let cur_nov = nov[i];
        if cur_nov < nov[i - 1] || cur_nov < nov[i + 1] || cur_nov <= abs_nov_floor {
            continue;
        }
        let local_nov = local_mean_window(&nov, i, local_radius);
        if cur_nov < local_nov * novelty_mult + abs_nov_floor * 0.5 {
            continue;
        }
        // Check peak band energy right at/after the onset transient (within 15 ms)
        let peak_end = (i + 3).min(n);
        let peak_rms = rms[i..peak_end].iter().copied().fold(0.0f32, f32::max);
        if peak_rms < global_floor {
            continue;
        }
        if let Some(prev) = last_hit {
            if i < prev + refractory_frames {
                // If this new hit is significantly louder and past half the refractory, replace
                if i >= prev + refractory_frames / 2
                    && hits.last().is_some_and(|&(_, prev_rms)| peak_rms > prev_rms * 1.4)
                {
                    hits.pop();
                    hits.push((i, peak_rms));
                    last_hit = Some(i);
                }
                continue;
            }
        }
        hits.push((i, peak_rms));
        last_hit = Some(i);
    }
    hits
}

/// Adaptive hi-hat onset detector using a 2-second local reference window so steady verse
/// 8th/16th hats track cleanly across quiet verses and loud drops without snare double-triggers.
fn pick_hat_onsets_adaptive(
    rms: &[f32],
    hop_secs: f64,
    refractory_secs: f64,
    min_global_ratio: f32,
    novelty_mult: f32,
    novelty_floor: f32,
) -> Vec<(usize, f32)> {
    let n = rms.len();
    if n < 4 {
        return Vec::new();
    }
    let p95 = percentile(rms, 0.95);
    if p95 < 1e-4 {
        return Vec::new();
    }
    let mut nov = vec![0.0f32; n];
    for i in 1..n {
        nov[i] = (rms[i] - rms[i - 1]).max(0.0);
    }
    let nov_p95 = percentile(&nov, 0.95).max(1e-5);
    let fast_radius = ((0.25 / hop_secs).round() as usize).max(4);
    let slow_radius = ((1.00 / hop_secs).round() as usize).max(16); // ±1s = 2s window
    let refractory_frames = ((refractory_secs / hop_secs).round() as usize).max(1);
    let global_floor = p95 * min_global_ratio;
    let abs_nov_floor = (nov_p95 * novelty_floor).max(1e-5);

    let mut hits: Vec<(usize, f32)> = Vec::new();
    let mut last_hit: Option<usize> = None;

    for i in 1..n - 1 {
        let cur_nov = nov[i];
        if cur_nov < nov[i - 1] || cur_nov < nov[i + 1] || cur_nov <= abs_nov_floor {
            continue;
        }
        let local_nov = local_mean_window(&nov, i, fast_radius);
        let two_sec_mean = local_mean_window(rms, i, slow_radius);
        let adaptive_floor = global_floor.min((two_sec_mean * 1.45).max(p95 * 0.14));
        if cur_nov < local_nov * novelty_mult + abs_nov_floor * 0.45 {
            continue;
        }
        let peak_end = (i + 3).min(n);
        let peak_rms = rms[i..peak_end].iter().copied().fold(0.0f32, f32::max);
        if peak_rms < adaptive_floor {
            continue;
        }
        if let Some(prev) = last_hit {
            if i < prev + refractory_frames {
                if i >= prev + refractory_frames / 2
                    && hits.last().is_some_and(|&(_, prev_rms)| peak_rms > prev_rms * 1.4)
                {
                    hits.pop();
                    hits.push((i, peak_rms));
                    last_hit = Some(i);
                }
                continue;
            }
        }
        hits.push((i, peak_rms));
        last_hit = Some(i);
    }
    hits
}

/// Pure-Rust multi-band hybrid drum stem transcriber (Kick, Snare/Clap, Closed/Open Hat).
pub fn transcribe_drum_stem_hybrid(
    samples: &[f32],
    sample_rate: u32,
    bpm: f32,
    first_downbeat_sec: f64,
) -> DrumStemTranscription {
    if samples.len() < 1024 || sample_rate < 8_000 {
        return DrumStemTranscription {
            notes: Vec::new(),
            is_electronic_trap: false,
            kick_count: 0,
            snare_clap_count: 0,
            hat_count: 0,
        };
    }

    let sr = sample_rate as f32;
    let hop = ((sr * 0.005).round() as usize).max(16); // 5 ms hop
    let hop_secs = hop as f64 / sr as f64;
    let beats_per_sec = bpm.clamp(40.0, 240.0) as f64 / 60.0;
    let num_frames = samples.len().div_ceil(hop);

    let mut kick_hp = Biquad::highpass(35.0, 0.707, sr);
    let mut kick_lp = Biquad::lowpass(145.0, 0.707, sr);
    let mut snare_body_bp = Biquad::bandpass(750.0, 0.65, sr);
    let mut snare_snap_bp = Biquad::bandpass(4_200.0, 0.85, sr);
    let mut hat_hp = Biquad::highpass(7_600.0, 0.75, sr);
    let mut sub_lp = Biquad::lowpass(72.0, 0.8, sr);

    let mut kick_rms = Vec::with_capacity(num_frames);
    let mut snare_body_rms = Vec::with_capacity(num_frames);
    let mut snare_snap_rms = Vec::with_capacity(num_frames);
    let mut snare_comb_rms = Vec::with_capacity(num_frames);
    let mut hat_rms = Vec::with_capacity(num_frames);
    let mut sub_rms = Vec::with_capacity(num_frames);

    for chunk in samples.chunks(hop) {
        let mut sk = 0.0f32;
        let mut sb = 0.0f32;
        let mut ss = 0.0f32;
        let mut sh = 0.0f32;
        let mut ssub = 0.0f32;
        for &x in chunk {
            let k = kick_lp.process(kick_hp.process(x));
            let b = snare_body_bp.process(x);
            let sn = snare_snap_bp.process(x);
            let h = hat_hp.process(x);
            let sub = sub_lp.process(x);
            sk += k * k;
            sb += b * b;
            ss += sn * sn;
            sh += h * h;
            ssub += sub * sub;
        }
        let inv = 1.0 / chunk.len().max(1) as f32;
        let k_val = (sk * inv).sqrt();
        let b_val = (sb * inv).sqrt();
        let s_val = (ss * inv).sqrt();
        let h_val = (sh * inv).sqrt();
        kick_rms.push(k_val);
        snare_body_rms.push(b_val);
        snare_snap_rms.push(s_val);
        snare_comb_rms.push(b_val * 0.55 + s_val * 0.45);
        hat_rms.push(h_val);
        sub_rms.push((ssub * inv).sqrt());
    }

    let kick_p95 = percentile(&kick_rms, 0.95).max(1e-5);
    let snare_snap_p95 = percentile(&snare_snap_rms, 0.95).max(1e-5);

    let kick_hits = pick_band_onsets(&kick_rms, hop_secs, 0.195, 0.38, 3.00, 0.28);
    let raw_snare_hits = pick_band_onsets(&snare_comb_rms, hop_secs, 0.260, 0.40, 3.30, 0.30);
    // Reject kick-coupled false snare hits within ±20 ms using normalized band ratios so real
    // simultaneous kick + snare/clap backbeats are preserved.
    let kick_reject_frames = ((0.020 / hop_secs).round() as usize).max(1);
    let snare_hits: Vec<(usize, f32)> = raw_snare_hits
        .into_iter()
        .filter(|&(frame, _)| {
            let near_kick = kick_hits
                .iter()
                .find(|&&(kf, _)| kf.abs_diff(frame) <= kick_reject_frames);
            if let Some(&(kf, _)) = near_kick {
                let peak_end = (frame + 3).min(num_frames);
                let snap_peak = snare_snap_rms[frame..peak_end]
                    .iter()
                    .copied()
                    .fold(0.0f32, f32::max);
                snap_peak > kick_rms[kf] * 0.12
                    && (snap_peak / snare_snap_p95) > (kick_rms[kf] / kick_p95) * 0.45
            } else {
                true
            }
        })
        .collect();
    let hat_hits = pick_hat_onsets_adaptive(&hat_rms, hop_secs, 0.095, 0.24, 2.50, 0.20);

    let snare_p95 = percentile(&snare_comb_rms, 0.95).max(1e-5);
    let hat_p95 = percentile(&hat_rms, 0.95).max(1e-5);
    let sub_p95 = percentile(&sub_rms, 0.95);

    let mut notes: Vec<TranscribedNote> =
        Vec::with_capacity(kick_hits.len() + snare_hits.len() + hat_hits.len());

    let to_vel = |amp: f32, p95: f32, lo: f32, hi: f32| -> u8 {
        let ratio = (amp / p95).clamp(0.0, 1.25).powf(0.55);
        (lo + (hi - lo) * ratio.min(1.0)).round().clamp(1.0, 127.0) as u8
    };

    for &(frame, amp) in &kick_hits {
        let t_sec = frame as f64 * hop_secs - first_downbeat_sec;
        if t_sec < -0.02 {
            continue;
        }
        // Transient sharpness / swell guard: reject slow cinematic booms/swells
        let pre_start = frame.saturating_sub(10); // ~50 ms prior at 5 ms hop
        if frame > pre_start {
            let pre_mean = kick_rms[pre_start..frame].iter().sum::<f32>() / (frame - pre_start) as f32;
            if pre_mean > amp * 0.55 {
                continue;
            }
        }
        let start_beat = (t_sec.max(0.0) * beats_per_sec * 1000.0).round() / 1000.0;
        notes.push(TranscribedNote {
            pitch: 36,
            start_beat,
            duration_beats: 0.25,
            velocity: to_vel(amp, kick_p95, 76.0, 124.0),
            label: drum_note_to_label(36).to_string(),
        });
    }

    let mut clap_count = 0usize;
    for &(frame, amp) in &snare_hits {
        let t_sec = frame as f64 * hop_secs - first_downbeat_sec;
        if t_sec < -0.02 {
            continue;
        }
        let end = (frame + 8).min(num_frames);
        let body_e: f32 = snare_body_rms[frame..end].iter().sum();
        let snap_e: f32 = snare_snap_rms[frame..end].iter().sum();
        let is_clap = snap_e > body_e * 0.72;
        if is_clap {
            clap_count += 1;
        }
        let pitch = if is_clap { 39 } else { 38 };
        let start_beat = (t_sec.max(0.0) * beats_per_sec * 1000.0).round() / 1000.0;
        notes.push(TranscribedNote {
            pitch,
            start_beat,
            duration_beats: 0.25,
            velocity: to_vel(amp, snare_p95, 68.0, 118.0),
            label: drum_note_to_label(pitch).to_string(),
        });
    }

    let open_hat_check_frames = ((0.110 / hop_secs).round() as usize).max(6);
    for &(frame, amp) in &hat_hits {
        let t_sec = frame as f64 * hop_secs - first_downbeat_sec;
        if t_sec < -0.02 {
            continue;
        }
        // Check if high-band energy still sustains past 110 ms -> Open Hat (46)
        let tail_idx = (frame + open_hat_check_frames).min(num_frames - 1);
        let tail_amp = hat_rms[tail_idx];
        let pitch = if tail_amp > amp * 0.34 { 46 } else { 42 };
        let start_beat = (t_sec.max(0.0) * beats_per_sec * 1000.0).round() / 1000.0;
        notes.push(TranscribedNote {
            pitch,
            start_beat,
            duration_beats: 0.25,
            velocity: to_vel(amp, hat_p95, 42.0, 102.0),
            label: drum_note_to_label(pitch).to_string(),
        });
    }

    notes.sort_by(|a, b| {
        a.start_beat
            .total_cmp(&b.start_beat)
            .then_with(|| a.pitch.cmp(&b.pitch))
    });

    // Heuristic Electronic/Trap kit classifier:
    // strong sub resonance (<72 Hz vs kick band) + crisp tight hats (not 450ms rock crash/ride) or clap transients
    let sub_ratio = sub_p95 / kick_p95;
    let clap_ratio = if snare_hits.is_empty() {
        0.0
    } else {
        clap_count as f32 / snare_hits.len() as f32
    };
    let tight_hat_ratio = if hat_hits.is_empty() {
        1.0
    } else {
        let tight = hat_hits
            .iter()
            .filter(|&&(frame, amp)| {
                (1..=13).any(|j| {
                    let idx = (frame + j).min(num_frames - 1);
                    hat_rms[idx] < amp * 0.35
                })
            })
            .count();
        tight as f32 / hat_hits.len() as f32
    };
    let no_long_cymbals = hat_hits.is_empty() || tight_hat_ratio >= 0.45;
    let is_electronic_trap = !kick_hits.is_empty()
        && ((clap_ratio >= 0.42 && no_long_cymbals)
            || (sub_ratio >= 0.55 && (hat_hits.is_empty() || tight_hat_ratio >= 0.60))
            || (hat_hits.len() >= kick_hits.len() * 2 && tight_hat_ratio >= 0.65));

    DrumStemTranscription {
        kick_count: kick_hits.len(),
        snare_clap_count: snare_hits.len(),
        hat_count: hat_hits.len(),
        notes,
        is_electronic_trap,
    }
}

/// Estimates fundamental pitch in Hz using YIN cumulative mean normalized difference
/// over `28–190 Hz` (MIDI `22..55`) with sub-octave preference for pure 808 subs.
fn yin_bass_pitch_hz(frame: &[f32], sr: f32) -> Option<(f32, f32)> {
    let min_lag = ((sr / 190.0).floor() as usize).max(4);
    let max_lag = ((sr / 28.0).ceil() as usize).min(frame.len() / 2);
    if max_lag <= min_lag + 2 {
        return None;
    }

    let n = frame.len() - max_lag;
    let mut diff = vec![0.0f32; max_lag + 1];
    for lag in 1..=max_lag {
        let mut sum = 0.0f32;
        for i in 0..n {
            let d = frame[i] - frame[i + lag];
            sum += d * d;
        }
        diff[lag] = sum;
    }

    let mut cmndf = vec![1.0f32; max_lag + 1];
    let mut running = 0.0f32;
    for lag in 1..=max_lag {
        running += diff[lag];
        if running > 1e-8 {
            cmndf[lag] = diff[lag] * (lag as f32) / running;
        }
    }

    // Standard YIN threshold search (0.20) — picks the first deep dip from shortest lag
    let threshold = 0.20f32;
    let mut best_lag = None;
    let mut min_val = f32::MAX;
    let mut min_lag_seen = min_lag;

    for lag in min_lag..=max_lag {
        let v = cmndf[lag];
        if v < min_val {
            min_val = v;
            min_lag_seen = lag;
        }
        if v < threshold {
            let mut l = lag;
            while l < max_lag && cmndf[l + 1] < cmndf[l] {
                l += 1;
            }
            best_lag = Some(l);
            break;
        }
    }

    let mut chosen = best_lag.or(if min_val < 0.42 {
        Some(min_lag_seen)
    } else {
        None
    })?;

    // Sub-octave preference: only switch to `2 * chosen` when it is genuinely MORE periodic
    // than `chosen` (i.e., `chosen` locked onto the 2nd harmonic of a true sub fundamental).
    // A pure wave of period T also has cmndf[2*T] ~= cmndf[T], so requiring a strictly deeper
    // dip prevents halving clean electric/synth bass notes by an octave.
    let doubled = chosen * 2;
    if doubled <= max_lag
        && cmndf[doubled] < (cmndf[chosen] * 0.75).min(0.20)
        && cmndf[chosen] > 0.05
    {
        chosen = doubled;
    }

    // Parabolic interpolation around chosen lag
    let refined = if chosen > min_lag && chosen < max_lag {
        let y0 = cmndf[chosen - 1];
        let y1 = cmndf[chosen];
        let y2 = cmndf[chosen + 1];
        let denom = y0 - 2.0 * y1 + y2;
        if denom.abs() > 1e-6 {
            chosen as f32 + (0.5 * (y0 - y2) / denom).clamp(-0.5, 0.5)
        } else {
            chosen as f32
        }
    } else {
        chosen as f32
    };

    let hz = sr / refined;
    let confidence = (1.0 - cmndf[chosen]).clamp(0.0, 1.0);
    if (28.0..=190.0).contains(&hz) {
        Some((hz, confidence))
    } else {
        None
    }
}

/// Pure-Rust 808 & Sub-Bass pitch + continuous `PitchBend` glide tracker for `bass.wav`.
/// Calls `transcribe_bass_stem` with `prefer_discrete = false` (auto-detecting 808 glides).
pub fn transcribe_bass_stem_808(
    samples: &[f32],
    sample_rate: u32,
    bpm: f32,
    first_downbeat_sec: f64,
) -> BassStemTranscription {
    transcribe_bass_stem(samples, sample_rate, bpm, first_downbeat_sec, false)
}

/// Pure-Rust bass pitch tracker. When `prefer_discrete` is true (e.g. acoustic/rock/orchestral
/// arrangements where drums are not electronic trap), forces discrete note segmentation on
/// 1- and 2-semitone stepwise changes instead of holding a single note with 808 PitchBend glides.
pub fn transcribe_bass_stem(
    samples: &[f32],
    sample_rate: u32,
    bpm: f32,
    first_downbeat_sec: f64,
    prefer_discrete: bool,
) -> BassStemTranscription {
    if samples.len() < 4096 || sample_rate < 8_000 {
        return BassStemTranscription {
            notes: Vec::new(),
            control_events: Vec::new(),
            is_808_sub: false,
            is_picked: false,
        };
    }

    let sr = sample_rate as f32;
    // Downsample gently to ~12 kHz for fast, rock-solid low-frequency YIN analysis
    let decim = (sample_rate / 12_000).max(1) as usize;
    let ana_sr = sr / decim as f32;

    let mut lp1 = Biquad::lowpass(210.0, 0.707, sr);
    let mut lp2 = Biquad::lowpass(210.0, 0.707, sr);
    let mut sub_lp = Biquad::lowpass(95.0, 0.707, sr);
    let mut mid_bp = Biquad::bandpass(175.0, 0.75, sr);
    let mut harm_bp = Biquad::bandpass(420.0, 0.70, sr);
    let mut pick_bp = Biquad::bandpass(1350.0, 0.85, sr);

    let mut filtered = Vec::with_capacity(samples.len() / decim + 1);
    let mut sub_energy = 0.0f64;
    let mut mid_energy = 0.0f64;
    let mut harm_energy = 0.0f64;
    let mut pick_energy = 0.0f64;

    for (idx, &x) in samples.iter().enumerate() {
        let low = lp2.process(lp1.process(x));
        let s = sub_lp.process(x);
        let m = mid_bp.process(x);
        let h = harm_bp.process(x);
        let p = pick_bp.process(x);
        sub_energy += (s * s) as f64;
        mid_energy += (m * m) as f64;
        harm_energy += (h * h) as f64;
        pick_energy += (p * p) as f64;
        if idx % decim == 0 {
            filtered.push(low);
        }
    }

    let win = ((ana_sr * 0.105).round() as usize).clamp(768, 2048); // 105 ms = ~3.5 periods of G1 (49 Hz)
    let hop = ((ana_sr * 0.010).round() as usize).clamp(64, 512); // 10 ms hop
    let hop_secs = hop as f64 / ana_sr as f64;
    let beats_per_sec = bpm.clamp(40.0, 240.0) as f64 / 60.0;

    if filtered.len() < win + hop {
        return BassStemTranscription {
            notes: Vec::new(),
            control_events: Vec::new(),
            is_808_sub: false,
            is_picked: false,
        };
    }

    let num_frames = (filtered.len() - win) / hop;
    let mut frame_rms = Vec::with_capacity(num_frames);
    for i in 0..num_frames {
        let s = i * hop;
        let sq: f32 = filtered[s..s + win].iter().map(|v| v * v).sum();
        frame_rms.push((sq / win as f32).sqrt());
    }

    let p95_rms = percentile(&frame_rms, 0.95);
    if p95_rms < 1e-4 {
        return BassStemTranscription {
            notes: Vec::new(),
            control_events: Vec::new(),
            is_808_sub: false,
            is_picked: false,
        };
    }
    let gate_rms = (p95_rms * 0.11).max(1e-4);

    // Pre-classify 808 sub-bass vs discrete electric/synth bass before note segmentation so
    // non-808 bass lines split cleanly on 1- and 2-semitone stepwise changes instead of holding
    // a flat pitch while pitch bends are discarded.
    let n_samp = samples.len().max(1) as f64;
    let sub_rms = (sub_energy / n_samp).sqrt();
    let harm_rms = (harm_energy / n_samp).sqrt();
    let pick_rms = (pick_energy / n_samp).sqrt();
    let harm_ratio = harm_rms / sub_rms.max(1e-6);
    let pick_ratio = pick_rms / (harm_rms + sub_rms).max(1e-6);
    let is_picked = pick_ratio >= 0.028;
    let is_808_sub_candidate =
        !prefer_discrete && sub_energy > mid_energy * 1.45 && harm_ratio < 0.60;

    // Track continuous fractional MIDI pitch per frame
    let mut raw_frame_midi: Vec<Option<(f32, f32)>> = Vec::with_capacity(num_frames);
    for (i, &rms) in frame_rms.iter().enumerate() {
        if rms < gate_rms {
            raw_frame_midi.push(None);
            continue;
        }
        let s = i * hop;
        if let Some((hz, _conf)) = yin_bass_pitch_hz(&filtered[s..s + win], ana_sr) {
            let midi_f = 69.0 + 12.0 * (hz / 440.0).log2();
            if (22.0..=55.5).contains(&midi_f) {
                raw_frame_midi.push(Some((midi_f, rms)));
            } else {
                raw_frame_midi.push(None);
            }
        } else {
            raw_frame_midi.push(None);
        }
    }

    // 5-frame median filter on voiced pitches to eliminate single-frame YIN jitter
    let mut frame_midi: Vec<Option<(f32, f32)>> = Vec::with_capacity(num_frames);
    for i in 0..num_frames {
        let Some((_, rms)) = raw_frame_midi[i] else {
            frame_midi.push(None);
            continue;
        };
        let lo = i.saturating_sub(2);
        let hi = (i + 3).min(num_frames);
        let mut window: Vec<f32> = raw_frame_midi[lo..hi]
            .iter()
            .filter_map(|opt| opt.map(|(m, _)| m))
            .collect();
        window.sort_unstable_by(|a, b| a.total_cmp(b));
        let med = window[window.len() / 2];
        frame_midi.push(Some((med, rms)));
    }

    // Segment into notes + steady-state-locked PitchBend glide events
    let mut notes: Vec<TranscribedNote> = Vec::new();
    let mut control_events: Vec<TranscribedControlEvent> = Vec::new();

    let min_note_frames = ((0.070 / hop_secs).round() as usize).max(3);
    let max_gap_frames = ((0.055 / hop_secs).round() as usize).max(1);

    let mut i = 0usize;
    while i < num_frames {
        let Some((_start_midi_f, start_rms)) = frame_midi[i] else {
            i += 1;
            continue;
        };
        let start_frame = i;
        // Skip the first ~30 ms pluck attack transient when enough voiced frames follow so
        // string-pluck pitch pull does not bias `root_pitch` sharp by a semitone.
        let mut init_pitches: Vec<f32> = Vec::with_capacity(12);
        for (mf, _) in frame_midi.iter().skip(start_frame).take(16).flatten() {
            init_pitches.push(*mf);
            if init_pitches.len() >= 12 {
                break;
            }
        }
        let slice_for_root = if init_pitches.len() >= 8 {
            &mut init_pitches[3..]
        } else {
            &mut init_pitches[..]
        };
        slice_for_root.sort_unstable_by(|a, b| a.total_cmp(b));
        let root_pitch = slice_for_root[slice_for_root.len() / 2]
            .round()
            .clamp(22.0, 55.0) as u8;

        let mut last_voiced = i;
        let mut gap = 0usize;
        let mut peak_rms = start_rms;
        let mut min_rms_since_peak = start_rms;
        let mut note_pitches: Vec<f32> = vec![frame_midi[i].map(|(m, _)| m).unwrap_or(root_pitch as f32)];
        let mut glide_points: Vec<(usize, f32)> = Vec::new();
        let mut pending_glide: Vec<(usize, f32)> = Vec::new();
        let mut step_change_frames = 0usize;
        let mut last_emitted_bend: i32 = 8192;

        i += 1;
        while i < num_frames {
            if let Some((mf, rms)) = frame_midi[i] {
                let delta = mf - root_pitch as f32;
                // Jump > 2.0 semitones -> always start a new legato bass note
                if delta.abs() > 2.0 {
                    break;
                }
                // Clear rhythmic re-attack on the same pitch (dip below 65% of local peak
                // followed by a >= 1.38x jump after at least 150 ms) starts a new note.
                if delta.abs() < 0.70
                    && i >= start_frame + 15
                    && min_rms_since_peak < peak_rms * 0.65
                    && rms > min_rms_since_peak * 1.38
                {
                    break;
                }
                if rms > peak_rms {
                    peak_rms = rms;
                    min_rms_since_peak = rms;
                } else if rms < min_rms_since_peak {
                    min_rms_since_peak = rms;
                }
                if !is_808_sub_candidate {
                    if delta.abs() >= 0.55 {
                        // Allow initial 60 ms pluck transient to settle toward steady-state root_pitch
                        if i < start_frame + 6 {
                            last_voiced = i;
                            gap = 0;
                            i += 1;
                            continue;
                        }
                        step_change_frames += 1;
                        if step_change_frames >= 4 {
                            // Rewind to the first frame of the new pitch so the new note starts on time
                            i = i.saturating_sub(step_change_frames - 1);
                            break;
                        }
                    } else {
                        step_change_frames = 0;
                        last_voiced = i;
                        note_pitches.push(mf);
                    }
                    gap = 0;
                    i += 1;
                    continue;
                }
                gap = 0;
                last_voiced = i;
                note_pitches.push(mf);
                // Only emit genuine glides (>= 0.65 semitones sustained for >= 4 consecutive frames / 40 ms)
                if delta.abs() >= 0.65 {
                    let bend_val = (8192.0 + (delta / 2.0) * 8191.0)
                        .round()
                        .clamp(0.0, 16_383.0) as i32;
                    pending_glide.push((i, bend_val as f32));
                    if pending_glide.len() >= 4 {
                        for (gf, bv) in pending_glide.drain(..) {
                            let bi = bv.round() as i32;
                            if (bi - last_emitted_bend).abs() >= 400 {
                                glide_points.push((gf, bv));
                                last_emitted_bend = bi;
                            }
                        }
                    }
                } else {
                    pending_glide.clear();
                }
            } else {
                pending_glide.clear();
                step_change_frames = 0;
                gap += 1;
                if gap > max_gap_frames {
                    break;
                }
            }
            i += 1;
        }

        let len_frames = last_voiced.saturating_sub(start_frame) + 1;
        if len_frames < min_note_frames {
            continue;
        }

        let start_sec = start_frame as f64 * hop_secs - first_downbeat_sec;
        let end_sec = (last_voiced + 1) as f64 * hop_secs - first_downbeat_sec;
        if end_sec <= 0.0 {
            continue;
        }
        let clamped_start = start_sec.max(0.0);
        let dur_sec = (end_sec - clamped_start).max(0.05);
        let mut start_beat = clamped_start * beats_per_sec;
        // Gently lock bass onset 60% toward nearest 1/16 note when within 0.10 beats
        let nearest_16th = (start_beat / 0.25).round() * 0.25;
        let grid_err = start_beat - nearest_16th;
        if grid_err.abs() <= 0.10 {
            start_beat -= grid_err * 0.60;
        }
        start_beat = (start_beat.max(0.0) * 1000.0).round() / 1000.0;
        let duration_beats = ((dur_sec * beats_per_sec).clamp(0.125, 16.0) * 1000.0).round() / 1000.0;
        let vel = (74.0 + 48.0 * (peak_rms / p95_rms).clamp(0.0, 1.0).powf(0.55))
            .round()
            .clamp(1.0, 127.0) as u8;

        // Reset PitchBend to center on note attack only when a bend has been or will be emitted
        if !glide_points.is_empty() || !control_events.is_empty() {
            control_events.push(TranscribedControlEvent {
                beat: start_beat,
                kind: ControlEventKind::PitchBend { value: 8192 },
            });
        }
        for (gf, bend_f) in glide_points {
            let g_sec = (gf as f64 * hop_secs - first_downbeat_sec).max(0.0);
            let g_beat = (g_sec * beats_per_sec * 1000.0).round() / 1000.0;
            control_events.push(TranscribedControlEvent {
                beat: g_beat,
                kind: ControlEventKind::PitchBend {
                    value: bend_f.round().clamp(0.0, 16_383.0) as u16,
                },
            });
        }

        let final_pitch = if !is_808_sub_candidate && !note_pitches.is_empty() {
            note_pitches.sort_unstable_by(|a, b| a.total_cmp(b));
            note_pitches[note_pitches.len() / 2]
                .round()
                .clamp(22.0, 55.0) as u8
        } else {
            root_pitch
        };

        notes.push(TranscribedNote {
            pitch: final_pitch,
            start_beat,
            duration_beats,
            velocity: vel,
            label: midi_to_label(final_pitch),
        });
    }

    let is_808_sub = !notes.is_empty() && is_808_sub_candidate;
    if !is_808_sub {
        control_events.clear();
    }

    BassStemTranscription {
        notes,
        control_events,
        is_808_sub,
        is_picked,
    }
}

/// Detects `(start_sec, end_sec)` of the active rhythmic drum section by tracking
/// 0.5 s hops of > 250 Hz transient RMS and requiring >= 3 consecutive seconds
/// above 28% of p95 mid/high RMS (filtering out slow intro/outro sub booms).
pub fn detect_drum_active_window(samples: &[f32], sample_rate: u32) -> Option<(f64, f64)> {
    if samples.is_empty() || sample_rate == 0 {
        return None;
    }
    let sr = sample_rate as f32;
    let hop = (sample_rate / 2).max(1) as usize; // 0.5 s
    let lp_alpha = 1.0 - (-TAU * 350.0 / sr).exp();
    let mut lp1 = 0.0f32;
    let mut lp2 = 0.0f32;
    let mut hops_rms = Vec::with_capacity(samples.len() / hop + 1);

    for chunk in samples.chunks(hop) {
        let mut sum_sq = 0.0f64;
        for &x in chunk {
            let clean = if x.is_finite() { x } else { 0.0 };
            lp1 += lp_alpha * (clean - lp1);
            let hp1 = clean - lp1;
            lp2 += lp_alpha * (hp1 - lp2);
            let hp2 = (hp1 - lp2) as f64;
            sum_sq += hp2 * hp2;
        }
        let rms = (sum_sq / chunk.len().max(1) as f64).sqrt() as f32;
        hops_rms.push(rms);
    }

    let mut non_zero: Vec<f32> = hops_rms.iter().copied().filter(|&r| r > 1e-5).collect();
    if non_zero.is_empty() {
        return None;
    }
    non_zero.sort_by(|a, b| a.total_cmp(b));
    let p95_idx = ((non_zero.len() as f32 * 0.95).floor() as usize).min(non_zero.len() - 1);
    let p95 = non_zero[p95_idx];
    let start_thresh = p95 * 0.14;
    let end_thresh = p95 * 0.12;
    let min_consec = if hops_rms.len() >= 12 { 6 } else { 2 };

    let mut start_hop = None;
    let mut run = 0usize;
    for (idx, &rms) in hops_rms.iter().enumerate() {
        if rms >= start_thresh {
            run += 1;
            if run >= min_consec {
                start_hop = Some(idx + 1 - run);
                break;
            }
        } else {
            run = 0;
        }
    }
    let start_idx = start_hop?;
    let end_idx = hops_rms
        .iter()
        .rposition(|&r| r >= end_thresh)
        .unwrap_or(start_idx)
        .max(start_idx);

    Some((start_idx as f64 * 0.5, (end_idx + 1) as f64 * 0.5))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hybrid_drum_transcriber_detects_trap_kick_clap_and_hats() {
        let sr = 48_000u32;
        let total = sr as usize * 2; // 2 seconds @ 120 BPM (4 beats)
        let mut buf = vec![0.0f32; total];
        let mut rng: u32 = 0xCAFE_BABE;
        let mut next_noise = || {
            rng ^= rng << 13;
            rng ^= rng >> 17;
            rng ^= rng << 5;
            ((rng as i32) as f32) / (i32::MAX as f32)
        };

        // Kicks at 0.0, 0.5, 1.0, 1.5s
        for k_sec in [0.0f32, 0.5, 1.0, 1.5] {
            let start = (k_sec * sr as f32) as usize;
            let mut phase = 0.0f32;
            for i in 0..(sr as usize / 5) {
                if start + i >= total {
                    break;
                }
                let t = i as f32 / sr as f32;
                let freq = 48.0 + 120.0 * (-t / 0.025).exp();
                phase += TAU * freq / sr as f32;
                buf[start + i] += phase.sin() * (-t / 0.09).exp() * 0.85;
            }
        }
        // Claps at 0.5, 1.5s (bright noise burst)
        for c_sec in [0.5f32, 1.5] {
            let start = (c_sec * sr as f32) as usize;
            for i in 0..(sr as usize / 10) {
                if start + i >= total {
                    break;
                }
                let t = i as f32 / sr as f32;
                buf[start + i] += next_noise() * (-t / 0.035).exp() * 0.55;
            }
        }

        let res = transcribe_drum_stem_hybrid(&buf, sr, 120.0, 0.0);
        assert!(res.kick_count >= 3, "expected >=3 kicks, got {}", res.kick_count);
        assert!(
            res.snare_clap_count >= 1,
            "expected >=1 snare/clap, got {}",
            res.snare_clap_count
        );
        assert!(res.is_electronic_trap, "expected electronic trap detection");
    }

    #[test]
    fn bass_808_tracker_recovers_sub_pitch_and_glide() {
        let sr = 48_000u32;
        let total = sr as usize * 2;
        let mut buf = vec![0.0f32; total];
        let mut phase = 0.0f32;
        // 0.1s..1.0s: 55 Hz (A1 = MIDI 33), gliding smoothly up +1 semitone (58.27 Hz) after 0.5s
        for (i, sample) in buf.iter_mut().enumerate().take(total) {
            let t = i as f32 / sr as f32;
            if (0.1..=1.1).contains(&t) {
                let glide = if t > 0.55 {
                    ((t - 0.55) / 0.25).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let hz = 55.0 * 2.0f32.powf(glide / 12.0);
                phase += TAU * hz / sr as f32;
                *sample = phase.sin() * 0.75;
            }
        }

        let res = transcribe_bass_stem_808(&buf, sr, 120.0, 0.0);
        assert!(res.is_808_sub, "expected 808 sub detection");
        assert!(!res.notes.is_empty(), "expected bass note");
        assert_eq!(res.notes[0].pitch, 33, "expected A1 (MIDI 33)");
        assert!(
            res.control_events
                .iter()
                .any(|e| matches!(e.kind, ControlEventKind::PitchBend { value } if value > 9000)),
            "expected upward PitchBend glide event, got {:?}",
            res.control_events
        );
    }

    #[test]
    fn bass_808_steady_note_emits_no_wobble_pitch_bends() {
        let sr = 48_000u32;
        let total = sr as usize * 2;
        let mut buf = vec![0.0f32; total];
        let mut phase = 0.0f32;
        // Steady 55 Hz (A1) with tiny ±0.15 semitone vibrato/jitter
        for (i, sample) in buf.iter_mut().enumerate().take(total) {
            let t = i as f32 / sr as f32;
            if (0.1..=1.2).contains(&t) {
                let jitter = (t * TAU * 4.0).sin() * 0.15;
                let hz = 55.0 * 2.0f32.powf(jitter / 12.0);
                phase += TAU * hz / sr as f32;
                *sample = phase.sin() * 0.75;
            }
        }
        let res = transcribe_bass_stem_808(&buf, sr, 120.0, 0.0);
        assert!(!res.notes.is_empty(), "expected steady bass note");
        assert_eq!(res.notes[0].pitch, 33, "expected A1 (MIDI 33)");
        assert!(
            res.control_events.is_empty(),
            "expected zero wobble pitch bends on steady note, got {:?}",
            res.control_events
        );
    }

    #[test]
    fn detect_drum_active_window_ignores_quiet_intro_booms_and_finds_beat_drop() {
        let sr = 48_000u32;
        let total_secs = 45usize;
        let mut samples = vec![0.0f32; sr as usize * total_secs];
        // 0..15s: quiet slow low-freq boom (<120 Hz)
        for (i, s) in samples[..sr as usize * 15].iter_mut().enumerate() {
            let t = i as f32 / sr as f32;
            *s = (TAU * 55.0 * t).sin() * 0.12;
        }
        // 15..35s: crisp mid/high snare + hat groove (>250 Hz)
        let mut rng: u32 = 0x1234_5678;
        for sec in 15..35 {
            for hit in 0..4 {
                let start = sec * sr as usize + hit * (sr as usize / 4);
                for j in 0..1600 {
                    if start + j >= samples.len() {
                        break;
                    }
                    rng ^= rng << 13;
                    rng ^= rng >> 17;
                    rng ^= rng << 5;
                    let noise = ((rng as i32) as f32) / (i32::MAX as f32);
                    let env = (-(j as f32) / 400.0).exp();
                    samples[start + j] += noise * env * 0.45;
                }
            }
        }
        let (start_sec, end_sec) = detect_drum_active_window(&samples, sr).expect("window");
        assert!((14.5..=16.0).contains(&start_sec), "start={start_sec}");
        assert!((34.0..=36.5).contains(&end_sec), "end={end_sec}");
    }

    #[test]
    fn kick_transient_alone_does_not_spawn_false_snare() {
        let sr = 48_000u32;
        let mut samples = vec![0.0f32; sr as usize * 3];
        // 4 punchy kicks at 0.5s, 1.0s, 1.5s, 2.0s with 160->50 Hz sweep + tiny 160 Hz click (no 2.5-6 kHz snare snap)
        for beat in 0..4 {
            let start = ((beat as f32 + 1.0) * 0.5 * sr as f32) as usize;
            let len = (sr as f32 * 0.14) as usize;
            let mut phase = 0.0f32;
            for j in 0..len {
                if start + j >= samples.len() {
                    break;
                }
                let t = j as f32 / sr as f32;
                let freq = 50.0 + 110.0 * (-t / 0.020).exp();
                phase += TAU * freq / sr as f32;
                let env = (t / 0.001).min(1.0) * (-t / 0.065).exp();
                samples[start + j] += phase.sin() * env * 0.75;
            }
        }
        let res = transcribe_drum_stem_hybrid(&samples, sr, 120.0, 0.0);
        assert!(res.kick_count >= 4, "expected >=4 kicks, got {}", res.kick_count);
        assert_eq!(res.snare_clap_count, 0, "pure kicks must not spawn false snare hits, got {}", res.snare_clap_count);
    }

    #[test]
    fn simultaneous_kick_and_clap_on_same_beat_keeps_both_hits() {
        let sr = 48_000u32;
        let mut samples = vec![0.0f32; sr as usize * 3];
        let mut rng: u32 = 0xDEAD_BEEF;
        // 4 hits at 0.5s, 1.0s, 1.5s, 2.0s: EVERY hit has BOTH a strong kick AND a crisp 4.2kHz clap
        for beat in 0..4 {
            let start = ((beat as f32 + 1.0) * 0.5 * sr as f32) as usize;
            let len = (sr as f32 * 0.14) as usize;
            let mut phase = 0.0f32;
            for j in 0..len {
                if start + j >= samples.len() {
                    break;
                }
                let t = j as f32 / sr as f32;
                let freq = 50.0 + 110.0 * (-t / 0.020).exp();
                phase += TAU * freq / sr as f32;
                let k_env = (t / 0.001).min(1.0) * (-t / 0.065).exp();
                rng ^= rng << 13;
                rng ^= rng >> 17;
                rng ^= rng << 5;
                let noise = ((rng as i32) as f32) / (i32::MAX as f32);
                let c_env = (-t / 0.035).exp();
                samples[start + j] += phase.sin() * k_env * 0.70 + noise * c_env * 0.25;
            }
        }
        let res = transcribe_drum_stem_hybrid(&samples, sr, 120.0, 0.0);
        assert!(res.kick_count >= 4, "expected >=4 kicks, got {}", res.kick_count);
        assert!(res.snare_clap_count >= 3, "simultaneous kick+clap must NOT be suppressed, got {}", res.snare_clap_count);
    }

    #[test]
    fn guitar_timbre_classifier_distinguishes_distorted_clean_and_nylon() {
        let sr = 48_000u32;
        let total = sr as usize * 2;

        // 1. Distorted electric guitar: sustained clipped harmonics @ 330 Hz, low crest, strong 1.4-4.8 kHz
        let mut dist = vec![0.0f32; total];
        for (i, s) in dist.iter_mut().enumerate() {
            let t = i as f32 / sr as f32;
            if (t % 0.5) < 0.42 {
                let raw = (TAU * 330.0 * t).sin() * 3.0 + (TAU * 2200.0 * t).sin() * 6.0;
                *s = raw.tanh() * 0.45;
            }
        }
        assert_eq!(
            classify_guitar_stem_timbre(&dist, sr),
            GuitarTimbre::DistortedElectric
        );

        // 2. Plucked nylon guitar: warm fundamental + 2nd harmonic, fast 80 ms decay, high crest
        let mut nylon = vec![0.0f32; total];
        for (i, s) in nylon.iter_mut().enumerate() {
            let t = i as f32 / sr as f32;
            let local_t = t % 0.5;
            let env = (-local_t / 0.055).exp();
            *s = ((TAU * 220.0 * t).sin() * 0.75 + (TAU * 440.0 * t).sin() * 0.25) * env * 0.6;
        }
        assert_eq!(
            classify_guitar_stem_timbre(&nylon, sr),
            GuitarTimbre::AcousticNylon
        );

        // 3. Sustained clean electric guitar: moderate sustain, gentle harmonics
        let mut clean = vec![0.0f32; total];
        for (i, s) in clean.iter_mut().enumerate() {
            let t = i as f32 / sr as f32;
            let local_t = t % 0.5;
            let env = (-local_t / 0.28).exp();
            *s = ((TAU * 293.66 * t).sin() * 0.50
                + (TAU * 587.33 * t).sin() * 0.25
                + (TAU * 2200.0 * t).sin() * 0.26)
                * env
                * 0.5;
        }
        assert_eq!(
            classify_guitar_stem_timbre(&clean, sr),
            GuitarTimbre::CleanElectric
        );
    }

    #[test]
    fn drum_classifier_separates_rock_crash_kit_from_electronic_trap() {
        let sr = 48_000u32;
        let total = sr as usize * 3;
        let mut buf = vec![0.0f32; total];
        let mut rng: u32 = 0x9E37_79B9;
        let mut next_noise = || {
            rng ^= rng << 13;
            rng ^= rng >> 17;
            rng ^= rng << 5;
            ((rng as i32) as f32) / (i32::MAX as f32)
        };

        // Acoustic rock kicks at 0.0, 0.5, 1.0, 1.5, 2.0, 2.5s (tighter punch, less sub tail)
        for beat in 0..6 {
            let start = (beat as f32 * 0.5 * sr as f32) as usize;
            let mut phase = 0.0f32;
            for i in 0..(sr as usize / 8) {
                if start + i >= total {
                    break;
                }
                let t = i as f32 / sr as f32;
                let freq = 62.0 + 110.0 * (-t / 0.015).exp();
                phase += TAU * freq / sr as f32;
                buf[start + i] += phase.sin() * (-t / 0.045).exp() * 0.70;
            }
        }
        // Acoustic snare with strong 220 Hz body + moderate snap at 0.5, 1.5, 2.5s
        for beat in [1usize, 3, 5] {
            let start = (beat as f32 * 0.5 * sr as f32) as usize;
            for i in 0..(sr as usize / 6) {
                if start + i >= total {
                    break;
                }
                let t = i as f32 / sr as f32;
                buf[start + i] += ((TAU * 220.0 * t).sin() * (-t / 0.04).exp() * 0.55)
                    + (next_noise() * (-t / 0.05).exp() * 0.20);
            }
        }
        // Long 450 ms decaying rock crash/ride wash at 0.0, 1.0, 2.0s (high-passed > 3 kHz)
        let mut prev = 0.0f32;
        for beat in [0usize, 2, 4] {
            let start = (beat as f32 * 0.5 * sr as f32) as usize;
            for i in 0..(sr as usize * 3 / 4) {
                if start + i >= total {
                    break;
                }
                let t = i as f32 / sr as f32;
                let n = next_noise();
                let hp = n - prev;
                prev = n;
                buf[start + i] += hp * (-t / 0.45).exp() * 0.35;
            }
        }

        let res = transcribe_drum_stem_hybrid(&buf, sr, 120.0, 0.0);
        assert!(
            !res.is_electronic_trap,
            "rock drum kit with long crash/ride wash must NOT classify as electronic trap"
        );
    }

    #[test]
    fn bass_classifier_keeps_rock_electric_bass_discrete_without_yin_glides() {
        let sr = 48_000u32;
        let total = sr as usize * 2;
        let mut buf = vec![0.0f32; total];
        // Picked electric bass @ 110 Hz (A2) with strong 220/330/440/550 Hz harmonics + slight vibrato
        let mut phase = 0.0f32;
        for (i, s) in buf.iter_mut().enumerate() {
            let t = i as f32 / sr as f32;
            if (0.1..=1.4).contains(&t) {
                let local_t = t - 0.1;
                let hz = 110.0 * 2.0f32.powf(((t * TAU * 5.0).sin() * 0.85) / 12.0);
                phase += TAU * hz / sr as f32;
                let env = (local_t / 0.005).min(1.0) * (-local_t / 0.55).exp();
                *s = (phase.sin() * 0.45
                    + (phase * 2.0).sin() * 0.40
                    + (phase * 3.0).sin() * 0.32
                    + (phase * 4.0).sin() * 0.22
                    + (phase * 5.0).sin() * 0.14)
                    * env;
            }
        }
        let res = transcribe_bass_stem_808(&buf, sr, 120.0, 0.0);
        assert!(!res.is_808_sub, "harmonic rock electric bass must not classify as 808 sub");
        assert!(
            res.control_events.is_empty(),
            "non-808 electric bass must emit discrete notes with zero noisy YIN pitch bends: {:?}",
            res.control_events
        );
    }

    #[test]
    fn bass_tracker_splits_stepwise_semitone_and_whole_tone_changes_on_non_808_bass() {
        let sr = 48_000u32;
        let total = sr as usize * 4;
        let mut buf = vec![0.0f32; total];
        // Continuous legato G2(43) -> F2(41) -> Eb2(39) -> D2(38), 1 sec each, electric bass harmonics
        let notes_midi = [43u8, 41, 39, 38];
        let mut phase = 0.0f32;
        for (i, s) in buf.iter_mut().enumerate() {
            let sec = i / sr as usize;
            let midi = notes_midi[sec.min(3)];
            let hz = 440.0 * 2.0f32.powf((midi as f32 - 69.0) / 12.0);
            phase += TAU * hz / sr as f32;
            *s = 0.45 * phase.sin()
                + 0.35 * (2.0 * phase).sin()
                + 0.25 * (3.0 * phase).sin()
                + 0.15 * (4.0 * phase).sin();
        }
        let res = transcribe_bass_stem_808(&buf, sr, 120.0, 0.0);
        assert!(!res.is_808_sub);
        let pitches: Vec<u8> = res.notes.iter().map(|n| n.pitch).collect();
        for expected in notes_midi {
            assert!(
                pitches.contains(&expected),
                "missing stepwise bass pitch {expected}; got {:?}",
                pitches
            );
        }
    }

    #[test]
    fn bass_tracker_splits_repeated_same_pitch_pulses() {
        let sr = 48_000u32;
        let total = sr as usize * 2;
        let mut buf = vec![0.0f32; total];
        // 4 repeated G1 (49 Hz) electric bass quarter-note pulses at 0.0, 0.5, 1.0, 1.5s
        // decaying to ~0.30 between attacks (above noise floor so gap never triggers silence)
        let f0 = 49.0f32;
        let mut phase = 0.0f32;
        for (i, s) in buf.iter_mut().enumerate() {
            let t = i as f32 / sr as f32;
            let local_t = t % 0.5;
            let env = (local_t / 0.01).min(1.0) * (0.28 + 0.72 * (-local_t / 0.14).exp());
            phase += TAU * f0 / sr as f32;
            *s = env * (0.45 * phase.sin() + 0.35 * (2.0 * phase).sin() + 0.25 * (3.0 * phase).sin());
        }
        let res = transcribe_bass_stem_808(&buf, sr, 120.0, 0.0);
        assert!(
            res.notes.len() >= 4,
            "expected >= 4 repeated same-pitch bass pulses; got {} ({:?})",
            res.notes.len(),
            res.notes
        );
    }

    #[test]
    fn bass_tracker_locks_to_steady_state_pitch_not_sharp_pluck_transient() {
        let sr = 48_000u32;
        let total = sr as usize * 2;
        let mut buf = vec![0.0f32; total];
        // Electric bass G1 (MIDI 31 = 49.0 Hz) whose first 55 ms pluck pulls +0.85 semitones sharp
        let mut phase = 0.0f32;
        for (i, s) in buf.iter_mut().enumerate() {
            let t = i as f32 / sr as f32;
            if (0.1..=1.5).contains(&t) {
                let lt = t - 0.1;
                let sharp_semi = if lt < 0.055 { 0.85 } else { 0.0 };
                let hz = 49.0 * 2.0f32.powf(sharp_semi / 12.0);
                phase += TAU * hz / sr as f32;
                *s = 0.45 * phase.sin()
                    + 0.35 * (2.0 * phase).sin()
                    + 0.25 * (3.0 * phase).sin()
                    + 0.15 * (4.0 * phase).sin();
            }
        }
        let res = transcribe_bass_stem_808(&buf, sr, 120.0, 0.0);
        assert!(!res.notes.is_empty());
        let longest = res
            .notes
            .iter()
            .max_by(|a, b| a.duration_beats.total_cmp(&b.duration_beats))
            .unwrap();
        assert_eq!(
            longest.pitch, 31,
            "must lock to steady-state G1 (31), not sharp pluck transient (32); got {:?}",
            res.notes
        );
    }
}
