//! Lock-free per-bus Volume & Filter Cutoff automation curves.
//!
//! Designed for 100% pure-Rust real-time audio safety:
//! - Zero heap allocations, zero locks, zero heap drops inside `process_block`.
//! - Replaced `Arc<Vec<AutomationPoint>>` slices are returned to the caller for
//!   off-thread disposal via `AudioGarbage::Automation`.
//! - One-pole per-sample parameter smoothing prevents zipper noise.
//! - Filter Cutoff at 100% (`>= 0.999`, 20 kHz) bypasses the `Biquad` bit-for-bit.

use crate::audio::biquad::{flush_denormal, Biquad};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

pub const AUTOMATION_VOLUME_MIN: f32 = 0.0;
pub const AUTOMATION_VOLUME_MAX: f32 = 1.25;
pub const AUTOMATION_VOLUME_DEFAULT: f32 = 1.0;

pub const AUTOMATION_FILTER_MIN_HZ: f32 = 120.0;
pub const AUTOMATION_FILTER_MAX_HZ: f32 = 20_000.0;
pub const AUTOMATION_FILTER_DEFAULT: f32 = 1.0;
pub const AUTOMATION_FILTER_BYPASS_THRESHOLD: f32 = 0.999;

const VOLUME_SMOOTH_TAU_SECS: f32 = 0.008;
const FILTER_SMOOTH_TAU_SECS: f32 = 0.012;
const SAME_BEAT_EPSILON: f64 = 1e-4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AutomationTarget {
    Volume,
    FilterCutoff,
}

impl AutomationTarget {
    #[inline]
    pub fn default_value(self) -> f32 {
        match self {
            AutomationTarget::Volume => AUTOMATION_VOLUME_DEFAULT,
            AutomationTarget::FilterCutoff => AUTOMATION_FILTER_DEFAULT,
        }
    }

