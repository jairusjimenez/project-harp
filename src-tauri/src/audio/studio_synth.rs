//! Zero-allocation built-in Studio Trap/808 Drum & 808 Sub-Bass synthesizer.
//!
//! Addressed via standard MIDI notes and virtual bank `HARP_STUDIO_SYNTH_BANK` (`129`):
//! - Drums (`is_drum = true`, `bank = 129`, `program = 25`):
//!   - `35 | 36`: Punchy Trap/808 Kick with 3 ms transient click, fast pitch drop & warm sub body
//!   - `38 | 40`: Snappy Trap Snare (pitched body + bright HP/BP noise crack)
//!   - `39`: Stereo-spread Trap Hand Clap (3-burst micro-delayed transient + air tail)
//!   - `42 | 44`: Crisp Metallic Closed Hi-Hat (6-oscillator TR-808 cluster, chokes Open Hat `46`)
//!   - `46`: Metallic Open Hi-Hat (chokeable by `42 | 44`)
//!   - `49 | 57`: Shimmering Crash, `37`: Rimshot, `41/43/45/47/48/50`: 808 Toms, `54/70`: Shaker
//! - Bass (`is_drum = false`, `bank = 129`, `program = 38`):
//!   - Monophonic-legato 808 Sub Bass with smooth 4 ms crossfade retrigger, subtle pitch-punch
//!     attack, warm `tanh` harmonic saturation (audible on both subwoofers and laptop speakers),
//!     smoothed 14-bit MIDI `PitchBend` glides (`±2` semitones), `CC 11` expression & `CC 64` sustain.

//! - Strings (`is_drum = false`, `bank = 129`, `program = 48`):
//!   - Polyphonic Studio Spiccato / Marcato Strings with a fast 14 ms rosin-bow attack,
//!     3 detuned sawtooth oscillators, subtle bow-rosin transient, warm body lowpass,
//!     and gentle stereo spread for tight orchestral ostinatos.

use crate::audio::fx::MAX_FX_BUSES;
use std::f32::consts::{PI, TAU};

pub const HARP_STUDIO_SYNTH_BANK: u16 = 129;
pub const STUDIO_TRAP_DRUMS_PROGRAM: u8 = 25;
pub const STUDIO_808_BASS_PROGRAM: u8 = 38;
pub const STUDIO_SPICCATO_STRINGS_PROGRAM: u8 = 48;

const MAX_STUDIO_VOICES: usize = 48;
const PITCH_BEND_RANGE_SEMITONES: f32 = 2.0;

#[inline]
fn midi_to_hz_f32(midi: f32) -> f32 {
    440.0 * 2.0f32.powf((midi - 69.0) / 12.0)
}

#[derive(Clone, Copy)]
struct OnePoleLp {
    z: f32,
}

impl OnePoleLp {
    const fn new() -> Self {
        Self { z: 0.0 }
    }

    #[inline]
    fn process(&mut self, x: f32, coeff: f32) -> f32 {
        self.z += (x - self.z) * coeff;
        if self.z.abs() < 1e-20 || !self.z.is_finite() {
            self.z = 0.0;
        }
        self.z
    }
}

#[derive(Clone, Copy)]
struct TwoPoleHp {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}

