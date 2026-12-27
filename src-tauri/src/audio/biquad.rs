//! Shared real-time-safe Direct-Form-II Transposed RBJ Biquad filter and denormal flusher.
//! Used across FX, Master Bus, Dynamics analysis, Stem MIDI analysis, Studio 808 synth, and SFZ.

use std::f32::consts::{PI, SQRT_2};

/// Flushes denormal and non-finite floating-point values to `0.0` (RT-safe, branch-light).
#[inline]
pub fn flush_denormal(x: f32) -> f32 {
    if !x.is_finite() || x.abs() < 1e-20 {
        0.0
    } else {
        x
    }
}

/// Real-time-safe Direct-Form-II Transposed biquad filter (`Copy`, zero allocations).
#[derive(Debug, Clone, Copy)]
pub struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}

impl Biquad {
    #[inline]
    pub const fn identity() -> Self {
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

    #[inline]
    pub fn reset(&mut self) {
        self.z1 = 0.0;
        self.z2 = 0.0;
    }

    #[inline]
    pub fn process(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.z1;
        self.z1 = flush_denormal(self.b1 * x - self.a1 * y + self.z2);
        self.z2 = flush_denormal(self.b2 * x - self.a2 * y);
        flush_denormal(y)
    }

    pub fn lowpass(freq_hz: f32, q: f32, sr: f32) -> Self {
        let mut b = Self::identity();
        b.set_lowpass(sr, freq_hz, q);
        b
    }

    pub fn highpass(freq_hz: f32, q: f32, sr: f32) -> Self {
        let mut b = Self::identity();
        b.set_highpass(sr, freq_hz, q);
        b
    }

    pub fn bandpass(freq_hz: f32, q: f32, sr: f32) -> Self {
        let mut b = Self::identity();
        b.set_bandpass(sr, freq_hz, q);
        b
    }

    pub fn butterworth_lowpass(freq_hz: f32, sr: f32) -> Self {
        Self::lowpass(freq_hz, SQRT_2 * 0.5, sr)
    }

    pub fn butterworth_highpass(freq_hz: f32, sr: f32) -> Self {
        Self::highpass(freq_hz, SQRT_2 * 0.5, sr)
    }

    pub fn set_low_shelf(&mut self, sr: f32, freq: f32, gain_db: f32) {
        let a = 10.0f32.powf(gain_db / 40.0);
        let w0 = 2.0 * PI * (freq / sr.max(1.0)).clamp(0.0005, 0.45);
        let cos_w0 = w0.cos();
        let sin_w0 = w0.sin();
        let alpha = sin_w0 / 2.0 * ((a + 1.0 / a) * (1.0 / 0.707 - 1.0) + 2.0).max(0.0).sqrt();
        let two_sqrt_a_alpha = 2.0 * a.sqrt() * alpha;

        let a0 = (a + 1.0) + (a - 1.0) * cos_w0 + two_sqrt_a_alpha;
        let inv_a0 = 1.0 / a0.max(1e-6);

        self.b0 = (a * ((a + 1.0) - (a - 1.0) * cos_w0 + two_sqrt_a_alpha)) * inv_a0;
        self.b1 = (2.0 * a * ((a - 1.0) - (a + 1.0) * cos_w0)) * inv_a0;
        self.b2 = (a * ((a + 1.0) - (a - 1.0) * cos_w0 - two_sqrt_a_alpha)) * inv_a0;
        self.a1 = (-2.0 * ((a - 1.0) + (a + 1.0) * cos_w0)) * inv_a0;
        self.a2 = ((a + 1.0) + (a - 1.0) * cos_w0 - two_sqrt_a_alpha) * inv_a0;
    }

    pub fn set_peaking(&mut self, sr: f32, freq: f32, q: f32, gain_db: f32) {
        let a = 10.0f32.powf(gain_db / 40.0);
        let w0 = 2.0 * PI * (freq / sr.max(1.0)).clamp(0.0005, 0.45);
        let cos_w0 = w0.cos();
        let alpha = w0.sin() / (2.0 * q.max(0.1));

        let a0 = 1.0 + alpha / a;
        let inv_a0 = 1.0 / a0.max(1e-6);

        self.b0 = (1.0 + alpha * a) * inv_a0;
        self.b1 = (-2.0 * cos_w0) * inv_a0;
        self.b2 = (1.0 - alpha * a) * inv_a0;
        self.a1 = (-2.0 * cos_w0) * inv_a0;
        self.a2 = (1.0 - alpha / a) * inv_a0;
    }

    pub fn set_high_shelf(&mut self, sr: f32, freq: f32, gain_db: f32) {
        let a = 10.0f32.powf(gain_db / 40.0);
        let w0 = 2.0 * PI * (freq / sr.max(1.0)).clamp(0.0005, 0.45);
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

    pub fn set_lowpass(&mut self, sr: f32, freq: f32, q: f32) {
        let w0 = 2.0 * PI * (freq / sr.max(1.0)).clamp(0.0005, 0.45);
        let cos_w0 = w0.cos();
        let alpha = w0.sin() / (2.0 * q.max(0.1));
        let inv_a0 = 1.0 / (1.0 + alpha).max(1e-6);

        self.b0 = ((1.0 - cos_w0) * 0.5) * inv_a0;
        self.b1 = (1.0 - cos_w0) * inv_a0;
        self.b2 = ((1.0 - cos_w0) * 0.5) * inv_a0;
        self.a1 = (-2.0 * cos_w0) * inv_a0;
        self.a2 = (1.0 - alpha) * inv_a0;
    }

    pub fn set_highpass(&mut self, sr: f32, freq: f32, q: f32) {
        let w0 = 2.0 * PI * (freq / sr.max(1.0)).clamp(0.0005, 0.45);
        let cos_w0 = w0.cos();
        let alpha = w0.sin() / (2.0 * q.max(0.1));
        let inv_a0 = 1.0 / (1.0 + alpha).max(1e-6);

        self.b0 = ((1.0 + cos_w0) * 0.5) * inv_a0;
        self.b1 = (-(1.0 + cos_w0)) * inv_a0;
        self.b2 = ((1.0 + cos_w0) * 0.5) * inv_a0;
        self.a1 = (-2.0 * cos_w0) * inv_a0;
        self.a2 = (1.0 - alpha) * inv_a0;
    }

    /// Constant 0 dB peak gain band-pass filter (RBJ Audio EQ Cookbook).
    pub fn set_bandpass(&mut self, sr: f32, freq: f32, q: f32) {
        let w0 = 2.0 * PI * (freq / sr.max(1.0)).clamp(0.0005, 0.45);
        let cos_w0 = w0.cos();
        let alpha = w0.sin() / (2.0 * q.max(0.1));
        let inv_a0 = 1.0 / (1.0 + alpha).max(1e-6);

        self.b0 = alpha * inv_a0;
        self.b1 = 0.0;
        self.b2 = -alpha * inv_a0;
        self.a1 = (-2.0 * cos_w0) * inv_a0;
        self.a2 = (1.0 - alpha) * inv_a0;
    }

    #[inline]
    pub fn set_butterworth_lowpass(&mut self, sr: f32, freq: f32) {
        self.set_lowpass(sr, freq, SQRT_2 * 0.5);
    }

    #[inline]
    pub fn set_butterworth_highpass(&mut self, sr: f32, freq: f32) {
        self.set_highpass(sr, freq, SQRT_2 * 0.5);
    }
}
