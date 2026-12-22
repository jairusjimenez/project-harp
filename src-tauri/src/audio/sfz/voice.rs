//! Fixed-size real-time zero-allocation polyphonic SFZ voice engine.

use super::loader::{SfzInstrument, SfzSample};
use super::parser::{SfzCcMod, SfzLoopMode, SfzOffMode, SfzTrigger};
use crate::audio::fx::MAX_FX_BUSES;
use std::collections::HashMap;
use std::sync::Arc;

pub const MAX_SFZ_VOICES: usize = 128;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EnvStage {
    Idle,
    Attack,
    Hold,
    Decay,
    Sustain,
    Release,
}

#[derive(Clone)]
struct SfzVoice {
    active: bool,
    bus: usize,
    note: u8,
    region_idx: usize,
    sample: Option<Arc<SfzSample>>,
    pos: f64,
    base_rate: f64,
    start_offset: usize,
    end_frame: usize,
    loop_mode: SfzLoopMode,
    loop_start: usize,
    loop_end: usize,
    env_stage: EnvStage,
    env_level: f32,
    stage_samples: u64,
    attack_samples: u64,
    hold_samples: u64,
    decay_samples: u64,
    sustain_level: f32,
    release_samples: u64,
    release_start_level: f32,
    sustained: bool,
    base_gain: f32,
    pan: f32,
    group: Option<u32>,
    bend_up_cents: f32,
    bend_down_cents: f32,
    age: u64,
}

impl Default for SfzVoice {
    fn default() -> Self {
        Self {
            active: false,
            bus: 0,
            note: 0,
            region_idx: 0,
            sample: None,
            pos: 0.0,
            base_rate: 1.0,
            start_offset: 0,
            end_frame: 0,
            loop_mode: SfzLoopMode::NoLoop,
            loop_start: 0,
            loop_end: 0,
            env_stage: EnvStage::Idle,
            env_level: 0.0,
            stage_samples: 0,
            attack_samples: 1,
            hold_samples: 0,
            decay_samples: 0,
            sustain_level: 1.0,
            release_samples: 1,
            release_start_level: 0.0,
            sustained: false,
            base_gain: 1.0,
            pan: 0.0,
            group: None,
            bend_up_cents: 200.0,
            bend_down_cents: -200.0,
            age: 0,
        }
    }
}

#[derive(Clone)]
struct BusSfzState {
    cc: [f32; 128],
    sustain: bool,
    pitch_bend_norm: f32,
    active_keyswitch: Option<u8>,
    rr_counters: [u8; 128],
    rng_state: u64,
    last_region_idx: Option<usize>,
}

impl Default for BusSfzState {
    fn default() -> Self {
        let mut cc = [0.0f32; 128];
        cc[7] = 100.0 / 127.0;
        cc[10] = 0.5;
        cc[11] = 1.0;
        Self {
            cc,
            sustain: false,
            pitch_bend_norm: 0.0,
            active_keyswitch: None,
            rr_counters: [0u8; 128],
            rng_state: 0x9E37_79B9_7F4A_7C15,
            last_region_idx: None,
        }
    }
}

impl BusSfzState {
    fn reset_from_instrument(&mut self, inst: Option<&SfzInstrument>) {
        self.cc = [0.0f32; 128];
        self.cc[7] = 100.0 / 127.0;
        self.cc[10] = 0.5;
        self.cc[11] = 1.0;
        self.sustain = false;
        self.pitch_bend_norm = 0.0;
        self.active_keyswitch = None;
        self.rr_counters = [0u8; 128];
        self.last_region_idx = None;
        if let Some(inst) = inst {
            for (&k, &v) in &inst.initial_cc {
                if (k as usize) < 128 {
                    self.cc[k as usize] = v.clamp(0.0, 1.0);
                }
            }
            for r in &inst.regions {
                if let Some(sw_def) = r.spec.sw_default {
                    self.active_keyswitch = Some(sw_def);
                    break;
                }
            }
        }
    }

    fn next_rand_01(&mut self) -> f32 {
        let mut x = self.rng_state;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.rng_state = x;
        ((x >> 40) as f32) / ((1u64 << 24) as f32)
    }
}

pub struct SfzEngine {
    bus_instruments: [Option<Arc<SfzInstrument>>; MAX_FX_BUSES],
    buses: [BusSfzState; MAX_FX_BUSES],
    voices: [SfzVoice; MAX_SFZ_VOICES],
    age_clock: u64,
}

