//! Zero-allocation real-time & offline Master Bus Mastering Chain.
//!
//! Processing order (applied right before master volume & output conversion):
//! 1. **Sub-Mono & Stereo Width** (120 Hz 2nd-order Butterworth crossover):
//!    centers sub-bass (`<120 Hz`) strictly to mono for tight 808/kick translation
//!    and gently widens `>120 Hz` stereo side content (`+12%`).
//! 2. **VCA Bus Glue Compressor**:
//!    stereo-linked RMS/peak detector (`-12 dBFS` threshold, `2.2:1` ratio,
//!    `12 ms` attack, `110 ms` release, `+1.5 dB` makeup).
//! 3. **Subtle Analog Warmth & Air**:
//!    gentle `tanh` harmonic glue + subtle `+0.8 dB` high-shelf air at `10 kHz`.
//! 4. **Transparent Lookahead Peak Limiter**:
//!    `1.5 ms` lookahead delay, `-0.8 dBFS` (`0.912`) ceiling, `1.5 ms` attack /
//!    `65 ms` smooth release, hard safety clamp at `±0.98` + NaN/denormal flush.

use std::f32::consts::TAU;

const MAX_LOOKAHEAD_SAMPLES: usize = 512; // Covers >10 ms at 48 kHz (supports up to 192 kHz)
const MAX_ER_SAMPLES: usize = 8192; // Covers >42 ms at 192 kHz
const ER_WET_MIX: f32 = 0.06;
const LIMITER_CEILING: f32 = 0.891; // -1.0 dBFS ceiling for clean streaming/export headroom
const SOFT_LIMIT_KNEE_START: f32 = 0.78; // Soft analog saturation knee above -2.2 dBFS
const SAFETY_CLAMP: f32 = 0.98;
const COMP_THRESHOLD_DB: f32 = -12.0;
const COMP_KNEE_DB: f32 = 4.0; // Smooth soft knee (-14..-10 dBFS)
const COMP_RATIO: f32 = 2.0;
const COMP_MAKEUP_LIN: f32 = 1.26; // +2.0 dB smooth bus glue makeup

#[inline]
fn soft_limit_sample(x: f32) -> f32 {
    let ax = x.abs();
    if ax <= SOFT_LIMIT_KNEE_START {
        return x;
    }
    let headroom = (LIMITER_CEILING - SOFT_LIMIT_KNEE_START).max(1e-4);
    let excess = (ax - SOFT_LIMIT_KNEE_START) / headroom;
    let shaped = SOFT_LIMIT_KNEE_START + headroom * excess.tanh();
    x.signum() * shaped
}

