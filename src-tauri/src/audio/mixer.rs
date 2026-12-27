//! Lock-free real-time per-track bus mixer, equal-power stereo balance panning,
//! mute/solo gating, master volume, and stereo peak metering.

use crate::audio::fx::MAX_FX_BUSES;
use serde::Serialize;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

pub const DEFAULT_MASTER_VOLUME: f32 = 0.88;

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MasterMeterSnapshot {
    pub left: f32,
    pub right: f32,
    pub clipping: bool,
}

/// Stereo balance pan law:
/// - Center (`0.0`) => `(1.0, 1.0)` (unity gain, preserving stereo width & gain staging)
/// - Full Left (`-1.0`) => `(1.0, 0.0)`
/// - Full Right (`+1.0`) => `(0.0, 1.0)`
/// - Smooth square-root constant-power rolloff on the opposite channel.
#[inline]
pub fn pan_gains(pan: f32) -> (f32, f32) {
    let p = if pan.is_finite() {
        pan.clamp(-1.0, 1.0)
    } else {
        0.0
    };
    let left = (1.0 - p).clamp(0.0, 1.0).sqrt();
    let right = (1.0 + p).clamp(0.0, 1.0).sqrt();
    (left, right)
}

/// Lock-free atomic state for a single track bus (`0..MAX_FX_BUSES`).
struct BusMixAtomic {
    volume_bits: AtomicU32,
    pan_bits: AtomicU32,
    muted: AtomicBool,
    solo: AtomicBool,
    sidechain_duck_bits: AtomicU32,
    hall_send_bits: AtomicU32,
}

impl BusMixAtomic {
    fn new() -> Self {
        Self {
            volume_bits: AtomicU32::new(0.85f32.to_bits()),
            pan_bits: AtomicU32::new(0.0f32.to_bits()),
            muted: AtomicBool::new(false),
            solo: AtomicBool::new(false),
            sidechain_duck_bits: AtomicU32::new(0.0f32.to_bits()),
            hall_send_bits: AtomicU32::new(0.0f32.to_bits()),
        }
    }
}

/// Shared lock-free mixer state read directly by the real-time `cpal` callback
/// and written from Tauri IPC commands with zero locks or allocations.
pub struct SharedMixer {
    buses: [BusMixAtomic; MAX_FX_BUSES],
    master_volume_bits: AtomicU32,
    master_peak_l_bits: AtomicU32,
    master_peak_r_bits: AtomicU32,
    master_clip: AtomicBool,
}

impl Default for SharedMixer {
    fn default() -> Self {
        Self::new()
    }
}

impl SharedMixer {
    pub fn new() -> Self {
        Self {
            buses: std::array::from_fn(|_| BusMixAtomic::new()),
            master_volume_bits: AtomicU32::new(DEFAULT_MASTER_VOLUME.to_bits()),
            master_peak_l_bits: AtomicU32::new(0.0f32.to_bits()),
            master_peak_r_bits: AtomicU32::new(0.0f32.to_bits()),
            master_clip: AtomicBool::new(false),
        }
    }

    pub fn set_bus(&self, bus: u8, volume: f32, pan: f32, muted: bool, solo: bool) {
        let idx = (bus as usize) % MAX_FX_BUSES;
        let v = if volume.is_finite() {
            volume.clamp(0.0, 1.25)
        } else {
            0.85
        };
        let p = if pan.is_finite() {
            pan.clamp(-1.0, 1.0)
        } else {
            0.0
        };
        let b = &self.buses[idx];
        b.volume_bits.store(v.to_bits(), Ordering::Relaxed);
        b.pan_bits.store(p.to_bits(), Ordering::Relaxed);
        b.muted.store(muted, Ordering::Relaxed);
        b.solo.store(solo, Ordering::Relaxed);
    }

