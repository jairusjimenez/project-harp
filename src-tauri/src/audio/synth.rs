//! Zero-allocation 32-voice polyphonic ADSR fallback synthesizer.
//! Provides distinct, musical timbres across all beginner General MIDI categories
//! (Drums, Piano, Acoustic Guitar, Electric Guitar, Bass, Strings, Brass, Pluck, Choir, Synth)
//! whenever no external `.sf2` SoundFont file is loaded yet.

use crate::audio::fx::MAX_FX_BUSES;
use std::f32::consts::TAU;

pub const MAX_VOICES: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimbreFamily {
    Drum,
    Piano,
    AcousticGuitar,
    ElectricGuitar,
    Bass,
    Strings,
    Brass,
    Pluck,
    Choir,
    Synth,
}

pub fn program_to_timbre(program: u8, is_drum: bool) -> TimbreFamily {
    if is_drum {
        return TimbreFamily::Drum;
    }
    match program {
        0..=7 => TimbreFamily::Piano,
        8..=15 => TimbreFamily::Pluck,    // Celesta, Music Box, Vibraphone, Marimba
        16..=23 => TimbreFamily::Choir,   // Organ / Accordion sustained warmth
        24..=26 => TimbreFamily::AcousticGuitar,
        27..=31 => TimbreFamily::ElectricGuitar,
        32..=39 => TimbreFamily::Bass,
        40..=44 | 48..=51 => TimbreFamily::Strings,
        45..=47 => TimbreFamily::Pluck,   // Pizzicato, Harp, Timpani
        52..=55 => TimbreFamily::Choir,   // Choir Aahs, Voice Oohs, Synth Voice
        56..=79 => TimbreFamily::Brass,   // Brass, Horns, Winds, Reeds
        104..=111 => TimbreFamily::Pluck, // Sitar/Oud, Banjo, Koto, Kalimba
        _ => TimbreFamily::Synth,
    }
}

#[derive(Clone, Copy)]
struct Voice {
    active: bool,
    releasing: bool,
    sustained_release_pending: bool,
    channel: u8,
    note: u8,
    program: u8,
    timbre: TimbreFamily,
    velocity: f32,
    phase: f32,
    phase2: f32,
    freq_hz: f32,
    samples_elapsed: u32,
    release_elapsed: u32,
    release_samples: u32,
    release_start_env: f32,
    last_env: f32,
    max_duration_samples: u32,
    age: u64,
}

impl Voice {
    const fn empty() -> Self {
        Self {
            active: false,
            releasing: false,
            sustained_release_pending: false,
            channel: 0,
            note: 60,
            program: 0,
            timbre: TimbreFamily::Piano,
            velocity: 0.0,
            phase: 0.0,
            phase2: 0.0,
            freq_hz: 440.0,
            samples_elapsed: 0,
            release_elapsed: 0,
            release_samples: 4800,
            release_start_env: 0.0,
            last_env: 0.0,
            max_duration_samples: 48_000,
            age: 0,
        }
    }
}

pub struct FallbackSynth {
    voices: [Voice; MAX_VOICES],
    channel_expression: [u8; MAX_FX_BUSES],
    channel_sustain: [bool; MAX_FX_BUSES],
    noise_state: u32,
    trigger_counter: u64,
}

impl FallbackSynth {
    pub fn new() -> Self {
        Self {
            voices: [Voice::empty(); MAX_VOICES],
            channel_expression: [127; MAX_FX_BUSES],
            channel_sustain: [false; MAX_FX_BUSES],
            noise_state: 0x1357_9BDF,
            trigger_counter: 0,
        }
    }