#[inline]
fn flush_denormal(x: f32) -> f32 {
    if !x.is_finite() || x.abs() < 1e-20 {
        0.0
    } else {
        x
    }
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
    fn identity() -> Self {
        Self {
            b0: 1.0,
            b1: 0.0,
            b2: 0.0,
            a1: 0.0,
            a2: 0.0,
            z1: 0.0,
            z2: 0.0,
        }
    }

    fn reset(&mut self) {
        self.z1 = 0.0;
        self.z2 = 0.0;
    }

    fn set_lowpass(&mut self, sr: f32, freq: f32) {
        let safe_sr = sr.max(8_000.0);
        let fc = freq.clamp(20.0, safe_sr * 0.45);
        let w0 = TAU * fc / safe_sr;
        let cos_w0 = w0.cos();
        let alpha = w0.sin() / std::f32::consts::SQRT_2;
        let inv_a0 = 1.0 / (1.0 + alpha).max(1e-6);
        self.b0 = ((1.0 - cos_w0) * 0.5) * inv_a0;
        self.b1 = (1.0 - cos_w0) * inv_a0;
        self.b2 = ((1.0 - cos_w0) * 0.5) * inv_a0;
        self.a1 = (-2.0 * cos_w0) * inv_a0;
        self.a2 = (1.0 - alpha) * inv_a0;
    }

    fn set_highpass(&mut self, sr: f32, freq: f32) {
        let safe_sr = sr.max(8_000.0);
        let fc = freq.clamp(20.0, safe_sr * 0.45);
        let w0 = TAU * fc / safe_sr;
        let cos_w0 = w0.cos();
        let alpha = w0.sin() / std::f32::consts::SQRT_2;
        let inv_a0 = 1.0 / (1.0 + alpha).max(1e-6);
        self.b0 = ((1.0 + cos_w0) * 0.5) * inv_a0;
        self.b1 = (-(1.0 + cos_w0)) * inv_a0;
        self.b2 = ((1.0 + cos_w0) * 0.5) * inv_a0;
        self.a1 = (-2.0 * cos_w0) * inv_a0;
        self.a2 = (1.0 - alpha) * inv_a0;
    }

    fn set_high_shelf(&mut self, sr: f32, freq: f32, gain_db: f32) {
        let safe_sr = sr.max(8_000.0);
        let a = 10.0f32.powf(gain_db / 40.0);
        let fc = freq.clamp(200.0, safe_sr * 0.45);
        let w0 = TAU * fc / safe_sr;
        let cos_w0 = w0.cos();
        let sin_w0 = w0.sin();
        let alpha = sin_w0 / 2.0 * ((a + 1.0 / a) * (1.0 / 0.707 - 1.0) + 2.0).max(0.0).sqrt();
        let two_sqrt_a_alpha = 2.0 * a.sqrt() * alpha;
        let a0 = (a + 1.0) - (a - 1.0) * cos_w0 + two_sqrt_a_alpha;
        let inv_a0 = 1.0 / a0.max(1e-6);
        self.b0 = (a * ((a + 1.0) + (a - 1.0) * cos_w0 + two_sqrt_a_alpha)) * inv_a0;
        self.b1 = (-2.0 * a * ((a - 1.0) + (a + 1.0) * cos_w0)) * inv_a0;
        self.b2 = (a * ((a + 1.0) + (a - 1.0) * cos_w0 - two_sqrt_a_alpha)) * inv_a0;
        self.a1 = (2.0 * ((a - 1.0) - (a + 1.0) * cos_w0)) * inv_a0;
        self.a2 = ((a + 1.0) - (a - 1.0) * cos_w0 - two_sqrt_a_alpha) * inv_a0;
    }

    #[inline]
    fn process(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.z1;
        self.z1 = flush_denormal(self.b1 * x - self.a1 * y + self.z2);
        self.z2 = flush_denormal(self.b2 * x - self.a2 * y);
        flush_denormal(y)
    }
}

pub struct MasterBusChain {
    last_sr: f32,
    // 1. Sub-mono Linkwitz-Riley 4th-order (24 dB/oct) crossover at 90 Hz
    sub_lp_l1: Biquad,
    sub_lp_l2: Biquad,
    sub_lp_r1: Biquad,
    sub_lp_r2: Biquad,
    hi_hp_l1: Biquad,
    hi_hp_l2: Biquad,
    hi_hp_r1: Biquad,
    hi_hp_r2: Biquad,
    // 1b. Shared Early-Reflection studio room glue (zero-allocation 4-tap stereo)
    er_hp_l: Biquad,
    er_hp_r: Biquad,
    er_lp_l: Biquad,
    er_lp_r: Biquad,
    er_buf_l: Vec<f32>,
    er_buf_r: Vec<f32>,
    er_idx: usize,
    er_taps_l: [usize; 4],
    er_taps_r: [usize; 4],
    // 2. VCA Bus Glue Compressor envelope
    comp_env: f32,
    // 3. Subtle analog air shelf (10 kHz, +0.8 dB)
    air_l: Biquad,
    air_r: Biquad,
    // 4. Transparent lookahead peak limiter
    la_buf_l: Vec<f32>,
    la_buf_r: Vec<f32>,
    la_len: usize,
    la_idx: usize,
    lim_gain: f32,
}