    #[inline]
    pub fn clamp_value(self, value: f32) -> f32 {
        let v = if value.is_finite() {
            value
        } else {
            self.default_value()
        };
        match self {
            AutomationTarget::Volume => v.clamp(AUTOMATION_VOLUME_MIN, AUTOMATION_VOLUME_MAX),
            AutomationTarget::FilterCutoff => v.clamp(0.0, 1.0),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutomationPoint {
    pub beat: f64,
    pub value: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutomationLane {
    pub target: AutomationTarget,
    #[serde(default)]
    pub points: Vec<AutomationPoint>,
}

#[derive(Debug, Clone)]
pub struct BusAutomationUpdate {
    pub bus: u8,
    pub target: AutomationTarget,
    pub points: Arc<Vec<AutomationPoint>>,
}

/// Logarithmically maps normalized filter cutoff `[0.0, 1.0]` to `[120 Hz, 20,000 Hz]`.
#[inline]
pub fn filter_norm_to_hz(norm: f32) -> f32 {
    let n = if norm.is_finite() {
        norm.clamp(0.0, 1.0)
    } else {
        AUTOMATION_FILTER_DEFAULT
    };
    let ratio = AUTOMATION_FILTER_MAX_HZ / AUTOMATION_FILTER_MIN_HZ;
    AUTOMATION_FILTER_MIN_HZ * ratio.powf(n)
}

/// Drops non-finite points, clamps beats/values, sorts ascending by beat, and
/// deduplicates points within `1e-4` beats (preserving the latest value).
pub fn sanitize_automation_points(
    target: AutomationTarget,
    points: Vec<AutomationPoint>,
) -> Vec<AutomationPoint> {
    let mut cleaned: Vec<(usize, AutomationPoint)> = points
        .into_iter()
        .enumerate()
        .filter(|(_, p)| p.beat.is_finite() && p.value.is_finite())
        .map(|(order, p)| {
            (
                order,
                AutomationPoint {
                    beat: p.beat.max(0.0),
                    value: target.clamp_value(p.value),
                },
            )
        })
        .collect();

    cleaned.sort_by(|a, b| a.1.beat.total_cmp(&b.1.beat).then_with(|| a.0.cmp(&b.0)));

    let mut out: Vec<AutomationPoint> = Vec::with_capacity(cleaned.len());
    for (_, pt) in cleaned {
        if let Some(last) = out.last_mut() {
            if (pt.beat - last.beat).abs() <= SAME_BEAT_EPSILON {
                *last = pt;
                continue;
            }
        }
        out.push(pt);
    }
    out
}

/// O(log N) piecewise-linear automation evaluator with flat edge hold.
#[inline]
pub fn evaluate_automation_points(
    points: &[AutomationPoint],
    beat: f64,
    default_value: f32,
) -> f32 {
    let len = points.len();
    if len == 0 || !beat.is_finite() {
        return default_value;
    }
    if beat <= points[0].beat {
        return points[0].value;
    }
    if beat >= points[len - 1].beat {
        return points[len - 1].value;
    }

    let idx = points.partition_point(|p| p.beat <= beat);
    if idx == 0 {
        return points[0].value;
    }
    if idx >= len {
        return points[len - 1].value;
    }

    let prev = points[idx - 1];
    let next = points[idx];
    let span = next.beat - prev.beat;
    if span <= 1e-9 {
        return next.value;
    }
    let t = ((beat - prev.beat) / span).clamp(0.0, 1.0) as f32;
    prev.value + (next.value - prev.value) * t
}

pub struct BusAutomationProcessor {
    volume_points: Option<Arc<Vec<AutomationPoint>>>,
    filter_points: Option<Arc<Vec<AutomationPoint>>>,
    smooth_vol: f32,
    smooth_cutoff_norm: f32,
    filter_l: Biquad,
    filter_r: Biquad,
    filter_engaged: bool,
    last_filter_hz: f32,
}

impl Default for BusAutomationProcessor {
    fn default() -> Self {
        Self::new()
    }
}

impl BusAutomationProcessor {
    pub fn new() -> Self {
        Self {
            volume_points: None,
            filter_points: None,
            smooth_vol: AUTOMATION_VOLUME_DEFAULT,
            smooth_cutoff_norm: AUTOMATION_FILTER_DEFAULT,
            filter_l: Biquad::identity(),
            filter_r: Biquad::identity(),
            filter_engaged: false,
            last_filter_hz: AUTOMATION_FILTER_MAX_HZ,
        }
    }

    /// Replaces one target lane lock-free and returns any previous `Arc` for off-thread drop.
    pub fn set_lane(
        &mut self,
        target: AutomationTarget,
        points: Arc<Vec<AutomationPoint>>,
    ) -> Option<Arc<Vec<AutomationPoint>>> {
        let next = if points.is_empty() {
            None
        } else {
            Some(points)
        };
        match target {
            AutomationTarget::Volume => std::mem::replace(&mut self.volume_points, next),
            AutomationTarget::FilterCutoff => std::mem::replace(&mut self.filter_points, next),
        }
    }

    #[inline]
    pub fn has_active_lanes(&self) -> bool {
        self.volume_points.is_some()
            || self.filter_points.is_some()
            || (self.smooth_vol - AUTOMATION_VOLUME_DEFAULT).abs() > 1e-4
            || self.filter_engaged
            || self.smooth_cutoff_norm < 0.9985
    }

    pub fn reset_smoothers(&mut self) {
        self.smooth_vol = AUTOMATION_VOLUME_DEFAULT;
        self.smooth_cutoff_norm = AUTOMATION_FILTER_DEFAULT;
        self.filter_l.reset();
        self.filter_r.reset();
        self.filter_engaged = false;
        self.last_filter_hz = AUTOMATION_FILTER_MAX_HZ;
    }

    /// Applies Volume and Filter Cutoff automation to stereo bus buffers in place.
    ///
    /// When `playing == false`, targets relax smoothly to bypass `(1.0, 1.0)` so
    /// live keyboard/pad auditioning is never silenced by a beat-0 fade-in curve.
    #[allow(clippy::too_many_arguments)]
    pub fn process_block(
        &mut self,
        playing: bool,
        chunk_start_beat: f64,
        step_beat: f64,
        loop_bounds: Option<(f64, f64)>,
        sample_rate: f32,
        left: &mut [f32],
        right: &mut [f32],
    ) {
        if !self.has_active_lanes() {
            return;
        }

        let len = left.len().min(right.len());
        if len == 0 {
            return;
        }

        let sr = sample_rate.max(8_000.0);
        let vol_alpha = 1.0 - (-1.0 / (VOLUME_SMOOTH_TAU_SECS * sr)).exp();
        let cut_alpha = 1.0 - (-1.0 / (FILTER_SMOOTH_TAU_SECS * sr)).exp();
        let max_safe_hz = sr * 0.45;

        let vol_slice = self.volume_points.as_deref().map(Vec::as_slice);
        let filter_slice = self.filter_points.as_deref().map(Vec::as_slice);

        for i in 0..len {
            let mut beat = chunk_start_beat + i as f64 * step_beat;
            if let Some((ls, le)) = loop_bounds {
                let span = le - ls;
                if span > 1e-6 && beat >= le {
                    beat = ls + (beat - ls).rem_euclid(span);
                }
            }

            let target_vol = if playing {
                if let Some(pts) = vol_slice {
                    evaluate_automation_points(pts, beat, AUTOMATION_VOLUME_DEFAULT)
                        .clamp(AUTOMATION_VOLUME_MIN, AUTOMATION_VOLUME_MAX)
                } else {
                    AUTOMATION_VOLUME_DEFAULT
                }
            } else {
                AUTOMATION_VOLUME_DEFAULT
            };

            self.smooth_vol = flush_denormal(
                self.smooth_vol + (target_vol - self.smooth_vol) * vol_alpha,
            )
            .clamp(AUTOMATION_VOLUME_MIN, AUTOMATION_VOLUME_MAX);

            if (self.smooth_vol - AUTOMATION_VOLUME_DEFAULT).abs() > 1e-6 {
                left[i] = flush_denormal(left[i] * self.smooth_vol);
                right[i] = flush_denormal(right[i] * self.smooth_vol);
            }

            let target_cut = if playing {
                if let Some(pts) = filter_slice {
                    evaluate_automation_points(pts, beat, AUTOMATION_FILTER_DEFAULT)
                        .clamp(0.0, 1.0)
                } else {
                    AUTOMATION_FILTER_DEFAULT
                }
            } else {
                AUTOMATION_FILTER_DEFAULT
            };

            self.smooth_cutoff_norm = flush_denormal(
                self.smooth_cutoff_norm + (target_cut - self.smooth_cutoff_norm) * cut_alpha,
            )
            .clamp(0.0, 1.0);

            if target_cut >= AUTOMATION_FILTER_BYPASS_THRESHOLD && self.smooth_cutoff_norm >= 0.9985
            {
                if self.filter_engaged {
                    self.filter_l.reset();
                    self.filter_r.reset();
                    self.filter_engaged = false;
                    self.last_filter_hz = AUTOMATION_FILTER_MAX_HZ;
                }
            } else {
                let hz = filter_norm_to_hz(self.smooth_cutoff_norm).min(max_safe_hz);
                if !self.filter_engaged {
                    self.filter_l.reset();
                    self.filter_r.reset();
                    self.filter_l.set_butterworth_lowpass(sr, hz);
                    self.filter_r.set_butterworth_lowpass(sr, hz);
                    self.last_filter_hz = hz;
                    self.filter_engaged = true;
                } else if (i & 7) == 0
                    && (hz - self.last_filter_hz).abs() > (self.last_filter_hz * 0.005).max(1.0)
                {
                    self.filter_l.set_butterworth_lowpass(sr, hz);
                    self.filter_r.set_butterworth_lowpass(sr, hz);
                    self.last_filter_hz = hz;
                }
                left[i] = self.filter_l.process(left[i]);
                right[i] = self.filter_r.process(right[i]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::PI;

    #[test]
    fn evaluate_interpolates_holds_edges_and_defaults_on_empty() {
        assert_eq!(evaluate_automation_points(&[], 4.0, 1.0), 1.0);

        let sanitized = sanitize_automation_points(
            AutomationTarget::Volume,
            vec![
                AutomationPoint {
                    beat: 4.0,
                    value: 1.5, // clamped to 1.25
                },
                AutomationPoint {
                    beat: f64::NAN,
                    value: 0.5,
                },
                AutomationPoint {
                    beat: 0.0,
                    value: -0.2, // clamped to 0.0
                },
                AutomationPoint {
                    beat: 2.0,
                    value: 0.5,
                },
            ],
        );
        assert_eq!(sanitized.len(), 3);
        assert!((sanitized[0].beat - 0.0).abs() < 1e-9);
        assert!((sanitized[0].value - 0.0).abs() < 1e-6);
        assert!((sanitized[2].value - 1.25).abs() < 1e-6);

        assert!((evaluate_automation_points(&sanitized, -1.0, 1.0) - 0.0).abs() < 1e-6);
        assert!((evaluate_automation_points(&sanitized, 1.0, 1.0) - 0.25).abs() < 1e-6);
        assert!((evaluate_automation_points(&sanitized, 3.0, 1.0) - 0.875).abs() < 1e-6);
        assert!((evaluate_automation_points(&sanitized, 8.0, 1.0) - 1.25).abs() < 1e-6);
    }

    #[test]
    fn filter_bypass_is_bit_exact_at_100_percent_and_attenuates_highs_at_120hz() {
        let sr = 48_000.0f32;
        let n = 2048;
        let mut src_l = vec![0.0f32; n];
        let mut src_r = vec![0.0f32; n];
        for i in 0..n {
            let s = (2.0 * PI * 6_000.0 * i as f32 / sr).sin() * 0.5;
            src_l[i] = s;
            src_r[i] = -s;
        }

        // 100% open (20 kHz) must be bit-exact passthrough
        let mut proc_bypass = BusAutomationProcessor::new();
        proc_bypass.set_lane(
            AutomationTarget::FilterCutoff,
            Arc::new(vec![AutomationPoint {
                beat: 0.0,
                value: 1.0,
            }]),
        );
        let mut bypass_l = src_l.clone();
        let mut bypass_r = src_r.clone();
        proc_bypass.process_block(
            true,
            0.0,
            2.0 / sr as f64,
            None,
            sr,
            &mut bypass_l,
            &mut bypass_r,
        );
        assert_eq!(bypass_l, src_l, "20 kHz filter lane must be bit-exact bypass");
        assert_eq!(bypass_r, src_r, "20 kHz filter lane must be bit-exact bypass");

        // 0% (120 Hz) must heavily attenuate 6 kHz (> 20 dB) with finite outputs
        assert!((filter_norm_to_hz(0.0) - 120.0).abs() < 0.01);
        assert!((filter_norm_to_hz(1.0) - 20_000.0).abs() < 0.5);

        let mut proc_lpf = BusAutomationProcessor::new();
        proc_lpf.set_lane(
            AutomationTarget::FilterCutoff,
            Arc::new(vec![AutomationPoint {
                beat: 0.0,
                value: 0.0,
            }]),
        );
        let mut lpf_l = src_l.clone();
        let mut lpf_r = src_r.clone();
        // Run two blocks so one-pole smoother settles to 120 Hz
        proc_lpf.process_block(true, 0.0, 2.0 / sr as f64, None, sr, &mut lpf_l, &mut lpf_r);
        let mut settled_l = src_l.clone();
        let mut settled_r = src_r.clone();
        proc_lpf.process_block(
            true,
            0.1,
            2.0 / sr as f64,
            None,
            sr,
            &mut settled_l,
            &mut settled_r,
        );
        assert!(settled_l.iter().all(|s| s.is_finite()));
        assert!(settled_r.iter().all(|s| s.is_finite()));
        let rms_in = (src_l.iter().map(|s| s * s).sum::<f32>() / n as f32).sqrt();
        let rms_out = (settled_l.iter().map(|s| s * s).sum::<f32>() / n as f32).sqrt();
        assert!(
            rms_out < rms_in * 0.1,
            "120 Hz LPF should attenuate 6 kHz by >20 dB (in={rms_in:.4}, out={rms_out:.4})"
        );
    }

    #[test]
    fn volume_smoothing_prevents_step_discontinuity_and_paused_relaxes_to_unity() {
        let sr = 48_000.0f32;
        let mut proc = BusAutomationProcessor::new();
        proc.set_lane(
            AutomationTarget::Volume,
            Arc::new(vec![
                AutomationPoint {
                    beat: 0.0,
                    value: 0.0,
                },
                AutomationPoint {
                    beat: 1.0,
                    value: 0.0,
                },
                AutomationPoint {
                    beat: 1.0001,
                    value: 1.25,
                },
            ]),
        );

        // Settle at 0.0 while playing near beat 0.5
        let mut settle_l = vec![1.0f32; 2048];
        let mut settle_r = vec![1.0f32; 2048];
        proc.process_block(
            true,
            0.5,
            2.0 / sr as f64,
            None,
            sr,
            &mut settle_l,
            &mut settle_r,
        );
        assert!(
            settle_l[2047] < 0.05,
            "volume automation should settle near 0.0 at beat 0.5, got {}",
            settle_l[2047]
        );

        // Jump past the step to beat 1.5 -> per-sample step must be smoothed (no jump > 0.15)
        let mut step_l = vec![1.0f32; 2048];
        let mut step_r = vec![1.0f32; 2048];
        proc.process_block(
            true,
            1.5,
            2.0 / sr as f64,
            None,
            sr,
            &mut step_l,
            &mut step_r,
        );
        let max_delta = step_l
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0f32, f32::max);
        assert!(
            max_delta < 0.15,
            "one-pole smoother should prevent zipper step (max_delta={max_delta})"
        );
        assert!(
            step_l[2047] > 1.20,
            "volume automation should converge toward 1.25, got {}",
            step_l[2047]
        );

        // Now pause at beat 0.0 (where automation point is 0.0): paused must relax to unity (~1.0)
        let mut play_zero_l = vec![1.0f32; 2048];
        let mut play_zero_r = vec![1.0f32; 2048];
        proc.process_block(
            true,
            0.0,
            2.0 / sr as f64,
            None,
            sr,
            &mut play_zero_l,
            &mut play_zero_r,
        );
        assert!(play_zero_l[2047] < 0.05);

        let mut paused_l = vec![1.0f32; 4096];
        let mut paused_r = vec![1.0f32; 4096];
        proc.process_block(
            false,
            0.0,
            2.0 / sr as f64,
            None,
            sr,
            &mut paused_l,
            &mut paused_r,
        );
        assert!(
            (paused_l[4095] - 1.0).abs() < 0.02,
            "paused transport should relax automation back to unity gain (~1.0), got {}",
            paused_l[4095]
        );
    }

    #[test]
    fn loop_wrap_evaluates_wrapped_beat_without_nan() {
        let sr = 48_000.0f32;
        let mut proc = BusAutomationProcessor::new();
        proc.set_lane(
            AutomationTarget::Volume,
            Arc::new(vec![
                AutomationPoint {
                    beat: 0.0,
                    value: 0.2,
                },
                AutomationPoint {
                    beat: 4.0,
                    value: 1.0,
                },
            ]),
        );
        proc.set_lane(
            AutomationTarget::FilterCutoff,
            Arc::new(vec![
                AutomationPoint {
                    beat: 0.0,
                    value: 0.1,
                },
                AutomationPoint {
                    beat: 4.0,
                    value: 0.9,
                },
            ]),
        );

        let mut left = vec![0.5f32; 64];
        let mut right = vec![-0.5f32; 64];
        // Straddle loop_end = 4.0 wrapping back to 0.0
        proc.process_block(
            true,
            3.999,
            0.0001,
            Some((0.0, 4.0)),
            sr,
            &mut left,
            &mut right,
        );
        assert!(left.iter().all(|s| s.is_finite()));
        assert!(right.iter().all(|s| s.is_finite()));
        assert!(
            left[63] < 0.49,
            "loop wrap toward beat 0.0 should start pulling gain below 0.5, got {}",
            left[63]
        );
    }
}
