//! Lock-free, modular per-track Rust DSP FX chain for Project Harp.
//!
//! Supports up to `MAX_FX_SLOTS` (8) user-ordered effects per track bus with per-slot
//! On/Off toggles, Wet/Dry mix, and BPM-synced timing (for Ping-Pong Delay).
//!
//! All delay, modulation, granular, and reverb buffers are pre-allocated once on
//! construction so `process_block()` performs zero heap allocations and zero locks
//! inside the real-time `cpal` callback.

use serde::{Deserialize, Serialize};
use std::f32::consts::PI;

pub const MAX_FX_BUSES: usize = 32;
pub const MAX_FX_SLOTS: usize = 8;

/// All 14 beginner-friendly built-in Rust DSP effects.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FxEffectType {
    // Classic Phase 4 effects
    Eq3,
    GuitarAmp,
    Compressor,
    Delay,
    Reverb,
    // Modular open-source Rust DSP effects
    Bitcrusher,
    TapeWobble,
    Chorus,
    Phaser,
    PingPongDelay,
    PitchShifter,
    StereoWidener,
    // Studio tone & warmth effects
    Filter,
    Saturator,
}

impl FxEffectType {
    #[inline]
    pub fn has_tail(self) -> bool {
        matches!(
            self,
            FxEffectType::Delay | FxEffectType::PingPongDelay | FxEffectType::Reverb
        )
    }
}

fn default_true() -> bool {
    true
}
fn default_100() -> u8 {
    100
}
fn default_50() -> u8 {
    50
}
fn default_45() -> u8 {
    45
}
fn default_60() -> u8 {
    60
}
fn default_35() -> u8 {
    35
}
fn default_25() -> u8 {
    25
}
fn default_40() -> u8 {
    40
}

/// Serializable modular FX slot stored in `project.json` and sent over Tauri IPC.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FxSlot {
    pub id: String,
    pub effect: FxEffectType,
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Wet/Dry mix (0 = 100% dry, 100 = 100% wet).
    #[serde(default = "default_100")]
    pub mix: u8,
    /// Primary parameter (0..=100, or 0..=24 for PitchShifter semitones -12..=+12).
    #[serde(default = "default_50")]
    pub param1: u8,
    /// Secondary parameter (0..=100).
    #[serde(default = "default_50")]
    pub param2: u8,
    /// Optional tertiary parameter (used by 3-Band EQ for Treble, 0..=100).
    #[serde(default = "default_50")]
    pub param3: u8,
}

/// Per-track FX parameters.
///
/// Backward-compatible with Phase 4 `project.json` files and Starter Beat Templates:
/// - When `slots` is `Some(vec)`, the modular chain is used directly.
/// - When `slots` is `None` (legacy files), any enabled legacy modules are migrated
///   automatically into ordered `RtFxSlot` entries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FxParams {
    #[serde(default)]
    pub bypassed: bool,
    #[serde(default)]
    pub slots: Option<Vec<FxSlot>>,

    // Legacy Phase 4 fields (kept with #[serde(default)] for seamless backward compatibility)
    #[serde(default)]
    pub eq_enabled: bool,
    #[serde(default = "default_50")]
    pub eq_bass: u8,
    #[serde(default = "default_50")]
    pub eq_mid: u8,
    #[serde(default = "default_50")]
    pub eq_treble: u8,

    #[serde(default)]
    pub amp_enabled: bool,
    #[serde(default = "default_45")]
    pub amp_drive: u8,
    #[serde(default = "default_60")]
    pub amp_tone: u8,

    #[serde(default)]
    pub comp_enabled: bool,
    #[serde(default = "default_35")]
    pub comp_punch: u8,

    #[serde(default)]
    pub delay_enabled: bool,
    #[serde(default = "default_25")]
    pub delay_mix: u8,
    #[serde(default = "default_40")]
    pub delay_time: u8,

    #[serde(default)]
    pub reverb_enabled: bool,
    #[serde(default = "default_45")]
    pub reverb_size: u8,
    #[serde(default = "default_25")]
    pub reverb_wet: u8,
}

impl Default for FxParams {
    fn default() -> Self {
        Self {
            bypassed: false,
            slots: Some(Vec::new()),
            eq_enabled: false,
            eq_bass: 50,
            eq_mid: 50,
            eq_treble: 50,
            amp_enabled: false,
            amp_drive: 45,
            amp_tone: 60,
            comp_enabled: false,
            comp_punch: 35,
            delay_enabled: false,
            delay_mix: 25,
            delay_time: 40,
            reverb_enabled: false,
            reverb_size: 45,
            reverb_wet: 25,
        }
    }
}

/// Fixed-size, `Copy` real-time FX slot sent over the lock-free `rtrb` ring buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RtFxSlot {
    pub effect: FxEffectType,
    pub enabled: bool,
    pub mix: u8,
    pub param1: u8,
    pub param2: u8,
    pub param3: u8,
}

impl Default for RtFxSlot {
    fn default() -> Self {
        Self {
            effect: FxEffectType::Eq3,
            enabled: false,
            mix: 100,
            param1: 50,
            param2: 50,
            param3: 50,
        }
    }
}

/// Fixed-size, stack-allocated, `Copy` real-time FX chain config.
/// Zero heap allocations and zero drops inside the real-time audio callback.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RtFxChainConfig {
    pub bypassed: bool,
    pub count: u8,
    pub slots: [RtFxSlot; MAX_FX_SLOTS],
}

impl Default for RtFxChainConfig {
    fn default() -> Self {
        Self {
            bypassed: false,
            count: 0,
            slots: [RtFxSlot::default(); MAX_FX_SLOTS],
        }
    }
}

impl RtFxChainConfig {
    #[inline]
    pub fn any_enabled(&self) -> bool {
        if self.bypassed {
            return false;
        }
        let n = (self.count as usize).min(MAX_FX_SLOTS);
        self.slots.iter().take(n).any(|slot| slot.enabled)
    }

    #[inline]
    pub fn has_tail(&self) -> bool {
        if self.bypassed {
            return false;
        }
        let n = (self.count as usize).min(MAX_FX_SLOTS);
        self.slots
            .iter()
            .take(n)
            .any(|slot| slot.enabled && slot.effect.has_tail())
    }

    #[inline]
    pub fn has_reverb(&self) -> bool {
        if self.bypassed {
            return false;
        }
        let n = (self.count as usize).min(MAX_FX_SLOTS);
        self.slots
            .iter()
            .take(n)
            .any(|slot| slot.enabled && slot.effect == FxEffectType::Reverb)
    }
}

impl FxParams {
    /// Converts `FxParams` (modular or legacy) into a stack-only `Copy` `RtFxChainConfig`.
    pub fn to_rt_config(&self) -> RtFxChainConfig {
        let mut cfg = RtFxChainConfig {
            bypassed: self.bypassed,
            count: 0,
            slots: [RtFxSlot::default(); MAX_FX_SLOTS],
        };

        if let Some(ref slots) = self.slots {
            for slot in slots.iter().take(MAX_FX_SLOTS) {
                let idx = cfg.count as usize;
                cfg.slots[idx] = RtFxSlot {
                    effect: slot.effect,
                    enabled: slot.enabled,
                    mix: slot.mix.min(100),
                    param1: slot.param1.min(100),
                    param2: slot.param2.min(100),
                    param3: slot.param3.min(100),
                };
                cfg.count += 1;
            }
            return cfg;
        }

        // Legacy fallback migration: preserve exact Phase 4 signal order
        // (EQ -> Guitar Amp -> Compressor -> Delay -> Reverb)
        let mut push = |slot: RtFxSlot| {
            let idx = cfg.count as usize;
            if idx < MAX_FX_SLOTS {
                cfg.slots[idx] = slot;
                cfg.count += 1;
            }
        };

        if self.eq_enabled {
            push(RtFxSlot {
                effect: FxEffectType::Eq3,
                enabled: true,
                mix: 100,
                param1: self.eq_bass.min(100),
                param2: self.eq_mid.min(100),
                param3: self.eq_treble.min(100),
            });
        }
        if self.amp_enabled {
            push(RtFxSlot {
                effect: FxEffectType::GuitarAmp,
                enabled: true,
                mix: 100,
                param1: self.amp_drive.min(100),
                param2: self.amp_tone.min(100),
                param3: 50,
            });
        }
        if self.comp_enabled {
            push(RtFxSlot {
                effect: FxEffectType::Compressor,
                enabled: true,
                mix: 100,
                param1: self.comp_punch.min(100),
                param2: 50,
                param3: 50,
            });
        }
        if self.delay_enabled {
            push(RtFxSlot {
                effect: FxEffectType::Delay,
                enabled: true,
                mix: self.delay_mix.min(100),
                param1: self.delay_time.min(100),
                param2: self.delay_mix.min(100),
                param3: 50,
            });
        }
        if self.reverb_enabled {
            push(RtFxSlot {
                effect: FxEffectType::Reverb,
                enabled: true,
                mix: self.reverb_wet.min(100),
                param1: self.reverb_size.min(100),
                param2: 50,
                param3: 50,
            });
        }

        cfg
    }
}

#[derive(Debug, Clone, Copy)]
pub struct TrackFxUpdate {
    pub bus: u8,
    pub config: RtFxChainConfig,
}