impl MasterBusChain {
    pub fn new(sample_rate: f32) -> Self {
        let mut chain = Self {
            last_sr: 0.0,
            sub_lp_l1: Biquad::identity(),
            sub_lp_l2: Biquad::identity(),
            sub_lp_r1: Biquad::identity(),
            sub_lp_r2: Biquad::identity(),
            hi_hp_l1: Biquad::identity(),
            hi_hp_l2: Biquad::identity(),
            hi_hp_r1: Biquad::identity(),
            hi_hp_r2: Biquad::identity(),
            er_hp_l: Biquad::identity(),
            er_hp_r: Biquad::identity(),
            er_lp_l: Biquad::identity(),
            er_lp_r: Biquad::identity(),
            er_buf_l: vec![0.0; MAX_ER_SAMPLES],
            er_buf_r: vec![0.0; MAX_ER_SAMPLES],
            er_idx: 0,
            er_taps_l: [350, 629, 946, 1301],
            er_taps_r: [427, 754, 1070, 1406],
            comp_env: 0.0,
            air_l: Biquad::identity(),
            air_r: Biquad::identity(),
            la_buf_l: vec![0.0; MAX_LOOKAHEAD_SAMPLES],
            la_buf_r: vec![0.0; MAX_LOOKAHEAD_SAMPLES],
            la_len: 72,
            la_idx: 0,
            lim_gain: 1.0,
        };
        chain.sync_sample_rate(sample_rate);
        chain
    }

    fn sync_sample_rate(&mut self, sample_rate: f32) {
        let sr = sample_rate.clamp(8_000.0, 192_000.0);
        if (self.last_sr - sr).abs() <= 1.0 {
            return;
        }
        self.last_sr = sr;
        self.sub_lp_l1.set_lowpass(sr, 90.0);
        self.sub_lp_l2.set_lowpass(sr, 90.0);
        self.sub_lp_r1.set_lowpass(sr, 90.0);
        self.sub_lp_r2.set_lowpass(sr, 90.0);
        self.hi_hp_l1.set_highpass(sr, 90.0);
        self.hi_hp_l2.set_highpass(sr, 90.0);
        self.hi_hp_r1.set_highpass(sr, 90.0);
        self.hi_hp_r2.set_highpass(sr, 90.0);
        self.er_hp_l.set_highpass(sr, 220.0);
        self.er_hp_r.set_highpass(sr, 220.0);
        self.er_lp_l.set_lowpass(sr, 5_500.0);
        self.er_lp_r.set_lowpass(sr, 5_500.0);
        let er_ms_l = [7.3f32, 13.1, 19.7, 27.1];
        let er_ms_r = [8.9f32, 15.7, 22.3, 29.3];
        for idx in 0..4 {
            self.er_taps_l[idx] = ((sr * er_ms_l[idx] * 0.001).round() as usize).clamp(1, MAX_ER_SAMPLES - 1);
            self.er_taps_r[idx] = ((sr * er_ms_r[idx] * 0.001).round() as usize).clamp(1, MAX_ER_SAMPLES - 1);
        }
        self.air_l.set_high_shelf(sr, 10_000.0, 0.8);
        self.air_r.set_high_shelf(sr, 10_000.0, 0.8);
        self.la_len = ((sr * 0.0015).round() as usize).clamp(8, MAX_LOOKAHEAD_SAMPLES);
        if self.la_idx >= self.la_len {
            self.la_idx = 0;
        }
    }

    #[allow(dead_code)]
    pub fn reset(&mut self) {
        self.sub_lp_l1.reset();
        self.sub_lp_l2.reset();
        self.sub_lp_r1.reset();
        self.sub_lp_r2.reset();
        self.hi_hp_l1.reset();
        self.hi_hp_l2.reset();
        self.hi_hp_r1.reset();
        self.hi_hp_r2.reset();
        self.er_hp_l.reset();
        self.er_hp_r.reset();
        self.er_lp_l.reset();
        self.er_lp_r.reset();
        self.er_buf_l.fill(0.0);
        self.er_buf_r.fill(0.0);
        self.er_idx = 0;
        self.air_l.reset();
        self.air_r.reset();
        self.comp_env = 0.0;
        self.la_buf_l.fill(0.0);
        self.la_buf_r.fill(0.0);
        self.la_idx = 0;
        self.lim_gain = 1.0;
    }