impl TwoPoleHp {
    const fn new() -> Self {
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

    fn set_highpass(&mut self, cutoff_hz: f32, q: f32, sr: f32) {
        let safe_sr = sr.max(8_000.0);
        let fc = cutoff_hz.clamp(40.0, safe_sr * 0.44);
        let w0 = TAU * fc / safe_sr;
        let cos_w0 = w0.cos();
        let alpha = w0.sin() / (2.0 * q.max(0.2));
        let a0 = 1.0 + alpha;
        let inv_a0 = 1.0 / a0.max(1e-6);
        self.b0 = ((1.0 + cos_w0) * 0.5) * inv_a0;
        self.b1 = (-(1.0 + cos_w0)) * inv_a0;
        self.b2 = ((1.0 + cos_w0) * 0.5) * inv_a0;
        self.a1 = (-2.0 * cos_w0) * inv_a0;
        self.a2 = (1.0 - alpha) * inv_a0;
        self.z1 = 0.0;
        self.z2 = 0.0;
    }

    #[inline]
    fn process(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.z1;
        let z1 = self.b1 * x - self.a1 * y + self.z2;
        let z2 = self.b2 * x - self.a2 * y;
        self.z1 = if z1.abs() < 1e-20 || !z1.is_finite() { 0.0 } else { z1 };
        self.z2 = if z2.abs() < 1e-20 || !z2.is_finite() { 0.0 } else { z2 };
        y
    }
}

#[derive(Clone, Copy)]
struct StudioVoice {
    active: bool,
    is_drum: bool,
    releasing: bool,
    sustained_release_pending: bool,
    choking: bool,
    bus: u8,
    program: u8,
    note: u8,
    velocity: f32,
    phase: f32,
    // 6 TR-808 inharmonic metallic square oscillator phases (hi-hats / cymbals)
    metal_phases: [f32; 6],
    base_freq_hz: f32,
    samples_elapsed: u32,
    max_duration_samples: u32,
    release_elapsed: u32,
    release_samples: u32,
    release_start_env: f32,
    last_env: f32,
    // Subtle deterministic per-hit brightness/pan variation for anti-machine-gun hats
    variation: f32,
    pan: f32,
    hp_l: TwoPoleHp,
    lp_l: OnePoleLp,
    age: u64,
}

impl StudioVoice {
    const fn empty() -> Self {
        Self {
            active: false,
            is_drum: true,
            releasing: false,
            sustained_release_pending: false,
            choking: false,
            bus: 0,
            program: 0,
            note: 36,
            velocity: 0.0,
            phase: 0.0,
            metal_phases: [0.0; 6],
            base_freq_hz: 50.0,
            samples_elapsed: 0,
            max_duration_samples: 24_000,
            release_elapsed: 0,
            release_samples: 240,
            release_start_env: 0.0,
            last_env: 0.0,
            variation: 0.0,
            pan: 0.0,
            hp_l: TwoPoleHp::new(),
            lp_l: OnePoleLp::new(),
            age: 0,
        }
    }
}

/// 24-voice zero-allocation Trap/808 Drum & Monophonic 808 Sub-Bass synthesizer.
pub struct Studio808Synth {
    voices: [StudioVoice; MAX_STUDIO_VOICES],
    channel_expression: [u8; MAX_FX_BUSES],
    channel_sustain: [bool; MAX_FX_BUSES],
    pitch_bend_semitones: [f32; MAX_FX_BUSES],
    smoothed_bend: [f32; MAX_FX_BUSES],
    noise_state: u32,
    trigger_counter: u64,
}

impl Default for Studio808Synth {
    fn default() -> Self {
        Self::new()
    }
}

impl Studio808Synth {
    pub fn new() -> Self {
        Self {
            voices: [StudioVoice::empty(); MAX_STUDIO_VOICES],
            channel_expression: [127; MAX_FX_BUSES],
            channel_sustain: [false; MAX_FX_BUSES],
            pitch_bend_semitones: [0.0; MAX_FX_BUSES],
            smoothed_bend: [0.0; MAX_FX_BUSES],
            noise_state: 0x9E37_79B9,
            trigger_counter: 0,
        }
    }

    #[inline]
    fn next_noise(&mut self) -> f32 {
        let mut x = self.noise_state;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.noise_state = x;
        ((x as i32) as f32) / (i32::MAX as f32)
    }