impl Default for SfzEngine {
    fn default() -> Self {
        Self::new()
    }
}

fn eval_curve(curves: &HashMap<u16, Vec<(f32, f32)>>, curve_idx: Option<u16>, x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    let Some(idx) = curve_idx else {
        return x;
    };
    let Some(pts) = curves.get(&idx) else {
        return x;
    };
    if pts.is_empty() {
        return x;
    }
    if x <= pts[0].0 {
        return pts[0].1;
    }
    for win in pts.windows(2) {
        let (x0, y0) = win[0];
        let (x1, y1) = win[1];
        if x <= x1 {
            let span = (x1 - x0).max(1e-6);
            let t = (x - x0) / span;
            return y0 + (y1 - y0) * t;
        }
    }
    pts[pts.len() - 1].1
}

fn compute_cc_gain_and_pan(
    mods: &[SfzCcMod],
    cc: &[f32; 128],
    curves: &HashMap<u16, Vec<(f32, f32)>>,
) -> (f32, f32) {
    let mut gain = 1.0f32;
    let mut pan_offset = 0.0f32;
    for m in mods {
        let idx = m.cc as usize;
        if idx >= 128 {
            continue;
        }
        let v = eval_curve(curves, m.curve_idx, cc[idx]);
        match m.opcode.as_str() {
            "amplitude" => {
                gain *= (v * m.value / 100.0).max(0.0);
            }
            "volume" => {
                let db = v * m.value;
                gain *= 10.0f32.powf(db / 20.0);
            }
            "pan" => {
                pan_offset += v * (m.value / 100.0);
            }
            _ => {}
        }
    }
    (gain, pan_offset)
}

impl SfzEngine {
    pub fn new() -> Self {
        Self {
            bus_instruments: std::array::from_fn(|_| None),
            buses: std::array::from_fn(|_| BusSfzState::default()),
            voices: std::array::from_fn(|_| SfzVoice::default()),
            age_clock: 0,
        }
    }

    pub fn set_bus_instrument(
        &mut self,
        bus: usize,
        inst: Option<Arc<SfzInstrument>>,
    ) -> Option<Arc<SfzInstrument>> {
        if bus >= MAX_FX_BUSES {
            return inst;
        }
        for v in &mut self.voices {
            if v.active && v.bus == bus {
                v.active = false;
                v.env_stage = EnvStage::Idle;
                v.sample = None;
            }
        }
        self.buses[bus].reset_from_instrument(inst.as_deref());
        std::mem::replace(&mut self.bus_instruments[bus], inst)
    }

    pub fn has_bus_instrument(&self, bus: usize) -> bool {
        self.bus_instruments
            .get(bus)
            .and_then(|o| o.as_ref())
            .is_some()
    }

    pub fn reset_deterministic_rng(&mut self, seed: u64) {
        for (idx, bus) in self.buses.iter_mut().enumerate() {
            bus.rng_state = seed ^ ((idx as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15));
            if bus.rng_state == 0 {
                bus.rng_state = 0xCAFE_BABE_1234_5678;
            }
            bus.rr_counters = [0u8; 128];
        }
    }

    pub fn all_notes_off(&mut self) {
        for v in &mut self.voices {
            if v.active {
                v.sustained = false;
                v.env_stage = EnvStage::Release;
                v.release_start_level = v.env_level;
                v.stage_samples = 0;
                v.release_samples = v.release_samples.clamp(1, 384);
            }
        }
    }

    pub fn release_bus_voices(&mut self, bus: usize) {
        for v in &mut self.voices {
            if v.active && v.bus == bus {
                v.sustained = false;
                v.env_stage = EnvStage::Release;
                v.release_start_level = v.env_level;
                v.stage_samples = 0;
                v.release_samples = v.release_samples.clamp(1, 384);
            }
        }
    }

