//! Pure-Rust 4-band audio dynamics & expression analyzer for AI Song Import.
//!
//! Computes a 20 ms hop multi-band RMS envelope (Low < 200 Hz, Mid 200–2500 Hz,
//! High > 2500 Hz, Full) from a prepared mono WAV so imported MIDI notes mirror
//! the real loudness contour of the original recording (velocities + CC 11 swells).
//!
//! Zero external DSP crate dependencies — compiles identically on desktop and mobile.

use crate::audio::analysis::TranscribedNote;
use crate::audio::clips::load_wav_mono;
use std::collections::HashMap;
use std::f32::consts::PI;
use std::path::Path;

const HOP_SECS: f64 = 0.020; // 20 ms hop
const SILENT_RMS_FLOOR: f32 = 1e-5;
const NEUTRAL_FALLBACK_RMS: f32 = 0.55;
const CC11_FLOOR: u8 = 40;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DynamicsBand {
    Low,
    Mid,
    High,
    Full,
}

/// High-energy percussive transient detected from a stem's sub-band RMS envelope.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SubBandTransientPeak {
    pub time_sec: f64,
    pub band: DynamicsBand,
    /// Peak band RMS normalized to the band's p95 (`0.0..=3.0`).
    pub norm_rms: f32,
    /// Peak positive onset flux normalized to the band's flux p95 (`0.0..=6.0`).
    pub norm_flux: f32,
    /// True for High-band peaks whose energy sustains past 120–240 ms (Crash Cymbal vs tight Hat).
    pub is_long_cymbal: bool,
}