// ---------------------------------------------------------------------------
// Biquad Filter (Direct Form II Transposed)
// ---------------------------------------------------------------------------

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

    #[inline]
    fn process(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.z1;
        let z1 = self.b1 * x - self.a1 * y + self.z2;
        let z2 = self.b2 * x - self.a2 * y;
        self.z1 = if z1.abs() < 1e-20 { 0.0 } else { z1 };
        self.z2 = if z2.abs() < 1e-20 { 0.0 } else { z2 };
        y
    }

    fn set_low_shelf(&mut self, sr: f32, freq: f32, gain_db: f32) {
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

    fn set_peaking(&mut self, sr: f32, freq: f32, q: f32, gain_db: f32) {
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

    fn set_high_shelf(&mut self, sr: f32, freq: f32, gain_db: f32) {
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

    fn set_lowpass(&mut self, sr: f32, freq: f32, q: f32) {
        let w0 = 2.0 * PI * (freq / sr.max(1.0)).clamp(0.0005, 0.45);
        let cos_w0 = w0.cos();
        let alpha = w0.sin() / (2.0 * q.max(0.1));
        let a0 = 1.0 + alpha;
        let inv_a0 = 1.0 / a0.max(1e-6);

        self.b0 = ((1.0 - cos_w0) * 0.5) * inv_a0;
        self.b1 = (1.0 - cos_w0) * inv_a0;
        self.b2 = ((1.0 - cos_w0) * 0.5) * inv_a0;
        self.a1 = (-2.0 * cos_w0) * inv_a0;
        self.a2 = (1.0 - alpha) * inv_a0;
    }

    fn set_highpass(&mut self, sr: f32, freq: f32, q: f32) {
        let w0 = 2.0 * PI * (freq / sr.max(1.0)).clamp(0.0005, 0.45);
        let cos_w0 = w0.cos();
        let alpha = w0.sin() / (2.0 * q.max(0.1));
        let a0 = 1.0 + alpha;
        let inv_a0 = 1.0 / a0.max(1e-6);

        self.b0 = ((1.0 + cos_w0) * 0.5) * inv_a0;
        self.b1 = (-(1.0 + cos_w0)) * inv_a0;
        self.b2 = ((1.0 + cos_w0) * 0.5) * inv_a0;
        self.a1 = (-2.0 * cos_w0) * inv_a0;
        self.a2 = (1.0 - alpha) * inv_a0;
    }

    /// Constant 0 dB peak gain band-pass filter (RBJ Audio EQ Cookbook).
    fn set_bandpass(&mut self, sr: f32, freq: f32, q: f32) {
        let w0 = 2.0 * PI * (freq / sr.max(1.0)).clamp(0.0005, 0.45);
        let cos_w0 = w0.cos();
        let alpha = w0.sin() / (2.0 * q.max(0.1));
        let a0 = 1.0 + alpha;
        let inv_a0 = 1.0 / a0.max(1e-6);

        self.b0 = alpha * inv_a0;
        self.b1 = 0.0;
        self.b2 = -alpha * inv_a0;
        self.a1 = (-2.0 * cos_w0) * inv_a0;
        self.a2 = (1.0 - alpha) * inv_a0;
    }
}

// ---------------------------------------------------------------------------
// Long Stereo Delay Line (supports both Classic Delay and BPM-Synced Ping-Pong)
// ---------------------------------------------------------------------------

const LONG_DELAY_SAMPLES: usize = 144_000; // 3.0s at 48 kHz (covers 1/2-note at 40 BPM)

#[inline]
fn flush_denormal(x: f32) -> f32 {
    if x.abs() < 1e-20 || !x.is_finite() {
        0.0
    } else {
        x
    }
}

#[inline]
fn one_pole_coeff(time_secs: f32, sr: f32) -> f32 {
    1.0 - (-1.0 / (time_secs * sr.max(1.0))).exp()
}

/// Maps `0..=100` to musical BPM-synced note divisions in beats.
#[inline]
pub fn ping_pong_sync_beats(param: u8) -> f32 {
    match param {
        0..=16 => 0.25,  // 1/16
        17..=33 => 0.5,  // 1/8
        34..=50 => 0.75, // 1/8 Dotted
        51..=66 => 1.0,  // 1/4
        67..=83 => 1.5,  // 1/4 Dotted
        _ => 2.0,        // 1/2
    }
}

struct StereoDelayLine {
    buf_l: Vec<f32>,
    buf_r: Vec<f32>,
    write_idx: usize,
    damp_l: f32,
    damp_r: f32,
    smoothed_delay_l: f32,
    smoothed_delay_r: f32,
    delay_initialized: bool,
}

impl StereoDelayLine {
    fn new() -> Self {
        Self {
            buf_l: vec![0.0; LONG_DELAY_SAMPLES],
            buf_r: vec![0.0; LONG_DELAY_SAMPLES],
            write_idx: 0,
            damp_l: 0.0,
            damp_r: 0.0,
            smoothed_delay_l: 0.0,
            smoothed_delay_r: 0.0,
            delay_initialized: false,
        }
    }

    fn clear(&mut self) {
        self.buf_l.fill(0.0);
        self.buf_r.fill(0.0);
        self.damp_l = 0.0;
        self.damp_r = 0.0;
        self.delay_initialized = false;
    }

    #[inline]
    fn read_interp(buf: &[f32], write_idx: usize, delay_samples: f32) -> f32 {
        let clamped = delay_samples.clamp(1.0, (LONG_DELAY_SAMPLES - 3) as f32);
        let d_int = clamped as usize;
        let frac = clamped - (d_int as f32);
        let idx0 = (write_idx + LONG_DELAY_SAMPLES - d_int) % LONG_DELAY_SAMPLES;
        let idx1 = (idx0 + LONG_DELAY_SAMPLES - 1) % LONG_DELAY_SAMPLES;
        buf[idx0] + (buf[idx1] - buf[idx0]) * frac
    }

    /// Classic stereo echo delay (time_pct: 60ms..650ms, echo_pct: feedback).
    /// Returns wet-only stereo signal for clean slot wet/dry blending.
    #[inline]
    fn process_classic(&mut self, l: f32, r: f32, sr: f32, time_pct: u8, echo_pct: u8) -> (f32, f32) {
        let time_secs = 0.060 + ((time_pct.min(100) as f32) / 100.0) * 0.590;
        let target_l = (time_secs * sr).clamp(64.0, (LONG_DELAY_SAMPLES - 3) as f32);
        let target_r = ((time_secs * 0.75) * sr).clamp(48.0, (LONG_DELAY_SAMPLES - 3) as f32);
        if !self.delay_initialized {
            self.smoothed_delay_l = target_l;
            self.smoothed_delay_r = target_r;
            self.delay_initialized = true;
        } else {
            let c = one_pole_coeff(0.015, sr);
            self.smoothed_delay_l += (target_l - self.smoothed_delay_l) * c;
            self.smoothed_delay_r += (target_r - self.smoothed_delay_r) * c;
        }

        let wet_l = Self::read_interp(&self.buf_l, self.write_idx, self.smoothed_delay_l);
        let wet_r = Self::read_interp(&self.buf_r, self.write_idx, self.smoothed_delay_r);

        self.damp_l = flush_denormal(wet_l * 0.65 + self.damp_l * 0.35);
        self.damp_r = flush_denormal(wet_r * 0.65 + self.damp_r * 0.35);

        let feedback = 0.22 + ((echo_pct.min(100) as f32) / 100.0) * 0.50; // 0.22..0.72
        self.buf_l[self.write_idx] = (l + self.damp_r * feedback).clamp(-1.5, 1.5);
        self.buf_r[self.write_idx] = (r + self.damp_l * feedback).clamp(-1.5, 1.5);

        self.write_idx = (self.write_idx + 1) % LONG_DELAY_SAMPLES;

        (wet_l, wet_r)
    }

    /// BPM-synced true stereo Ping-Pong Delay (L -> R -> L bounce).
    /// Returns wet-only stereo signal.
    #[inline]
    fn process_ping_pong(
        &mut self,
        l: f32,
        r: f32,
        sr: f32,
        bpm: f32,
        sync_param: u8,
        feedback_pct: u8,
    ) -> (f32, f32) {
        let safe_bpm = bpm.clamp(40.0, 240.0);
        let beats = ping_pong_sync_beats(sync_param);
        let time_secs = (beats * 60.0) / safe_bpm;
        let target_delay = (time_secs * sr).clamp(64.0, (LONG_DELAY_SAMPLES - 3) as f32);
        if !self.delay_initialized {
            self.smoothed_delay_l = target_delay;
            self.smoothed_delay_r = target_delay;
            self.delay_initialized = true;
        } else {
            let c = one_pole_coeff(0.015, sr);
            self.smoothed_delay_l += (target_delay - self.smoothed_delay_l) * c;
            self.smoothed_delay_r = self.smoothed_delay_l;
        }

        let wet_l = Self::read_interp(&self.buf_l, self.write_idx, self.smoothed_delay_l);
        let wet_r = Self::read_interp(&self.buf_r, self.write_idx, self.smoothed_delay_r);

        // Warm analog-style high-cut damping in the cross-feedback loop
        self.damp_l = flush_denormal(wet_l * 0.60 + self.damp_l * 0.40);
        self.damp_r = flush_denormal(wet_r * 0.60 + self.damp_r * 0.40);

        let feedback = 0.15 + ((feedback_pct.min(100) as f32) / 100.0) * 0.67; // 0.15..0.82
        let mono_in = (l + r) * 0.5;

        // Input enters Left first, then bounces Left -> Right -> Left
        self.buf_l[self.write_idx] = (mono_in + self.damp_r * feedback).clamp(-1.5, 1.5);
        self.buf_r[self.write_idx] = (self.damp_l * feedback).clamp(-1.5, 1.5);

        self.write_idx = (self.write_idx + 1) % LONG_DELAY_SAMPLES;

        (wet_l, wet_r)
    }
}

// ---------------------------------------------------------------------------
// Lush Cinematic Modulated 4x4 Hadamard FDN Hall Reverb (Pre-allocated)
// ---------------------------------------------------------------------------

struct AllpassFilter {
    buf: Vec<f32>,
    base_len_44k: usize,
    active_len: usize,
    idx: usize,
}

impl AllpassFilter {
    fn new(base_len_44k: usize) -> Self {
        let max_len = (base_len_44k * 5).max(64);
        let active_len = base_len_44k.clamp(16, max_len);
        Self {
            buf: vec![0.0; max_len],
            base_len_44k,
            active_len,
            idx: 0,
        }
    }

    fn set_sample_rate(&mut self, sr: f32) {
        let scaled = ((self.base_len_44k as f32) * (sr / 44_100.0)).round() as usize;
        self.active_len = scaled.clamp(16, self.buf.len());
        if self.idx >= self.active_len {
            self.idx = 0;
        }
    }

    fn clear(&mut self) {
        self.buf.fill(0.0);
        self.idx = 0;
    }

    #[inline]
    fn process(&mut self, input: f32) -> f32 {
        let buf_out = self.buf[self.idx];
        let out = -input * 0.55 + buf_out;
        self.buf[self.idx] = flush_denormal(input + buf_out * 0.55);
        self.idx += 1;
        if self.idx >= self.active_len {
            self.idx = 0;
        }
        out
    }
}

struct FdnDelayLine {
    buf: Vec<f32>,
    base_len_44k: usize,
    active_len: f32,
    write_idx: usize,
    damp_state: f32,
}

impl FdnDelayLine {
    fn new(base_len_44k: usize) -> Self {
        // Pre-allocate 5x 44.1 kHz length (supports up to 192 kHz with zero RT allocations)
        let max_len = (base_len_44k * 5 + 128).max(256);
        Self {
            buf: vec![0.0; max_len],
            base_len_44k,
            active_len: base_len_44k as f32,
            write_idx: 0,
            damp_state: 0.0,
        }
    }

    fn set_sample_rate(&mut self, sr: f32) {
        let scaled = (self.base_len_44k as f32) * (sr / 44_100.0);
        self.active_len = scaled.clamp(64.0, (self.buf.len() - 64) as f32);
    }

    fn clear(&mut self) {
        self.buf.fill(0.0);
        self.write_idx = 0;
        self.damp_state = 0.0;
    }

    #[inline]
    fn read_modulated(&self, delay_samples: f32) -> f32 {
        let len = self.buf.len();
        let clamped = delay_samples.clamp(4.0, (len - 4) as f32);
        let d_int = clamped as usize;
        let frac = clamped - d_int as f32;
        let idx0 = (self.write_idx + len - d_int) % len;
        let idx1 = (idx0 + len - 1) % len;
        self.buf[idx0] + (self.buf[idx1] - self.buf[idx0]) * frac
    }

    #[inline]
    fn write(&mut self, sample: f32) {
        self.buf[self.write_idx] = flush_denormal(sample).clamp(-4.0, 4.0);
        self.write_idx += 1;
        if self.write_idx >= self.buf.len() {
            self.write_idx = 0;
        }
    }
}

const PRE_DELAY_MAX_SAMPLES: usize = 8192; // >170 ms at 48 kHz (covers up to 192 kHz)

struct StereoReverb {
    pre_delay_l: Vec<f32>,
    pre_delay_r: Vec<f32>,
    pre_idx: usize,
    diffusers_l: [AllpassFilter; 2],
    diffusers_r: [AllpassFilter; 2],
    fdn_lines: [FdnDelayLine; 4],
    lfo_phase: f32,
    wet_hpf_l: f32,
    wet_hpf_r: f32,
    wet_prev_in_l: f32,
    wet_prev_in_r: f32,
    last_sr: f32,
}

impl StereoReverb {
    fn new() -> Self {
        Self {
            pre_delay_l: vec![0.0; PRE_DELAY_MAX_SAMPLES],
            pre_delay_r: vec![0.0; PRE_DELAY_MAX_SAMPLES],
            pre_idx: 0,
            diffusers_l: [AllpassFilter::new(142), AllpassFilter::new(379)],
            diffusers_r: [AllpassFilter::new(167), AllpassFilter::new(409)],
            // Mutually prime hall delay lengths @ 44.1 kHz (~34..62 ms)
            fdn_lines: [
                FdnDelayLine::new(1499),
                FdnDelayLine::new(1877),
                FdnDelayLine::new(2281),
                FdnDelayLine::new(2749),
            ],
            lfo_phase: 0.0,
            wet_hpf_l: 0.0,
            wet_hpf_r: 0.0,
            wet_prev_in_l: 0.0,
            wet_prev_in_r: 0.0,
            last_sr: 44_100.0,
        }
    }

    fn sync_sample_rate(&mut self, sr: f32) {
        if (self.last_sr - sr).abs() <= 1.0 {
            return;
        }
        self.last_sr = sr;
        for d in &mut self.diffusers_l {
            d.set_sample_rate(sr);
        }
        for d in &mut self.diffusers_r {
            d.set_sample_rate(sr);
        }
        for line in &mut self.fdn_lines {
            line.set_sample_rate(sr);
        }
    }

    fn clear(&mut self) {
        self.pre_delay_l.fill(0.0);
        self.pre_delay_r.fill(0.0);
        self.pre_idx = 0;
        for d in &mut self.diffusers_l {
            d.clear();
        }
        for d in &mut self.diffusers_r {
            d.clear();
        }
        for line in &mut self.fdn_lines {
            line.clear();
        }
        self.wet_hpf_l = 0.0;
        self.wet_hpf_r = 0.0;
        self.wet_prev_in_l = 0.0;
        self.wet_prev_in_r = 0.0;
    }

    /// Returns lush, decorrelated wet-only stereo FDN hall reverb tail.
    #[inline]
    fn process_wet(&mut self, l: f32, r: f32, sr: f32, size_pct: u8, tone_pct: u8) -> (f32, f32) {
        self.sync_sample_rate(sr);
        let size = (size_pct.min(100) as f32) / 100.0;
        let tone = (tone_pct.min(100) as f32) / 100.0;

        // Pre-delay: 12..28 ms scaled by room size so dry transients stay crisp
        let pre_secs = 0.012 + size * 0.016;
        let pre_samples = ((pre_secs * sr).round() as usize).clamp(8, PRE_DELAY_MAX_SAMPLES - 2);
        let read_idx = (self.pre_idx + PRE_DELAY_MAX_SAMPLES - pre_samples) % PRE_DELAY_MAX_SAMPLES;
        let delayed_l = self.pre_delay_l[read_idx];
        let delayed_r = self.pre_delay_r[read_idx];
        self.pre_delay_l[self.pre_idx] = flush_denormal(l);
        self.pre_delay_r[self.pre_idx] = flush_denormal(r);
        self.pre_idx = (self.pre_idx + 1) % PRE_DELAY_MAX_SAMPLES;

        // 4-stage cascaded input diffusion
        let diff_l0 = self.diffusers_l[0].process(delayed_l * 0.5);
        let diff_l = self.diffusers_l[1].process(diff_l0);
        let diff_r0 = self.diffusers_r[0].process(delayed_r * 0.5);
        let diff_r = self.diffusers_r[1].process(diff_r0);

        // Gentle chorus-like LFO modulation (~0.35 Hz, ±0.4 ms) breaks up metallic modes
        self.lfo_phase += 0.35 / sr.max(8_000.0);
        if self.lfo_phase >= 1.0 {
            self.lfo_phase -= 1.0;
        }
        let mod_depth = 0.0004 * sr;
        let m0 = (self.lfo_phase * 2.0 * PI).sin() * mod_depth;
        let m1 = ((self.lfo_phase + 0.25) * 2.0 * PI).sin() * mod_depth;
        let m2 = ((self.lfo_phase + 0.50) * 2.0 * PI).sin() * mod_depth;
        let m3 = ((self.lfo_phase + 0.75) * 2.0 * PI).sin() * mod_depth;

        let y0 = self.fdn_lines[0].read_modulated(self.fdn_lines[0].active_len + m0);
        let y1 = self.fdn_lines[1].read_modulated(self.fdn_lines[1].active_len + m1);
        let y2 = self.fdn_lines[2].read_modulated(self.fdn_lines[2].active_len + m2);
        let y3 = self.fdn_lines[3].read_modulated(self.fdn_lines[3].active_len + m3);

        // Orthogonal 4x4 Hadamard matrix mixing: H4 * 0.5 (energy-preserving)
        let s0 = y0 + y1;
        let s1 = y0 - y1;
        let s2 = y2 + y3;
        let s3 = y2 - y3;
        let h0 = (s0 + s2) * 0.5;
        let h1 = (s1 + s3) * 0.5;
        let h2 = (s0 - s2) * 0.5;
        let h3 = (s1 - s3) * 0.5;

        // Per-line feedback & 1-pole LP damping (warm dark hall at low tone, airy at high tone)
        let feedback = 0.68 + size * 0.26; // 0.68..0.94
        let damp = (0.62 - tone * 0.46).clamp(0.10, 0.72);
        let fb = [h0, h1, h2, h3];
        let inputs = [diff_l, diff_r, diff_l * 0.7 - diff_r * 0.3, diff_r * 0.7 - diff_l * 0.3];

        for i in 0..4 {
            let line = &mut self.fdn_lines[i];
            line.damp_state = flush_denormal(fb[i] * (1.0 - damp) + line.damp_state * damp);
            line.write(inputs[i] * 0.45 + line.damp_state * feedback);
        }

        // Decorrelated stereo tap output
        let raw_out_l = (y0 + y2 * 0.7 - y1 * 0.3) * 0.55;
        let raw_out_r = (y1 + y3 * 0.7 - y0 * 0.3) * 0.55;

        // 1-pole ~120 Hz HPF on wet return keeps low-end mud out of the mix
        let r_hp = (-2.0 * PI * 120.0 / sr.max(8_000.0)).exp();
        self.wet_hpf_l = flush_denormal(r_hp * (self.wet_hpf_l + raw_out_l - self.wet_prev_in_l));
        self.wet_hpf_r = flush_denormal(r_hp * (self.wet_hpf_r + raw_out_r - self.wet_prev_in_r));
        self.wet_prev_in_l = raw_out_l;
        self.wet_prev_in_r = raw_out_r;

        (self.wet_hpf_l, self.wet_hpf_r)
    }

    /// Wet-only Concert Hall return tuned for a lush ~2.75s RT60 decay (`2.5–3.0s`),
    /// 24 ms pre-delay so transients stay crisp, warm high-frequency air damping, and
    /// 140 Hz low-cut on the wet return so bass/kicks stay tight.
    #[inline]
    fn process_concert_hall(&mut self, l: f32, r: f32, sr: f32) -> (f32, f32) {
        self.sync_sample_rate(sr);

        let pre_samples = ((0.024 * sr).round() as usize).clamp(8, PRE_DELAY_MAX_SAMPLES - 2);
        let read_idx = (self.pre_idx + PRE_DELAY_MAX_SAMPLES - pre_samples) % PRE_DELAY_MAX_SAMPLES;
        let delayed_l = self.pre_delay_l[read_idx];
        let delayed_r = self.pre_delay_r[read_idx];
        self.pre_delay_l[self.pre_idx] = flush_denormal(l);
        self.pre_delay_r[self.pre_idx] = flush_denormal(r);
        self.pre_idx = (self.pre_idx + 1) % PRE_DELAY_MAX_SAMPLES;

        let diff_l0 = self.diffusers_l[0].process(delayed_l * 0.5);
        let diff_l = self.diffusers_l[1].process(diff_l0);
        let diff_r0 = self.diffusers_r[0].process(delayed_r * 0.5);
        let diff_r = self.diffusers_r[1].process(diff_r0);

        self.lfo_phase += 0.30 / sr.max(8_000.0);
        if self.lfo_phase >= 1.0 {
            self.lfo_phase -= 1.0;
        }
        let mod_depth = 0.00045 * sr;
        let m0 = (self.lfo_phase * 2.0 * PI).sin() * mod_depth;
        let m1 = ((self.lfo_phase + 0.25) * 2.0 * PI).sin() * mod_depth;
        let m2 = ((self.lfo_phase + 0.50) * 2.0 * PI).sin() * mod_depth;
        let m3 = ((self.lfo_phase + 0.75) * 2.0 * PI).sin() * mod_depth;

        let y0 = self.fdn_lines[0].read_modulated(self.fdn_lines[0].active_len + m0);
        let y1 = self.fdn_lines[1].read_modulated(self.fdn_lines[1].active_len + m1);
        let y2 = self.fdn_lines[2].read_modulated(self.fdn_lines[2].active_len + m2);
        let y3 = self.fdn_lines[3].read_modulated(self.fdn_lines[3].active_len + m3);

        let s0 = y0 + y1;
        let s1 = y0 - y1;
        let s2 = y2 + y3;
        let s3 = y2 - y3;
        let h0 = (s0 + s2) * 0.5;
        let h1 = (s1 + s3) * 0.5;
        let h2 = (s0 - s2) * 0.5;
        let h3 = (s1 - s3) * 0.5;

        // Mean FDN line = 47.65 ms @ 44.1 kHz -> g = 0.892 yields ~2.75s RT60
        let feedback = 0.892f32;
        let damp = 0.28f32;
        let fb = [h0, h1, h2, h3];
        let inputs = [
            diff_l,
            diff_r,
            diff_l * 0.7 - diff_r * 0.3,
            diff_r * 0.7 - diff_l * 0.3,
        ];

        for i in 0..4 {
            let line = &mut self.fdn_lines[i];
            line.damp_state = flush_denormal(fb[i] * (1.0 - damp) + line.damp_state * damp);
            line.write(inputs[i] * 0.54 + line.damp_state * feedback);
        }

        let raw_out_l = (y0 + y2 * 0.7 - y1 * 0.3) * 0.76;
        let raw_out_r = (y1 + y3 * 0.7 - y0 * 0.3) * 0.76;

        // 140 Hz HPF on wet return prevents kick/bass mud in the shared concert hall
        let r_hp = (-2.0 * PI * 140.0 / sr.max(8_000.0)).exp();
        self.wet_hpf_l = flush_denormal(r_hp * (self.wet_hpf_l + raw_out_l - self.wet_prev_in_l));
        self.wet_hpf_r = flush_denormal(r_hp * (self.wet_hpf_r + raw_out_r - self.wet_prev_in_r));
        self.wet_prev_in_l = raw_out_l;
        self.wet_prev_in_r = raw_out_r;

        (self.wet_hpf_l, self.wet_hpf_r)
    }
}

/// Shared, zero-allocation "Concert Hall" Reverb Send Bus (`~2.75s` RT60).
///
/// Tracks send post-fader energy into this single shared hall so Strings, Pads,
/// Orchestral/Rock Drums, and Lead Guitar sit cohesively in the same acoustic space.
pub struct ConcertHallBus {
    reverb: StereoReverb,
    tail_active: bool,
    silent_blocks: u32,
}

impl Default for ConcertHallBus {
    fn default() -> Self {
        Self::new()
    }
}

impl ConcertHallBus {
    pub fn new() -> Self {
        Self {
            reverb: StereoReverb::new(),
            tail_active: false,
            silent_blocks: 0,
        }
    }

    #[allow(dead_code)]
    pub fn clear(&mut self) {
        self.reverb.clear();
        self.tail_active = false;
        self.silent_blocks = 0;
    }

    /// Processes stereo send buffers in-place into wet-only Concert Hall return samples.
    /// Safe for the real-time `cpal` callback (zero heap allocations, NaN self-healing).
    #[inline]
    pub fn process_block(&mut self, send_l: &mut [f32], send_r: &mut [f32], sample_rate: f32) {
        let frames = send_l.len().min(send_r.len());
        if frames == 0 {
            return;
        }
        let mut input_peak = 0.0f32;
        for i in 0..frames {
            let sl = if send_l[i].is_finite() { send_l[i] } else { 0.0 };
            let sr_s = if send_r[i].is_finite() { send_r[i] } else { 0.0 };
            send_l[i] = sl;
            send_r[i] = sr_s;
            input_peak = input_peak.max(sl.abs()).max(sr_s.abs());
        }

        if input_peak > 1e-6 {
            self.tail_active = true;
            self.silent_blocks = 0;
        } else if !self.tail_active {
            send_l[..frames].fill(0.0);
            send_r[..frames].fill(0.0);
            return;
        }

        let sr = sample_rate.max(8_000.0);
        let mut out_peak = 0.0f32;
        let mut non_finite = false;
        for i in 0..frames {
            let (wl, wr) = self.reverb.process_concert_hall(send_l[i], send_r[i], sr);
            if wl.is_finite() && wr.is_finite() {
                let cl = wl.clamp(-2.0, 2.0);
                let cr = wr.clamp(-2.0, 2.0);
                send_l[i] = cl;
                send_r[i] = cr;
                out_peak = out_peak.max(cl.abs()).max(cr.abs());
            } else {
                send_l[i] = 0.0;
                send_r[i] = 0.0;
                non_finite = true;
            }
        }

        if non_finite {
            self.reverb.clear();
            self.tail_active = false;
            self.silent_blocks = 0;
        } else if input_peak <= 1e-6 && out_peak < 1e-5 {
            self.silent_blocks = self.silent_blocks.saturating_add(1);
            if self.silent_blocks >= 32 {
                self.reverb.clear();
                self.tail_active = false;
                self.silent_blocks = 0;
            }
        } else {
            self.silent_blocks = 0;
        }
    }
}

// ---------------------------------------------------------------------------
// Per-Slot Reusable DSP State (Pre-allocated, Zero Allocations in Audio Thread)
// ---------------------------------------------------------------------------

const MOD_BUF_LEN: usize = 4096; // Power of 2 for fast bitmasking (~85ms at 48 kHz)
const MOD_BUF_MASK: usize = MOD_BUF_LEN - 1;

struct SlotDsp {
    // Cached state so biquads only recompute when parameters change
    last_effect: Option<FxEffectType>,
    last_p1: u8,
    last_p2: u8,
    last_p3: u8,
    last_sr: f32,

    // Stereo Biquads (shared by Eq3, GuitarAmp + 4x12 Cabinet Simulator, TapeWobble)
    bq_l: [Biquad; 7],
    bq_r: [Biquad; 7],

    // GuitarAmp sustain envelope & interstage LPF state
    amp_env: f32,
    amp_lp_l: f32,
    amp_lp_r: f32,

    // Compressor envelope
    comp_env: f32,

    // Bitcrusher sample-and-hold state
    crush_hold_l: f32,
    crush_hold_r: f32,
    crush_counter: u32,

    // Shared circular modulation/granular buffer (TapeWobble, Chorus, Phaser, PitchShifter, StereoWidener)
    mod_buf_l: Vec<f32>,
    mod_buf_r: Vec<f32>,
    mod_write_idx: usize,

    // Dual LFO phases (0.0..1.0)
    lfo_phase1: f32,
    lfo_phase2: f32,

    // 4-stage 1st-order allpass phaser state
    phaser_ap_l: [f32; 4],
    phaser_ap_r: [f32; 4],
    phaser_fb_l: f32,
    phaser_fb_r: f32,

    // Granular pitch-shifter phasor (0.0..1.0)
    pitch_phase: f32,

    // One-pole wet/dry mix smoother (~10ms) to prevent zipper noise on slider drags
    smoothed_mix: f32,
    mix_initialized: bool,
}

impl SlotDsp {
    fn new() -> Self {
        Self {
            last_effect: None,
            last_p1: 255,
            last_p2: 255,
            last_p3: 255,
            last_sr: 0.0,
            bq_l: [Biquad::identity(); 7],
            bq_r: [Biquad::identity(); 7],
            amp_env: 0.0,
            amp_lp_l: 0.0,
            amp_lp_r: 0.0,
            comp_env: 0.0,
            crush_hold_l: 0.0,
            crush_hold_r: 0.0,
            crush_counter: 0,
            mod_buf_l: vec![0.0; MOD_BUF_LEN],
            mod_buf_r: vec![0.0; MOD_BUF_LEN],
            mod_write_idx: 0,
            lfo_phase1: 0.0,
            lfo_phase2: 0.0,
            phaser_ap_l: [0.0; 4],
            phaser_ap_r: [0.0; 4],
            phaser_fb_l: 0.0,
            phaser_fb_r: 0.0,
            pitch_phase: 0.0,
            smoothed_mix: 0.0,
            mix_initialized: false,
        }
    }

    fn reset(&mut self) {
        for b in &mut self.bq_l {
            b.reset();
        }
        for b in &mut self.bq_r {
            b.reset();
        }
        self.amp_env = 0.0;
        self.amp_lp_l = 0.0;
        self.amp_lp_r = 0.0;
        self.comp_env = 0.0;
        self.crush_hold_l = 0.0;
        self.crush_hold_r = 0.0;
        self.crush_counter = 0;
        self.mod_buf_l.fill(0.0);
        self.mod_buf_r.fill(0.0);
        self.mod_write_idx = 0;
        self.lfo_phase1 = 0.0;
        self.lfo_phase2 = 0.0;
        self.phaser_ap_l = [0.0; 4];
        self.phaser_ap_r = [0.0; 4];
        self.phaser_fb_l = 0.0;
        self.phaser_fb_r = 0.0;
        self.pitch_phase = 0.0;
        self.mix_initialized = false;
    }

    #[inline]
    fn next_mix(&mut self, target_mix: f32, mix_coeff: f32) -> f32 {
        self.smoothed_mix += (target_mix - self.smoothed_mix) * mix_coeff;
        self.smoothed_mix
    }

    #[inline]
    fn read_mod_interp(buf: &[f32], write_idx: usize, delay_samples: f32) -> f32 {
        let clamped = delay_samples.clamp(1.0, (MOD_BUF_LEN - 3) as f32);
        let d_int = clamped as usize;
        let frac = clamped - (d_int as f32);
        let idx0 = (write_idx + MOD_BUF_LEN - d_int) & MOD_BUF_MASK;
        let idx1 = (idx0 + MOD_BUF_LEN - 1) & MOD_BUF_MASK;
        buf[idx0] + (buf[idx1] - buf[idx0]) * frac
    }

    fn sync_coefficients(&mut self, slot: &RtFxSlot, sr: f32) {
        let effect_changed = self.last_effect != Some(slot.effect);
        if effect_changed {
            self.reset();
        }
        let params_changed = effect_changed
            || self.last_p1 != slot.param1
            || self.last_p2 != slot.param2
            || self.last_p3 != slot.param3
            || (self.last_sr - sr).abs() > 1.0;

        if !params_changed {
            return;
        }

        self.last_effect = Some(slot.effect);
        self.last_p1 = slot.param1;
        self.last_p2 = slot.param2;
        self.last_p3 = slot.param3;
        self.last_sr = sr;

        match slot.effect {
            FxEffectType::Eq3 => {
                let bass_db = ((slot.param1.min(100) as f32) - 50.0) * 0.24;
                let mid_db = ((slot.param2.min(100) as f32) - 50.0) * 0.24;
                let treble_db = ((slot.param3.min(100) as f32) - 50.0) * 0.24;
                self.bq_l[0].set_low_shelf(sr, 120.0, bass_db);
                self.bq_r[0].set_low_shelf(sr, 120.0, bass_db);
                self.bq_l[1].set_peaking(sr, 1000.0, 1.0, mid_db);
                self.bq_r[1].set_peaking(sr, 1000.0, 1.0, mid_db);
                self.bq_l[2].set_high_shelf(sr, 6000.0, treble_db);
                self.bq_r[2].set_high_shelf(sr, 6000.0, treble_db);
            }
            FxEffectType::GuitarAmp => {
                let drive_norm = (slot.param1.min(100) as f32) / 100.0;
                let tone_norm = (slot.param2.min(100) as f32) / 100.0;
                let cab_norm = (slot.param3.min(100) as f32) / 100.0;
                // Pre-distortion stage: tight low cut + singing mid-focus push
                let pre_mid_hz = 700.0 + tone_norm * 260.0;
                let pre_mid_db = 1.8 + drive_norm * 2.0;

                // Post-distortion 4x12 Guitar Cabinet Simulator:
                // - 85 Hz HPF cuts sub-rumble & asymmetric DC offset generated by distortion
                // - 145 Hz warm closed-back speaker cabinet body resonance (+1.8 dB)
                // - 1.25–1.80 kHz warm midrange cone presence bump (+3.4 dB)
                // - Smooth 24 dB/oct dual-stage LPF rolling off harsh fizz above ~3.5–5.5 kHz
                let cab_mid_hz = 1250.0 + tone_norm * 550.0;
                let cab_hz = (2300.0 + cab_norm * 2650.0 + (tone_norm - 0.5) * 650.0)
                    .clamp(1800.0, (sr * 0.40).min(5500.0));
                let cab_hz2 = (cab_hz * 1.12).min(sr * 0.44);

                self.bq_l[0].set_highpass(sr, 110.0, 0.707);
                self.bq_r[0].set_highpass(sr, 110.0, 0.707);
                self.bq_l[1].set_peaking(sr, pre_mid_hz, 0.85, pre_mid_db);
                self.bq_r[1].set_peaking(sr, pre_mid_hz, 0.85, pre_mid_db);
                // Post-distortion Cabinet Simulator (bq[2..=6])
                self.bq_l[2].set_highpass(sr, 85.0, 0.707);
                self.bq_r[2].set_highpass(sr, 85.0, 0.707);
                self.bq_l[3].set_peaking(sr, 145.0, 0.95, 1.8);
                self.bq_r[3].set_peaking(sr, 145.0, 0.95, 1.8);
                self.bq_l[4].set_peaking(sr, cab_mid_hz, 0.90, 3.4);
                self.bq_r[4].set_peaking(sr, cab_mid_hz, 0.90, 3.4);
                self.bq_l[5].set_lowpass(sr, cab_hz, 0.78);
                self.bq_r[5].set_lowpass(sr, cab_hz, 0.78);
                self.bq_l[6].set_lowpass(sr, cab_hz2, 0.707);
                self.bq_r[6].set_lowpass(sr, cab_hz2, 0.707);
            }
            FxEffectType::TapeWobble => {
                // Warmth rolls off highs from 16 kHz down to 2.2 kHz and adds subtle low-mid bump
                let warmth = (slot.param1.min(100) as f32) / 100.0;
                let lpf_hz = 16_000.0 * (2200.0f32 / 16_000.0).powf(warmth);
                self.bq_l[0].set_lowpass(sr, lpf_hz, 0.72);
                self.bq_r[0].set_lowpass(sr, lpf_hz, 0.72);
                self.bq_l[1].set_low_shelf(sr, 220.0, warmth * 3.5);
                self.bq_r[1].set_low_shelf(sr, 220.0, warmth * 3.5);
            }
            FxEffectType::Filter => {
                // param1 = Cutoff (80 Hz .. 18 kHz log), param2 = Resonance (Q 0.65..6.5),
                // param3 = Mode (0..=33 Low-Pass, 34..=66 High-Pass, 67..=100 Warm Band-Pass)
                let cutoff_norm = (slot.param1.min(100) as f32) / 100.0;
                let res_norm = (slot.param2.min(100) as f32) / 100.0;
                let cutoff_hz = (80.0 * (18_000.0f32 / 80.0).powf(cutoff_norm)).min(sr * 0.44);
                let q = 0.65 + res_norm * res_norm * 5.85;
                match slot.param3 {
                    0..=33 => {
                        self.bq_l[0].set_lowpass(sr, cutoff_hz, q);
                        self.bq_r[0].set_lowpass(sr, cutoff_hz, q);
                    }
                    34..=66 => {
                        self.bq_l[0].set_highpass(sr, cutoff_hz, q);
                        self.bq_r[0].set_highpass(sr, cutoff_hz, q);
                    }
                    _ => {
                        self.bq_l[0].set_bandpass(sr, cutoff_hz, q);
                        self.bq_r[0].set_bandpass(sr, cutoff_hz, q);
                    }
                }
            }
            FxEffectType::Saturator => {
                // param1 = Warmth/Drive, param2 = Sub Punch (low-shelf boost at 85 Hz),
                // param3 = Tone/Air shelf at 7 kHz (50 = neutral)
                let sub_norm = (slot.param2.min(100) as f32) / 100.0;
                let tone_db = ((slot.param3.min(100) as f32) - 50.0) * 0.08;
                self.bq_l[0].set_low_shelf(sr, 85.0, sub_norm * 8.5);
                self.bq_r[0].set_low_shelf(sr, 85.0, sub_norm * 8.5);
                // 28 Hz DC blocker after asymmetric saturation
                self.bq_l[1].set_highpass(sr, 28.0, 0.707);
                self.bq_r[1].set_highpass(sr, 28.0, 0.707);
                self.bq_l[2].set_high_shelf(sr, 7000.0, tone_db);
                self.bq_r[2].set_high_shelf(sr, 7000.0, tone_db);
            }
            FxEffectType::Compressor => {
                // param2 > 50 adds a subtle 75 Hz (60-100 Hz) kick/tom low-end punch boost;
                // param2 <= 50 stays flat (identity) for 100% backwards compatibility.
                if slot.param2 > 50 {
                    let thump_norm = ((slot.param2.min(100) - 50) as f32) / 50.0;
                    let gain_db = thump_norm * 6.5;
                    self.bq_l[0].set_peaking(sr, 75.0, 0.85, gain_db);
                    self.bq_r[0].set_peaking(sr, 75.0, 0.85, gain_db);
                } else {
                    self.bq_l[0] = Biquad::identity();
                    self.bq_r[0] = Biquad::identity();
                }
            }
            _ => {}
        }
    }

    #[inline]
    #[allow(clippy::too_many_arguments)]
    fn process_slot_block(
        &mut self,
        slot: &RtFxSlot,
        left: &mut [f32],
        right: &mut [f32],
        sr: f32,
        bpm: f32,
        delay_line: Option<&mut StereoDelayLine>,
        reverb_unit: Option<&mut StereoReverb>,
    ) {
        let target_mix = (slot.mix.min(100) as f32) / 100.0;
        if !self.mix_initialized {
            self.smoothed_mix = target_mix;
            self.mix_initialized = true;
        }
        if target_mix <= 0.001 && self.smoothed_mix <= 0.001 && !slot.effect.has_tail() {
            return;
        }
        let mix_coeff = one_pole_coeff(0.010, sr);

        self.sync_coefficients(slot, sr);
        let frames = left.len().min(right.len());

        match slot.effect {
            FxEffectType::Eq3 => {
                for i in 0..frames {
                    let mix = self.next_mix(target_mix, mix_coeff);
                    let dl = left[i];
                    let dr = right[i];
                    let mut wl = self.bq_l[0].process(dl);
                    wl = self.bq_l[1].process(wl);
                    wl = self.bq_l[2].process(wl);
                    let mut wr = self.bq_r[0].process(dr);
                    wr = self.bq_r[1].process(wr);
                    wr = self.bq_r[2].process(wr);
                    left[i] = dl + (wl - dl) * mix;
                    right[i] = dr + (wr - dr) * mix;
                }
            }

            FxEffectType::GuitarAmp => {
                let drive_norm = (slot.param1.min(100) as f32) / 100.0;
                let stage1_gain = 1.60 + drive_norm * drive_norm * 18.5;
                let stage2_gain = 1.15 + drive_norm * 2.55;
                let asym_bias = 0.05 + drive_norm * 0.09;
                let bias_offset = asym_bias.tanh();
                let amp_level = 0.34 / (1.0 + drive_norm * 0.22);
                // Fast pre-gain optical/FET sustainer: lifts decaying clean notes smoothly into
                // tube saturation so rock leads sing instead of thinning out, gated near silence.
                let atk_c = (-1.0 / (0.004 * sr)).exp();
                let rel_c = (-1.0 / (0.140 * sr)).exp();
                let lp_c = (1.0 - (-std::f32::consts::TAU * 4800.0 / sr).exp()).clamp(0.05, 0.95);

                for i in 0..frames {
                    let mix = self.next_mix(target_mix, mix_coeff);
                    let dl = if left[i].is_finite() { left[i] } else { 0.0 };
                    let dr = if right[i].is_finite() { right[i] } else { 0.0 };

                    let peak = dl.abs().max(dr.abs());
                    let env_c = if peak > self.amp_env { atk_c } else { rel_c };
                    self.amp_env = env_c * self.amp_env + (1.0 - env_c) * peak;
                    if self.amp_env < 1e-12 {
                        self.amp_env = 0.0;
                    }
                    let gate = (self.amp_env / 0.004).clamp(0.0, 1.0);
                    let raw_lift = (0.24 / (self.amp_env + 0.025)).clamp(0.75, 4.2);
                    let sustain = 1.0 + drive_norm * (raw_lift - 1.0) * 0.88 * gate;

                    let hp_l = self.bq_l[0].process(dl * sustain);
                    let pre_l = self.bq_l[1].process(hp_l);
                    let hp_r = self.bq_r[0].process(dr * sustain);
                    let pre_r = self.bq_r[1].process(hp_r);

                    let s1_l = (pre_l * stage1_gain + asym_bias).tanh() - bias_offset;
                    let s1_r = (pre_r * stage1_gain + asym_bias).tanh() - bias_offset;

                    self.amp_lp_l += lp_c * (s1_l - self.amp_lp_l);
                    self.amp_lp_r += lp_c * (s1_r - self.amp_lp_r);
                    if self.amp_lp_l.abs() < 1e-12 {
                        self.amp_lp_l = 0.0;
                    }
                    if self.amp_lp_r.abs() < 1e-12 {
                        self.amp_lp_r = 0.0;
                    }

                    let s2_l = (self.amp_lp_l * stage2_gain).tanh() * amp_level;
                    let s2_r = (self.amp_lp_r * stage2_gain).tanh() * amp_level;

                    // Post-distortion 4x12 Guitar Cabinet Simulator:
                    // 85 Hz HPF -> 145 Hz body -> 1.25-1.8 kHz warm mid bump -> 24 dB/oct speaker rolloff
                    let mut cab_l = self.bq_l[2].process(s2_l);
                    cab_l = self.bq_l[3].process(cab_l);
                    cab_l = self.bq_l[4].process(cab_l);
                    cab_l = self.bq_l[5].process(cab_l);
                    cab_l = self.bq_l[6].process(cab_l);

                    let mut cab_r = self.bq_r[2].process(s2_r);
                    cab_r = self.bq_r[3].process(cab_r);
                    cab_r = self.bq_r[4].process(cab_r);
                    cab_r = self.bq_r[5].process(cab_r);
                    cab_r = self.bq_r[6].process(cab_r);

                    left[i] = (dl + (cab_l - dl) * mix).clamp(-2.0, 2.0);
                    right[i] = (dr + (cab_r - dr) * mix).clamp(-2.0, 2.0);
                }
            }

            FxEffectType::Compressor => {
                let punch_norm = (slot.param1.min(100) as f32) / 100.0;
                let thresh_db = -6.0 - punch_norm * 22.0;
                let ratio = 1.5 + punch_norm * 4.5;
                let makeup = 10.0f32.powf((punch_norm * 5.5) / 20.0);
                // 15 ms transient-preserving attack lets kick/snare snap pass cleanly
                // before the VCA tightens sustain, paired with snappy 75 ms release.
                let attack_coeff = (-1.0 / (0.015 * sr)).exp();
                let release_coeff = (-1.0 / (0.075 * sr)).exp();
                let apply_thump = slot.param2 > 50;

                for i in 0..frames {
                    let mix = self.next_mix(target_mix, mix_coeff);
                    let dl = if left[i].is_finite() { left[i] } else { 0.0 };
                    let dr = if right[i].is_finite() { right[i] } else { 0.0 };
                    let peak = dl.abs().max(dr.abs());
                    let coeff = if peak > self.comp_env {
                        attack_coeff
                    } else {
                        release_coeff
                    };
                    self.comp_env = flush_denormal(peak + coeff * (self.comp_env - peak));
                    let env_db = 20.0 * self.comp_env.max(1e-5).log10();
                    let gain_reduction_db = if env_db > thresh_db {
                        (env_db - thresh_db) * (1.0 - 1.0 / ratio)
                    } else {
                        0.0
                    };
                    let gain = 10.0f32.powf(-gain_reduction_db / 20.0) * makeup;
                    let mut wl = dl * gain;
                    let mut wr = dr * gain;
                    if apply_thump {
                        wl = self.bq_l[0].process(wl);
                        wr = self.bq_r[0].process(wr);
                    }
                    left[i] = (dl + (wl - dl) * mix).clamp(-2.2, 2.2);
                    right[i] = (dr + (wr - dr) * mix).clamp(-2.2, 2.2);
                }
            }

            FxEffectType::Delay => {
                if let Some(delay) = delay_line {
                    for i in 0..frames {
                        let wet_gain = self.next_mix(target_mix, mix_coeff) * 0.78;
                        let dl = left[i];
                        let dr = right[i];
                        let (wl, wr) = delay.process_classic(dl, dr, sr, slot.param1, slot.param2);
                        left[i] = dl + wl * wet_gain;
                        right[i] = dr + wr * wet_gain;
                    }
                }
            }

            FxEffectType::PingPongDelay => {
                if let Some(delay) = delay_line {
                    for i in 0..frames {
                        let wet_gain = self.next_mix(target_mix, mix_coeff) * 0.85;
                        let dl = left[i];
                        let dr = right[i];
                        let (wl, wr) =
                            delay.process_ping_pong(dl, dr, sr, bpm, slot.param1, slot.param2);
                        left[i] = dl + wl * wet_gain;
                        right[i] = dr + wr * wet_gain;
                    }
                }
            }

            FxEffectType::Reverb => {
                if let Some(rev) = reverb_unit {
                    for i in 0..frames {
                        let mix = self.next_mix(target_mix, mix_coeff);
                        let dry_gain = 1.0 - mix * 0.35;
                        let wet_gain = mix * 0.75;
                        let dl = left[i];
                        let dr = right[i];
                        let (wl, wr) = rev.process_wet(dl, dr, sr, slot.param1, slot.param2);
                        left[i] = dl * dry_gain + wl * wet_gain;
                        right[i] = dr * dry_gain + wr * wet_gain;
                    }
                }
            }

            // 1. Lo-Fi / Bitcrusher: param1 = Crunch (bit depth), param2 = Sample Rate reduction
            FxEffectType::Bitcrusher => {
                let crunch = (slot.param1.min(100) as f32) / 100.0;
                let sr_red = (slot.param2.min(100) as f32) / 100.0;
                // Bit depth: 16 bits at 0% down to 2.5 bits at 100%
                let bits = 16.0 - crunch * 13.5;
                let levels = 2.0f32.powf(bits - 1.0);
                let inv_levels = 1.0 / levels;
                // Sample-and-hold factor: 1x at 0% up to 32x at 100%
                let hold_steps = (1.0 + sr_red * sr_red * 31.0).round() as u32;
                let grit_gain = 1.0 + crunch * 1.4;

                for i in 0..frames {
                    let mix = self.next_mix(target_mix, mix_coeff);
                    let dl = left[i];
                    let dr = right[i];

                    if self.crush_counter == 0 {
                        let ql = ((dl * grit_gain).tanh() * levels).round() * inv_levels;
                        let qr = ((dr * grit_gain).tanh() * levels).round() * inv_levels;
                        self.crush_hold_l = ql;
                        self.crush_hold_r = qr;
                    }
                    self.crush_counter += 1;
                    if self.crush_counter >= hold_steps {
                        self.crush_counter = 0;
                    }

                    left[i] = dl + (self.crush_hold_l - dl) * mix;
                    right[i] = dr + (self.crush_hold_r - dr) * mix;
                }
            }

            // 2. Tape Wobble: param1 = Warmth (saturation + LPF), param2 = Flutter (wow & flutter)
            FxEffectType::TapeWobble => {
                let warmth = (slot.param1.min(100) as f32) / 100.0;
                let flutter = (slot.param2.min(100) as f32) / 100.0;
                let sat_drive = 1.0 + warmth * 2.8;
                let sat_norm = 1.0 / sat_drive.tanh().max(0.1);

                // Dual LFO: slow wow (~0.55 Hz) + fast tape flutter (~6.2 Hz)
                let wow_inc = 0.55 / sr;
                let flut_inc = 6.2 / sr;
                let base_delay = 0.008 * sr; // 8 ms center
                let wow_depth = flutter * 0.0045 * sr; // up to +/- 4.5 ms
                let flut_depth = flutter * 0.0012 * sr; // up to +/- 1.2 ms

                for i in 0..frames {
                    let mix = self.next_mix(target_mix, mix_coeff);
                    let dl = left[i];
                    let dr = right[i];

                    self.mod_buf_l[self.mod_write_idx] = dl;
                    self.mod_buf_r[self.mod_write_idx] = dr;

                    let wow = (2.0 * PI * self.lfo_phase1).sin() * wow_depth;
                    let flut = (2.0 * PI * self.lfo_phase2).sin() * flut_depth;
                    let delay_l = base_delay + wow + flut;
                    // Slight stereo phase offset on flutter for lush cassette feel
                    let flut_r = (2.0 * PI * (self.lfo_phase2 + 0.17)).sin() * flut_depth;
                    let delay_r = base_delay + wow + flut_r;

                    let mut wl = Self::read_mod_interp(&self.mod_buf_l, self.mod_write_idx, delay_l);
                    let mut wr = Self::read_mod_interp(&self.mod_buf_r, self.mod_write_idx, delay_r);

                    // Tape saturation + warm tone shaping
                    wl = (wl * sat_drive).tanh() * sat_norm;
                    wr = (wr * sat_drive).tanh() * sat_norm;
                    wl = self.bq_l[0].process(wl);
                    wl = self.bq_l[1].process(wl);
                    wr = self.bq_r[0].process(wr);
                    wr = self.bq_r[1].process(wr);

                    self.mod_write_idx = (self.mod_write_idx + 1) & MOD_BUF_MASK;
                    self.lfo_phase1 = (self.lfo_phase1 + wow_inc).fract();
                    self.lfo_phase2 = (self.lfo_phase2 + flut_inc).fract();

                    left[i] = dl + (wl - dl) * mix;
                    right[i] = dr + (wr - dr) * mix;
                }
            }

            // 3. Stereo Chorus: param1 = Depth, param2 = Rate (0.15..4.0 Hz)
            FxEffectType::Chorus => {
                let depth = (slot.param1.min(100) as f32) / 100.0;
                let rate_norm = (slot.param2.min(100) as f32) / 100.0;
                let rate_hz = 0.15 + rate_norm * rate_norm * 3.85;
                let phase_inc = rate_hz / sr;
                let center_delay = 0.012 * sr; // 12 ms
                let sweep_samples = (0.0005 + depth * 0.0075) * sr; // 0.5..8.0 ms

                for i in 0..frames {
                    let mix = self.next_mix(target_mix, mix_coeff);
                    let dl = left[i];
                    let dr = right[i];

                    self.mod_buf_l[self.mod_write_idx] = dl;
                    self.mod_buf_r[self.mod_write_idx] = dr;

                    // Quadrature LFOs (90 deg offset) for wide stereo shimmer
                    let lfo_l = (2.0 * PI * self.lfo_phase1).sin();
                    let lfo_r = (2.0 * PI * self.lfo_phase1).cos();

                    let wl = Self::read_mod_interp(
                        &self.mod_buf_l,
                        self.mod_write_idx,
                        center_delay + lfo_l * sweep_samples,
                    );
                    let wr = Self::read_mod_interp(
                        &self.mod_buf_r,
                        self.mod_write_idx,
                        center_delay + lfo_r * sweep_samples,
                    );

                    self.mod_write_idx = (self.mod_write_idx + 1) & MOD_BUF_MASK;
                    self.lfo_phase1 = (self.lfo_phase1 + phase_inc).fract();

                    left[i] = dl + (wl - dl) * mix;
                    right[i] = dr + (wr - dr) * mix;
                }
            }

            // 4. Phaser / Flanger: param1 = Sweep (rate), param2 = Feedback (resonance)
            FxEffectType::Phaser => {
                let sweep = (slot.param1.min(100) as f32) / 100.0;
                let fb_norm = (slot.param2.min(100) as f32) / 100.0;
                let rate_hz = 0.12 + sweep * sweep * 3.2;
                let phase_inc = rate_hz / sr;
                let feedback = fb_norm * 0.80;
                let max_freq = (sr * 0.45).max(250.0);

                for i in 0..frames {
                    let mix = self.next_mix(target_mix, mix_coeff);
                    let dl = left[i];
                    let dr = right[i];

                    // Triangle-smoothed sine LFO sweeping 220 Hz .. min(4200 Hz, 0.45 * sr)
                    let lfo_l = 0.5 + 0.5 * (2.0 * PI * self.lfo_phase1).sin();
                    let lfo_r = 0.5 + 0.5 * (2.0 * PI * (self.lfo_phase1 + 0.25)).sin();

                    let freq_l = (220.0 * (4200.0f32 / 220.0).powf(lfo_l)).min(max_freq);
                    let freq_r = (220.0 * (4200.0f32 / 220.0).powf(lfo_r)).min(max_freq);
                    let g_l = (PI * freq_l / sr).tan().clamp(1e-5, 100.0);
                    let g_r = (PI * freq_r / sr).tan().clamp(1e-5, 100.0);
                    let a_l = (1.0 - g_l) / (1.0 + g_l);
                    let a_r = (1.0 - g_r) / (1.0 + g_r);

                    // 4 cascaded 1st-order allpass stages (L)
                    let mut xl = (dl + self.phaser_fb_l * feedback).clamp(-1.5, 1.5);
                    for ap in &mut self.phaser_ap_l {
                        let y = a_l * xl + *ap;
                        *ap = flush_denormal(xl - a_l * y);
                        xl = y;
                    }
                    self.phaser_fb_l = flush_denormal(xl);

                    // 4 cascaded 1st-order allpass stages (R)
                    let mut xr = (dr + self.phaser_fb_r * feedback).clamp(-1.5, 1.5);
                    for ap in &mut self.phaser_ap_r {
                        let y = a_r * xr + *ap;
                        *ap = flush_denormal(xr - a_r * y);
                        xr = y;
                    }
                    self.phaser_fb_r = flush_denormal(xr);

                    // Subtle short-delay flanger jet comb blend
                    self.mod_buf_l[self.mod_write_idx] = dl;
                    self.mod_buf_r[self.mod_write_idx] = dr;
                    let fl_l = Self::read_mod_interp(
                        &self.mod_buf_l,
                        self.mod_write_idx,
                        (0.0008 + lfo_l * 0.0045) * sr,
                    );
                    let fl_r = Self::read_mod_interp(
                        &self.mod_buf_r,
                        self.mod_write_idx,
                        (0.0008 + lfo_r * 0.0045) * sr,
                    );
                    self.mod_write_idx = (self.mod_write_idx + 1) & MOD_BUF_MASK;
                    self.lfo_phase1 = (self.lfo_phase1 + phase_inc).fract();

                    // Combine inverted allpass + subtle flanger comb for deep notches
                    let wl = (dl + xl) * 0.5 + fl_l * 0.25 * fb_norm;
                    let wr = (dr + xr) * 0.5 + fl_r * 0.25 * fb_norm;

                    left[i] = dl + (wl - dl) * mix;
                    right[i] = dr + (wr - dr) * mix;
                }
            }

            // 5. Pitch Shifter: param1 = 0..=24 mapped to -12..=+12 semitones (12 = 0 st)
            FxEffectType::PitchShifter => {
                let semitones = (slot.param1.min(24) as i32) - 12;
                if semitones == 0 {
                    return;
                }
                let ratio = 2.0f32.powf((semitones as f32) / 12.0);
                let window_len = 2048.0f32;
                let phasor_inc = (1.0 - ratio) / window_len;

                for i in 0..frames {
                    let mix = self.next_mix(target_mix, mix_coeff);
                    let dl = left[i];
                    let dr = right[i];

                    self.mod_buf_l[self.mod_write_idx] = dl;
                    self.mod_buf_r[self.mod_write_idx] = dr;

                    let p_a = self.pitch_phase;
                    let p_b = (p_a + 0.5).fract();

                    let d_a = 2.0 + p_a * window_len;
                    let d_b = 2.0 + p_b * window_len;

                    // Dual Hann crossfade windows (sum identically to 1.0)
                    let w_a = 0.5 * (1.0 - (2.0 * PI * p_a).cos());
                    let w_b = 0.5 * (1.0 - (2.0 * PI * p_b).cos());

                    let wl = Self::read_mod_interp(&self.mod_buf_l, self.mod_write_idx, d_a) * w_a
                        + Self::read_mod_interp(&self.mod_buf_l, self.mod_write_idx, d_b) * w_b;
                    let wr = Self::read_mod_interp(&self.mod_buf_r, self.mod_write_idx, d_a) * w_a
                        + Self::read_mod_interp(&self.mod_buf_r, self.mod_write_idx, d_b) * w_b;

                    self.mod_write_idx = (self.mod_write_idx + 1) & MOD_BUF_MASK;
                    self.pitch_phase = (self.pitch_phase + phasor_inc).rem_euclid(1.0);

                    left[i] = dl + (wl - dl) * mix;
                    right[i] = dr + (wr - dr) * mix;
                }
            }

            // 6. Stereo Widener: param1 = Width (0% = mono, 50% = original, 100% = super wide)
            FxEffectType::StereoWidener => {
                let width_norm = (slot.param1.min(100) as f32) / 100.0;
                let side_gain = width_norm * 2.0; // 0.0 .. 2.0
                let haas_amt = ((width_norm - 0.5).max(0.0)) * 0.55; // adds stereo spread even for mono sources
                let haas_delay = (0.011 * sr).clamp(16.0, (MOD_BUF_LEN - 4) as f32);

                for i in 0..frames {
                    let mix = self.next_mix(target_mix, mix_coeff);
                    let dl = left[i];
                    let dr = right[i];

                    let mid = (dl + dr) * 0.5;
                    let side = (dl - dr) * 0.5;

                    self.mod_buf_l[self.mod_write_idx] = mid;
                    let delayed_mid =
                        Self::read_mod_interp(&self.mod_buf_l, self.mod_write_idx, haas_delay);
                    self.mod_write_idx = (self.mod_write_idx + 1) & MOD_BUF_MASK;

                    let spread_side = side * side_gain + (delayed_mid - mid) * haas_amt;
                    let wl = mid + spread_side;
                    let wr = mid - spread_side;

                    left[i] = dl + (wl - dl) * mix;
                    right[i] = dr + (wr - dr) * mix;
                }
            }

            // 7. Resonant Tone Filter: param1 = Cutoff (80Hz..18kHz), param2 = Resonance, param3 = Mode (LPF/HPF/BPF)
            FxEffectType::Filter => {
                for i in 0..frames {
                    let mix = self.next_mix(target_mix, mix_coeff);
                    let dl = left[i];
                    let dr = right[i];
                    // Gentle soft-clip at +/- 2.5 prevents resonant spikes from clipping harsh digital distortion
                    let wl = (self.bq_l[0].process(dl) * 0.4).tanh() * 2.5;
                    let wr = (self.bq_r[0].process(dr) * 0.4).tanh() * 2.5;
                    left[i] = dl + (wl - dl) * mix;
                    right[i] = dr + (wr - dr) * mix;
                }
            }

            // 8. Analog Warmth & Sub Enhancer: param1 = Warmth/Drive, param2 = Sub Punch, param3 = Tone
            FxEffectType::Saturator => {
                let drive_norm = (slot.param1.min(100) as f32) / 100.0;
                let drive = 1.0 + drive_norm * drive_norm * 6.5;
                let asym_bias = drive_norm * 0.10;
                let bias_offset = asym_bias.tanh();
                let comp_gain = 1.0 / (1.0 + drive_norm * 0.65);

                for i in 0..frames {
                    let mix = self.next_mix(target_mix, mix_coeff);
                    let dl = left[i];
                    let dr = right[i];

                    let sub_l = self.bq_l[0].process(dl);
                    let sub_r = self.bq_r[0].process(dr);

                    let sat_l = ((sub_l * drive + asym_bias).tanh() - bias_offset) * comp_gain;
                    let sat_r = ((sub_r * drive + asym_bias).tanh() - bias_offset) * comp_gain;

                    let dc_l = self.bq_l[1].process(sat_l);
                    let dc_r = self.bq_r[1].process(sat_r);

                    let wl = self.bq_l[2].process(dc_l);
                    let wr = self.bq_r[2].process(dc_r);

                    left[i] = dl + (wl - dl) * mix;
                    right[i] = dr + (wr - dr) * mix;
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Complete Modular Per-Track FX Chain
// ---------------------------------------------------------------------------

pub struct TrackFxChain {
    config: RtFxChainConfig,
    slot_dsps: Vec<SlotDsp>,
    delay_pool: [StereoDelayLine; 2],
    delay_owners: [Option<usize>; 2],
    reverb_pool: [StereoReverb; 2],
    reverb_owners: [Option<usize>; 2],
}

impl TrackFxChain {
    pub fn new() -> Self {
        let mut slot_dsps = Vec::with_capacity(MAX_FX_SLOTS);
        for _ in 0..MAX_FX_SLOTS {
            slot_dsps.push(SlotDsp::new());
        }
        Self {
            config: RtFxChainConfig::default(),
            slot_dsps,
            delay_pool: [StereoDelayLine::new(), StereoDelayLine::new()],
            delay_owners: [None, None],
            reverb_pool: [StereoReverb::new(), StereoReverb::new()],
            reverb_owners: [None, None],
        }
    }

    #[inline]
    pub fn config(&self) -> RtFxChainConfig {
        self.config
    }

    fn bind_delay_pool(&mut self, slot_idx: usize) -> Option<usize> {
        if let Some(pool_idx) = self.delay_owners.iter().position(|&o| o == Some(slot_idx)) {
            return Some(pool_idx);
        }
        if let Some(pool_idx) = self.delay_owners.iter().position(|o| o.is_none()) {
            self.delay_owners[pool_idx] = Some(slot_idx);
            self.delay_pool[pool_idx].clear();
            return Some(pool_idx);
        }
        None
    }

    fn bind_reverb_pool(&mut self, slot_idx: usize) -> Option<usize> {
        if let Some(pool_idx) = self.reverb_owners.iter().position(|&o| o == Some(slot_idx)) {
            return Some(pool_idx);
        }
        if let Some(pool_idx) = self.reverb_owners.iter().position(|o| o.is_none()) {
            self.reverb_owners[pool_idx] = Some(slot_idx);
            self.reverb_pool[pool_idx].clear();
            return Some(pool_idx);
        }
        None
    }

    pub fn set_config(&mut self, next: RtFxChainConfig, sample_rate: f32) {
        let prev = self.config;
        self.config = next;
        let n = (next.count as usize).min(MAX_FX_SLOTS);

        // Release & clear any delay/reverb pool entry whose owning slot was removed, disabled,
        // or switched to a different effect type so slots never inherit stale tails.
        for pool_idx in 0..self.delay_owners.len() {
            if let Some(slot_idx) = self.delay_owners[pool_idx] {
                let still_valid = slot_idx < n
                    && next.slots[slot_idx].enabled
                    && matches!(
                        next.slots[slot_idx].effect,
                        FxEffectType::Delay | FxEffectType::PingPongDelay
                    )
                    && (slot_idx >= (prev.count as usize)
                        || prev.slots[slot_idx].effect == next.slots[slot_idx].effect);
                if !still_valid {
                    self.delay_owners[pool_idx] = None;
                    self.delay_pool[pool_idx].clear();
                }
            }
        }
        for pool_idx in 0..self.reverb_owners.len() {
            if let Some(slot_idx) = self.reverb_owners[pool_idx] {
                let still_valid = slot_idx < n
                    && next.slots[slot_idx].enabled
                    && next.slots[slot_idx].effect == FxEffectType::Reverb;
                if !still_valid {
                    self.reverb_owners[pool_idx] = None;
                    self.reverb_pool[pool_idx].clear();
                }
            }
        }

        let sr = sample_rate.max(8_000.0);
        for i in 0..n {
            self.slot_dsps[i].sync_coefficients(&next.slots[i], sr);
        }
    }

    pub fn set_params(&mut self, params: &FxParams, sample_rate: f32) {
        self.set_config(params.to_rt_config(), sample_rate);
    }

    pub fn reset_tails(&mut self) {
        for d in &mut self.delay_pool {
            d.clear();
        }
        self.delay_owners = [None; 2];
        for r in &mut self.reverb_pool {
            r.clear();
        }
        self.reverb_owners = [None; 2];
        for dsp in &mut self.slot_dsps {
            dsp.reset();
        }
    }

    #[inline]
    pub fn process_block(&mut self, left: &mut [f32], right: &mut [f32], sample_rate: f32, bpm: f32) {
        if !self.config.any_enabled() {
            return;
        }

        let sr = sample_rate.max(8_000.0);
        let count = (self.config.count as usize).min(MAX_FX_SLOTS);
        let frames = left.len().min(right.len());

        for idx in 0..count {
            let slot = self.config.slots[idx];
            if !slot.enabled {
                continue;
            }

            let delay_pool_idx = if matches!(
                slot.effect,
                FxEffectType::Delay | FxEffectType::PingPongDelay
            ) {
                self.bind_delay_pool(idx)
            } else {
                None
            };

            let reverb_pool_idx = if slot.effect == FxEffectType::Reverb {
                self.bind_reverb_pool(idx)
            } else {
                None
            };

            let delay_ref = delay_pool_idx.map(|p| &mut self.delay_pool[p]);
            let reverb_ref = reverb_pool_idx.map(|p| &mut self.reverb_pool[p]);

            self.slot_dsps[idx].process_slot_block(
                &slot,
                left,
                right,
                sr,
                bpm,
                delay_ref,
                reverb_ref,
            );

            // Guard against NaN/Inf latching in feedback filters across the bus.
            let mut non_finite = false;
            for i in 0..frames {
                if !left[i].is_finite() {
                    left[i] = 0.0;
                    non_finite = true;
                }
                if !right[i].is_finite() {
                    right[i] = 0.0;
                    non_finite = true;
                }
            }
            if non_finite {
                self.slot_dsps[idx].reset();
                if let Some(p) = delay_pool_idx {
                    self.delay_pool[p].clear();
                }
                if let Some(p) = reverb_pool_idx {
                    self.reverb_pool[p].clear();
                }
            }
        }
    }
}

impl Default for TrackFxChain {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn single_slot_params(slot: FxSlot) -> FxParams {
        FxParams {
            bypassed: false,
            slots: Some(vec![slot]),
            ..FxParams::default()
        }
    }

    #[test]
    fn bypass_passes_audio_unchanged() {
        let mut chain = TrackFxChain::new();
        chain.set_params(
            &FxParams {
                bypassed: true,
                slots: Some(vec![FxSlot {
                    id: "s1".into(),
                    effect: FxEffectType::GuitarAmp,
                    enabled: true,
                    mix: 100,
                    param1: 100,
                    param2: 70,
                    param3: 50,
                }]),
                ..FxParams::default()
            },
            48_000.0,
        );
        let orig = [0.25f32, -0.5, 0.75, -0.125];
        let mut l = orig;
        let mut r = orig;
        chain.process_block(&mut l, &mut r, 48_000.0, 120.0);
        assert_eq!(l, orig);
        assert_eq!(r, orig);
    }

    #[test]
    fn legacy_fx_json_migrates_into_ordered_slots() {
        let legacy_json = r#"{
            "bypassed": false,
            "eqEnabled": true,
            "eqBass": 60,
            "eqMid": 50,
            "eqTreble": 28,
            "ampEnabled": false,
            "ampDrive": 45,
            "ampTone": 60,
            "compEnabled": true,
            "compPunch": 70,
            "delayEnabled": false,
            "delayMix": 25,
            "delayTime": 40,
            "reverbEnabled": true,
            "reverbSize": 55,
            "reverbWet": 35
        }"#;
        let parsed: FxParams = serde_json::from_str(legacy_json).expect("legacy JSON should parse");
        assert!(parsed.slots.is_none());
        let rt = parsed.to_rt_config();
        assert_eq!(rt.count, 3);
        assert_eq!(rt.slots[0].effect, FxEffectType::Eq3);
        assert_eq!(rt.slots[0].param3, 28);
        assert_eq!(rt.slots[1].effect, FxEffectType::Compressor);
        assert_eq!(rt.slots[1].param1, 70);
        assert_eq!(rt.slots[2].effect, FxEffectType::Reverb);
        assert_eq!(rt.slots[2].mix, 35);
        assert!(rt.has_tail());
    }

    #[test]
    fn bitcrusher_quantizes_and_holds_signal() {
        let sr = 48_000.0;
        let mut chain = TrackFxChain::new();
        chain.set_params(
            &single_slot_params(FxSlot {
                id: "bc".into(),
                effect: FxEffectType::Bitcrusher,
                enabled: true,
                mix: 100,
                param1: 85,
                param2: 80,
                param3: 50,
            }),
            sr,
        );
        let mut l: Vec<f32> = (0..512)
            .map(|i| (2.0 * PI * 440.0 * (i as f32) / sr).sin() * 0.6)
            .collect();
        let mut r = l.clone();
        let orig = l.clone();
        chain.process_block(&mut l, &mut r, sr, 120.0);

        // Consecutive identical samples prove sample-and-hold decimation is active
        let held_pairs = l.windows(2).filter(|w| (w[0] - w[1]).abs() < 1e-6).count();
        assert!(held_pairs > 200, "expected sample-and-hold steps, got {held_pairs}");
        let diff = l
            .iter()
            .zip(orig.iter())
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        assert!(diff > 0.05, "expected bitcrusher quantization diff={diff}");
    }

    #[test]
    fn tape_wobble_modulates_and_warms_signal() {
        let sr = 48_000.0;
        let mut chain = TrackFxChain::new();
        chain.set_params(
            &single_slot_params(FxSlot {
                id: "tw".into(),
                effect: FxEffectType::TapeWobble,
                enabled: true,
                mix: 100,
                param1: 75,
                param2: 70,
                param3: 50,
            }),
            sr,
        );
        let mut l: Vec<f32> = (0..2048)
            .map(|i| (2.0 * PI * 660.0 * (i as f32) / sr).sin() * 0.5)
            .collect();
        let mut r = l.clone();
        chain.process_block(&mut l, &mut r, sr, 120.0);

        let peak = l[512..].iter().fold(0.0f32, |a, &x| a.max(x.abs()));
        assert!(peak > 0.1 && peak < 1.2, "unexpected tape wobble peak={peak}");
        // Slight stereo flutter offset creates subtle L/R width
        let stereo_diff = l[1024..]
            .iter()
            .zip(r[1024..].iter())
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        assert!(stereo_diff > 0.001, "expected stereo flutter spread");
    }

    #[test]
    fn chorus_creates_stereo_shimmer() {
        let sr = 48_000.0;
        let mut chain = TrackFxChain::new();
        chain.set_params(
            &single_slot_params(FxSlot {
                id: "ch".into(),
                effect: FxEffectType::Chorus,
                enabled: true,
                mix: 60,
                param1: 75,
                param2: 45,
                param3: 50,
            }),
            sr,
        );
        let mut l: Vec<f32> = (0..2048)
            .map(|i| (2.0 * PI * 330.0 * (i as f32) / sr).sin() * 0.4)
            .collect();
        let mut r = l.clone();
        chain.process_block(&mut l, &mut r, sr, 120.0);

        let stereo_diff = l[1000..]
            .iter()
            .zip(r[1000..].iter())
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        assert!(
            stereo_diff > 0.02,
            "expected quadrature chorus to widen mono input, diff={stereo_diff}"
        );
    }

    #[test]
    fn phaser_sweeps_and_stays_stable() {
        let sr = 48_000.0;
        let mut chain = TrackFxChain::new();
        chain.set_params(
            &single_slot_params(FxSlot {
                id: "ph".into(),
                effect: FxEffectType::Phaser,
                enabled: true,
                mix: 75,
                param1: 60,
                param2: 70,
                param3: 50,
            }),
            sr,
        );
        let mut l: Vec<f32> = (0..4096)
            .map(|i| (2.0 * PI * 500.0 * (i as f32) / sr).sin() * 0.4)
            .collect();
        let mut r = l.clone();
        let orig = l.clone();
        chain.process_block(&mut l, &mut r, sr, 120.0);

        let peak = l.iter().fold(0.0f32, |a, &x| a.max(x.abs()));
        assert!(peak.is_finite() && peak < 2.0, "phaser must remain stable, peak={peak}");
        let diff = l
            .iter()
            .zip(orig.iter())
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        assert!(diff > 0.05, "expected phaser notch modulation, diff={diff}");
    }

    #[test]
    fn ping_pong_delay_bounces_left_then_right_synced_to_bpm() {
        let sr = 48_000.0;
        let bpm = 120.0; // 1/16 note = 0.25 beats = 0.125s = 6000 samples
        let mut chain = TrackFxChain::new();
        chain.set_params(
            &single_slot_params(FxSlot {
                id: "pp".into(),
                effect: FxEffectType::PingPongDelay,
                enabled: true,
                mix: 80,
                param1: 10, // 1/16 note
                param2: 65,
                param3: 50,
            }),
            sr,
        );

        let mut l = vec![0.0f32; 16_000];
        let mut r = vec![0.0f32; 16_000];
        l[0] = 0.9;
        r[0] = 0.9;
        chain.process_block(&mut l, &mut r, sr, bpm);

        // First echo should appear on Left around sample 6000, while Right is still quiet
        let first_l = l[5950..6050].iter().fold(0.0f32, |a, &x| a.max(x.abs()));
        let first_r = r[5950..6050].iter().fold(0.0f32, |a, &x| a.max(x.abs()));
        assert!(first_l > 0.2, "expected 1st ping-pong echo on Left at 6000, got {first_l}");
        assert!(first_r < 0.05, "expected Right quiet on 1st bounce, got {first_r}");

        // Second echo should bounce to Right around sample 12000
        let second_r = r[11_950..12_050].iter().fold(0.0f32, |a, &x| a.max(x.abs()));
        assert!(second_r > 0.05, "expected 2nd ping-pong echo on Right at 12000, got {second_r}");
    }

    #[test]
    fn pitch_shifter_shifts_frequency_and_stays_bounded() {
        let sr = 48_000.0;
        let mut chain = TrackFxChain::new();
        chain.set_params(
            &single_slot_params(FxSlot {
                id: "ps".into(),
                effect: FxEffectType::PitchShifter,
                enabled: true,
                mix: 100,
                param1: 24, // +12 semitones (1 octave up)
                param2: 50,
                param3: 50,
            }),
            sr,
        );
        let mut l: Vec<f32> = (0..8192)
            .map(|i| (2.0 * PI * 220.0 * (i as f32) / sr).sin() * 0.5)
            .collect();
        let mut r = l.clone();
        chain.process_block(&mut l, &mut r, sr, 120.0);

        // Count zero-crossings in the settled second half: +12 st should ~double crossings vs 220 Hz
        let zc = l[4096..]
            .windows(2)
            .filter(|w| w[0] <= 0.0 && w[1] > 0.0)
            .count();
        // 4096 samples at 48kHz = 0.0853s -> 220Hz = ~19 cycles, 440Hz = ~37 cycles
        assert!(
            (30..=46).contains(&zc),
            "expected ~37 rising zero-crossings for +12st shift of 220Hz, got {zc}"
        );
    }

    #[test]
    fn stereo_widener_widens_mono_and_collapses_to_mono_at_zero() {
        let sr = 48_000.0;
        let mut chain = TrackFxChain::new();
        chain.set_params(
            &single_slot_params(FxSlot {
                id: "sw".into(),
                effect: FxEffectType::StereoWidener,
                enabled: true,
                mix: 100,
                param1: 100, // max width
                param2: 50,
                param3: 50,
            }),
            sr,
        );
        let mut l: Vec<f32> = (0..2048)
            .map(|i| (2.0 * PI * 300.0 * (i as f32) / sr).sin() * 0.5)
            .collect();
        let mut r = l.clone();
        chain.process_block(&mut l, &mut r, sr, 120.0);
        let wide_diff = l[1024..]
            .iter()
            .zip(r[1024..].iter())
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        assert!(wide_diff > 0.05, "expected mono source to widen at 100%, diff={wide_diff}");

        // Width 0% should collapse stereo to mono
        chain.set_params(
            &single_slot_params(FxSlot {
                id: "sw".into(),
                effect: FxEffectType::StereoWidener,
                enabled: true,
                mix: 100,
                param1: 0,
                param2: 50,
                param3: 50,
            }),
            sr,
        );
        let mut l2 = vec![0.6f32; 128];
        let mut r2 = vec![-0.2f32; 128];
        chain.process_block(&mut l2, &mut r2, sr, 120.0);
        for i in 0..128 {
            assert!((l2[i] - r2[i]).abs() < 1e-5, "expected mono collapse at width 0%");
        }
    }

    #[test]
    fn guitar_amp_saturates_and_stays_bounded() {
        let mut chain = TrackFxChain::new();
        chain.set_params(
            &single_slot_params(FxSlot {
                id: "amp".into(),
                effect: FxEffectType::GuitarAmp,
                enabled: true,
                mix: 100,
                param1: 90,
                param2: 70,
                param3: 50,
            }),
            48_000.0,
        );
        let mut l: Vec<f32> = (0..512)
            .map(|i| (2.0 * PI * 220.0 * (i as f32) / 48_000.0).sin() * 0.4)
            .collect();
        let mut r = l.clone();
        let orig = l.clone();
        chain.process_block(&mut l, &mut r, 48_000.0, 120.0);

        let peak = l.iter().fold(0.0f32, |a, &x| a.max(x.abs()));
        let diff = l
            .iter()
            .zip(orig.iter())
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        assert!(diff > 0.1, "expected amp overdrive to shape signal, diff={diff}");
        assert!(peak < 1.2, "expected amp output to stay bounded, peak={peak}");
    }

    #[test]
    fn phaser_stays_finite_at_8khz_and_recovers_from_nan_input() {
        let sr = 8_000.0;
        let mut chain = TrackFxChain::new();
        chain.set_params(
            &single_slot_params(FxSlot {
                id: "ph".into(),
                effect: FxEffectType::Phaser,
                enabled: true,
                mix: 100,
                param1: 100,
                param2: 100,
                param3: 50,
            }),
            sr,
        );

        let mut l: Vec<f32> = (0..4096)
            .map(|i| (2.0 * PI * 300.0 * (i as f32) / sr).sin() * 0.5)
            .collect();
        let mut r = l.clone();
        chain.process_block(&mut l, &mut r, sr, 120.0);
        assert!(l.iter().all(|s| s.is_finite()), "Phaser produced non-finite L at 8 kHz");
        assert!(r.iter().all(|s| s.is_finite()), "Phaser produced non-finite R at 8 kHz");

        // Inject NaN and verify sanitization + recovery on the following block
        let mut bad_l = vec![0.25f32; 64];
        let mut bad_r = vec![0.25f32; 64];
        bad_l[10] = f32::NAN;
        chain.process_block(&mut bad_l, &mut bad_r, sr, 120.0);
        assert!(bad_l.iter().all(|s| s.is_finite()));
        assert!(bad_r.iter().all(|s| s.is_finite()));

        let mut next_l = vec![0.3f32; 64];
        let mut next_r = vec![0.3f32; 64];
        chain.process_block(&mut next_l, &mut next_r, sr, 120.0);
        assert!(next_l.iter().all(|s| s.is_finite()));
        assert!(next_r.iter().all(|s| s.is_finite()));
    }

    #[test]
    fn resonant_filter_attenuates_lpf_hpf_bpf_and_stays_finite() {
        let sr = 48_000.0;

        // Low-pass at low cutoff (~260 Hz) should heavily attenuate a 6 kHz tone
        let mut chain = TrackFxChain::new();
        chain.set_params(
            &single_slot_params(FxSlot {
                id: "flt".into(),
                effect: FxEffectType::Filter,
                enabled: true,
                mix: 100,
                param1: 22, // low cutoff
                param2: 35, // moderate resonance
                param3: 0,  // Low-Pass
            }),
            sr,
        );
        let mut l: Vec<f32> = (0..1024)
            .map(|i| (2.0 * PI * 6000.0 * (i as f32) / sr).sin() * 0.5)
            .collect();
        let mut r = l.clone();
        chain.process_block(&mut l, &mut r, sr, 120.0);
        let settled_peak = l[256..].iter().fold(0.0f32, |a, &x| a.max(x.abs()));
        assert!(
            settled_peak < 0.05,
            "expected LPF to attenuate 6 kHz tone, got peak={settled_peak}"
        );

        // High-pass at high cutoff (~3.5 kHz) should heavily attenuate an 80 Hz tone
        chain.set_params(
            &single_slot_params(FxSlot {
                id: "flt".into(),
                effect: FxEffectType::Filter,
                enabled: true,
                mix: 100,
                param1: 70, // ~3.5 kHz
                param2: 20,
                param3: 50, // High-Pass
            }),
            sr,
        );
        let mut low_l: Vec<f32> = (0..2048)
            .map(|i| (2.0 * PI * 80.0 * (i as f32) / sr).sin() * 0.5)
            .collect();
        let mut low_r = low_l.clone();
        chain.process_block(&mut low_l, &mut low_r, sr, 120.0);
        let low_peak = low_l[512..].iter().fold(0.0f32, |a, &x| a.max(x.abs()));
        assert!(
            low_peak < 0.05,
            "expected HPF to attenuate 80 Hz tone, got peak={low_peak}"
        );

        // Band-pass at extreme resonance & 8 kHz sample rate must remain finite and bounded
        let mut bpf_l: Vec<f32> = (0..1024)
            .map(|i| (2.0 * PI * 800.0 * (i as f32) / 8_000.0).sin() * 0.6)
            .collect();
        let mut bpf_r = bpf_l.clone();
        chain.set_params(
            &single_slot_params(FxSlot {
                id: "flt".into(),
                effect: FxEffectType::Filter,
                enabled: true,
                mix: 100,
                param1: 95,
                param2: 100,
                param3: 100, // Band-Pass
            }),
            8_000.0,
        );
        chain.process_block(&mut bpf_l, &mut bpf_r, 8_000.0, 120.0);
        assert!(bpf_l.iter().all(|s| s.is_finite() && s.abs() <= 2.6));
        assert!(bpf_r.iter().all(|s| s.is_finite() && s.abs() <= 2.6));
    }

    #[test]
    fn saturator_adds_warm_harmonics_sub_punch_and_stays_bounded() {
        let sr = 48_000.0;
        let mut chain = TrackFxChain::new();
        chain.set_params(
            &single_slot_params(FxSlot {
                id: "sat".into(),
                effect: FxEffectType::Saturator,
                enabled: true,
                mix: 100,
                param1: 80, // Warmth / Drive
                param2: 75, // Sub Punch
                param3: 50, // Neutral Air
            }),
            sr,
        );

        let mut l: Vec<f32> = (0..2048)
            .map(|i| (2.0 * PI * 90.0 * (i as f32) / sr).sin() * 0.45)
            .collect();
        let mut r = l.clone();
        let orig = l.clone();
        chain.process_block(&mut l, &mut r, sr, 120.0);

        assert!(l.iter().all(|s| s.is_finite()));
        assert!(r.iter().all(|s| s.is_finite()));
        let peak = l.iter().fold(0.0f32, |a, &x| a.max(x.abs()));
        assert!(peak > 0.25 && peak < 1.3, "unexpected saturator peak={peak}");

        let diff = l[512..]
            .iter()
            .zip(orig[512..].iter())
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        assert!(diff > 0.08, "expected saturator harmonic shaping, diff={diff}");
    }

    #[test]
    fn fx_chain_config_reports_active_reverb_respecting_bypass() {
        let mut params = FxParams {
            slots: Some(vec![FxSlot {
                id: "r1".into(),
                effect: FxEffectType::Reverb,
                enabled: true,
                mix: 40,
                param1: 50,
                param2: 50,
                param3: 50,
            }]),
            ..FxParams::default()
        };
        assert!(params.to_rt_config().has_reverb());
        params.bypassed = true;
        assert!(!params.to_rt_config().has_reverb());
    }

    #[test]
    fn fdn_reverb_produces_decorrelated_stereo_tail_and_stays_bounded() {
        let sr = 48_000.0;
        let mut rev = StereoReverb::new();
        let mut max_diff = 0.0f32;
        let mut tail_energy = 0.0f32;
        for i in 0..16_000 {
            let imp = if i < 64 { 0.8 } else { 0.0 };
            let (wl, wr) = rev.process_wet(imp, imp, sr, 100, 100);
            assert!(wl.is_finite() && wr.is_finite());
            assert!(wl.abs() < 4.0 && wr.abs() < 4.0);
            if i > 2000 {
                max_diff = max_diff.max((wl - wr).abs());
                tail_energy += wl * wl + wr * wr;
            }
        }
        assert!(tail_energy > 0.05, "expected lush FDN tail, got {tail_energy}");
        assert!(max_diff > 0.005, "expected stereo decorrelation, got {max_diff}");
    }

    #[test]
    fn guitar_amp_cabinet_attenuates_harsh_highs_and_sustains_cleanly() {
        let sr = 48_000.0;
        let run_sine = |freq: f32, drive: u8, tone: u8, cab: u8| -> (f32, f32) {
            let mut chain = TrackFxChain::new();
            chain.set_params(
                &single_slot_params(FxSlot {
                    id: "amp".into(),
                    effect: FxEffectType::GuitarAmp,
                    enabled: true,
                    mix: 100,
                    param1: drive,
                    param2: tone,
                    param3: cab,
                }),
                sr,
            );
            let mut l: Vec<f32> = (0..4096)
                .map(|i| (2.0 * PI * freq * (i as f32) / sr).sin() * 0.35)
                .collect();
            let mut r = l.clone();
            chain.process_block(&mut l, &mut r, sr, 120.0);
            let tail = &l[1024..];
            let rms = (tail.iter().map(|&x| x * x).sum::<f32>() / tail.len() as f32).sqrt();
            let peak = l.iter().fold(0.0f32, |a, &x| a.max(x.abs()));
            (rms, peak)
        };

        let (rms_440, _) = run_sine(440.0, 32, 64, 58);
        let (rms_8k, _) = run_sine(8000.0, 32, 64, 58);
        let db_diff = 20.0 * (rms_440 / rms_8k.max(1e-6)).log10();
        assert!(
            db_diff >= 8.0,
            "4x12 cabinet must attenuate 8 kHz fizz by >= 8 dB vs 440 Hz (got {db_diff:.2} dB)"
        );

        let (rms_5k_dark, _) = run_sine(5000.0, 32, 64, 0);
        let (rms_5k_bright, _) = run_sine(5000.0, 32, 64, 100);
        let cab_span_db = 20.0 * (rms_5k_bright / rms_5k_dark.max(1e-6)).log10();
        assert!(
            cab_span_db >= 4.0,
            "param3 Cabinet knob must shape 5 kHz cabinet rolloff by >= 4 dB (got {cab_span_db:.2} dB)"
        );

        let (rms_hg, peak_hg) = run_sine(440.0, 85, 60, 55);
        assert!(rms_hg > 0.10, "high-gain amp must sustain cleanly, rms={rms_hg}");
        assert!(peak_hg <= 1.2, "high-gain peak must stay <= 1.2, peak={peak_hg}");

        // Steep 24 dB/oct 4x12 speaker cabinet must crush harsh 6-8 kHz mosquito fizz on singing lead preset
        let (rms_lead_440, _) = run_sine(440.0, 58, 56, 46);
        let (rms_lead_6k, _) = run_sine(6000.0, 58, 56, 46);
        let (rms_lead_8k, _) = run_sine(8000.0, 58, 56, 46);
        let rolloff_6k = 20.0 * (rms_lead_440 / rms_lead_6k.max(1e-6)).log10();
        let rolloff_8k = 20.0 * (rms_lead_440 / rms_lead_8k.max(1e-6)).log10();
        assert!(
            rolloff_6k >= 14.0,
            "4x12 cabinet must attenuate 6 kHz buzz by >= 14 dB vs 440 Hz, got {rolloff_6k:.2} dB"
        );
        assert!(
            rolloff_8k >= 22.0,
            "4x12 cabinet must attenuate 8 kHz mosquito fizz by >= 22 dB vs 440 Hz, got {rolloff_8k:.2} dB"
        );
    }

    #[test]
    fn guitar_amp_handles_extreme_params_and_recovers_from_nan_input() {
        let sr = 48_000.0;
        let mut chain = TrackFxChain::new();
        chain.set_params(
            &single_slot_params(FxSlot {
                id: "amp".into(),
                effect: FxEffectType::GuitarAmp,
                enabled: true,
                mix: 100,
                param1: 100,
                param2: 100,
                param3: 100,
            }),
            sr,
        );
        let mut l = vec![0.4f32; 2600];
        l[100] = f32::NAN;
        l[101] = f32::INFINITY;
        l[102] = f32::NEG_INFINITY;
        for s in &mut l[200..] {
            *s = 0.0;
        }
        let mut r = l.clone();
        chain.process_block(&mut l, &mut r, sr, 120.0);

        for (idx, (&sl, &sr_s)) in l[120..].iter().zip(r[120..].iter()).enumerate() {
            assert!(sl.is_finite() && sr_s.is_finite(), "non-finite sample at +{idx}");
            assert!(sl.abs() <= 2.0 && sr_s.abs() <= 2.0, "unbounded sample at +{idx}: {sl}/{sr_s}");
        }
        let end_rms = (l[2400..].iter().map(|&x| x * x).sum::<f32>() / 200.0).sqrt();
        assert!(end_rms < 1e-3, "expected clean decay to 0.0 on silence, end_rms={end_rms}");
    }

    #[test]
    fn guitar_amp_cabinet_rolls_off_sub_rumble_and_boosts_warm_midrange() {
        let sr = 48_000.0;
        let run_sine = |freq: f32| -> f32 {
            let mut chain = TrackFxChain::new();
            chain.set_params(
                &single_slot_params(FxSlot {
                    id: "amp".into(),
                    effect: FxEffectType::GuitarAmp,
                    enabled: true,
                    mix: 100,
                    param1: 56, // lead drive
                    param2: 56, // balanced tone
                    param3: 48, // 4x12 cab
                }),
                sr,
            );
            let mut l: Vec<f32> = (0..8192)
                .map(|i| (2.0 * PI * freq * (i as f32) / sr).sin() * 0.25)
                .collect();
            let mut r = l.clone();
            chain.process_block(&mut l, &mut r, sr, 120.0);
            let tail = &l[2048..];
            (tail.iter().map(|&x| x * x).sum::<f32>() / tail.len() as f32).sqrt()
        };

        let rms_40 = run_sine(40.0);
        let rms_320 = run_sine(320.0);
        let rms_1450 = run_sine(1450.0);
        let rms_6500 = run_sine(6500.0);

        let sub_cut_db = 20.0 * (rms_1450 / rms_40.max(1e-6)).log10();
        let mid_bump_db = 20.0 * (rms_1450 / rms_320.max(1e-6)).log10();
        let fizz_cut_db = 20.0 * (rms_1450 / rms_6500.max(1e-6)).log10();

        assert!(
            sub_cut_db >= 10.0,
            "cabinet HPF (~85 Hz) must cut 40 Hz sub-rumble by >= 10 dB vs 1.45 kHz (got {sub_cut_db:.2} dB)"
        );
        assert!(
            mid_bump_db >= 1.8,
            "cabinet speaker curve must provide a warm 1-2 kHz midrange bump over 320 Hz (got {mid_bump_db:.2} dB)"
        );
        assert!(
            fizz_cut_db >= 14.0,
            "cabinet LPF (~5.5 kHz) must cut 6.5 kHz fizz by >= 14 dB vs 1.45 kHz (got {fizz_cut_db:.2} dB)"
        );
    }

    #[test]
    fn concert_hall_bus_produces_lush_2_5_to_3_0s_stereo_decay_and_is_nan_safe() {
        let sr = 48_000.0;
        let mut hall = ConcertHallBus::new();

        // Feed a 20 ms 1 kHz burst into the shared concert hall send bus
        let burst_len = 960usize;
        let total_secs = 4usize;
        let total_frames = (sr as usize) * total_secs;
        let mut l = vec![0.0f32; total_frames];
        let mut r = vec![0.0f32; total_frames];
        for i in 0..burst_len {
            let s = (2.0 * PI * 1000.0 * (i as f32) / sr).sin() * 0.75;
            l[i] = s;
            r[i] = s;
        }
        // Inject NaN at the very start to confirm self-healing
        l[0] = f32::NAN;

        // Process in 64-frame real-time chunks
        for chunk_start in (0..total_frames).step_by(64) {
            let end = (chunk_start + 64).min(total_frames);
            hall.process_block(&mut l[chunk_start..end], &mut r[chunk_start..end], sr);
        }

        assert!(l.iter().all(|s| s.is_finite()));
        assert!(r.iter().all(|s| s.is_finite()));

        let rms_window = |start_s: f32, end_s: f32| -> f32 {
            let a = (start_s * sr) as usize;
            let b = (end_s * sr) as usize;
            let n = (b - a).max(1) as f32;
            (l[a..b].iter().map(|&x| x * x).sum::<f32>() / n).sqrt()
        };

        let early = rms_window(0.05, 0.25);
        let mid_tail = rms_window(1.20, 1.50);
        let late_tail = rms_window(2.50, 2.80);

        assert!(early > 0.02, "hall early tail must be clearly audible, got {early}");
        assert!(
            mid_tail > 1e-3 && mid_tail < early,
            "hall must sustain smoothly at 1.2-1.5s: early={early}, mid={mid_tail}"
        );
        // At ~2.65s for a 2.5-3.0s RT60 hall, decay from early (0.15s, dt=2.5s) should be roughly -40..-68 dB
        let decay_db_2_5s = 20.0 * (late_tail.max(1e-7) / early.max(1e-7)).log10();
        assert!(
            (-68.0..=-36.0).contains(&decay_db_2_5s),
            "expected 2.5-3.0s RT60 concert hall decay (-36..-68 dB at +2.5s), got {decay_db_2_5s:.1} dB"
        );

        let stereo_diff = l[4800..24000]
            .iter()
            .zip(r[4800..24000].iter())
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        assert!(stereo_diff > 0.005, "concert hall return must be decorrelated stereo, diff={stereo_diff}");
    }

    #[test]
    fn guitar_amp_high_gain_sustains_decaying_lead_note_with_rich_harmonics() {
        let sr = 48_000.0;
        let frames = (sr * 1.2) as usize;
        let mut l = vec![0.0f32; frames];
        for (i, s) in l.iter_mut().enumerate() {
            let t = i as f32 / sr;
            // Realistic clean SFZ guitar pluck amplitude: 0.12 peak decaying down to ~0.011 at 1.1s
            let env = 0.12 * (-t * 2.2).exp();
            *s = (2.0 * PI * 330.0 * t).sin() * env;
        }
        let tail_start = (sr * 0.6) as usize;
        let tail_end = (sr * 1.1) as usize;
        let in_tail_rms = (l[tail_start..tail_end].iter().map(|&x| x * x).sum::<f32>()
            / (tail_end - tail_start) as f32)
            .sqrt();

        let mut r = l.clone();
        let mut chain = TrackFxChain::new();
        chain.set_params(
            &single_slot_params(FxSlot {
                id: "amp-lead".into(),
                effect: FxEffectType::GuitarAmp,
                enabled: true,
                mix: 100,
                param1: 68, // high-gain singing lead
                param2: 58,
                param3: 52,
            }),
            sr,
        );
        chain.process_block(&mut l, &mut r, sr, 120.0);

        assert!(l.iter().all(|x| x.is_finite() && x.abs() <= 2.0));
        let early_start = (sr * 0.05) as usize;
        let early_end = (sr * 0.20) as usize;
        let out_early_rms = (l[early_start..early_end].iter().map(|&x| x * x).sum::<f32>()
            / (early_end - early_start) as f32)
            .sqrt();
        let out_tail_rms = (l[tail_start..tail_end].iter().map(|&x| x * x).sum::<f32>()
            / (tail_end - tail_start) as f32)
            .sqrt();
        let sustain_lift = out_tail_rms / in_tail_rms.max(1e-6);
        let sustain_ratio = out_tail_rms / out_early_rms.max(1e-6);
        assert!(
            sustain_lift >= 2.6 && sustain_ratio >= 0.65 && out_tail_rms >= 0.13,
            "high-gain pre-compressed GuitarAmp must sing and hold sustain (lift={sustain_lift:.2}x >= 2.6, tail/early={sustain_ratio:.2} >= 0.65, out_tail={out_tail_rms:.4} >= 0.13)"
        );
    }

    #[test]
    fn compressor_preserves_drum_transient_and_boosts_75hz_low_end() {
        let sr = 48_000.0;
        let run_comp = |param2: u8| -> (f32, f32, f32) {
            let mut chain = TrackFxChain::new();
            chain.set_params(
                &single_slot_params(FxSlot {
                    id: "drum-comp".into(),
                    effect: FxEffectType::Compressor,
                    enabled: true,
                    mix: 100,
                    param1: 72,
                    param2,
                    param3: 50,
                }),
                sr,
            );
            // 0.35s 75 Hz kick impulse (0.95 peak for first 12 ms, then 0.25 sustained body)
            let frames = (sr * 0.35) as usize;
            let mut l = vec![0.0f32; frames];
            for (i, s) in l.iter_mut().enumerate() {
                let t = i as f32 / sr;
                let env = if t < 0.012 { 0.95 } else { 0.25 };
                *s = (2.0 * PI * 75.0 * t).sin() * env;
            }
            let mut r = l.clone();
            chain.process_block(&mut l, &mut r, sr, 120.0);
            assert!(l.iter().all(|x| x.is_finite() && x.abs() <= 2.5));
            let peak_12ms = l[..(sr * 0.014) as usize]
                .iter()
                .map(|x| x.abs())
                .fold(0.0f32, f32::max);
            let body_rms = (l[(sr * 0.08) as usize..(sr * 0.28) as usize]
                .iter()
                .map(|&x| x * x)
                .sum::<f32>()
                / (sr * 0.20))
                .sqrt();
            let total_rms = (l.iter().map(|&x| x * x).sum::<f32>() / frames as f32).sqrt();
            (peak_12ms, body_rms, total_rms)
        };

        let (peak_flat, body_flat, rms_flat) = run_comp(50);
        let (peak_thump, body_thump, rms_thump) = run_comp(75);

        assert!(
            peak_thump > body_thump * 1.4,
            "drum compressor must preserve initial transient punch (peak={peak_thump:.3}, body={body_thump:.3})"
        );
        let low_boost_db = 20.0 * (rms_thump / rms_flat.max(1e-6)).log10();
        assert!(
            (1.5..=6.0).contains(&low_boost_db),
            "compressor param2=75 must add subtle 75 Hz low-end boost (+1.5..+6.0 dB vs param2=50), got {low_boost_db:.2} dB (flat={rms_flat:.4}, thump={rms_thump:.4})"
        );
        let _ = (peak_flat, body_flat);
    }
}