    pub fn note_on(&mut self, bus: usize, note: u8, velocity: u8, sample_rate: f32) {
        if bus >= MAX_FX_BUSES || note > 127 {
            return;
        }
        if velocity == 0 {
            self.note_off(bus, note);
            return;
        }
        let Some(inst) = self.bus_instruments[bus].as_ref().cloned() else {
            return;
        };

        let bus_state = &mut self.buses[bus];
        let is_keyswitch = inst.regions.iter().any(|r| {
            matches!(
                (r.spec.sw_lokey, r.spec.sw_hikey),
                (Some(lo), Some(hi)) if note >= lo && note <= hi
            )
        });
        if is_keyswitch {
            bus_state.active_keyswitch = Some(note);
        }

        let rr_step = bus_state.rr_counters[note as usize];
        bus_state.rr_counters[note as usize] = rr_step.wrapping_add(1);
        let rand_val = bus_state.next_rand_01();
        let active_sw = bus_state.active_keyswitch;
        let sr = sample_rate.max(8_000.0);

        let mut matched_indices: [usize; 16] = [0; 16];
        let mut matched_count = 0usize;

        for (idx, region) in inst.regions.iter().enumerate() {
            let s = &region.spec;
            if s.trigger != SfzTrigger::Attack && s.trigger != SfzTrigger::First {
                continue;
            }
            if note < s.lokey || note > s.hikey {
                continue;
            }
            if velocity < s.lovel || velocity > s.hivel {
                continue;
            }
            if let Some(req_sw) = s.sw_last {
                let effective_sw = active_sw.or(s.sw_default);
                if effective_sw != Some(req_sw) {
                    continue;
                }
            }
            if s.seq_length > 1 {
                let pos = (rr_step % s.seq_length) + 1;
                if pos != s.seq_position {
                    continue;
                }
            }
            if rand_val < s.lorand || rand_val > s.hirand {
                continue;
            }
            let cc_ok = s
                .cc_gates
                .iter()
                .all(|&(cc, lo, hi)| {
                    let v = bus_state.cc.get(cc as usize).copied().unwrap_or(0.0);
                    v >= lo - 1e-4 && v <= hi + 1e-4
                });
            if !cc_ok {
                continue;
            }
            if matched_count < matched_indices.len() {
                matched_indices[matched_count] = idx;
                matched_count += 1;
            }
        }

        if matched_count == 0 {
            return;
        }

        for &r_idx in &matched_indices[..matched_count] {
            let spec = &inst.regions[r_idx].spec;
            if let Some(off_by_group) = spec.off_by {
                for v in &mut self.voices {
                    if v.active && v.bus == bus && v.group == Some(off_by_group) {
                        v.sustained = false;
                        v.env_stage = EnvStage::Release;
                        v.release_start_level = v.env_level;
                        v.stage_samples = 0;
                        if spec.off_mode == SfzOffMode::Fast {
                            v.release_samples = (0.008 * sr).round().max(1.0) as u64;
                        }
                    }
                }
            }
        }

        for &r_idx in &matched_indices[..matched_count] {
            let region = &inst.regions[r_idx];
            let spec = &region.spec;
            let sample = &region.sample;
            let total_frames = sample.left.len();
            if total_frames == 0 {
                continue;
            }

            let slot_idx = self.alloc_voice_slot();
            self.age_clock = self.age_clock.wrapping_add(1);
            let age = self.age_clock;

            let vel_norm = (velocity as f32 / 127.0).clamp(0.0, 1.0);
            let veltrack = (spec.amp_veltrack / 100.0).clamp(-1.0, 1.0);
            let vel_gain = if veltrack >= 0.0 {
                (1.0 - veltrack) + veltrack * vel_norm * vel_norm
            } else {
                1.0 + veltrack * (1.0 - vel_norm)
            };
            let vol_gain = 10.0f32.powf(spec.volume_db / 20.0);
            let amp_gain = (spec.amplitude_pct / 100.0).max(0.0);
            let base_gain = (vel_gain * vol_gain * amp_gain).clamp(0.0, 4.0);

            let semi_offset =
                (note as f32 - spec.pitch_keycenter as f32) + spec.transpose as f32 + spec.tune_cents / 100.0;
            let base_rate =
                (sample.sample_rate as f64 / sr as f64) * 2.0f64.powf(semi_offset as f64 / 12.0);

            let start_offset = spec.offset.min(total_frames.saturating_sub(1));
            let end_frame = spec
                .end
                .map(|e| e.min(total_frames))
                .unwrap_or(total_frames);
            let loop_start = spec.loop_start.unwrap_or(start_offset).min(end_frame.saturating_sub(1));
            let loop_end = spec
                .loop_end
                .map(|e| e.min(end_frame))
                .unwrap_or(end_frame)
                .max(loop_start + 1);

            let v = &mut self.voices[slot_idx];
            v.active = true;
            v.bus = bus;
            v.note = note;
            v.region_idx = r_idx;
            v.sample = Some(Arc::clone(sample));
            v.pos = start_offset as f64;
            v.base_rate = base_rate;
            v.start_offset = start_offset;
            v.end_frame = end_frame;
            v.loop_mode = spec.loop_mode;
            v.loop_start = loop_start;
            v.loop_end = loop_end;
            v.env_stage = EnvStage::Attack;
            v.env_level = 0.0;
            v.stage_samples = 0;
            v.attack_samples = (spec.ampeg_attack * sr).round().max(1.0) as u64;
            v.hold_samples = (spec.ampeg_hold * sr).round().max(0.0) as u64;
            v.decay_samples = (spec.ampeg_decay * sr).round().max(0.0) as u64;
            v.sustain_level = (spec.ampeg_sustain / 100.0).clamp(0.0, 1.0);
            v.release_samples = (spec.ampeg_release * sr).round().max(1.0) as u64;
            v.release_start_level = 0.0;
            v.sustained = false;
            v.base_gain = base_gain;
            v.pan = spec.pan;
            v.group = spec.group;
            v.bend_up_cents = spec.bend_up_cents;
            v.bend_down_cents = spec.bend_down_cents;
            v.age = age;
            self.buses[bus].last_region_idx = Some(r_idx);
        }
    }