#[derive(Debug, Clone, Copy)]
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
    fn lowpass(cutoff_hz: f32, sample_rate: f32) -> Self {
        let sr = sample_rate.max(8_000.0);
        let fc = cutoff_hz.clamp(20.0, sr * 0.45);
        let w0 = 2.0 * PI * fc / sr;
        let cos_w0 = w0.cos();
        let sin_w0 = w0.sin();
        let alpha = sin_w0 / std::f32::consts::SQRT_2; // Butterworth Q = 0.7071
        let a0 = 1.0 + alpha;
        Self {
            b0: ((1.0 - cos_w0) * 0.5) / a0,
            b1: (1.0 - cos_w0) / a0,
            b2: ((1.0 - cos_w0) * 0.5) / a0,
            a1: (-2.0 * cos_w0) / a0,
            a2: (1.0 - alpha) / a0,
            z1: 0.0,
            z2: 0.0,
        }
    }

    fn highpass(cutoff_hz: f32, sample_rate: f32) -> Self {
        let sr = sample_rate.max(8_000.0);
        let fc = cutoff_hz.clamp(20.0, sr * 0.45);
        let w0 = 2.0 * PI * fc / sr;
        let cos_w0 = w0.cos();
        let sin_w0 = w0.sin();
        let alpha = sin_w0 / std::f32::consts::SQRT_2;
        let a0 = 1.0 + alpha;
        Self {
            b0: ((1.0 + cos_w0) * 0.5) / a0,
            b1: -(1.0 + cos_w0) / a0,
            b2: ((1.0 + cos_w0) * 0.5) / a0,
            a1: (-2.0 * cos_w0) / a0,
            a2: (1.0 - alpha) / a0,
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

/// 4-band RMS loudness contour sampled at 20 ms frames and normalized by per-band p95.
#[derive(Debug, Clone)]
pub struct AudioDynamicsEnvelope {
    hop_secs: f64,
    low: Vec<f32>,
    mid: Vec<f32>,
    high: Vec<f32>,
    full: Vec<f32>,
    p95_low: f32,
    p95_mid: f32,
    p95_high: f32,
    p95_full: f32,
    is_silent: bool,
}

fn percentile_95(values: &[f32]) -> f32 {
    let mut non_zero: Vec<f32> = values
        .iter()
        .copied()
        .filter(|v| v.is_finite() && *v > SILENT_RMS_FLOOR)
        .collect();
    if non_zero.is_empty() {
        return 0.0;
    }
    non_zero.sort_unstable_by(|a, b| a.total_cmp(b));
    let idx = ((non_zero.len() - 1) as f64 * 0.95).round() as usize;
    non_zero[idx.min(non_zero.len() - 1)]
}

impl AudioDynamicsEnvelope {
    pub fn from_wav_path(path: &Path) -> Result<Self, String> {
        let (samples, sr) = load_wav_mono(path)?;
        Ok(Self::from_samples(&samples, sr))
    }

    pub fn from_samples(samples: &[f32], sample_rate: u32) -> Self {
        let sr = sample_rate.max(8_000);
        let hop = ((sr as f64 * HOP_SECS).round() as usize).max(1);
        let hop_secs = hop as f64 / sr as f64;

        if samples.is_empty() {
            return Self {
                hop_secs,
                low: Vec::new(),
                mid: Vec::new(),
                high: Vec::new(),
                full: Vec::new(),
                p95_low: 0.0,
                p95_mid: 0.0,
                p95_high: 0.0,
                p95_full: 0.0,
                is_silent: true,
            };
        }

        let num_frames = samples.len().div_ceil(hop);
        let mut low = Vec::with_capacity(num_frames);
        let mut mid = Vec::with_capacity(num_frames);
        let mut high = Vec::with_capacity(num_frames);
        let mut full = Vec::with_capacity(num_frames);

        let mut lp = Biquad::lowpass(200.0, sr as f32);
        let mut lp_mid = Biquad::lowpass(2500.0, sr as f32);
        let mut hp = Biquad::highpass(2500.0, sr as f32);

        for chunk in samples.chunks(hop) {
            let mut sum_low = 0.0f64;
            let mut sum_mid = 0.0f64;
            let mut sum_high = 0.0f64;
            let mut sum_full = 0.0f64;

            for &raw in chunk {
                let x = if raw.is_finite() { raw } else { 0.0 };
                let l = lp.process(x);
                let h = hp.process(x);
                let m = lp_mid.process(x - l);

                sum_low += (l as f64) * (l as f64);
                sum_mid += (m as f64) * (m as f64);
                sum_high += (h as f64) * (h as f64);
                sum_full += (x as f64) * (x as f64);
            }

            let inv_n = 1.0 / (chunk.len().max(1) as f64);
            low.push((sum_low * inv_n).sqrt() as f32);
            mid.push((sum_mid * inv_n).sqrt() as f32);
            high.push((sum_high * inv_n).sqrt() as f32);
            full.push((sum_full * inv_n).sqrt() as f32);
        }

        let p95_low = percentile_95(&low);
        let p95_mid = percentile_95(&mid);
        let p95_high = percentile_95(&high);
        let p95_full = percentile_95(&full);
        let is_silent = p95_full <= SILENT_RMS_FLOOR;

        Self {
            hop_secs,
            low,
            mid,
            high,
            full,
            p95_low,
            p95_mid,
            p95_high,
            p95_full,
            is_silent,
        }
    }

    /// Returns normalized RMS energy (`0.0..=1.2`, always finite) for `band` over `[start_sec, end_sec]`.
    pub fn normalized_rms(&self, band: DynamicsBand, start_sec: f64, end_sec: f64) -> f32 {
        if self.is_silent || self.full.is_empty() {
            return NEUTRAL_FALLBACK_RMS;
        }
        let (series, p95) = match band {
            DynamicsBand::Low => (&self.low, self.p95_low),
            DynamicsBand::Mid => (&self.mid, self.p95_mid),
            DynamicsBand::High => (&self.high, self.p95_high),
            DynamicsBand::Full => (&self.full, self.p95_full),
        };
        if p95 <= SILENT_RMS_FLOOR {
            // Band has negligible energy (e.g., pure mid sine has no sub/high); fall back gently to full band.
            return if band != DynamicsBand::Full && self.p95_full > SILENT_RMS_FLOOR {
                self.normalized_rms(DynamicsBand::Full, start_sec, end_sec) * 0.5
            } else {
                NEUTRAL_FALLBACK_RMS
            };
        }

        let lo_sec = start_sec.min(end_sec).max(0.0);
        let hi_sec = start_sec.max(end_sec).max(lo_sec);
        let last_idx = series.len() - 1;
        let i0 = ((lo_sec / self.hop_secs).floor() as usize).min(last_idx);
        let i1 = ((hi_sec / self.hop_secs).ceil() as usize).min(last_idx);

        let mut acc = 0.0f64;
        let mut count = 0usize;
        for &v in &series[i0..=i1] {
            acc += v as f64;
            count += 1;
        }
        let avg = (acc / count.max(1) as f64) as f32;
        let norm = avg / p95;
        if norm.is_finite() {
            norm.clamp(0.0, 1.2)
        } else {
            NEUTRAL_FALLBACK_RMS
        }
    }

    /// Returns `true` when the local full-band RMS around `time_sec` sits below `threshold_ratio`
    /// of the song's `p95` RMS (used to prune phantom drum noise during silent/ambient intros).
    pub fn is_quiet_floor(&self, time_sec: f64, threshold_ratio: f32) -> bool {
        if self.is_silent || self.full.is_empty() {
            return false;
        }
        let norm = self.normalized_rms(
            DynamicsBand::Full,
            (time_sec - 0.025).max(0.0),
            time_sec + 0.045,
        );
        norm < threshold_ratio.clamp(0.0, 1.0)
    }

    /// Returns `true` when the local stem envelope exhibits a fresh percussive/bowed
    /// transient attack around `time_sec`, indicating a genuine re-articulation rather than
    /// a sustained-note fragmentation artifact.
    pub fn has_fresh_transient(
        &self,
        band: DynamicsBand,
        time_sec: f64,
        ratio_thresh: f32,
        abs_p95_thresh: f32,
    ) -> bool {
        if self.is_silent || self.full.is_empty() {
            return false;
        }
        let (series, p95) = match band {
            DynamicsBand::Low if self.p95_low > SILENT_RMS_FLOOR => (&self.low, self.p95_low),
            DynamicsBand::Mid if self.p95_mid > SILENT_RMS_FLOOR => (&self.mid, self.p95_mid),
            DynamicsBand::High if self.p95_high > SILENT_RMS_FLOOR => (&self.high, self.p95_high),
            _ => (&self.full, self.p95_full),
        };
        if series.len() < 3 || p95 <= SILENT_RMS_FLOOR {
            return false;
        }
        let idx = ((time_sec.max(0.0) / self.hop_secs).round() as usize).min(series.len() - 1);
        if idx == 0 {
            return true;
        }
        let pre_start = idx.saturating_sub(2);
        let pre_slice = &series[pre_start..idx];
        let pre_mean =
            pre_slice.iter().copied().sum::<f32>() / pre_slice.len().max(1) as f32;
        let post_end = (idx + 2).min(series.len());
        let post_peak = series[idx..post_end]
            .iter()
            .copied()
            .fold(0.0f32, f32::max);
        post_peak > pre_mean * ratio_thresh && (post_peak - pre_mean) > p95 * abs_p95_thresh
    }

    /// Detects sharp high-energy percussive transient peaks in `band` using 1-frame positive
    /// RMS onset flux, rejecting slow swells and quiet ambient floors.
    pub fn detect_subband_transients(
        &self,
        band: DynamicsBand,
        flux_p95_ratio: f32,
        env_p95_ratio: f32,
        min_gap_secs: f64,
    ) -> Vec<SubBandTransientPeak> {
        if self.is_silent || self.full.len() < 4 || self.p95_full <= SILENT_RMS_FLOOR {
            return Vec::new();
        }
        let (series, p95_env) = match band {
            DynamicsBand::Low => (&self.low, self.p95_low),
            DynamicsBand::Mid => (&self.mid, self.p95_mid),
            DynamicsBand::High => (&self.high, self.p95_high),
            DynamicsBand::Full => (&self.full, self.p95_full),
        };
        if series.len() < 4 || p95_env <= SILENT_RMS_FLOOR {
            return Vec::new();
        }

        let mut flux = vec![0.0f32; series.len()];
        for i in 1..series.len() {
            let d = series[i] - series[i - 1];
            if d.is_finite() && d > 0.0 {
                flux[i] = d;
            }
        }
        let p95_flux = percentile_95(&flux);
        if p95_flux <= SILENT_RMS_FLOOR {
            return Vec::new();
        }

        let flux_thresh = p95_flux * flux_p95_ratio.max(0.05);
        let env_thresh = p95_env * env_p95_ratio.max(0.05);
        let full_floor = self.p95_full * 0.22;
        let lag_comp_sec = match band {
            DynamicsBand::Low => 0.010,
            DynamicsBand::Mid => 0.004,
            DynamicsBand::High => 0.0,
            DynamicsBand::Full => 0.004,
        };

        let mut peaks: Vec<SubBandTransientPeak> = Vec::new();
        for i in 1..series.len() - 1 {
            let f = flux[i];
            if f < flux_thresh || series[i] < env_thresh || self.full[i] < full_floor {
                continue;
            }
            if f < flux[i - 1] || f < flux[i + 1] {
                continue;
            }
            // Reject slow orchestral swells: require a genuine rise over 40 ms prior.
            let pre_idx = i.saturating_sub(2);
            if series[i] < series[pre_idx] * 1.28 {
                continue;
            }

            let norm_rms = (series[i] / p95_env).clamp(0.0, 3.0);
            let norm_flux = (f / p95_flux).clamp(0.0, 6.0);
            let is_long_cymbal = if band == DynamicsBand::High {
                let t0 = (i + 7).min(series.len());
                let t1 = (i + 15).min(series.len());
                if t1 > t0 {
                    let tail_mean =
                        series[t0..t1].iter().copied().sum::<f32>() / (t1 - t0) as f32;
                    tail_mean >= series[i] * 0.36 && norm_flux >= 0.95 && norm_rms >= 0.78
                } else {
                    false
                }
            } else {
                false
            };

            // 3-point parabolic sub-frame refinement on onset flux for ~2-3 ms timing precision.
            let denom = flux[i - 1] - 2.0 * f + flux[i + 1];
            let sub_offset = if denom.abs() > 1e-9 {
                (0.5 * (flux[i - 1] - flux[i + 1]) / denom).clamp(-0.5, 0.5) as f64
            } else {
                0.0
            };
            let time_sec = ((i as f64 + sub_offset) * self.hop_secs - lag_comp_sec).max(0.0);
            if let Some(prev) = peaks.last_mut() {
                if time_sec - prev.time_sec < min_gap_secs {
                    if norm_flux > prev.norm_flux {
                        *prev = SubBandTransientPeak {
                            time_sec,
                            band,
                            norm_rms,
                            norm_flux,
                            is_long_cymbal,
                        };
                    }
                    continue;
                }
            }
            peaks.push(SubBandTransientPeak {
                time_sec,
                band,
                norm_rms,
                norm_flux,
                is_long_cymbal,
            });
        }
        peaks
    }

    pub fn p95_full(&self) -> f32 {
        if self.p95_full.is_finite() {
            self.p95_full
        } else {
            0.0
        }
    }

    /// Total duration covered by this envelope in seconds.
    pub fn duration_secs(&self) -> f64 {
        self.full.len() as f64 * self.hop_secs
    }

    /// Returns sorted timestamps (seconds) of positive RMS onset-flux peaks in `band`
    /// meeting `flux_p95_ratio`, `env_p95_ratio`, and 40 ms pre-rise ratio `rise_ratio`.
    /// Used for section-aware articulation gating (e.g. spiccato ostinato vs legato strings).
    pub fn transient_peak_times(
        &self,
        band: DynamicsBand,
        flux_p95_ratio: f32,
        env_p95_ratio: f32,
        rise_ratio: f32,
    ) -> Vec<f64> {
        if self.is_silent || self.full.len() < 4 || self.p95_full <= SILENT_RMS_FLOOR {
            return Vec::new();
        }
        let (series, p95_env) = match band {
            DynamicsBand::Low if self.p95_low > SILENT_RMS_FLOOR => (&self.low, self.p95_low),
            DynamicsBand::Mid if self.p95_mid > SILENT_RMS_FLOOR => (&self.mid, self.p95_mid),
            DynamicsBand::High if self.p95_high > SILENT_RMS_FLOOR => (&self.high, self.p95_high),
            _ => (&self.full, self.p95_full),
        };
        if series.len() < 4 || p95_env <= SILENT_RMS_FLOOR {
            return Vec::new();
        }
        let mut flux = vec![0.0f32; series.len()];
        for i in 1..series.len() {
            let d = series[i] - series[i - 1];
            if d.is_finite() && d > 0.0 {
                flux[i] = d;
            }
        }
        let p95_flux = percentile_95(&flux);
        if p95_flux <= SILENT_RMS_FLOOR {
            return Vec::new();
        }
        let flux_thresh = p95_flux * flux_p95_ratio.max(0.05);
        let env_thresh = p95_env * env_p95_ratio.max(0.05);
        let min_rise = rise_ratio.max(1.0);

        let mut times = Vec::new();
        for i in 2..series.len() - 1 {
            let f = flux[i];
            if f < flux_thresh || series[i] < env_thresh {
                continue;
            }
            if f < flux[i - 1] || f < flux[i + 1] {
                continue;
            }
            if series[i] < series[i - 2] * min_rise {
                continue;
            }
            times.push(i as f64 * self.hop_secs);
        }
        times
    }

    /// Mean linear RMS across active frames where `full[i] >= p95_full * 0.25`.
    pub fn active_rms(&self) -> f32 {
        if self.is_silent || self.full.is_empty() || self.p95_full <= SILENT_RMS_FLOOR {
            return 0.0;
        }
        let thresh = self.p95_full * 0.25;
        let mut acc = 0.0f64;
        let mut count = 0usize;
        for &v in &self.full {
            if v.is_finite() && v >= thresh {
                acc += v as f64;
                count += 1;
            }
        }
        if count == 0 {
            0.0
        } else {
            (acc / count as f64) as f32
        }
    }

    /// Unnormalized mean linear RMS in `[start_sec, end_sec]` (`0.0` when empty/silent, always finite).
    pub fn raw_rms(&self, band: DynamicsBand, start_sec: f64, end_sec: f64) -> f32 {
        if self.is_silent || self.full.is_empty() {
            return 0.0;
        }
        let series = match band {
            DynamicsBand::Low => &self.low,
            DynamicsBand::Mid => &self.mid,
            DynamicsBand::High => &self.high,
            DynamicsBand::Full => &self.full,
        };
        if series.is_empty() {
            return 0.0;
        }
        let lo_sec = start_sec.min(end_sec).max(0.0);
        let hi_sec = start_sec.max(end_sec).max(lo_sec);
        let last_idx = series.len() - 1;
        let i0 = ((lo_sec / self.hop_secs).floor() as usize).min(last_idx);
        let i1 = ((hi_sec / self.hop_secs).ceil() as usize).min(last_idx);

        let mut acc = 0.0f64;
        let mut count = 0usize;
        for &v in &series[i0..=i1] {
            if v.is_finite() {
                acc += v as f64;
                count += 1;
            }
        }
        if count == 0 {
            0.0
        } else {
            let avg = (acc / count as f64) as f32;
            if avg.is_finite() { avg } else { 0.0 }
        }
    }

    /// Normalized `[low, mid, high]` energy shares over active frames (`[0.33, 0.34, 0.33]` when silent).
    pub fn band_shares(&self) -> [f32; 3] {
        if self.is_silent || self.full.is_empty() || self.p95_full <= SILENT_RMS_FLOOR {
            return [0.33, 0.34, 0.33];
        }
        let thresh = self.p95_full * 0.25;
        let mut e_low = 0.0f64;
        let mut e_mid = 0.0f64;
        let mut e_high = 0.0f64;
        for i in 0..self.full.len() {
            if self.full[i] >= thresh {
                let l = self.low[i] as f64;
                let m = self.mid[i] as f64;
                let h = self.high[i] as f64;
                e_low += l * l;
                e_mid += m * m;
                e_high += h * h;
            }
        }
        let total = e_low + e_mid + e_high;
        if !total.is_finite() || total <= 1e-12 {
            return [0.33, 0.34, 0.33];
        }
        [
            (e_low / total) as f32,
            (e_mid / total) as f32,
            (e_high / total) as f32,
        ]
    }
}

#[derive(Debug, Clone)]
pub struct StemAudioProfile {
    pub envelope: AudioDynamicsEnvelope,
    pub active_rms: f32,
    pub p95_rms: f32,
    pub band_shares: [f32; 3],
}

impl StemAudioProfile {
    pub fn from_envelope(envelope: AudioDynamicsEnvelope) -> Self {
        let active_rms = envelope.active_rms();
        let p95_rms = envelope.p95_full();
        let band_shares = envelope.band_shares();
        Self {
            envelope,
            active_rms,
            p95_rms,
            band_shares,
        }
    }
}

#[derive(Debug, Clone)]
pub struct StemDynamicsMap {
    pub mix: AudioDynamicsEnvelope,
    pub stems: HashMap<String, StemAudioProfile>,
}

impl StemDynamicsMap {
    pub fn from_mix_only(mix: AudioDynamicsEnvelope) -> Self {
        Self {
            mix,
            stems: HashMap::new(),
        }
    }

    pub fn from_mix_and_stems(mix_wav: &Path, stem_paths: &[(&str, &Path)]) -> Result<Self, String> {
        let mix = AudioDynamicsEnvelope::from_wav_path(mix_wav)?;
        let mut stems = HashMap::new();
        for &(name, path) in stem_paths {
            if !path.is_file() {
                continue;
            }
            if let Ok(env) = AudioDynamicsEnvelope::from_wav_path(path) {
                stems.insert(name.to_string(), StemAudioProfile::from_envelope(env));
            }
        }
        Ok(Self { mix, stems })
    }

    pub fn envelope_for(&self, stem: Option<&str>) -> &AudioDynamicsEnvelope {
        if let Some(name) = stem {
            if let Some(profile) = self.stems.get(name) {
                if !profile.envelope.is_silent {
                    return &profile.envelope;
                }
            }
        }
        &self.mix
    }

    pub fn stem_profile(&self, stem: Option<&str>) -> Option<&StemAudioProfile> {
        stem.and_then(|name| self.stems.get(name))
    }
}

fn select_band(preset: &str, is_drum: bool, pitch: u8) -> DynamicsBand {
    if is_drum {
        return match pitch {
            35 | 36 | 41 | 43 | 45 | 47 | 48 | 50 => DynamicsBand::Low,
            42 | 44 | 46 | 49 | 51 | 52 | 53 | 54 | 55 | 57 | 59 | 70 => DynamicsBand::High,
            _ => DynamicsBand::Mid,
        };
    }
    match preset {
        "bass" => DynamicsBand::Low,
        "pluck" if pitch >= 79 => DynamicsBand::High,
        _ => DynamicsBand::Mid,
    }
}

fn velocity_bounds(preset: &str, is_drum: bool) -> (f32, f32) {
    if is_drum {
        return (26.0, 126.0);
    }
    match preset {
        "strings" | "brass" | "synth" | "choir" => (24.0, 118.0),
        "bass" => (32.0, 122.0),
        "piano" | "guitar" | "pluck" => (28.0, 120.0),
        _ => (28.0, 118.0),
    }
}

#[inline]
fn is_sustained_preset(preset: &str) -> bool {
    matches!(
        preset,
        "strings" | "brass" | "synth" | "bass" | "bass_drone" | "choir" | "guitar"
    )
}

/// Deterministic micro-variation in `[-3, +3]` so rapid 16ths feel human instead of robotic.
#[inline]
fn deterministic_humanize_delta(start_beat: f64, pitch: u8) -> i32 {
    let q = (start_beat * 16.0).round() as i64;
    let mut h = (q as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ ((pitch as u64) << 7);
    h ^= h >> 30;
    h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h ^= h >> 27;
    (h % 7) as i32 - 3
}

/// Subtle metric groove accenting in `[-6, +6]`.
#[inline]
fn metric_groove_accent(start_beat: f64) -> i32 {
    let bar_phase = start_beat.rem_euclid(4.0);
    if bar_phase < 0.12 || bar_phase > 3.88 {
        6 // Downbeat (Beat 1)
    } else if (bar_phase - 2.0).abs() < 0.12 {
        3 // Beat 3
    } else {
        let sixteenth = (start_beat * 4.0).round() as i64;
        if sixteenth.rem_euclid(2) != 0 {
            -6 // Off-beat 16ths
        } else {
            0
        }
    }
}

/// Maps a transcribed note's audio loudness context + metric position to a musical MIDI velocity.
pub fn shape_note_velocity(
    envelope: &AudioDynamicsEnvelope,
    preset: &str,
    is_drum: bool,
    pitch: u8,
    start_sec: f64,
    start_beat: f64,
) -> u8 {
    let band = select_band(preset, is_drum, pitch);
    let (win_start, win_end) = if is_drum || !is_sustained_preset(preset) {
        ((start_sec - 0.015).max(0.0), start_sec + 0.065)
    } else {
        (start_sec.max(0.0), start_sec + 0.120)
    };

    let band_rms = envelope.normalized_rms(band, win_start, win_end);
    let full_rms = envelope.normalized_rms(DynamicsBand::Full, win_start, win_end);
    let blended = (0.65 * band_rms + 0.35 * full_rms).clamp(0.0, 1.0);
    let curved = blended.powf(0.85);

    let (min_v, max_v) = velocity_bounds(preset, is_drum);
    let base = min_v + curved * (max_v - min_v);
    let accented = base.round() as i32
        + metric_groove_accent(start_beat)
        + deterministic_humanize_delta(start_beat, pitch);

    accented.clamp(min_v as i32, max_v as i32) as u8
}

/// Generates audio-guided `CC 11` expression `(beat, value)` points for sustained instrument tracks
/// (`strings`, `brass`, `synth`, `bass`, `choir`) so phrases bloom smoothly, follow real song swells,
/// and taper gently before release instead of cutting abruptly.
pub fn generate_cc11_expression_curve(
    envelope: &AudioDynamicsEnvelope,
    preset: &str,
    notes: &[TranscribedNote],
    bpm: f32,
    first_downbeat_sec: f64,
) -> Vec<(f64, u8)> {
    if notes.is_empty() || !is_sustained_preset(preset) {
        return Vec::new();
    }

    let safe_bpm = bpm.clamp(40.0, 240.0) as f64;
    let beats_per_sec = safe_bpm / 60.0;
    let secs_per_beat = 60.0 / safe_bpm;
    let band = if matches!(preset, "bass" | "bass_drone") {
        DynamicsBand::Low
    } else {
        DynamicsBand::Mid
    };

    // Build contiguous phrase spans (merging overlapping/adjacent notes separated by <= 120 ms).
    let mut spans: Vec<(f64, f64)> = notes
        .iter()
        .map(|n| (n.start_beat.max(0.0), (n.start_beat + n.duration_beats.max(0.0625)).max(0.0)))
        .collect();
    spans.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)));

    let gap_beats = 0.120 * beats_per_sec;
    let mut phrases: Vec<(f64, f64)> = Vec::new();
    for (s, e) in spans {
        if let Some(last) = phrases.last_mut() {
            if s <= last.1 + gap_beats {
                if e > last.1 {
                    last.1 = e;
                }
                continue;
            }
        }
        phrases.push((s, e));
    }

    let (bloom_sec, taper_sec, max_bloom_frac, bloom_floor, bloom_ratio) = match preset {
        // Atmospheric Pads need a slow, cinematic fade-in swell so 0:00-0:40 intros glide smoothly
        "synth" => (0.45, 0.28, 0.48, 26u8, 0.42f32),
        // Bowed Contrabass / Sub Drone swells gently underneath intro pads
        "bass_drone" => (0.24, 0.18, 0.38, 34u8, 0.54f32),
        "strings" | "choir" => (0.085, 0.095, 0.35, CC11_FLOOR, 0.62f32),
        _ => (0.045, 0.065, 0.35, CC11_FLOOR, 0.62f32), // brass / bass / guitar
    };

    let sample_cc11 = |beat: f64| -> u8 {
        let t_sec = (beat * secs_per_beat + first_downbeat_sec).max(0.0);
        let b_rms = envelope.normalized_rms(band, (t_sec - 0.06).max(0.0), t_sec + 0.08);
        let f_rms = envelope.normalized_rms(DynamicsBand::Full, (t_sec - 0.06).max(0.0), t_sec + 0.08);
        let blended = (0.65 * b_rms + 0.35 * f_rms).clamp(0.0, 1.0);
        let val = 40.0 + blended.powf(0.85) * 87.0;
        (val.round() as i32).clamp(CC11_FLOOR as i32, 127) as u8
    };

    let min_cc11 = bloom_floor.min(CC11_FLOOR);
    let mut out: Vec<(f64, u8)> = Vec::new();
    let push_point = |out: &mut Vec<(f64, u8)>, beat: f64, val: u8, force: bool| {
        let clamped = val.clamp(min_cc11, 127);
        let b = (beat.max(0.0) * 1000.0).round() / 1000.0;
        if let Some(prev) = out.last_mut() {
            if (prev.0 - b).abs() < 1e-3 {
                prev.1 = clamped;
                return;
            }
            // Delta-compress flat spans, emitting at least one anchor point every 0.75 beats.
            if !force && prev.1.abs_diff(clamped) < 3 && (b - prev.0) < 0.75 {
                return;
            }
        }
        out.push((b, clamped));
    };

    for &(p_start, p_end) in &phrases {
        let dur_beats = (p_end - p_start).max(0.0625);
        let start_target = sample_cc11(p_start);

        // 1. Attack bloom ramp (eliminates abrupt button-press onset click on sustained pads/strings)
        let bloom_beats = (bloom_sec * beats_per_sec).min(dur_beats * max_bloom_frac);
        if bloom_beats >= 0.02 {
            let bloom_cap = if preset == "synth" { 54 } else { 72 };
            let bloom_start = ((start_target as f32 * bloom_ratio).round() as u8)
                .clamp(bloom_floor, start_target.min(bloom_cap));
            let bloom_target = if preset == "synth" {
                sample_cc11(p_start + bloom_beats).max(start_target)
            } else {
                start_target
            };
            push_point(&mut out, p_start, bloom_start, true);
            if preset == "synth" && bloom_beats >= 0.25 {
                // Smooth 4-step quadratic ease-in swell for Atmospheric Pads
                for step in 1..4 {
                    let frac = step as f32 / 4.0;
                    let shaped = frac * frac;
                    let val = (bloom_start as f32
                        + (bloom_target.saturating_sub(bloom_start) as f32) * shaped)
                        .round() as u8;
                    push_point(&mut out, p_start + bloom_beats * (frac as f64), val, true);
                }
            } else {
                push_point(
                    &mut out,
                    p_start + bloom_beats * 0.5,
                    ((bloom_start as u16 + bloom_target as u16) / 2) as u8,
                    false,
                );
            }
            push_point(&mut out, p_start + bloom_beats, bloom_target, true);
        } else {
            push_point(&mut out, p_start, start_target, true);
        }

        // 2. Intra-phrase dynamic contour (~1/8-beat steps, delta-compressed >= 3)
        let taper_beats = if dur_beats >= 0.75 {
            (taper_sec * beats_per_sec).min(dur_beats * 0.25)
        } else {
            0.0
        };
        let body_end = (p_end - taper_beats).max(p_start + bloom_beats);
        let mut cursor = p_start + bloom_beats + 0.125;
        while cursor < body_end - 0.02 {
            let v = sample_cc11(cursor);
            push_point(&mut out, cursor, v, false);
            cursor += 0.125;
        }

        // 3. Gentle release taper on phrases >= 0.75 beats (no post-release CC 11 jump so tails decay smoothly)
        if taper_beats > 0.02 {
            let pre_taper = sample_cc11(body_end);
            push_point(&mut out, body_end, pre_taper, false);
            let taper_end_val = ((pre_taper as f32 * 0.68).round() as u8).clamp(CC11_FLOOR, 74);
            let taper_beat = (p_end - 0.015).max(body_end + 0.01);
            push_point(&mut out, taper_beat, taper_end_val, true);
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::analysis::TranscribedNote;

    #[test]
    fn silent_audio_envelope_stays_finite_and_audible() {
        let env = AudioDynamicsEnvelope::from_samples(&vec![0.0f32; 48_000], 48_000);
        let rms = env.normalized_rms(DynamicsBand::Full, 0.0, 0.5);
        assert!(rms.is_finite());
        let vel = shape_note_velocity(&env, "strings", false, 60, 0.25, 0.5);
        assert!(
            (38..=114).contains(&vel),
            "expected musical fallback velocity, got {vel}"
        );
    }

    #[test]
    fn quiet_intro_vs_loud_drop_maps_to_contrasting_velocities_and_cc11_swells() {
        let sr = 48_000u32;
        let mut samples = vec![0.0f32; sr as usize * 4];
        // 0..2s: quiet 440 Hz sine (amp 0.06); 2..4s: loud 440 Hz sine (amp 0.70)
        for (i, s) in samples.iter_mut().enumerate() {
            let t = i as f32 / sr as f32;
            let amp = if t < 2.0 { 0.06 } else { 0.70 };
            *s = (std::f32::consts::TAU * 440.0 * t).sin() * amp;
        }
        let env = AudioDynamicsEnvelope::from_samples(&samples, sr);
        let v_intro = shape_note_velocity(&env, "strings", false, 69, 0.5, 1.0);
        let v_drop = shape_note_velocity(&env, "strings", false, 69, 2.5, 5.0);
        assert!(
            v_drop > v_intro + 25,
            "drop ({v_drop}) should be much louder than intro ({v_intro})"
        );

        // 8-beat held note spanning quiet->loud should produce ascending CC 11 expression points (floor >= 40)
        let notes = vec![TranscribedNote {
            pitch: 69,
            start_beat: 0.0,
            duration_beats: 8.0,
            velocity: 100,
            label: "A4".into(),
        }];
        let curve = generate_cc11_expression_curve(&env, "strings", &notes, 120.0, 0.0);
        assert!(curve.len() >= 4);
        assert!(curve.iter().all(|&(_, v)| (40..=127).contains(&v)));
        let early = curve.iter().find(|&&(b, _)| b >= 1.0).unwrap().1;
        let late = curve.iter().find(|&&(b, _)| b >= 5.0).unwrap().1;
        assert!(late > early + 15, "CC 11 should swell from {early} to {late}");
    }

    #[test]
    fn cc11_does_not_surge_immediately_after_phrase_release() {
        let sr = 48_000u32;
        let samples: Vec<f32> = (0..sr as usize * 3)
            .map(|i| (std::f32::consts::TAU * 440.0 * (i as f32 / sr as f32)).sin() * 0.5)
            .collect();
        let env = AudioDynamicsEnvelope::from_samples(&samples, sr);
        let notes = vec![TranscribedNote {
            pitch: 60,
            start_beat: 0.0,
            duration_beats: 2.0,
            velocity: 100,
            label: "C4".into(),
        }];
        let curve = generate_cc11_expression_curve(&env, "strings", &notes, 120.0, 0.0);
        // After the phrase ends at beat 2.0, CC 11 must NOT jump upward right after note_off
        let post_release_surge = curve.iter().any(|&(b, v)| b > 2.0 && b < 3.0 && v > 80);
        assert!(
            !post_release_surge,
            "CC 11 must not surge upward immediately after note_off: {curve:?}"
        );
    }

    #[test]
    fn stem_profile_measures_band_shares_and_active_rms() {
        let sr = 48_000u32;
        let n = sr as usize;
        let sub: Vec<f32> = (0..n)
            .map(|i| 0.5 * (2.0 * PI * 60.0 * i as f32 / sr as f32).sin())
            .collect();
        let bright: Vec<f32> = (0..n)
            .map(|i| 0.4 * (2.0 * PI * 5_000.0 * i as f32 / sr as f32).sin())
            .collect();

        let sub_env = AudioDynamicsEnvelope::from_samples(&sub, sr);
        let bright_env = AudioDynamicsEnvelope::from_samples(&bright, sr);

        assert!(sub_env.p95_full() > 0.30);
        assert!(sub_env.active_rms() > 0.30);
        assert!(sub_env.band_shares()[0] > 0.70, "60Hz should dominate Low band");
        assert!(bright_env.band_shares()[2] > 0.70, "5kHz should dominate High band");
        let sum: f32 = bright_env.band_shares().iter().sum();
        assert!((sum - 1.0).abs() < 1e-4);
    }

    #[test]
    fn stem_dynamics_map_handles_silent_and_missing_stems_without_nan() {
        let sr = 48_000u32;
        let mix_samples: Vec<f32> = (0..sr as usize)
            .map(|i| 0.4 * (2.0 * PI * 440.0 * i as f32 / sr as f32).sin())
            .collect();
        let silent = vec![0.0f32; sr as usize];

        let mix_env = AudioDynamicsEnvelope::from_samples(&mix_samples, sr);
        let silent_profile = StemAudioProfile::from_envelope(AudioDynamicsEnvelope::from_samples(&silent, sr));
        assert_eq!(silent_profile.p95_rms, 0.0);
        assert_eq!(silent_profile.active_rms, 0.0);
        assert!(silent_profile.band_shares.iter().all(|v| v.is_finite()));

        let mut map = StemDynamicsMap::from_mix_only(mix_env);
        map.stems.insert("piano".to_string(), silent_profile);
        // Missing stem falls back to mix envelope; silent stem profile stays finite
        assert!(map.envelope_for(Some("nonexistent")).p95_full() > 0.2);
        assert!(map.envelope_for(Some("piano")).raw_rms(DynamicsBand::Mid, 0.0, 0.5).is_finite());
    }

    #[test]
    fn has_fresh_transient_distinguishes_steady_sustain_from_reattack() {
        let sr = 48_000u32;
        let n = sr as usize * 3;
        let mut samples = vec![0.0f32; n];
        for (i, s) in samples.iter_mut().enumerate() {
            let t = i as f32 / sr as f32;
            // Steady 440 Hz tone from 0.2s..1.4s (no transient at 0.80s), then dip + sharp re-attack at 1.60s
            let amp = if (0.2..1.4).contains(&t) {
                0.35
            } else if (1.4..1.6).contains(&t) {
                0.05
            } else if (1.6..2.4).contains(&t) {
                0.65
            } else {
                0.0
            };
            *s = (std::f32::consts::TAU * 440.0 * t).sin() * amp;
        }
        let env = AudioDynamicsEnvelope::from_samples(&samples, sr);
        assert!(
            !env.has_fresh_transient(DynamicsBand::Mid, 0.80, 1.28, 0.08),
            "steady sustained note should not trigger fresh transient at 0.80s"
        );
        assert!(
            env.has_fresh_transient(DynamicsBand::Mid, 1.60, 1.28, 0.08),
            "sharp re-attack at 1.60s must be detected as a fresh transient"
        );
    }

    #[test]
    fn detect_subband_transients_finds_low_kick_and_high_crash_peaks() {
        let sr = 48_000u32;
        let mut samples = vec![0.0f32; sr as usize * 3];
        // Low 75 Hz kick impulse at t=0.50s (80 ms decay)
        let k0 = sr as usize / 2;
        let k1 = (sr as usize * 6) / 10;
        for (k, sample) in samples[k0..k1].iter_mut().enumerate() {
            let dt = k as f32 / sr as f32;
            let env = (-dt * 30.0).exp();
            *sample += (std::f32::consts::TAU * 75.0 * dt).sin() * 0.85 * env;
        }
        // High 5 kHz crash cymbal burst at t=1.50s (350 ms slow decay)
        let c0 = (sr as usize * 3) / 2;
        let c1 = (sr as usize * 19) / 10;
        for (k, sample) in samples[c0..c1].iter_mut().enumerate() {
            let dt = k as f32 / sr as f32;
            let env = (-dt * 3.5).exp();
            *sample += (std::f32::consts::TAU * 5200.0 * dt).sin() * 0.70 * env;
        }
        let env = AudioDynamicsEnvelope::from_samples(&samples, sr);
        let low_pks = env.detect_subband_transients(DynamicsBand::Low, 0.60, 0.35, 0.12);
        assert!(
            low_pks.iter().any(|p| (p.time_sec - 0.50).abs() <= 0.04),
            "expected low kick peak near 0.50s, got {low_pks:?}"
        );
        let high_pks = env.detect_subband_transients(DynamicsBand::High, 0.60, 0.35, 0.12);
        assert!(
            high_pks
                .iter()
                .any(|p| (p.time_sec - 1.50).abs() <= 0.04 && p.is_long_cymbal),
            "expected long cymbal crash peak near 1.50s, got {high_pks:?}"
        );
    }

    #[test]
    fn transient_peak_times_detects_rhythmic_staccato_and_stays_quiet_on_legato() {
        let sr = 48_000u32;
        let mut samples = vec![0.0f32; sr as usize * 4];
        // 0.0..2.0s: smooth sustained 440 Hz legato string chord (no re-attacks after 0.15s)
        for (i, sample) in samples[..(sr as usize * 2)].iter_mut().enumerate() {
            let t = i as f32 / sr as f32;
            let fade_in = (t / 0.15).min(1.0);
            *sample = (std::f32::consts::TAU * 440.0 * t).sin() * 0.40 * fade_in;
        }
        // 2.0..4.0s: fast 16th-note spiccato ostinato (sharp bow attack every 125 ms = 8/sec)
        for step in 0..16usize {
            let start = sr as usize * 2 + (step * sr as usize) / 8;
            let end = (start + sr as usize / 10).min(samples.len());
            for (k, sample) in samples[start..end].iter_mut().enumerate() {
                let dt = k as f32 / sr as f32;
                let env = (-dt * 28.0).exp();
                *sample += (std::f32::consts::TAU * 520.0 * dt).sin() * 0.55 * env;
            }
        }
        let env = AudioDynamicsEnvelope::from_samples(&samples, sr);
        let peaks = env.transient_peak_times(DynamicsBand::Mid, 0.45, 0.18, 1.22);
        let legato_peaks = peaks.iter().filter(|&&t| (0.25..1.90).contains(&t)).count();
        let ostinato_peaks = peaks.iter().filter(|&&t| (2.0..4.0).contains(&t)).count();
        assert!(
            legato_peaks <= 1,
            "smooth legato section should have <=1 transient peak, got {legato_peaks} ({peaks:?})"
        );
        assert!(
            ostinato_peaks >= 10,
            "spiccato ostinato section should have >=10 transient peaks, got {ostinato_peaks} ({peaks:?})"
        );
    }

    #[test]
    fn synth_pad_cc11_curve_has_slow_smooth_fade_in_swell() {
        let sr = 48_000u32;
        let samples: Vec<f32> = (0..sr as usize * 4)
            .map(|i| (std::f32::consts::TAU * 330.0 * (i as f32 / sr as f32)).sin() * 0.45)
            .collect();
        let env = AudioDynamicsEnvelope::from_samples(&samples, sr);
        // 6-beat (3.0s at 120 BPM) held intro Atmospheric Pad chord
        let notes = vec![TranscribedNote {
            pitch: 67,
            start_beat: 0.0,
            duration_beats: 6.0,
            velocity: 88,
            label: "G4".into(),
        }];
        let curve = generate_cc11_expression_curve(&env, "synth", &notes, 120.0, 0.0);
        assert!(curve.len() >= 5, "expected smooth multi-step pad swell, got {curve:?}");

        let first = curve[0];
        let peak_val = curve.iter().map(|&(_, v)| v).max().unwrap_or(0);
        // First point at beat 0 must start well below peak for a gentle fade-in (not an abrupt hit)
        assert!(
            first.1 <= 58 && peak_val >= first.1 + 35,
            "pad attack should start softly (<=58) and swell by >=35 CC11: first={first:?}, peak={peak_val}, curve={curve:?}"
        );
        // Peak should not be reached in < 0.30s (0.60 beats at 120 BPM) — slow atmospheric swell!
        let first_near_peak_beat = curve
            .iter()
            .find(|&&(_, v)| v + 8 >= peak_val)
            .map(|&(b, _)| b)
            .unwrap_or(0.0);
        assert!(
            first_near_peak_beat >= 0.60,
            "pad fade-in should take >= 300 ms (0.60 beats at 120 BPM), reached peak at beat {first_near_peak_beat:.3}: {curve:?}"
        );
    }
}