    pub fn note_on(
        &mut self,
        channel: u8,
        note: u8,
        velocity_midi: u8,
        program: u8,
        is_drum: bool,
        sample_rate: f32,
    ) {
        if velocity_midi == 0 {
            self.note_off(channel, note);
            return;
        }

        self.trigger_counter = self.trigger_counter.wrapping_add(1);
        let timbre = program_to_timbre(program, is_drum);
        let velocity = (velocity_midi as f32 / 127.0).clamp(0.05, 1.0);

        // Retrigger same (channel, note) for melodic voices, or pick an empty/oldest slot.
        let mut slot = None;
        if timbre != TimbreFamily::Drum {
            for (i, v) in self.voices.iter().enumerate() {
                if v.active && v.channel == channel && v.note == note {
                    slot = Some(i);
                    break;
                }
            }
        }
        let slot = slot.unwrap_or_else(|| {
            let mut best = 0usize;
            let mut oldest_age = u64::MAX;
            for (i, v) in self.voices.iter().enumerate() {
                if !v.active {
                    return i;
                }
                if v.age < oldest_age {
                    oldest_age = v.age;
                    best = i;
                }
            }
            best
        });

        let (freq_hz, release_sec, max_dur_sec) = match timbre {
            TimbreFamily::Drum => {
                let dur = drum_duration_sec(note);
                (drum_base_freq(note), 0.02, dur)
            }
            TimbreFamily::Piano => (midi_to_hz(note), 0.14, 3.2),
            TimbreFamily::AcousticGuitar => (midi_to_hz(note), 0.14, 2.4),
            TimbreFamily::ElectricGuitar => (midi_to_hz(note), 0.12, 3.5),
            TimbreFamily::Bass => (midi_to_hz(note), 0.09, 3.8),
            TimbreFamily::Strings => (midi_to_hz(note), 0.28, 6.0),
            TimbreFamily::Brass => (midi_to_hz(note), 0.18, 5.2),
            TimbreFamily::Pluck => (midi_to_hz(note), 0.16, 2.2),
            TimbreFamily::Choir => (midi_to_hz(note), 0.34, 6.5),
            TimbreFamily::Synth => (midi_to_hz(note), 0.16, 5.0),
        };

        self.voices[slot] = Voice {
            active: true,
            releasing: false,
            sustained_release_pending: false,
            channel,
            note,
            program,
            timbre,
            velocity,
            phase: 0.0,
            phase2: 0.0,
            freq_hz,
            samples_elapsed: 0,
            release_elapsed: 0,
            release_samples: (sample_rate * release_sec).max(1.0) as u32,
            release_start_env: 0.0,
            last_env: 0.0,
            max_duration_samples: (sample_rate * max_dur_sec).max(1.0) as u32,
            age: self.trigger_counter,
        };
    }