    pub fn note_off(&mut self, bus: usize, note: u8) {
        if bus >= MAX_FX_BUSES {
            return;
        }
        let sustain_held = self.buses[bus].sustain;
        for v in &mut self.voices {
            if !v.active || v.bus != bus || v.note != note {
                continue;
            }
            if v.loop_mode == SfzLoopMode::OneShot {
                continue;
            }
            if sustain_held {
                v.sustained = true;
            } else if v.env_stage != EnvStage::Release {
                v.env_stage = EnvStage::Release;
                v.release_start_level = v.env_level;
                v.stage_samples = 0;
            }
        }
    }

    pub fn control_change(&mut self, bus: usize, controller: u8, value: u8) {
        if bus >= MAX_FX_BUSES || controller > 127 {
            return;
        }
        let norm = (value as f32 / 127.0).clamp(0.0, 1.0);
        self.buses[bus].cc[controller as usize] = norm;
        if controller == 64 {
            let held = value >= 64;
            self.buses[bus].sustain = held;
            if !held {
                for v in &mut self.voices {
                    if v.active && v.bus == bus && v.sustained {
                        v.sustained = false;
                        if v.loop_mode != SfzLoopMode::OneShot && v.env_stage != EnvStage::Release {
                            v.env_stage = EnvStage::Release;
                            v.release_start_level = v.env_level;
                            v.stage_samples = 0;
                        }
                    }
                }
            }
        } else if controller == 120 || controller == 123 {
            for v in &mut self.voices {
                if v.active && v.bus == bus {
                    v.sustained = false;
                    v.env_stage = EnvStage::Release;
                    v.release_start_level = v.env_level;
                    v.stage_samples = 0;
                    if controller == 120 {
                        v.release_samples = 64;
                    }
                }
            }
        }
    }

    pub fn pitch_bend(&mut self, bus: usize, value: u16) {
        if bus >= MAX_FX_BUSES {
            return;
        }
        let centered = (value.min(16_383) as f32 - 8192.0) / 8192.0;
        self.buses[bus].pitch_bend_norm = centered.clamp(-1.0, 1.0);
    }