    pub fn note_on(
        &mut self,
        bus: u8,
        note: u8,
        velocity_midi: u8,
        program: u8,
        is_drum: bool,
        sample_rate: f32,
    ) {
        let bus_idx = (bus as usize) % MAX_FX_BUSES;
        let bus_u8 = bus_idx as u8;
        if velocity_midi == 0 {
            self.note_off(bus_u8, note);
            return;
        }

        let sr = sample_rate.max(8_000.0);
        self.trigger_counter = self.trigger_counter.wrapping_add(1);
        let vel = (velocity_midi as f32 / 127.0).clamp(0.06, 1.0);

        if is_drum {
            // Closed Hi-Hat (42/44) chokes any active Open Hi-Hat (46) on the same bus.
            if matches!(note, 42 | 44) {
                for v in &mut self.voices {
                    if v.active && v.is_drum && v.bus == bus_u8 && v.note == 46 && !v.choking {
                        v.choking = true;
                        v.releasing = true;
                        v.release_elapsed = 0;
                        v.release_samples = (sr * 0.012).max(16.0) as u32;
                        v.release_start_env = v.last_env.max(0.01);
                    }
                }
            }

            let slot = self.pick_slot(true, bus_u8);
            let dur_sec = trap_drum_duration_sec(note);
            let variation = (((self.trigger_counter.wrapping_mul(1103515245) >> 16) & 0xFF) as f32
                / 255.0)
                * 2.0
                - 1.0;

            let mut v = StudioVoice::empty();
            v.active = true;
            v.is_drum = true;
            v.bus = bus_u8;
            v.program = program;
            v.note = note;
            v.velocity = vel;
            v.samples_elapsed = 0;
            v.max_duration_samples = (sr * dur_sec).max(64.0) as u32;
            v.variation = variation;
            v.age = self.trigger_counter;

            match note {
                38 | 40 => {
                    // Tight woody trap snare crack
                    v.hp_l.set_highpass(2_200.0, 0.85, sr);
                    v.pan = 0.0;
                }
                39 => {
                    // Crisp trap clap mid-high focus
                    v.hp_l.set_highpass(1_650.0, 1.15, sr);
                    v.pan = variation * 0.14;
                }
                42 | 44 => {
                    // Silky modern closed hat (subtle width + velocity variation)
                    v.hp_l.set_highpass(8_500.0 + variation * 300.0, 0.85, sr);
                    v.pan = 0.16 + variation * 0.08;
                }
                46 => {
                    // Open hat
                    v.hp_l.set_highpass(7_600.0, 0.85, sr);
                    v.pan = 0.22;
                }
                49 | 57 => {
                    v.hp_l.set_highpass(3_800.0, 0.707, sr);
                    v.pan = -0.18;
                }
                54 | 70 => {
                    v.hp_l.set_highpass(5_200.0, 0.8, sr);
                    v.pan = -0.20 + variation * 0.12;
                }
                _ => {
                    v.pan = 0.0;
                }
            }

            self.voices[slot] = v;
        } else if program == STUDIO_SPICCATO_STRINGS_PROGRAM {
            // Polyphonic Studio Spiccato / Marcato Strings: only fade out same (bus, note) retrigger.
            for v in &mut self.voices {
                if v.active && !v.is_drum && v.program == program && v.bus == bus_u8 && v.note == note && !v.releasing {
                    v.releasing = true;
                    v.sustained_release_pending = false;
                    v.release_elapsed = 0;
                    v.release_samples = (sr * 0.012).max(16.0) as u32;
                    v.release_start_env = v.last_env.max(0.01);
                }
            }

            let slot = self.pick_slot(false, bus_u8);
            let mut v = StudioVoice::empty();
            v.active = true;
            v.is_drum = false;
            v.bus = bus_u8;
            v.program = program;
            v.note = note;
            v.velocity = vel;
            v.base_freq_hz = midi_to_hz_f32(note as f32).clamp(55.0, 4_200.0);
            // Gentle deterministic stereo spread across the string section by pitch class
            v.pan = (((note % 7) as f32 / 6.0) * 2.0 - 1.0) * 0.38;
            v.samples_elapsed = 0;
            v.max_duration_samples = (sr * 4.0).max(1024.0) as u32;
            v.release_samples = (sr * 0.105).max(64.0) as u32;
            v.age = self.trigger_counter;
            self.voices[slot] = v;
        } else {
            // Monophonic-legato 808 Sub Bass per bus: smooth 4 ms fade on previous note to prevent clicks.
            let mut prev_phase = 0.0f32;
            let mut was_legato = false;
            for v in &mut self.voices {
                if v.active && !v.is_drum && v.program != STUDIO_SPICCATO_STRINGS_PROGRAM && v.bus == bus_u8 && !v.releasing {
                    prev_phase = v.phase;
                    was_legato = true;
                    v.releasing = true;
                    v.sustained_release_pending = false;
                    v.release_elapsed = 0;
                    v.release_samples = (sr * 0.004).max(16.0) as u32;
                    v.release_start_env = v.last_env.max(0.01);
                }
            }

            let slot = self.pick_slot(false, bus_u8);
            let mut v = StudioVoice::empty();
            v.active = true;
            v.is_drum = false;
            v.bus = bus_u8;
            v.program = program;
            v.note = note;
            v.velocity = vel;
            v.base_freq_hz = midi_to_hz_f32(note as f32).clamp(24.0, 320.0);
            v.phase = if was_legato { prev_phase } else { 0.0 };
            v.samples_elapsed = 0;
            v.max_duration_samples = (sr * 5.0).max(1024.0) as u32;
            v.release_samples = (sr * 0.055).max(32.0) as u32;
            v.age = self.trigger_counter;
            self.voices[slot] = v;
        }
    }