    pub fn note_off(&mut self, channel: u8, note: u8) {
        let bus = (channel as usize) % MAX_FX_BUSES;
        let sustained = self.channel_sustain[bus];
        for v in &mut self.voices {
            if v.active
                && !v.releasing
                && v.timbre != TimbreFamily::Drum
                && v.channel == channel
                && v.note == note
            {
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

    pub fn control_change(&mut self, channel: u8, controller: u8, value: u8) {
        let bus = (channel as usize) % MAX_FX_BUSES;
        let val = value.min(127);
        match controller {
            11 => {
                self.channel_expression[bus] = val;
            }
            64 => {
                let down = val >= 64;
                self.channel_sustain[bus] = down;
                if !down {
                    for v in &mut self.voices {
                        if v.active
                            && !v.releasing
                            && v.sustained_release_pending
                            && v.channel == bus as u8
                        {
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

    pub fn reset_controllers_all(&mut self) {
        self.channel_expression = [127; MAX_FX_BUSES];
        self.channel_sustain = [false; MAX_FX_BUSES];
        for v in &mut self.voices {
            if v.active && !v.releasing && v.sustained_release_pending {
                v.releasing = true;
                v.sustained_release_pending = false;
                v.release_elapsed = 0;
                v.release_start_env = v.last_env.max(0.01);
            }
        }
    }

    #[cfg(test)]
    pub fn debug_channel_expression(&self, channel: u8) -> u8 {
        self.channel_expression[(channel as usize) % MAX_FX_BUSES]
    }

    #[cfg(test)]
    pub fn debug_channel_sustain(&self, channel: u8) -> bool {
        self.channel_sustain[(channel as usize) % MAX_FX_BUSES]
    }

    pub fn all_notes_off(&mut self) {
        for v in &mut self.voices {
            if v.active && !v.releasing && v.timbre != TimbreFamily::Drum {
                v.releasing = true;
                v.sustained_release_pending = false;
                v.release_elapsed = 0;
                v.release_start_env = v.last_env.max(0.01);
            }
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

    /// Mix one mono sample across all active fallback voices.
    #[inline]
    pub fn next_sample(&mut self, sample_rate: f32) -> f32 {
        let mut sum = 0.0f32;
        let noise = self.next_noise();

        for v in &mut self.voices {
            if !v.active {
                continue;
            }
            if v.samples_elapsed >= v.max_duration_samples {
                v.active = false;
                continue;
            }

            let sample = match v.timbre {
                TimbreFamily::Drum => render_gm_drum(v, sample_rate, noise),
                _ => render_melodic_adsr(v, sample_rate),
            };

            let expr = if v.timbre == TimbreFamily::Drum {
                1.0
            } else {
                self.channel_expression[(v.channel as usize) % MAX_FX_BUSES] as f32 / 127.0
            };

            v.samples_elapsed += 1;
            sum += sample * v.velocity * expr;
        }

        sum
    }

    /// Render only voices belonging to `channel` (0..15) into `left` and `right`,
    /// returning `true` if at least one voice on that channel contributed audio.
    #[inline]
    pub fn render_channel_block(
        &mut self,
        channel: u8,
        left: &mut [f32],
        right: &mut [f32],
        sample_rate: f32,
    ) -> bool {
        let frames = left.len().min(right.len());
        let mut any_active = false;
        for v in &self.voices {
            if v.active && v.channel == channel {
                any_active = true;
                break;
            }
        }
        if !any_active {
            return false;
        }

        let bus_expr = self.channel_expression[(channel as usize) % MAX_FX_BUSES] as f32 / 127.0;

        for i in 0..frames {
            let mut sum = 0.0f32;
            let noise = self.next_noise();
            for v in &mut self.voices {
                if !v.active || v.channel != channel {
                    continue;
                }
                if v.samples_elapsed >= v.max_duration_samples {
                    v.active = false;
                    continue;
                }
                let sample = match v.timbre {
                    TimbreFamily::Drum => render_gm_drum(v, sample_rate, noise),
                    _ => render_melodic_adsr(v, sample_rate),
                };
                let expr = if v.timbre == TimbreFamily::Drum {
                    1.0
                } else {
                    bus_expr
                };
                v.samples_elapsed += 1;
                sum += sample * v.velocity * expr;
            }
            left[i] += sum;
            right[i] += sum;
        }
        true
    }

    #[cfg(test)]
    pub fn active_voice_count(&self) -> usize {
        self.voices.iter().filter(|v| v.active).count()
    }
}

impl Default for FallbackSynth {
    fn default() -> Self {
        Self::new()
    }
}

fn drum_duration_sec(note: u8) -> f32 {
    match note {
        36 | 35 => 0.30, // Kick
        38 | 40 => 0.20, // Snare
        42 | 44 => 0.06, // Closed Hat
        46 => 0.30,      // Open Hat
        39 => 0.21,      // Clap
        49 | 57 => 0.72, // Crash
        48 | 50 => 0.23, // Tom 1 (Hi-Mid)
        45 | 47 => 0.26, // Tom 2 (Low-Mid)
        43 | 41 => 0.30, // Floor Tom
        37 => 0.055,     // Rimshot
        51 | 59 => 0.45, // Ride
        70 | 54 => 0.09, // Shaker / Tambourine
        _ => 0.18,
    }
}

fn drum_base_freq(note: u8) -> f32 {
    match note {
        36 | 35 => 150.0,
        38 | 40 => 195.0,
        48 | 50 => 210.0,
        45 | 47 => 160.0,
        43 | 41 => 125.0,
        37 => 820.0,
        _ => 320.0,
    }
}

#[inline]
fn render_gm_drum(v: &mut Voice, sample_rate: f32, noise: f32) -> f32 {
    let t = v.samples_elapsed as f32 / v.max_duration_samples as f32;
    match v.note {
        // Kick (GM 35/36)
        35 | 36 => {
            let pitch_env = (-t * 14.0).exp();
            let freq = 46.0 + 135.0 * pitch_env;
            v.phase += TAU * freq / sample_rate;
            if v.phase > TAU {
                v.phase -= TAU;
            }
            let amp = (-t * 5.0).exp();
            let click = (-t * 45.0).exp() * noise * 0.24;
            (v.phase.sin() * amp + click) * 0.68
        }
        // Snare (GM 38/40)
        38 | 40 => {
            let body_freq = 185.0 * (0.75 + 0.25 * (-t * 12.0).exp());
            v.phase += TAU * body_freq / sample_rate;
            if v.phase > TAU {
                v.phase -= TAU;
            }
            let body = v.phase.sin() * (-t * 11.0).exp() * 0.44;
            let wire = noise * (-t * 7.2).exp() * 0.48;
            (body + wire) * 0.65
        }
        // Closed Hi-Hat (GM 42/44)
        42 | 44 => {
            v.phase += TAU * 6200.0 / sample_rate;
            if v.phase > TAU {
                v.phase -= TAU;
            }
            let metallic = noise * 0.72 + (v.phase.sin() * (v.phase * 1.47).sin()) * 0.28;
            metallic * (-t * 9.0).exp() * 0.34
        }
        // Open Hi-Hat (GM 46)
        46 => {
            v.phase += TAU * 5400.0 / sample_rate;
            if v.phase > TAU {
                v.phase -= TAU;
            }
            let metallic = noise * 0.74 + (v.phase.sin() * (v.phase * 1.39).sin()) * 0.26;
            metallic * (-t * 4.4).exp() * 0.32
        }
        // Hand Clap (GM 39)
        39 => {
            let ms = (v.samples_elapsed as f32 / sample_rate) * 1000.0;
            let burst = if ms < 10.0 {
                1.0
            } else if ms < 22.0 {
                0.85
            } else if ms < 34.0 {
                0.95
            } else {
                (-(ms - 34.0) / 55.0).exp()
            };
            noise * burst * 0.44
        }
        // Crash Cymbal (GM 49/57)
        49 | 57 => {
            v.phase += TAU * 4100.0 / sample_rate;
            if v.phase > TAU {
                v.phase -= TAU;
            }
            let shimmer = noise * 0.76 + (v.phase.sin() * (v.phase * 1.618).sin()) * 0.24;
            shimmer * (-t * 3.6).exp() * 0.30
        }
        // Tom 1 / Hi-Mid Tom (GM 48/50)
        48 | 50 => {
            let freq = 118.0 + 100.0 * (-t * 10.0).exp();
            v.phase += TAU * freq / sample_rate;
            if v.phase > TAU {
                v.phase -= TAU;
            }
            v.phase.sin() * (-t * 5.6).exp() * 0.58
        }
        // Tom 2 / Low-Mid Tom (GM 45/47)
        45 | 47 => {
            let freq = 86.0 + 80.0 * (-t * 10.0).exp();
            v.phase += TAU * freq / sample_rate;
            if v.phase > TAU {
                v.phase -= TAU;
            }
            v.phase.sin() * (-t * 5.4).exp() * 0.60
        }
        // Floor Tom (GM 41/43)
        41 | 43 => {
            let freq = 64.0 + 62.0 * (-t * 9.0).exp();
            v.phase += TAU * freq / sample_rate;
            if v.phase > TAU {
                v.phase -= TAU;
            }
            v.phase.sin() * (-t * 5.0).exp() * 0.62
        }
        // Rimshot (GM 37)
        37 => {
            v.phase += TAU * 820.0 / sample_rate;
            if v.phase > TAU {
                v.phase -= TAU;
            }
            let tone = v.phase.sin() + (v.phase * 2.1).sin() * 0.38;
            tone * (-t * 10.0).exp() * 0.40
        }
        // Ride Cymbal (GM 51/59)
        51 | 59 => {
            v.phase += TAU * 2850.0 / sample_rate;
            if v.phase > TAU {
                v.phase -= TAU;
            }
            let bell = (v.phase.sin() * (v.phase * 1.53).sin()) * 0.45 + noise * 0.55;
            bell * (-t * 4.8).exp() * 0.28
        }
        // Shaker / Tambourine (GM 54/70)
        54 | 70 => {
            let env = (t * std::f32::consts::PI).sin().max(0.0);
            noise * env * 0.24
        }
        // Generic percussion fallback
        _ => {
            v.phase += TAU * v.freq_hz / sample_rate;
            if v.phase > TAU {
                v.phase -= TAU;
            }
            (v.phase.sin() * 0.5 + noise * 0.25) * (-t * 8.0).exp() * 0.40
        }
    }
}

#[inline]
fn render_melodic_adsr(v: &mut Voice, sample_rate: f32) -> f32 {
    let elapsed_sec = v.samples_elapsed as f32 / sample_rate;

    // Compute sustained envelope (or smooth release envelope after note_off).
    let env = if v.releasing {
        if v.release_elapsed >= v.release_samples {
            v.active = false;
            return 0.0;
        }
        let rt = v.release_elapsed as f32 / v.release_samples as f32;
        v.release_elapsed += 1;
        v.release_start_env * (1.0 - rt) * (1.0 - rt)
    } else {
        let e = match v.timbre {
            TimbreFamily::Piano => {
                let atk = (elapsed_sec / 0.004).min(1.0);
                let dec = 0.28 + 0.72 * (-elapsed_sec * 1.8).exp();
                atk * dec
            }
            TimbreFamily::AcousticGuitar => {
                let atk = (elapsed_sec / 0.003).min(1.0);
                let dec = (-elapsed_sec * 2.1).exp();
                atk * dec
            }
            TimbreFamily::ElectricGuitar => {
                let atk = (elapsed_sec / 0.004).min(1.0);
                let dec = 0.35 + 0.65 * (-elapsed_sec * 1.4).exp();
                atk * dec
            }
            TimbreFamily::Bass => {
                let atk = (elapsed_sec / 0.005).min(1.0);
                let dec = 0.58 + 0.42 * (-elapsed_sec * 2.2).exp();
                atk * dec
            }
            TimbreFamily::Strings => {
                let atk = (elapsed_sec / 0.065).min(1.0);
                atk * 0.85
            }
            TimbreFamily::Brass => {
                // Warm brass swell with sustained punch
                let atk = (elapsed_sec / 0.042).min(1.0);
                let dec = 0.78 + 0.22 * (-elapsed_sec * 2.4).exp();
                atk * dec
            }
            TimbreFamily::Pluck => {
                // Crisp harp / celesta / ethnic pluck decay
                let atk = (elapsed_sec / 0.002).min(1.0);
                let dec = (-elapsed_sec * 2.8).exp();
                atk * dec
            }
            TimbreFamily::Choir => {
                // Smooth cathedral choir / pad swell
                let atk = (elapsed_sec / 0.095).min(1.0);
                atk * 0.82
            }
            TimbreFamily::Synth | TimbreFamily::Drum => {
                let atk = (elapsed_sec / 0.008).min(1.0);
                let dec = 0.70 + 0.30 * (-elapsed_sec * 3.0).exp();
                atk * dec
            }
        };
        v.last_env = e;
        e
    };

    v.phase += TAU * v.freq_hz / sample_rate;
    if v.phase > TAU {
        v.phase -= TAU;
    }

    let bright = (-elapsed_sec * 5.0).exp();

    let raw = match v.timbre {
        TimbreFamily::Piano => {
            let s1 = v.phase.sin();
            let s2 = (v.phase * 2.0).sin() * 0.34 * (0.3 + 0.7 * bright);
            let s3 = (v.phase * 3.0).sin() * 0.14 * bright;
            (s1 + s2 + s3) * 0.30
        }
        TimbreFamily::AcousticGuitar => {
            let s1 = v.phase.sin();
            let s2 = (v.phase * 2.0).sin() * 0.44 * bright;
            let s3 = (v.phase * 3.0).sin() * 0.24 * bright;
            let s4 = (v.phase * 4.0).sin() * 0.12 * bright;
            (s1 + s2 + s3 + s4) * 0.26
        }
        TimbreFamily::ElectricGuitar => {
            let s1 = v.phase.sin();
            let s2 = (v.phase * 2.0).sin() * 0.38;
            let s3 = (v.phase * 3.0).sin() * 0.22 * (0.4 + 0.6 * bright);
            let drive = if v.program >= 29 { 2.4 } else { 1.2 };
            ((s1 + s2 + s3) * drive).tanh() * 0.26
        }
        TimbreFamily::Bass => {
            let sub = v.phase.sin();
            let h2 = (v.phase * 2.0).sin() * 0.36 * (0.35 + 0.65 * bright);
            let h3 = (v.phase * 3.0).sin() * 0.12 * bright;
            (sub + h2 + h3) * 0.36
        }
        TimbreFamily::Strings => {
            // Dual slightly detuned oscillators for lush ensemble warmth
            v.phase2 += TAU * (v.freq_hz * 1.0035) / sample_rate;
            if v.phase2 > TAU {
                v.phase2 -= TAU;
            }
            let a = v.phase.sin() + (v.phase * 2.0).sin() * 0.30 + (v.phase * 3.0).sin() * 0.14;
            let b = v.phase2.sin() + (v.phase2 * 2.0).sin() * 0.28;
            (a + b) * 0.16
        }
        TimbreFamily::Brass => {
            // Warm filtered brass saw-harmonic stack with gentle brightness bloom
            v.phase2 += TAU * (v.freq_hz * 1.0022) / sample_rate;
            if v.phase2 > TAU {
                v.phase2 -= TAU;
            }
            let bloom = (elapsed_sec / 0.06).min(1.0);
            let h = v.phase.sin()
                + (v.phase * 2.0).sin() * (0.50 * (0.45 + 0.55 * bloom))
                + (v.phase * 3.0).sin() * (0.34 * bloom)
                + (v.phase * 4.0).sin() * (0.20 * bloom)
                + (v.phase * 5.0).sin() * (0.11 * bloom)
                + v.phase2.sin() * 0.45;
            (h * 0.85).tanh() * 0.24
        }
        TimbreFamily::Pluck => {
            // Shimmering harp / oud / celesta pluck with fast upper-harmonic decay
            let s1 = v.phase.sin();
            let s2 = (v.phase * 2.0).sin() * 0.48 * bright;
            let s3 = (v.phase * 3.0).sin() * 0.28 * bright * bright;
            let s5 = (v.phase * 5.0).sin() * 0.14 * bright * bright;
            (s1 + s2 + s3 + s5) * 0.28
        }
        TimbreFamily::Choir => {
            // Soft detuned vowel-like choir / pad (fundamental + gentle 2nd/3rd)
            v.phase2 += TAU * (v.freq_hz * 0.9965) / sample_rate;
            if v.phase2 > TAU {
                v.phase2 -= TAU;
            }
            let a = v.phase.sin() + (v.phase * 2.0).sin() * 0.22 + (v.phase * 3.0).sin() * 0.08;
            let b = v.phase2.sin() + (v.phase2 * 2.0).sin() * 0.20;
            (a + b) * 0.18
        }
        TimbreFamily::Synth | TimbreFamily::Drum => {
            // Crisp band-limited saw/square-ish synth voice
            v.phase2 += TAU * (v.freq_hz * 1.004) / sample_rate;
            if v.phase2 > TAU {
                v.phase2 -= TAU;
            }
            let saw1 = v.phase.sin()
                + (v.phase * 2.0).sin() * 0.42
                + (v.phase * 3.0).sin() * 0.24
                + (v.phase * 4.0).sin() * 0.12;
            let saw2 = v.phase2.sin() + (v.phase2 * 2.0).sin() * 0.35;
            (saw1 + saw2) * 0.17
        }
    };

    raw * env
}

pub fn midi_to_hz(midi: u8) -> f32 {
    440.0 * 2.0f32.powf((midi as f32 - 69.0) / 12.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn midi_a4_is_440_hz() {
        assert!((midi_to_hz(69) - 440.0).abs() < 0.001);
        assert!((midi_to_hz(60) - 261.6256).abs() < 0.01);
    }

    #[test]
    fn melodic_note_sustains_while_held_and_decays_after_note_off() {
        let sr = 48_000.0;
        let mut synth = FallbackSynth::new();
        // Synth lead (program 80) sustains cleanly while held
        synth.note_on(0, 60, 100, 80, false, sr);

        // Hold for 0.4s -> should still be actively sustaining
        let mut hold_tail_peak = 0.0f32;
        for i in 0..19_200 {
            let s = synth.next_sample(sr);
            assert!(s.is_finite());
            if i > 16_000 {
                hold_tail_peak = hold_tail_peak.max(s.abs());
            }
        }
        assert!(
            hold_tail_peak > 0.05,
            "expected sustained output while held, got {hold_tail_peak}"
        );
        assert_eq!(synth.active_voice_count(), 1);

        // Release and render 0.25s -> voice should cleanly deactivate
        synth.note_off(0, 60);
        for _ in 0..12_000 {
            let s = synth.next_sample(sr);
            assert!(s.is_finite());
        }
        assert_eq!(
            synth.active_voice_count(),
            0,
            "expected voice to finish release and deactivate after note_off"
        );
    }

    #[test]
    fn all_gm_categories_and_drum_notes_render_audible_audio() {
        let sr = 48_000.0;
        let melodic_programs = [0u8, 10, 24, 27, 33, 46, 48, 52, 61, 80, 104];
        for prog in melodic_programs {
            let mut synth = FallbackSynth::new();
            synth.note_on(0, 52, 100, prog, false, sr);
            let mut peak = 0.0f32;
            for _ in 0..4800 {
                let s = synth.next_sample(sr);
                assert!(s.is_finite());
                peak = peak.max(s.abs());
            }
            assert!(peak > 0.03, "program {prog} produced too quiet peak {peak}");
        }

        let drum_notes = [36u8, 38, 42, 46, 39, 49, 48, 45];
        for note in drum_notes {
            let mut synth = FallbackSynth::new();
            synth.note_on(9, note, 110, 0, true, sr);
            let mut peak = 0.0f32;
            for _ in 0..3000 {
                let s = synth.next_sample(sr);
                assert!(s.is_finite());
                peak = peak.max(s.abs());
            }
            assert!(peak > 0.03, "drum note {note} produced too quiet peak {peak}");
        }
    }
}