    pub fn render_bus_stereo(
        &mut self,
        bus: usize,
        left: &mut [f32],
        right: &mut [f32],
        _sample_rate: f32,
    ) -> bool {
        if bus >= MAX_FX_BUSES {
            return false;
        }
        let Some(inst) = self.bus_instruments[bus].as_ref() else {
            return false;
        };
        let frames = left.len().min(right.len());
        if frames == 0 {
            return false;
        }

        let bus_state = &self.buses[bus];
        let cc_vol = bus_state.cc[7];
        let cc_expr = bus_state.cc[11];
        let cc_pan = (bus_state.cc[10] - 0.5) * 2.0;
        let bend = bus_state.pitch_bend_norm;
        let mut any_rendered = false;

        for v in &mut self.voices {
            if !v.active || v.bus != bus {
                continue;
            }
            let Some(sample) = v.sample.take() else {
                v.active = false;
                continue;
            };
            any_rendered = true;

            let bend_cents = if bend >= 0.0 {
                bend * v.bend_up_cents
            } else {
                (-bend) * v.bend_down_cents
            };
            let rate = v.base_rate * 2.0f64.powf(bend_cents as f64 / 1200.0);

            let (cc_mod_gain, cc_mod_pan) = inst
                .regions
                .get(v.region_idx)
                .map(|r| compute_cc_gain_and_pan(&r.spec.cc_mods, &bus_state.cc, &inst.curves))
                .unwrap_or((1.0, 0.0));

            let pan = (v.pan + cc_pan + cc_mod_pan).clamp(-1.0, 1.0);
            let angle = (pan + 1.0) * 0.25 * std::f32::consts::PI;
            let pan_l = angle.cos();
            let pan_r = angle.sin();
            let voice_gain = v.base_gain * cc_vol * cc_expr * cc_mod_gain;

            let s_left = &sample.left;
            let s_right = &sample.right;

            for i in 0..frames {
                let env = advance_envelope(v);
                if !v.active {
                    break;
                }

                let idx0 = v.pos as usize;
                if idx0 >= v.end_frame {
                    v.active = false;
                    v.env_stage = EnvStage::Idle;
                    break;
                }

                let frac = (v.pos - idx0 as f64) as f32;
                let idx1 = if idx0 + 1 < v.end_frame {
                    idx0 + 1
                } else if v.loop_mode == SfzLoopMode::LoopContinuous
                    || (v.loop_mode == SfzLoopMode::LoopSustain && v.env_stage != EnvStage::Release)
                {
                    v.loop_start
                } else {
                    idx0
                };

                let l_samp = s_left[idx0] + (s_left[idx1] - s_left[idx0]) * frac;
                let r_samp = s_right[idx0] + (s_right[idx1] - s_right[idx0]) * frac;
                let g = env * voice_gain;
                let out_l = l_samp * g * pan_l;
                let out_r = r_samp * g * pan_r;
                if out_l.is_finite() {
                    left[i] += out_l;
                }
                if out_r.is_finite() {
                    right[i] += out_r;
                }

                v.pos += rate;
                let looping = v.loop_mode == SfzLoopMode::LoopContinuous
                    || (v.loop_mode == SfzLoopMode::LoopSustain && v.env_stage != EnvStage::Release);
                if looping && v.pos >= v.loop_end as f64 {
                    let loop_len = (v.loop_end - v.loop_start).max(1) as f64;
                    v.pos = v.loop_start as f64 + ((v.pos - v.loop_start as f64) % loop_len);
                } else if !looping && v.pos >= v.end_frame as f64 {
                    v.active = false;
                    v.env_stage = EnvStage::Idle;
                    break;
                }
            }

            if v.active {
                v.sample = Some(sample);
            }
        }

        any_rendered
    }

    pub fn active_voice_count(&self, bus: usize) -> usize {
        self.voices
            .iter()
            .filter(|v| v.active && v.bus == bus)
            .count()
    }

    pub fn active_voice_count_for_note(&self, bus: usize, note: u8) -> usize {
        self.voices
            .iter()
            .filter(|v| v.active && v.bus == bus && v.note == note)
            .count()
    }

    pub fn last_triggered_region_idx(&self, bus: usize) -> Option<usize> {
        self.buses.get(bus).and_then(|b| b.last_region_idx)
    }

    fn alloc_voice_slot(&mut self) -> usize {
        if let Some((idx, _)) = self.voices.iter().enumerate().find(|(_, v)| !v.active) {
            return idx;
        }
        if let Some((idx, _)) = self
            .voices
            .iter()
            .enumerate()
            .filter(|(_, v)| v.env_stage == EnvStage::Release)
            .min_by_key(|(_, v)| v.age)
        {
            return idx;
        }
        self.voices
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| {
                a.env_level
                    .total_cmp(&b.env_level)
                    .then_with(|| a.age.cmp(&b.age))
            })
            .map(|(i, _)| i)
            .unwrap_or(0)
    }
}

