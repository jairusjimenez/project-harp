//! Lock-free, sample-accurate timeline note sequencer.
//! Plays back recorded drum hits and melodic notes directly inside the real-time audio callback.

use crate::audio::clips::equal_power_fade_gain;
use crate::audio::fx::MAX_FX_BUSES;
use crate::audio::soundfont::SynthBackend;
use serde::{Deserialize, Serialize};

const MAX_ACTIVE_SEQ_NOTES: usize = 512;

/// Sorts notes in ascending `start_beat` order (in-place, zero heap allocation).
/// Must be called off the real-time audio thread before pushing into `TimelineSequencer`.
pub fn sort_scheduled_notes(notes: &mut [ScheduledNote]) {
    notes.sort_unstable_by(|a, b| {
        a.start_beat
            .total_cmp(&b.start_beat)
            .then_with(|| a.channel.cmp(&b.channel))
            .then_with(|| a.note.cmp(&b.note))
    });
}

#[inline]
fn ensure_sorted(notes: &mut [ScheduledNote]) {
    if !notes.windows(2).all(|w| w[0].start_beat <= w[1].start_beat) {
        sort_scheduled_notes(notes);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ControlEventKind {
    Cc { controller: u8, value: u8 },
    PitchBend { value: u16 },
}

impl ControlEventKind {
    #[inline]
    fn sort_key(self) -> (u8, u8, u16) {
        match self {
            // Sort CC 64 (sustain lift/re-pedal) before CC 11 / CC 1 / PitchBend at the exact same beat.
            ControlEventKind::Cc { controller, value } => {
                let prio = if controller == 64 { 0 } else { 1 };
                (prio, controller, value as u16)
            }
            ControlEventKind::PitchBend { value } => (2, 0, value),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScheduledControlEvent {
    pub channel: u8,
    pub beat: f64,
    pub kind: ControlEventKind,
}

/// Sorts control events in ascending `beat` order (in-place, zero heap allocation).
/// Must be called off the real-time audio thread before pushing into `TimelineSequencer`.
pub fn sort_scheduled_controls(controls: &mut [ScheduledControlEvent]) {
    controls.sort_unstable_by(|a, b| {
        a.beat
            .total_cmp(&b.beat)
            .then_with(|| a.channel.cmp(&b.channel))
            .then_with(|| a.kind.sort_key().cmp(&b.kind.sort_key()))
    });
}

#[inline]
fn ensure_controls_sorted(controls: &mut [ScheduledControlEvent]) {
    if !controls.windows(2).all(|w| w[0].beat <= w[1].beat) {
        sort_scheduled_controls(controls);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScheduledMidiFadeRegion {
    pub bus: u8,
    pub start_beat: f64,
    pub end_beat: f64,
    #[serde(default)]
    pub fade_in_beats: f64,
    #[serde(default)]
    pub fade_out_beats: f64,
}

/// Sorts MIDI fade regions by `(bus, start_beat)` off the RT thread.
pub fn sort_midi_fade_regions(regions: &mut [ScheduledMidiFadeRegion]) {
    regions.sort_unstable_by(|a, b| {
        a.bus
            .cmp(&b.bus)
            .then_with(|| a.start_beat.total_cmp(&b.start_beat))
            .then_with(|| a.end_beat.total_cmp(&b.end_beat))
    });
}

/// Zero-allocation per-bus equal-power fade envelope player for MIDI clips.
/// Applied to synth bus output during timeline playback and offline mixdown.
pub struct MidiFadePlayer {
    regions: Vec<ScheduledMidiFadeRegion>,
    bus_has_regions: [bool; MAX_FX_BUSES],
}

impl MidiFadePlayer {
    pub fn new() -> Self {
        Self {
            regions: Vec::new(),
            bus_has_regions: [false; MAX_FX_BUSES],
        }
    }

    pub fn replace_regions(
        &mut self,
        mut regions: Vec<ScheduledMidiFadeRegion>,
    ) -> Vec<ScheduledMidiFadeRegion> {
        sort_midi_fade_regions(&mut regions);
        self.bus_has_regions = [false; MAX_FX_BUSES];
        for r in &regions {
            let bus = (r.bus as usize) % MAX_FX_BUSES;
            self.bus_has_regions[bus] = true;
        }
        std::mem::replace(&mut self.regions, regions)
    }

    /// Multiplies `left`/`right` in-place by the active clip fade gain for `bus`.
    /// When a preceding clip on `bus` faded out (`fade_out_beats > 1e-4`), the gap
    /// after it stays at `0.0` so synth release tails do not pop back up to unity.
    #[inline]
    pub fn apply_bus_chunk(
        &self,
        bus: u8,
        start_beat: f64,
        step_beat: f64,
        left: &mut [f32],
        right: &mut [f32],
    ) {
        self.apply_bus_chunk_ex(bus, start_beat, step_beat, None, false, left, right);
    }

    /// Extended chunk fade processor supporting mid-chunk transport loop wrapping
    /// (`loop_bounds = Some((loop_start, loop_end))`) and live-monitoring passthrough
    /// (`allow_gap_monitoring = true` keeps post-fade-out gaps at unity so live notes
    /// played during transport playback remain audible).
    #[inline]
    #[allow(clippy::too_many_arguments)]
    pub fn apply_bus_chunk_ex(
        &self,
        bus: u8,
        start_beat: f64,
        step_beat: f64,
        loop_bounds: Option<(f64, f64)>,
        allow_gap_monitoring: bool,
        left: &mut [f32],
        right: &mut [f32],
    ) {
        let bus_idx = (bus as usize) % MAX_FX_BUSES;
        if !self.bus_has_regions[bus_idx] || self.regions.is_empty() {
            return;
        }
        let frames = left.len().min(right.len());
        let target_bus = bus_idx as u8;

        for i in 0..frames {
            let raw_beat = start_beat + step_beat * (i as f64);
            let beat = if let Some((ls, le)) = loop_bounds {
                if le > ls && raw_beat >= le {
                    ls + (raw_beat - ls).rem_euclid(le - ls)
                } else {
                    raw_beat
                }
            } else {
                raw_beat
            };
            let mut in_region = false;
            let mut active_gain = 0.0f32;
            let mut latest_end_beat = f64::NEG_INFINITY;
            let mut prev_had_fade_out = false;

            for r in &self.regions {
                let r_bus = (r.bus as usize % MAX_FX_BUSES) as u8;
                if r_bus != target_bus {
                    continue;
                }
                if beat >= r.start_beat && beat <= r.end_beat {
                    let g = equal_power_fade_gain(
                        beat - r.start_beat,
                        r.end_beat - r.start_beat,
                        r.fade_in_beats,
                        r.fade_out_beats,
                    );
                    if !in_region || g > active_gain {
                        active_gain = g;
                    }
                    in_region = true;
                } else if r.end_beat < beat {
                    let has_fo = r.fade_out_beats > 1e-4;
                    if r.end_beat > latest_end_beat + 1e-6 {
                        latest_end_beat = r.end_beat;
                        prev_had_fade_out = has_fo;
                    } else if (r.end_beat - latest_end_beat).abs() <= 1e-6 {
                        prev_had_fade_out = prev_had_fade_out && has_fo;
                    }
                } else if r.start_beat > beat {
                    break;
                }
            }

            let gain = if in_region {
                active_gain
            } else if prev_had_fade_out && !allow_gap_monitoring {
                0.0
            } else {
                1.0
            };

            if (gain - 1.0).abs() > 1e-6 {
                left[i] *= gain;
                right[i] *= gain;
            }
        }
    }
}

impl Default for MidiFadePlayer {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScheduledNote {
    pub channel: u8,
    #[serde(default)]
    pub bank: u16,
    pub program: u8,
    pub is_drum: bool,
    pub note: u8,
    pub velocity: u8,
    pub start_beat: f64,
    pub duration_beats: f64,
}

#[derive(Clone, Copy)]
struct ActiveSeqNote {
    active: bool,
    channel: u8,
    note: u8,
    end_beat: f64,
    seq_order: u64,
}

impl ActiveSeqNote {
    const fn empty() -> Self {
        Self {
            active: false,
            channel: 0,
            note: 0,
            end_beat: 0.0,
            seq_order: 0,
        }
    }
}

pub struct TimelineSequencer {
    notes: Vec<ScheduledNote>,
    max_duration_beats: f64,
    controls: Vec<ScheduledControlEvent>,
    active: [ActiveSeqNote; MAX_ACTIVE_SEQ_NOTES],
    next_seq_order: u64,
}

impl TimelineSequencer {
    pub fn new() -> Self {
        Self {
            notes: Vec::new(),
            max_duration_beats: 0.0,
            controls: Vec::new(),
            active: [ActiveSeqNote::empty(); MAX_ACTIVE_SEQ_NOTES],
            next_seq_order: 1,
        }
    }

    pub fn replace_notes(&mut self, mut notes: Vec<ScheduledNote>) -> Vec<ScheduledNote> {
        ensure_sorted(&mut notes);
        self.max_duration_beats = notes
            .iter()
            .map(|n| {
                if n.duration_beats.is_finite() {
                    n.duration_beats.max(0.0625)
                } else {
                    0.0625
                }
            })
            .fold(0.0f64, f64::max);
        std::mem::replace(&mut self.notes, notes)
    }

    pub fn replace_controls(
        &mut self,
        mut controls: Vec<ScheduledControlEvent>,
    ) -> Vec<ScheduledControlEvent> {
        ensure_controls_sorted(&mut controls);
        std::mem::replace(&mut self.controls, controls)
    }

    /// Resets all MIDI controllers and replays the latest `CC 1`, `CC 11`, `CC 64`, and
    /// `PitchBend` on each bus occurring at or before `target_beat` (zero heap allocations).
    pub fn chase_controls_to(&self, target_beat: f64, backend: &mut SynthBackend) {
        backend.reset_controllers_all();
        if self.controls.is_empty() {
            return;
        }
        let upper = self.controls.partition_point(|c| c.beat <= target_beat);
        let mut last_cc1: [Option<u8>; MAX_FX_BUSES] = [None; MAX_FX_BUSES];
        let mut last_cc11: [Option<u8>; MAX_FX_BUSES] = [None; MAX_FX_BUSES];
        let mut last_cc64: [Option<u8>; MAX_FX_BUSES] = [None; MAX_FX_BUSES];
        let mut last_bend: [Option<u16>; MAX_FX_BUSES] = [None; MAX_FX_BUSES];

        for ev in &self.controls[..upper] {
            let bus = (ev.channel as usize) % MAX_FX_BUSES;
            match ev.kind {
                ControlEventKind::Cc { controller: 1, value } => last_cc1[bus] = Some(value),
                ControlEventKind::Cc { controller: 11, value } => last_cc11[bus] = Some(value),
                ControlEventKind::Cc { controller: 64, value } => last_cc64[bus] = Some(value),
                ControlEventKind::Cc { .. } => {}
                ControlEventKind::PitchBend { value } => last_bend[bus] = Some(value),
            }
        }

        for bus in 0..MAX_FX_BUSES {
            let ch = bus as u8;
            if let Some(v) = last_cc64[bus] {
                backend.control_change(ch, 64, v);
            }
            if let Some(v) = last_cc11[bus] {
                backend.control_change(ch, 11, v);
            }
            if let Some(v) = last_cc1[bus] {
                backend.control_change(ch, 1, v);
            }
            if let Some(v) = last_bend[bus] {
                backend.pitch_bend(ch, v);
            }
        }
    }

    /// Replace scheduled notes and release any currently sounding notes that are no longer
    /// present/covering `current_beat` (e.g. deleted note or deleted track during playback).
    /// Returns the previous note vector so the caller can drop it off the RT thread.
    pub fn replace_notes_with_release(
        &mut self,
        mut notes: Vec<ScheduledNote>,
        current_beat: f64,
        backend: &mut SynthBackend,
    ) -> Vec<ScheduledNote> {
        ensure_sorted(&mut notes);
        let max_dur = notes
            .iter()
            .map(|n| {
                if n.duration_beats.is_finite() {
                    n.duration_beats.max(0.0625)
                } else {
                    0.0625
                }
            })
            .fold(0.0f64, f64::max);
        self.max_duration_beats = max_dur;
        let old = std::mem::replace(&mut self.notes, notes);
        let upper = self.notes.partition_point(|n| n.start_beat <= current_beat);
        let earliest = (current_beat - max_dur).max(0.0);
        let lower = self.notes[..upper].partition_point(|n| n.start_beat < earliest);
        let active_window = &self.notes[lower..upper];
        for slot in &mut self.active {
            if !slot.active {
                continue;
            }
            let mut max_end: Option<f64> = None;
            for n in active_window {
                if n.is_drum
                    || ((n.channel as usize % MAX_FX_BUSES) as u8) != slot.channel
                    || n.note != slot.note
                {
                    continue;
                }
                let dur = if n.duration_beats.is_finite() {
                    n.duration_beats.max(0.0625)
                } else {
                    0.0625
                };
                let end = n.start_beat + dur;
                if end > current_beat {
                    max_end = Some(match max_end {
                        Some(prev) => prev.max(end),
                        None => end,
                    });
                }
            }
            if let Some(new_end) = max_end {
                slot.end_beat = new_end;
            } else {
                backend.note_off(slot.channel, slot.note);
                slot.active = false;
            }
        }
        old
    }

    /// Release all currently sounding sequenced notes and reset controllers (called on Pause, Stop, or Seek).
    pub fn stop_all(&mut self, backend: &mut SynthBackend) {
        for slot in &mut self.active {
            if slot.active {
                backend.note_off(slot.channel, slot.note);
                slot.active = false;
            }
        }
        backend.reset_controllers_all();
    }

    /// Advance the sequencer across the half-open interval `[prev_beat, curr_beat)`.
    /// When `just_started` is true, notes and controls sitting right on `prev_beat` fire immediately.
    pub fn process_window(
        &mut self,
        prev_beat: f64,
        curr_beat: f64,
        just_started: bool,
        sample_rate: f32,
        backend: &mut SynthBackend,
    ) {
        // 1. Fire note-offs for any active sequenced notes whose end_beat has arrived.
        for slot in &mut self.active {
            if slot.active && curr_beat >= slot.end_beat {
                backend.note_off(slot.channel, slot.note);
                slot.active = false;
            }
        }

        let start_bound = if just_started {
            prev_beat - 1e-4
        } else {
            prev_beat
        };

        // 2. Fire MIDI CC & PitchBend events in `[start_bound, curr_beat)` BEFORE note-ons
        // so CC 11 expression / CC 64 sustain at the exact same beat take effect on attack.
        if !self.controls.is_empty() {
            let ctrl_lo = self.controls.partition_point(|c| c.beat < start_bound);
            for c in &self.controls[ctrl_lo..] {
                if c.beat >= curr_beat {
                    break;
                }
                let ch = (c.channel as usize % MAX_FX_BUSES) as u8;
                match c.kind {
                    ControlEventKind::Cc { controller, value } => {
                        backend.control_change(ch, controller, value);
                    }
                    ControlEventKind::PitchBend { value } => {
                        backend.pitch_bend(ch, value);
                    }
                }
            }
        }

        // 3. Fire note-ons for scheduled notes whose start_beat falls inside this slice.
        // `self.notes` is sorted ascending by `start_beat`, so `partition_point` jumps in O(log N).
        let lo = self.notes.partition_point(|n| n.start_beat < start_bound);
        for n in &self.notes[lo..] {
            if n.start_beat >= curr_beat {
                break;
            }

            let ch = (n.channel as usize % MAX_FX_BUSES) as u8;
            backend.note_on(ch, n.note, n.velocity, n.bank, n.program, n.is_drum, sample_rate);

            if !n.is_drum {
                let end_beat = n.start_beat + n.duration_beats.max(0.0625);
                let order = self.next_seq_order;
                self.next_seq_order = self.next_seq_order.wrapping_add(1);
                track_active(&mut self.active, ch, n.note, end_beat, order, backend);
            }
        }
    }
}

impl Default for TimelineSequencer {
    fn default() -> Self {
        Self::new()
    }
}

fn track_active(
    active: &mut [ActiveSeqNote; MAX_ACTIVE_SEQ_NOTES],
    channel: u8,
    note: u8,
    end_beat: f64,
    seq_order: u64,
    backend: &mut SynthBackend,
) {
    // Update existing entry if retriggered on same channel+note
    for slot in active.iter_mut() {
        if slot.active && slot.channel == channel && slot.note == note {
            slot.end_beat = end_beat;
            slot.seq_order = seq_order;
            return;
        }
    }
    // Otherwise insert into first free slot
    for slot in active.iter_mut() {
        if !slot.active {
            *slot = ActiveSeqNote {
                active: true,
                channel,
                note,
                end_beat,
                seq_order,
            };
            return;
        }
    }
    // All slots full: evict the oldest active voice cleanly with note_off so no voice ever sticks.
    let mut oldest_idx = 0usize;
    let mut oldest_order = u64::MAX;
    for (i, slot) in active.iter().enumerate() {
        if slot.seq_order < oldest_order {
            oldest_order = slot.seq_order;
            oldest_idx = i;
        }
    }
    let evicted = active[oldest_idx];
    backend.note_off(evicted.channel, evicted.note);
    active[oldest_idx] = ActiveSeqNote {
        active: true,
        channel,
        note,
        end_beat,
        seq_order,
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sequencer_triggers_and_releases_note_at_exact_beats() {
        let sr = 48_000.0;
        let mut seq = TimelineSequencer::new();
        let mut backend = SynthBackend::fallback();

        seq.replace_notes(vec![ScheduledNote {
            channel: 0,
            bank: 0,
            program: 80, // Synth lead
            is_drum: false,
            note: 60,
            velocity: 100,
            start_beat: 0.0,
            duration_beats: 1.0,
        }]);

        // Start playback at beat 0.0 -> note should trigger immediately
        seq.process_window(0.0, 0.05, true, sr, &mut backend);
        assert!(seq.active.iter().any(|s| s.active && s.note == 60));

        let mut left = vec![0.0f32; 512];
        let mut right = vec![0.0f32; 512];
        backend.render_stereo(&mut left, &mut right, sr);
        let peak = left.iter().fold(0.0f32, |acc, &x| acc.max(x.abs()));
        assert!(peak > 0.05, "expected sequenced note audio, got {peak}");

        // Cross beat 1.0 -> active slot should release cleanly
        seq.process_window(0.95, 1.02, false, sr, &mut backend);
        assert!(
            !seq.active.iter().any(|s| s.active),
            "expected sequenced note to release at beat 1.0"
        );
    }

    #[test]
    fn stop_all_releases_all_active_sequenced_notes() {
        let sr = 48_000.0;
        let mut seq = TimelineSequencer::new();
        let mut backend = SynthBackend::fallback();

        seq.replace_notes(vec![ScheduledNote {
            channel: 1,
            bank: 0,
            program: 0,
            is_drum: false,
            note: 64,
            velocity: 100,
            start_beat: 0.0,
            duration_beats: 4.0,
        }]);

        seq.process_window(0.0, 0.05, true, sr, &mut backend);
        assert!(seq.active.iter().any(|s| s.active));

        seq.stop_all(&mut backend);
        assert!(!seq.active.iter().any(|s| s.active));
    }

    #[test]
    fn overflow_evicts_oldest_active_note_cleanly() {
        let sr = 48_000.0;
        let mut seq = TimelineSequencer::new();
        let mut backend = SynthBackend::fallback();

        // Schedule 520 distinct (channel, note) pairs (> MAX_ACTIVE_SEQ_NOTES = 512)
        let mut notes = Vec::new();
        for i in 0..520u32 {
            notes.push(ScheduledNote {
                channel: (i / 128) as u8,
                bank: 0,
                program: 0,
                is_drum: false,
                note: (i % 128) as u8,
                velocity: 90,
                start_beat: 0.0,
                duration_beats: 4.0,
            });
        }
        seq.replace_notes(notes);
        seq.process_window(0.0, 0.05, true, sr, &mut backend);

        let active_count = seq.active.iter().filter(|s| s.active).count();
        assert_eq!(active_count, MAX_ACTIVE_SEQ_NOTES);
        // The earliest 8 notes (ch 0, notes 0..8) should have been evicted.
        assert!(!seq.active.iter().any(|s| s.active && s.channel == 0 && s.note == 0));
        // The latest note (ch 4, note 7) should be tracked.
        assert!(seq.active.iter().any(|s| s.active && s.channel == 4 && s.note == 7));

        seq.stop_all(&mut backend);
        assert!(!seq.active.iter().any(|s| s.active));
    }

    #[test]
    fn binary_search_handles_unsorted_dense_notes_accurately() {
        let sr = 48_000.0;
        let mut seq = TimelineSequencer::new();
        let mut backend = SynthBackend::fallback();

        // Feed 3,000 notes in reverse order (mimics full-song multi-track MIDI)
        let mut notes = Vec::with_capacity(3000);
        for i in (0..3000u32).rev() {
            notes.push(ScheduledNote {
                channel: (i % 6) as u8,
                bank: 0,
                program: 48,
                is_drum: false,
                note: (48 + (i % 24)) as u8,
                velocity: 90,
                start_beat: (i as f64) * 0.25,
                duration_beats: 0.2,
            });
        }
        seq.replace_notes(notes);

        // Beat 100.0 corresponds to i=400 -> channel 4, note 48 + (400 % 24) = 64
        seq.process_window(99.95, 100.05, false, sr, &mut backend);
        assert!(
            seq.active.iter().any(|s| s.active && s.channel == 4 && s.note == 64),
            "expected note at beat 100.0 to fire via partition_point"
        );
    }

    #[test]
    fn sequencer_chases_expression_and_sustain_on_seek_and_resets_on_stop() {
        let sr = 48_000.0;
        let mut seq = TimelineSequencer::new();
        let mut backend = SynthBackend::fallback();

        seq.replace_notes(vec![ScheduledNote {
            channel: 0,
            bank: 0,
            program: 48,
            is_drum: false,
            note: 60,
            velocity: 100,
            start_beat: 0.0,
            duration_beats: 1.0,
        }]);
        seq.replace_controls(vec![
            ScheduledControlEvent {
                channel: 0,
                beat: 0.0,
                kind: ControlEventKind::Cc {
                    controller: 64,
                    value: 127,
                },
            },
            ScheduledControlEvent {
                channel: 0,
                beat: 0.5,
                kind: ControlEventKind::Cc {
                    controller: 11,
                    value: 48,
                },
            },
        ]);

        // Trigger note with sustain ON: after end_beat=1.0, voice must still be audible until sustain lifts
        seq.process_window(0.0, 0.25, true, sr, &mut backend);
        seq.process_window(0.9, 1.1, false, sr, &mut backend);
        let (mut l, mut r) = (vec![0.0f32; 512], vec![0.0f32; 512]);
        backend.render_stereo(&mut l, &mut r, sr);
        let sustained_peak = l.iter().fold(0.0f32, |a, &x| a.max(x.abs()));
        assert!(
            sustained_peak > 0.02,
            "CC 64 sustain should hold note past note_off, got {sustained_peak}"
        );

        // Stop must lift sustain & restore CC 11 to 127
        seq.stop_all(&mut backend);
        assert_eq!(backend.debug_channel_expression(0), 127);
        assert!(!backend.debug_channel_sustain(0));

        // Seeking to beat 0.75 must chase CC 11 = 48 and CC 64 = ON
        seq.chase_controls_to(0.75, &mut backend);
        assert_eq!(backend.debug_channel_expression(0), 48);
        assert!(backend.debug_channel_sustain(0));
    }

    #[test]
    fn replace_notes_with_release_updates_end_beat_for_resized_active_note() {
        let sr = 48_000.0;
        let mut seq = TimelineSequencer::new();
        let mut backend = SynthBackend::fallback();

        // 1. Shortening a currently sustaining note updates end_beat immediately
        seq.replace_notes(vec![ScheduledNote {
            channel: 0,
            bank: 0,
            program: 0,
            is_drum: false,
            note: 60,
            velocity: 100,
            start_beat: 0.0,
            duration_beats: 4.0,
        }]);
        seq.process_window(0.0, 1.0, true, sr, &mut backend);
        assert!(seq.active.iter().any(|s| s.active && s.channel == 0 && s.note == 60));

        let _old = seq.replace_notes_with_release(
            vec![ScheduledNote {
                channel: 0,
                bank: 0,
                program: 0,
                is_drum: false,
                note: 60,
                velocity: 100,
                start_beat: 0.0,
                duration_beats: 2.0,
            }],
            1.0,
            &mut backend,
        );
        seq.process_window(1.0, 2.1, false, sr, &mut backend);
        assert!(
            !seq.active.iter().any(|s| s.active && s.channel == 0 && s.note == 60),
            "shortened active note should release at beat 2.0 instead of beat 4.0"
        );

        // 2. Extending a currently sustaining note keeps it sounding past its original end_beat
        seq.stop_all(&mut backend);
        seq.replace_notes(vec![ScheduledNote {
            channel: 0,
            bank: 0,
            program: 0,
            is_drum: false,
            note: 60,
            velocity: 100,
            start_beat: 0.0,
            duration_beats: 2.0,
        }]);
        seq.process_window(0.0, 1.0, true, sr, &mut backend);
        let _old = seq.replace_notes_with_release(
            vec![ScheduledNote {
                channel: 0,
                bank: 0,
                program: 0,
                is_drum: false,
                note: 60,
                velocity: 100,
                start_beat: 0.0,
                duration_beats: 4.0,
            }],
            1.0,
            &mut backend,
        );
        seq.process_window(1.0, 2.5, false, sr, &mut backend);
        assert!(
            seq.active.iter().any(|s| s.active && s.channel == 0 && s.note == 60),
            "extended active note should remain active past beat 2.0 until beat 4.0"
        );
    }

    #[test]
    fn midi_fade_player_applies_equal_power_ramps_and_holds_zero_after_fade_out() {
        let mut fades = MidiFadePlayer::new();
        fades.replace_regions(vec![
            ScheduledMidiFadeRegion {
                bus: 0,
                start_beat: 0.0,
                end_beat: 4.0,
                fade_in_beats: 1.0,
                fade_out_beats: 1.0,
            },
            ScheduledMidiFadeRegion {
                bus: 0,
                start_beat: 6.0,
                end_beat: 8.0,
                fade_in_beats: 0.0,
                fade_out_beats: 0.0,
            },
        ]);

        // 1. Fade-in at beat 0.0 -> near zero
        let (mut l, mut r) = ([1.0f32; 4], [1.0f32; 4]);
        fades.apply_bus_chunk(0, 0.0, 0.01, &mut l, &mut r);
        assert!(l[0].abs() < 1e-4, "expected 0.0 at start of fade-in, got {}", l[0]);

        // 2. Mid-clip at beat 2.0 -> unity
        let (mut l_mid, mut r_mid) = ([1.0f32; 4], [1.0f32; 4]);
        fades.apply_bus_chunk(0, 2.0, 0.01, &mut l_mid, &mut r_mid);
        assert!((l_mid[0] - 1.0).abs() < 1e-5);

        // 3. Fade-out at beat 3.5 -> ~sin(PI/4)
        let (mut l_fo, mut r_fo) = ([1.0f32; 4], [1.0f32; 4]);
        fades.apply_bus_chunk(0, 3.5, 0.01, &mut l_fo, &mut r_fo);
        let expected = std::f32::consts::FRAC_PI_4.sin();
        assert!((l_fo[0] - expected).abs() < 1e-3, "got {}", l_fo[0]);

        // 4. Post-fade-out gap (beat 4.5) must stay at 0.0 so release tail does not pop back up
        let (mut l_gap, mut r_gap) = ([1.0f32; 4], [1.0f32; 4]);
        fades.apply_bus_chunk(0, 4.5, 0.01, &mut l_gap, &mut r_gap);
        assert!(l_gap[0].abs() < 1e-5, "expected 0.0 in post-fade gap, got {}", l_gap[0]);

        // 5. Second clip has fade_out_beats == 0.0 -> gap after beat 8.0 stays unity (1.0)
        let (mut l_after, mut r_after) = ([1.0f32; 4], [1.0f32; 4]);
        fades.apply_bus_chunk(0, 8.5, 0.01, &mut l_after, &mut r_after);
        assert!(
            (l_after[0] - 1.0).abs() < 1e-5,
            "expected unity after non-faded clip, got {}",
            l_after[0]
        );
    }

    #[test]
    fn midi_fade_player_uses_latest_end_beat_for_nested_regions() {
        let mut fades = MidiFadePlayer::new();
        fades.replace_regions(vec![
            ScheduledMidiFadeRegion {
                bus: 0,
                start_beat: 0.0,
                end_beat: 16.0,
                fade_in_beats: 0.0,
                fade_out_beats: 0.0,
            },
            ScheduledMidiFadeRegion {
                bus: 0,
                start_beat: 2.0,
                end_beat: 4.0,
                fade_in_beats: 0.5,
                fade_out_beats: 1.0,
            },
        ]);

        // After beat 16.0, the latest-ending region is [0, 16] (fade_out == 0.0),
        // NOT the nested [2, 4] clip! So post-16.0 release tail must stay at 1.0.
        let (mut l, mut r) = ([1.0f32; 4], [1.0f32; 4]);
        fades.apply_bus_chunk(0, 16.5, 0.01, &mut l, &mut r);
        assert!(
            (l[0] - 1.0).abs() < 1e-5,
            "expected unity after [0, 16] with nested [2, 4] fade-out, got {}",
            l[0]
        );
    }

    #[test]
    fn midi_fade_player_wraps_loop_boundaries_mid_chunk() {
        let mut fades = MidiFadePlayer::new();
        // Clip spans [0.0, 4.0] with fade-out only (no fade-in), so at beat 0.0 gain is 1.0,
        // while at beat 3.99 gain is near 0.0 and past 4.0 without wrapping would stay 0.0.
        fades.replace_regions(vec![ScheduledMidiFadeRegion {
            bus: 0,
            start_beat: 0.0,
            end_beat: 4.0,
            fade_in_beats: 0.0,
            fade_out_beats: 1.0,
        }]);

        let (mut l, mut r) = ([1.0f32; 4], [1.0f32; 4]);
        // Beats: 3.98, 3.99, 4.00 (wraps -> 0.00), 4.01 (wraps -> 0.01)
        fades.apply_bus_chunk_ex(0, 3.98, 0.01, Some((0.0, 4.0)), false, &mut l, &mut r);
        assert!(l[0] < 0.05, "pre-wrap beat 3.98 should be near 0.0, got {}", l[0]);
        assert!(
            (l[2] - 1.0).abs() < 1e-4,
            "wrapped frame at beat 4.00->0.00 should be unity, got {}",
            l[2]
        );
        assert!(
            (l[3] - 1.0).abs() < 1e-4,
            "wrapped frame at beat 4.01->0.01 should be unity, got {}",
            l[3]
        );
    }

    #[test]
    fn midi_fade_player_allows_live_monitoring_in_post_fade_gap() {
        let mut fades = MidiFadePlayer::new();
        fades.replace_regions(vec![ScheduledMidiFadeRegion {
            bus: 0,
            start_beat: 0.0,
            end_beat: 4.0,
            fade_in_beats: 0.0,
            fade_out_beats: 1.0,
        }]);

        // Without live monitoring, post-fade-out gap holds 0.0
        let (mut l_seq, mut r_seq) = ([1.0f32; 4], [1.0f32; 4]);
        fades.apply_bus_chunk_ex(0, 5.0, 0.01, None, false, &mut l_seq, &mut r_seq);
        assert!(l_seq[0].abs() < 1e-5);

        // With live monitoring active, post-fade-out gap passes audio at unity (1.0)
        let (mut l_live, mut r_live) = ([1.0f32; 4], [1.0f32; 4]);
        fades.apply_bus_chunk_ex(0, 5.0, 0.01, None, true, &mut l_live, &mut r_live);
        assert!(
            (l_live[0] - 1.0).abs() < 1e-5,
            "expected unity during live monitoring in post-fade gap, got {}",
            l_live[0]
        );
    }
}