    pub fn set_bus_sidechain_duck(&self, bus: u8, amount: f32) {
        let idx = (bus as usize) % MAX_FX_BUSES;
        let clean = if amount.is_finite() {
            amount.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.buses[idx]
            .sidechain_duck_bits
            .store(clean.to_bits(), Ordering::Relaxed);
    }

    #[inline]
    pub fn bus_sidechain_duck(&self, bus: usize) -> f32 {
        f32::from_bits(
            self.buses[bus % MAX_FX_BUSES]
                .sidechain_duck_bits
                .load(Ordering::Relaxed),
        )
        .clamp(0.0, 1.0)
    }

    pub fn set_bus_hall_send(&self, bus: u8, amount: f32) {
        let idx = (bus as usize) % MAX_FX_BUSES;
        let clean = if amount.is_finite() {
            amount.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.buses[idx]
            .hall_send_bits
            .store(clean.to_bits(), Ordering::Relaxed);
    }

    #[inline]
    pub fn bus_hall_send(&self, bus: usize) -> f32 {
        f32::from_bits(
            self.buses[bus % MAX_FX_BUSES]
                .hall_send_bits
                .load(Ordering::Relaxed),
        )
        .clamp(0.0, 1.0)
    }

    pub fn set_master_volume(&self, volume: f32) {
        let v = if volume.is_finite() {
            volume.clamp(0.0, 1.25)
        } else {
            DEFAULT_MASTER_VOLUME
        };
        self.master_volume_bits.store(v.to_bits(), Ordering::Relaxed);
    }

    #[inline]
    pub fn master_volume(&self) -> f32 {
        f32::from_bits(self.master_volume_bits.load(Ordering::Relaxed))
    }

    #[inline]
    pub fn any_solo(&self) -> bool {
        for b in &self.buses {
            if b.solo.load(Ordering::Relaxed) {
                return true;
            }
        }
        false
    }

    /// Computes the target `(left_gain, right_gain)` for a bus taking Mute & Solo into account.
    #[inline]
    pub fn bus_target_gains(&self, bus: usize, any_solo: bool) -> (f32, f32) {
        let b = &self.buses[bus % MAX_FX_BUSES];
        let muted = b.muted.load(Ordering::Relaxed);
        let solo = b.solo.load(Ordering::Relaxed);
        if muted || (any_solo && !solo) {
            return (0.0, 0.0);
        }
        let vol = f32::from_bits(b.volume_bits.load(Ordering::Relaxed));
        let pan = f32::from_bits(b.pan_bits.load(Ordering::Relaxed));
        let (pl, pr) = pan_gains(pan);
        (vol * pl, vol * pr)
    }

    /// Called by the real-time audio callback to publish post-fader stereo master peaks.
    #[inline]
    pub fn publish_master_peaks(&self, peak_l: f32, peak_r: f32, clipping: bool) {
        let prev_l = f32::from_bits(self.master_peak_l_bits.load(Ordering::Relaxed));
        let prev_r = f32::from_bits(self.master_peak_r_bits.load(Ordering::Relaxed));
        // Hold max until UI polls it so short transients are always visible.
        self.master_peak_l_bits
            .store(prev_l.max(peak_l).to_bits(), Ordering::Relaxed);
        self.master_peak_r_bits
            .store(prev_r.max(peak_r).to_bits(), Ordering::Relaxed);
        if clipping {
            self.master_clip.store(true, Ordering::Relaxed);
        }
    }

    /// Reads and decays the stereo master meter peak for UI polling.
    pub fn consume_meter_snapshot(&self) -> MasterMeterSnapshot {
        let l = f32::from_bits(
            self.master_peak_l_bits
                .swap(0.0f32.to_bits(), Ordering::Relaxed),
        );
        let r = f32::from_bits(
            self.master_peak_r_bits
                .swap(0.0f32.to_bits(), Ordering::Relaxed),
        );
        let clipping = self.master_clip.swap(false, Ordering::Relaxed);
        MasterMeterSnapshot {
            left: l.clamp(0.0, 1.0),
            right: r.clamp(0.0, 1.0),
            clipping,
        }
    }
}

/// Per-bus click-free gain smoother living exclusively on the audio render thread.
#[derive(Debug, Clone, Copy)]
pub struct BusGainSmoother {
    current_l: f32,
    current_r: f32,
}

impl Default for BusGainSmoother {
    fn default() -> Self {
        Self::new()
    }
}

impl BusGainSmoother {
    pub fn new() -> Self {
        Self {
            current_l: 0.85,
            current_r: 0.85,
        }
    }

    /// Applies smoothed stereo gain & pan in-place over a 64-frame chunk.
    #[inline]
    pub fn apply_chunk(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        target_l: f32,
        target_r: f32,
    ) {
        let frames = left.len().min(right.len());
        if frames == 0 {
            return;
        }
        let inv = 1.0 / (frames as f32);
        let step_l = (target_l - self.current_l) * inv;
        let step_r = (target_r - self.current_r) * inv;
        let mut gl = self.current_l;
        let mut gr = self.current_r;
        for i in 0..frames {
            gl += step_l;
            gr += step_r;
            left[i] *= gl;
            right[i] *= gr;
        }
        self.current_l = target_l;
        self.current_r = target_r;
    }
}

#[inline]
pub fn sidechain_gain_from_env(env: f32, amount: f32) -> f32 {
    if !env.is_finite() || !amount.is_finite() {
        return 1.0;
    }
    1.0 - (env.clamp(0.0, 1.0) * amount.clamp(0.0, 1.0) * 0.45).clamp(0.0, 0.55)
}

/// Zero-allocation 160 Hz low-pass kick envelope follower for subtle drum-to-synth pumping.
#[derive(Debug, Clone, Copy)]
pub struct SidechainEnvelopeFollower {
    lp_state: f32,
    env: f32,
}

impl Default for SidechainEnvelopeFollower {
    fn default() -> Self {
        Self::new()
    }
}

impl SidechainEnvelopeFollower {
    pub fn new() -> Self {
        Self {
            lp_state: 0.0,
            env: 0.0,
        }
    }

    #[inline]
    pub fn process_kick_chunk(&mut self, left: &[f32], right: &[f32], sample_rate: f32) -> f32 {
        let frames = left.len().min(right.len());
        if frames == 0 {
            return self.env;
        }
        let sr = sample_rate.max(8_000.0);
        let lp_coeff = 1.0 - (-2.0 * std::f32::consts::PI * 160.0 / sr).exp();
        let attack = 1.0 - (-1.0 / (0.003 * sr)).exp();
        let release = 1.0 - (-1.0 / (0.140 * sr)).exp();

        for i in 0..frames {
            let mono = 0.5 * (left[i] + right[i]);
            let clean = if mono.is_finite() { mono } else { 0.0 };
            self.lp_state += lp_coeff * (clean - self.lp_state);
            let mag = (self.lp_state.abs() * 2.2).clamp(0.0, 1.0);
            let coeff = if mag > self.env { attack } else { release };
            self.env += coeff * (mag - self.env);
        }
        self.env.clamp(0.0, 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pan_law_center_left_right() {
        let (cl, cr) = pan_gains(0.0);
        assert!((cl - 1.0).abs() < 1e-5);
        assert!((cr - 1.0).abs() < 1e-5);

        let (ll, lr) = pan_gains(-1.0);
        assert!((ll - 1.0).abs() < 1e-5);
        assert!(lr.abs() < 1e-5);

        let (rl, rr) = pan_gains(1.0);
        assert!(rl.abs() < 1e-5);
        assert!((rr - 1.0).abs() < 1e-5);
    }

    #[test]
    fn shared_mixer_enforces_mute_and_solo() {
        let mixer = SharedMixer::new();
        mixer.set_bus(0, 1.0, 0.0, false, false);
        mixer.set_bus(1, 0.8, 1.0, false, false);
        assert!(!mixer.any_solo());

        let (l0, r0) = mixer.bus_target_gains(0, false);
        assert!((l0 - 1.0).abs() < 1e-5 && (r0 - 1.0).abs() < 1e-5);

        // Hard right on bus 1
        let (l1, r1) = mixer.bus_target_gains(1, false);
        assert!(l1.abs() < 1e-5 && (r1 - 0.8).abs() < 1e-5);

        // Solo bus 1 => bus 0 is silenced
        mixer.set_bus(1, 0.8, 1.0, false, true);
        let any_solo = mixer.any_solo();
        assert!(any_solo);
        assert_eq!(mixer.bus_target_gains(0, any_solo), (0.0, 0.0));
        assert!(mixer.bus_target_gains(1, any_solo).1 > 0.7);

        // Mute overrides solo
        mixer.set_bus(1, 0.8, 1.0, true, true);
        assert_eq!(mixer.bus_target_gains(1, any_solo), (0.0, 0.0));
    }

    #[test]
    fn master_meter_holds_peaks_until_consumed() {
        let mixer = SharedMixer::new();
        mixer.publish_master_peaks(0.65, 0.40, false);
        mixer.publish_master_peaks(0.20, 0.92, true);
        let snap = mixer.consume_meter_snapshot();
        assert!((snap.left - 0.65).abs() < 1e-5);
        assert!((snap.right - 0.92).abs() < 1e-5);
        assert!(snap.clipping);

        let cleared = mixer.consume_meter_snapshot();
        assert_eq!(cleared.left, 0.0);
        assert_eq!(cleared.right, 0.0);
        assert!(!cleared.clipping);
    }

    #[test]
    fn sidechain_follower_ducks_on_low_kick_and_stays_finite() {
        let mut follower = SidechainEnvelopeFollower::new();
        let sr = 48_000.0f32;
        let mut kick_l = vec![0.0f32; 64];
        let mut kick_r = vec![0.0f32; 64];
        let mut min_gain = 1.0f32;
        for block in 0..40 {
            for i in 0..64 {
                let t = (block * 64 + i) as f32 / sr;
                let s = (2.0 * std::f32::consts::PI * 60.0 * t).sin() * 0.9;
                kick_l[i] = s;
                kick_r[i] = s;
            }
            let env = follower.process_kick_chunk(&kick_l, &kick_r, sr);
            assert!(env.is_finite());
            let gain = sidechain_gain_from_env(env, 0.75);
            min_gain = min_gain.min(gain);
        }
        assert!((0.55..=0.88).contains(&min_gain), "min_gain={min_gain}");

        kick_l.fill(0.0);
        kick_r.fill(0.0);
        let mut released_gain = 0.0f32;
        for _ in 0..300 {
            let env = follower.process_kick_chunk(&kick_l, &kick_r, sr);
            released_gain = sidechain_gain_from_env(env, 0.75);
        }
        assert!(released_gain > 0.98, "released_gain={released_gain}");
    }

    #[test]
    fn shared_mixer_stores_and_clamps_hall_send() {
        let mixer = SharedMixer::new();
        assert_eq!(mixer.bus_hall_send(2), 0.0);
        mixer.set_bus_hall_send(2, 0.32);
        assert!((mixer.bus_hall_send(2) - 0.32).abs() < 1e-5);
        mixer.set_bus_hall_send(2, 1.8);
        assert!((mixer.bus_hall_send(2) - 1.0).abs() < 1e-5);
        mixer.set_bus_hall_send(2, f32::NAN);
        assert_eq!(mixer.bus_hall_send(2), 0.0);
    }
}