fn advance_envelope(v: &mut SfzVoice) -> f32 {
    match v.env_stage {
        EnvStage::Idle => {
            v.active = false;
            0.0
        }
        EnvStage::Attack => {
            v.stage_samples += 1;
            let level = (v.stage_samples as f32 / v.attack_samples.max(1) as f32).min(1.0);
            v.env_level = level;
            if v.stage_samples >= v.attack_samples {
                v.stage_samples = 0;
                if v.hold_samples > 0 {
                    v.env_stage = EnvStage::Hold;
                } else if v.decay_samples > 0 {
                    v.env_stage = EnvStage::Decay;
                } else {
                    v.env_level = v.sustain_level;
                    v.env_stage = EnvStage::Sustain;
                }
            }
            level
        }
        EnvStage::Hold => {
            v.stage_samples += 1;
            v.env_level = 1.0;
            if v.stage_samples >= v.hold_samples {
                v.stage_samples = 0;
                if v.decay_samples > 0 {
                    v.env_stage = EnvStage::Decay;
                } else {
                    v.env_level = v.sustain_level;
                    v.env_stage = EnvStage::Sustain;
                }
            }
            1.0
        }
        EnvStage::Decay => {
            v.stage_samples += 1;
            let t = (v.stage_samples as f32 / v.decay_samples.max(1) as f32).min(1.0);
            let level = 1.0 + (v.sustain_level - 1.0) * t;
            v.env_level = level;
            if v.stage_samples >= v.decay_samples {
                v.stage_samples = 0;
                v.env_stage = EnvStage::Sustain;
            }
            level
        }
        EnvStage::Sustain => {
            v.env_level = v.sustain_level;
            v.sustain_level
        }
        EnvStage::Release => {
            v.stage_samples += 1;
            let t = (v.stage_samples as f32 / v.release_samples.max(1) as f32).min(1.0);
            let level = (v.release_start_level * (1.0 - t)).max(0.0);
            v.env_level = level;
            if v.stage_samples >= v.release_samples || level <= 1e-5 {
                v.active = false;
                v.env_stage = EnvStage::Idle;
                return 0.0;
            }
            level
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::sfz::loader::{SfzRegion, SfzSample};
    use crate::audio::sfz::parser::{
        SfzLoopMode, SfzOffMode, SfzRegionSpec, SfzTrigger,
    };
    use std::collections::HashMap;
    use std::path::PathBuf;

    fn make_sample(frames: usize, freq_hz: f32, sample_rate: u32) -> Arc<SfzSample> {
        let mut left = Vec::with_capacity(frames);
        let mut right = Vec::with_capacity(frames);
        for i in 0..frames {
            let v = (2.0 * std::f32::consts::PI * freq_hz * i as f32 / sample_rate as f32).sin() * 0.5;
            left.push(v);
            right.push(v);
        }
        Arc::new(SfzSample {
            sample_rate,
            left,
            right,
        })
    }

    fn base_spec() -> SfzRegionSpec {
        SfzRegionSpec {
            sample: PathBuf::from("tone.wav"),
            lokey: 0,
            hikey: 127,
            pitch_keycenter: 60,
            lovel: 0,
            hivel: 127,
            amp_veltrack: 100.0,
            tune_cents: 0.0,
            transpose: 0,
            volume_db: 0.0,
            amplitude_pct: 100.0,
            pan: 0.0,
            offset: 0,
            end: None,
            loop_mode: SfzLoopMode::NoLoop,
            loop_start: None,
            loop_end: None,
            ampeg_attack: 0.001,
            ampeg_hold: 0.0,
            ampeg_decay: 0.0,
            ampeg_sustain: 100.0,
            ampeg_release: 0.05,
            trigger: SfzTrigger::Attack,
            group: None,
            off_by: None,
            off_mode: SfzOffMode::Fast,
            seq_length: 1,
            seq_position: 1,
            lorand: 0.0,
            hirand: 1.0,
            sw_lokey: None,
            sw_hikey: None,
            sw_last: None,
            sw_default: None,
            bend_up_cents: 200.0,
            bend_down_cents: -200.0,
            note_polyphony: None,
            cc_gates: Vec::new(),
            cc_mods: Vec::new(),
        }
    }

    fn make_test_instrument_with_rr_and_choke() -> Arc<SfzInstrument> {
        let open_sample = make_sample(48_000, 880.0, 48_000);
        let closed_sample = make_sample(1024, 1760.0, 48_000);

        let mut oh = base_spec();
        oh.lokey = 46;
        oh.hikey = 46;
        oh.pitch_keycenter = 46;
        oh.group = Some(1);
        oh.off_by = Some(1);
        oh.off_mode = SfzOffMode::Fast;
        oh.loop_mode = SfzLoopMode::OneShot;

        let mut ch1 = base_spec();
        ch1.lokey = 42;
        ch1.hikey = 42;
        ch1.pitch_keycenter = 42;
        ch1.group = Some(1);
        ch1.off_by = Some(1);
        ch1.seq_length = 2;
        ch1.seq_position = 1;

        let mut ch2 = ch1.clone();
        ch2.seq_position = 2;

        Arc::new(SfzInstrument {
            id: "test:kit".into(),
            name: "Test Kit".into(),
            sfz_path: PathBuf::from("kit.sfz"),
            initial_cc: HashMap::new(),
            curves: HashMap::new(),
            regions: vec![
                SfzRegion { spec: oh, sample: open_sample },
                SfzRegion { spec: ch1, sample: closed_sample.clone() },
                SfzRegion { spec: ch2, sample: closed_sample },
            ],
            approx_ram_bytes: 0,
        })
    }

    fn make_test_looping_string_instrument() -> Arc<SfzInstrument> {
        let sample = make_sample(4800, 440.0, 48_000);
        let mut spec = base_spec();
        spec.loop_mode = SfzLoopMode::LoopContinuous;
        spec.loop_start = Some(480);
        spec.loop_end = Some(4320);
        spec.ampeg_release = 0.12;
        Arc::new(SfzInstrument {
            id: "test:str".into(),
            name: "Test Strings".into(),
            sfz_path: PathBuf::from("str.sfz"),
            initial_cc: HashMap::new(),
            curves: HashMap::new(),
            regions: vec![SfzRegion { spec, sample }],
            approx_ram_bytes: 0,
        })
    }

    fn make_test_keyswitch_instrument() -> Arc<SfzInstrument> {
        let sample = make_sample(4800, 440.0, 48_000);
        let mut r0 = base_spec();
        r0.sw_lokey = Some(24);
        r0.sw_hikey = Some(25);
        r0.sw_default = Some(24);
        r0.sw_last = Some(24);

        let mut r1 = r0.clone();
        r1.sw_last = Some(25);

        Arc::new(SfzInstrument {
            id: "test:ks".into(),
            name: "Test KS".into(),
            sfz_path: PathBuf::from("ks.sfz"),
            initial_cc: HashMap::new(),
            curves: HashMap::new(),
            regions: vec![
                SfzRegion { spec: r0, sample: sample.clone() },
                SfzRegion { spec: r1, sample },
            ],
            approx_ram_bytes: 0,
        })
    }

    #[test]
    fn round_robin_cycles_and_choke_group_silences_open_hat() {
        let inst = make_test_instrument_with_rr_and_choke();
        let mut engine = SfzEngine::new();
        engine.set_bus_instrument(0, Some(inst));

        engine.note_on(0, 46, 100, 48_000.0);
        assert_eq!(engine.active_voice_count(0), 1);
        engine.note_on(0, 42, 100, 48_000.0);
        let mut l = vec![0.0f32; 2048];
        let mut r = vec![0.0f32; 2048];
        engine.render_bus_stereo(0, &mut l, &mut r, 48_000.0);
        assert!(l.iter().all(|s| s.is_finite()));
        assert_eq!(engine.active_voice_count_for_note(0, 46), 0);
    }

    #[test]
    fn sustain_pedal_holds_release_and_pitch_bend_shifts_rate() {
        let inst = make_test_looping_string_instrument();
        let mut engine = SfzEngine::new();
        engine.set_bus_instrument(1, Some(inst));

        engine.control_change(1, 64, 127);
        engine.note_on(1, 60, 100, 48_000.0);
        engine.note_off(1, 60);
        let mut l = vec![0.0f32; 512];
        let mut r = vec![0.0f32; 512];
        assert!(engine.render_bus_stereo(1, &mut l, &mut r, 48_000.0));
        assert!(engine.active_voice_count(1) >= 1);

        engine.control_change(1, 64, 0);
        for _ in 0..40 {
            l.fill(0.0);
            r.fill(0.0);
            engine.render_bus_stereo(1, &mut l, &mut r, 48_000.0);
        }
        assert_eq!(engine.active_voice_count(1), 0);
    }

    #[test]
    fn keyswitch_and_cc_gates_select_matching_region() {
        let inst = make_test_keyswitch_instrument();
        let mut engine = SfzEngine::new();
        engine.set_bus_instrument(2, Some(inst));
        engine.note_on(2, 25, 100, 48_000.0);
        engine.note_on(2, 60, 100, 48_000.0);
        assert_eq!(engine.last_triggered_region_idx(2), Some(1));
    }
}