    fn pick_slot(&self, _is_drum: bool, _bus: u8) -> usize {
        let mut oldest_idx = 0usize;
        let mut oldest_age = u64::MAX;
        for (i, v) in self.voices.iter().enumerate() {
            if !v.active {
                return i;
            }
            if v.age < oldest_age {
                oldest_age = v.age;
                oldest_idx = i;
            }
        }
        oldest_idx
    }

    pub fn note_off(&mut self, bus: u8, note: u8) {
        let bus_idx = (bus as usize) % MAX_FX_BUSES;
        let bus_u8 = bus_idx as u8;
        let sustained = self.channel_sustain[bus_idx];
        for v in &mut self.voices {
            if v.active && !v.is_drum && !v.releasing && v.bus == bus_u8 && v.note == note {
                if sustained {
                    v.sustained_release_pending = true;
                } else {
                    v.releasing = true;
                    v.sustained_release_pending = false;
                    v.release_elapsed = 0;
                    v.release_start_env = v.last_env.max(0.01);
                }
            }
        }
    }

    pub fn control_change(&mut self, bus: u8, controller: u8, value: u8) {
        let bus_idx = (bus as usize) % MAX_FX_BUSES;
        let val = value.min(127);
        match controller {
            11 => self.channel_expression[bus_idx] = val,
            64 => {
                let down = val >= 64;
                self.channel_sustain[bus_idx] = down;
                if !down {
                    let bus_u8 = bus_idx as u8;
                    for v in &mut self.voices {
                        if v.active && !v.is_drum && !v.releasing && v.sustained_release_pending && v.bus == bus_u8 {
                            v.releasing = true;
                            v.sustained_release_pending = false;
                            v.release_elapsed = 0;
                            v.release_start_env = v.last_env.max(0.01);
                        }
                    }
                }
            }
            _ => {}
        }
    }

    pub fn pitch_bend(&mut self, bus: u8, value14: u16) {
        let bus_idx = (bus as usize) % MAX_FX_BUSES;
        let centered = (value14.min(16_383) as f32 - 8_192.0) / 8_192.0;
        self.pitch_bend_semitones[bus_idx] =
            centered.clamp(-1.0, 1.0) * PITCH_BEND_RANGE_SEMITONES;
    }

    pub fn all_notes_off(&mut self) {
        for v in &mut self.voices {
            if v.active && !v.is_drum && !v.releasing {
                v.releasing = true;
                v.sustained_release_pending = false;
                v.release_elapsed = 0;
                v.release_start_env = v.last_env.max(0.01);
            }
        }
    }

    pub fn reset_controllers_all(&mut self) {
        self.channel_expression = [127; MAX_FX_BUSES];
        self.channel_sustain = [false; MAX_FX_BUSES];
        self.pitch_bend_semitones = [0.0; MAX_FX_BUSES];
        self.smoothed_bend = [0.0; MAX_FX_BUSES];
        self.all_notes_off();
    }

    pub fn has_active_bus(&self, bus: u8) -> bool {
        let bus_u8 = (bus as usize % MAX_FX_BUSES) as u8;
        self.voices.iter().any(|v| v.active && v.bus == bus_u8)
    }

