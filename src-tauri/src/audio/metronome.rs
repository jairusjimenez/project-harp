//! Sample-accurate synthesized metronome click generator.
//! Runs entirely inside the real-time audio callback with zero heap allocations.

use std::f32::consts::TAU;

pub struct MetronomeVoice {
    active: bool,
    phase: f32,
    freq_hz: f32,
    samples_elapsed: u32,
    duration_samples: u32,
    gain: f32,
}

impl MetronomeVoice {
    pub fn new() -> Self {
        Self {
            active: false,
            phase: 0.0,
            freq_hz: 1000.0,
            samples_elapsed: 0,
            duration_samples: 0,
            gain: 0.0,
        }
    }

    /// Trigger a metronome click. Beat 0 of each 4/4 bar gets a brighter downbeat accent.
    pub fn trigger(&mut self, beat_index: u64, sample_rate: f32) {
        let is_downbeat = beat_index.is_multiple_of(4);
        self.active = true;
        self.phase = 0.0;
        self.samples_elapsed = 0;
        self.freq_hz = if is_downbeat { 1046.5 } else { 784.0 }; // C6 downbeat, G5 offbeat
        self.duration_samples = (sample_rate * 0.024).max(1.0) as u32; // crisp 24ms click
        self.gain = if is_downbeat { 0.42 } else { 0.28 };
    }

    /// Generate the next mono sample.
    #[inline]
    pub fn next_sample(&mut self, sample_rate: f32) -> f32 {
        if !self.active {
            return 0.0;
        }
        if self.samples_elapsed >= self.duration_samples {
            self.active = false;
            return 0.0;
        }

        let t = self.samples_elapsed as f32 / self.duration_samples as f32;
        // Fast 1ms attack + crisp exponential decay for a wooden studio click feel
        let attack = (self.samples_elapsed as f32 / (sample_rate * 0.001).max(1.0)).min(1.0);
        let decay = (-t * 6.5).exp();
        let env = attack * decay;

        let fundamental = self.phase.sin();
        let overtone = (self.phase * 2.0).sin() * 0.25 * (-t * 10.0).exp();

        self.phase += TAU * self.freq_hz / sample_rate;
        if self.phase > TAU {
            self.phase -= TAU;
        }
        self.samples_elapsed += 1;

        (fundamental + overtone) * env * self.gain
    }
}

impl Default for MetronomeVoice {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn downbeat_uses_higher_pitch_and_produces_finite_audio() {
        let sr = 48_000.0;
        let mut metro = MetronomeVoice::new();
        metro.trigger(0, sr);
        assert!(metro.freq_hz > 1000.0);

        let mut peak = 0.0f32;
        for _ in 0..2000 {
            let s = metro.next_sample(sr);
            assert!(s.is_finite());
            peak = peak.max(s.abs());
        }
        assert!(peak > 0.1, "expected audible click peak, got {peak}");
        assert!(!metro.active, "click should auto-deactivate after duration");
    }

    #[test]
    fn offbeat_uses_softer_pitch() {
        let sr = 48_000.0;
        let mut metro = MetronomeVoice::new();
        metro.trigger(1, sr);
        assert!(metro.freq_hz < 900.0);
    }
}