    #[inline]
    pub fn process_block(&mut self, left: &mut [f32], right: &mut [f32], sample_rate: f32) {
        self.sync_sample_rate(sample_rate);
        let frames = left.len().min(right.len());
        let sr = self.last_sr;

        let comp_atk = 1.0 - (-1.0 / (0.015 * sr)).exp();
        let comp_rel = 1.0 - (-1.0 / (0.120 * sr)).exp();
        let lim_atk = 1.0 - (-1.0 / (0.0015 * sr)).exp();
        let lim_rel = 1.0 - (-1.0 / (0.065 * sr)).exp();
        // True unity small-signal normalization (`tanh(k*x) / k -> x` as x -> 0)
        // so quiet intros stay transparent while louder transients warm up smoothly.
        let warm_norm = 1.0 / 1.12f32;

        for i in 0..frames {
            let in_l = flush_denormal(left[i]);
            let in_r = flush_denormal(right[i]);

            // 1. LR4 Sub-Mono (<90 Hz, 24 dB/oct) + stereo-safe widening above 90 Hz
            //    (preserves hard-panned mono separation while opening up stereo reverb/pads).
            let low_l = self.sub_lp_l2.process(self.sub_lp_l1.process(in_l));
            let low_r = self.sub_lp_r2.process(self.sub_lp_r1.process(in_r));
            let low_mono = (low_l + low_r) * 0.5;
            let hi_l = self.hi_hp_l2.process(self.hi_hp_l1.process(in_l));
            let hi_r = self.hi_hp_r2.process(self.hi_hp_r1.process(in_r));
            let hi_mid = (hi_l + hi_r) * 0.5;
            let hi_side = (hi_l - hi_r) * 0.5;
            let abs_sum = hi_l.abs() + hi_r.abs();
            let balance = if abs_sum > 1e-6 {
                (1.0 - (hi_l.abs() - hi_r.abs()).abs() / abs_sum).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let hi_width = 1.0 + 0.14 * balance;
            let hi_side_w = hi_side * hi_width;
            let mut l = low_mono + (hi_mid + hi_side_w);
            let mut r = low_mono + (hi_mid - hi_side_w);

            // 1b. Shared Early-Reflection studio room glue (220 Hz HPF -> 4-tap prime ER -> 5.5 kHz LPF @ 7% wet)
            let er_in_l = self.er_hp_l.process(l);
            let er_in_r = self.er_hp_r.process(r);
            self.er_buf_l[self.er_idx] = er_in_l;
            self.er_buf_r[self.er_idx] = er_in_r;
            const ER_WEIGHTS: [f32; 4] = [0.42, -0.31, 0.23, -0.17];
            let mut er_sum_l = 0.0f32;
            let mut er_sum_r = 0.0f32;
            for t in 0..4 {
                let idx_l = (self.er_idx + MAX_ER_SAMPLES - self.er_taps_l[t]) & (MAX_ER_SAMPLES - 1);
                let idx_r = (self.er_idx + MAX_ER_SAMPLES - self.er_taps_r[t]) & (MAX_ER_SAMPLES - 1);
                er_sum_l += self.er_buf_l[idx_l] * ER_WEIGHTS[t];
                er_sum_r += self.er_buf_r[idx_r] * ER_WEIGHTS[t];
            }
            self.er_idx = (self.er_idx + 1) & (MAX_ER_SAMPLES - 1);
            let er_wet_l = self.er_lp_l.process(er_sum_l);
            let er_wet_r = self.er_lp_r.process(er_sum_r);
            l += flush_denormal(er_wet_l * ER_WET_MIX);
            r += flush_denormal(er_wet_r * ER_WET_MIX);

            // 2. Gentle Soft-Knee VCA Bus Glue Compressor (stereo-linked)
            let det = l.abs().max(r.abs());
            let coeff = if det > self.comp_env {
                comp_atk
            } else {
                comp_rel
            };
            self.comp_env = flush_denormal(self.comp_env + (det - self.comp_env) * coeff);

            let comp_gain = if self.comp_env > 1e-5 {
                let db = 20.0 * self.comp_env.log10();
                let half_knee = COMP_KNEE_DB * 0.5;
                let slope = 1.0 - 1.0 / COMP_RATIO;
                let gr_db = if db <= COMP_THRESHOLD_DB - half_knee {
                    0.0
                } else if db >= COMP_THRESHOLD_DB + half_knee {
                    (db - COMP_THRESHOLD_DB) * slope
                } else {
                    let x = db - (COMP_THRESHOLD_DB - half_knee);
                    slope * (x * x) / (2.0 * COMP_KNEE_DB)
                };
                10.0f32.powf(-gr_db / 20.0) * COMP_MAKEUP_LIN
            } else {
                COMP_MAKEUP_LIN
            };
            l *= comp_gain;
            r *= comp_gain;

            // 3. Subtle Analog Warmth, Air & Soft-Knee Pre-Limiter
            l = (l * 1.12).tanh() * warm_norm;
            r = (r * 1.12).tanh() * warm_norm;
            l = soft_limit_sample(self.air_l.process(l));
            r = soft_limit_sample(self.air_r.process(r));

            // 4. Transparent Lookahead Peak Limiter (-0.8 dBFS ceiling)
            let delayed_l = self.la_buf_l[self.la_idx];
            let delayed_r = self.la_buf_r[self.la_idx];
            self.la_buf_l[self.la_idx] = l;
            self.la_buf_r[self.la_idx] = r;
            self.la_idx += 1;
            if self.la_idx >= self.la_len {
                self.la_idx = 0;
            }

            let ahead_peak = l.abs().max(r.abs()).max(delayed_l.abs().max(delayed_r.abs()));
            let target_gain = if ahead_peak > LIMITER_CEILING {
                (LIMITER_CEILING / ahead_peak).clamp(0.05, 1.0)
            } else {
                1.0
            };
            let lim_coeff = if target_gain < self.lim_gain {
                lim_atk
            } else {
                lim_rel
            };
            self.lim_gain += (target_gain - self.lim_gain) * lim_coeff;

            left[i] = flush_denormal(delayed_l * self.lim_gain).clamp(-SAFETY_CLAMP, SAFETY_CLAMP);
            right[i] = flush_denormal(delayed_r * self.lim_gain).clamp(-SAFETY_CLAMP, SAFETY_CLAMP);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limiter_enforces_ceiling_on_hot_signal() {
        let sr = 48_000.0;
        let mut master = MasterBusChain::new(sr);
        let mut l: Vec<f32> = (0..4096)
            .map(|i| (TAU * 120.0 * (i as f32) / sr).sin() * 2.2)
            .collect();
        let mut r = l.clone();
        master.process_block(&mut l, &mut r, sr);
        assert!(l.iter().all(|s| s.is_finite()));
        assert!(r.iter().all(|s| s.is_finite()));
        let settled_peak = l[512..]
            .iter()
            .chain(r[512..].iter())
            .fold(0.0f32, |a, &x| a.max(x.abs()));
        assert!(
            settled_peak <= 0.985 && settled_peak > 0.4,
            "expected controlled master ceiling, got {settled_peak}"
        );
    }

    #[test]
    fn sub_bass_is_mono_centered_below_120hz() {
        let sr = 48_000.0;
        let mut master = MasterBusChain::new(sr);
        // Pure 55 Hz panned hard left
        let mut l: Vec<f32> = (0..8192)
            .map(|i| (TAU * 55.0 * (i as f32) / sr).sin() * 0.45)
            .collect();
        let mut r = vec![0.0f32; 8192];
        master.process_block(&mut l, &mut r, sr);
        let rms_l = (l[2048..].iter().map(|s| s * s).sum::<f32>() / 6144.0).sqrt();
        let rms_r = (r[2048..].iter().map(|s| s * s).sum::<f32>() / 6144.0).sqrt();
        assert!(
            rms_r > rms_l * 0.65,
            "expected sub-bass mono centering: rms_l={rms_l}, rms_r={rms_r}"
        );
    }

    #[test]
    fn silence_stays_silent_with_zero_dc() {
        let sr = 48_000.0;
        let mut master = MasterBusChain::new(sr);
        let mut l = vec![0.0f32; 1024];
        let mut r = vec![0.0f32; 1024];
        master.process_block(&mut l, &mut r, sr);
        assert!(l.iter().all(|&s| s == 0.0));
        assert!(r.iter().all(|&s| s == 0.0));
    }

    #[test]
    fn early_reflection_glue_is_nan_safe_and_preserves_sub_mono() {
        let sr = 48_000.0;
        let mut master = MasterBusChain::new(sr);
        // 60 Hz sub-bass + 2 kHz transient impulse
        let mut l = vec![0.0f32; 4096];
        let mut r = vec![0.0f32; 4096];
        for i in 0..4096 {
            l[i] = (TAU * 60.0 * (i as f32) / sr).sin() * 0.3;
            r[i] = l[i];
        }
        l[100] += 0.5;
        master.process_block(&mut l, &mut r, sr);
        assert!(l.iter().all(|s| s.is_finite()));
        assert!(r.iter().all(|s| s.is_finite()));
        // Early reflection tail should appear in L after ~7.3 ms (350 samples)
        let tail_energy: f32 = l[420..900].iter().zip(r[420..900].iter()).map(|(a, b)| (a - b).abs()).sum();
        assert!(tail_energy > 1e-3, "expected stereo ER room tail, got {tail_energy}");
    }

    #[test]
    fn master_bus_glues_chorus_peaks_while_preserving_quiet_intro_and_1dbfs_ceiling() {
        let sr = 48_000.0;
        let mut master = MasterBusChain::new(sr);

        // 1. Quiet intro (-24 dBFS ~= 0.063): should pass cleanly without heavy gain reduction
        let mut quiet_l: Vec<f32> = (0..8192)
            .map(|i| (TAU * 330.0 * (i as f32) / sr).sin() * 0.063)
            .collect();
        let mut quiet_r = quiet_l.clone();
        let in_quiet_rms = (quiet_l[2048..].iter().map(|x| x * x).sum::<f32>() / 6144.0).sqrt();
        master.process_block(&mut quiet_l, &mut quiet_r, sr);
        let out_quiet_rms = (quiet_l[2048..].iter().map(|x| x * x).sum::<f32>() / 6144.0).sqrt();
        let quiet_gain_db = 20.0 * (out_quiet_rms / in_quiet_rms.max(1e-6)).log10();
        assert!(
            (-0.5..=2.6).contains(&quiet_gain_db),
            "quiet intro should stay natural with gentle makeup (got {quiet_gain_db:.2} dB)"
        );

        // 2. Loud chorus (-4 dBFS ~= 0.63): bus glue compressor should gently compress dynamic ratio
        let mut loud_l: Vec<f32> = (0..12_288)
            .map(|i| (TAU * 330.0 * (i as f32) / sr).sin() * 0.63)
            .collect();
        let mut loud_r = loud_l.clone();
        let in_loud_rms = (loud_l[4096..].iter().map(|x| x * x).sum::<f32>() / 8192.0).sqrt();
        master.process_block(&mut loud_l, &mut loud_r, sr);
        let out_loud_rms = (loud_l[4096..].iter().map(|x| x * x).sum::<f32>() / 8192.0).sqrt();
        let loud_gain_db = 20.0 * (out_loud_rms / in_loud_rms.max(1e-6)).log10();
        assert!(
            loud_gain_db < quiet_gain_db - 1.5,
            "bus glue compressor must apply >= 1.5 dB more gain reduction on loud chorus ({loud_gain_db:.2} dB) than quiet intro ({quiet_gain_db:.2} dB)"
        );

        // 3. Hot transient mix (+6 dBFS): soft limiter + lookahead must keep settled peak <= -0.8 dBFS (0.912)
        let mut hot_l: Vec<f32> = (0..8192)
            .map(|i| (TAU * 220.0 * (i as f32) / sr).sin() * 2.0)
            .collect();
        let mut hot_r = hot_l.clone();
        master.process_block(&mut hot_l, &mut hot_r, sr);
        let hot_peak = hot_l[1024..]
            .iter()
            .chain(hot_r[1024..].iter())
            .fold(0.0f32, |a, &x| a.max(x.abs()));
        assert!(
            hot_peak <= 0.915,
            "soft limiter must enforce <= -0.8 dBFS ceiling (0.915), got {hot_peak:.4}"
        );
    }
}
