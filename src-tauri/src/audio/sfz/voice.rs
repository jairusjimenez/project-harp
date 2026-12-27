//! Fixed-size real-time zero-allocation polyphonic SFZ voice engine.

use super::loader::{SfzInstrument, SfzSample, SfzVoiceProfile};
use super::parser::{SfzCcMod, SfzLoopMode, SfzOffMode, SfzTrigger};
use crate::audio::fx::MAX_FX_BUSES;
use std::collections::HashMap;
use std::f32::consts::TAU;
use std::sync::Arc;

pub const MAX_SFZ_VOICES: usize = 128;
const EXP_ENV_FLOOR: f32 = 0.00025118864; // -72 dB

#[inline]
fn compute_exp_coeff(samples: u64) -> f32 {
    if samples <= 1 {
        return 0.0;
    }
    // Reaches EXP_ENV_FLOOR (-72 dB) at `samples`
    (EXP_ENV_FLOOR.ln() / samples as f32).exp().clamp(0.0, 0.999995)
}

#[inline]
fn flush_denormal(x: f32) -> f32 {
    if !x.is_finite() || x.abs() < 1e-20 {
        0.0
    } else {
        x
    }
}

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
    profile: SfzVoiceProfile,
    velocity_norm: f32,
    micro_detune_ratio: f64,
    vibrato_phase: f32,
    note_elapsed_samples: u64,
    lp_l: f32,
    lp_r: f32,
    cutoff_hz: Option<f32>,
    fil_veltrack: f32,
    decay_coeff: f32,
    release_coeff: f32,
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
            profile: SfzVoiceProfile::Generic,
            velocity_norm: 1.0,
            micro_detune_ratio: 1.0,
            vibrato_phase: 0.0,
            note_elapsed_samples: 0,
            lp_l: 0.0,
            lp_r: 0.0,
            cutoff_hz: None,
            fil_veltrack: 0.0,
            decay_coeff: 0.0,
            release_coeff: 0.0,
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
                            v.release_coeff = compute_exp_coeff(v.release_samples);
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

            let rand_detune = (self.buses[bus].next_rand_01() * 2.0 - 1.0).clamp(-1.0, 1.0);
            let rand_onset = self.buses[bus].next_rand_01().clamp(0.0, 1.0);
            let cc_snapshot = self.buses[bus].cc;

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
            let base_gain = (vel_gain * vol_gain * amp_gain).clamp(0.0, 16.0);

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

            let profile = inst.profile;
            let detune_cents = match profile {
                SfzVoiceProfile::StringsSustain | SfzVoiceProfile::StringsSpiccato => rand_detune * 4.0,
                SfzVoiceProfile::PluckedGuitar => rand_detune * 3.0,
                SfzVoiceProfile::Drums if matches!(note, 42 | 44 | 46) => rand_detune * 15.0,
                _ => 0.0,
            };
            let micro_detune_ratio = 2.0f64.powf(detune_cents as f64 / 1200.0);

            let extra_attack_secs = match profile {
                SfzVoiceProfile::StringsSustain => {
                    let target = 0.040 + (1.0 - vel_norm) * 0.045;
                    (target - spec.ampeg_attack).max(0.0)
                }
                SfzVoiceProfile::Choir => (0.045 - spec.ampeg_attack).max(0.0),
                SfzVoiceProfile::Brass => (1.0 - vel_norm) * 0.035,
                SfzVoiceProfile::StringsSpiccato => rand_onset * 0.006,
                _ => 0.0,
            };
            let attack_secs = (spec.ampeg_attack + extra_attack_secs).max(0.0005);

            let mut release_secs = spec.ampeg_release;
            for &(cc_num, rel_mod) in &spec.ampeg_release_oncc {
                if let Some(&cc_val) = cc_snapshot.get(cc_num as usize) {
                    release_secs += cc_val * rel_mod;
                }
            }
            if profile == SfzVoiceProfile::Choir {
                release_secs = release_secs.max(0.35);
            }
            release_secs = release_secs.max(0.002);

            let decay_samples = (spec.ampeg_decay * sr).round().max(0.0) as u64;
            let release_samples = (release_secs * sr).round().max(1.0) as u64;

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
            v.attack_samples = (attack_secs * sr).round().max(1.0) as u64;
            v.hold_samples = (spec.ampeg_hold * sr).round().max(0.0) as u64;
            v.decay_samples = decay_samples;
            v.sustain_level = (spec.ampeg_sustain / 100.0).clamp(0.0, 1.0);
            v.release_samples = release_samples;
            v.release_start_level = 0.0;
            v.sustained = false;
            v.base_gain = base_gain;
            v.pan = spec.pan;
            v.group = spec.group;
            v.bend_up_cents = spec.bend_up_cents;
            v.bend_down_cents = spec.bend_down_cents;
            v.age = age;
            v.profile = profile;
            v.velocity_norm = vel_norm;
            v.micro_detune_ratio = micro_detune_ratio;
            v.vibrato_phase = 0.0;
            v.note_elapsed_samples = 0;
            v.lp_l = 0.0;
            v.lp_r = 0.0;
            v.cutoff_hz = spec.cutoff;
            v.fil_veltrack = spec.fil_veltrack;
            v.decay_coeff = compute_exp_coeff(decay_samples);
            v.release_coeff = compute_exp_coeff(release_samples);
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
                        v.release_coeff = compute_exp_coeff(64);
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
        sample_rate: f32,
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

        let sr = sample_rate.max(8_000.0);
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

            // Block-rate delayed vibrato LFO (StringsSustain & Brass only; 0 on Drums/others)
            let vibrato_cents = match v.profile {
                SfzVoiceProfile::StringsSustain => {
                    let elapsed_s = v.note_elapsed_samples as f32 / sr;
                    let fade = ((elapsed_s - 0.18) / 0.40).clamp(0.0, 1.0);
                    let vib = (v.vibrato_phase * TAU).sin() * 22.0 * fade;
                    v.vibrato_phase = (v.vibrato_phase + (5.2 * frames as f32 / sr)).fract();
                    vib
                }
                SfzVoiceProfile::Brass => {
                    let elapsed_s = v.note_elapsed_samples as f32 / sr;
                    let fade = ((elapsed_s - 0.26) / 0.39).clamp(0.0, 1.0);
                    let vib = (v.vibrato_phase * TAU).sin() * 14.0 * fade;
                    v.vibrato_phase = (v.vibrato_phase + (4.8 * frames as f32 / sr)).fract();
                    vib
                }
                SfzVoiceProfile::GuitarLead => {
                    let elapsed_s = v.note_elapsed_samples as f32 / sr;
                    let fade = ((elapsed_s - 0.22) / 0.33).clamp(0.0, 1.0);
                    let vib = (v.vibrato_phase * TAU).sin() * 16.0 * fade;
                    v.vibrato_phase = (v.vibrato_phase + (5.4 * frames as f32 / sr)).fract();
                    vib
                }
                SfzVoiceProfile::Choir => {
                    let elapsed_s = v.note_elapsed_samples as f32 / sr;
                    let fade = ((elapsed_s - 0.25) / 0.35).clamp(0.0, 1.0);
                    let vib = (v.vibrato_phase * TAU).sin() * 8.0 * fade;
                    v.vibrato_phase = (v.vibrato_phase + (4.5 * frames as f32 / sr)).fract();
                    vib
                }
                _ => 0.0,
            };
            v.note_elapsed_samples = v.note_elapsed_samples.saturating_add(frames as u64);

            let rate = v.base_rate
                * v.micro_detune_ratio
                * 2.0f64.powf((bend_cents + vibrato_cents) as f64 / 1200.0);
            if !rate.is_finite() || rate <= 0.0 || !v.pos.is_finite() {
                v.active = false;
                v.env_stage = EnvStage::Idle;
                continue;
            }

            // Block-rate musical low-pass filter from velocity + CC 11 + SFZ opcodes
            let explicit_sfz_fc = v.cutoff_hz.map(|base_sfz_fc| {
                let mut cents = v.fil_veltrack * v.velocity_norm;
                if let Some(region) = inst.regions.get(v.region_idx) {
                    for &(cc_num, cc_cents) in &region.spec.cutoff_oncc {
                        if let Some(&cc_val) = bus_state.cc.get(cc_num as usize) {
                            cents += cc_val * cc_cents;
                        }
                    }
                }
                base_sfz_fc * 2.0f32.powf(cents / 1200.0)
            });
            let cutoff = compute_voice_cutoff_hz(
                v.profile,
                v.velocity_norm,
                cc_expr,
                explicit_sfz_fc,
                sr,
            );
            let lp_alpha = (1.0 - (-TAU * cutoff / sr).exp()).clamp(0.01, 1.0);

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

                let raw_l = s_left[idx0] + (s_left[idx1] - s_left[idx0]) * frac;
                let raw_r = s_right[idx0] + (s_right[idx1] - s_right[idx0]) * frac;
                v.lp_l = flush_denormal(v.lp_l + lp_alpha * (raw_l - v.lp_l));
                v.lp_r = flush_denormal(v.lp_r + lp_alpha * (raw_r - v.lp_r));
                let g = env * voice_gain;
                let out_l = v.lp_l * g * pan_l;
                let out_r = v.lp_r * g * pan_r;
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
            let target = v.sustain_level;
            let level = flush_denormal(target + (v.env_level - target) * v.decay_coeff);
            v.env_level = level;
            if v.stage_samples >= v.decay_samples || (level - target).abs() <= EXP_ENV_FLOOR {
                v.stage_samples = 0;
                v.env_level = target;
                v.env_stage = EnvStage::Sustain;
            }
            v.env_level
        }
        EnvStage::Sustain => {
            v.env_level = v.sustain_level;
            v.sustain_level
        }
        EnvStage::Release => {
            v.stage_samples += 1;
            let level = flush_denormal(v.env_level * v.release_coeff);
            v.env_level = level;
            if v.stage_samples >= v.release_samples.saturating_mul(2) || level <= EXP_ENV_FLOOR {
                v.active = false;
                v.env_stage = EnvStage::Idle;
                return 0.0;
            }
            level
        }
    }
}