    /// Renders active Studio 808 voices for `bus` into `left` and `right` (additive).
    /// Returns `true` if any voice on `bus` was active during this block.
    #[inline]
    pub fn render_bus_stereo(
        &mut self,
        bus: u8,
        left: &mut [f32],
        right: &mut [f32],
        sample_rate: f32,
    ) -> bool {
        let bus_idx = (bus as usize) % MAX_FX_BUSES;
        let bus_u8 = bus_idx as u8;
        if !self.has_active_bus(bus_u8) {
            return false;
        }

        let frames = left.len().min(right.len());
        let sr = sample_rate.max(8_000.0);
        let expr = (self.channel_expression[bus_idx] as f32) / 127.0;
        let bend_target = self.pitch_bend_semitones[bus_idx];
        let bend_smooth_coeff = 1.0 - (-1.0 / (0.008 * sr)).exp();

        for i in 0..frames {
            self.smoothed_bend[bus_idx] +=
                (bend_target - self.smoothed_bend[bus_idx]) * bend_smooth_coeff;
            let bend_ratio = 2.0f32.powf(self.smoothed_bend[bus_idx] / 12.0);
            let noise = self.next_noise();

            let mut sum_l = 0.0f32;
            let mut sum_r = 0.0f32;

            for v in &mut self.voices {
                if !v.active || v.bus != bus_u8 {
                    continue;
                }
                if v.samples_elapsed >= v.max_duration_samples {
                    v.active = false;
                    continue;
                }

                let sample = if v.is_drum {
                    render_trap_drum_sample(v, sr, noise)
                } else if v.program == STUDIO_SPICCATO_STRINGS_PROGRAM {
                    render_spiccato_string_sample(v, sr, bend_ratio, noise)
                } else {
                    render_808_sub_sample(v, sr, bend_ratio)
                };

                v.samples_elapsed += 1;
                let s = if s_valid(sample) { sample } else { 0.0 };
                let gain = v.velocity * if v.is_drum { 1.0 } else { expr };
                let pan = v.pan.clamp(-1.0, 1.0);
                let gl = ((1.0 - pan) * 0.5).sqrt() * std::f32::consts::SQRT_2;
                let gr = ((1.0 + pan) * 0.5).sqrt() * std::f32::consts::SQRT_2;
                sum_l += s * gain * gl;
                sum_r += s * gain * gr;
            }

            left[i] += sum_l;
            right[i] += sum_r;
        }
        true
    }
}

#[inline]
fn s_valid(x: f32) -> bool {
    x.is_finite()
}

fn trap_drum_duration_sec(note: u8) -> f32 {
    match note {
        35 | 36 => 0.30, // Punchy Trap Kick
        38 | 40 => 0.16, // Tight Trap Snare
        39 => 0.18,      // Crisp Trap Clap
        42 | 44 => 0.065, // Closed Hi-Hat
        46 => 0.28,      // Open Hi-Hat
        49 | 57 => 0.90, // Crash
        37 => 0.055,     // Rimshot
        48 | 50 => 0.22, // Hi Tom
        45 | 47 => 0.26, // Mid Tom
        41 | 43 => 0.32, // Floor Tom
        54 | 70 => 0.085, // Shaker
        _ => 0.16,
    }
}

/// 6-oscillator inharmonic TR-808 metallic hat/cymbal core.
#[inline]
fn metal_cluster(v: &mut StudioVoice, sr: f32, pitch_scale: f32) -> f32 {
    const RATIOS: [f32; 6] = [205.3, 304.4, 369.6, 522.7, 540.0, 800.0];
    let mut sum = 0.0f32;
    for (p, &f) in v.metal_phases.iter_mut().zip(RATIOS.iter()) {
        *p += TAU * (f * pitch_scale) / sr;
        if *p >= TAU {
            *p -= TAU;
        }
        sum += if *p < PI { 1.0 } else { -1.0 };
    }
    sum * (1.0 / 6.0)
}

#[inline]
fn render_trap_drum_sample(v: &mut StudioVoice, sr: f32, noise: f32) -> f32 {
    let t_sec = v.samples_elapsed as f32 / sr;
    let t_norm = v.samples_elapsed as f32 / v.max_duration_samples.max(1) as f32;

    let env_choke = if v.choking {
        if v.release_elapsed >= v.release_samples {
            v.active = false;
            return 0.0;
        }
        let rt = v.release_elapsed as f32 / v.release_samples as f32;
        v.release_elapsed += 1;
        1.0 - rt
    } else {
        1.0
    };

    match v.note {
        // Trap/808 Kick: 2.5ms click transient + fast 165->47 Hz sweep + warm saturated sub body
        35 | 36 => {
            let pitch_env = (-t_sec / 0.025).exp();
            let freq = 47.0 + 118.0 * pitch_env;
            v.phase += TAU * freq / sr;
            if v.phase >= TAU {
                v.phase -= TAU;
            }
            let atk = (t_sec / 0.0012).min(1.0);
            let sub_env = atk * (-t_sec / 0.095).exp();
            let click_env = (-t_sec / 0.0025).exp();
            let click = (noise * 0.50 + (v.phase * 3.5).sin() * 0.50) * click_env * 0.38;
            let body = (v.phase.sin() * sub_env * 1.40).tanh() * 0.78;
            v.last_env = sub_env;
            (body + click) * 0.40
        }
        // Tight woody Trap Snare: 225->165 Hz body + crisp 2.2 kHz HP crack
        38 | 40 => {
            let body_freq = 165.0 + 60.0 * (-t_sec / 0.014).exp();
            v.phase += TAU * body_freq / sr;
            if v.phase >= TAU {
                v.phase -= TAU;
            }
            let body = v.phase.sin() * (-t_sec / 0.024).exp() * 0.54;
            let bright_noise = v.hp_l.process(noise);
            let crack = bright_noise * (-t_sec / 0.042).exp() * 0.72;
            v.last_env = (-t_sec / 0.042).exp();
            ((body + crack) * 1.15).tanh() * 0.34
        }
        // Crisp Trap Hand Clap: tight 3-burst micro-delays (0, 8, 16 ms) + airy 1.65 kHz tail
        39 => {
            let ms = t_sec * 1000.0;
            let env = if ms < 8.0 {
                (-ms / 4.2).exp()
            } else if ms < 16.0 {
                0.90 * (-(ms - 8.0) / 4.5).exp()
            } else if ms < 24.0 {
                0.96 * (-(ms - 16.0) / 4.8).exp()
            } else {
                (-(ms - 24.0) / 38.0).exp()
            };
            let hp = v.hp_l.process(noise);
            let shaped = v.lp_l.process(hp, 0.58);
            v.last_env = env;
            (shaped * env * 1.40).tanh() * 0.30
        }
        // Silky Modern Trap Closed Hi-Hat (82% HPF white noise + 18% subtle metallic shimmer)
        42 | 44 => {
            let pitch_scale = 1.0 + v.variation * 0.02 + v.velocity * 0.015;
            let src = noise * 0.82 + metal_cluster(v, sr, pitch_scale) * 0.18;
            let hp = v.hp_l.process(src);
            let silky = v.lp_l.process(hp, 0.65);
            let decay_sec = 0.012 + v.velocity * 0.010;
            let env = (t_sec / 0.0007).min(1.0) * (-t_sec / decay_sec).exp();
            v.last_env = env;
            silky * env * 0.11
        }
        // Silky Open Hi-Hat (chokeable by closed hat)
        46 => {
            let src = noise * 0.80 + metal_cluster(v, sr, 0.98) * 0.20;
            let hp = v.hp_l.process(src);
            let silky = v.lp_l.process(hp, 0.68);
            let env = (t_sec / 0.0012).min(1.0) * (-t_sec / 0.095).exp() * env_choke;
            v.last_env = env;
            silky * env * 0.12
        }
        // Crash Cymbal
        49 | 57 => {
            let metal = metal_cluster(v, sr, 0.72) * 0.42 + noise * 0.58;
            let crisp = v.hp_l.process(metal);
            let env = (t_sec / 0.003).min(1.0) * (-t_sec / 0.32).exp();
            v.last_env = env;
            crisp * env * 0.34
        }
        // Rimshot
        37 => {
            v.phase += TAU * 920.0 / sr;
            if v.phase >= TAU {
                v.phase -= TAU;
            }
            let click = (v.phase.sin() + (v.phase * 2.3).sin() * 0.45) * (-t_sec / 0.012).exp();
            v.last_env = (-t_sec / 0.015).exp();
            click * 0.42
        }
        // 808 Toms
        41 | 43 | 45 | 47 | 48 | 50 => {
            let base = match v.note {
                48 | 50 => 132.0,
                45 | 47 => 98.0,
                _ => 72.0,
            };
            let freq = base + base * 0.85 * (-t_sec / 0.032).exp();
            v.phase += TAU * freq / sr;
            if v.phase >= TAU {
                v.phase -= TAU;
            }
            let env = (-t_sec / 0.095).exp();
            v.last_env = env;
            (v.phase.sin() * env * 1.2).tanh() * 0.62
        }
        // Shaker
        54 | 70 => {
            let hp = v.hp_l.process(noise);
            let env = (t_norm * PI).sin().max(0.0);
            v.last_env = env;
            hp * env * 0.25
        }
        _ => {
            v.phase += TAU * 280.0 / sr;
            if v.phase >= TAU {
                v.phase -= TAU;
            }
            let env = (-t_sec / 0.045).exp();
            v.last_env = env;
            (v.phase.sin() * 0.6 + noise * 0.4) * env * 0.36
        }
    }
}

/// Fast-attack Studio Spiccato / Marcato String voice (3 detuned saws + rosin bow transient + body LP).
#[inline]
fn render_spiccato_string_sample(
    v: &mut StudioVoice,
    sr: f32,
    bend_ratio: f32,
    noise: f32,
) -> f32 {
    let t_sec = v.samples_elapsed as f32 / sr;

    let env = if v.releasing {
        if v.release_elapsed >= v.release_samples {
            v.active = false;
            return 0.0;
        }
        let rt = v.release_elapsed as f32 / v.release_samples.max(1) as f32;
        v.release_elapsed += 1;
        v.release_start_env * (1.0 - rt)
    } else {
        let atk = (t_sec / 0.014).min(1.0);
        let sustain_decay = 0.42 + 0.58 * (-t_sec / 0.55).exp();
        let e = atk * sustain_decay;
        v.last_env = e;
        e
    };

    // 3 detuned sawtooth oscillators (-6, 0, +6 cents)
    let f0 = (v.base_freq_hz * bend_ratio).clamp(40.0, sr * 0.42);
    let f_lo = f0 * 0.99654; // ~ -6 cents
    let f_hi = f0 * 1.00347; // ~ +6 cents

    v.phase += f0 / sr;
    if v.phase >= 1.0 {
        v.phase -= 1.0;
    }
    v.metal_phases[0] += f_lo / sr;
    if v.metal_phases[0] >= 1.0 {
        v.metal_phases[0] -= 1.0;
    }
    v.metal_phases[1] += f_hi / sr;
    if v.metal_phases[1] >= 1.0 {
        v.metal_phases[1] -= 1.0;
    }

    let saw0 = v.phase * 2.0 - 1.0;
    let saw1 = v.metal_phases[0] * 2.0 - 1.0;
    let saw2 = v.metal_phases[1] * 2.0 - 1.0;
    let rosin = noise * (-t_sec / 0.018).exp() * 0.08;
    let raw = (saw0 * 0.40 + saw1 * 0.30 + saw2 * 0.30) + rosin;

    // Warm string-body lowpass cutoff scaled by velocity & pitch (1,800..3,200 Hz)
    let cutoff = (1_800.0 + v.velocity * 950.0 + (f0 - 220.0).max(0.0) * 0.65).clamp(1_600.0, 3_400.0);
    let coeff = (1.0 - (-TAU * cutoff / sr).exp()).clamp(0.04, 0.72);
    let body = v.lp_l.process(raw, coeff);
    body * env * 0.22
}

#[inline]
fn render_808_sub_sample(v: &mut StudioVoice, sr: f32, bend_ratio: f32) -> f32 {
    let t_sec = v.samples_elapsed as f32 / sr;

    let env = if v.releasing {
        if v.release_elapsed >= v.release_samples {
            v.active = false;
            return 0.0;
        }
        let rt = v.release_elapsed as f32 / v.release_samples.max(1) as f32;
        v.release_elapsed += 1;
        v.release_start_env * (1.0 - rt)
    } else {
        let atk = (t_sec / 0.004).min(1.0);
        let sustain_decay = 0.25 + 0.75 * (-t_sec / 1.45).exp();
        let e = atk * sustain_decay;
        v.last_env = e;
        e
    };

    // Subtle punchy +22 Hz pitch attack over 16 ms + smooth 14-bit PitchBend glide
    let pitch_attack_hz = 22.0 * (-t_sec / 0.016).exp();
    let freq = (v.base_freq_hz * bend_ratio + pitch_attack_hz).clamp(24.0, 420.0);
    v.phase += TAU * freq / sr;
    if v.phase >= TAU {
        v.phase -= TAU;
    }

    // Pure sine fundamental + subtle 2nd/3rd harmonics via soft tanh saturation
    let sub = v.phase.sin();
    let h2 = (v.phase * 2.0).sin() * 0.14;
    let h3 = (v.phase * 3.0).sin() * 0.05;
    let drive = 1.2 + 0.9 * v.velocity;
    let norm = 1.0 / drive.tanh();
    ((sub + h2 + h3) * drive).tanh() * norm * env * 0.30
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trap_drum_voices_render_finite_audible_stereo_audio() {
        let sr = 48_000.0;
        for note in [36u8, 38, 39, 42, 46, 49, 37, 45, 70] {
            let mut synth = Studio808Synth::new();
            synth.note_on(0, note, 112, STUDIO_TRAP_DRUMS_PROGRAM, true, sr);
            let mut l = vec![0.0f32; 4096];
            let mut r = vec![0.0f32; 4096];
            assert!(synth.render_bus_stereo(0, &mut l, &mut r, sr));
            assert!(l.iter().all(|s| s.is_finite()));
            assert!(r.iter().all(|s| s.is_finite()));
            let peak = l
                .iter()
                .chain(r.iter())
                .fold(0.0f32, |a, &x| a.max(x.abs()));
            assert!(
                peak > 0.025,
                "trap drum note {note} too quiet (peak={peak})"
            );
        }
    }

    #[test]
    fn closed_hi_hat_chokes_open_hi_hat_on_same_bus() {
        let sr = 48_000.0;
        let mut synth = Studio808Synth::new();
        synth.note_on(0, 46, 110, STUDIO_TRAP_DRUMS_PROGRAM, true, sr);
        let mut l = vec![0.0f32; 1024];
        let mut r = vec![0.0f32; 1024];
        synth.render_bus_stereo(0, &mut l, &mut r, sr);

        synth.note_on(0, 42, 110, STUDIO_TRAP_DRUMS_PROGRAM, true, sr);
        let open_choking = synth
            .voices
            .iter()
            .any(|v| v.active && v.note == 46 && v.choking);
        assert!(open_choking, "expected open hat 46 to enter choking state");
    }

    #[test]
    fn sub_808_tracks_pitch_bend_and_expression_without_nan() {
        let sr = 48_000.0;
        let mut synth = Studio808Synth::new();
        synth.note_on(1, 33, 115, STUDIO_808_BASS_PROGRAM, false, sr); // A1 = 55 Hz
        synth.pitch_bend(1, 16_383); // +2 semitones
        synth.control_change(1, 11, 90);
        let mut l = vec![0.0f32; 4096];
        let mut r = vec![0.0f32; 4096];
        assert!(synth.render_bus_stereo(1, &mut l, &mut r, sr));
        assert!(l.iter().all(|s| s.is_finite()));
        assert!(r.iter().all(|s| s.is_finite()));
        let peak = l.iter().fold(0.0f32, |a, &x| a.max(x.abs()));
        assert!(peak > 0.12, "expected strong 808 sub output, got {peak}");

        // Release note cleanly
        synth.note_off(1, 33);
        let mut tail_l = vec![0.0f32; 4096];
        let mut tail_r = vec![0.0f32; 4096];
        synth.render_bus_stereo(1, &mut tail_l, &mut tail_r, sr);
        assert!(!synth.has_active_bus(1), "808 should finish release cleanly");
    }

    #[test]
    fn spiccato_strings_render_polyphonic_finite_stereo_and_release() {
        let sr = 48_000.0;
        let mut synth = Studio808Synth::new();
        // C# minor triad (polyphonic on same bus)
        synth.note_on(2, 61, 108, STUDIO_SPICCATO_STRINGS_PROGRAM, false, sr);
        synth.note_on(2, 64, 104, STUDIO_SPICCATO_STRINGS_PROGRAM, false, sr);
        synth.note_on(2, 68, 100, STUDIO_SPICCATO_STRINGS_PROGRAM, false, sr);
        let active_count = synth.voices.iter().filter(|v| v.active && v.bus == 2).count();
        assert_eq!(active_count, 3, "expected 3 polyphonic spiccato voices");

        let mut l = vec![0.0f32; 4096];
        let mut r = vec![0.0f32; 4096];
        assert!(synth.render_bus_stereo(2, &mut l, &mut r, sr));
        assert!(l.iter().all(|s| s.is_finite()));
        assert!(r.iter().all(|s| s.is_finite()));
        let peak = l.iter().chain(r.iter()).fold(0.0f32, |a, &x| a.max(x.abs()));
        assert!(peak > 0.08, "expected audible spiccato strings, got {peak}");

        synth.note_off(2, 61);
        synth.note_off(2, 64);
        synth.note_off(2, 68);
        let mut tail_l = vec![0.0f32; 8192];
        let mut tail_r = vec![0.0f32; 8192];
        synth.render_bus_stereo(2, &mut tail_l, &mut tail_r, sr);
        assert!(!synth.has_active_bus(2), "spiccato voices should finish 105ms release");
    }
}