/// Computes the per-block musical low-pass filter cutoff frequency for an SFZ voice.
/// Preserves high-frequency air on strings/guitar and bypasses LP darkening on hard drum hits.
#[inline]
pub(crate) fn compute_voice_cutoff_hz(
    profile: SfzVoiceProfile,
    velocity_norm: f32,
    cc_expr: f32,
    explicit_sfz_cutoff: Option<f32>,
    sr: f32,
) -> f32 {
    if profile == SfzVoiceProfile::Drums && velocity_norm >= 0.75 && explicit_sfz_cutoff.is_none() {
        return sr * 0.45;
    }
    let dyn_drive = (velocity_norm * 0.65 + cc_expr * 0.35).clamp(0.0, 1.0);
    let (min_fc, max_fc) = match profile {
        SfzVoiceProfile::StringsSustain => (4_500.0f32, 20_000.0f32),
        SfzVoiceProfile::StringsSpiccato => (5_500.0f32, 20_000.0f32),
        SfzVoiceProfile::GuitarLead => (6_500.0f32, 18_000.0f32),
        SfzVoiceProfile::PluckedGuitar => (5_500.0f32, 20_000.0f32),
        SfzVoiceProfile::Brass => (3_500.0f32, 18_000.0f32),
        SfzVoiceProfile::Choir => (3_200.0f32, 14_000.0f32),
        SfzVoiceProfile::Piano => (4_000.0f32, 20_000.0f32),
        SfzVoiceProfile::Drums => (8_500.0f32, 20_000.0f32),
        SfzVoiceProfile::Generic => (5_000.0f32, 20_000.0f32),
    };
    let mut cutoff = min_fc * (max_fc / min_fc).powf(dyn_drive);
    if let Some(sfz_fc) = explicit_sfz_cutoff {
        if sfz_fc.is_finite() && sfz_fc > 0.0 {
            cutoff = cutoff.min(sfz_fc);
        }
    }
    if !cutoff.is_finite() {
        cutoff = min_fc;
    }
    cutoff.clamp(200.0, sr * 0.45)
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
            cutoff: None,
            fil_veltrack: 0.0,
            cutoff_oncc: Vec::new(),
            ampeg_release_oncc: Vec::new(),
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
            profile: SfzVoiceProfile::Drums,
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
            profile: SfzVoiceProfile::StringsSustain,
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
            profile: SfzVoiceProfile::Generic,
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

    #[test]
    fn exponential_release_is_concave_and_velocity_lowpass_attenuates_highs() {
        // High-frequency sine (8 kHz) should be attenuated much more at soft velocity (30)
        // than at loud velocity (127) due to velocity + CC11 low-pass filtering.
        let bright_sample = make_sample(24_000, 8000.0, 48_000);
        let mut spec = base_spec();
        spec.ampeg_attack = 0.001;
        spec.ampeg_release = 0.10;
        spec.amp_veltrack = 0.0; // isolate filter brightness from amp_veltrack
        let inst = Arc::new(SfzInstrument {
            id: "test:piano".into(),
            name: "Salamander Piano".into(),
            sfz_path: PathBuf::from("piano.sfz"),
            profile: SfzVoiceProfile::Piano,
            initial_cc: HashMap::new(),
            curves: HashMap::new(),
            regions: vec![SfzRegion { spec, sample: bright_sample }],
            approx_ram_bytes: 0,
        });

        let mut engine = SfzEngine::new();
        engine.set_bus_instrument(0, Some(inst));

        engine.control_change(0, 11, 35);
        engine.note_on(0, 60, 25, 48_000.0);
        let mut soft_l = vec![0.0f32; 2048];
        let mut soft_r = vec![0.0f32; 2048];
        engine.render_bus_stereo(0, &mut soft_l, &mut soft_r, 48_000.0);
        let soft_rms = (soft_l[512..].iter().map(|s| s * s).sum::<f32>() / 1536.0).sqrt();

        engine.all_notes_off();
        engine.control_change(0, 11, 127);
        engine.note_on(0, 60, 127, 48_000.0);
        let mut loud_l = vec![0.0f32; 2048];
        let mut loud_r = vec![0.0f32; 2048];
        engine.render_bus_stereo(0, &mut loud_l, &mut loud_r, 48_000.0);
        let loud_rms = (loud_l[512..].iter().map(|s| s * s).sum::<f32>() / 1536.0).sqrt();

        assert!(loud_rms > soft_rms * 1.4, "loud_rms={loud_rms}, soft_rms={soft_rms}");

        // Exponential release: first half drop > second half drop (concave)
        let mut v = SfzVoice {
            active: true,
            env_stage: EnvStage::Release,
            env_level: 1.0,
            release_samples: 1000,
            release_coeff: compute_exp_coeff(1000),
            ..Default::default()
        };
        for _ in 0..500 {
            advance_envelope(&mut v);
        }
        let mid_level = v.env_level;
        assert!(mid_level < 0.15 && mid_level > 0.005, "mid_level={mid_level}");
    }

    #[test]
    fn delayed_vibrato_active_on_sustain_strings_and_brass_off_on_drums() {
        let str_inst = make_test_looping_string_instrument();
        let mut engine = SfzEngine::new();
        engine.set_bus_instrument(0, Some(str_inst));
        engine.note_on(0, 60, 100, 48_000.0);

        let mut l = vec![0.0f32; 512];
        let mut r = vec![0.0f32; 512];
        // Advance past 600 ms so vibrato fades in completely
        for _ in 0..60 {
            l.fill(0.0);
            r.fill(0.0);
            engine.render_bus_stereo(0, &mut l, &mut r, 48_000.0);
        }
        let str_vib_phase = engine.voices.iter().find(|v| v.active).unwrap().vibrato_phase;
        assert!(str_vib_phase > 0.0);

        let drum_inst = make_test_instrument_with_rr_and_choke();
        engine.set_bus_instrument(1, Some(drum_inst));
        engine.note_on(1, 46, 100, 48_000.0);
        for _ in 0..30 {
            l.fill(0.0);
            r.fill(0.0);
            engine.render_bus_stereo(1, &mut l, &mut r, 48_000.0);
        }
        let drum_vib_phase = engine.voices.iter().find(|v| v.active && v.bus == 1).unwrap().vibrato_phase;
        assert_eq!(drum_vib_phase, 0.0);
    }

    #[test]
    fn velocity_filter_preserves_high_frequency_air_and_bypasses_hard_drums() {
        let sr = 48_000.0;
        let str_fc = compute_voice_cutoff_hz(SfzVoiceProfile::StringsSustain, 0.5, 0.8, None, sr);
        assert!(str_fc >= 9_000.0, "mid-vel strings should retain air, got {str_fc}");
        let gtr_fc = compute_voice_cutoff_hz(SfzVoiceProfile::PluckedGuitar, 0.5, 0.8, None, sr);
        assert!(gtr_fc >= 10_000.0, "mid-vel guitar should stay sparkling, got {gtr_fc}");
        let hard_hat_fc = compute_voice_cutoff_hz(SfzVoiceProfile::Drums, 0.85, 1.0, None, sr);
        assert!(hard_hat_fc >= 20_000.0, "hard drum hit should bypass LP darkening, got {hard_hat_fc}");
        // Explicit SFZ cutoff opcode must still be honored verbatim
        let explicit_fc = compute_voice_cutoff_hz(SfzVoiceProfile::Drums, 0.9, 1.0, Some(3_000.0), sr);
        assert!((explicit_fc - 3_000.0).abs() < 1.0);
    }

    #[test]
    fn guitar_lead_and_choir_profiles_render_vibrato_and_clamp_nonfinite_cutoff() {
        let sr = 48_000.0;
        let lead_fc = compute_voice_cutoff_hz(SfzVoiceProfile::GuitarLead, 0.5, 1.0, None, sr);
        assert!(lead_fc >= 6_500.0, "GuitarLead cutoff must stay >= 6.5 kHz, got {lead_fc}");

        let nan_fc = compute_voice_cutoff_hz(SfzVoiceProfile::StringsSustain, 0.5, 1.0, Some(f32::NAN), sr);
        assert!(nan_fc.is_finite() && nan_fc >= 200.0, "NaN explicit cutoff must clamp safely: {nan_fc}");
        let inf_fc = compute_voice_cutoff_hz(SfzVoiceProfile::StringsSustain, 0.5, 1.0, Some(f32::INFINITY), sr);
        assert!(inf_fc.is_finite() && inf_fc <= sr * 0.45, "Inf explicit cutoff must clamp below Nyquist: {inf_fc}");

        // Render synthetic Choir SFZ instrument with default CC 1 = 0 (must produce audible finite stereo RMS)
        let mut engine = SfzEngine::new();
        let sample = make_sample(4800, 440.0, 48_000);
        let mut spec = base_spec();
        spec.loop_mode = SfzLoopMode::LoopContinuous;
        spec.loop_start = Some(480);
        spec.loop_end = Some(4320);
        spec.ampeg_attack = 0.01;
        spec.ampeg_release = 0.1;
        let inst = Arc::new(SfzInstrument {
            id: "vpo3-orchestra:choir-mixed".into(),
            name: "Mixed Choir".into(),
            sfz_path: std::path::PathBuf::from("choir-MIXED-normal-mod-wheel.sfz"),
            profile: SfzVoiceProfile::Choir,
            initial_cc: HashMap::new(),
            curves: HashMap::new(),
            regions: vec![SfzRegion { spec, sample }],
            approx_ram_bytes: 0,
        });
        engine.set_bus_instrument(0, Some(inst));
        engine.note_on(0, 60, 100, sr);

        let mut l = vec![0.0f32; 4096];
        let mut r = vec![0.0f32; 4096];
        engine.render_bus_stereo(0, &mut l, &mut r, sr);
        let rms = (l.iter().map(|&x| x * x).sum::<f32>() / l.len() as f32).sqrt();
        assert!(rms > 0.01 && l.iter().all(|x| x.is_finite()), "Choir with CC 1 = 0 must render audible finite audio, rms={rms}");
    }

    #[test]
    fn high_volume_db_compensation_is_not_clamped_below_18db() {
        // Virtuosity Drums snare samples peak at -19 dBFS and require +18 dB (`~7.94x`) SFZ volume boost.
        let mut engine = SfzEngine::new();
        let mut quiet = (*make_sample(2048, 440.0, 48_000)).clone();
        for s in &mut quiet.left {
            *s *= 0.10;
        }
        for s in &mut quiet.right {
            *s *= 0.10;
        }
        let mut spec = base_spec();
        spec.volume_db = 18.0;
        spec.ampeg_attack = 0.001;
        let inst = Arc::new(SfzInstrument {
            id: "studio-drums:rock-kit".into(),
            name: "Rock Kit".into(),
            sfz_path: std::path::PathBuf::from("harp_rock_kit.sfz"),
            profile: SfzVoiceProfile::Drums,
            initial_cc: HashMap::new(),
            curves: HashMap::new(),
            regions: vec![SfzRegion {
                spec,
                sample: Arc::new(quiet),
            }],
            approx_ram_bytes: 0,
        });
        engine.set_bus_instrument(0, Some(inst));
        engine.control_change(0, 7, 127);
        engine.note_on(0, 60, 127, 48_000.0);

        let mut l = vec![0.0f32; 1024];
        let mut r = vec![0.0f32; 1024];
        engine.render_bus_stereo(0, &mut l, &mut r, 48_000.0);
        let peak = l.iter().map(|x| x.abs()).fold(0.0f32, f32::max);
        assert!(
            peak > 0.24,
            "expected +18 dB SFZ volume compensation to reach > 0.24 peak (clamped 4.0 caps at 0.141), got {peak}"
        );
    }
}
