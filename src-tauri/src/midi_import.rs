//! Pure-Rust Standard MIDI File (`.mid`) parser, AI-transcription post-processor,
//! drum-fusion engine, and `.mid` exporter powered by `midly`.
//!
//! Cross-platform (compiles identically on Windows/macOS/Linux desktop and Android/iOS mobile).

use crate::audio::analysis::{midi_to_label, TranscribedNote};
use crate::audio::dynamics::{
    generate_cc11_expression_curve, shape_note_velocity, AudioDynamicsEnvelope,
};
use crate::audio::sequencer::ControlEventKind;
use crate::audio::studio_synth::{HARP_STUDIO_SYNTH_BANK, STUDIO_SPICCATO_STRINGS_PROGRAM};
use midly::{
    Format, Header, MetaMessage, MidiMessage, Smf, Timing, Track as MidlyTrack, TrackEvent,
    TrackEventKind,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::Path;

const EXPORT_TPQ: u16 = 480;

/// Options controlling how parsed MIDI tracks are aligned and cleaned up.
#[derive(Debug, Clone)]
pub struct MidiPostProcessOptions {
    /// If `Some(bpm)`, converts MIDI timestamps from seconds to beats at `bpm`
    /// (ideal for AI engines like `YourMT3+` and `ADTOF` whose seconds match the audio).
    /// If `None`, preserves the MIDI file's own musical tempo & beat structure.
    pub target_bpm: Option<f32>,
    /// Shift all note timestamps earlier by `first_downbeat_sec` so Bar 1 lands on Beat 0.
    pub first_downbeat_sec: f64,
    /// Minimum melodic note duration in milliseconds (drops short AI glitches).
    pub min_note_duration_ms: f64,
    /// Near-duplicate pitch dedup window in milliseconds.
    pub dedup_window_ms: f64,
    /// Drop sparse ghost tracks with fewer than this many notes (unless all tracks are sparse).
    pub min_track_notes: usize,
    /// When no dedicated GM Bass track exists, split low foundation notes (`<= G2`)
    /// from Strings/Piano into a dedicated Bass track.
    pub smart_bass_split: bool,
    /// Optional rhythmic grid quantization in beats (e.g. `Some(0.25)` for 1/16 notes).
    pub quantize_grid_beats: Option<f64>,
}

impl Default for MidiPostProcessOptions {
    fn default() -> Self {
        Self {
            target_bpm: None,
            first_downbeat_sec: 0.0,
            min_note_duration_ms: 35.0,
            dedup_window_ms: 25.0,
            min_track_notes: 8,
            smart_bass_split: false,
            quantize_grid_beats: None,
        }
    }
}

impl MidiPostProcessOptions {
    /// Preset tuned for full-song AI transcription (`YourMT3+`).
    pub fn for_ai_transcription(bpm: f32, first_downbeat_sec: f64, smart_bass_split: bool) -> Self {
        Self {
            target_bpm: Some(bpm.clamp(40.0, 240.0)),
            first_downbeat_sec: first_downbeat_sec.max(0.0),
            min_note_duration_ms: 35.0,
            dedup_window_ms: 25.0,
            min_track_notes: 8,
            smart_bass_split,
            quantize_grid_beats: None,
        }
    }
}

fn default_track_volume() -> u8 {
    80
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscribedControlEvent {
    pub beat: f64,
    pub kind: ControlEventKind,
}

/// Recommended balanced initial `(volume: 0..100, pan: -100..100)` for imported tracks.
pub fn default_track_mix(preset: &str, slot_idx: usize) -> (u8, i8) {
    let side = if slot_idx.is_multiple_of(2) { 1 } else { -1 };
    match preset {
        "drums" => (74, 0),
        "bass" => (60, 0),
        "guitar" => (84, 18 * side),
        "piano" => (82, -12 * side),
        "strings" => (88, 16 * side),
        "brass" => (84, -8 * side),
        _ => (84, 16 * side),
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum HumanizeStyle {
    TrapPocket,
    GuitarStrum,
    PianoTouch,
    ExpressiveOrchestra,
    SubtleGroove,
}

#[inline]
fn deterministic_unit_hash(seed_a: usize, seed_b: u8, salt: u32) -> f32 {
    let mut h = (seed_a as u32)
        .wrapping_mul(2_654_435_761)
        .wrapping_add((seed_b as u32).wrapping_mul(131))
        .wrapping_add(salt.wrapping_mul(374_761_393));
    h ^= h >> 13;
    h = h.wrapping_mul(1_274_126_177);
    h ^= h >> 16;
    (h & 0xFFFF) as f32 / 65535.0
}

#[inline]
fn round_beat(beat: f64) -> f64 {
    (beat.max(0.0) * 1000.0).round() / 1000.0
}

/// Applies chord strum/roll (`span_ms`) across simultaneous notes (`<= 15 ms` apart).
fn apply_chord_strum(
    notes: &mut [TranscribedNote],
    beats_per_sec: f64,
    span_ms: f64,
    accent_top_voice: bool,
    amount: f32,
) {
    if notes.len() < 2 || amount <= 0.01 {
        return;
    }
    let sim_thresh_beats = 0.015 * beats_per_sec;
    let total_span_beats = (span_ms / 1000.0) * beats_per_sec * amount as f64;
    notes.sort_by(|a, b| {
        a.start_beat
            .total_cmp(&b.start_beat)
            .then_with(|| a.pitch.cmp(&b.pitch))
    });

    let mut i = 0usize;
    while i < notes.len() {
        let group_start = notes[i].start_beat;
        let mut j = i + 1;
        while j < notes.len() && (notes[j].start_beat - group_start) <= sim_thresh_beats {
            j += 1;
        }
        let count = j - i;
        if count >= 2 {
            // Sort chord notes by pitch low -> high
            notes[i..j].sort_by_key(|n| n.pitch);
            let max_idx = (count - 1) as f64;
            for (k, n) in notes[i..j].iter_mut().enumerate() {
                let frac = k as f64 / max_idx;
                n.start_beat = round_beat(group_start + frac * total_span_beats);
                if accent_top_voice {
                    let delta = if k == count - 1 {
                        (4.0 * amount).round() as i32
                    } else if k > 0 {
                        (-5.0 * amount).round() as i32
                    } else {
                        0
                    };
                    n.velocity = (n.velocity as i32 + delta).clamp(28, 127) as u8;
                }
            }
        }
        i = j;
    }
}

/// Applies Trap drum groove: hi-hat metric velocity wave, 32nd trap roll crescendos,
/// tight +2 ms snare/clap pocket, ±1 ms kick lock, and ±3 ms hi-hat micro-groove.
pub fn humanize_drum_notes(notes: &mut [TranscribedNote], beats_per_sec: f64, amount: f32) {
    if notes.is_empty() || amount <= 0.01 {
        return;
    }
    let amt = amount.clamp(0.0, 1.0);
    notes.sort_by(|a, b| {
        a.start_beat
            .total_cmp(&b.start_beat)
            .then_with(|| a.pitch.cmp(&b.pitch))
    });

    // 1. Detect 32nd hi-hat rolls (3+ consecutive hats with IOI < 0.19 beats) and build ascending ramp
    let hat_indices: Vec<usize> = notes
        .iter()
        .enumerate()
        .filter_map(|(idx, n)| matches!(n.pitch, 42 | 44 | 46).then_some(idx))
        .collect();
    let mut roll_ramp: HashMap<usize, f32> = HashMap::new();
    let mut r_start = 0usize;
    while r_start < hat_indices.len() {
        let mut r_end = r_start + 1;
        while r_end < hat_indices.len() {
            let prev_b = notes[hat_indices[r_end - 1]].start_beat;
            let cur_b = notes[hat_indices[r_end]].start_beat;
            if (cur_b - prev_b) < 0.19 {
                r_end += 1;
            } else {
                break;
            }
        }
        let len = r_end - r_start;
        if len >= 3 {
            let peak_vel = hat_indices[r_start..r_end]
                .iter()
                .map(|&idx| notes[idx].velocity)
                .max()
                .unwrap_or(96) as f32;
            for (k, &idx) in hat_indices[r_start..r_end].iter().enumerate() {
                let t = k as f32 / (len - 1) as f32;
                let factor = 0.55 + 0.45 * t;
                roll_ramp.insert(idx, peak_vel * factor);
            }
        }
        r_start = r_end;
    }

    // 2. Apply metric velocity wave & micro-pocket timing
    let snare_pocket_beats = 0.002 * beats_per_sec * amt as f64;
    let kick_jitter_beats = 0.001 * beats_per_sec * amt as f64;
    let hat_jitter_beats = 0.003 * beats_per_sec * amt as f64;

    for (idx, n) in notes.iter_mut().enumerate() {
        let rand_u = deterministic_unit_hash(idx, n.pitch, 1) * 2.0 - 1.0; // -1..+1
        let rand_v = deterministic_unit_hash(idx, n.pitch, 2) * 2.0 - 1.0; // -1..+1
        match n.pitch {
            42 | 44 | 46 => {
                if let Some(&target_vel) = roll_ramp.get(&idx) {
                    let blended = n.velocity as f32 * (1.0 - amt) + target_vel * amt;
                    n.velocity = (blended + rand_v * 3.0 * amt).round().clamp(30.0, 127.0) as u8;
                } else {
                    let frac = n.start_beat.rem_euclid(1.0);
                    let wave: f32 = if frac < 0.08 || frac > 0.92 {
                        1.00
                    } else if (frac - 0.5).abs() < 0.08 {
                        0.84
                    } else {
                        0.66
                    };
                    let target = n.velocity as f32 * wave;
                    let blended = n.velocity as f32 * (1.0 - amt) + target * amt;
                    n.velocity = (blended + rand_v * 5.0 * amt).round().clamp(28.0, 127.0) as u8;
                }
                n.start_beat = round_beat(n.start_beat + rand_u as f64 * hat_jitter_beats);
            }
            38..=40 => {
                n.start_beat = round_beat(n.start_beat + snare_pocket_beats);
                n.velocity = (n.velocity as f32 + rand_v * 3.0 * amt)
                    .round()
                    .clamp(40.0, 127.0) as u8;
            }
            35 | 36 => {
                n.start_beat = round_beat(n.start_beat + rand_u as f64 * kick_jitter_beats);
            }
            _ => {
                n.start_beat = round_beat(n.start_beat + rand_u as f64 * hat_jitter_beats);
                n.velocity = (n.velocity as f32 + rand_v * 4.0 * amt)
                    .round()
                    .clamp(32.0, 127.0) as u8;
            }
        }
    }
    notes.sort_by(|a, b| {
        a.start_beat
            .total_cmp(&b.start_beat)
            .then_with(|| a.pitch.cmp(&b.pitch))
    });
}

/// Applies bow-direction metric accents, ±6 ms micro-timing, and 72–95% gate-length variety
/// to Spiccato/Staccato Strings so rapid 16ths sound like real bows instead of a machine.
pub fn humanize_spiccato_strings_notes(
    notes: &mut [TranscribedNote],
    beats_per_sec: f64,
    amount: f32,
) {
    if notes.len() < 2 || amount <= 0.01 {
        return;
    }
    let amt = amount.clamp(0.0, 1.0);
    let max_shift_beats = 0.006 * beats_per_sec * amt as f64;
    for (idx, n) in notes.iter_mut().enumerate() {
        let bar_phase = n.start_beat.rem_euclid(4.0);
        let beat_phase = n.start_beat.fract();
        let vel_delta: f32 = if bar_phase < 0.08 || bar_phase > 3.92 || (bar_phase - 2.0).abs() < 0.08 {
            4.0
        } else if beat_phase < 0.08 || beat_phase > 0.92 || (beat_phase - 0.5).abs() < 0.08 {
            -4.0
        } else {
            // Up-bow off-beat 16th: -14 to -22
            -14.0 - 8.0 * deterministic_unit_hash(idx, n.pitch, 10)
        };
        let rand_t = deterministic_unit_hash(idx, n.pitch, 11) * 2.0 - 1.0;
        let gate_scale = 0.72 + 0.23 * deterministic_unit_hash(idx, n.pitch, 12);
        let blended_gate = 1.0 * (1.0 - amt) + gate_scale * amt;

        n.velocity = (n.velocity as f32 + vel_delta * amt)
            .round()
            .clamp(32.0, 122.0) as u8;
        n.start_beat = round_beat(n.start_beat + rand_t as f64 * max_shift_beats);
        n.duration_beats = round_beat((n.duration_beats * blended_gate as f64).max(0.06));
    }
    notes.sort_by(|a, b| {
        a.start_beat
            .total_cmp(&b.start_beat)
            .then_with(|| a.pitch.cmp(&b.pitch))
    });
}

/// Applies pianist chord roll (6–14 ms), top-voice emphasis, and subtle velocity/timing touch.
pub fn humanize_piano_notes(notes: &mut [TranscribedNote], beats_per_sec: f64, amount: f32) {
    if notes.is_empty() || amount <= 0.01 {
        return;
    }
    let amt = amount.clamp(0.0, 1.0);
    apply_chord_strum(notes, beats_per_sec, 10.0, true, amt);
    let max_shift_beats = 0.004 * beats_per_sec * amt as f64;
    for (idx, n) in notes.iter_mut().enumerate() {
        let rand_t = deterministic_unit_hash(idx, n.pitch, 20) * 2.0 - 1.0;
        let rand_v = deterministic_unit_hash(idx, n.pitch, 21) * 2.0 - 1.0;
        n.start_beat = round_beat(n.start_beat + rand_t as f64 * max_shift_beats);
        n.velocity = (n.velocity as f32 + rand_v * 4.0 * amt)
            .round()
            .clamp(32.0, 122.0) as u8;
    }
    notes.sort_by(|a, b| {
        a.start_beat
            .total_cmp(&b.start_beat)
            .then_with(|| a.pitch.cmp(&b.pitch))
    });
}

/// Reusable pure-Rust humanizer shared by AI import and the Timeline "Humanize" button.
pub fn humanize_notes_for_track(
    notes: &[TranscribedNote],
    bpm: f32,
    amount: f32,
    style: HumanizeStyle,
) -> Vec<TranscribedNote> {
    let mut out = notes.to_vec();
    let amt = amount.clamp(0.0, 1.0);
    if out.is_empty() || amt <= 0.001 {
        return out;
    }
    let safe_bpm = bpm.clamp(30.0, 300.0) as f64;
    let beats_per_sec = safe_bpm / 60.0;
    let secs_per_beat = 60.0 / safe_bpm;

    match style {
        HumanizeStyle::TrapPocket => humanize_drum_notes(&mut out, beats_per_sec, amt),
        HumanizeStyle::GuitarStrum => {
            apply_chord_strum(&mut out, beats_per_sec, 14.0, false, amt);
            humanize_plucked_guitar_notes(&mut out, beats_per_sec, secs_per_beat);
        }
        HumanizeStyle::PianoTouch => humanize_piano_notes(&mut out, beats_per_sec, amt),
        HumanizeStyle::ExpressiveOrchestra => {
            humanize_spiccato_strings_notes(&mut out, beats_per_sec, amt);
        }
        HumanizeStyle::SubtleGroove => {
            let max_shift_beats = 0.004 * beats_per_sec * amt as f64;
            for (idx, n) in out.iter_mut().enumerate() {
                let rand_t = deterministic_unit_hash(idx, n.pitch, 30) * 2.0 - 1.0;
                let rand_v = deterministic_unit_hash(idx, n.pitch, 31) * 2.0 - 1.0;
                n.start_beat = round_beat(n.start_beat + rand_t as f64 * max_shift_beats);
                n.velocity = (n.velocity as f32 + rand_v * 5.0 * amt)
                    .round()
                    .clamp(28.0, 124.0) as u8;
                n.duration_beats = round_beat(n.duration_beats.max(0.05));
            }
            out.sort_by(|a, b| {
                a.start_beat
                    .total_cmp(&b.start_beat)
                    .then_with(|| a.pitch.cmp(&b.pitch))
            });
        }
    }
    for n in &mut out {
        n.start_beat = n.start_beat.max(0.0);
        n.duration_beats = n.duration_beats.max(0.05);
        n.velocity = n.velocity.clamp(1, 127);
    }
    out
}

/// A cleaned, Project Harp-ready MIDI track ready to populate the timeline.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParsedMidiTrack {
    pub name: String,
    /// Project Harp `TrackPreset`: `"drums" | "piano" | "guitar" | "bass" | "strings" | "brass" | "synth"`
    pub preset: String,
    pub is_drum: bool,
    pub bank: u16,
    pub program: u8,
    /// Optional recommended FX preset ID from `fxCatalog.ts` for auto-polish.
    pub suggested_fx_preset: Option<String>,
    #[serde(default)]
    pub suggested_fx_params: Option<crate::audio::fx::FxParams>,
    #[serde(default)]
    pub sfz_instrument_id: Option<String>,
    #[serde(default)]
    pub default_sidechain_duck: u8,
    #[serde(default)]
    pub default_hall_send: u8,
    #[serde(skip)]
    pub source_stem: Option<String>,
    pub notes: Vec<TranscribedNote>,
    #[serde(default)]
    pub control_events: Vec<TranscribedControlEvent>,
    #[serde(default = "default_track_volume")]
    pub default_volume: u8,
    #[serde(default)]
    pub default_pan: i8,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParsedMidiFile {
    pub name: String,
    pub detected_bpm: f32,
    pub tracks: Vec<ParsedMidiTrack>,
    pub total_notes: usize,
    pub pruned_tracks: usize,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MidiExportNote {
    pub pitch: u8,
    pub start_beat: f64,
    pub duration_beats: f64,
    pub velocity: u8,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MidiExportTrack {
    pub name: String,
    pub is_drum: bool,
    pub program: u8,
    pub notes: Vec<MidiExportNote>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MidiExportRequest {
    pub bpm: f32,
    pub tracks: Vec<MidiExportTrack>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MidiExportResult {
    pub output_path: String,
    pub track_count: usize,
    pub note_count: usize,
    pub size_bytes: u64,
}

/// Human-friendly label for standard General MIDI percussion pitches (Channel 10).
pub fn drum_note_to_label(midi: u8) -> &'static str {
    match midi {
        35 => "Kick 2",
        36 => "Kick",
        37 => "Rim",
        38 => "Snare",
        39 => "Clap",
        40 => "E-Snare",
        41 => "Low Floor",
        42 => "Closed Hat",
        43 => "Floor Tom",
        44 => "Pedal Hat",
        45 => "Low Tom",
        46 => "Open Hat",
        47 => "Mid Tom",
        48 => "Hi-Mid Tom",
        49 => "Crash",
        50 => "Hi Tom",
        51 => "Ride",
        52 => "China",
        53 => "Ride Bell",
        54 => "Tamb",
        55 => "Splash",
        56 => "Cowbell",
        57 => "Crash 2",
        59 => "Ride 2",
        60 => "Hi Bongo",
        61 => "Lo Bongo",
        62 | 63 => "Conga",
        64 => "Lo Conga",
        65 | 66 => "Timbale",
        69 | 70 | 82 => "Shaker",
        75 => "Claves",
        _ => "Perc",
    }
}

/// Maps a General MIDI `(is_drum, program)` pair to `(preset, display_name, bank, suggested_fx_preset)`.
pub fn map_gm_program(is_drum: bool, program: u8) -> (&'static str, &'static str, u16, Option<&'static str>) {
    if is_drum {
        return ("drums", "Drum Kit", 128, Some("cinematic-drums"));
    }
    match program {
        0 => ("piano", "Grand Piano", 0, Some("warm-piano-hall")),
        1 => ("piano", "Bright Piano", 0, Some("warm-piano-hall")),
        2..=3 => ("piano", "Electric Grand", 0, Some("warm-piano-hall")),
        4..=5 => ("piano", "Electric Piano", 0, Some("warm-piano-hall")),
        6..=7 => ("piano", "Harpsichord / Clav", 0, Some("warm-piano-hall")),
        8 => ("piano", "Celesta", 0, Some("nylon-oud-pluck")),
        9..=10 => ("piano", "Glockenspiel / Music Box", 0, Some("nylon-oud-pluck")),
        11..=15 => ("piano", "Mallet Percussion", 0, None),
        16..=23 => ("piano", "Organ", 0, Some("warm-piano-hall")),
        24 => ("guitar", "Nylon Guitar", 0, Some("nylon-oud-pluck")),
        25 => ("guitar", "Steel Acoustic Guitar", 0, Some("nylon-oud-pluck")),
        26 => ("guitar", "Jazz Guitar", 0, Some("dreamy-guitar")),
        27 => ("guitar", "Clean Electric Guitar", 0, Some("dreamy-guitar")),
        28 => ("guitar", "Muted Guitar", 0, None),
        29..=31 => ("guitar", "Rock Electric Guitar", 0, Some("rock-lead-amp")),
        32 => ("bass", "Acoustic Bass", 0, Some("electric-bass-punch")),
        33 => ("bass", "Finger Bass", 0, Some("electric-bass-punch")),
        34 => ("bass", "Picked Bass", 0, Some("electric-bass-punch")),
        35 => ("bass", "Fretless Bass", 0, Some("electric-bass-punch")),
        36..=37 => ("bass", "Slap Bass", 0, Some("electric-bass-punch")),
        38..=39 => ("bass", "Synth Bass", 0, Some("sub-bass-glue")),
        40 => ("strings", "Solo Violin", 0, Some("cinematic-strings")),
        41 => ("strings", "Viola", 0, Some("cinematic-strings")),
        42 => ("strings", "Cello", 0, Some("cinematic-strings")),
        43 => ("strings", "Contrabass", 0, Some("sub-bass-glue")),
        44 => ("strings", "Tremolo Strings", 0, Some("cinematic-strings")),
        45 => ("strings", "Pizzicato Strings", 0, Some("nylon-oud-pluck")),
        46 => ("strings", "Orchestral Harp", 0, Some("nylon-oud-pluck")),
        47 => ("drums", "Timpani", 0, Some("cinematic-drums")),
        48 => ("strings", "String Ensemble", 0, Some("cinematic-strings")),
        49 => ("strings", "Slow Strings", 0, Some("cinematic-strings")),
        50..=51 => ("strings", "Synth Strings", 0, Some("cinematic-strings")),
        52..=54 => ("strings", "Choir & Voice", 0, Some("cinematic-strings")),
        55 => ("brass", "Orchestra Hit", 0, Some("epic-brass")),
        56 => ("brass", "Trumpet", 0, Some("epic-brass")),
        57 => ("brass", "Trombone", 0, Some("epic-brass")),
        58 => ("brass", "Tuba", 0, Some("epic-brass")),
        59 => ("brass", "Muted Trumpet", 0, Some("epic-brass")),
        60 => ("brass", "French Horn", 0, Some("epic-brass")),
        61 => ("brass", "Brass Section", 0, Some("epic-brass")),
        62..=63 => ("brass", "Synth Brass", 0, Some("epic-brass")),
        64..=67 => ("brass", "Saxophone", 0, Some("epic-brass")),
        68..=71 => ("brass", "Woodwinds", 0, Some("cinematic-strings")),
        72..=79 => ("brass", "Flute & Pipe", 0, Some("cinematic-strings")),
        80..=87 => ("synth", "Synth Lead", 0, Some("lush-synth-space")),
        88..=95 => ("synth", "Synth Pad", 0, Some("lush-synth-space")),
        96..=103 => ("synth", "Synth FX", 0, Some("lush-synth-space")),
        104 => ("guitar", "Sitar / Oud", 0, Some("nylon-oud-pluck")),
        105..=107 => ("guitar", "Plucked Ethnic", 0, Some("nylon-oud-pluck")),
        108..=111 => ("strings", "World Folk", 0, Some("nylon-oud-pluck")),
        112..=119 => ("drums", "Melodic Percussion", 0, Some("cinematic-drums")),
        _ => ("synth", "Synth", 0, None),
    }
}

// ---------------------------------------------------------------------------
// Tempo Map (Absolute MIDI Ticks -> Exact Seconds)
// ---------------------------------------------------------------------------

struct TempoSegment {
    start_tick: u64,
    start_sec: f64,
    us_per_quarter: u32,
}

struct TempoMap {
    tpq: Option<f64>,
    smpte_ticks_per_sec: f64,
    segments: Vec<TempoSegment>,
    initial_bpm: f32,
}

impl TempoMap {
    fn from_smf(smf: &Smf<'_>) -> Self {
        let (tpq, smpte_tps) = match smf.header.timing {
            Timing::Metrical(t) => (Some(t.as_int().max(1) as f64), 0.0),
            Timing::Timecode(fps, sub) => (None, (fps.as_f32() as f64) * (sub.max(1) as f64)),
        };

        let mut tempo_events: Vec<(u64, u32)> = Vec::new();
        for track in &smf.tracks {
            let mut abs_tick: u64 = 0;
            for ev in track {
                abs_tick = abs_tick.saturating_add(ev.delta.as_int() as u64);
                if let TrackEventKind::Meta(MetaMessage::Tempo(us)) = ev.kind {
                    let us_val = us.as_int().max(1);
                    tempo_events.push((abs_tick, us_val));
                }
            }
        }
        tempo_events.sort_by_key(|&(tick, _)| tick);

        // Deduplicate same-tick tempo events (keep last at that tick)
        let mut deduped: Vec<(u64, u32)> = Vec::new();
        for (tick, us) in tempo_events {
            if let Some(last) = deduped.last_mut() {
                if last.0 == tick {
                    last.1 = us;
                    continue;
                }
            }
            deduped.push((tick, us));
        }

        let initial_us = deduped
            .first()
            .filter(|(t, _)| *t == 0)
            .map(|(_, us)| *us)
            .or_else(|| deduped.first().map(|(_, us)| *us))
            .unwrap_or(500_000);
        let initial_bpm = ((60_000_000.0 / (initial_us as f64)) as f32).clamp(40.0, 240.0);

        let mut segments = vec![TempoSegment {
            start_tick: 0,
            start_sec: 0.0,
            us_per_quarter: 500_000,
        }];

        if let Some(tpq_val) = tpq {
            for (tick, us) in deduped {
                if tick == 0 {
                    segments[0].us_per_quarter = us;
                    continue;
                }
                let Some(prev) = segments.last() else {
                    continue;
                };
                let dt = tick.saturating_sub(prev.start_tick) as f64;
                let sec_per_tick = (prev.us_per_quarter as f64 / 1_000_000.0) / tpq_val;
                let next_sec = prev.start_sec + dt * sec_per_tick;
                segments.push(TempoSegment {
                    start_tick: tick,
                    start_sec: next_sec,
                    us_per_quarter: us,
                });
            }
        }

        Self {
            tpq,
            smpte_ticks_per_sec: smpte_tps,
            segments,
            initial_bpm,
        }
    }

    fn tick_to_sec(&self, tick: u64) -> f64 {
        let Some(tpq_val) = self.tpq else {
            return (tick as f64) / self.smpte_ticks_per_sec.max(1.0);
        };
        let idx = self
            .segments
            .partition_point(|s| s.start_tick <= tick)
            .saturating_sub(1);
        let seg = &self.segments[idx];
        let dt = tick.saturating_sub(seg.start_tick) as f64;
        let sec_per_tick = (seg.us_per_quarter as f64 / 1_000_000.0) / tpq_val;
        seg.start_sec + dt * sec_per_tick
    }
}

#[derive(Debug, Clone)]
struct RawMidiNote {
    is_drum: bool,
    program: u8,
    pitch: u8,
    velocity: u8,
    start_sec: f64,
    end_sec: f64,
}

#[derive(Debug, Clone, Copy)]
struct RawMidiControl {
    is_drum: bool,
    program: u8,
    sec: f64,
    kind: ControlEventKind,
}

/// Parses a Standard MIDI File from raw bytes and applies alignment, cleanup, and optional bass splitting.
pub fn parse_midi_bytes(
    bytes: &[u8],
    display_name: &str,
    options: &MidiPostProcessOptions,
) -> Result<ParsedMidiFile, String> {
    let smf = Smf::parse(bytes).map_err(|e| format!("Invalid MIDI file: {e}"))?;
    let tempo_map = TempoMap::from_smf(&smf);
    let effective_bpm = options
        .target_bpm
        .unwrap_or(tempo_map.initial_bpm)
        .clamp(40.0, 240.0);

    // Extract notes and expressive control events per track, keeping track of per-channel Program Change.
    let mut raw_notes: Vec<RawMidiNote> = Vec::new();
    let mut raw_controls: Vec<RawMidiControl> = Vec::new();
    let mut track_names_by_key: HashMap<(bool, u8), String> = HashMap::new();

    for track in &smf.tracks {
        let mut abs_tick: u64 = 0;
        let mut channel_programs = [0u8; 16];
        let mut open_notes: HashMap<(u8, u8), (u64, u8, u8)> = HashMap::new(); // (ch, pitch) -> (start_tick, vel, prog)
        let mut current_track_name: Option<String> = None;
        let mut track_keys_seen: Vec<(bool, u8)> = Vec::new();

        for ev in track {
            abs_tick = abs_tick.saturating_add(ev.delta.as_int() as u64);
            match ev.kind {
                TrackEventKind::Meta(MetaMessage::TrackName(raw)) => {
                    if let Ok(s) = std::str::from_utf8(raw) {
                        let trimmed = s.trim();
                        if !trimmed.is_empty() {
                            current_track_name = Some(trimmed.to_string());
                        }
                    }
                }
                TrackEventKind::Midi { channel, message } => {
                    let ch = channel.as_int();
                    let is_drum = ch == 9;
                    match message {
                        MidiMessage::ProgramChange { program } => {
                            channel_programs[ch as usize] = program.as_int();
                        }
                        MidiMessage::NoteOn { key, vel } => {
                            let pitch = key.as_int();
                            let velocity = vel.as_int();
                            let prog = if is_drum {
                                0
                            } else {
                                channel_programs[ch as usize]
                            };

                            if velocity == 0 {
                                // Standard MIDI NoteOn with velocity 0 == NoteOff
                                if let Some((start_tick, open_vel, open_prog)) =
                                    open_notes.remove(&(ch, pitch))
                                {
                                    let start_sec = tempo_map.tick_to_sec(start_tick);
                                    let end_sec = tempo_map.tick_to_sec(abs_tick).max(start_sec);
                                    raw_notes.push(RawMidiNote {
                                        is_drum,
                                        program: open_prog,
                                        pitch,
                                        velocity: open_vel,
                                        start_sec,
                                        end_sec,
                                    });
                                }
                            } else {
                                // Close any already-open note on the same (ch, pitch) before retriggering
                                if let Some((prev_start, prev_vel, prev_prog)) =
                                    open_notes.insert((ch, pitch), (abs_tick, velocity, prog))
                                {
                                    let start_sec = tempo_map.tick_to_sec(prev_start);
                                    let end_sec = tempo_map.tick_to_sec(abs_tick).max(start_sec);
                                    raw_notes.push(RawMidiNote {
                                        is_drum,
                                        program: prev_prog,
                                        pitch,
                                        velocity: prev_vel,
                                        start_sec,
                                        end_sec,
                                    });
                                }
                                let key_pair = (is_drum, prog);
                                if !track_keys_seen.contains(&key_pair) {
                                    track_keys_seen.push(key_pair);
                                }
                            }
                        }
                        MidiMessage::NoteOff { key, .. } => {
                            let pitch = key.as_int();
                            if let Some((start_tick, open_vel, open_prog)) =
                                open_notes.remove(&(ch, pitch))
                            {
                                let start_sec = tempo_map.tick_to_sec(start_tick);
                                let end_sec = tempo_map.tick_to_sec(abs_tick).max(start_sec);
                                raw_notes.push(RawMidiNote {
                                    is_drum,
                                    program: open_prog,
                                    pitch,
                                    velocity: open_vel,
                                    start_sec,
                                    end_sec,
                                });
                            }
                        }
                        MidiMessage::Controller { controller, value } => {
                            let cc = controller.as_int();
                            if matches!(cc, 1 | 11 | 64) {
                                let prog = if is_drum {
                                    0
                                } else {
                                    channel_programs[ch as usize]
                                };
                                raw_controls.push(RawMidiControl {
                                    is_drum,
                                    program: prog,
                                    sec: tempo_map.tick_to_sec(abs_tick),
                                    kind: ControlEventKind::Cc {
                                        controller: cc,
                                        value: value.as_int(),
                                    },
                                });
                            }
                        }
                        MidiMessage::PitchBend { bend } => {
                            let prog = if is_drum {
                                0
                            } else {
                                channel_programs[ch as usize]
                            };
                            raw_controls.push(RawMidiControl {
                                is_drum,
                                program: prog,
                                sec: tempo_map.tick_to_sec(abs_tick),
                                kind: ControlEventKind::PitchBend {
                                    value: bend.0.as_int(),
                                },
                            });
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }

        // Close any dangling notes at end of track
        let track_end_sec = tempo_map.tick_to_sec(abs_tick);
        for ((ch, pitch), (start_tick, open_vel, open_prog)) in open_notes {
            let start_sec = tempo_map.tick_to_sec(start_tick);
            let end_sec = track_end_sec.max(start_sec + 0.12).min(start_sec + 4.0);
            raw_notes.push(RawMidiNote {
                is_drum: ch == 9,
                program: open_prog,
                pitch,
                velocity: open_vel,
                start_sec,
                end_sec,
            });
        }

        // Preserve meaningful track names when a track corresponds to a single instrument
        if let Some(name) = current_track_name {
            if track_keys_seen.len() == 1 {
                let lower = name.to_ascii_lowercase();
                if !lower.starts_with("track ") && lower != "untitled" {
                    track_names_by_key.entry(track_keys_seen[0]).or_insert(name);
                }
            }
        }
    }

    // Group raw notes and control events by (is_drum, program)
    let mut grouped: BTreeMap<(bool, u8), Vec<RawMidiNote>> = BTreeMap::new();
    for n in raw_notes {
        grouped.entry((n.is_drum, n.program)).or_default().push(n);
    }
    let mut grouped_controls: BTreeMap<(bool, u8), Vec<RawMidiControl>> = BTreeMap::new();
    for c in raw_controls {
        grouped_controls.entry((c.is_drum, c.program)).or_default().push(c);
    }

    let beats_per_sec = (effective_bpm as f64) / 60.0;
    let min_dur_sec = (options.min_note_duration_ms.max(0.0)) / 1000.0;
    let dedup_beats = (options.dedup_window_ms.max(0.0) / 1000.0) * beats_per_sec;

    let mut all_tracks: Vec<ParsedMidiTrack> = Vec::new();

    for ((is_drum, program), notes_raw) in grouped {
        let mut converted: Vec<TranscribedNote> = Vec::with_capacity(notes_raw.len());
        for rn in notes_raw {
            let shifted_start = rn.start_sec - options.first_downbeat_sec;
            let shifted_end = rn.end_sec - options.first_downbeat_sec;
            if shifted_end <= 0.0 {
                continue;
            }
            let clamped_start = shifted_start.max(0.0);
            let dur_sec = (shifted_end - clamped_start).max(0.0);
            if !is_drum && dur_sec < min_dur_sec {
                continue;
            }

            let mut start_beat = clamped_start * beats_per_sec;
            if let Some(grid) = options.quantize_grid_beats {
                if grid > 0.0 {
                    start_beat = (start_beat / grid).round() * grid;
                }
            }
            let duration_beats = if is_drum {
                0.25
            } else {
                (dur_sec * beats_per_sec).clamp(0.0625, 32.0)
            };

            let label = if is_drum {
                drum_note_to_label(rn.pitch).to_string()
            } else {
                midi_to_label(rn.pitch)
            };

            converted.push(TranscribedNote {
                pitch: rn.pitch.min(127),
                start_beat: (start_beat * 1000.0).round() / 1000.0,
                duration_beats: (duration_beats * 1000.0).round() / 1000.0,
                velocity: rn.velocity.clamp(1, 127),
                label,
            });
        }

        let cleaned = deduplicate_track_notes(converted, dedup_beats);
        if cleaned.is_empty() {
            continue;
        }

        let (preset, default_name, bank, fx_preset) = map_gm_program(is_drum, program);
        let name = track_names_by_key
            .get(&(is_drum, program))
            .cloned()
            .unwrap_or_else(|| default_name.to_string());

        let mut control_events: Vec<TranscribedControlEvent> = Vec::new();
        if let Some(raw_ctrls) = grouped_controls.remove(&(is_drum, program)) {
            for rc in raw_ctrls {
                let shifted_sec = rc.sec - options.first_downbeat_sec;
                let beat = (shifted_sec.max(0.0) * beats_per_sec * 1000.0).round() / 1000.0;
                control_events.push(TranscribedControlEvent {
                    beat,
                    kind: rc.kind,
                });
            }
            sort_control_events(&mut control_events);
        }

        all_tracks.push(ParsedMidiTrack {
            name,
            preset: preset.to_string(),
            is_drum,
            bank,
            program,
            suggested_fx_preset: fx_preset.map(str::to_string),
            suggested_fx_params: None,
            sfz_instrument_id: None,
            default_sidechain_duck: 0,
            default_hall_send: 0,
            source_stem: None,
            notes: cleaned,
            control_events,
            default_volume: default_track_volume(),
            default_pan: 0,
        });
    }

    // Prune sparse ghost tracks (unless pruning would drop every track)
    let mut pruned_tracks = 0usize;
    let has_substantial_track = all_tracks
        .iter()
        .any(|t| t.notes.len() >= options.min_track_notes);

    let mut kept_tracks: Vec<ParsedMidiTrack> = if has_substantial_track && options.min_track_notes > 1 {
        let mut out = Vec::with_capacity(all_tracks.len());
        for t in all_tracks {
            if t.notes.len() >= options.min_track_notes {
                out.push(t);
            } else {
                pruned_tracks += 1;
            }
        }
        out
    } else {
        all_tracks
    };

    // Smart Bass Split: if no GM Bass track exists, extract low bassline foundation (<= G2 / MIDI 43)
    // from Strings or Piano so users get an independent, mixable Bass track.
    if options.smart_bass_split {
        maybe_split_smart_bass(&mut kept_tracks, options.min_track_notes.max(4));
    }

    // Sort tracks into an intuitive producer layout: Drums -> Bass -> Guitar -> Piano -> Strings -> Brass -> Synth
    kept_tracks.sort_by_key(|t| {
        let rank = match t.preset.as_str() {
            "drums" => 0,
            "bass" => 1,
            "guitar" => 2,
            "piano" => 3,
            "strings" => 4,
            "brass" => 5,
            _ => 6,
        };
        (rank, std::cmp::Reverse(t.notes.len()))
    });

    let total_notes = kept_tracks.iter().map(|t| t.notes.len()).sum();

    Ok(ParsedMidiFile {
        name: display_name.to_string(),
        detected_bpm: effective_bpm,
        tracks: kept_tracks,
        total_notes,
        pruned_tracks,
    })
}

/// Parses a `.mid` file from disk.
pub fn parse_midi_file(
    path: &Path,
    options: &MidiPostProcessOptions,
) -> Result<ParsedMidiFile, String> {
    let bytes = std::fs::read(path)
        .map_err(|e| format!("Failed to read MIDI file {}: {e}", path.display()))?;
    let name = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Imported MIDI");
    parse_midi_bytes(&bytes, name, options)
}

/// Removes near-simultaneous duplicate notes of the same pitch within `dedup_beats`,
/// keeping the louder/longer note.
fn deduplicate_track_notes(
    mut notes: Vec<TranscribedNote>,
    dedup_beats: f64,
) -> Vec<TranscribedNote> {
    notes.sort_by(|a, b| {
        a.start_beat
            .total_cmp(&b.start_beat)
            .then_with(|| a.pitch.cmp(&b.pitch))
    });

    let mut out: Vec<TranscribedNote> = Vec::with_capacity(notes.len());
    for note in notes {
        let mut merged = false;
        // Scan backward through notes within the dedup window
        for prev in out.iter_mut().rev() {
            if note.start_beat - prev.start_beat > dedup_beats {
                break;
            }
            if prev.pitch == note.pitch {
                prev.velocity = prev.velocity.max(note.velocity);
                prev.duration_beats = prev.duration_beats.max(note.duration_beats);
                merged = true;
                break;
            }
        }
        if !merged {
            out.push(note);
        }
    }
    out
}

/// Extracts low bass foundation notes (`<= MIDI 43`, G2) from the largest Strings/Piano track
/// into a dedicated Bass track when no dedicated Bass track is present.
fn maybe_split_smart_bass(tracks: &mut Vec<ParsedMidiTrack>, min_bass_notes: usize) {
    let has_bass = tracks.iter().any(|t| !t.is_drum && t.preset == "bass");
    if has_bass {
        return;
    }

    // Pick the Strings or Piano track with the most low notes (pitch <= 43 = G2)
    let best_candidate = tracks
        .iter()
        .enumerate()
        .filter(|(_, t)| !t.is_drum && matches!(t.preset.as_str(), "strings" | "piano"))
        .map(|(idx, t)| {
            let low_count = t.notes.iter().filter(|n| n.pitch <= 43).count();
            (idx, low_count)
        })
        .max_by_key(|&(_, count)| count);

    let Some((src_idx, low_count)) = best_candidate else {
        return;
    };
    if low_count < min_bass_notes {
        return;
    }

    // Only split if the source track still retains substantial upper-register notes
    let total_src = tracks[src_idx].notes.len();
    if total_src.saturating_sub(low_count) < min_bass_notes {
        return;
    }

    let mut bass_notes = Vec::with_capacity(low_count);
    let mut remaining = Vec::with_capacity(total_src - low_count);
    for note in tracks[src_idx].notes.drain(..) {
        if note.pitch <= 43 {
            bass_notes.push(note);
        } else {
            remaining.push(note);
        }
    }
    tracks[src_idx].notes = remaining;

    tracks.push(ParsedMidiTrack {
        name: "Sub / Cello Bass".to_string(),
        preset: "bass".to_string(),
        is_drum: false,
        bank: 0,
        program: 33, // Finger Bass (clean, warm, universally playable in SF2 & fallback)
        suggested_fx_preset: Some("sub-bass-glue".to_string()),
        suggested_fx_params: None,
        sfz_instrument_id: None,
        default_sidechain_duck: 0,
        default_hall_send: 0,
        source_stem: None,
        notes: bass_notes,
        control_events: Vec::new(),
        default_volume: 80,
        default_pan: 0,
    });
}

fn sort_control_events(events: &mut [TranscribedControlEvent]) {
    events.sort_by(|a, b| {
        let prio = |k: ControlEventKind| match k {
            ControlEventKind::Cc { controller: 64, .. } => 0u8,
            ControlEventKind::Cc { .. } => 1u8,
            ControlEventKind::PitchBend { .. } => 2u8,
        };
        a.beat
            .total_cmp(&b.beat)
            .then_with(|| prio(a.kind).cmp(&prio(b.kind)))
    });
}

/// Sanitizes pitch-bend events on a melodic MIDI track so stuck trailing bends never
/// detune subsequent notes, polyphonic chords never get bent, and coarse Basic Pitch
/// single-bin jitter is collapsed while wide expressive bends are smoothed.
pub fn sanitize_track_pitch_bends(
    notes: &[TranscribedNote],
    control_events: &mut Vec<TranscribedControlEvent>,
    bpm: f32,
    is_basic_pitch_source: bool,
) {
    let mut other_events = Vec::with_capacity(control_events.len());
    let mut raw_bends: Vec<(f64, u16)> = Vec::new();
    for ev in control_events.drain(..) {
        match ev.kind {
            ControlEventKind::PitchBend { value } => raw_bends.push((ev.beat.max(0.0), value.min(16383))),
            _ => other_events.push(ev),
        }
    }
    if raw_bends.is_empty() {
        *control_events = other_events;
        sort_control_events(control_events);
        return;
    }

    raw_bends.sort_by(|a, b| a.0.total_cmp(&b.0));

    let active_note_indices = |beat: f64| -> Vec<usize> {
        notes
            .iter()
            .enumerate()
            .filter_map(|(idx, n)| {
                if n.start_beat <= beat + 1e-4 && beat < n.start_beat + n.duration_beats - 0.005 {
                    Some(idx)
                } else {
                    None
                }
            })
            .collect()
    };

    // 1. Neutralize bends outside single-note playback (silences or polyphonic overlaps)
    let mut clean_bends: Vec<(f64, u16, Option<usize>)> = Vec::with_capacity(raw_bends.len());
    for (beat, val) in raw_bends {
        let active = active_note_indices(beat);
        if active.len() == 1 {
            clean_bends.push((beat, val, Some(active[0])));
        } else {
            clean_bends.push((beat, 8192, None));
        }
    }

    // 2. Basic Pitch-specific single-bin jitter suppression & 3-point smoothing
    if is_basic_pitch_source {
        let safe_bpm = bpm.clamp(40.0, 240.0) as f64;
        let min_dt_beats = 0.025 * (safe_bpm / 60.0);

        let mut max_dev_by_note: std::collections::HashMap<usize, i32> = std::collections::HashMap::new();
        for &(_, val, owner) in &clean_bends {
            if let Some(idx) = owner {
                let dev = (val as i32 - 8192).abs();
                let entry = max_dev_by_note.entry(idx).or_insert(0);
                if dev > *entry {
                    *entry = dev;
                }
            }
        }

        // Collapse single-bin (~33 cent, <= 1450 ticks) Basic Pitch quantization jitter
        for item in &mut clean_bends {
            if let Some(idx) = item.2 {
                if max_dev_by_note.get(&idx).copied().unwrap_or(0) <= 1450 {
                    item.1 = 8192;
                }
            }
        }

        // 3-point weighted smoothing (0.25, 0.50, 0.25) per owning note
        let mut smoothed = clean_bends.clone();
        for i in 0..clean_bends.len() {
            let Some(owner) = clean_bends[i].2 else {
                continue;
            };
            if max_dev_by_note.get(&owner).copied().unwrap_or(0) <= 1450 {
                continue;
            }
            let prev_val = if i > 0 && clean_bends[i - 1].2 == Some(owner) {
                clean_bends[i - 1].1 as f64
            } else {
                8192.0
            };
            let cur_val = clean_bends[i].1 as f64;
            let next_val = if i + 1 < clean_bends.len() && clean_bends[i + 1].2 == Some(owner) {
                clean_bends[i + 1].1 as f64
            } else {
                8192.0
            };
            let v = (0.25 * prev_val + 0.50 * cur_val + 0.25 * next_val)
                .round()
                .clamp(0.0, 16383.0) as u16;
            smoothed[i].1 = v;
        }

        // Thin redundant events within 25 ms whose delta < 120
        let mut thinned: Vec<(f64, u16, Option<usize>)> = Vec::with_capacity(smoothed.len());
        for ev in smoothed {
            if ev.1 != 8192 {
                if let Some(last) = thinned.last() {
                    if last.2 == ev.2
                        && (ev.0 - last.0) < min_dt_beats
                        && (ev.1 as i32 - last.1 as i32).abs() < 120
                    {
                        continue;
                    }
                }
            }
            thinned.push(ev);
        }
        clean_bends = thinned;
    }

    // 3. Inject center reset (8192) strictly before any note ends while bent, and deduplicate
    #[derive(Clone, Copy)]
    struct BendStep {
        beat: f64,
        value: u16,
        is_reset: bool,
    }
    let mut timeline: Vec<BendStep> = clean_bends
        .into_iter()
        .map(|(beat, value, _)| BendStep {
            beat,
            value,
            is_reset: false,
        })
        .collect();
    for n in notes {
        let pre_start_reset = (n.start_beat - 0.001).max(0.0);
        timeline.push(BendStep {
            beat: pre_start_reset,
            value: 8192,
            is_reset: true,
        });
        let reset_beat = (n.start_beat + n.duration_beats - 0.002).max(n.start_beat);
        if active_note_indices(reset_beat).len() <= 1 {
            timeline.push(BendStep {
                beat: reset_beat,
                value: 8192,
                is_reset: true,
            });
        }
    }
    timeline.sort_by(|a, b| {
        a.beat
            .total_cmp(&b.beat)
            .then_with(|| a.is_reset.cmp(&b.is_reset))
    });

    let mut emitted: Vec<(f64, u16)> = Vec::new();
    let mut last_val: u16 = 8192;
    for step in timeline {
        if step.is_reset {
            if last_val != 8192 {
                emitted.push((step.beat, 8192));
                last_val = 8192;
            }
        } else if step.value != last_val {
            emitted.push((step.beat, step.value));
            last_val = step.value;
        }
    }
    if last_val != 8192 {
        let tail_beat = emitted.last().map(|&(b, _)| b + 0.002).unwrap_or(0.0);
        emitted.push((tail_beat, 8192));
    }

    *control_events = other_events;
    for (beat, value) in emitted {
        control_events.push(TranscribedControlEvent {
            beat,
            kind: ControlEventKind::PitchBend { value },
        });
    }
    sort_control_events(control_events);
}

fn median_note_pitch(notes: &[TranscribedNote]) -> u8 {
    if notes.is_empty() {
        return 60;
    }
    let mut pitches: Vec<u8> = notes.iter().map(|n| n.pitch).collect();
    pitches.sort_unstable();
    pitches[pitches.len() / 2]
}

fn median_note_duration(notes: &[TranscribedNote]) -> f64 {
    if notes.is_empty() {
        return 0.5;
    }
    let mut durs: Vec<f64> = notes.iter().map(|n| n.duration_beats).collect();
    durs.sort_unstable_by(|a, b| a.total_cmp(b));
    durs[durs.len() / 2]
}

/// Parses a musical key label like `"C# Minor"` or `"F Major"` into an array of
/// allowed pitch classes (0..11). Minor keys include both Natural and Harmonic Minor.
fn parse_allowed_scale_pitch_classes(key_str: &str) -> Option<[bool; 12]> {
    let trimmed = key_str.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut parts = trimmed.split_whitespace();
    let root_tok = parts.next()?.to_ascii_uppercase();
    let mode_tok = parts.next().unwrap_or("major").to_ascii_lowercase();
    let root_pc: usize = match root_tok.as_str() {
        "C" => 0,
        "C#" | "DB" => 1,
        "D" => 2,
        "D#" | "EB" => 3,
        "E" => 4,
        "F" => 5,
        "F#" | "GB" => 6,
        "G" => 7,
        "G#" | "AB" => 8,
        "A" => 9,
        "A#" | "BB" => 10,
        "B" => 11,
        _ => return None,
    };
    let is_minor = mode_tok.starts_with("min") || mode_tok == "m";
    let mut allowed = [false; 12];
    if is_minor {
        // Natural minor + Harmonic minor raised 7th (iv 11)
        for iv in [0usize, 2, 3, 5, 7, 8, 10, 11] {
            allowed[(root_pc + iv) % 12] = true;
        }
    } else {
        for iv in [0usize, 2, 4, 5, 7, 9, 11] {
            allowed[(root_pc + iv) % 12] = true;
        }
    }
    Some(allowed)
}

/// De-stutters plucked guitar/oud arpeggios by removing same-pitch micro-duplicates
/// within 42 ms and dropping short (< 30 ms) low-velocity (< 48) glitch notes.
fn clean_plucked_guitar_notes(notes: Vec<TranscribedNote>, beats_per_sec: f64) -> Vec<TranscribedNote> {
    let min_dur_beats = 0.030 * beats_per_sec;
    let dedup_beats = 0.042 * beats_per_sec;
    let filtered: Vec<TranscribedNote> = notes
        .into_iter()
        .filter(|n| !(n.duration_beats < min_dur_beats && n.velocity < 48))
        .collect();
    deduplicate_track_notes(filtered, dedup_beats)
}

fn _removed_melody_placeholder() {}

fn is_rhythmic_staccato_strings(notes: &[TranscribedNote]) -> bool {
    if notes.len() < 8 {
        return false;
    }
    let short_count = notes.iter().filter(|n| n.duration_beats <= 0.55).count();
    let long_count = notes.iter().filter(|n| n.duration_beats >= 1.5).count();
    let short_ratio = short_count as f32 / notes.len() as f32;
    short_ratio >= 0.42 || (short_count >= 6 && long_count >= 4)
}

/// Applies beat-position accenting, chord strum fanning, hammer-on/pull-off softening,
/// deterministic micro-velocity jitter (±5), and micro-timing humanization (±4 ms)
/// to plucked guitar arpeggios so they feel alive instead of mechanical.
pub fn humanize_plucked_guitar_notes(
    notes: &mut [TranscribedNote],
    beats_per_sec: f64,
    secs_per_beat: f64,
) {
    if notes.len() < 2 {
        return;
    }
    apply_chord_strum(notes, beats_per_sec, 14.0, false, 1.0);

    let span_secs = notes
        .iter()
        .map(|n| n.start_beat + n.duration_beats)
        .fold(0.0f64, f64::max)
        * secs_per_beat;
    let density = notes.len() as f64 / span_secs.max(1.0);
    if notes.len() < 4 || density < 3.0 {
        return;
    }

    let max_shift_beats = 0.004 * beats_per_sec;
    let hammer_gap_beats = 0.120 * beats_per_sec;
    let mut prev_pitch: Option<u8> = None;
    let mut prev_beat: f64 = -10.0;

    for (idx, n) in notes.iter_mut().enumerate() {
        // Musical 16th-note phrasing accent: strong downbeats, gentle off-beats
        let frac_beat = n.start_beat.fract();
        let accent: f32 = if frac_beat < 0.08 || frac_beat > 0.92 {
            1.08
        } else if (frac_beat - 0.5).abs() < 0.08 {
            1.02
        } else {
            0.88
        };
        let hash = (idx as u32)
            .wrapping_mul(2_654_435_761)
            .wrapping_add(n.pitch as u32 * 131);
        let vel_jitter = ((hash & 0x0F) as f32 / 15.0) * 10.0 - 5.0; // -5..+5
        let time_jitter = (((hash >> 8) & 0xFF) as f64 / 255.0) * 2.0 - 1.0; // -1..+1

        // Hammer-on / pull-off softening on fast stepwise runs (1-2 semitones within 120 ms)
        let mut hammer_dip = 0.0f32;
        if let Some(pp) = prev_pitch {
            let semi_diff = (n.pitch as i16 - pp as i16).abs();
            let dt = n.start_beat - prev_beat;
            if (1..=2).contains(&semi_diff) && dt > 0.015 && dt <= hammer_gap_beats {
                hammer_dip = -10.0 - 6.0 * (((hash >> 16) & 0x0F) as f32 / 15.0);
            }
        }
        prev_pitch = Some(n.pitch);
        prev_beat = n.start_beat;

        let new_vel = (n.velocity as f32 * accent + vel_jitter + hammer_dip)
            .round()
            .clamp(38.0, 122.0) as u8;
        let new_beat = (n.start_beat + time_jitter * max_shift_beats).max(0.0);
        n.velocity = new_vel;
        n.start_beat = (new_beat * 1000.0).round() / 1000.0;
    }
    notes.sort_by(|a, b| {
        a.start_beat
            .total_cmp(&b.start_beat)
            .then_with(|| a.pitch.cmp(&b.pitch))
    });
}

/// True for sustained bowed/blown/synth/bass/distorted-lead voices; false for plucked strings
/// (Pizzicato 45, Orchestral Harp 46, World Folk plucks 108..=111) so fast repeated plucks stay crisp.
#[inline]
fn is_sustained_track(preset: &str, program: u8) -> bool {
    if preset == "strings" && matches!(program, 45 | 46 | 108..=111) {
        return false;
    }
    if preset == "guitar" && matches!(program, 29..=31) {
        return true;
    }
    matches!(preset, "strings" | "brass" | "synth" | "bass")
}

/// Applies AI-only expressive & mix polish to transcribed MIDI tracks (without key filtering).
pub fn enhance_ai_midi_tracks(
    tracks: Vec<ParsedMidiTrack>,
    envelope: &AudioDynamicsEnvelope,
    bpm: f32,
    first_downbeat_sec: f64,
) -> Vec<ParsedMidiTrack> {
    enhance_ai_midi_tracks_with_key(tracks, envelope, bpm, first_downbeat_sec, None)
}

/// Chord-aware string splitter: keeps simultaneous drop chords and octave-doubled leads
/// (`|start_a - start_b| <= 0.03` beats, `duration >= 0.60` beats) in Sustain Strings
/// while routing fast monophonic ostinatos (`duration < 0.45` or non-chord IOI `< 0.35`)
/// to Spiccato Strings. Returns `(spiccato_notes, sustain_notes)`.
pub fn split_spiccato_and_sustain_strings(
    notes: &[TranscribedNote],
) -> (Vec<TranscribedNote>, Vec<TranscribedNote>) {
    const CHORD_WINDOW_BEATS: f64 = 0.03;
    let mut sorted = notes.to_vec();
    sorted.sort_by(|a, b| {
        a.start_beat
            .total_cmp(&b.start_beat)
            .then_with(|| a.pitch.cmp(&b.pitch))
    });

    let mut spiccato_notes = Vec::new();
    let mut sustain_notes = Vec::new();
    let n_len = sorted.len();

    for idx in 0..n_len {
        let n = &sorted[idx];
        let mut prev_non_chord_ioi = 1.0f64;
        let mut k = idx;
        while k > 0 {
            k -= 1;
            let diff = (n.start_beat - sorted[k].start_beat).abs();
            if diff > CHORD_WINDOW_BEATS {
                prev_non_chord_ioi = diff;
                break;
            }
        }

        let mut next_non_chord_ioi = 1.0f64;
        let mut m = idx + 1;
        while m < n_len {
            let diff = (sorted[m].start_beat - n.start_beat).abs();
            if diff > CHORD_WINDOW_BEATS {
                next_non_chord_ioi = diff;
                break;
            }
            m += 1;
        }

        let non_chord_min_ioi = prev_non_chord_ioi.min(next_non_chord_ioi);
        let is_spiccato = if n.duration_beats >= 0.55
            || (n.pitch >= 67 && n.duration_beats >= 0.35 && non_chord_min_ioi >= 0.32)
        {
            false
        } else if n.duration_beats < 0.40 {
            true
        } else {
            non_chord_min_ioi < 0.32
        };

        if is_spiccato {
            spiccato_notes.push(n.clone());
        } else {
            sustain_notes.push(n.clone());
        }
    }

    (spiccato_notes, sustain_notes)
}

/// Section-aware chord & acoustic string splitter: uses the source stem's Mid-band
/// transient density (`other.wav`) so fast notes inside genuine rhythmic ostinato passages
/// route to `Spiccato Strings`, while short or fragmented notes inside smooth legato
/// choruses/intros stay in `Sustain Strings` (preventing spurious percussive bow spikes).
pub fn split_spiccato_and_sustain_strings_with_env(
    notes: &[TranscribedNote],
    env: &AudioDynamicsEnvelope,
    beats_per_sec: f64,
    first_downbeat_sec: f64,
) -> (Vec<TranscribedNote>, Vec<TranscribedNote>) {
    if env.p95_full() <= 1e-5 || beats_per_sec <= 0.0 || notes.is_empty() {
        return split_spiccato_and_sustain_strings(notes);
    }

    let (raw_spiccato, mut sustain_notes) = split_spiccato_and_sustain_strings(notes);
    if raw_spiccato.is_empty() {
        return (raw_spiccato, sustain_notes);
    }

    let peak_times = env.transient_peak_times(
        crate::audio::dynamics::DynamicsBand::Mid,
        0.45,
        0.18,
        1.22,
    );
    let total_dur = env.duration_secs();
    // Flat constant-amplitude synthetic stems (e.g. unit test sine waves) carry no transient
    // contrast at all; fall back to pure MIDI heuristics instead of discarding all spiccato.
    if peak_times.len() <= 1 && total_dur <= 15.0 {
        return (raw_spiccato, sustain_notes);
    }
    let secs_per_beat = 1.0 / beats_per_sec;

    let mut spiccato_notes = Vec::with_capacity(raw_spiccato.len());
    for n in raw_spiccato {
        let t_sec = (n.start_beat * secs_per_beat + first_downbeat_sec).max(0.0);
        let win_lo = (t_sec - 2.0).max(0.0);
        let win_hi = if total_dur > 0.5 {
            (t_sec + 2.0).min(total_dur)
        } else {
            t_sec + 2.0
        };
        let win_span = (win_hi - win_lo).max(0.5);
        let i0 = peak_times.partition_point(|&pt| pt < win_lo);
        let i1 = peak_times.partition_point(|&pt| pt <= win_hi);
        let local_rate = (i1.saturating_sub(i0)) as f64 / win_span;

        let nearest_pos = peak_times.partition_point(|&pt| pt < t_sec);
        let mut nearest_dist = f64::INFINITY;
        if nearest_pos < peak_times.len() {
            nearest_dist = nearest_dist.min((peak_times[nearest_pos] - t_sec).abs());
        }
        if nearest_pos > 0 {
            nearest_dist = nearest_dist.min((t_sec - peak_times[nearest_pos - 1]).abs());
        }
        let has_onset_peak = nearest_dist <= 0.060;

        let keep_spiccato = local_rate >= 4.05
            || (local_rate >= 2.6 && has_onset_peak && n.duration_beats < 0.30);

        if keep_spiccato {
            spiccato_notes.push(n);
        } else {
            sustain_notes.push(n);
        }
    }

    sustain_notes.sort_by(|a, b| {
        a.start_beat
            .total_cmp(&b.start_beat)
            .then_with(|| a.pitch.cmp(&b.pitch))
    });
    (spiccato_notes, sustain_notes)
}

/// Applies AI-only expressive & mix polish to transcribed MIDI tracks:
/// 1. Harsh GM patch softening + duplicate `(is_drum, bank, program)` merging + Solo Violin / Spiccato split
/// 2. Ambient-intro/outro phantom drum pruning + 35 ms same-pitch drum dedup
/// 3. Sustained-note stitching (140/100/45 ms) + 15–25 ms legato phrase bridging
/// 4. Plucked guitar de-stutter + (+40 ms) release tail extension + humanization
/// 5. Audio-guided velocity shaping + intro/outro audibility floor + key-aware ghost cleanup
/// 6. Audio-guided `CC 11` expression swells & smart `CC 64` harmonic re-pedaling
/// 7. Balanced `default_volume` & stereo `default_pan` staging
pub fn enhance_ai_midi_tracks_with_key(
    tracks: Vec<ParsedMidiTrack>,
    envelope: &AudioDynamicsEnvelope,
    bpm: f32,
    first_downbeat_sec: f64,
    detected_key: Option<&str>,
) -> Vec<ParsedMidiTrack> {
    let stem_map = crate::audio::dynamics::StemDynamicsMap::from_mix_only(envelope.clone());
    enhance_ai_midi_tracks_with_stems(tracks, &stem_map, bpm, first_downbeat_sec, detected_key)
}

pub fn enhance_ai_midi_tracks_with_stems(
    tracks: Vec<ParsedMidiTrack>,
    stem_map: &crate::audio::dynamics::StemDynamicsMap,
    bpm: f32,
    first_downbeat_sec: f64,
    detected_key: Option<&str>,
) -> Vec<ParsedMidiTrack> {
    if tracks.is_empty() {
        return tracks;
    }

    let envelope = &stem_map.mix;
    let mix_p95 = envelope.p95_full();

    let safe_bpm = bpm.clamp(40.0, 240.0) as f64;
    let beats_per_sec = safe_bpm / 60.0;
    let secs_per_beat = 60.0 / safe_bpm;
    let allowed_scale = detected_key.and_then(parse_allowed_scale_pitch_classes);

    // Estimate overall song duration for intro/outro audibility floor
    let song_end_sec = tracks
        .iter()
        .flat_map(|t| t.notes.iter())
        .map(|n| (n.start_beat + n.duration_beats) * secs_per_beat + first_downbeat_sec)
        .fold(0.0f64, f64::max);

    // Inspect arrangement context to guide harsh GM patch softening
    let has_orchestral = tracks.iter().any(|t| {
        !t.is_drum && matches!(t.preset.as_str(), "strings" | "piano" | "guitar")
    });
    let has_drums = tracks.iter().any(|t| t.is_drum);
    let has_distorted_guitar = tracks.iter().any(|t| {
        !t.is_drum
            && t.preset == "guitar"
            && (matches!(t.program, 29..=31)
                || t.suggested_fx_preset.as_deref() == Some("rock-lead-amp"))
    });
    let synth_notes: usize = tracks
        .iter()
        .filter(|t| !t.is_drum && t.preset == "synth")
        .map(|t| t.notes.len())
        .sum();
    let non_synth_melodic_notes: usize = tracks
        .iter()
        .filter(|t| !t.is_drum && t.preset != "synth")
        .map(|t| t.notes.len())
        .sum();

    let guitar_stem_profile = stem_map
        .stem_profile(Some("guitar"))
        .filter(|p| p.p95_rms > 0.0);

    // 1a. Harsh GM patch softening (unmerged, preserving each track's exact `source_stem`)
    let mut softened_tracks: Vec<ParsedMidiTrack> = Vec::with_capacity(tracks.len());
    for mut tr in tracks {
        if tr.bank == HARP_STUDIO_SYNTH_BANK {
            if tr.suggested_fx_preset.is_none() {
                tr.suggested_fx_preset = Some(if tr.is_drum {
                    "trap-808-drums".to_string()
                } else if tr.program == STUDIO_SPICCATO_STRINGS_PROGRAM {
                    "orchestral-staccato".to_string()
                } else {
                    "sub-bass-glue".to_string()
                });
            }
        } else if !tr.is_drum {
            let median_pitch = median_note_pitch(&tr.notes);
            let median_dur = median_note_duration(&tr.notes);
            let span_secs = tr
                .notes
                .iter()
                .map(|n| n.start_beat + n.duration_beats)
                .fold(0.0f64, f64::max)
                * secs_per_beat;
            let density = tr.notes.len() as f64 / span_secs.max(1.0);
            let poly_ratio = if tr.notes.len() >= 2 {
                let poly_count = tr
                    .notes
                    .iter()
                    .enumerate()
                    .filter(|(idx, n)| {
                        tr.notes.iter().enumerate().any(|(j, o)| {
                            j != *idx && (o.start_beat - n.start_beat).abs() <= 0.03
                        })
                    })
                    .count();
                poly_count as f64 / tr.notes.len() as f64
            } else {
                0.0
            };
            let guitar_overlap_ratio = if has_distorted_guitar
                && matches!(tr.program, 56..=67)
                && !tr.notes.is_empty()
            {
                if let Some(gp) = guitar_stem_profile {
                    let hot_count = tr
                        .notes
                        .iter()
                        .filter(|n| {
                            let t_sec = (n.start_beat * secs_per_beat + first_downbeat_sec).max(0.0);
                            gp.envelope.raw_rms(
                                crate::audio::dynamics::DynamicsBand::Full,
                                (t_sec - 0.04).max(0.0),
                                t_sec + 0.08,
                            ) >= gp.p95_rms * 0.18
                        })
                        .count();
                    hot_count as f64 / tr.notes.len() as f64
                } else {
                    0.0
                }
            } else {
                0.0
            };

            let new_program = match tr.program {
                0..=5 if median_pitch >= 72 && density < 1.8 => {
                    // Sparse high ethereal motif in orchestral mix -> Atmospheric Pad (89), or Celesta (8)
                    if has_orchestral { 89 } else { 8 }
                }
                6 => {
                    // Harpsichord -> Nylon Guitar for dense arpeggios, Grand Piano otherwise
                    if density > 3.5 { 24 } else { 0 }
                }
                8..=15 if has_orchestral && tr.source_stem.as_deref() == Some("other") => {
                    // Vibraphone/mallets/bells hallucinated on atmospheric orchestral pads -> Warm Pad (89)
                    89
                }
                16..=20 if has_orchestral && tr.source_stem.as_deref() == Some("other") => {
                    // Organ hallucinated on atmospheric intro/orchestral pad -> Warm Pad (89)
                    89
                }
                21..=23 => {
                    // Accordion / Harmonica -> String Ensemble or Warm Pad
                    if has_orchestral { 48 } else { 89 }
                }
                56..=67 | 80..=81
                    if has_distorted_guitar && tr.source_stem.as_deref() == Some("guitar") =>
                {
                    // Distorted lead guitar melodies misclassified as Brass/Trumpet/Sax -> Lead Electric Guitar (30)
                    30
                }
                56..=63
                    if has_distorted_guitar
                        && (guitar_overlap_ratio >= 0.40
                            || (guitar_stem_profile.is_none()
                                && matches!(tr.program, 56 | 59 | 62..=63)
                                && median_pitch >= 56)
                            || (guitar_overlap_ratio >= 0.25
                                && matches!(tr.program, 56 | 59 | 62..=63)
                                && median_pitch >= 56)) =>
                {
                    // Any GM Brass (Trumpet, Trombone, Tuba, French Horn, Brass Section, Synth Brass)
                    // overlapping high-energy distorted guitar solo sections:
                    // route melodic solo lines strictly to Lead Electric Guitar (30), chordal bleed to Sustain Strings (48)
                    if poly_ratio < 0.40 && median_pitch >= 52 {
                        30
                    } else {
                        48
                    }
                }
                60 if median_dur < 0.75 => {
                    // Fast/short French Horn riffs sound nasal -> punchy Brass Section (61)
                    61
                }
                64..=67 if has_distorted_guitar => {
                    // Saxophone hallucination on distorted lead guitar harmonies -> Lead Electric Guitar (30) or Strings (48)
                    if poly_ratio < 0.40 { 30 } else { 48 }
                }
                64..=67 if has_orchestral || has_drums => {
                    // GM Saxophone hallucination in cinematic/orchestral/trap mixes -> Brass Section or Strings
                    if median_pitch >= 67 { 48 } else { 61 }
                }
                68..=71 | 109 if has_orchestral || has_drums => {
                    // Solo Reeds / Oboe / Bassoon / Bagpipe -> String Ensemble or Brass Section
                    if matches!(tr.program, 70 | 71) { 61 } else { 48 }
                }
                49 if is_rhythmic_staccato_strings(&tr.notes) => {
                    // Fast rhythmic orchestral strings must use fast-attack String Ensemble (48), never Slow Strings (49)
                    48
                }
                80..=81 if has_orchestral && non_synth_melodic_notes > synth_notes => {
                    // Harsh Square / Saw Lead in acoustic/orchestral mix -> Warm Pad
                    89
                }
                other => other,
            };

            let (preset, default_name, bank, fx_preset) = map_gm_program(false, new_program);
            if new_program != tr.program {
                tr.program = new_program;
                tr.preset = preset.to_string();
                tr.name = default_name.to_string();
                tr.bank = bank;
                tr.suggested_fx_preset = if new_program == 8 {
                    Some("warm-piano-hall".to_string())
                } else {
                    fx_preset.map(str::to_string)
                };
            } else if tr.suggested_fx_preset.is_none() {
                tr.suggested_fx_preset = fx_preset.map(str::to_string);
            }
            if new_program == 48 && is_rhythmic_staccato_strings(&tr.notes) {
                tr.suggested_fx_preset = Some("orchestral-staccato".to_string());
            }
        } else if tr.suggested_fx_preset.is_none() {
            tr.suggested_fx_preset = Some("cinematic-drums".to_string());
        }
        softened_tracks.push(tr);
    }

    // 1b. Per-stem bleed gating (unmerged, so each track uses its own exact `source_stem`)
    for tr in &mut softened_tracks {
        if let Some(stem_profile) = stem_map
            .stem_profile(tr.source_stem.as_deref())
            .filter(|p| p.p95_rms > 0.0)
        {
            use crate::audio::dynamics::DynamicsBand;
            if mix_p95 > 1e-5 {
                if stem_profile.p95_rms < mix_p95 * 0.10 {
                    tr.notes.retain(|n| {
                        let t_sec = (n.start_beat * secs_per_beat + first_downbeat_sec).max(0.0);
                        let mix_local = envelope.raw_rms(
                            DynamicsBand::Full,
                            (t_sec - 0.03).max(0.0),
                            t_sec + 0.07,
                        );
                        mix_local < mix_p95 * 0.25
                    });
                } else if !tr.is_drum {
                    let preset_str = tr.preset.clone();
                    tr.notes.retain(|n| {
                        let t_sec = (n.start_beat * secs_per_beat + first_downbeat_sec).max(0.0);
                        let w0 = (t_sec - 0.03).max(0.0);
                        let w1 = t_sec + 0.07;
                        let stem_local = stem_profile.envelope.raw_rms(DynamicsBand::Full, w0, w1);
                        let mix_local = envelope.raw_rms(DynamicsBand::Full, w0, w1);

                        if preset_str == "brass" {
                            let mix_gate = if stem_profile.p95_rms < mix_p95 * 0.55 {
                                mix_local >= mix_p95 * 0.50
                            } else {
                                true
                            };
                            let thresh = if stem_map
                                .stem_profile(Some("other"))
                                .is_some_and(|p| p.p95_rms >= mix_p95 * 0.50)
                            {
                                0.30
                            } else {
                                0.45
                            };
                            return stem_local >= stem_profile.p95_rms * thresh && mix_gate;
                        }
                        if preset_str == "bass" {
                            let bass_low = stem_profile
                                .envelope
                                .raw_rms(DynamicsBand::Low, w0, t_sec + 0.08);
                            if bass_low < stem_profile.p95_rms * 0.26 && mix_local < mix_p95 * 0.35 {
                                return false;
                            }
                            return true;
                        }
                        if preset_str == "guitar" && matches!(tr.program, 29..=31) {
                            return !(stem_local < stem_profile.p95_rms * 0.28
                                && stem_local < mix_p95 * 0.16
                                && mix_local >= mix_p95 * 0.30);
                        }
                        !(stem_local < stem_profile.p95_rms * 0.22
                            && stem_local < mix_p95 * 0.14
                            && mix_local >= mix_p95 * 0.30)
                    });
                }
            }
        }
    }
    softened_tracks.retain(|t| !t.notes.is_empty());

    // 1b2. Silent-piano-stem guard for `other.wav` Piano hallucinations:
    // When Demucs `piano.wav` is dead silent (< 10% of mix p95 RMS) and `other.wav` carries orchestral
    // strings, YourMT3+ often mislabels shimmering intro bells + orchestral chords inside `other.wav`
    // as GM `0..=5` Grand Piano. Preserve quiet high shimmer as Celesta (prog 8) and fold unique
    // orchestral body voices into Strings instead of hammering percussive Grand Piano over the orchestra.
    let piano_stem_silent = mix_p95 > 1e-5
        && stem_map
            .stem_profile(Some("piano"))
            .is_some_and(|p| p.p95_rms < mix_p95 * 0.10);
    let has_other_strings = softened_tracks
        .iter()
        .any(|t| !t.is_drum && t.source_stem.as_deref() == Some("other") && t.preset == "strings");
    if piano_stem_silent && has_other_strings {
        use crate::audio::dynamics::DynamicsBand;
        let other_str_notes: Vec<(f64, u8)> = softened_tracks
            .iter()
            .filter(|t| !t.is_drum && t.source_stem.as_deref() == Some("other") && t.preset == "strings")
            .flat_map(|t| t.notes.iter().map(|n| (n.start_beat, n.pitch)))
            .collect();
        let dup_win = 0.055 * beats_per_sec;
        let mut extra_tracks: Vec<ParsedMidiTrack> = Vec::new();
        for tr in &mut softened_tracks {
            if tr.is_drum
                || tr.source_stem.as_deref() != Some("other")
                || tr.preset != "piano"
                || tr.program > 5
            {
                continue;
            }
            let mut celesta_notes: Vec<TranscribedNote> = Vec::new();
            let mut body_notes: Vec<TranscribedNote> = Vec::new();
            for n in tr.notes.drain(..) {
                let t_sec = (n.start_beat * secs_per_beat + first_downbeat_sec).max(0.0);
                let mix_local = envelope.raw_rms(
                    DynamicsBand::Full,
                    (t_sec - 0.03).max(0.0),
                    t_sec + 0.07,
                );
                if n.pitch >= 67 && mix_local < mix_p95 * 0.60 {
                    celesta_notes.push(n);
                } else {
                    let is_str_dup = other_str_notes.iter().any(|&(sb, sp)| {
                        (sb - n.start_beat).abs() <= dup_win
                            && (sp == n.pitch || sp % 12 == n.pitch % 12)
                    });
                    if !is_str_dup {
                        body_notes.push(n);
                    }
                }
            }
            if !celesta_notes.is_empty() {
                let other_env = stem_map.envelope_for(Some("other"));
                merge_same_pitch_legato_notes(
                    &mut celesta_notes,
                    other_env,
                    DynamicsBand::Full,
                    beats_per_sec,
                    first_downbeat_sec,
                    140.0,
                    1.85,
                    0.16,
                );
                extra_tracks.push(ParsedMidiTrack {
                    name: "Atmospheric Pad".to_string(),
                    preset: "synth".to_string(),
                    is_drum: false,
                    bank: 0,
                    program: 89,
                    suggested_fx_preset: Some("lush-synth-space".to_string()),
                    suggested_fx_params: None,
                    sfz_instrument_id: None,
                    default_sidechain_duck: 20,
                    default_hall_send: 34,
                    source_stem: Some("other".to_string()),
                    notes: celesta_notes,
                    control_events: Vec::new(),
                    default_volume: 78,
                    default_pan: -12,
                });
            }
            if !body_notes.is_empty() {
                let other_env = stem_map.envelope_for(Some("other"));
                merge_same_pitch_legato_notes(
                    &mut body_notes,
                    other_env,
                    DynamicsBand::Mid,
                    beats_per_sec,
                    first_downbeat_sec,
                    80.0,
                    1.28,
                    0.08,
                );
                extra_tracks.push(ParsedMidiTrack {
                    name: "String Ensemble".to_string(),
                    preset: "strings".to_string(),
                    is_drum: false,
                    bank: 0,
                    program: 48,
                    suggested_fx_preset: Some("cinematic-strings".to_string()),
                    suggested_fx_params: None,
                    sfz_instrument_id: None,
                    default_sidechain_duck: 28,
                    default_hall_send: 34,
                    source_stem: Some("other".to_string()),
                    notes: body_notes,
                    control_events: Vec::new(),
                    default_volume: 82,
                    default_pan: 16,
                });
            }
        }
        softened_tracks.retain(|t| !t.notes.is_empty());
        softened_tracks.extend(extra_tracks);
    }

    // 1c. Merge surviving tracks by `(is_drum, bank, program)`, keeping `source_stem` of the
    // contributing track with the largest note count so `other` owns `String Ensemble`.
    let mut merged_by_key: BTreeMap<(bool, u16, u8), (ParsedMidiTrack, usize)> = BTreeMap::new();
    for tr in softened_tracks {
        let key = (tr.is_drum, tr.bank, tr.program);
        let contrib_len = tr.notes.len();
        if let Some((existing, dominant_notes)) = merged_by_key.get_mut(&key) {
            existing.notes.extend(tr.notes);
            existing.control_events.extend(tr.control_events);
            if contrib_len > *dominant_notes && tr.source_stem.is_some() {
                existing.source_stem = tr.source_stem;
                *dominant_notes = contrib_len;
            }
        } else {
            merged_by_key.insert(key, (tr, contrib_len));
        }
    }

    // 1d. Chord-aware split of `String Ensemble` (`bank = 0, program = 48`) into Spiccato vs Sustain
    if let Some((str_tr, _)) = merged_by_key.get(&(false, 0, 48)) {
        if str_tr.notes.len() >= 12 {
            if let Some((mut base_str, _)) = merged_by_key.remove(&(false, 0, 48)) {
                // Transient-aware legato note-merging BEFORE splitting: heals YourMT3+ fragmented
                // sustained chords (<= 80 ms gaps with no stem transient) so they land in Sustain
                // Strings while genuine re-bowed spiccato strokes with fresh transients stay crisp.
                let str_env = stem_map.envelope_for(base_str.source_stem.as_deref());
                merge_same_pitch_legato_notes(
                    &mut base_str.notes,
                    str_env,
                    crate::audio::dynamics::DynamicsBand::Mid,
                    beats_per_sec,
                    first_downbeat_sec,
                    95.0,
                    1.32,
                    0.09,
                );
                let (spiccato_notes, sustain_notes) =
                    split_spiccato_and_sustain_strings_with_env(
                        &base_str.notes,
                        str_env,
                        beats_per_sec,
                        first_downbeat_sec,
                    );

                if !spiccato_notes.is_empty() {
                    let spic_key = (false, 0, 45);
                    let spic_len = spiccato_notes.len();
                    let spic_tr = ParsedMidiTrack {
                        name: "Spiccato Strings".to_string(),
                        preset: "strings".to_string(),
                        is_drum: false,
                        bank: 0,
                        program: 45,
                        suggested_fx_preset: Some("orchestral-staccato".to_string()),
                        suggested_fx_params: None,
                        sfz_instrument_id: None,
                        default_sidechain_duck: 0,
                        default_hall_send: 28,
                        source_stem: base_str.source_stem.clone(),
                        notes: spiccato_notes,
                        control_events: Vec::new(),
                        default_volume: 88,
                        default_pan: -22,
                    };
                    if let Some((existing, dom)) = merged_by_key.get_mut(&spic_key) {
                        existing.notes.extend(spic_tr.notes);
                        *dom = (*dom).max(spic_len);
                    } else {
                        merged_by_key.insert(spic_key, (spic_tr, spic_len));
                    }
                }

                if !sustain_notes.is_empty() {
                    let sus_len = sustain_notes.len();
                    base_str.name = "Sustain Strings".to_string();
                    base_str.bank = 0;
                    base_str.program = 48;
                    base_str.suggested_fx_preset = Some("cinematic-strings".to_string());
                    base_str.default_volume = 86;
                    base_str.default_pan = 16;
                    base_str.default_sidechain_duck = 28;
                    base_str.notes = sustain_notes;
                    let rem_key = (false, 0, 48);
                    if let Some((existing, dom)) = merged_by_key.get_mut(&rem_key) {
                        existing.notes.extend(base_str.notes);
                        existing.control_events.extend(base_str.control_events);
                        *dom = (*dom).max(sus_len);
                    } else {
                        merged_by_key.insert(rem_key, (base_str, sus_len));
                    }
                }
            }
        }
    }

    let dedup_25ms_beats = 0.025 * beats_per_sec;
    let drum_dedup_35ms_beats = 0.035 * beats_per_sec;
    let neighbor_window_beats = 1.5 * beats_per_sec;

    let mut stage_tracks: Vec<ParsedMidiTrack> =
        merged_by_key.into_values().map(|(tr, _)| tr).collect();

    // 1d2. Split long sustained bass drones (>= 2.5 beats) off unlooped electric bass tracks
    // into a dedicated looped Bowed Contrabass / Sub Drone (GM prog 43, bank 0) so multi-bar
    // intro/bridge/chorus bass drones never decay into dead silence after 2.5 seconds.
    let mut bass_drone_tracks: Vec<ParsedMidiTrack> = Vec::new();
    for tr in &mut stage_tracks {
        if tr.is_drum
            || tr.preset != "bass"
            || tr.bank == HARP_STUDIO_SYNTH_BANK
            || !matches!(tr.program, 32..=37)
        {
            continue;
        }
        let drone_count = tr.notes.iter().filter(|n| n.duration_beats >= 2.5).count();
        if drone_count >= 2 {
            let mut drone_notes = Vec::with_capacity(drone_count);
            let mut rhythmic_notes = Vec::with_capacity(tr.notes.len());
            for n in tr.notes.drain(..) {
                if n.duration_beats >= 2.5 {
                    drone_notes.push(n);
                } else {
                    rhythmic_notes.push(n);
                }
            }
            tr.notes = rhythmic_notes;
            bass_drone_tracks.push(ParsedMidiTrack {
                name: "Sub / Bowed Bass Drone".to_string(),
                preset: "bass".to_string(),
                is_drum: false,
                bank: 0,
                program: 43,
                suggested_fx_preset: Some("sub-bass-glue".to_string()),
                suggested_fx_params: None,
                sfz_instrument_id: None,
                default_sidechain_duck: 0,
                default_hall_send: 0,
                source_stem: tr.source_stem.clone(),
                notes: drone_notes,
                control_events: Vec::new(),
                default_volume: 82,
                default_pan: 0,
            });
        }
    }
    stage_tracks.retain(|t| !t.notes.is_empty());
    stage_tracks.extend(bass_drone_tracks);

    // 2b. Cross-stem Guitar vs. Other arbitration & Intro Plucked Riff Rescue (un-humanized timestamps)
    if let (Some(gtr_profile), Some(other_profile)) = (
        stem_map.stem_profile(Some("guitar")),
        stem_map.stem_profile(Some("other")),
    ) {
        use crate::audio::dynamics::DynamicsBand;
        let gtr_idx = stage_tracks
            .iter()
            .position(|t| !t.is_drum && t.source_stem.as_deref() == Some("guitar"));
        if let Some(g_idx) = gtr_idx {
            let mut rescued_notes: Vec<TranscribedNote> = Vec::new();
            let chord_win_beats = 0.03f64;

            for (idx, tr) in stage_tracks.iter_mut().enumerate() {
                if idx == g_idx {
                    continue;
                }
                if tr.is_drum || tr.source_stem.as_deref() != Some("other") {
                    continue;
                }
                if !matches!(tr.preset.as_str(), "strings" | "guitar" | "synth" | "piano") {
                    continue;
                }
                let mut sorted_notes = tr.notes.clone();
                sorted_notes.sort_by(|a, b| a.start_beat.total_cmp(&b.start_beat));
                let n_len = sorted_notes.len();
                let mut rescue_flags = vec![false; n_len];

                for i in 0..n_len {
                    let n = &sorted_notes[i];
                    let t_sec = (n.start_beat * secs_per_beat + first_downbeat_sec).max(0.0);
                    let w0 = (t_sec - 0.03).max(0.0);
                    let w1 = t_sec + 0.07;
                    let mix_local = envelope.raw_rms(DynamicsBand::Full, w0, w1);
                    let gtr_local = gtr_profile.envelope.raw_rms(DynamicsBand::Full, w0, w1);
                    if mix_p95 <= 1e-5
                        || mix_local >= mix_p95 * 0.45
                        || gtr_local >= gtr_profile.p95_rms * 0.15
                    {
                        continue;
                    }
                    let sim_voices = sorted_notes
                        .iter()
                        .filter(|o| (o.start_beat - n.start_beat).abs() <= chord_win_beats)
                        .count();
                    if sim_voices > 1 {
                        continue;
                    }
                    let prev_ioi = if i > 0 {
                        (n.start_beat - sorted_notes[i - 1].start_beat).abs()
                    } else {
                        1.0
                    };
                    let next_ioi = if i + 1 < n_len {
                        (sorted_notes[i + 1].start_beat - n.start_beat).abs()
                    } else {
                        1.0
                    };
                    if prev_ioi.min(next_ioi) < 0.32 {
                        rescue_flags[i] = true;
                    }
                }

                let mut run_start = None;
                for i in 0..=n_len {
                    let flagged = i < n_len && rescue_flags[i];
                    match (run_start, flagged) {
                        (None, true) => run_start = Some(i),
                        (Some(s), false) => {
                            if i - s < 4 {
                                for flag in &mut rescue_flags[s..i] {
                                    *flag = false;
                                }
                            }
                            run_start = None;
                        }
                        _ => {}
                    }
                }

                if rescue_flags.iter().any(|&f| f) {
                    let mut kept = Vec::with_capacity(n_len);
                    for (i, n) in sorted_notes.into_iter().enumerate() {
                        if rescue_flags[i] {
                            rescued_notes.push(n);
                        } else {
                            kept.push(n);
                        }
                    }
                    tr.notes = kept;
                }
            }

            if !rescued_notes.is_empty() {
                stage_tracks[g_idx].notes.extend(rescued_notes);
                stage_tracks[g_idx]
                    .notes
                    .sort_by(|a, b| a.start_beat.total_cmp(&b.start_beat));
            }

            let overlap_win_beats = 0.045 * beats_per_sec;
            let gtr_snapshot: Vec<(f64, u8)> = stage_tracks[g_idx]
                .notes
                .iter()
                .map(|n| (n.start_beat, n.pitch))
                .collect();
            let mut drop_from_guitar: Vec<(f64, u8)> = Vec::new();

            for (idx, tr) in stage_tracks.iter_mut().enumerate() {
                if idx == g_idx {
                    continue;
                }
                if tr.is_drum || tr.source_stem.as_deref() != Some("other") {
                    continue;
                }
                tr.notes.retain(|on| {
                    let match_gtr = gtr_snapshot.iter().find(|&&(gb, gp)| {
                        (gb - on.start_beat).abs() <= overlap_win_beats
                            && (gp == on.pitch || gp % 12 == on.pitch % 12)
                    });
                    if let Some(&(gb, gp)) = match_gtr {
                        let t_sec = (on.start_beat * secs_per_beat + first_downbeat_sec).max(0.0);
                        let w0 = (t_sec - 0.03).max(0.0);
                        let w1 = t_sec + 0.07;
                        let gtr_mh = gtr_profile.envelope.raw_rms(DynamicsBand::Mid, w0, w1)
                            + gtr_profile.envelope.raw_rms(DynamicsBand::High, w0, w1);
                        let oth_mh = other_profile.envelope.raw_rms(DynamicsBand::Mid, w0, w1)
                            + other_profile.envelope.raw_rms(DynamicsBand::High, w0, w1);
                        if gtr_mh * 1.15 >= oth_mh {
                            return false;
                        } else {
                            drop_from_guitar.push((gb, gp));
                        }
                    }
                    true
                });
            }

            if !drop_from_guitar.is_empty() {
                stage_tracks[g_idx].notes.retain(|gn| {
                    !drop_from_guitar
                        .iter()
                        .any(|&(b, p)| p == gn.pitch && (b - gn.start_beat).abs() < 1e-6)
                });
            }
            stage_tracks.retain(|t| !t.notes.is_empty());
        }
    }

    // 2c. Guitar-Solo Brass De-Doubling:
    // When a distorted Lead Electric Guitar track is active, mute/remove accidental GM Brass
    // doubling during guitar solo phrases and drop stray high-register brass fragments.
    if has_distorted_guitar {
        let lead_intervals: Vec<(f64, f64, u8)> = stage_tracks
            .iter()
            .filter(|t| {
                !t.is_drum
                    && t.preset == "guitar"
                    && (matches!(t.program, 29..=31)
                        || t.suggested_fx_preset.as_deref() == Some("rock-lead-amp"))
            })
            .flat_map(|t| {
                t.notes
                    .iter()
                    .map(|n| (n.start_beat, n.start_beat + n.duration_beats.max(0.25), n.pitch))
            })
            .collect();

        if !lead_intervals.is_empty() {
            let solo_pad_beats = 0.65 * beats_per_sec;
            let unison_beats = 0.15 * beats_per_sec;
            let rescue_dedup_beats = 0.09 * beats_per_sec;
            let gtr_profile = stem_map
                .stem_profile(Some("guitar"))
                .filter(|p| p.p95_rms > 0.0);
            let mut rescued_lead_notes: Vec<TranscribedNote> = Vec::new();

            for tr in &mut stage_tracks {
                if tr.is_drum || tr.preset != "brass" {
                    continue;
                }
                let chord_beats: Vec<f64> = tr
                    .notes
                    .iter()
                    .enumerate()
                    .filter(|(idx, n)| {
                        tr.notes.iter().enumerate().any(|(j, o)| {
                            j != *idx && (o.start_beat - n.start_beat).abs() <= 0.03
                        })
                    })
                    .map(|(_, n)| n.start_beat)
                    .collect();

                tr.notes.retain_mut(|bn| {
                    let in_solo_window = lead_intervals.iter().any(|&(gs, ge, _)| {
                        bn.start_beat >= gs - solo_pad_beats && bn.start_beat <= ge + solo_pad_beats
                    });
                    let gtr_stem_hot = gtr_profile.is_some_and(|gp| {
                        let t_sec = (bn.start_beat * secs_per_beat + first_downbeat_sec).max(0.0);
                        gp.envelope.raw_rms(
                            crate::audio::dynamics::DynamicsBand::Full,
                            (t_sec - 0.04).max(0.0),
                            t_sec + 0.08,
                        ) >= gp.p95_rms * 0.18
                    });
                    if !(in_solo_window || gtr_stem_hot) {
                        return true;
                    }
                    let doubles_lead = lead_intervals.iter().any(|&(gs, _ge, gp)| {
                        (gs - bn.start_beat).abs() <= unison_beats
                            && (gp % 12 == bn.pitch % 12
                                || ((gp as i16 - bn.pitch as i16).abs() % 12) == 7)
                    });
                    if doubles_lead {
                        return false;
                    }
                    if bn.pitch >= 55 {
                        let is_chordal = chord_beats
                            .iter()
                            .any(|&cb| (cb - bn.start_beat).abs() <= 0.03);
                        let already_covered = lead_intervals.iter().any(|&(gs, _ge, gp)| {
                            (gs - bn.start_beat).abs() <= rescue_dedup_beats && gp == bn.pitch
                        }) || rescued_lead_notes.iter().any(|rn| {
                            (rn.start_beat - bn.start_beat).abs() <= rescue_dedup_beats
                                && rn.pitch == bn.pitch
                        });
                        if !is_chordal && !already_covered {
                            rescued_lead_notes.push(bn.clone());
                        }
                        return false;
                    }
                    bn.velocity = ((bn.velocity as f32) * 0.55).round().max(32.0) as u8;
                    true
                });
                if tr.notes.len() < 6 {
                    tr.notes.clear();
                }
            }
            if !rescued_lead_notes.is_empty() {
                if let Some(lead_tr) = stage_tracks.iter_mut().find(|t| {
                    !t.is_drum
                        && t.preset == "guitar"
                        && (matches!(t.program, 29..=31)
                            || t.suggested_fx_preset.as_deref() == Some("rock-lead-amp"))
                }) {
                    lead_tr.notes.extend(rescued_lead_notes);
                    lead_tr.notes.sort_by(|a, b| {
                        a.start_beat
                            .total_cmp(&b.start_beat)
                            .then_with(|| a.pitch.cmp(&b.pitch))
                    });
                }
            }
            stage_tracks.retain(|t| !t.notes.is_empty());
        }
    }

    // 1e. Cross-stem Piano Bleed Arbitration:
    // Demucs `piano.wav` often absorbs distorted guitar overtones and strings in dense rock/symphonic mixes.
    // Prune weak piano bleed when `guitar` or `other` dominates at that timestamp, while preserving solo piano & celesta.
    if let Some(piano_profile) = stem_map
        .stem_profile(Some("piano"))
        .filter(|p| p.p95_rms > 0.0)
    {
        let gtr_env = stem_map
            .stem_profile(Some("guitar"))
            .filter(|p| p.p95_rms > 0.0)
            .map(|p| &p.envelope);
        let oth_env = stem_map
            .stem_profile(Some("other"))
            .filter(|p| p.p95_rms > 0.0)
            .map(|p| &p.envelope);
        if gtr_env.is_some() || oth_env.is_some() {
            use crate::audio::dynamics::DynamicsBand;
            let rival_notes: Vec<(f64, u8)> = stage_tracks
                .iter()
                .filter(|t| {
                    !t.is_drum && matches!(t.source_stem.as_deref(), Some("guitar") | Some("other"))
                })
                .flat_map(|t| t.notes.iter().map(|n| (n.start_beat, n.pitch)))
                .collect();
            let harmonic_win = 0.055 * beats_per_sec;
            for tr in &mut stage_tracks {
                if tr.is_drum
                    || tr.source_stem.as_deref() != Some("piano")
                    || tr.preset != "piano"
                    || tr.program > 7
                {
                    continue;
                }
                tr.notes.retain(|pn| {
                    let t_sec = (pn.start_beat * secs_per_beat + first_downbeat_sec).max(0.0);
                    let w0 = (t_sec - 0.03).max(0.0);
                    let w1 = t_sec + 0.07;
                    let piano_rms = piano_profile.envelope.raw_rms(DynamicsBand::Full, w0, w1);
                    let rival_rms = gtr_env
                        .map(|e| e.raw_rms(DynamicsBand::Full, w0, w1))
                        .unwrap_or(0.0)
                        .max(oth_env.map(|e| e.raw_rms(DynamicsBand::Full, w0, w1)).unwrap_or(0.0));
                    if rival_rms <= 1e-5 || piano_rms >= rival_rms * 0.60 {
                        return true;
                    }
                    if piano_rms < rival_rms * 0.32 {
                        return false;
                    }
                    let has_harmonic_rival = rival_notes.iter().any(|&(rb, rp)| {
                        (rb - pn.start_beat).abs() <= harmonic_win
                            && (rp % 12 == pn.pitch % 12
                                || ((rp as i16 - pn.pitch as i16).abs() % 12) == 7)
                    });
                    !has_harmonic_rival
                });
            }
            stage_tracks.retain(|t| !t.notes.is_empty());
        }
    }

    let mut out: Vec<ParsedMidiTrack> = Vec::with_capacity(stage_tracks.len());

    for mut tr in stage_tracks {
        let is_spiccato_studio = !tr.is_drum
            && tr.bank == HARP_STUDIO_SYNTH_BANK
            && tr.program == STUDIO_SPICCATO_STRINGS_PROGRAM;
        let staccato_strings = is_spiccato_studio
            || tr.name == "Spiccato Strings"
            || (!tr.is_drum
                && tr.preset == "strings"
                && tr.name != "Sustain Strings"
                && !matches!(tr.program, 45 | 46)
                && is_rhythmic_staccato_strings(&tr.notes));
        if tr.is_drum {
            // 2a. Stronger intro/outro phantom drum pruning (<20% of song p95 RMS)
            tr.notes.retain(|n| {
                let t_sec = (n.start_beat * secs_per_beat + first_downbeat_sec).max(0.0);
                !envelope.is_quiet_floor(t_sec, 0.20)
            });
            // 2b. Prune isolated stray drum hits (<5 neighbors within ±1.5s when local RMS < 48% p95)
            let beat_positions: Vec<f64> = tr.notes.iter().map(|n| n.start_beat).collect();
            tr.notes.retain(|n| {
                let t_sec = (n.start_beat * secs_per_beat + first_downbeat_sec).max(0.0);
                if !envelope.is_quiet_floor(t_sec, 0.48) {
                    return true;
                }
                let neighbors = beat_positions
                    .iter()
                    .filter(|&&b| (b - n.start_beat).abs() <= neighbor_window_beats)
                    .count();
                neighbors >= 6 // self + at least 5 neighbors
            });
            // 2c. 35 ms same-pitch drum de-flam
            tr.notes = deduplicate_track_notes(tr.notes, drum_dedup_35ms_beats);
            // 2d. Sub-band drum transient alignment & missed high-energy percussion reinforcement
            // (runs before Step 5 so all existing & reinforced hits share drums.wav RMS velocity scaling)
            if let Some(drums_profile) = stem_map
                .stem_profile(Some("drums"))
                .filter(|p| p.p95_rms > 0.0)
            {
                let is_trap_kit = tr.bank == HARP_STUDIO_SYNTH_BANK
                    || tr.suggested_fx_preset.as_deref() == Some("trap-808-drums");
                reinforce_drum_transients_from_stem(
                    &mut tr.notes,
                    &drums_profile.envelope,
                    envelope,
                    bpm,
                    first_downbeat_sec,
                    is_trap_kit,
                );
            }
        } else if matches!(tr.program, 24..=25 | 104..=107) {
            // 2d. Guitar / Oud de-stutter (65 ms same-pitch dedup + drop <45 ms low-vel micro-glitches)
            tr.notes = clean_plucked_guitar_notes(tr.notes, beats_per_sec);
            // 4. Acoustic / Nylon Guitar & Ethnic Pluck (+40 ms natural ring tail)
            extend_plucked_guitar_tails(&mut tr.notes, 0.040 * beats_per_sec);
        } else {
            tr.notes = deduplicate_track_notes(tr.notes, dedup_25ms_beats);

            // 3. Transient-aware same-pitch legato note-merging & phrase bridging (runs BEFORE
            // brass blip filter so YourMT3+ frame-chunked swells heal into continuous notes).
            let merge_env = stem_map.envelope_for(tr.source_stem.as_deref());
            if staccato_strings {
                merge_same_pitch_legato_notes(
                    &mut tr.notes,
                    merge_env,
                    crate::audio::dynamics::DynamicsBand::Mid,
                    beats_per_sec,
                    first_downbeat_sec,
                    80.0,
                    1.28,
                    0.08,
                );
            } else if is_sustained_track(&tr.preset, tr.program) {
                let (band, max_gap_ms, ratio_th, abs_th) =
                    if matches!(tr.program, 52..=54 | 88..=95) {
                        (crate::audio::dynamics::DynamicsBand::Full, 140.0, 1.85, 0.16)
                    } else if tr.preset == "strings" {
                        (crate::audio::dynamics::DynamicsBand::Mid, 120.0, 1.35, 0.10)
                    } else if tr.preset == "bass" {
                        (crate::audio::dynamics::DynamicsBand::Low, 95.0, 1.45, 0.12)
                    } else if tr.preset == "guitar" && matches!(tr.program, 29..=31) {
                        (crate::audio::dynamics::DynamicsBand::Mid, 95.0, 1.45, 0.12)
                    } else {
                        (crate::audio::dynamics::DynamicsBand::Mid, 100.0, 1.40, 0.11)
                    };
                merge_same_pitch_legato_notes(
                    &mut tr.notes,
                    merge_env,
                    band,
                    beats_per_sec,
                    first_downbeat_sec,
                    max_gap_ms,
                    ratio_th,
                    abs_th,
                );
                bridge_legato_phrases(&mut tr.notes, beats_per_sec);
            }
            if tr.preset == "brass" {
                tr.notes.retain(|n| {
                    (40..=72).contains(&n.pitch) && n.duration_beats >= 0.30 && n.velocity >= 78
                });
            }
        }

        if tr.notes.is_empty() {
            continue;
        }

        // 5. Audio-guided velocity shaping across every note (per-stem envelope when available)
        let track_env = stem_map.envelope_for(tr.source_stem.as_deref());
        let stem_p95 = stem_map
            .stem_profile(tr.source_stem.as_deref())
            .map(|p| p.p95_rms)
            .unwrap_or(0.0);
        let velocity_preset = if !tr.is_drum
            && tr.preset == "strings"
            && matches!(tr.program, 45 | 46 | 108..=111)
        {
            "pluck"
        } else {
            tr.preset.as_str()
        };
        let is_bowed_bass_drone =
            !tr.is_drum && tr.preset == "bass" && tr.bank == 0 && tr.program == 43;
        let is_atmospheric_pad =
            !tr.is_drum && tr.preset == "synth" && matches!(tr.program, 88..=95);
        for n in &mut tr.notes {
            let start_sec = (n.start_beat * secs_per_beat + first_downbeat_sec).max(0.0);
            let mut vel = shape_note_velocity(
                track_env,
                velocity_preset,
                tr.is_drum,
                n.pitch,
                start_sec,
                n.start_beat,
            );
            // Gently clamp velocity ceiling when stem energy is quiet relative to mix
            if !tr.is_drum && mix_p95 > 1e-5 && stem_p95 > 1e-5 {
                let stem_local = track_env.raw_rms(
                    crate::audio::dynamics::DynamicsBand::Full,
                    (start_sec - 0.03).max(0.0),
                    start_sec + 0.07,
                );
                let ratio = (stem_local / mix_p95).clamp(0.0, 1.0);
                if ratio < 0.25 {
                    let ceil = (68.0 + ratio * 160.0).round() as u8;
                    vel = vel.min(ceil);
                }
            }
            // Intro balance (0:00..0:40): soften bowed contrabass drone and lift Atmospheric Pad
            // so the intro swells smoothly instead of being dominated by a loud bowed-bass drone,
            // while keeping drop/chorus bowed bass full and supportive.
            if is_bowed_bass_drone || is_atmospheric_pad {
                let mix_local = envelope.raw_rms(
                    crate::audio::dynamics::DynamicsBand::Full,
                    (start_sec - 0.04).max(0.0),
                    start_sec + 0.08,
                );
                let quiet_intro =
                    start_sec < 40.0 && (mix_p95 <= 1e-5 || mix_local < mix_p95 * 0.62);
                if quiet_intro {
                    if is_bowed_bass_drone {
                        vel = ((vel as f32) * 0.58).round().clamp(24.0, 60.0) as u8;
                    } else if is_atmospheric_pad {
                        vel = ((vel as f32) * 1.24).round().clamp(60.0, 98.0) as u8;
                    }
                } else if is_bowed_bass_drone && start_sec >= 40.0 {
                    vel = ((vel as f32) * 1.15).round().clamp(52.0, 122.0) as u8;
                }
            }
            // Preserve quiet intro/outro bells & pads audibly without lifting lowered intro bass drones
            if !tr.is_drum
                && !is_bowed_bass_drone
                && (start_sec < 16.0 || (song_end_sec > 30.0 && start_sec > song_end_sec - 20.0))
            {
                vel = vel.max(42);
            }
            n.velocity = vel;
        }

        // 5b. Detected-key-aware ghost-note cleanup on melodic tracks:
        // drop short (<0.35 beats), quiet (<72 velocity) out-of-key hallucinations.
        if !tr.is_drum && matches!(tr.preset.as_str(), "strings" | "piano" | "guitar" | "brass") {
            if let Some(scale) = allowed_scale {
                tr.notes.retain(|n| {
                    let in_key = scale[(n.pitch % 12) as usize];
                    in_key || !(n.duration_beats < 0.35 && n.velocity < 72)
                });
            }
        }

        if tr.notes.is_empty() {
            continue;
        }

        // 5c. Subtle musical polish per instrument family (keep low amount on audio-transcribed
        // drums/spiccato so we preserve the original recording's true onset timing and stem-RMS velocities)
        if tr.is_drum {
            humanize_drum_notes(&mut tr.notes, beats_per_sec, 0.12);
        } else if matches!(tr.program, 24..=25 | 104..=107) {
            humanize_plucked_guitar_notes(&mut tr.notes, beats_per_sec, secs_per_beat);
        } else if staccato_strings {
            humanize_spiccato_strings_notes(&mut tr.notes, beats_per_sec, 0.12);
        } else if tr.preset == "piano" {
            humanize_piano_notes(&mut tr.notes, beats_per_sec, 0.35);
        }

        // 6. Audio-guided CC 11 expression (sustained + spiccato) & smart CC 64 re-pedaling (piano/harp/celesta)
        if !tr.is_drum {
            let has_native_cc11 = tr
                .control_events
                .iter()
                .any(|c| matches!(c.kind, ControlEventKind::Cc { controller: 11, .. }));
            let has_native_cc64 = tr
                .control_events
                .iter()
                .any(|c| matches!(c.kind, ControlEventKind::Cc { controller: 64, .. }));

            if !has_native_cc11 && (is_sustained_track(&tr.preset, tr.program) || staccato_strings) {
                let cc11_preset = if is_bowed_bass_drone {
                    "bass_drone"
                } else {
                    tr.preset.as_str()
                };
                let curve = generate_cc11_expression_curve(
                    track_env,
                    cc11_preset,
                    &tr.notes,
                    bpm,
                    first_downbeat_sec,
                );
                for (beat, value) in curve {
                    tr.control_events.push(TranscribedControlEvent {
                        beat,
                        kind: ControlEventKind::Cc {
                            controller: 11,
                            value,
                        },
                    });
                }
            }

            let needs_smart_pedal =
                tr.preset == "piano" || matches!(tr.program, 8..=10 | 46);
            if !has_native_cc64 && needs_smart_pedal {
                let pedal_events = generate_smart_sustain_pedal(&tr.notes, beats_per_sec);
                tr.control_events.extend(pedal_events);
            }

            sort_control_events(&mut tr.control_events);
        }

        out.push(tr);
    }

    // Drop tiny secondary GM bass tracks when a dedicated Studio 808 Sub Bass track is present
    let has_strong_808 = out.iter().any(|t| {
        !t.is_drum && t.bank == HARP_STUDIO_SYNTH_BANK && t.preset == "bass" && t.notes.len() >= 20
    });
    if has_strong_808 {
        out.retain(|t| {
            !(!t.is_drum && t.preset == "bass" && t.bank != HARP_STUDIO_SYNTH_BANK && t.notes.len() < 24)
        });
    }

    // 6b. Verse-vs-Drop Spiccato Strings Restraint:
    // When both Guitar and Spiccato Strings are active, let the Nylon Guitar breathe in quieter
    // verse/breakdown sections (local RMS < 68% p95) by softening Spiccato and pruning quiet unison duplicates.
    let guitar_notes: Vec<(f64, u8)> = out
        .iter()
        .filter(|t| !t.is_drum && t.preset == "guitar")
        .flat_map(|t| t.notes.iter().map(|n| (n.start_beat, n.pitch)))
        .collect();
    if !guitar_notes.is_empty() {
        let unison_window_beats = 0.035 * beats_per_sec;
        for tr in &mut out {
            let is_spic = !tr.is_drum
                && (tr.program == STUDIO_SPICCATO_STRINGS_PROGRAM
                    || tr.program == 45
                    || tr.suggested_fx_preset.as_deref() == Some("orchestral-staccato"));
            if !is_spic {
                continue;
            }
            tr.notes.retain_mut(|n| {
                let t_sec = (n.start_beat * secs_per_beat + first_downbeat_sec).max(0.0);
                let local_rms = envelope.normalized_rms(
                    crate::audio::dynamics::DynamicsBand::Full,
                    (t_sec - 0.04).max(0.0),
                    t_sec + 0.08,
                );
                if local_rms < 0.68 {
                    let has_guitar_unison = guitar_notes.iter().any(|&(gb, gp)| {
                        gp == n.pitch && (gb - n.start_beat).abs() <= unison_window_beats
                    });
                    if has_guitar_unison && n.velocity < 82 {
                        return false;
                    }
                    n.velocity = ((n.velocity as f32 * 0.68).round() as u8).max(28);
                }
                true
            });
        }
    }

    // Sort in producer layout & assign balanced volume + alternating stereo pan per family
    out.sort_by_key(|t| {
        let rank = match t.preset.as_str() {
            "drums" => 0,
            "bass" => 1,
            "guitar" => 2,
            "piano" => 3,
            "strings" => 4,
            "brass" => 5,
            _ => 6,
        };
        (rank, std::cmp::Reverse(t.notes.len()))
    });

    let has_808_sub = out
        .iter()
        .any(|t| !t.is_drum && t.preset == "bass" && t.bank == HARP_STUDIO_SYNTH_BANK);
    let active_mid_families = out
        .iter()
        .filter(|t| !t.is_drum && matches!(t.preset.as_str(), "guitar" | "piano" | "strings"))
        .count();
    let mut family_counts: HashMap<String, usize> = HashMap::new();
    for tr in &mut out {
        let slot_ref = family_counts.entry(tr.preset.clone()).or_insert(0);
        let slot_idx = *slot_ref;
        *slot_ref += 1;
        let (vol, pan) = if !tr.is_drum && tr.preset == "strings" && tr.bank == 0 && tr.program == 40 {
            (90, 8)
        } else if !tr.is_drum && tr.preset == "strings" && (tr.program == 45 || tr.program == STUDIO_SPICCATO_STRINGS_PROGRAM) {
            (86, -22)
        } else if !tr.is_drum
            && tr.preset == "strings"
            && tr.bank == 0
            && matches!(tr.program, 42 | 48)
        {
            (84, 16)
        } else {
            default_track_mix(&tr.preset, slot_idx)
        };
        tr.default_volume = vol;
        tr.default_pan = pan;
        let is_808 = !tr.is_drum && tr.preset == "bass" && tr.bank == HARP_STUDIO_SYNTH_BANK;
        compute_reference_auto_mix(tr, stem_map, is_808);
        if !tr.is_drum && tr.preset == "bass" && tr.bank == 0 && tr.program == 43 {
            // Keep Sub / Bowed Bass Drone supportive rather than overpowering quiet intros
            tr.default_volume = tr.default_volume.clamp(70, 76);
        } else if !tr.is_drum && tr.preset == "synth" && matches!(tr.program, 88..=95) {
            // Lift Atmospheric Pad so smooth 0:00-0:40 swells bloom warmly over the bass drone
            tr.default_volume = tr.default_volume.clamp(88, 95);
        }
        if !has_808_sub
            && active_mid_families >= 3
            && matches!(tr.preset.as_str(), "guitar" | "piano" | "strings")
        {
            if let Some(fx) = tr.suggested_fx_params.as_mut() {
                if let Some(slots) = fx.slots.as_mut() {
                    if let Some(eq) = slots
                        .iter_mut()
                        .find(|s| s.effect == crate::audio::fx::FxEffectType::Eq3)
                    {
                        eq.param2 = eq.param2.saturating_sub(4).max(46);
                    }
                }
            }
        }
        if !tr.is_drum {
            sanitize_track_pitch_bends(&tr.notes, &mut tr.control_events, bpm, false);
        }
    }

    out
}

/// Builds a curated `FxParams` chain matching `src/lib/fxCatalog.ts` preset definitions.
pub fn build_base_fx_params(preset_id: &str) -> crate::audio::fx::FxParams {
    use crate::audio::fx::{FxEffectType, FxParams, FxSlot};
    let mk = |idx: usize, effect: FxEffectType, mix: u8, p1: u8, p2: u8, p3: u8| FxSlot {
        id: format!("auto-{preset_id}-{idx}"),
        effect,
        enabled: true,
        mix,
        param1: p1,
        param2: p2,
        param3: p3,
    };
    let slots = match preset_id {
        "trap-808-drums" => vec![
            mk(0, FxEffectType::Saturator, 70, 32, 48, 54),
            mk(1, FxEffectType::Compressor, 100, 58, 50, 50),
            mk(2, FxEffectType::Reverb, 16, 28, 46, 50),
        ],
        "cinematic-drums" => vec![
            mk(0, FxEffectType::Eq3, 100, 64, 48, 56),
            mk(1, FxEffectType::Saturator, 92, 46, 82, 54),
            mk(2, FxEffectType::Compressor, 100, 72, 72, 50),
            mk(3, FxEffectType::Reverb, 8, 38, 50, 50),
        ],
        "sub-bass-glue" => vec![
            mk(0, FxEffectType::Saturator, 100, 44, 62, 36),
            mk(1, FxEffectType::Filter, 100, 44, 18, 15),
            mk(2, FxEffectType::Compressor, 100, 58, 50, 50),
        ],
        "nylon-oud-pluck" => vec![
            mk(0, FxEffectType::Eq3, 100, 44, 54, 60),
            mk(1, FxEffectType::PingPongDelay, 8, 38, 24, 50),
            mk(2, FxEffectType::Reverb, 16, 40, 62, 50),
        ],
        "rock-lead-amp" => vec![
            mk(0, FxEffectType::GuitarAmp, 100, 68, 58, 52),
            mk(1, FxEffectType::Eq3, 100, 52, 50, 48),
            mk(2, FxEffectType::PingPongDelay, 28, 42, 40, 50),
            mk(3, FxEffectType::Reverb, 30, 74, 52, 50),
        ],
        "electric-bass-punch" => vec![
            mk(0, FxEffectType::Eq3, 100, 72, 42, 32),
            mk(1, FxEffectType::Saturator, 100, 32, 82, 32),
            mk(2, FxEffectType::Compressor, 100, 62, 50, 50),
        ],
        "orchestral-staccato" => vec![
            mk(0, FxEffectType::Eq3, 100, 48, 58, 60),
            mk(1, FxEffectType::Compressor, 100, 42, 50, 50),
            mk(2, FxEffectType::Reverb, 10, 48, 54, 50),
            mk(3, FxEffectType::StereoWidener, 100, 74, 50, 50),
        ],
        "cinematic-strings" => vec![
            mk(0, FxEffectType::Chorus, 28, 42, 24, 50),
            mk(1, FxEffectType::Reverb, 16, 62, 56, 50),
            mk(2, FxEffectType::StereoWidener, 100, 72, 50, 50),
        ],
        "epic-brass" => vec![
            mk(0, FxEffectType::Saturator, 80, 35, 32, 58),
            mk(1, FxEffectType::Compressor, 100, 50, 50, 50),
            mk(2, FxEffectType::Reverb, 16, 58, 52, 50),
        ],
        "warm-piano-hall" => vec![
            mk(0, FxEffectType::Eq3, 100, 54, 50, 46),
            mk(1, FxEffectType::Reverb, 18, 48, 38, 50),
        ],
        "lush-synth-space" => vec![
            mk(0, FxEffectType::Filter, 100, 78, 12, 15),
            mk(1, FxEffectType::Chorus, 30, 45, 28, 50),
            mk(2, FxEffectType::Reverb, 18, 58, 44, 50),
        ],
        _ => vec![mk(0, FxEffectType::Eq3, 100, 50, 50, 50)],
    };
    FxParams {
        bypassed: false,
        slots: Some(slots),
        ..Default::default()
    }
}

/// Computes reference-matched, user-editable volume & modular FX (`Eq3` + role-bounded `Reverb`)
/// from the isolated stem's active RMS and 3-band spectral balance.
pub fn compute_reference_auto_mix(
    track: &mut ParsedMidiTrack,
    stem_map: &crate::audio::dynamics::StemDynamicsMap,
    is_808_sub: bool,
) {
    use crate::audio::fx::{FxEffectType, FxSlot};
    let preset_id = track.suggested_fx_preset.as_deref().unwrap_or("");
    let mut fx = build_base_fx_params(preset_id);
    let slots = fx.slots.get_or_insert_with(Vec::new);

    if !slots.iter().any(|s| s.effect == FxEffectType::Eq3) {
        slots.insert(
            0,
            FxSlot {
                id: "auto-eq3".to_string(),
                effect: FxEffectType::Eq3,
                enabled: true,
                mix: 100,
                param1: 50,
                param2: 50,
                param3: 50,
            },
        );
    }

    let mix_active = stem_map.mix.active_rms();
    if let Some(stem) = stem_map
        .stem_profile(track.source_stem.as_deref())
        .filter(|p| p.p95_rms > 0.0)
    {
        if mix_active > 1e-5 && stem.active_rms > 1e-5 {
            let ratio = (stem.active_rms / mix_active).clamp(0.15, 1.4);
            if is_808_sub {
                let target = (46.0 + (ratio - 0.5) * 10.0).round() as u8;
                track.default_volume = target.clamp(42, 54);
            } else {
                let blended = ((track.default_volume as f32) * 0.45
                    + (72.0 + ratio * 22.0) * 0.55)
                    .round() as u8;
                track.default_volume = blended.clamp(62, 92);
            }
        } else if is_808_sub {
            track.default_volume = track.default_volume.clamp(42, 54);
        }
        if preset_id == "rock-lead-amp" {
            track.default_volume = track.default_volume.clamp(68, 74);
        } else if track.is_drum && preset_id == "cinematic-drums" {
            track.default_volume = track.default_volume.clamp(86, 92);
        }

        let baseline: [f32; 3] = match track.preset.as_str() {
            "guitar" => [0.12, 0.58, 0.30],
            "strings" => [0.16, 0.60, 0.24],
            "brass" => [0.22, 0.62, 0.16],
            "drums" => [0.42, 0.34, 0.24],
            "piano" => [0.20, 0.58, 0.22],
            "bass" => [0.72, 0.22, 0.06],
            _ => [0.25, 0.50, 0.25],
        };

        if let Some(eq) = slots.iter_mut().find(|s| s.effect == FxEffectType::Eq3) {
            if is_808_sub {
                eq.param1 = 28;
                eq.param2 = 64;
                eq.param3 = 56;
            } else if track.is_drum && preset_id == "trap-808-drums" {
                eq.param1 = 36;
                eq.param2 = 60;
                eq.param3 = 62;
            } else if track.is_drum && preset_id == "cinematic-drums" {
                let d_low = ((stem.band_shares[0] - baseline[0]) * 24.0).round() as i16;
                eq.param1 = (eq.param1 as i16 + d_low).clamp(58, 72) as u8;
                eq.param2 = eq.param2.clamp(44, 54);
                eq.param3 = eq.param3.clamp(52, 64);
            } else if track.preset == "bass" && preset_id == "electric-bass-punch" {
                let d_low = ((stem.band_shares[0] - baseline[0]) * 30.0).round() as i16;
                eq.param1 = (eq.param1 as i16 + d_low).clamp(66, 84) as u8;
                eq.param2 = eq.param2.clamp(36, 48);
                eq.param3 = eq.param3.clamp(28, 40);
            } else {
                let d_low = ((stem.band_shares[0] - baseline[0]) * 36.0).round() as i16;
                let d_mid = ((stem.band_shares[1] - baseline[1]) * 28.0).round() as i16;
                let d_high = ((stem.band_shares[2] - baseline[2]) * 40.0).round() as i16;
                eq.param1 = (eq.param1 as i16 + d_low).clamp(32, 68) as u8;
                eq.param2 = (eq.param2 as i16 + d_mid).clamp(32, 64) as u8;
                eq.param3 = (eq.param3 as i16 + d_high).clamp(32, 64) as u8;
            }
        }
    } else if is_808_sub {
        track.default_volume = track.default_volume.clamp(42, 54);
    }

    // Shared "Concert Hall" Reverb Send (2.5-3.0s decay): place Strings, Pads,
    // Orchestral/Rock Drums, Brass, and Lead Guitar in one cohesive acoustic space.
    let is_spiccato = !track.is_drum
        && (track.program == 45
            || track.program == STUDIO_SPICCATO_STRINGS_PROGRAM
            || preset_id == "orchestral-staccato");
    track.default_hall_send = if track.preset == "bass" {
        0
    } else if track.is_drum {
        if track.bank == HARP_STUDIO_SYNTH_BANK || preset_id == "trap-808-drums" {
            10
        } else {
            25
        }
    } else if track.preset == "strings" {
        if is_spiccato { 26 } else { 32 }
    } else if track.preset == "synth" {
        34
    } else if track.preset == "brass" {
        30
    } else if track.preset == "guitar" {
        if preset_id == "rock-lead-amp" || matches!(track.program, 29..=31) {
            28
        } else {
            16
        }
    } else if track.preset == "piano" {
        24
    } else {
        20
    };

    // Role-bounded per-track Reverb mix (kept lighter when Shared Concert Hall carries the room)
    if let Some(rev) = slots.iter_mut().find(|s| s.effect == FxEffectType::Reverb) {
        rev.mix = if track.preset == "guitar" {
            if preset_id == "rock-lead-amp" {
                rev.mix.clamp(24, 32)
            } else {
                rev.mix.clamp(12, 18)
            }
        } else if is_spiccato {
            rev.mix.clamp(8, 14)
        } else if track.preset == "strings" || track.preset == "brass" || track.preset == "synth" {
            rev.mix.clamp(12, 20)
        } else if track.is_drum && preset_id == "trap-808-drums" {
            rev.mix.clamp(14, 20)
        } else if track.is_drum {
            rev.mix.clamp(6, 12)
        } else {
            rev.mix.clamp(12, 22)
        };
    }

    track.suggested_fx_params = Some(fx);
}

/// Transient-aware same-pitch legato note-merging for sustained melodic instruments
/// (Strings, Atmospheric Pads, Lead Guitar, Bowed Contrabass). Merges adjacent same-pitch
/// fragments separated by `<= max_gap_ms` unless the source stem exhibits a fresh transient
/// spike at the second note's onset. Returns the number of merged note fragments.
#[allow(clippy::too_many_arguments)]
pub fn merge_same_pitch_legato_notes(
    notes: &mut Vec<TranscribedNote>,
    stem_env: &AudioDynamicsEnvelope,
    band: crate::audio::dynamics::DynamicsBand,
    beats_per_sec: f64,
    first_downbeat_sec: f64,
    max_gap_ms: f64,
    ratio_thresh: f32,
    abs_p95_thresh: f32,
) -> usize {
    if notes.len() < 2 || beats_per_sec <= 0.0 {
        return 0;
    }
    let secs_per_beat = 1.0 / beats_per_sec;
    let max_gap_beats = (max_gap_ms.max(0.0) / 1000.0) * beats_per_sec;
    let near_zero_gap_beats = 0.015 * beats_per_sec;

    notes.sort_by(|a, b| {
        a.pitch
            .cmp(&b.pitch)
            .then_with(|| a.start_beat.total_cmp(&b.start_beat))
    });

    let mut merged_count = 0usize;
    let mut out: Vec<TranscribedNote> = Vec::with_capacity(notes.len());
    for n in notes.drain(..) {
        if let Some(prev) = out.last_mut() {
            let prev_end = prev.start_beat + prev.duration_beats;
            let gap = n.start_beat - prev_end;
            let combined_dur = prev_end.max(n.start_beat + n.duration_beats) - prev.start_beat;
            if prev.pitch == n.pitch && gap <= max_gap_beats && combined_dur <= 16.0 {
                let t_sec = (n.start_beat * secs_per_beat + first_downbeat_sec).max(0.0);
                let has_transient = gap > near_zero_gap_beats
                    && stem_env.has_fresh_transient(band, t_sec, ratio_thresh, abs_p95_thresh);
                if !has_transient {
                    prev.duration_beats = (combined_dur.clamp(0.0625, 16.0) * 1000.0).round() / 1000.0;
                    prev.velocity = prev.velocity.max(n.velocity);
                    merged_count += 1;
                    continue;
                }
            }
        }
        out.push(n);
    }

    out.sort_by(|a, b| {
        a.start_beat
            .total_cmp(&b.start_beat)
            .then_with(|| a.pitch.cmp(&b.pitch))
    });
    *notes = out;
    merged_count
}

/// Extends outgoing melodic notes across tiny `0..=95 ms` phrase gaps by `~30 ms` for smooth legato.
fn bridge_legato_phrases(notes: &mut [TranscribedNote], beats_per_sec: f64) {
    if notes.len() < 2 {
        return;
    }
    let max_gap_beats = 0.095 * beats_per_sec;
    let overlap_beats = 0.030 * beats_per_sec;

    for i in 0..notes.len() - 1 {
        let cur_end = notes[i].start_beat + notes[i].duration_beats;
        let next_start = notes[i + 1].start_beat;
        let next_pitch = notes[i + 1].pitch;
        if next_pitch == notes[i].pitch || next_start <= notes[i].start_beat + 0.01 {
            continue;
        }
        let gap = next_start - cur_end;
        if gap > 0.0 && gap <= max_gap_beats {
            let extended = (next_start + overlap_beats) - notes[i].start_beat;
            notes[i].duration_beats = (extended.clamp(0.0625, 32.0) * 1000.0).round() / 1000.0;
        }
    }
}

/// Adds a gentle `+tail_beats` ring tail to plucked acoustic/nylon guitar notes without overlapping
/// an immediate same-pitch re-pluck.
fn extend_plucked_guitar_tails(notes: &mut [TranscribedNote], tail_beats: f64) {
    for i in 0..notes.len() {
        let pitch = notes[i].pitch;
        let cur_end = notes[i].start_beat + notes[i].duration_beats;
        let mut limit_end = cur_end + tail_beats;
        for next in &notes[i + 1..] {
            if next.start_beat >= limit_end {
                break;
            }
            if next.pitch == pitch {
                limit_end = limit_end.min((next.start_beat - 0.01).max(cur_end));
                break;
            }
        }
        let new_dur = (limit_end - notes[i].start_beat).clamp(notes[i].duration_beats, 32.0);
        notes[i].duration_beats = (new_dur * 1000.0).round() / 1000.0;
    }
}

/// Generates clean harmonic re-pedaling (`CC 64`) for Piano, Harp, and Celesta tracks:
/// holds sustain through chord voicings, lifts and re-depresses on bass/root note changes or
/// every 4 beats, and lifts cleanly at phrase endings.
fn generate_smart_sustain_pedal(
    notes: &[TranscribedNote],
    beats_per_sec: f64,
) -> Vec<TranscribedControlEvent> {
    if notes.is_empty() {
        return Vec::new();
    }

    let cluster_window = 0.045 * beats_per_sec;
    let rest_lift_gap = 0.250 * beats_per_sec;
    let repedal_lead = (0.015 * beats_per_sec).max(0.005);

    // Group near-simultaneous notes into onset clusters: (beat, min_pitch, max_end_beat)
    let mut clusters: Vec<(f64, u8, f64)> = Vec::new();
    for n in notes {
        let end = n.start_beat + n.duration_beats;
        if let Some(last) = clusters.last_mut() {
            if (n.start_beat - last.0).abs() <= cluster_window {
                last.1 = last.1.min(n.pitch);
                last.2 = last.2.max(end);
                continue;
            }
        }
        clusters.push((n.start_beat, n.pitch, end));
    }

    let mut events: Vec<TranscribedControlEvent> = Vec::new();
    let round_b = |b: f64| (b.max(0.0) * 1000.0).round() / 1000.0;

    let mut pedal_down = false;
    let mut held_root: u8 = 0;
    let mut pedal_down_beat: f64 = 0.0;
    let mut active_end_beat: f64 = 0.0;

    for &(beat, root_pitch, end_beat) in &clusters {
        if pedal_down && beat > active_end_beat + rest_lift_gap {
            // Phrase ended into silence -> lift pedal cleanly
            events.push(TranscribedControlEvent {
                beat: round_b(active_end_beat + 0.02),
                kind: ControlEventKind::Cc {
                    controller: 64,
                    value: 0,
                },
            });
            pedal_down = false;
        }

        if !pedal_down {
            events.push(TranscribedControlEvent {
                beat: round_b(beat),
                kind: ControlEventKind::Cc {
                    controller: 64,
                    value: 127,
                },
            });
            pedal_down = true;
            held_root = root_pitch;
            pedal_down_beat = beat;
            active_end_beat = end_beat;
        } else {
            let root_changed = root_pitch != held_root && (root_pitch <= 64 || held_root <= 64);
            let bar_elapsed = (beat - pedal_down_beat) >= 4.0;
            if root_changed || bar_elapsed {
                let lift_beat = round_b((beat - repedal_lead).max(pedal_down_beat + 0.005));
                events.push(TranscribedControlEvent {
                    beat: lift_beat,
                    kind: ControlEventKind::Cc {
                        controller: 64,
                        value: 0,
                    },
                });
                events.push(TranscribedControlEvent {
                    beat: round_b(beat),
                    kind: ControlEventKind::Cc {
                        controller: 64,
                        value: 127,
                    },
                });
                held_root = root_pitch;
                pedal_down_beat = beat;
            }
            active_end_beat = active_end_beat.max(end_beat);
        }
    }

    if pedal_down {
        events.push(TranscribedControlEvent {
            beat: round_b(active_end_beat + 0.02),
            kind: ControlEventKind::Cc {
                controller: 64,
                value: 0,
            },
        });
    }

    events
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DrumClass {
    Kick,
    Snare,
    Hat,
    Tom,
    Cymbal,
    Other,
}

fn classify_drum_pitch(pitch: u8) -> DrumClass {
    match pitch {
        35 | 36 => DrumClass::Kick,
        37..=40 => DrumClass::Snare,
        42 | 44 | 46 => DrumClass::Hat,
        41 | 43 | 45 | 47 | 48 | 50 => DrumClass::Tom,
        49 | 51..=53 | 55 | 57 | 59 => DrumClass::Cymbal,
        _ => DrumClass::Other,
    }
}

/// Fuses neural `ADTOF` drum hits (high-precision Kick/Snare/Tom/Hat/Cymbal backbone)
/// with `YourMT3+` drum hits (retaining auxiliary percussion & hits outside a 25ms window).
pub fn merge_drum_tracks(
    yourmt3_drums: &[TranscribedNote],
    adtof_drums: &[TranscribedNote],
    bpm: f32,
) -> Vec<TranscribedNote> {
    if adtof_drums.is_empty() {
        return yourmt3_drums.to_vec();
    }
    if yourmt3_drums.is_empty() {
        return adtof_drums.to_vec();
    }

    let dedup_beats = 0.045 * ((bpm.clamp(40.0, 240.0) as f64) / 60.0);
    let mut merged: Vec<TranscribedNote> = adtof_drums.to_vec();

    for hit in yourmt3_drums {
        let hit_class = classify_drum_pitch(hit.pitch);
        let duplicate_in_adtof = adtof_drums.iter().any(|a| {
            classify_drum_pitch(a.pitch) == hit_class
                && (a.start_beat - hit.start_beat).abs() <= dedup_beats
        });
        if !duplicate_in_adtof {
            merged.push(hit.clone());
        }
    }

    merged.sort_by(|a, b| {
        a.start_beat
            .total_cmp(&b.start_beat)
            .then_with(|| a.pitch.cmp(&b.pitch))
    });
    merged
}

/// Micro-aligns misplaced drum hits (`6..=38 ms`) and reinforces missed high-energy
/// percussion impacts (low-end kick/taiko, mid-band snare/tom, high-band crash/hat) using
/// the isolated `drums.wav` stem's sub-band onset peaks, preserving original hit velocities.
/// Returns `(aligned_count, added_count)`.
pub fn reinforce_drum_transients_from_stem(
    notes: &mut Vec<TranscribedNote>,
    drums_env: &AudioDynamicsEnvelope,
    mix_env: &AudioDynamicsEnvelope,
    bpm: f32,
    first_downbeat_sec: f64,
    is_electronic_trap: bool,
) -> (usize, usize) {
    use crate::audio::dynamics::DynamicsBand;

    if notes.is_empty() || drums_env.p95_full() <= 1e-5 {
        return (0, 0);
    }

    let safe_bpm = bpm.clamp(40.0, 240.0) as f64;
    let bps = safe_bpm / 60.0;
    let spb = 1.0 / bps;

    let low_peaks = drums_env.detect_subband_transients(DynamicsBand::Low, 0.80, 0.45, 0.14);
    let mid_peaks = drums_env.detect_subband_transients(DynamicsBand::Mid, 1.15, 0.60, 0.16);
    let high_peaks = drums_env.detect_subband_transients(DynamicsBand::High, 1.00, 0.55, 0.16);

    if low_peaks.is_empty() && mid_peaks.is_empty() && high_peaks.is_empty() {
        return (0, 0);
    }

    let first_drum_sec = notes
        .iter()
        .map(|n| n.start_beat * spb + first_downbeat_sec)
        .fold(f64::INFINITY, f64::min);
    let last_drum_sec = notes
        .iter()
        .map(|n| n.start_beat * spb + first_downbeat_sec)
        .fold(0.0f64, f64::max);

    // Step A: Micro-align clearly drifted existing hits (22..=42 ms off sub-frame peak) without
    // disturbing already-locked ADTOF hits (<= 22 ms).
    let mut aligned_count = 0usize;
    for hit in notes.iter_mut() {
        let peaks = match hit.pitch {
            35 | 36 | 41 | 43 => &low_peaks,
            37..=40 | 45 | 47 | 48 | 50 => &mid_peaks,
            42 | 44 | 46 | 49 | 51..=53 | 55 | 57 | 59 => &high_peaks,
            _ => continue,
        };
        if peaks.is_empty() {
            continue;
        }
        let t_sec = hit.start_beat * spb + first_downbeat_sec;
        let mut best_diff = f64::INFINITY;
        let mut best_t = t_sec;
        for pk in peaks {
            let diff = (pk.time_sec - t_sec).abs();
            if diff < best_diff {
                best_diff = diff;
                best_t = pk.time_sec;
            }
        }
        if (0.022..=0.042).contains(&best_diff) && best_t >= first_downbeat_sec {
            let snapped_sec = t_sec + (best_t - t_sec) * 0.50;
            hit.start_beat = round_beat((snapped_sec - first_downbeat_sec).max(0.0) * bps);
            aligned_count += 1;
        }
    }

    let in_reinforce_window = |t_sec: f64, norm_flux: f32| -> bool {
        if t_sec < first_downbeat_sec || mix_env.is_quiet_floor(t_sec, 0.22) {
            return false;
        }
        if t_sec >= first_drum_sec - 0.15 && t_sec <= last_drum_sec + 0.25 {
            return true;
        }
        // Rescue isolated huge orchestral taiko/snare impacts after quiet intro (>= 15.0s)
        t_sec >= 15.0 && t_sec <= last_drum_sec + 0.25 && norm_flux >= 1.45
    };

    let vel_from_peak = |norm_rms: f32, lo: f32, hi: f32| -> u8 {
        let r = (norm_rms / 1.15).clamp(0.0, 1.0).powf(0.80);
        (lo + (hi - lo) * r).round().clamp(lo, hi) as u8
    };

    let mut added: Vec<TranscribedNote> = Vec::new();
    let has_class_near = |existing: &[TranscribedNote],
                          extra: &[TranscribedNote],
                          t_sec: f64,
                          tol_sec: f64,
                          pred: fn(DrumClass) -> bool|
     -> bool {
        let check = |n: &TranscribedNote| {
            pred(classify_drum_pitch(n.pitch))
                && ((n.start_beat * spb + first_downbeat_sec) - t_sec).abs() <= tol_sec
        };
        existing.iter().any(check) || extra.iter().any(check)
    };

    // Step B1: Reinforce missed Low-band impacts (Kick 36 / Low Floor Tom / Taiko 41)
    for pk in &low_peaks {
        if !in_reinforce_window(pk.time_sec, pk.norm_flux) {
            continue;
        }
        if has_class_near(notes, &added, pk.time_sec, 0.085, |c| {
            matches!(c, DrumClass::Kick | DrumClass::Tom)
        }) {
            continue;
        }
        let raw_low = drums_env.raw_rms(
            DynamicsBand::Low,
            (pk.time_sec - 0.01).max(0.0),
            pk.time_sec + 0.05,
        );
        let raw_mid = drums_env.raw_rms(
            DynamicsBand::Mid,
            (pk.time_sec - 0.01).max(0.0),
            pk.time_sec + 0.05,
        );
        let pitch = if !is_electronic_trap
            && pk.norm_rms >= 0.70
            && raw_mid >= raw_low * 0.55
            && pk.norm_flux < 1.20
        {
            41 // Low Floor Tom / Taiko boom
        } else {
            36 // Kick
        };
        let beat = round_beat((pk.time_sec - first_downbeat_sec).max(0.0) * bps);
        added.push(TranscribedNote {
            pitch,
            start_beat: beat,
            duration_beats: 0.25,
            velocity: vel_from_peak(pk.norm_rms, 66.0, 124.0),
            label: drum_note_to_label(pitch).to_string(),
        });
    }

    // Step B2: Reinforce missed major Mid-band impacts (Snare 38 / Mid Tom 47)
    for pk in &mid_peaks {
        if !in_reinforce_window(pk.time_sec, pk.norm_flux) {
            continue;
        }
        if has_class_near(notes, &added, pk.time_sec, 0.105, |c| {
            matches!(c, DrumClass::Snare | DrumClass::Tom)
        }) {
            continue;
        }
        let raw_low = drums_env.raw_rms(
            DynamicsBand::Low,
            (pk.time_sec - 0.01).max(0.0),
            pk.time_sec + 0.05,
        );
        let raw_mid = drums_env.raw_rms(
            DynamicsBand::Mid,
            (pk.time_sec - 0.01).max(0.0),
            pk.time_sec + 0.05,
        );
        let raw_high = drums_env.raw_rms(
            DynamicsBand::High,
            (pk.time_sec - 0.01).max(0.0),
            pk.time_sec + 0.05,
        );
        let kick_coincident = has_class_near(notes, &added, pk.time_sec, 0.045, |c| {
            matches!(c, DrumClass::Kick)
        });
        if kick_coincident && (raw_mid < raw_low * 0.65 || raw_high < raw_mid * 0.30) {
            continue;
        }
        let pitch = if is_electronic_trap || raw_high >= raw_mid * 0.25 {
            38 // Snare
        } else {
            47 // Mid Tom
        };
        let beat = round_beat((pk.time_sec - first_downbeat_sec).max(0.0) * bps);
        added.push(TranscribedNote {
            pitch,
            start_beat: beat,
            duration_beats: 0.25,
            velocity: vel_from_peak(pk.norm_rms, 64.0, 122.0),
            label: drum_note_to_label(pitch).to_string(),
        });
    }

    // Step B3: Reinforce missed High-band Crash Cymbals (49) on unmistakable phrase impacts
    // (>= 2.0s apart so long cymbal washes never mask consecutive snare/hat onsets) and strong Hats (42).
    let mut last_added_crash_sec = -10.0f64;
    for pk in &high_peaks {
        if !in_reinforce_window(pk.time_sec, pk.norm_flux) {
            continue;
        }
        if pk.is_long_cymbal
            && !is_electronic_trap
            && pk.norm_rms >= 0.88
            && (pk.time_sec - last_added_crash_sec) >= 2.00
        {
            if has_class_near(notes, &added, pk.time_sec, 0.200, |c| {
                matches!(c, DrumClass::Cymbal)
            }) {
                continue;
            }
            let beat = round_beat((pk.time_sec - first_downbeat_sec).max(0.0) * bps);
            added.push(TranscribedNote {
                pitch: 49, // Crash Cymbal
                start_beat: beat,
                duration_beats: 0.5,
                velocity: vel_from_peak(pk.norm_rms, 72.0, 106.0),
                label: drum_note_to_label(49).to_string(),
            });
            last_added_crash_sec = pk.time_sec;
        } else if pk.norm_flux >= 1.45 {
            if has_class_near(notes, &added, pk.time_sec, 0.095, |c| {
                matches!(c, DrumClass::Hat | DrumClass::Cymbal)
            }) {
                continue;
            }
            let beat = round_beat((pk.time_sec - first_downbeat_sec).max(0.0) * bps);
            added.push(TranscribedNote {
                pitch: 42, // Closed Hi-Hat
                start_beat: beat,
                duration_beats: 0.25,
                velocity: vel_from_peak(pk.norm_rms, 54.0, 96.0),
                label: drum_note_to_label(42).to_string(),
            });
        }
    }

    let added_count = added.len();
    if added_count > 0 {
        notes.extend(added);
    }
    if aligned_count > 0 || added_count > 0 {
        *notes = deduplicate_track_notes(std::mem::take(notes), 0.035 * bps);
        notes.sort_by(|a, b| {
            a.start_beat
                .total_cmp(&b.start_beat)
                .then_with(|| a.pitch.cmp(&b.pitch))
        });
    }

    (aligned_count, added_count)
}

/// Fuses neural `ADTOF`, pure-Rust multi-band `drums.wav` hits, and optional `YourMT3+` hits
/// into one clean groove, ensuring quiet verse drums are never dropped and stray acoustic
/// toms are cleaned up when electronic/trap kit character is detected.
pub fn fuse_hybrid_drums(
    adtof_drums: &[TranscribedNote],
    rust_hybrid_drums: &[TranscribedNote],
    yourmt3_drums: &[TranscribedNote],
    bpm: f32,
    is_electronic_trap: bool,
) -> Vec<TranscribedNote> {
    fuse_hybrid_drums_with_env(
        adtof_drums,
        rust_hybrid_drums,
        yourmt3_drums,
        None,
        bpm,
        0.0,
        is_electronic_trap,
    )
}

/// Stem-verified drum fusion: when `drums_env` (`drums.wav`) is provided, validates and
/// sub-frame aligns Rust hybrid Kick/Snare/Hat hits against real `drums.wav` sub-band
/// transients, eliminating noisy phantom hi-hats on acoustic/rock/orchestral kits while
/// recovering missed kicks & backbeat snares inside tight `±115 ms` ADTOF windows.
pub fn fuse_hybrid_drums_with_env(
    adtof_drums: &[TranscribedNote],
    rust_hybrid_drums: &[TranscribedNote],
    yourmt3_drums: &[TranscribedNote],
    drums_env: Option<&AudioDynamicsEnvelope>,
    bpm: f32,
    first_downbeat_sec: f64,
    is_electronic_trap: bool,
) -> Vec<TranscribedNote> {
    use crate::audio::dynamics::{DynamicsBand, SubBandTransientPeak};

    let bps = (bpm.clamp(40.0, 240.0) as f64) / 60.0;
    let spb = 1.0 / bps;
    let dedup_beats = 0.065 * bps;
    let env_active = drums_env.filter(|e| e.p95_full() > 1e-5);
    let mut merged: Vec<TranscribedNote> = adtof_drums.to_vec();

    if let Some(env) = env_active.filter(|_| !is_electronic_trap) {
        let low_peaks = env.detect_subband_transients(DynamicsBand::Low, 0.45, 0.22, 0.10);
        let mid_peaks = env.detect_subband_transients(DynamicsBand::Mid, 0.55, 0.25, 0.10);
        let high_peaks = env.detect_subband_transients(DynamicsBand::High, 0.65, 0.30, 0.085);

        let nearest_peak = |peaks: &[SubBandTransientPeak],
                            t_sec: f64,
                            max_dist: f64|
         -> Option<SubBandTransientPeak> {
            let mut best: Option<(f64, SubBandTransientPeak)> = None;
            for &pk in peaks {
                let d = (pk.time_sec - t_sec).abs();
                if d <= max_dist && best.map(|(bd, _)| d < bd).unwrap_or(true) {
                    best = Some((d, pk));
                }
            }
            best.map(|(_, pk)| pk)
        };

        let ks_window = 0.115 * bps;
        let acoustic_hat_window = if adtof_drums.len() >= 40 {
            0.22 * bps
        } else {
            dedup_beats
        };

        for hit in rust_hybrid_drums {
            let hit_class = classify_drum_pitch(hit.pitch);
            let t_sec = hit.start_beat * spb + first_downbeat_sec;
            if env.is_quiet_floor(t_sec, 0.12) {
                continue;
            }
            let mut candidate = hit.clone();

            let accepted = match hit_class {
                DrumClass::Kick => {
                    let covered = adtof_drums.iter().any(|e| {
                        matches!(classify_drum_pitch(e.pitch), DrumClass::Kick | DrumClass::Tom)
                            && (e.start_beat - hit.start_beat).abs() <= ks_window
                    });
                    if covered {
                        false
                    } else if let Some(pk) = nearest_peak(&low_peaks, t_sec, 0.045) {
                        // Only nudge 5 ms Rust timestamp if clearly drifted (> 20 ms)
                        if (pk.time_sec - t_sec).abs() > 0.020 {
                            candidate.start_beat =
                                round_beat((pk.time_sec - first_downbeat_sec).max(0.0) * bps);
                        }
                        true
                    } else {
                        // Allow quieter real verse kicks/taikos backed by a local Low transient
                        env.has_fresh_transient(DynamicsBand::Low, t_sec, 1.22, 0.06)
                    }
                }
                DrumClass::Snare => {
                    let covered = adtof_drums.iter().any(|e| {
                        matches!(classify_drum_pitch(e.pitch), DrumClass::Snare | DrumClass::Tom)
                            && (e.start_beat - hit.start_beat).abs() <= ks_window
                    });
                    if covered {
                        false
                    } else {
                        let pk_opt = nearest_peak(&mid_peaks, t_sec, 0.045);
                        let has_mid_trans = pk_opt.is_some()
                            || env.has_fresh_transient(DynamicsBand::Mid, t_sec, 1.22, 0.06);
                        if !has_mid_trans {
                            false
                        } else {
                            let ref_t = pk_opt.map(|p| p.time_sec).unwrap_or(t_sec);
                            let kick_near = merged.iter().any(|e| {
                                classify_drum_pitch(e.pitch) == DrumClass::Kick
                                    && ((e.start_beat * spb + first_downbeat_sec) - ref_t).abs()
                                        <= 0.045
                            });
                            let raw_low = env.raw_rms(
                                DynamicsBand::Low,
                                (ref_t - 0.01).max(0.0),
                                ref_t + 0.05,
                            );
                            let raw_mid = env.raw_rms(
                                DynamicsBand::Mid,
                                (ref_t - 0.01).max(0.0),
                                ref_t + 0.05,
                            );
                            if kick_near && raw_mid < raw_low * 0.55 {
                                false
                            } else {
                                if let Some(pk) = pk_opt {
                                    if (pk.time_sec - t_sec).abs() > 0.020 {
                                        candidate.start_beat = round_beat(
                                            (pk.time_sec - first_downbeat_sec).max(0.0) * bps,
                                        );
                                    }
                                }
                                if candidate.pitch == 39 {
                                    candidate.pitch = 38;
                                    candidate.label = drum_note_to_label(38).to_string();
                                }
                                true
                            }
                        }
                    }
                }
                DrumClass::Hat => {
                    let covered = adtof_drums.iter().any(|e| {
                        matches!(classify_drum_pitch(e.pitch), DrumClass::Hat | DrumClass::Cymbal)
                            && (e.start_beat - hit.start_beat).abs() <= acoustic_hat_window
                    });
                    if covered {
                        false
                    } else {
                        // Prune false hats triggered during a sustained crash cymbal wash plateau
                        // while preserving genuine quiet rhythmic ticks/shakers (e.g. 30-75s ostinato).
                        let inside_crash_tail = high_peaks.iter().any(|pk| {
                            pk.is_long_cymbal
                                && t_sec >= pk.time_sec + 0.040
                                && t_sec <= pk.time_sec + 0.350
                        });
                        let high_norm = env.normalized_rms(
                            DynamicsBand::High,
                            (t_sec - 0.02).max(0.0),
                            t_sec + 0.04,
                        );
                        let is_wash_plateau = high_norm >= 0.45
                            && !env.has_fresh_transient(DynamicsBand::High, t_sec, 1.15, 0.04);
                        let is_long_crash_hit = nearest_peak(&high_peaks, t_sec, 0.035)
                            .map(|pk| pk.is_long_cymbal)
                            .unwrap_or(false);
                        !(inside_crash_tail || is_wash_plateau || is_long_crash_hit)
                    }
                }
                _ => {
                    let covered = adtof_drums.iter().any(|e| {
                        classify_drum_pitch(e.pitch) == hit_class
                            && (e.start_beat - hit.start_beat).abs() <= ks_window
                    });
                    !covered
                }
            };

            if accepted {
                let dup_win = match hit_class {
                    DrumClass::Hat => 0.045 * bps,
                    _ => dedup_beats,
                };
                let duplicate = merged.iter().any(|existing| {
                    classify_drum_pitch(existing.pitch) == hit_class
                        && (existing.start_beat - candidate.start_beat).abs() <= dup_win
                });
                if !duplicate {
                    merged.push(candidate);
                }
            }
        }
    } else {
        // Legacy envelope-free fallback: only pull Kick/Snare/Clap from Rust hybrid inside
        // genuine ADTOF gaps (>= 0.75s) when ADTOF already extracted a strong backbone.
        let adtof_gap_beats = if adtof_drums.len() >= 40 {
            0.75 * bps
        } else {
            dedup_beats
        };
        let hat_coverage_beats = if adtof_drums.len() >= 40 {
            0.35 * bps
        } else {
            dedup_beats
        };
        for hit in rust_hybrid_drums {
            let hit_class = classify_drum_pitch(hit.pitch);
            let window = match hit_class {
                DrumClass::Hat => hat_coverage_beats,
                _ => adtof_gap_beats,
            };
            let covered_by_adtof = adtof_drums.iter().any(|existing| {
                classify_drum_pitch(existing.pitch) == hit_class
                    && (existing.start_beat - hit.start_beat).abs() <= window
            });
            if !covered_by_adtof {
                let duplicate = merged.iter().any(|existing| {
                    classify_drum_pitch(existing.pitch) == hit_class
                        && (existing.start_beat - hit.start_beat).abs() <= dedup_beats
                });
                if !duplicate {
                    merged.push(hit.clone());
                }
            }
        }
    }

    // Add missing auxiliary hits from YourMT3+
    for hit in yourmt3_drums {
        let hit_class = classify_drum_pitch(hit.pitch);
        if is_electronic_trap && hit_class == DrumClass::Tom && hit.velocity < 78 {
            continue;
        }
        let duplicate = merged.iter().any(|existing| {
            classify_drum_pitch(existing.pitch) == hit_class
                && (existing.start_beat - hit.start_beat).abs() <= dedup_beats
        });
        if !duplicate {
            merged.push(hit.clone());
        }
    }

    // When electronic/trap is detected, normalize stray low-confidence acoustic toms to Kick/Snare
    if is_electronic_trap {
        merged.retain(|hit| {
            !(classify_drum_pitch(hit.pitch) == DrumClass::Tom && hit.velocity < 62)
        });
    }

    // Soft rhythmic pocket attraction within ±22 ms (pull 65% toward 1/16th, or 1/32nd for rapid hat rolls).
    // Skip rigid constant-BPM grid snapping on acoustic/orchestral tracks when `drums.wav` is present
    // so live-tempo drum hits stay locked to real audio transients rather than drifting onto a static grid.
    if env_active.is_none() || is_electronic_trap {
        let pocket_win_beats = 0.022 * bps;
        let mut hat_beats: Vec<f64> = merged
            .iter()
            .filter(|h| classify_drum_pitch(h.pitch) == DrumClass::Hat)
            .map(|h| h.start_beat)
            .collect();
        hat_beats.sort_by(|a, b| a.total_cmp(b));

        for hit in &mut merged {
            let is_rapid_hat = if classify_drum_pitch(hit.pitch) == DrumClass::Hat {
                let pos = hat_beats.partition_point(|&b| b < hit.start_beat - 1e-6);
                let prev_ioi = if pos > 0 {
                    (hit.start_beat - hat_beats[pos - 1]).abs()
                } else {
                    1.0
                };
                let next_ioi = if pos + 1 < hat_beats.len() {
                    (hat_beats[pos + 1] - hit.start_beat).abs()
                } else {
                    1.0
                };
                prev_ioi.min(next_ioi) < 0.19
            } else {
                false
            };
            let grid = if is_rapid_hat { 0.125 } else { 0.25 };
            let nearest = (hit.start_beat / grid).round() * grid;
            let err = hit.start_beat - nearest;
            if err.abs() <= pocket_win_beats {
                hit.start_beat =
                    ((hit.start_beat - err * 0.65).max(0.0) * 1000.0).round() / 1000.0;
            }
        }
    }

    let hat_dedup_beats = 0.035 * bps;
    // Final same-DrumClass deduplication (35 ms for fast hi-hat rolls, 65 ms for Kick/Snare/Clap)
    merged.sort_by(|a, b| {
        a.start_beat
            .total_cmp(&b.start_beat)
            .then_with(|| a.pitch.cmp(&b.pitch))
    });
    let mut final_hits: Vec<TranscribedNote> = Vec::with_capacity(merged.len());
    for hit in merged {
        let hit_class = classify_drum_pitch(hit.pitch);
        let class_window = match hit_class {
            DrumClass::Hat => hat_dedup_beats,
            _ => dedup_beats,
        };
        let mut replaced = false;
        for prev in final_hits.iter_mut().rev() {
            if hit.start_beat - prev.start_beat > dedup_beats {
                break;
            }
            if hit.start_beat - prev.start_beat <= class_window
                && classify_drum_pitch(prev.pitch) == hit_class
            {
                if hit.velocity > prev.velocity {
                    *prev = hit.clone();
                }
                replaced = true;
                break;
            }
        }
        if !replaced {
            final_hits.push(hit);
        }
    }
    final_hits
}

/// Fuses Spotify `Basic Pitch` ONNX guitar transcription (sharp 16th-note onsets & expressive pitch bends)
/// with `YourMT3+` guitar tracks (preserving guitar instrument classification & chordal backup).
/// Returns `yourmt3_tracks` unchanged whenever `basic_pitch_tracks` has no notes.
pub fn fuse_guitar_transcriptions(
    yourmt3_tracks: Vec<ParsedMidiTrack>,
    basic_pitch_tracks: &[ParsedMidiTrack],
    bpm: f32,
    guitar_timbre: crate::audio::stem_midi::GuitarTimbre,
) -> Vec<ParsedMidiTrack> {
    use crate::audio::stem_midi::GuitarTimbre;

    let (default_name, default_program, default_fx) = match guitar_timbre {
        GuitarTimbre::DistortedElectric => ("Rock Electric Guitar", 30u8, "rock-lead-amp"),
        GuitarTimbre::CleanElectric => ("Clean Electric Guitar", 27u8, "dreamy-guitar"),
        GuitarTimbre::AcousticNylon => ("Nylon Guitar", 24u8, "nylon-oud-pluck"),
    };

    let bp_notes: Vec<TranscribedNote> = basic_pitch_tracks
        .iter()
        .filter(|t| !t.is_drum)
        .flat_map(|t| t.notes.iter().cloned())
        .collect();
    if bp_notes.is_empty() {
        return yourmt3_tracks;
    }

    let bp_bends: Vec<TranscribedControlEvent> = basic_pitch_tracks
        .iter()
        .filter(|t| !t.is_drum)
        .flat_map(|t| t.control_events.iter().cloned())
        .filter(|c| matches!(c.kind, ControlEventKind::PitchBend { .. }))
        .collect();

    if yourmt3_tracks.is_empty() {
        let mut tr = ParsedMidiTrack {
            name: default_name.to_string(),
            preset: "guitar".to_string(),
            is_drum: false,
            bank: 0,
            program: default_program,
            suggested_fx_preset: Some(default_fx.to_string()),
            suggested_fx_params: None,
            sfz_instrument_id: None,
            default_sidechain_duck: 0,
            default_hall_send: 0,
            source_stem: Some("guitar".to_string()),
            notes: bp_notes,
            control_events: bp_bends,
            default_volume: 82,
            default_pan: 18,
        };
        tr.notes.sort_by(|a, b| {
            a.start_beat
                .total_cmp(&b.start_beat)
                .then_with(|| a.pitch.cmp(&b.pitch))
        });
        sanitize_track_pitch_bends(&tr.notes, &mut tr.control_events, bpm, true);
        return vec![tr];
    }

    let bps = (bpm.clamp(40.0, 240.0) as f64) / 60.0;
    let win_beats = 0.042 * bps;

    let mut out = yourmt3_tracks;
    let target_idx = match guitar_timbre {
        GuitarTimbre::DistortedElectric => out
            .iter()
            .position(|t| !t.is_drum && t.preset == "guitar" && matches!(t.program, 29..=31))
            .or_else(|| out.iter().position(|t| !t.is_drum && t.preset == "guitar"))
            .or_else(|| out.iter().position(|t| !t.is_drum)),
        GuitarTimbre::CleanElectric => out
            .iter()
            .position(|t| !t.is_drum && t.preset == "guitar" && matches!(t.program, 26..=28))
            .or_else(|| out.iter().position(|t| !t.is_drum && t.preset == "guitar"))
            .or_else(|| out.iter().position(|t| !t.is_drum)),
        GuitarTimbre::AcousticNylon => out
            .iter()
            .position(|t| !t.is_drum && t.preset == "guitar")
            .or_else(|| out.iter().position(|t| !t.is_drum)),
    };

    let Some(target_idx) = target_idx else {
        let mut tr = ParsedMidiTrack {
            name: default_name.to_string(),
            preset: "guitar".to_string(),
            is_drum: false,
            bank: 0,
            program: default_program,
            suggested_fx_preset: Some(default_fx.to_string()),
            suggested_fx_params: None,
            sfz_instrument_id: None,
            default_sidechain_duck: 0,
            default_hall_send: 0,
            source_stem: Some("guitar".to_string()),
            notes: bp_notes,
            control_events: bp_bends,
            default_volume: 82,
            default_pan: 18,
        };
        tr.notes.sort_by(|a, b| {
            a.start_beat
                .total_cmp(&b.start_beat)
                .then_with(|| a.pitch.cmp(&b.pitch))
        });
        sanitize_track_pitch_bends(&tr.notes, &mut tr.control_events, bpm, true);
        out.push(tr);
        return out;
    };

    let should_promote = out[target_idx].preset != "guitar"
        || match guitar_timbre {
            GuitarTimbre::DistortedElectric => !matches!(out[target_idx].program, 29..=31),
            GuitarTimbre::CleanElectric => !matches!(out[target_idx].program, 26..=28),
            GuitarTimbre::AcousticNylon => false,
        };
    if should_promote {
        out[target_idx].preset = "guitar".to_string();
        out[target_idx].program = default_program;
        out[target_idx].name = default_name.to_string();
        out[target_idx].suggested_fx_preset = Some(default_fx.to_string());
    }

    if guitar_timbre == GuitarTimbre::DistortedElectric {
        // Merge all distorted-guitar tracks (e.g. rhythm prog=30 + remapped lead solo prog=65->30)
        // into `target_idx` BEFORE deciding note count and matching Basic Pitch bends.
        let mut merged_extra_notes: Vec<TranscribedNote> = Vec::new();
        for (idx, sec) in out.iter_mut().enumerate() {
            if idx != target_idx && !sec.is_drum && sec.preset == "guitar" && matches!(sec.program, 29..=31) {
                merged_extra_notes.append(&mut sec.notes);
            }
        }
        out[target_idx].notes.extend(merged_extra_notes);
    }

    if guitar_timbre == GuitarTimbre::DistortedElectric && out[target_idx].notes.len() >= 12 {
        // On high-gain distorted lead guitar, Basic Pitch hallucinates dense distortion-harmonic
        // ghosts and chops sustained vibrato notes into machine-gun re-attacks. Keep YourMT3+'s
        // clean guitar melody/chords and adopt Basic Pitch bends only on matched notes.
        let match_win = 0.060 * bps;
        let target = &mut out[target_idx];
        target.notes.sort_by(|a, b| {
            a.start_beat
                .total_cmp(&b.start_beat)
                .then_with(|| a.pitch.cmp(&b.pitch))
        });
        if !bp_bends.is_empty() {
            let matched_windows: Vec<(f64, f64)> = target
                .notes
                .iter()
                .filter(|ym_n| {
                    bp_notes.iter().any(|bp_n| {
                        bp_n.pitch == ym_n.pitch && (bp_n.start_beat - ym_n.start_beat).abs() <= match_win
                    })
                })
                .map(|ym_n| (ym_n.start_beat, ym_n.start_beat + ym_n.duration_beats))
                .collect();
            for ev in bp_bends {
                if matched_windows
                    .iter()
                    .any(|&(s, e)| ev.beat >= s - 1e-4 && ev.beat <= e + 0.02)
                {
                    target.control_events.push(ev);
                }
            }
        }
        sanitize_track_pitch_bends(&target.notes, &mut target.control_events, bpm, true);
        if target.source_stem.is_none() {
            target.source_stem = Some("guitar".to_string());
        }
        let target_snapshot: Vec<(f64, u8)> = target
            .notes
            .iter()
            .map(|n| (n.start_beat, n.pitch))
            .collect();
        for (idx, sec) in out.iter_mut().enumerate() {
            if idx == target_idx || sec.is_drum {
                continue;
            }
            sec.notes.retain(|n| {
                !target_snapshot.iter().any(|&(tb, tp)| {
                    tp == n.pitch && (tb - n.start_beat).abs() <= win_beats
                })
            });
        }
        out.retain(|t| !t.notes.is_empty());
        return out;
    }

    let mut fused_notes = bp_notes.clone();
    for ym_n in out[target_idx].notes.drain(..) {
        let covered = fused_notes.iter().any(|bp_n| {
            bp_n.pitch == ym_n.pitch && (bp_n.start_beat - ym_n.start_beat).abs() <= win_beats
        });
        if !covered {
            fused_notes.push(ym_n);
        }
    }
    fused_notes.sort_by(|a, b| {
        a.start_beat
            .total_cmp(&b.start_beat)
            .then_with(|| a.pitch.cmp(&b.pitch))
    });
    let target = &mut out[target_idx];
    target.notes = fused_notes;
    if !bp_bends.is_empty() {
        target.control_events.extend(bp_bends);
    }
    sanitize_track_pitch_bends(
        &target.notes,
        &mut target.control_events,
        bpm,
        true,
    );
    if out[target_idx].source_stem.is_none() {
        out[target_idx].source_stem = Some("guitar".to_string());
    }
    for (idx, sec) in out.iter_mut().enumerate() {
        if idx == target_idx || sec.is_drum {
            continue;
        }
        sec.notes.retain(|n| {
            !bp_notes.iter().any(|bp_n| {
                bp_n.pitch == n.pitch && (bp_n.start_beat - n.start_beat).abs() <= win_beats
            })
        });
    }
    out.retain(|t| !t.notes.is_empty());
    out
}

/// Automatically binds installed SFZ Studio Pack instruments to imported MIDI tracks,
/// keeping `.sf2` / Studio Synth fallback intact whenever a pack is not installed.
pub fn apply_installed_sfz_routing(
    tracks: &mut [ParsedMidiTrack],
    installed_sfz_ids: &std::collections::HashSet<String>,
    is_electronic_trap: bool,
) {
    for tr in tracks.iter_mut() {
        let candidate: Option<&str> = if tr.is_drum {
            if is_electronic_trap {
                if installed_sfz_ids.contains("studio-drums:hard-trap") {
                    Some("studio-drums:hard-trap")
                } else if installed_sfz_ids.contains("studio-drums:trap-808") {
                    Some("studio-drums:trap-808")
                } else if installed_sfz_ids.contains("studio-drums:acoustic-kit") {
                    Some("studio-drums:acoustic-kit")
                } else if installed_sfz_ids.contains("studio-drums:rock-kit") {
                    Some("studio-drums:rock-kit")
                } else {
                    None
                }
            } else if installed_sfz_ids.contains("studio-drums:acoustic-kit") {
                tr.default_volume = tr.default_volume.clamp(84, 90);
                Some("studio-drums:acoustic-kit")
            } else if installed_sfz_ids.contains("studio-drums:rock-kit") {
                tr.default_volume = tr.default_volume.clamp(84, 90);
                Some("studio-drums:rock-kit")
            } else {
                None
            }
        } else if tr.program == 47 && tr.bank == 0 {
            if installed_sfz_ids.contains("vpo3-orchestra:timpani") {
                tr.default_volume = tr.default_volume.min(82);
                Some("vpo3-orchestra:timpani")
            } else {
                None
            }
        } else if matches!(tr.program, 52..=54) && tr.bank == 0 {
            if installed_sfz_ids.contains("vpo3-orchestra:choir-mixed") {
                tr.default_volume = tr.default_volume.min(80);
                tr.default_sidechain_duck = tr.default_sidechain_duck.max(24);
                Some("vpo3-orchestra:choir-mixed")
            } else {
                None
            }
        } else {
            match tr.preset.as_str() {
                "strings" => {
                    let is_spiccato = tr.program == 45
                        || tr.name.to_ascii_lowercase().contains("spiccato")
                        || tr.suggested_fx_preset.as_deref() == Some("orchestral-staccato");
                    if is_spiccato {
                        if installed_sfz_ids.contains("vpo3-orchestra:strings-spiccato") {
                            tr.default_volume = tr.default_volume.min(72);
                            Some("vpo3-orchestra:strings-spiccato")
                        } else if installed_sfz_ids.contains("vsco2-orchestra:strings-spiccato") {
                            tr.default_volume = tr.default_volume.min(72);
                            Some("vsco2-orchestra:strings-spiccato")
                        } else {
                            None
                        }
                    } else if installed_sfz_ids.contains("vpo3-orchestra:strings-sustain") {
                        tr.default_volume = tr.default_volume.min(78);
                        tr.default_sidechain_duck = tr.default_sidechain_duck.max(28);
                        Some("vpo3-orchestra:strings-sustain")
                    } else if installed_sfz_ids.contains("vsco2-orchestra:strings-sustain") {
                        tr.default_volume = tr.default_volume.min(78);
                        tr.default_sidechain_duck = tr.default_sidechain_duck.max(28);
                        Some("vsco2-orchestra:strings-sustain")
                    } else {
                        None
                    }
                }
                "brass" => {
                    if installed_sfz_ids.contains("vpo3-orchestra:brass-section") {
                        tr.default_volume = tr.default_volume.min(80);
                        Some("vpo3-orchestra:brass-section")
                    } else if installed_sfz_ids.contains("vsco2-orchestra:brass-section") {
                        tr.default_volume = tr.default_volume.min(76);
                        Some("vsco2-orchestra:brass-section")
                    } else {
                        None
                    }
                }
                "guitar" => {
                    if matches!(tr.program, 29..=31) {
                        let uses_lead_amp = tr.suggested_fx_preset.as_deref() == Some("rock-lead-amp");
                        if uses_lead_amp && installed_sfz_ids.contains("rock-band:clean-guitar") {
                            tr.default_volume = tr.default_volume.clamp(68, 72);
                            Some("rock-band:clean-guitar")
                        } else if installed_sfz_ids.contains("rock-band:distorted-guitar") {
                            tr.default_volume = tr.default_volume.min(60);
                            Some("rock-band:distorted-guitar")
                        } else if installed_sfz_ids.contains("rock-band:clean-guitar") {
                            tr.default_volume = tr.default_volume.min(68);
                            Some("rock-band:clean-guitar")
                        } else if installed_sfz_ids.contains("meta-guitars-piano:steel-guitar") {
                            tr.default_volume = tr.default_volume.min(74);
                            Some("meta-guitars-piano:steel-guitar")
                        } else {
                            None
                        }
                    } else if matches!(tr.program, 26..=28) {
                        if installed_sfz_ids.contains("rock-band:clean-guitar") {
                            tr.default_volume = tr.default_volume.min(82);
                            Some("rock-band:clean-guitar")
                        } else if installed_sfz_ids.contains("meta-guitars-piano:steel-guitar") {
                            tr.default_volume = tr.default_volume.min(80);
                            Some("meta-guitars-piano:steel-guitar")
                        } else if installed_sfz_ids.contains("meta-guitars-piano:spanish-nylon") {
                            tr.default_volume = tr.default_volume.min(82);
                            Some("meta-guitars-piano:spanish-nylon")
                        } else {
                            None
                        }
                    } else if tr.program == 25 {
                        if installed_sfz_ids.contains("meta-guitars-piano:steel-guitar") {
                            tr.default_volume = tr.default_volume.min(80);
                            Some("meta-guitars-piano:steel-guitar")
                        } else if installed_sfz_ids.contains("rock-band:clean-guitar") {
                            tr.default_volume = tr.default_volume.min(80);
                            Some("rock-band:clean-guitar")
                        } else if installed_sfz_ids.contains("meta-guitars-piano:spanish-nylon") {
                            tr.default_volume = tr.default_volume.min(80);
                            Some("meta-guitars-piano:spanish-nylon")
                        } else {
                            None
                        }
                    } else if installed_sfz_ids.contains("meta-guitars-piano:spanish-nylon") {
                        tr.default_volume = tr.default_volume.min(82);
                        Some("meta-guitars-piano:spanish-nylon")
                    } else if installed_sfz_ids.contains("meta-guitars-piano:nylon-guitar") {
                        tr.default_volume = tr.default_volume.min(80);
                        Some("meta-guitars-piano:nylon-guitar")
                    } else if installed_sfz_ids.contains("meta-guitars-piano:steel-guitar") {
                        tr.default_volume = tr.default_volume.min(80);
                        Some("meta-guitars-piano:steel-guitar")
                    } else {
                        None
                    }
                }
                "bass" => {
                    if tr.bank == HARP_STUDIO_SYNTH_BANK {
                        None
                    } else if tr.program == 34 {
                        if installed_sfz_ids.contains("rock-band:picked-bass") {
                            tr.default_volume = tr.default_volume.clamp(88, 94);
                            Some("rock-band:picked-bass")
                        } else if installed_sfz_ids.contains("rock-band:finger-bass") {
                            tr.default_volume = tr.default_volume.clamp(88, 94);
                            Some("rock-band:finger-bass")
                        } else {
                            None
                        }
                    } else if matches!(tr.program, 32..=37) {
                        if installed_sfz_ids.contains("rock-band:finger-bass") {
                            tr.default_volume = tr.default_volume.clamp(86, 92);
                            Some("rock-band:finger-bass")
                        } else if installed_sfz_ids.contains("rock-band:picked-bass") {
                            tr.default_volume = tr.default_volume.clamp(86, 92);
                            Some("rock-band:picked-bass")
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                }
                "piano" => {
                    if tr.program == 8 {
                        if installed_sfz_ids.contains("vpo3-orchestra:celesta") {
                            tr.default_volume = tr.default_volume.min(66);
                            Some("vpo3-orchestra:celesta")
                        } else {
                            None
                        }
                    } else if matches!(tr.program, 9..=23) {
                        None
                    } else if installed_sfz_ids.contains("salamander-grand:grand-piano") {
                        Some("salamander-grand:grand-piano")
                    } else if installed_sfz_ids.contains("meta-guitars-piano:upright-piano") {
                        Some("meta-guitars-piano:upright-piano")
                    } else {
                        None
                    }
                }
                "synth" => {
                    let lower = tr.name.to_ascii_lowercase();
                    if lower.contains("pad") || lower.contains("choir") || lower.contains("strings") {
                        tr.default_sidechain_duck = tr.default_sidechain_duck.max(28);
                    }
                    None
                }
                _ => None,
            }
        };

        if let Some(sfz_id) = candidate {
            tr.sfz_instrument_id = Some(sfz_id.to_string());
            tr.bank = crate::audio::soundfont::HARP_SFZ_BANK;
        }
    }
}

/// Exports Project Harp MIDI tracks to a Standard MIDI File (Format 1, 480 TPQ).
pub fn export_midi_file(
    dest_path: &Path,
    request: &MidiExportRequest,
) -> Result<MidiExportResult, String> {
    let bpm = request.bpm.clamp(40.0, 240.0);
    let us_per_quarter = (60_000_000.0 / (bpm as f64)).round() as u32;

    let mut smf = Smf::new(Header::new(
        Format::Parallel,
        Timing::Metrical(EXPORT_TPQ.into()),
    ));

    // Track 0: Tempo & time-signature meta track
    let meta_track: MidlyTrack<'_> = vec![
        TrackEvent {
            delta: 0.into(),
            kind: TrackEventKind::Meta(MetaMessage::Tempo(us_per_quarter.into())),
        },
        TrackEvent {
            delta: 0.into(),
            kind: TrackEventKind::Meta(MetaMessage::TimeSignature(4, 2, 24, 8)),
        },
        TrackEvent {
            delta: 0.into(),
            kind: TrackEventKind::Meta(MetaMessage::EndOfTrack),
        },
    ];
    smf.tracks.push(meta_track);

    let mut next_melodic_ch: u8 = 0;
    let mut exported_tracks = 0usize;
    let mut exported_notes = 0usize;

    // Own track name bytes so `TrackEvent<'_>` slices stay valid until `smf.save()`
    let track_name_bufs: Vec<Vec<u8>> = request
        .tracks
        .iter()
        .map(|t| t.name.as_bytes().to_vec())
        .collect();

    for (idx, tr) in request.tracks.iter().enumerate() {
        if tr.notes.is_empty() {
            continue;
        }
        let ch: u8 = if tr.is_drum {
            9
        } else {
            let assigned = next_melodic_ch;
            next_melodic_ch = (next_melodic_ch + 1) % 16;
            if next_melodic_ch == 9 {
                next_melodic_ch = 10;
            }
            assigned
        };

        // Collect (abs_tick, sort_priority, TrackEventKind) so NoteOff precedes NoteOn at same tick
        let mut events: Vec<(u64, u8, TrackEventKind<'_>)> = Vec::with_capacity(tr.notes.len() * 2 + 3);
        events.push((
            0,
            0,
            TrackEventKind::Meta(MetaMessage::TrackName(&track_name_bufs[idx])),
        ));
        events.push((
            0,
            1,
            TrackEventKind::Midi {
                channel: ch.into(),
                message: MidiMessage::ProgramChange {
                    program: (tr.program & 0x7F).into(),
                },
            },
        ));

        for n in &tr.notes {
            let start_tick = (n.start_beat.max(0.0) * (EXPORT_TPQ as f64)).round() as u64;
            let dur_ticks = ((n.duration_beats.max(0.0625)) * (EXPORT_TPQ as f64))
                .round()
                .max(1.0) as u64;
            let end_tick = start_tick.saturating_add(dur_ticks);
            let pitch = n.pitch.min(127);
            let vel = n.velocity.clamp(1, 127);

            events.push((
                start_tick,
                3,
                TrackEventKind::Midi {
                    channel: ch.into(),
                    message: MidiMessage::NoteOn {
                        key: pitch.into(),
                        vel: vel.into(),
                    },
                },
            ));
            events.push((
                end_tick,
                2,
                TrackEventKind::Midi {
                    channel: ch.into(),
                    message: MidiMessage::NoteOff {
                        key: pitch.into(),
                        vel: 0.into(),
                    },
                },
            ));
            exported_notes += 1;
        }

        events.sort_by_key(|&(tick, prio, _)| (tick, prio));

        let mut midly_track: MidlyTrack<'_> = Vec::with_capacity(events.len() + 1);
        let mut prev_tick = 0u64;
        for (tick, _, kind) in events {
            let delta = tick.saturating_sub(prev_tick).min(u32::MAX as u64) as u32;
            prev_tick = tick;
            midly_track.push(TrackEvent {
                delta: delta.into(),
                kind,
            });
        }
        midly_track.push(TrackEvent {
            delta: 0.into(),
            kind: TrackEventKind::Meta(MetaMessage::EndOfTrack),
        });

        smf.tracks.push(midly_track);
        exported_tracks += 1;
    }

    if let Some(parent) = dest_path.parent() {
        if !parent.as_os_str().is_empty() {
            let _ = std::fs::create_dir_all(parent);
        }
    }

    smf.save(dest_path)
        .map_err(|e| format!("Failed to write MIDI file {}: {e}", dest_path.display()))?;

    let size_bytes = std::fs::metadata(dest_path).map(|m| m.len()).unwrap_or(0);

    Ok(MidiExportResult {
        output_path: dest_path.display().to_string(),
        track_count: exported_tracks,
        note_count: exported_notes,
        size_bytes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_test_smf_bytes() -> Vec<u8> {
        let mut smf = Smf::new(Header::new(Format::Parallel, Timing::Metrical(480.into())));

        // Tempo track: 120 BPM (500_000 us/quarter)
        smf.tracks.push(vec![
            TrackEvent {
                delta: 0.into(),
                kind: TrackEventKind::Meta(MetaMessage::Tempo(500_000.into())),
            },
            TrackEvent {
                delta: 0.into(),
                kind: TrackEventKind::Meta(MetaMessage::EndOfTrack),
            },
        ]);

        // Track 1: Strings (GM #48) with 10 low cello/bass notes (MIDI 36) + 10 upper string notes (MIDI 64)
        // Plus 1 tiny 10ms glitch note that should be pruned.
        let mut strings_tr = vec![TrackEvent {
            delta: 0.into(),
            kind: TrackEventKind::Midi {
                channel: 0.into(),
                message: MidiMessage::ProgramChange { program: 48.into() },
            },
        }];
        for i in 0..10u32 {
            // NoteOn bass (36) + upper (64) simultaneously every beat
            let delta = if i == 0 { 0 } else { 240 };
            strings_tr.push(TrackEvent {
                delta: delta.into(),
                kind: TrackEventKind::Midi {
                    channel: 0.into(),
                    message: MidiMessage::NoteOn {
                        key: 36.into(),
                        vel: 95.into(),
                    },
                },
            });
            strings_tr.push(TrackEvent {
                delta: 0.into(),
                kind: TrackEventKind::Midi {
                    channel: 0.into(),
                    message: MidiMessage::NoteOn {
                        key: 64.into(),
                        vel: 100.into(),
                    },
                },
            });
            // NoteOff after half beat (240 ticks = 250 ms at 120 BPM)
            strings_tr.push(TrackEvent {
                delta: 240.into(),
                kind: TrackEventKind::Midi {
                    channel: 0.into(),
                    message: MidiMessage::NoteOff {
                        key: 36.into(),
                        vel: 0.into(),
                    },
                },
            });
            strings_tr.push(TrackEvent {
                delta: 0.into(),
                kind: TrackEventKind::Midi {
                    channel: 0.into(),
                    message: MidiMessage::NoteOff {
                        key: 64.into(),
                        vel: 0.into(),
                    },
                },
            });
        }
        // Tiny 5-tick (~5ms) glitch note -> must be dropped
        strings_tr.push(TrackEvent {
            delta: 10.into(),
            kind: TrackEventKind::Midi {
                channel: 0.into(),
                message: MidiMessage::NoteOn {
                    key: 72.into(),
                    vel: 80.into(),
                },
            },
        });
        strings_tr.push(TrackEvent {
            delta: 5.into(),
            kind: TrackEventKind::Midi {
                channel: 0.into(),
                message: MidiMessage::NoteOff {
                    key: 72.into(),
                    vel: 0.into(),
                },
            },
        });
        strings_tr.push(TrackEvent {
            delta: 0.into(),
            kind: TrackEventKind::Meta(MetaMessage::EndOfTrack),
        });
        smf.tracks.push(strings_tr);

        // Track 2: Sparse ghost Organ track (only 2 notes -> pruned when min_track_notes = 8)
        let ghost_tr = vec![
            TrackEvent {
                delta: 0.into(),
                kind: TrackEventKind::Midi {
                    channel: 1.into(),
                    message: MidiMessage::ProgramChange { program: 16.into() },
                },
            },
            TrackEvent {
                delta: 0.into(),
                kind: TrackEventKind::Midi {
                    channel: 1.into(),
                    message: MidiMessage::NoteOn {
                        key: 60.into(),
                        vel: 80.into(),
                    },
                },
            },
            TrackEvent {
                delta: 240.into(),
                kind: TrackEventKind::Midi {
                    channel: 1.into(),
                    message: MidiMessage::NoteOff {
                        key: 60.into(),
                        vel: 0.into(),
                    },
                },
            },
            TrackEvent {
                delta: 240.into(),
                kind: TrackEventKind::Midi {
                    channel: 1.into(),
                    message: MidiMessage::NoteOn {
                        key: 62.into(),
                        vel: 80.into(),
                    },
                },
            },
            TrackEvent {
                delta: 240.into(),
                kind: TrackEventKind::Midi {
                    channel: 1.into(),
                    message: MidiMessage::NoteOff {
                        key: 62.into(),
                        vel: 0.into(),
                    },
                },
            },
            TrackEvent {
                delta: 0.into(),
                kind: TrackEventKind::Meta(MetaMessage::EndOfTrack),
            },
        ];
        smf.tracks.push(ghost_tr);

        let mut buf = Vec::new();
        smf.write_std(&mut buf).expect("write test SMF");
        buf
    }

    #[test]
    fn parses_prunes_ghosts_drops_micro_glitches_and_splits_bass() {
        let bytes = build_test_smf_bytes();
        let opts = MidiPostProcessOptions::for_ai_transcription(120.0, 0.0, true);
        let parsed = parse_midi_bytes(&bytes, "Test Song", &opts).expect("parse should succeed");

        assert_eq!(parsed.pruned_tracks, 1, "ghost organ track should be pruned");
        assert_eq!(parsed.tracks.len(), 2, "expected Strings + split Bass track");

        let bass = parsed
            .tracks
            .iter()
            .find(|t| t.preset == "bass")
            .expect("expected split Bass track");
        let strings = parsed
            .tracks
            .iter()
            .find(|t| t.preset == "strings")
            .expect("expected Strings track");

        assert_eq!(bass.notes.len(), 10);
        assert!(bass.notes.iter().all(|n| n.pitch == 36));
        assert_eq!(strings.notes.len(), 10, "micro-glitch note should be dropped");
        assert!(strings.notes.iter().all(|n| n.pitch == 64));
    }

    #[test]
    fn merge_drum_tracks_deduplicates_same_class_and_keeps_auxiliary_percussion() {
        let adtof = vec![
            TranscribedNote {
                pitch: 36,
                start_beat: 0.0,
                duration_beats: 0.25,
                velocity: 110,
                label: "Kick".into(),
            },
            TranscribedNote {
                pitch: 38,
                start_beat: 1.0,
                duration_beats: 0.25,
                velocity: 105,
                label: "Snare".into(),
            },
        ];
        let yourmt3 = vec![
            // Near-duplicate Kick (within 10ms at 120 BPM = 0.02 beats) -> deduplicated
            TranscribedNote {
                pitch: 35,
                start_beat: 0.02,
                duration_beats: 0.25,
                velocity: 90,
                label: "Kick 2".into(),
            },
            // Distinct Shaker at beat 0.5 -> preserved!
            TranscribedNote {
                pitch: 70,
                start_beat: 0.5,
                duration_beats: 0.25,
                velocity: 80,
                label: "Shaker".into(),
            },
        ];

        let merged = merge_drum_tracks(&yourmt3, &adtof, 120.0);
        assert_eq!(merged.len(), 3);
        assert_eq!(merged[0].pitch, 36);
        assert_eq!(merged[1].pitch, 70);
        assert_eq!(merged[2].pitch, 38);
    }

    #[test]
    fn export_and_reimport_midi_round_trips_cleanly() {
        let tmp = std::env::temp_dir().join("harp_midi_roundtrip_test.mid");
        let req = MidiExportRequest {
            bpm: 128.0,
            tracks: vec![
                MidiExportTrack {
                    name: "Drums".into(),
                    is_drum: true,
                    program: 0,
                    notes: vec![
                        MidiExportNote {
                            pitch: 36,
                            start_beat: 0.0,
                            duration_beats: 0.25,
                            velocity: 112,
                        },
                        MidiExportNote {
                            pitch: 38,
                            start_beat: 1.0,
                            duration_beats: 0.25,
                            velocity: 104,
                        },
                    ],
                },
                MidiExportTrack {
                    name: "Nylon Guitar".into(),
                    is_drum: false,
                    program: 24,
                    notes: vec![MidiExportNote {
                        pitch: 64,
                        start_beat: 0.5,
                        duration_beats: 1.0,
                        velocity: 96,
                    }],
                },
            ],
        };

        let res = export_midi_file(&tmp, &req).expect("export should succeed");
        assert_eq!(res.track_count, 2);
        assert_eq!(res.note_count, 3);
        assert!(res.size_bytes > 40);

        let reimported = parse_midi_file(
            &tmp,
            &MidiPostProcessOptions {
                min_track_notes: 1,
                ..MidiPostProcessOptions::default()
            },
        )
        .expect("reimport should succeed");
        let _ = std::fs::remove_file(&tmp);

        assert!((reimported.detected_bpm - 128.0).abs() < 0.2);
        assert_eq!(reimported.tracks.len(), 2);
        assert_eq!(reimported.total_notes, 3);
    }

    #[test]
    fn first_downbeat_shifts_notes_so_bar_1_starts_at_beat_zero() {
        let bytes = build_test_smf_bytes();
        // Original test SMF has beats at 0.0, 1.0, 2.0 ... (0.0s, 0.5s, 1.0s ... at 120 BPM).
        // Shifting by first_downbeat_sec = 0.5s aligns original beat 1.0 onto beat 0.0.
        let opts = MidiPostProcessOptions::for_ai_transcription(120.0, 0.5, false);
        let parsed = parse_midi_bytes(&bytes, "Shifted", &opts).expect("parse should succeed");

        let strings = parsed
            .tracks
            .iter()
            .find(|t| t.preset == "strings")
            .expect("expected strings track");
        // Original beat 0.0 (ends at 0.25s < 0.5s) is dropped; remaining 9 pairs -> 18 notes starting at beat 0.0
        assert_eq!(strings.notes.len(), 18);
        assert!((strings.notes[0].start_beat - 0.0).abs() < 1e-3);
    }

    #[test]
    fn direct_midi_preserves_native_cc_and_staccato_rolls() {
        use crate::audio::sequencer::ControlEventKind;

        let mut smf = Smf::new(Header::new(Format::Parallel, Timing::Metrical(480.into())));
        smf.tracks.push(vec![
            TrackEvent {
                delta: 0.into(),
                kind: TrackEventKind::Meta(MetaMessage::Tempo(500_000.into())), // 120 BPM (1 beat = 500ms = 480 ticks)
            },
            TrackEvent {
                delta: 0.into(),
                kind: TrackEventKind::Meta(MetaMessage::EndOfTrack),
            },
        ]);

        // Track 1: Strings (48) with native CC 64, CC 11, PitchBend, and 2 staccato C4 notes 80ms apart
        // 80ms at 120 BPM = 0.16 beats = ~77 ticks
        let strings_tr = vec![
            TrackEvent {
                delta: 0.into(),
                kind: TrackEventKind::Midi {
                    channel: 0.into(),
                    message: MidiMessage::ProgramChange { program: 48.into() },
                },
            },
            TrackEvent {
                delta: 0.into(),
                kind: TrackEventKind::Midi {
                    channel: 0.into(),
                    message: MidiMessage::Controller {
                        controller: 64.into(),
                        value: 127.into(),
                    },
                },
            },
            TrackEvent {
                delta: 0.into(),
                kind: TrackEventKind::Midi {
                    channel: 0.into(),
                    message: MidiMessage::Controller {
                        controller: 11.into(),
                        value: 82.into(),
                    },
                },
            },
            TrackEvent {
                delta: 0.into(),
                kind: TrackEventKind::Midi {
                    channel: 0.into(),
                    message: MidiMessage::PitchBend {
                        bend: midly::PitchBend(midly::num::u14::new(9000)),
                    },
                },
            },
            TrackEvent {
                delta: 0.into(),
                kind: TrackEventKind::Midi {
                    channel: 0.into(),
                    message: MidiMessage::NoteOn {
                        key: 60.into(),
                        vel: 100.into(),
                    },
                },
            },
            TrackEvent {
                delta: 120.into(), // 125ms
                kind: TrackEventKind::Midi {
                    channel: 0.into(),
                    message: MidiMessage::NoteOff {
                        key: 60.into(),
                        vel: 0.into(),
                    },
                },
            },
            TrackEvent {
                delta: 77.into(), // 80ms gap (must NOT be stitched on direct .mid import!)
                kind: TrackEventKind::Midi {
                    channel: 0.into(),
                    message: MidiMessage::NoteOn {
                        key: 60.into(),
                        vel: 100.into(),
                    },
                },
            },
            TrackEvent {
                delta: 120.into(),
                kind: TrackEventKind::Midi {
                    channel: 0.into(),
                    message: MidiMessage::NoteOff {
                        key: 60.into(),
                        vel: 0.into(),
                    },
                },
            },
            TrackEvent {
                delta: 0.into(),
                kind: TrackEventKind::Meta(MetaMessage::EndOfTrack),
            },
        ];
        smf.tracks.push(strings_tr);

        // Track 2: Drums (ch 9) with two rapid 32nd-note snare hits 30ms apart (~29 ticks at 120 BPM)
        let drums_tr = vec![
            TrackEvent {
                delta: 0.into(),
                kind: TrackEventKind::Midi {
                    channel: 9.into(),
                    message: MidiMessage::NoteOn {
                        key: 38.into(),
                        vel: 100.into(),
                    },
                },
            },
            TrackEvent {
                delta: 10.into(),
                kind: TrackEventKind::Midi {
                    channel: 9.into(),
                    message: MidiMessage::NoteOff {
                        key: 38.into(),
                        vel: 0.into(),
                    },
                },
            },
            TrackEvent {
                delta: 19.into(), // total 29 ticks = ~30ms after first hit (outside 25ms default dedup)
                kind: TrackEventKind::Midi {
                    channel: 9.into(),
                    message: MidiMessage::NoteOn {
                        key: 38.into(),
                        vel: 95.into(),
                    },
                },
            },
            TrackEvent {
                delta: 10.into(),
                kind: TrackEventKind::Midi {
                    channel: 9.into(),
                    message: MidiMessage::NoteOff {
                        key: 38.into(),
                        vel: 0.into(),
                    },
                },
            },
            TrackEvent {
                delta: 0.into(),
                kind: TrackEventKind::Meta(MetaMessage::EndOfTrack),
            },
        ];
        smf.tracks.push(drums_tr);

        let mut buf = Vec::new();
        smf.write_std(&mut buf).unwrap();

        let opts = MidiPostProcessOptions {
            min_track_notes: 1,
            ..MidiPostProcessOptions::default()
        };
        let parsed = parse_midi_bytes(&buf, "Authored", &opts).unwrap();

        let strings = parsed.tracks.iter().find(|t| t.preset == "strings").unwrap();
        assert_eq!(strings.notes.len(), 2, "staccato string notes must NOT be stitched");
        assert!(strings.control_events.iter().any(|c| c.kind == ControlEventKind::Cc { controller: 64, value: 127 }));
        assert!(strings.control_events.iter().any(|c| c.kind == ControlEventKind::Cc { controller: 11, value: 82 }));
        assert!(strings.control_events.iter().any(|c| c.kind == ControlEventKind::PitchBend { value: 9000 }));

        let drums = parsed.tracks.iter().find(|t| t.is_drum).unwrap();
        assert_eq!(drums.notes.len(), 2, "30ms 32nd-note drum roll must remain intact");
    }

    #[test]
    fn ai_enhance_stitches_sustained_notes_repairs_harsh_gm_and_prunes_silent_intro_drums() {
        use crate::audio::dynamics::AudioDynamicsEnvelope;
        use crate::audio::sequencer::ControlEventKind;

        let sr = 48_000u32;
        let mut samples = vec![0.0f32; sr as usize * 4];
        // 0..1.5s: silent intro; 1.5..4.0s: loud musical body (440 Hz)
        for (i, s) in samples.iter_mut().enumerate() {
            let t = i as f32 / sr as f32;
            if t >= 1.5 {
                *s = (std::f32::consts::TAU * 440.0 * t).sin() * 0.65;
            }
        }
        let env = AudioDynamicsEnvelope::from_samples(&samples, sr);
        let bpm = 120.0f32; // 1 beat = 0.5s

        let raw_tracks = vec![
            ParsedMidiTrack {
                name: "Drum Kit".into(),
                preset: "drums".into(),
                is_drum: true,
                bank: 128,
                program: 0,
                suggested_fx_preset: Some("cinematic-drums".into()),
                suggested_fx_params: None,
                sfz_instrument_id: None,
                default_sidechain_duck: 0,
                default_hall_send: 0,
                source_stem: None,
                notes: vec![
                    // Stray hit at 0.2s (beat 0.4) during silent intro -> must be pruned
                    TranscribedNote { pitch: 36, start_beat: 0.4, duration_beats: 0.25, velocity: 100, label: "Kick".into() },
                    // Two hits at 2.0s (beat 4.0) and 2.03s (beat 4.06, 30ms apart) -> dedup to 1 hit
                    TranscribedNote { pitch: 36, start_beat: 4.0, duration_beats: 0.25, velocity: 100, label: "Kick".into() },
                    TranscribedNote { pitch: 36, start_beat: 4.06, duration_beats: 0.25, velocity: 95, label: "Kick".into() },
                ],
                control_events: vec![],
                default_volume: 80,
                default_pan: 0,
            },
            ParsedMidiTrack {
                name: "String Ensemble".into(),
                preset: "strings".into(),
                is_drum: false,
                bank: 0,
                program: 48,
                suggested_fx_preset: Some("cinematic-strings".into()),
                suggested_fx_params: None,
                sfz_instrument_id: None,
                default_sidechain_duck: 0,
                default_hall_send: 0,
                source_stem: None,
                notes: vec![
                    // Two C4 notes separated by 90ms (0.18 beats) -> must stitch into 1 held note!
                    TranscribedNote { pitch: 60, start_beat: 4.0, duration_beats: 0.5, velocity: 100, label: "C4".into() },
                    TranscribedNote { pitch: 60, start_beat: 4.68, duration_beats: 0.5, velocity: 100, label: "C4".into() },
                ],
                control_events: vec![],
                default_volume: 80,
                default_pan: 0,
            },
            ParsedMidiTrack {
                name: "Woodwinds".into(),
                preset: "brass".into(),
                is_drum: false,
                bank: 0,
                program: 68, // Harsh Oboe -> remaps to String Ensemble (48) and merges into existing 48 track!
                suggested_fx_preset: Some("cinematic-strings".into()),
                suggested_fx_params: None,
                sfz_instrument_id: None,
                default_sidechain_duck: 0,
                default_hall_send: 0,
                source_stem: None,
                notes: vec![
                    TranscribedNote { pitch: 67, start_beat: 5.0, duration_beats: 1.0, velocity: 100, label: "G4".into() },
                ],
                control_events: vec![],
                default_volume: 80,
                default_pan: 0,
            },
            ParsedMidiTrack {
                name: "Grand Piano".into(),
                preset: "piano".into(),
                is_drum: false,
                bank: 0,
                program: 0,
                suggested_fx_preset: None,
                suggested_fx_params: None,
                sfz_instrument_id: None,
                default_sidechain_duck: 0,
                default_hall_send: 0,
                source_stem: None,
                notes: vec![
                    TranscribedNote { pitch: 48, start_beat: 4.0, duration_beats: 1.0, velocity: 100, label: "C3".into() },
                    TranscribedNote { pitch: 64, start_beat: 4.0, duration_beats: 1.0, velocity: 100, label: "E4".into() },
                    TranscribedNote { pitch: 53, start_beat: 6.0, duration_beats: 1.0, velocity: 100, label: "F3".into() },
                ],
                control_events: vec![],
                default_volume: 80,
                default_pan: 0,
            },
            ParsedMidiTrack {
                name: "Synth Lead".into(),
                preset: "synth".into(),
                is_drum: false,
                bank: 0,
                program: 80,
                suggested_fx_preset: None,
                suggested_fx_params: None,
                sfz_instrument_id: None,
                default_sidechain_duck: 0,
                default_hall_send: 0,
                source_stem: None,
                notes: vec![
                    TranscribedNote { pitch: 72, start_beat: 4.0, duration_beats: 2.0, velocity: 100, label: "C5".into() },
                ],
                control_events: vec![],
                default_volume: 80,
                default_pan: 0,
            },
        ];

        let enhanced = enhance_ai_midi_tracks(raw_tracks, &env, bpm, 0.0);

        let drums = enhanced.iter().find(|t| t.is_drum).unwrap();
        assert_eq!(drums.notes.len(), 1, "silent intro hit pruned & 30ms double-trigger deduped");
        assert!((drums.notes[0].start_beat - 4.0).abs() < 1e-3);

        // Oboe (68) remapped to String Ensemble (48) and merged into existing String Ensemble track
        assert!(!enhanced.iter().any(|t| !t.is_drum && t.program == 68));
        let strings_tracks: Vec<_> = enhanced.iter().filter(|t| !t.is_drum && t.program == 48).collect();
        assert_eq!(strings_tracks.len(), 1, "merged duplicate program 48 tracks into 1");
        let strings = strings_tracks[0];
        let c4_notes: Vec<_> = strings.notes.iter().filter(|n| n.pitch == 60).collect();
        assert_eq!(c4_notes.len(), 1, "90ms-separated C4 string notes should stitch into 1 held note");
        assert!(c4_notes[0].duration_beats > 1.1, "stitched note should cover full combined span");
        assert!(strings.notes.iter().any(|n| n.pitch == 67), "merged Oboe G4 note should be present");
        assert!(
            strings.control_events.iter().any(|c| matches!(c.kind, ControlEventKind::Cc { controller: 11, .. })),
            "strings should receive CC 11 expression curve"
        );

        let piano = enhanced.iter().find(|t| t.preset == "piano").unwrap();
        assert_eq!(piano.suggested_fx_preset.as_deref(), Some("warm-piano-hall"));
        let cc64_events: Vec<_> = piano
            .control_events
            .iter()
            .filter(|c| matches!(c.kind, ControlEventKind::Cc { controller: 64, .. }))
            .collect();
        assert!(
            cc64_events.iter().any(|c| c.kind == ControlEventKind::Cc { controller: 64, value: 127 })
                && cc64_events.iter().any(|c| c.kind == ControlEventKind::Cc { controller: 64, value: 0 }),
            "piano should receive smart CC 64 sustain + re-pedal lifts"
        );

        let synth = enhanced.iter().find(|t| t.preset == "synth").unwrap();
        assert_eq!(synth.suggested_fx_preset.as_deref(), Some("lush-synth-space"));
    }

    #[test]
    fn ai_enhance_does_not_stitch_or_cc11_bloom_plucked_harp_and_pizzicato() {
        use crate::audio::dynamics::AudioDynamicsEnvelope;
        use crate::audio::sequencer::ControlEventKind;

        let sr = 48_000u32;
        let samples: Vec<f32> = (0..sr as usize * 3)
            .map(|i| (std::f32::consts::TAU * 440.0 * (i as f32 / sr as f32)).sin() * 0.5)
            .collect();
        let env = AudioDynamicsEnvelope::from_samples(&samples, sr);

        let raw_tracks = vec![
            ParsedMidiTrack {
                name: "Orchestral Harp".into(),
                preset: "strings".into(),
                is_drum: false,
                bank: 0,
                program: 46, // Harp (plucked)
                suggested_fx_preset: Some("nylon-oud-pluck".into()),
                suggested_fx_params: None,
                sfz_instrument_id: None,
                default_sidechain_duck: 0,
                default_hall_send: 0,
                source_stem: None,
                notes: vec![
                    TranscribedNote { pitch: 60, start_beat: 0.0, duration_beats: 0.25, velocity: 100, label: "C4".into() },
                    TranscribedNote { pitch: 60, start_beat: 0.40, duration_beats: 0.25, velocity: 100, label: "C4".into() },
                ],
                control_events: vec![],
                default_volume: 80,
                default_pan: 0,
            },
            ParsedMidiTrack {
                name: "Pizzicato Strings".into(),
                preset: "strings".into(),
                is_drum: false,
                bank: 0,
                program: 45, // Pizzicato (plucked)
                suggested_fx_preset: Some("nylon-oud-pluck".into()),
                suggested_fx_params: None,
                sfz_instrument_id: None,
                default_sidechain_duck: 0,
                default_hall_send: 0,
                source_stem: None,
                notes: vec![
                    TranscribedNote { pitch: 64, start_beat: 0.0, duration_beats: 0.25, velocity: 100, label: "E4".into() },
                    TranscribedNote { pitch: 64, start_beat: 0.40, duration_beats: 0.25, velocity: 100, label: "E4".into() },
                ],
                control_events: vec![],
                default_volume: 80,
                default_pan: 0,
            },
        ];

        let enhanced = enhance_ai_midi_tracks(raw_tracks, &env, 120.0, 0.0);
        let harp = enhanced.iter().find(|t| t.program == 46).unwrap();
        let pizz = enhanced.iter().find(|t| t.program == 45).unwrap();

        assert_eq!(harp.notes.len(), 2, "Harp repeated plucks must NOT be stitched");
        assert_eq!(pizz.notes.len(), 2, "Pizzicato repeated plucks must NOT be stitched");
        assert!(
            !harp.control_events.iter().any(|c| matches!(c.kind, ControlEventKind::Cc { controller: 11, .. })),
            "Harp must not get bowed-string CC 11 attack bloom"
        );
        assert!(
            !pizz.control_events.iter().any(|c| matches!(c.kind, ControlEventKind::Cc { controller: 11, .. })),
            "Pizzicato must not get bowed-string CC 11 attack bloom"
        );
    }

    #[test]
    fn ai_enhance_remaps_saxophone_preserves_studio_808_bank_and_humanizes_guitar() {
        use crate::audio::dynamics::AudioDynamicsEnvelope;

        let sr = 48_000u32;
        let samples: Vec<f32> = (0..sr as usize * 4)
            .map(|i| (std::f32::consts::TAU * 220.0 * (i as f32 / sr as f32)).sin() * 0.5)
            .collect();
        let env = AudioDynamicsEnvelope::from_samples(&samples, sr);

        let guitar_notes: Vec<TranscribedNote> = (0..16)
            .map(|i| TranscribedNote {
                pitch: 64 + (i % 4) as u8,
                start_beat: i as f64 * 0.25,
                duration_beats: 0.2,
                velocity: 92,
                label: "E4".into(),
            })
            .collect();

        let raw_tracks = vec![
            ParsedMidiTrack {
                name: "Trap / 808 Drums".into(),
                preset: "drums".into(),
                is_drum: true,
                bank: HARP_STUDIO_SYNTH_BANK,
                program: 25,
                suggested_fx_preset: Some("trap-808-drums".into()),
                suggested_fx_params: None,
                sfz_instrument_id: None,
                default_sidechain_duck: 0,
                default_hall_send: 0,
                source_stem: None,
                notes: vec![TranscribedNote {
                    pitch: 36,
                    start_beat: 0.0,
                    duration_beats: 0.25,
                    velocity: 110,
                    label: "Kick".into(),
                }],
                control_events: vec![],
                default_volume: 86,
                default_pan: 0,
            },
            ParsedMidiTrack {
                name: "Saxophone".into(),
                preset: "brass".into(),
                is_drum: false,
                bank: 0,
                program: 66, // Tenor Sax
                suggested_fx_preset: None,
                suggested_fx_params: None,
                sfz_instrument_id: None,
                default_sidechain_duck: 0,
                default_hall_send: 0,
                source_stem: None,
                notes: vec![TranscribedNote {
                    pitch: 72, // High lead line -> String Ensemble 48
                    start_beat: 0.0,
                    duration_beats: 1.0,
                    velocity: 95,
                    label: "C5".into(),
                }],
                control_events: vec![],
                default_volume: 80,
                default_pan: 0,
            },
            ParsedMidiTrack {
                name: "Nylon Guitar".into(),
                preset: "guitar".into(),
                is_drum: false,
                bank: 0,
                program: 24,
                suggested_fx_preset: Some("nylon-oud-pluck".into()),
                suggested_fx_params: None,
                sfz_instrument_id: None,
                default_sidechain_duck: 0,
                default_hall_send: 0,
                source_stem: None,
                notes: guitar_notes,
                control_events: vec![],
                default_volume: 78,
                default_pan: -12,
            },
        ];

        let enhanced = enhance_ai_midi_tracks(raw_tracks, &env, 120.0, 0.0);
        let drums = enhanced.iter().find(|t| t.is_drum).unwrap();
        assert_eq!(drums.bank, HARP_STUDIO_SYNTH_BANK, "Studio 808 bank 129 must be preserved");
        assert!(
            !enhanced.iter().any(|t| !t.is_drum && matches!(t.program, 64..=67)),
            "Saxophone hallucination should be remapped in orchestral/drum mixes"
        );
        let guitar = enhanced.iter().find(|t| t.program == 24).unwrap();
        let vel_set: std::collections::HashSet<u8> = guitar.notes.iter().map(|n| n.velocity).collect();
        assert!(vel_set.len() >= 3, "expected humanized velocity variation on rapid guitar arpeggio");
    }

    #[test]
    fn fuse_hybrid_drums_recovers_missing_hits_and_cleans_trap_toms() {
        let adtof = vec![TranscribedNote {
            pitch: 36,
            start_beat: 4.0,
            duration_beats: 0.25,
            velocity: 112,
            label: "Kick".into(),
        }];
        let rust_hybrid = vec![
            TranscribedNote {
                pitch: 36,
                start_beat: 0.0,
                duration_beats: 0.25,
                velocity: 100,
                label: "Kick".into(),
            },
            TranscribedNote {
                pitch: 39,
                start_beat: 1.0,
                duration_beats: 0.25,
                velocity: 95,
                label: "Clap".into(),
            },
        ];
        let yourmt3 = vec![TranscribedNote {
            pitch: 45,
            start_beat: 2.0,
            duration_beats: 0.25,
            velocity: 50,
            label: "Low Tom".into(),
        }];

        let fused = fuse_hybrid_drums(&adtof, &rust_hybrid, &yourmt3, 120.0, true);
        assert_eq!(fused.len(), 3, "expected ADTOF + Rust missing hits without low-vel trap tom");
        assert!(fused.iter().any(|n| n.pitch == 36 && n.start_beat == 0.0));
        assert!(fused.iter().any(|n| n.pitch == 39 && n.start_beat == 1.0));
        assert!(!fused.iter().any(|n| n.pitch == 45));
    }

    #[test]
    fn dense_strings_split_into_spiccato_and_sustain_and_route_to_installed_sfz() {
        let mut strings_notes = Vec::new();
        for i in 0..16 {
            strings_notes.push(TranscribedNote {
                pitch: 64 + (i % 4),
                start_beat: i as f64 * 0.25,
                duration_beats: 0.20,
                velocity: 92,
                label: "E4".into(),
            });
        }
        for i in 0..4 {
            strings_notes.push(TranscribedNote {
                pitch: 52,
                start_beat: 4.0 + i as f64 * 2.0,
                duration_beats: 1.8,
                velocity: 84,
                label: "E3".into(),
            });
        }
        let tracks = vec![
            ParsedMidiTrack {
                name: "Strings".into(),
                preset: "strings".into(),
                is_drum: false,
                bank: 0,
                program: 48,
                suggested_fx_preset: Some("cinematic-strings".into()),
                suggested_fx_params: None,
                sfz_instrument_id: None,
                default_sidechain_duck: 0,
                default_hall_send: 0,
                source_stem: None,
                notes: strings_notes,
                control_events: vec![],
                default_volume: 85,
                default_pan: 0,
            },
            ParsedMidiTrack {
                name: "Brass".into(),
                preset: "brass".into(),
                is_drum: false,
                bank: 0,
                program: 61,
                suggested_fx_preset: None,
                suggested_fx_params: None,
                sfz_instrument_id: None,
                default_sidechain_duck: 0,
                default_hall_send: 0,
                source_stem: None,
                notes: vec![
                    TranscribedNote {
                        pitch: 86,
                        start_beat: 1.0,
                        duration_beats: 0.15,
                        velocity: 60,
                        label: "D6".into(),
                    },
                    TranscribedNote {
                        pitch: 55,
                        start_beat: 2.0,
                        duration_beats: 1.0,
                        velocity: 95,
                        label: "G3".into(),
                    },
                ],
                control_events: vec![],
                default_volume: 80,
                default_pan: 0,
            },
        ];

        let mut tracks = enhance_ai_midi_tracks_with_key(
            tracks,
            &crate::audio::dynamics::AudioDynamicsEnvelope::from_samples(&[], 48_000),
            120.0,
            0.0,
            Some("C# Minor"),
        );
        let installed: std::collections::HashSet<String> = [
            "vsco2-orchestra:strings-spiccato",
            "vsco2-orchestra:strings-sustain",
            "vsco2-orchestra:brass-section",
            "meta-guitars-piano:nylon-guitar",
            "studio-drums:trap-808",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        apply_installed_sfz_routing(&mut tracks, &installed, true);

        assert!(tracks.iter().any(|t| {
            t.sfz_instrument_id.as_deref() == Some("vsco2-orchestra:strings-spiccato")
                && t.bank == crate::audio::soundfont::HARP_SFZ_BANK
        }));
        assert!(tracks.iter().any(|t| {
            t.sfz_instrument_id.as_deref() == Some("vsco2-orchestra:strings-sustain")
                && t.default_sidechain_duck >= 20
        }));
        assert!(!tracks.iter().any(|t| t.program == 40));
        let brass = tracks.iter().find(|t| t.preset == "brass").unwrap();
        assert_eq!(brass.notes.len(), 1);
        assert_eq!(brass.notes[0].pitch, 55);
    }

    #[test]
    fn trap_drum_humanizer_shapes_hihat_wave_roll_crescendo_and_snare_pocket() {
        let mut notes = vec![
            TranscribedNote { pitch: 36, start_beat: 0.0, duration_beats: 0.25, velocity: 110, label: "C2".into() },
            TranscribedNote { pitch: 38, start_beat: 1.0, duration_beats: 0.25, velocity: 105, label: "D2".into() },
            // 32nd hi-hat roll (IOI = 0.125 beats)
            TranscribedNote { pitch: 42, start_beat: 2.0, duration_beats: 0.1, velocity: 100, label: "F#2".into() },
            TranscribedNote { pitch: 42, start_beat: 2.125, duration_beats: 0.1, velocity: 100, label: "F#2".into() },
            TranscribedNote { pitch: 42, start_beat: 2.25, duration_beats: 0.1, velocity: 100, label: "F#2".into() },
            TranscribedNote { pitch: 42, start_beat: 2.375, duration_beats: 0.1, velocity: 100, label: "F#2".into() },
        ];
        let out = humanize_notes_for_track(&notes, 120.0, 1.0, HumanizeStyle::TrapPocket);
        let snare = out.iter().find(|n| n.pitch == 38).unwrap();
        // +2 ms at 120 BPM = +0.004 beats
        assert!((snare.start_beat - 1.004).abs() < 0.002, "snare.start_beat={}", snare.start_beat);

        let hats: Vec<&TranscribedNote> = out.iter().filter(|n| n.pitch == 42).collect();
        assert!(hats[3].velocity > hats[0].velocity + 20, "roll crescendo failed: {:?}", hats);

        // Also check chord strum & hammer-on softening
        notes = vec![
            TranscribedNote { pitch: 60, start_beat: 0.0, duration_beats: 1.0, velocity: 90, label: "C4".into() },
            TranscribedNote { pitch: 64, start_beat: 0.0, duration_beats: 1.0, velocity: 90, label: "E4".into() },
            TranscribedNote { pitch: 67, start_beat: 0.0, duration_beats: 1.0, velocity: 90, label: "G4".into() },
        ];
        let strummed = humanize_notes_for_track(&notes, 120.0, 1.0, HumanizeStyle::GuitarStrum);
        assert!(strummed[0].start_beat < strummed[1].start_beat && strummed[1].start_beat < strummed[2].start_beat);
    }

    #[test]
    fn string_splitter_keeps_simultaneous_drop_chords_in_sustain_and_fast_ostinatos_in_spiccato() {
        let mk = |pitch: u8, start: f64, dur: f64| TranscribedNote {
            pitch,
            start_beat: start,
            duration_beats: dur,
            velocity: 96,
            label: midi_to_label(pitch),
        };
        let mut notes = Vec::new();
        // 4-note sustained drop chord + octave lead at Beat 0 and Beat 2 (simultaneous ioi == 0.0!)
        for beat in [0.0, 2.0] {
            notes.push(mk(57, beat, 1.8));
            notes.push(mk(64, beat + 0.005, 1.8));
            notes.push(mk(69, beat + 0.010, 1.8));
            notes.push(mk(81, beat + 0.015, 1.8));
        }
        // Fast monophonic 16th-note spiccato ostinato from Beat 4..6
        for step in 0..8 {
            notes.push(mk(60 + (step % 3) as u8, 4.0 + step as f64 * 0.25, 0.22));
        }
        // Ambiguous 0.50-beat note inside a fast phrase -> Spiccato; isolated 0.52-beat chord -> Sustain
        notes.push(mk(65, 6.0, 0.50));
        notes.push(mk(67, 6.25, 0.20));
        notes.push(mk(60, 10.0, 0.52));
        notes.push(mk(67, 10.01, 0.52));

        let (spic, sus) = split_spiccato_and_sustain_strings(&notes);
        // All 8 sustained drop chord notes + 2 isolated 0.52-beat chord notes -> Sustain
        assert_eq!(sus.len(), 10, "expected 10 sustain notes, got {}", sus.len());
        assert_eq!(spic.len(), 10, "expected 10 spiccato notes, got {}", spic.len());
        assert!(sus.iter().any(|n| n.pitch == 81 && n.start_beat < 0.05));
        assert!(spic.iter().all(|n| n.duration_beats < 0.60));
    }

    #[test]
    fn per_stem_bleed_gate_prunes_noise_floor_piano_and_verse_brass_but_keeps_drop_brass() {
        use crate::audio::dynamics::{AudioDynamicsEnvelope, StemAudioProfile, StemDynamicsMap};
        let sr = 48_000u32;
        let n = sr as usize * 4;
        let mix_samples: Vec<f32> = (0..n)
            .map(|i| 0.40 * (std::f32::consts::TAU * 330.0 * (i as f32 / sr as f32)).sin())
            .collect();
        let piano_bleed: Vec<f32> = (0..n)
            .map(|i| 0.015 * (std::f32::consts::TAU * 440.0 * (i as f32 / sr as f32)).sin())
            .collect();
        let other_stem: Vec<f32> = (0..n)
            .map(|i| {
                let t = i as f32 / sr as f32;
                let amp = if t < 2.0 { 0.04 } else { 0.35 };
                amp * (std::f32::consts::TAU * 520.0 * t).sin()
            })
            .collect();

        let mut map = StemDynamicsMap::from_mix_only(AudioDynamicsEnvelope::from_samples(&mix_samples, sr));
        map.stems.insert("piano".into(), StemAudioProfile::from_envelope(AudioDynamicsEnvelope::from_samples(&piano_bleed, sr)));
        map.stems.insert("other".into(), StemAudioProfile::from_envelope(AudioDynamicsEnvelope::from_samples(&other_stem, sr)));

        let piano_tr = ParsedMidiTrack {
            name: "Piano".into(),
            preset: "piano".into(),
            is_drum: false,
            bank: 0,
            program: 0,
            suggested_fx_preset: None,
            suggested_fx_params: None,
            sfz_instrument_id: None,
            default_sidechain_duck: 0,
            default_hall_send: 0,
            source_stem: Some("piano".into()),
            notes: vec![
                TranscribedNote { pitch: 60, start_beat: 1.0, duration_beats: 0.5, velocity: 80, label: "C4".into() },
                TranscribedNote { pitch: 64, start_beat: 2.0, duration_beats: 0.5, velocity: 80, label: "E4".into() },
                TranscribedNote { pitch: 67, start_beat: 5.0, duration_beats: 0.5, velocity: 80, label: "G4".into() },
            ],
            control_events: Vec::new(),
            default_volume: 85,
            default_pan: 0,
        };
        let brass_tr = ParsedMidiTrack {
            name: "Brass".into(),
            preset: "brass".into(),
            is_drum: false,
            bank: 0,
            program: 61,
            suggested_fx_preset: Some("epic-brass".into()),
            suggested_fx_params: None,
            sfz_instrument_id: None,
            default_sidechain_duck: 0,
            default_hall_send: 0,
            source_stem: Some("other".into()),
            notes: vec![
                TranscribedNote { pitch: 55, start_beat: 1.0, duration_beats: 0.5, velocity: 90, label: "G3".into() },
                TranscribedNote { pitch: 60, start_beat: 5.0, duration_beats: 1.0, velocity: 100, label: "C4".into() },
            ],
            control_events: Vec::new(),
            default_volume: 88,
            default_pan: 0,
        };

        let out = enhance_ai_midi_tracks_with_stems(vec![piano_tr, brass_tr], &map, 120.0, 0.0, None);
        assert!(!out.iter().any(|t| t.preset == "piano"), "noise-floor piano bleed should be pruned");
        let brass = out.iter().find(|t| t.preset == "brass").expect("drop brass should survive");
        assert_eq!(brass.notes.len(), 1);
        assert!(brass.notes[0].start_beat >= 4.0, "only drop brass note should survive");
    }

    #[test]
    fn quiet_solo_piano_song_is_not_pruned_by_bleed_gate() {
        use crate::audio::dynamics::{AudioDynamicsEnvelope, StemAudioProfile, StemDynamicsMap};
        let sr = 48_000u32;
        let n = sr as usize * 3;
        let soft_piano: Vec<f32> = (0..n)
            .map(|i| 0.05 * (std::f32::consts::TAU * 440.0 * (i as f32 / sr as f32)).sin())
            .collect();
        let mut map = StemDynamicsMap::from_mix_only(AudioDynamicsEnvelope::from_samples(&soft_piano, sr));
        map.stems.insert("piano".into(), StemAudioProfile::from_envelope(AudioDynamicsEnvelope::from_samples(&soft_piano, sr)));

        let notes: Vec<TranscribedNote> = (0..12)
            .map(|i| TranscribedNote {
                pitch: 60 + (i % 5) as u8,
                start_beat: i as f64 * 0.5,
                duration_beats: 0.4,
                velocity: 78,
                label: "C4".into(),
            })
            .collect();
        let piano_tr = ParsedMidiTrack {
            name: "Acoustic Grand Piano".into(),
            preset: "piano".into(),
            is_drum: false,
            bank: 0,
            program: 0,
            suggested_fx_preset: None,
            suggested_fx_params: None,
            sfz_instrument_id: None,
            default_sidechain_duck: 0,
            default_hall_send: 0,
            source_stem: Some("piano".into()),
            notes,
            control_events: Vec::new(),
            default_volume: 85,
            default_pan: 0,
        };
        let out = enhance_ai_midi_tracks_with_stems(vec![piano_tr], &map, 120.0, 0.0, None);
        let piano = out.iter().find(|t| t.preset == "piano").expect("quiet solo piano must survive");
        assert_eq!(piano.notes.len(), 12);
    }

    #[test]
    fn cross_stem_arbitration_deduplicates_guitar_bleed_and_rescues_intro_pluck() {
        use crate::audio::dynamics::{AudioDynamicsEnvelope, StemAudioProfile, StemDynamicsMap};
        let sr = 48_000u32;
        let n = sr as usize * 4;
        let mix_samples: Vec<f32> = (0..n)
            .map(|i| {
                let t = i as f32 / sr as f32;
                let amp = if t < 2.0 { 0.08 } else { 0.35 };
                amp * (std::f32::consts::TAU * 600.0 * t).sin()
            })
            .collect();
        let gtr_samples: Vec<f32> = (0..n)
            .map(|i| {
                let t = i as f32 / sr as f32;
                let amp = if t < 2.0 { 0.002 } else { 0.22 };
                amp * (std::f32::consts::TAU * 900.0 * t).sin()
            })
            .collect();
        let other_samples: Vec<f32> = (0..n)
            .map(|i| {
                let t = i as f32 / sr as f32;
                let amp = if t < 2.0 { 0.075 } else { 0.08 };
                amp * (std::f32::consts::TAU * 900.0 * t).sin()
            })
            .collect();

        let mut map = StemDynamicsMap::from_mix_only(AudioDynamicsEnvelope::from_samples(&mix_samples, sr));
        map.stems.insert("guitar".into(), StemAudioProfile::from_envelope(AudioDynamicsEnvelope::from_samples(&gtr_samples, sr)));
        map.stems.insert("other".into(), StemAudioProfile::from_envelope(AudioDynamicsEnvelope::from_samples(&other_samples, sr)));

        let gtr_tr = ParsedMidiTrack {
            name: "Nylon Guitar".into(),
            preset: "guitar".into(),
            is_drum: false,
            bank: 0,
            program: 24,
            suggested_fx_preset: Some("nylon-oud-pluck".into()),
            suggested_fx_params: None,
            sfz_instrument_id: None,
            default_sidechain_duck: 0,
            default_hall_send: 0,
            source_stem: Some("guitar".into()),
            notes: vec![
                TranscribedNote { pitch: 64, start_beat: 4.0, duration_beats: 0.4, velocity: 85, label: "E4".into() },
                TranscribedNote { pitch: 67, start_beat: 5.0, duration_beats: 0.4, velocity: 85, label: "G4".into() },
            ],
            control_events: Vec::new(),
            default_volume: 85,
            default_pan: 0,
        };
        let other_tr = ParsedMidiTrack {
            name: "String Ensemble".into(),
            preset: "strings".into(),
            is_drum: false,
            bank: 0,
            program: 48,
            suggested_fx_preset: Some("cinematic-strings".into()),
            suggested_fx_params: None,
            sfz_instrument_id: None,
            default_sidechain_duck: 0,
            default_hall_send: 0,
            source_stem: Some("other".into()),
            notes: vec![
                // Fast monophonic intro pluck arpeggio in 0..2s (beats 0.4..1.4)
                TranscribedNote { pitch: 60, start_beat: 0.50, duration_beats: 0.22, velocity: 75, label: "C4".into() },
                TranscribedNote { pitch: 64, start_beat: 0.75, duration_beats: 0.22, velocity: 75, label: "E4".into() },
                TranscribedNote { pitch: 67, start_beat: 1.00, duration_beats: 0.22, velocity: 75, label: "G4".into() },
                TranscribedNote { pitch: 72, start_beat: 1.25, duration_beats: 0.22, velocity: 75, label: "C5".into() },
                TranscribedNote { pitch: 67, start_beat: 1.50, duration_beats: 0.22, velocity: 75, label: "G4".into() },
                // Duplicate verse notes overlapping guitar within 20ms
                TranscribedNote { pitch: 64, start_beat: 4.02, duration_beats: 0.4, velocity: 70, label: "E4".into() },
                TranscribedNote { pitch: 67, start_beat: 5.02, duration_beats: 0.4, velocity: 70, label: "G4".into() },
            ],
            control_events: Vec::new(),
            default_volume: 85,
            default_pan: 0,
        };

        let out = enhance_ai_midi_tracks_with_stems(vec![gtr_tr, other_tr], &map, 120.0, 0.0, None);
        let gtr = out.iter().find(|t| t.preset == "guitar").expect("guitar must survive");
        assert!(gtr.notes.len() >= 7, "guitar should have 2 verse notes + 5 rescued intro notes, got {}", gtr.notes.len());
        let other_remaining: usize = out.iter().filter(|t| t.preset == "strings").map(|t| t.notes.len()).sum();
        assert_eq!(other_remaining, 0, "other track duplicates and rescued intro notes should be gone, got {other_remaining}");
    }

    fn make_test_track(
        name: &str,
        preset: &str,
        is_drum: bool,
        bank: u16,
        program: u8,
        source_stem: Option<&str>,
        fx_preset: Option<&str>,
    ) -> ParsedMidiTrack {
        ParsedMidiTrack {
            name: name.into(),
            preset: preset.into(),
            is_drum,
            bank,
            program,
            suggested_fx_preset: fx_preset.map(str::to_string),
            suggested_fx_params: None,
            sfz_instrument_id: None,
            default_sidechain_duck: 0,
            default_hall_send: 0,
            source_stem: source_stem.map(str::to_string),
            notes: vec![TranscribedNote {
                pitch: 60,
                start_beat: 0.0,
                duration_beats: 1.0,
                velocity: 90,
                label: "C4".into(),
            }],
            control_events: Vec::new(),
            default_volume: 82,
            default_pan: 0,
        }
    }

    #[test]
    fn reference_auto_mix_populates_bounded_eq3_reverb_and_caps_808_sub() {
        use crate::audio::dynamics::{AudioDynamicsEnvelope, StemAudioProfile, StemDynamicsMap};
        use crate::audio::fx::FxEffectType;
        let sr = 48_000u32;
        let n = sr as usize;
        let mix: Vec<f32> = (0..n)
            .map(|i| 0.35 * (std::f32::consts::TAU * 300.0 * (i as f32 / sr as f32)).sin())
            .collect();
        let bright_gtr: Vec<f32> = (0..n)
            .map(|i| 0.25 * (std::f32::consts::TAU * 4_500.0 * (i as f32 / sr as f32)).sin())
            .collect();
        let loud_sub: Vec<f32> = (0..n)
            .map(|i| 0.65 * (std::f32::consts::TAU * 50.0 * (i as f32 / sr as f32)).sin())
            .collect();

        let mut map = StemDynamicsMap::from_mix_only(AudioDynamicsEnvelope::from_samples(&mix, sr));
        map.stems.insert(
            "guitar".into(),
            StemAudioProfile::from_envelope(AudioDynamicsEnvelope::from_samples(&bright_gtr, sr)),
        );
        map.stems.insert(
            "bass".into(),
            StemAudioProfile::from_envelope(AudioDynamicsEnvelope::from_samples(&loud_sub, sr)),
        );

        let mut gtr = make_test_track("Nylon Guitar", "guitar", false, 0, 24, Some("guitar"), Some("nylon-oud-pluck"));
        compute_reference_auto_mix(&mut gtr, &map, false);
        assert!((52..=92).contains(&gtr.default_volume));
        let gtr_fx = gtr.suggested_fx_params.as_ref().expect("guitar fx populated");
        let eq = gtr_fx.slots.as_ref().unwrap().iter().find(|s| s.effect == FxEffectType::Eq3).expect("eq3 slot");
        assert!(eq.param3 > 56 && eq.param3 <= 68, "bright guitar stem should lift treble within 32..=68, got {}", eq.param3);
        let rev = gtr_fx.slots.as_ref().unwrap().iter().find(|s| s.effect == FxEffectType::Reverb).expect("reverb slot");
        assert!((12..=18).contains(&rev.mix), "guitar reverb mix={}, expected 12..=18", rev.mix);

        let mut bass = make_test_track("808 Sub Bass", "bass", false, HARP_STUDIO_SYNTH_BANK, 38, Some("bass"), Some("sub-bass-glue"));
        compute_reference_auto_mix(&mut bass, &map, true);
        assert!(bass.default_volume <= 72, "808 sub volume must be capped <= 72, got {}", bass.default_volume);
        let bass_fx = bass.suggested_fx_params.as_ref().expect("bass fx populated");
        assert!(bass_fx.slots.as_ref().unwrap().iter().any(|s| s.effect == FxEffectType::Eq3));
    }

    #[test]
    fn small_guitar_stem_strings_do_not_hijack_large_other_stem_sustain_strings() {
        use crate::audio::dynamics::{AudioDynamicsEnvelope, StemAudioProfile, StemDynamicsMap};
        let sr = 48_000u32;
        let n = sr as usize * 4;
        let mix_samples: Vec<f32> = (0..n)
            .map(|i| 0.35 * (std::f32::consts::TAU * 330.0 * (i as f32 / sr as f32)).sin())
            .collect();
        let gtr_samples: Vec<f32> = (0..n)
            .map(|i| {
                let t = i as f32 / sr as f32;
                let amp = if t < 2.0 { 0.25 } else { 0.005 };
                amp * (std::f32::consts::TAU * 440.0 * t).sin()
            })
            .collect();
        let other_samples: Vec<f32> = (0..n)
            .map(|i| {
                let t = i as f32 / sr as f32;
                let amp = if t < 2.0 { 0.02 } else { 0.35 };
                amp * (std::f32::consts::TAU * 520.0 * t).sin()
            })
            .collect();
        let mut map = StemDynamicsMap::from_mix_only(AudioDynamicsEnvelope::from_samples(&mix_samples, sr));
        map.stems.insert("guitar".into(), StemAudioProfile::from_envelope(AudioDynamicsEnvelope::from_samples(&gtr_samples, sr)));
        map.stems.insert("other".into(), StemAudioProfile::from_envelope(AudioDynamicsEnvelope::from_samples(&other_samples, sr)));

        let mut gtr_str = make_test_track("String Ensemble", "strings", false, 0, 48, Some("guitar"), Some("cinematic-strings"));
        gtr_str.notes = vec![TranscribedNote { pitch: 60, start_beat: 0.5, duration_beats: 1.0, velocity: 80, label: "C4".into() }];

        let mut other_str = make_test_track("String Ensemble", "strings", false, 0, 48, Some("other"), Some("cinematic-strings"));
        other_str.notes = (0..16)
            .map(|i| TranscribedNote {
                pitch: 64 + (i % 4) as u8,
                start_beat: 4.5 + (i / 4) as f64 * 1.5,
                duration_beats: 0.9,
                velocity: 100,
                label: "E4".into(),
            })
            .collect();

        let out = enhance_ai_midi_tracks_with_stems(vec![gtr_str, other_str], &map, 120.0, 0.0, None);
        let sus = out.iter().find(|t| t.name == "Sustain Strings").expect("Sustain Strings must survive");
        assert!(sus.notes.len() >= 12, "Drop Sustain Strings from other stem must not be pruned by silent guitar stem, got {}", sus.notes.len());
    }

    #[test]
    fn sfz_routing_prioritizes_vpo3_hard_trap_spanish_nylon_and_never_hijacks_pitched_timpani() {
        let mut installed = std::collections::HashSet::new();
        for id in [
            "studio-drums:hard-trap",
            "studio-drums:trap-808",
            "vpo3-orchestra:strings-sustain",
            "vpo3-orchestra:strings-spiccato",
            "vpo3-orchestra:brass-section",
            "vpo3-orchestra:timpani",
            "vsco2-orchestra:strings-sustain",
            "meta-guitars-piano:spanish-nylon",
            "meta-guitars-piano:nylon-guitar",
        ] {
            installed.insert(id.to_string());
        }

        let mut tracks = vec![
            make_test_track("Trap / 808 Drums", "drums", true, 129, 25, Some("drums"), Some("trap-808-drums")),
            make_test_track("Timpani", "drums", false, 0, 47, Some("other"), Some("cinematic-drums")),
            make_test_track("Sustain Strings", "strings", false, 0, 48, Some("other"), Some("cinematic-strings")),
            make_test_track("Spiccato Strings", "strings", false, 0, 45, Some("other"), Some("orchestral-staccato")),
            make_test_track("Brass Section", "brass", false, 0, 61, Some("other"), Some("epic-brass")),
            make_test_track("Nylon Guitar", "guitar", false, 0, 24, Some("guitar"), Some("nylon-oud-pluck")),
        ];

        apply_installed_sfz_routing(&mut tracks, &installed, true);

        assert_eq!(tracks[0].sfz_instrument_id.as_deref(), Some("studio-drums:hard-trap"));
        // Review Focus #5: pitched GM 47 Timpani (is_drum=false, preset="drums") MUST route to vpo3-orchestra:timpani!
        assert_eq!(tracks[1].sfz_instrument_id.as_deref(), Some("vpo3-orchestra:timpani"));
        assert_eq!(tracks[2].sfz_instrument_id.as_deref(), Some("vpo3-orchestra:strings-sustain"));
        assert_eq!(tracks[3].sfz_instrument_id.as_deref(), Some("vpo3-orchestra:strings-spiccato"));
        assert_eq!(tracks[4].sfz_instrument_id.as_deref(), Some("vpo3-orchestra:brass-section"));
        assert_eq!(tracks[5].sfz_instrument_id.as_deref(), Some("meta-guitars-piano:spanish-nylon"));
    }

    #[test]
    fn fuse_guitar_transcriptions_keeps_yourmt3_program_and_adopts_basic_pitch_onsets_and_bends() {
        let ym_track = ParsedMidiTrack {
            name: "Steel Acoustic Guitar".into(),
            preset: "guitar".into(),
            is_drum: false,
            bank: 0,
            program: 25,
            suggested_fx_preset: Some("nylon-oud-pluck".into()),
            suggested_fx_params: None,
            sfz_instrument_id: None,
            default_sidechain_duck: 0,
            default_hall_send: 0,
            source_stem: Some("guitar".into()),
            notes: vec![
                TranscribedNote { pitch: 64, start_beat: 0.02, duration_beats: 0.45, velocity: 88, label: "E4".into() },
                TranscribedNote { pitch: 67, start_beat: 2.00, duration_beats: 0.50, velocity: 85, label: "G4".into() },
            ],
            control_events: Vec::new(),
            default_volume: 84,
            default_pan: 0,
        };
        let bp_track = ParsedMidiTrack {
            name: "Grand Piano".into(),
            preset: "piano".into(),
            is_drum: false,
            bank: 0,
            program: 0,
            suggested_fx_preset: None,
            suggested_fx_params: None,
            sfz_instrument_id: None,
            default_sidechain_duck: 0,
            default_hall_send: 0,
            source_stem: Some("guitar".into()),
            notes: vec![
                TranscribedNote { pitch: 64, start_beat: 0.00, duration_beats: 0.24, velocity: 92, label: "E4".into() },
                TranscribedNote { pitch: 66, start_beat: 0.25, duration_beats: 0.24, velocity: 86, label: "F#4".into() },
            ],
            control_events: vec![TranscribedControlEvent {
                beat: 0.12,
                kind: ControlEventKind::PitchBend { value: 10923 },
            }],
            default_volume: 80,
            default_pan: 0,
        };

        let fused = fuse_guitar_transcriptions(vec![ym_track.clone()], &[bp_track], 120.0, crate::audio::stem_midi::GuitarTimbre::AcousticNylon);
        assert_eq!(fused.len(), 1);
        assert_eq!(fused[0].program, 25, "must keep YourMT3+ guitar program classification");
        assert_eq!(fused[0].preset, "guitar");
        // 0.00 (BP wins over 0.02 within 42ms), 0.25 (BP new 16th), 2.00 (YM chordal backup kept)
        assert_eq!(fused[0].notes.len(), 3);
        assert!((fused[0].notes[0].start_beat - 0.0).abs() < 1e-3);
        assert!(
            fused[0].control_events.iter().any(|c| matches!(
                c.kind,
                ControlEventKind::PitchBend { value } if value > 9000
            )),
            "wide Basic Pitch bend must be adopted: {:?}",
            fused[0].control_events
        );
        assert!(
            fused[0].control_events.iter().any(|c| matches!(
                c.kind,
                ControlEventKind::PitchBend { value: 8192 }
            )),
            "adopted bend must reset to center (8192): {:?}",
            fused[0].control_events
        );

        // Empty Basic Pitch -> transparently returns YourMT3+ intact
        let fallback = fuse_guitar_transcriptions(vec![ym_track], &[], 120.0, crate::audio::stem_midi::GuitarTimbre::AcousticNylon);
        assert_eq!(fallback.len(), 1);
        assert_eq!(fallback[0].notes.len(), 2);
    }

    #[test]
    fn all_zero_silent_stem_wav_falls_back_to_mix_without_pruning_or_skewing_eq() {
        use crate::audio::dynamics::{AudioDynamicsEnvelope, StemAudioProfile, StemDynamicsMap};
        use crate::audio::fx::FxEffectType;
        let sr = 48_000u32;
        let n = sr as usize * 2;
        let mix_samples: Vec<f32> = (0..n)
            .map(|i| 0.35 * (std::f32::consts::TAU * 220.0 * (i as f32 / sr as f32)).sin())
            .collect();
        let silent = vec![0.0f32; n];
        let mut map = StemDynamicsMap::from_mix_only(AudioDynamicsEnvelope::from_samples(&mix_samples, sr));
        map.stems.insert("bass".into(), StemAudioProfile::from_envelope(AudioDynamicsEnvelope::from_samples(&silent, sr)));

        let bass = make_test_track("Finger Bass", "bass", false, 0, 33, Some("bass"), Some("sub-bass-glue"));
        let out = enhance_ai_midi_tracks_with_stems(vec![bass], &map, 120.0, 0.0, None);
        assert_eq!(out.len(), 1, "all-zero silent stem must fall back to mix and NOT drop track");
        let eq = out[0].suggested_fx_params.as_ref().unwrap().slots.as_ref().unwrap().iter().find(|s| s.effect == FxEffectType::Eq3).unwrap();
        assert_eq!(eq.param1, 50, "silent stem must not skew Eq3 low band with fake [0.33,0.34,0.33]");
    }

    #[test]
    fn quiet_solo_brass_phrase_is_not_pruned_by_bleed_gate() {
        use crate::audio::dynamics::{AudioDynamicsEnvelope, StemAudioProfile, StemDynamicsMap};
        let sr = 48_000u32;
        let n = sr as usize * 4;
        // 0..2s soft horn phrase (0.06), 2..4s loud horn climax (0.35); brass stem carries the mix
        let horn: Vec<f32> = (0..n)
            .map(|i| {
                let t = i as f32 / sr as f32;
                let amp = if t < 2.0 { 0.06 } else { 0.35 };
                amp * (std::f32::consts::TAU * 260.0 * t).sin()
            })
            .collect();
        let mut map = StemDynamicsMap::from_mix_only(AudioDynamicsEnvelope::from_samples(&horn, sr));
        map.stems.insert("other".into(), StemAudioProfile::from_envelope(AudioDynamicsEnvelope::from_samples(&horn, sr)));

        let mut brass = make_test_track("Brass Section", "brass", false, 0, 61, Some("other"), Some("epic-brass"));
        brass.notes = vec![
            TranscribedNote { pitch: 55, start_beat: 1.0, duration_beats: 1.0, velocity: 90, label: "G3".into() },
            TranscribedNote { pitch: 60, start_beat: 5.0, duration_beats: 1.0, velocity: 100, label: "C4".into() },
        ];
        //Wait: 0.06 is < 0.45 * 0.35, so test a medium-soft 0.17 solo phrase (48% of p95, < 60% of mix_p95!)
        let horn2: Vec<f32> = (0..n)
            .map(|i| {
                let t = i as f32 / sr as f32;
                let amp = if t < 2.0 { 0.17 } else { 0.35 };
                amp * (std::f32::consts::TAU * 260.0 * t).sin()
            })
            .collect();
        let mut map2 = StemDynamicsMap::from_mix_only(AudioDynamicsEnvelope::from_samples(&horn2, sr));
        map2.stems.insert("other".into(), StemAudioProfile::from_envelope(AudioDynamicsEnvelope::from_samples(&horn2, sr)));
        let out = enhance_ai_midi_tracks_with_stems(vec![brass], &map2, 120.0, 0.0, None);
        assert_eq!(out[0].notes.len(), 2, "solo brass phrase at 48% of p95 must survive");
    }

    #[test]
    fn fuse_guitar_transcriptions_deduplicates_secondary_tracks_and_avoids_drums() {
        let drum_tr = make_test_track("Drums", "drums", true, 128, 0, Some("guitar"), None);
        let mut sec_str = make_test_track("Strings", "strings", false, 0, 48, Some("guitar"), None);
        sec_str.notes = vec![
            TranscribedNote { pitch: 64, start_beat: 0.01, duration_beats: 0.3, velocity: 80, label: "E4".into() },
            TranscribedNote { pitch: 72, start_beat: 4.00, duration_beats: 1.0, velocity: 80, label: "C5".into() },
        ];
        let gtr_tr = make_test_track("Nylon Guitar", "guitar", false, 0, 24, Some("guitar"), Some("nylon-oud-pluck"));
        let bp_tr = make_test_track("Grand Piano", "piano", false, 0, 0, Some("guitar"), None);
        let mut bp_tr = bp_tr;
        bp_tr.notes = vec![TranscribedNote { pitch: 64, start_beat: 0.00, duration_beats: 0.25, velocity: 90, label: "E4".into() }];

        let fused = fuse_guitar_transcriptions(vec![drum_tr, sec_str, gtr_tr], &[bp_tr], 120.0, crate::audio::stem_midi::GuitarTimbre::AcousticNylon);
        let strings_after = fused.iter().find(|t| t.preset == "strings").unwrap();
        assert_eq!(strings_after.notes.len(), 1, "overlapping guitar note on secondary track must be deduplicated");
        assert_eq!(strings_after.notes[0].pitch, 72);
    }

    #[test]
    fn pitch_bend_sanitizer_resets_stuck_bends_strips_poly_overlaps_and_smooths_basic_pitch() {
        let notes = vec![
            // Note A (0.0..1.0) followed immediately by Note B (1.0..2.0, zero gap)
            TranscribedNote { pitch: 67, start_beat: 0.0, duration_beats: 1.0, velocity: 100, label: "G4".into() },
            TranscribedNote { pitch: 69, start_beat: 1.0, duration_beats: 1.0, velocity: 100, label: "A4".into() },
            // Polyphonic overlap: Note C (3.0..4.0) + Note D (3.2..4.2)
            TranscribedNote { pitch: 60, start_beat: 3.0, duration_beats: 1.0, velocity: 90, label: "C4".into() },
            TranscribedNote { pitch: 64, start_beat: 3.2, duration_beats: 1.0, velocity: 90, label: "E4".into() },
            // Note E (5.0..6.0) with single-bin Basic Pitch jitter (9557 = +1365 ticks)
            TranscribedNote { pitch: 71, start_beat: 5.0, duration_beats: 1.0, velocity: 95, label: "B4".into() },
            // Note F (7.0..8.5) with wide intentional Basic Pitch bend
            TranscribedNote { pitch: 74, start_beat: 7.0, duration_beats: 1.5, velocity: 105, label: "D5".into() },
            // Overlapping pair: Note G (9.0..10.5) bent at 9.2, Note H (9.8..11.0) starts before Note G ends
            TranscribedNote { pitch: 76, start_beat: 9.0, duration_beats: 1.5, velocity: 100, label: "E5".into() },
            TranscribedNote { pitch: 79, start_beat: 9.8, duration_beats: 1.2, velocity: 100, label: "G5".into() },
        ];
        let mut control_events = vec![
            TranscribedControlEvent { beat: 0.4, kind: ControlEventKind::PitchBend { value: 13653 } },
            // Polyphonic overlap bend
            TranscribedControlEvent { beat: 3.5, kind: ControlEventKind::PitchBend { value: 11000 } },
            // Single-bin Basic Pitch jitter
            TranscribedControlEvent { beat: 5.3, kind: ControlEventKind::PitchBend { value: 9557 } },
            // Wide intentional rock bend
            TranscribedControlEvent { beat: 7.05, kind: ControlEventKind::PitchBend { value: 8192 } },
            TranscribedControlEvent { beat: 7.20, kind: ControlEventKind::PitchBend { value: 10923 } },
            TranscribedControlEvent { beat: 7.35, kind: ControlEventKind::PitchBend { value: 13653 } },
            TranscribedControlEvent { beat: 7.50, kind: ControlEventKind::PitchBend { value: 13653 } },
            TranscribedControlEvent { beat: 7.65, kind: ControlEventKind::PitchBend { value: 8192 } },
            // Overlapping Note G bend before Note H starts at 9.8
            TranscribedControlEvent { beat: 9.20, kind: ControlEventKind::PitchBend { value: 12000 } },
        ];

        sanitize_track_pitch_bends(&notes, &mut control_events, 120.0, true);

        let bends: Vec<(f64, u16)> = control_events
            .iter()
            .filter_map(|e| match e.kind {
                ControlEventKind::PitchBend { value } => Some((e.beat, value)),
                _ => None,
            })
            .collect();

        // 1. Stuck trailing bend on Note A must reset to 8192 strictly before Note B (1.0)
        assert!(
            bends.iter().any(|&(b, v)| (0.995..1.0).contains(&b) && v == 8192),
            "expected center reset strictly before Note B at 1.0, got {bends:?}"
        );
        // No non-center bend active during Note B (1.0..2.0)
        assert!(
            !bends.iter().any(|&(b, v)| (1.0..2.0).contains(&b) && v != 8192),
            "Note B must not inherit a non-center bend: {bends:?}"
        );

        // 2. Polyphonic overlap (3.2..4.0) must have zero non-center bends
        assert!(
            !bends.iter().any(|&(b, v)| (3.2..=4.0).contains(&b) && v != 8192),
            "polyphonic overlap must not contain non-center bends: {bends:?}"
        );

        // 3. Single-bin Basic Pitch jitter on Note E (5.0..6.0) must be collapsed to center
        assert!(
            !bends.iter().any(|&(b, v)| (5.0..=6.0).contains(&b) && v != 8192),
            "single-bin BP jitter must be collapsed: {bends:?}"
        );

        // 4. Wide intentional bend on Note F (7.0..8.5) must survive (> 11500) and reset to 8192 before Note F ends
        assert!(
            bends.iter().any(|&(b, v)| (7.0..=8.5).contains(&b) && v > 11500),
            "wide intentional rock bend must survive smoothing: {bends:?}"
        );
        assert!(
            bends.iter().any(|&(b, v)| (7.6..=8.5).contains(&b) && v == 8192),
            "wide bend must reset to 8192 before Note F ends: {bends:?}"
        );
        // 5. Overlapping Note H (9.8..11.0) must see a 8192 reset strictly before 9.8
        assert!(
            bends.iter().any(|&(b, v)| (9.79..9.80).contains(&b) && v == 8192),
            "overlapping note start at 9.8 must reset bend to 8192: {bends:?}"
        );
    }

    #[test]
    fn fuse_guitar_distorted_targets_rock_lead_and_deduplicates_clean_guitar() {
        use crate::audio::stem_midi::GuitarTimbre;
        let mut clean_gtr = make_test_track("Nylon Guitar", "guitar", false, 0, 24, Some("guitar"), Some("nylon-oud-pluck"));
        clean_gtr.notes = vec![
            TranscribedNote { pitch: 67, start_beat: 0.0, duration_beats: 0.5, velocity: 85, label: "G4".into() },
        ];
        let mut dist_gtr = make_test_track("Rock Electric Guitar", "guitar", false, 0, 30, Some("guitar"), Some("rock-lead-amp"));
        dist_gtr.notes = vec![
            TranscribedNote { pitch: 67, start_beat: 0.01, duration_beats: 0.5, velocity: 100, label: "G4".into() },
        ];
        let mut bp_tr = make_test_track("Grand Piano", "piano", false, 0, 0, Some("guitar"), None);
        bp_tr.notes = vec![
            TranscribedNote { pitch: 67, start_beat: 0.0, duration_beats: 0.5, velocity: 105, label: "G4".into() },
            TranscribedNote { pitch: 70, start_beat: 0.5, duration_beats: 0.5, velocity: 102, label: "A#4".into() },
        ];
        bp_tr.control_events = vec![
            TranscribedControlEvent { beat: 0.25, kind: ControlEventKind::PitchBend { value: 9557 } },
        ];

        let fused = fuse_guitar_transcriptions(vec![clean_gtr, dist_gtr], &[bp_tr], 120.0, GuitarTimbre::DistortedElectric);
        let rock_tr = fused.iter().find(|t| t.program == 30).expect("must target program 30");
        assert_eq!(rock_tr.suggested_fx_preset.as_deref(), Some("rock-lead-amp"));
        assert!(rock_tr.notes.iter().any(|n| n.pitch == 70));
        assert!(fused.iter().all(|t| t.program != 24 || t.notes.is_empty()), "secondary clean guitar duplicate must be removed");
        assert!(
            !rock_tr.control_events.iter().any(|c| matches!(c.kind, ControlEventKind::PitchBend { value } if value != 8192)),
            "single-bin BP jitter must be sanitized"
        );
    }

    #[test]
    fn piano_bleed_arbitration_prunes_loud_guitar_bleed_but_keeps_solo_piano_outro() {
        use crate::audio::dynamics::{AudioDynamicsEnvelope, StemAudioProfile, StemDynamicsMap};
        let sr = 48_000u32;
        let total_secs = 25usize; // 50 beats @ 120 BPM
        let mut gtr_wav = vec![0.0f32; sr as usize * total_secs];
        let mut piano_wav = vec![0.0f32; sr as usize * total_secs];
        let mut mix_wav = vec![0.0f32; sr as usize * total_secs];

        // 0..10s (beats 0..20): loud guitar (0.50), weak piano bleed (0.08)
        for i in 0..(sr as usize * 10) {
            let t = i as f32 / sr as f32;
            gtr_wav[i] = (std::f32::consts::TAU * 392.0 * t).sin() * 0.50;
            piano_wav[i] = (std::f32::consts::TAU * 784.0 * t).sin() * 0.08;
            mix_wav[i] = gtr_wav[i] + piano_wav[i];
        }
        // 18..24s (beats 36..48): silent guitar, genuine solo piano outro (0.20)
        for i in (sr as usize * 18)..(sr as usize * 24) {
            let t = i as f32 / sr as f32;
            piano_wav[i] = (std::f32::consts::TAU * 523.25 * t).sin() * 0.20;
            mix_wav[i] = piano_wav[i];
        }

        let mut map = StemDynamicsMap::from_mix_only(AudioDynamicsEnvelope::from_samples(&mix_wav, sr));
        map.stems.insert("guitar".into(), StemAudioProfile::from_envelope(AudioDynamicsEnvelope::from_samples(&gtr_wav, sr)));
        map.stems.insert("piano".into(), StemAudioProfile::from_envelope(AudioDynamicsEnvelope::from_samples(&piano_wav, sr)));

        let mut gtr_tr = make_test_track("Rock Electric Guitar", "guitar", false, 0, 30, Some("guitar"), Some("rock-lead-amp"));
        gtr_tr.notes = vec![
            TranscribedNote { pitch: 55, start_beat: 4.0, duration_beats: 1.0, velocity: 100, label: "G3".into() },
        ];
        let mut piano_tr = make_test_track("Grand Piano", "piano", false, 0, 0, Some("piano"), Some("warm-piano-hall"));
        piano_tr.notes = vec![
            // Beat 4.0: harmonic octave G4 bleed under loud guitar G3
            TranscribedNote { pitch: 67, start_beat: 4.01, duration_beats: 0.5, velocity: 70, label: "G4".into() },
            // Beat 40.0: solo piano outro C4
            TranscribedNote { pitch: 60, start_beat: 40.0, duration_beats: 2.0, velocity: 72, label: "C4".into() },
        ];

        let out = enhance_ai_midi_tracks_with_stems(vec![gtr_tr, piano_tr.clone()], &map, 120.0, 0.0, None);
        let p_out = out.iter().find(|t| t.preset == "piano").expect("solo outro piano must survive");
        assert_eq!(p_out.notes.len(), 1, "bleed at beat 4.0 must be pruned while outro at beat 40.0 survives: {:?}", p_out.notes);
        assert_eq!(p_out.notes[0].pitch, 60);

        // Pure solo piano song (no guitar/other): 100% preserved
        let solo_map = StemDynamicsMap::from_mix_only(AudioDynamicsEnvelope::from_samples(&piano_wav, sr));
        let solo_out = enhance_ai_midi_tracks_with_stems(vec![piano_tr.clone()], &solo_map, 120.0, 0.0, None);
        assert_eq!(solo_out[0].notes.len(), 2, "solo piano song must keep all notes");

        // Piano notes routed by Demucs into `other.wav` must NEVER self-prune against `oth_env`
        let mut oth_piano = make_test_track("Grand Piano", "piano", false, 0, 0, Some("other"), Some("warm-piano-hall"));
        oth_piano.notes = vec![
            TranscribedNote { pitch: 60, start_beat: 4.0, duration_beats: 1.0, velocity: 90, label: "C4".into() },
            TranscribedNote { pitch: 64, start_beat: 6.0, duration_beats: 1.0, velocity: 90, label: "E4".into() },
        ];
        let mut oth_map = StemDynamicsMap::from_mix_only(AudioDynamicsEnvelope::from_samples(&gtr_wav, sr));
        oth_map.stems.insert("other".into(), StemAudioProfile::from_envelope(AudioDynamicsEnvelope::from_samples(&gtr_wav, sr)));
        oth_map.stems.insert("piano".into(), StemAudioProfile::from_envelope(AudioDynamicsEnvelope::from_samples(&piano_wav, sr)));
        let oth_out = enhance_ai_midi_tracks_with_stems(vec![oth_piano], &oth_map, 120.0, 0.0, None);
        assert_eq!(oth_out[0].notes.len(), 2, "other-stem piano must never self-prune against its own stem");
    }

    #[test]
    fn gm_mapping_and_symphonic_strings_rebalance_preserve_choir_and_lead_melodies() {
        use crate::audio::fx::FxEffectType;

        let (preset, _, _, fx) = map_gm_program(false, 52);
        assert_eq!(preset, "strings", "GM Choir (52) must map to strings preset, not brass");
        assert_eq!(fx, Some("cinematic-strings"));

        let (g_preset, _, _, g_fx) = map_gm_program(false, 30);
        assert_eq!(g_preset, "guitar");
        assert_eq!(g_fx, Some("rock-lead-amp"));

        let (b_preset, _, _, b_fx) = map_gm_program(false, 33);
        assert_eq!(b_preset, "bass");
        assert_eq!(b_fx, Some("electric-bass-punch"));

        let amp_fx = build_base_fx_params("rock-lead-amp");
        let amp_slots = amp_fx.slots.as_ref().unwrap();
        let amp_slot = amp_slots.iter().find(|s| s.effect == FxEffectType::GuitarAmp).expect("rock-lead-amp must include GuitarAmp");
        assert_eq!((amp_slot.param1, amp_slot.param2, amp_slot.param3), (68, 58, 52));
        assert!(amp_slots.iter().any(|s| s.effect == FxEffectType::PingPongDelay && s.mix >= 24));
        assert!(amp_slots.iter().any(|s| s.effect == FxEffectType::Reverb && s.mix >= 28));

        let bass_fx = build_base_fx_params("electric-bass-punch");
        let b_slots = bass_fx.slots.as_ref().unwrap();
        let b_eq = b_slots.iter().find(|s| s.effect == FxEffectType::Eq3).expect("bass Eq3");
        let b_sat = b_slots.iter().find(|s| s.effect == FxEffectType::Saturator).expect("bass Saturator");
        assert!(b_eq.param1 >= 68, "electric-bass-punch must boost sub/low shelf >= 68, got {}", b_eq.param1);
        assert!(b_sat.param2 >= 76, "electric-bass-punch Saturator must boost sub punch >= 76, got {}", b_sat.param2);
        assert!(b_slots.iter().any(|s| s.effect == FxEffectType::Compressor));

        let high_violin = vec![
            TranscribedNote { pitch: 74, start_beat: 0.0, duration_beats: 0.40, velocity: 95, label: "D5".into() },
            TranscribedNote { pitch: 76, start_beat: 0.5, duration_beats: 0.40, velocity: 95, label: "E5".into() },
        ];
        let (spic, sust) = split_spiccato_and_sustain_strings(&high_violin);
        assert!(spic.is_empty(), "high violin melody (>= 0.35 beats) must route to Sustain");
        assert_eq!(sust.len(), 2);
    }

    #[test]
    fn sfz_routing_separates_rock_drums_distorted_guitar_electric_bass_organ_celesta_and_choir() {
        use crate::audio::studio_synth::STUDIO_808_BASS_PROGRAM;
        let installed: std::collections::HashSet<String> = [
            "studio-drums:hard-trap",
            "studio-drums:trap-808",
            "studio-drums:rock-kit",
            "rock-band:distorted-guitar",
            "rock-band:clean-guitar",
            "rock-band:finger-bass",
            "rock-band:picked-bass",
            "meta-guitars-piano:spanish-nylon",
            "meta-guitars-piano:steel-guitar",
            "salamander-grand:grand-piano",
            "vpo3-orchestra:choir-mixed",
            "vpo3-orchestra:celesta",
            "vpo3-orchestra:timpani",
            "vpo3-orchestra:strings-sustain",
            "vpo3-orchestra:strings-spiccato",
            "vpo3-orchestra:brass-section",
        ]
        .into_iter()
        .map(String::from)
        .collect();

        let mut rock_tracks = vec![
            make_test_track("Drums", "drums", true, 128, 0, Some("drums"), None),
            make_test_track("Rock Electric Guitar", "guitar", false, 0, 30, Some("guitar"), Some("rock-lead-amp")),
            make_test_track("Raw Dist Guitar", "guitar", false, 0, 30, Some("guitar"), None),
            make_test_track("Clean Electric Guitar", "guitar", false, 0, 27, Some("guitar"), Some("dreamy-guitar")),
            make_test_track("Picked Bass", "bass", false, 0, 34, Some("bass"), Some("electric-bass-punch")),
            make_test_track("Finger Bass", "bass", false, 0, 33, Some("bass"), Some("electric-bass-punch")),
            make_test_track("808 Sub Bass", "bass", false, HARP_STUDIO_SYNTH_BANK, STUDIO_808_BASS_PROGRAM, Some("bass"), Some("sub-bass-glue")),
            make_test_track("Organ", "piano", false, 0, 16, Some("other"), Some("warm-piano-hall")),
            make_test_track("Celesta", "piano", false, 0, 8, Some("piano"), Some("warm-piano-hall")),
            make_test_track("Choir & Voice", "strings", false, 0, 52, Some("other"), Some("cinematic-strings")),
            make_test_track("Timpani", "drums", false, 0, 47, Some("other"), None),
            make_test_track("Synth Pad 47", "synth", false, 1, 47, Some("other"), None),
        ];

        apply_installed_sfz_routing(&mut rock_tracks, &installed, false);
        assert_eq!(rock_tracks[0].sfz_instrument_id.as_deref(), Some("studio-drums:rock-kit"));
        // Rock Electric Guitar with rock-lead-amp routes clean looped guitar into the 4x12 tube amp
        assert_eq!(rock_tracks[1].sfz_instrument_id.as_deref(), Some("rock-band:clean-guitar"));
        assert!(
            (68..=72).contains(&rock_tracks[1].default_volume),
            "amp-driven rock guitar must sit balanced at 68..=72, got {}",
            rock_tracks[1].default_volume
        );
        // Without rock-lead-amp FX, GM prog 30 still uses distorted-guitar SFZ
        assert_eq!(rock_tracks[2].sfz_instrument_id.as_deref(), Some("rock-band:distorted-guitar"));
        assert_eq!(rock_tracks[3].sfz_instrument_id.as_deref(), Some("rock-band:clean-guitar"));
        assert_eq!(rock_tracks[4].sfz_instrument_id.as_deref(), Some("rock-band:picked-bass"));
        assert!(rock_tracks[4].default_volume >= 86, "picked bass must anchor low end >= 86, got {}", rock_tracks[4].default_volume);
        assert_eq!(rock_tracks[5].sfz_instrument_id.as_deref(), Some("rock-band:finger-bass"));
        assert_eq!(rock_tracks[6].sfz_instrument_id, None, "808 sub bank must stay Studio808Synth");
        assert_eq!(rock_tracks[7].sfz_instrument_id, None, "Organ must stay SF2 Organ, not Salamander Grand");
        assert_eq!(rock_tracks[8].sfz_instrument_id.as_deref(), Some("vpo3-orchestra:celesta"));
        assert!(rock_tracks[8].default_volume <= 68, "celesta shimmer must stay delicate <= 68, got {}", rock_tracks[8].default_volume);
        assert_eq!(rock_tracks[9].sfz_instrument_id.as_deref(), Some("vpo3-orchestra:choir-mixed"));
        assert_eq!(rock_tracks[10].sfz_instrument_id.as_deref(), Some("vpo3-orchestra:timpani"));
        assert_ne!(rock_tracks[11].sfz_instrument_id.as_deref(), Some("vpo3-orchestra:timpani"));

        let mut trap_tracks = vec![
            make_test_track("Drums", "drums", true, 128, 0, Some("drums"), None),
            make_test_track("Nylon Guitar", "guitar", false, 0, 24, Some("guitar"), Some("nylon-oud-pluck")),
        ];
        apply_installed_sfz_routing(&mut trap_tracks, &installed, true);
        assert_eq!(trap_tracks[0].sfz_instrument_id.as_deref(), Some("studio-drums:hard-trap"));
        assert_eq!(trap_tracks[1].sfz_instrument_id.as_deref(), Some("meta-guitars-piano:spanish-nylon"));
    }

    #[test]
    fn distorted_guitar_fusion_keeps_clean_yourmt3_melody_and_rejects_bp_harmonic_ghosts() {
        use crate::audio::stem_midi::GuitarTimbre;
        let mut ym = make_test_track("Rock Electric Guitar", "guitar", false, 0, 30, Some("guitar"), Some("rock-lead-amp"));
        ym.notes.clear();
        // 16 clean YourMT3+ rhythm notes (G3..Bb3)
        for i in 0..16 {
            ym.notes.push(TranscribedNote {
                pitch: if i % 2 == 0 { 55 } else { 58 },
                start_beat: 20.0 + i as f64 * 1.0,
                duration_beats: 0.9,
                velocity: 100,
                label: "Rhythm".into(),
            });
        }
        // Second remapped prog=30 solo track (from YourMT3+ prog=65 lead) starting at beat 0.0
        let mut ym_solo = make_test_track("Rock Electric Guitar", "guitar", false, 0, 30, Some("guitar"), Some("rock-lead-amp"));
        ym_solo.notes.clear();
        ym_solo.notes.push(TranscribedNote {
            pitch: 67,
            start_beat: 0.0,
            duration_beats: 2.0,
            velocity: 100,
            label: "G4".into(),
        });
        // Basic Pitch has 1 matching solo note + expressive bend + 8 polyphonic harmonic ghost notes (43)
        let mut bp = make_test_track("Grand Piano", "piano", false, 0, 0, Some("guitar"), None);
        bp.notes.clear();
        bp.notes.push(TranscribedNote { pitch: 67, start_beat: 0.01, duration_beats: 2.0, velocity: 95, label: "G4".into() });
        for g in 0..8 {
            bp.notes.push(TranscribedNote { pitch: 43, start_beat: g as f64 * 0.5 + 0.1, duration_beats: 0.25, velocity: 48, label: "Ghost".into() });
        }
        bp.control_events.push(TranscribedControlEvent { beat: 0.35, kind: ControlEventKind::PitchBend { value: 11200 } });
        bp.control_events.push(TranscribedControlEvent { beat: 0.50, kind: ControlEventKind::PitchBend { value: 11200 } });
        bp.control_events.push(TranscribedControlEvent { beat: 0.65, kind: ControlEventKind::PitchBend { value: 11200 } });

        let fused = fuse_guitar_transcriptions(vec![ym, ym_solo], &[bp], 120.0, GuitarTimbre::DistortedElectric);
        let rock = fused.iter().find(|t| t.program == 30).expect("rock guitar");
        assert_eq!(rock.notes.len(), 17, "must merge remapped prog=30 tracks and NOT add BP harmonic ghosts");
        assert!(!rock.notes.iter().any(|n| n.pitch == 43), "BP harmonic ghost pitch 43 must be rejected");
        assert!(
            rock.control_events.iter().any(|c| matches!(c.kind, ControlEventKind::PitchBend { value } if value > 9500)),
            "must adopt sanitized BP bend on merged solo note"
        );
    }

    #[test]
    fn enhance_stitches_yourmt3_string_chunks_before_spiccato_sustain_split() {
        use crate::audio::dynamics::{AudioDynamicsEnvelope, StemAudioProfile, StemDynamicsMap};
        let sr = 48_000u32;
        let wav: Vec<f32> = (0..(sr as usize * 12))
            .map(|i| (std::f32::consts::TAU * 220.0 * i as f32 / sr as f32).sin() * 0.30)
            .collect();
        let mut map = StemDynamicsMap::from_mix_only(AudioDynamicsEnvelope::from_samples(&wav, sr));
        map.stems.insert("other".into(), StemAudioProfile::from_envelope(AudioDynamicsEnvelope::from_samples(&wav, sr)));

        let mut str_tr = make_test_track("String Ensemble", "strings", false, 0, 48, Some("other"), Some("cinematic-strings"));
        str_tr.notes.clear();
        // 10 consecutive zero-gap 0.15-beat YourMT3+ chunks of a held D-Major chord (beats 0.0..1.5)
        for step in 0..10 {
            let b = step as f64 * 0.15;
            for &p in &[50u8, 66, 69, 74] {
                str_tr.notes.push(TranscribedNote { pitch: p, start_beat: b, duration_beats: 0.15, velocity: 100, label: "S".into() });
            }
        }
        // Plus real crisp changing-pitch spiccato notes (beats 4.0..6.0)
        for (idx, &p) in [55u8, 62, 58, 57, 55, 62, 58, 57].iter().enumerate() {
            str_tr.notes.push(TranscribedNote {
                pitch: p,
                start_beat: 4.0 + idx as f64 * 0.25,
                duration_beats: 0.14,
                velocity: 100,
                label: "Spic".into(),
            });
        }

        let out = enhance_ai_midi_tracks_with_stems(vec![str_tr], &map, 120.0, 0.0, None);
        let sus = out.iter().find(|t| t.preset == "strings" && t.program == 48).expect("Sustain Strings must exist");
        assert!(
            sus.notes.iter().any(|n| n.pitch == 74 && n.duration_beats >= 1.2),
            "zero-gap YourMT3+ chord chunks must stitch into Sustain Strings (>=1.2 beats), got {:?}",
            sus.notes
        );
        let spic = out.iter().find(|t| t.preset == "strings" && t.program == 45).expect("Spiccato Strings must exist");
        assert!(spic.notes.len() >= 6, "real rhythmic spiccato must stay in Spiccato Strings, got {}", spic.notes.len());
    }

    #[test]
    fn silent_piano_stem_converts_other_piano_hallucinations_away_from_grand_piano() {
        use crate::audio::dynamics::{AudioDynamicsEnvelope, StemAudioProfile, StemDynamicsMap};
        let sr = 48_000u32;
        let total = sr as usize * 16;
        let mut mix = vec![0.0f32; total];
        let mut other = vec![0.0f32; total];
        let silent_piano = vec![0.0005f32; total]; // -66 dBFS noise floor (Demucs proved no piano!)
        for i in 0..(sr as usize * 6) {
            let v = (std::f32::consts::TAU * 523.25 * i as f32 / sr as f32).sin() * 0.06;
            mix[i] = v;
            other[i] = v;
        }
        for i in (sr as usize * 8)..total {
            let v = (std::f32::consts::TAU * 220.0 * i as f32 / sr as f32).sin() * 0.35;
            mix[i] = v;
            other[i] = v;
        }
        let mut map = StemDynamicsMap::from_mix_only(AudioDynamicsEnvelope::from_samples(&mix, sr));
        map.stems.insert("other".into(), StemAudioProfile::from_envelope(AudioDynamicsEnvelope::from_samples(&other, sr)));
        map.stems.insert("piano".into(), StemAudioProfile::from_envelope(AudioDynamicsEnvelope::from_samples(&silent_piano, sr)));

        let mut str_tr = make_test_track("String Ensemble", "strings", false, 0, 48, Some("other"), Some("cinematic-strings"));
        str_tr.notes.clear();
        for step in 0..8 {
            str_tr.notes.push(TranscribedNote { pitch: 55, start_beat: 16.0 + step as f64 * 0.5, duration_beats: 0.45, velocity: 100, label: "G3".into() });
        }
        let mut p_tr = make_test_track("Grand Piano", "piano", false, 0, 0, Some("other"), Some("warm-piano-hall"));
        p_tr.notes.clear();
        // Quiet high intro sparkle (beats 1..5 -> 0.5..2.5s)
        for step in 0..5 {
            p_tr.notes.push(TranscribedNote { pitch: 79, start_beat: 1.0 + step as f64 * 0.5, duration_beats: 0.25, velocity: 100, label: "G5".into() });
        }
        // Loud drop orchestral chords mislabeled by YourMT3+ as prog=0 Piano (beats 16..20 -> 8..10s)
        for step in 0..8 {
            p_tr.notes.push(TranscribedNote { pitch: 55, start_beat: 16.0 + step as f64 * 0.5, duration_beats: 0.15, velocity: 100, label: "G3".into() });
            p_tr.notes.push(TranscribedNote { pitch: 62, start_beat: 16.0 + step as f64 * 0.5, duration_beats: 0.15, velocity: 100, label: "D4".into() });
        }

        let out = enhance_ai_midi_tracks_with_stems(vec![str_tr, p_tr], &map, 120.0, 0.0, None);
        assert!(
            !out.iter().any(|t| !t.is_drum && t.preset == "piano" && t.program <= 5),
            "silent piano.wav must prevent other-stem prog=0 Grand Piano from clattering over orchestra"
        );
        let pad = out
            .iter()
            .find(|t| !t.is_drum && t.program == 89)
            .expect("quiet high intro shimmer must be preserved as Atmospheric Pad (prog 89)");
        assert!(
            !pad.notes.is_empty(),
            "Atmospheric Pad must preserve the stitched intro shimmer notes"
        );
    }

    #[test]
    fn long_sustained_bass_drones_split_to_looped_contrabass() {
        use crate::audio::dynamics::{AudioDynamicsEnvelope, StemAudioProfile, StemDynamicsMap};
        let sr = 48_000u32;
        let wav: Vec<f32> = (0..(sr as usize * 12))
            .map(|i| (std::f32::consts::TAU * 49.0 * i as f32 / sr as f32).sin() * 0.35)
            .collect();
        let mut map = StemDynamicsMap::from_mix_only(AudioDynamicsEnvelope::from_samples(&wav, sr));
        map.stems.insert("bass".into(), StemAudioProfile::from_envelope(AudioDynamicsEnvelope::from_samples(&wav, sr)));

        let mut bass = make_test_track("Picked Bass", "bass", false, 0, 34, Some("bass"), Some("electric-bass-punch"));
        bass.notes = vec![
            TranscribedNote { pitch: 31, start_beat: 0.0, duration_beats: 8.0, velocity: 100, label: "G1".into() },
            TranscribedNote { pitch: 27, start_beat: 8.0, duration_beats: 4.0, velocity: 98, label: "D#1".into() },
            TranscribedNote { pitch: 31, start_beat: 12.0, duration_beats: 0.4, velocity: 105, label: "G1".into() },
            TranscribedNote { pitch: 31, start_beat: 13.0, duration_beats: 0.4, velocity: 105, label: "G1".into() },
        ];
        let out = enhance_ai_midi_tracks_with_stems(vec![bass], &map, 120.0, 0.0, None);
        let drone = out
            .iter()
            .find(|t| !t.is_drum && t.preset == "bass" && t.program == 43)
            .expect("long sustained bass drones (>= 2.5 beats) should split to looped Contrabass/Sub Drone");
        assert_eq!(drone.notes.len(), 2);
        let picked = out
            .iter()
            .find(|t| !t.is_drum && t.preset == "bass" && t.program == 34)
            .expect("rhythmic bass notes (< 2.5 beats) should stay on Picked Bass");
        assert_eq!(picked.notes.len(), 2);
    }

    #[test]
    fn brass_stitches_frame_chunks_before_short_blip_filter() {
        use crate::audio::dynamics::{AudioDynamicsEnvelope, StemAudioProfile, StemDynamicsMap};
        let sr = 48_000u32;
        let wav: Vec<f32> = (0..(sr as usize * 8))
            .map(|i| (std::f32::consts::TAU * 293.66 * i as f32 / sr as f32).sin() * 0.35)
            .collect();
        let mut map = StemDynamicsMap::from_mix_only(AudioDynamicsEnvelope::from_samples(&wav, sr));
        map.stems.insert("other".into(), StemAudioProfile::from_envelope(AudioDynamicsEnvelope::from_samples(&wav, sr)));

        let mut brass = make_test_track("Brass Section", "brass", false, 0, 61, Some("other"), Some("epic-brass"));
        brass.notes.clear();
        for step in 0..6 {
            brass.notes.push(TranscribedNote {
                pitch: 62,
                start_beat: 2.0 + step as f64 * 0.15,
                duration_beats: 0.15,
                velocity: 100,
                label: "D4".into(),
            });
        }
        let out = enhance_ai_midi_tracks_with_stems(vec![brass], &map, 120.0, 0.0, None);
        let b_out = out.iter().find(|t| t.preset == "brass").expect("stitched brass note must survive");
        assert_eq!(b_out.notes.len(), 1);
        assert_eq!(b_out.notes[0].pitch, 62);
        assert!(b_out.notes[0].duration_beats >= 0.85, "expected stitched brass >= 0.85 beats, got {}", b_out.notes[0].duration_beats);
    }

    #[test]
    fn merge_same_pitch_legato_merges_steady_fragments_and_preserves_transients() {
        use crate::audio::dynamics::{AudioDynamicsEnvelope, DynamicsBand};
        let sr = 48_000u32;
        let mut wav = vec![0.0f32; sr as usize * 3];
        for (i, s) in wav.iter_mut().enumerate() {
            let t = i as f32 / sr as f32;
            // 0.0..1.2s steady sustain (fragment at 0.56s should merge); 1.35..1.50s dip then sharp transient at 1.50s (must NOT merge)
            let amp = if t < 1.25 {
                0.35
            } else if t < 1.50 {
                0.04
            } else if t < 2.20 {
                0.70
            } else {
                0.0
            };
            *s = (std::f32::consts::TAU * 440.0 * t).sin() * amp;
        }
        let env = AudioDynamicsEnvelope::from_samples(&wav, sr);
        // At 120 BPM (2 beats/sec): 0.0s..0.50s (0..1.0b), 0.56s..1.44s (1.12..2.88b, 60ms gap, steady), 1.50s..2.00s (3.0..4.0b, 60ms gap, fresh transient!)
        let mut notes = vec![
            TranscribedNote { pitch: 69, start_beat: 0.0, duration_beats: 1.0, velocity: 80, label: "A4".into() },
            TranscribedNote { pitch: 69, start_beat: 1.12, duration_beats: 1.76, velocity: 90, label: "A4".into() },
            TranscribedNote { pitch: 69, start_beat: 3.00, duration_beats: 1.0, velocity: 105, label: "A4".into() },
        ];
        let merged = merge_same_pitch_legato_notes(&mut notes, &env, DynamicsBand::Mid, 2.0, 0.0, 80.0, 1.28, 0.08);
        assert_eq!(merged, 1, "expected steady fragment to merge while fresh transient stays separate");
        assert_eq!(notes.len(), 2);
        assert!((notes[0].duration_beats - 2.88).abs() < 0.02);
        assert!((notes[1].start_beat - 3.00).abs() < 0.01);
    }

    #[test]
    fn reinforce_drum_transients_aligns_drifted_hit_and_fills_missed_kick_and_crash() {
        use crate::audio::dynamics::AudioDynamicsEnvelope;
        let sr = 48_000u32;
        let mut drums = vec![0.0f32; sr as usize * 4];
        // Hit 1: Kick at t=0.50s (existing note drifted by +26 ms -> 0.526s, should align closer to 0.50s)
        let h1_0 = sr as usize / 2;
        let h1_1 = (sr as usize * 6) / 10;
        for (k, sample) in drums[h1_0..h1_1].iter_mut().enumerate() {
            let dt = k as f32 / sr as f32;
            *sample += (std::f32::consts::TAU * 70.0 * dt).sin() * 0.85 * (-dt * 30.0).exp();
        }
        // Hit 2: Missed strong Kick at t=1.50s
        let h2_0 = (sr as usize * 3) / 2;
        let h2_1 = (sr as usize * 16) / 10;
        for (k, sample) in drums[h2_0..h2_1].iter_mut().enumerate() {
            let dt = k as f32 / sr as f32;
            *sample += (std::f32::consts::TAU * 72.0 * dt).sin() * 0.90 * (-dt * 28.0).exp();
        }
        // Hit 3: Missed Crash Cymbal at t=2.50s (long high decay)
        let h3_0 = (sr as usize * 5) / 2;
        let h3_1 = (sr as usize * 29) / 10;
        for (k, sample) in drums[h3_0..h3_1].iter_mut().enumerate() {
            let dt = k as f32 / sr as f32;
            *sample += (std::f32::consts::TAU * 5400.0 * dt).sin() * 0.72 * (-dt * 3.5).exp();
        }
        let env = AudioDynamicsEnvelope::from_samples(&drums, sr);
        // At 120 BPM (2 beats/sec): 0.526s = 1.052 beats; anchor end at 3.0s = 6.0 beats
        let mut notes = vec![
            TranscribedNote { pitch: 36, start_beat: 1.052, duration_beats: 0.25, velocity: 100, label: "Kick".into() },
            TranscribedNote { pitch: 38, start_beat: 6.0, duration_beats: 0.25, velocity: 95, label: "Snare".into() },
        ];
        let (aligned, added) = reinforce_drum_transients_from_stem(&mut notes, &env, &env, 120.0, 0.0, false);
        assert!(aligned >= 1, "expected drifted kick to be micro-aligned");
        assert!(added >= 2, "expected missed kick (1.50s) and crash (2.50s) to be added, got {added}");
        assert!(notes.iter().any(|n| n.pitch == 36 && (n.start_beat - 3.0).abs() <= 0.10), "missing reinforced kick at 1.50s: {notes:?}");
        assert!(notes.iter().any(|n| n.pitch == 49 && (n.start_beat - 5.0).abs() <= 0.10), "missing reinforced crash at 2.50s: {notes:?}");
    }

    #[test]
    fn section_aware_spiccato_splitter_keeps_legato_section_in_sustain_and_ostinato_in_spiccato() {
        use crate::audio::dynamics::AudioDynamicsEnvelope;
        let sr = 48_000u32;
        let mut other = vec![0.0f32; sr as usize * 8];
        // 0..4s: smooth sustained legato chorus strings
        for (i, sample) in other[..(sr as usize * 4)].iter_mut().enumerate() {
            let t = i as f32 / sr as f32;
            let fade = (t / 0.15).min(1.0);
            *sample = (std::f32::consts::TAU * 440.0 * t).sin() * 0.42 * fade;
        }
        // 4..8s: sharp 16th-note spiccato ostinato (8 bursts/sec @ 120 BPM)
        for step in 0..32usize {
            let start = sr as usize * 4 + (step * sr as usize) / 8;
            let end = (start + sr as usize / 10).min(other.len());
            for (k, sample) in other[start..end].iter_mut().enumerate() {
                let dt = k as f32 / sr as f32;
                *sample += (std::f32::consts::TAU * 520.0 * dt).sin() * 0.55 * (-dt * 28.0).exp();
            }
        }
        let env = AudioDynamicsEnvelope::from_samples(&other, sr);
        // At 120 BPM (2 beats/sec): identical short 0.25-beat notes in 0.5..3.5s (beats 1..7) and 4.5..7.5s (beats 9..15)
        let mut notes = Vec::new();
        for step in 0..12usize {
            notes.push(TranscribedNote {
                pitch: 62 + (step % 3) as u8,
                start_beat: 1.0 + step as f64 * 0.5,
                duration_beats: 0.25,
                velocity: 90,
                label: "D4".into(),
            });
            notes.push(TranscribedNote {
                pitch: 62 + (step % 3) as u8,
                start_beat: 9.0 + step as f64 * 0.5,
                duration_beats: 0.25,
                velocity: 90,
                label: "D4".into(),
            });
        }
        let (spic, sus) = split_spiccato_and_sustain_strings_with_env(&notes, &env, 2.0, 0.0);
        let spic_in_legato = spic.iter().filter(|n| n.start_beat < 8.0).count();
        let sus_in_legato = sus.iter().filter(|n| n.start_beat < 8.0).count();
        let spic_in_ostinato = spic.iter().filter(|n| n.start_beat >= 8.0).count();
        assert_eq!(spic_in_legato, 0, "short notes inside smooth legato section must route to Sustain, got {spic_in_legato} in Spiccato");
        assert_eq!(sus_in_legato, 12, "all 12 legato-section notes should stay in Sustain");
        assert_eq!(spic_in_ostinato, 12, "all 12 ostinato-section notes should route to Spiccato");
    }

    #[test]
    fn fuse_hybrid_drums_with_env_prunes_unaligned_rock_hats_and_recovers_verified_snares() {
        use crate::audio::dynamics::AudioDynamicsEnvelope;
        let sr = 48_000u32;
        let mut drums = vec![0.0f32; sr as usize * 3];
        let mut rng: u32 = 0xDEAD_BEEF;
        let mut noise = || {
            rng ^= rng << 13;
            rng ^= rng >> 17;
            rng ^= rng << 5;
            ((rng as i32) as f32) / (i32::MAX as f32)
        };
        // Kick at 0.50s
        let k0 = sr as usize / 2;
        let k1 = (sr as usize * 6) / 10;
        for (k, s) in drums[k0..k1].iter_mut().enumerate() {
            let dt = k as f32 / sr as f32;
            *s += (std::f32::consts::TAU * 70.0 * dt).sin() * 0.85 * (-dt * 28.0).exp();
        }
        // Snares at 1.00s and 1.50s (mid-band body + crisp snap)
        for start_s in [1.00f64, 1.50] {
            let s0 = (start_s * sr as f64) as usize;
            let s1 = ((start_s + 0.12) * sr as f64) as usize;
            for (k, s) in drums[s0..s1].iter_mut().enumerate() {
                let dt = k as f32 / sr as f32;
                let body = (std::f32::consts::TAU * 420.0 * dt).sin() * 0.55;
                let snap = noise() * 0.45;
                *s += (body + snap) * (-dt * 24.0).exp();
            }
        }
        // Sustained crash cymbal wash from 1.90s..2.45s (phantom hat at 2.10s inside tail must be pruned)
        let c0 = (1.90 * sr as f64) as usize;
        let c1 = (2.45 * sr as f64) as usize;
        for (k, s) in drums[c0..c1].iter_mut().enumerate() {
            let dt = k as f32 / sr as f32;
            *s += (std::f32::consts::TAU * 5200.0 * dt).sin() * 0.65 * (-dt * 3.0).exp();
        }
        let env = AudioDynamicsEnvelope::from_samples(&drums, sr);

        // 120 BPM (2 beats/sec): ADTOF has Kick @ 1.0b (0.50s), Snare @ 3.0b (1.50s),
        // plus 40 filler kicks far away to trigger the rich-ADTOF branch (len >= 40).
        let mut adtof = vec![
            TranscribedNote { pitch: 36, start_beat: 1.0, duration_beats: 0.25, velocity: 110, label: "Kick".into() },
            TranscribedNote { pitch: 38, start_beat: 3.0, duration_beats: 0.25, velocity: 105, label: "Snare".into() },
        ];
        for i in 0..40 {
            adtof.push(TranscribedNote {
                pitch: 36,
                start_beat: 10.0 + i as f64 * 1.0,
                duration_beats: 0.25,
                velocity: 90,
                label: "Kick".into(),
            });
        }
        // Rust hybrid found the missed Snare (labeled Clap 39) at 1.02s (beat 2.04) — only 0.48s before
        // ADTOF's 1.50s snare (old 0.75s blackout blocked this!) — PLUS phantom hats in silence (0.75s)
        // and inside the crash cymbal wash tail (2.10s = beat 4.20).
        let rust_hybrid = vec![
            TranscribedNote { pitch: 39, start_beat: 2.04, duration_beats: 0.25, velocity: 98, label: "Clap".into() },
            TranscribedNote { pitch: 42, start_beat: 1.50, duration_beats: 0.25, velocity: 72, label: "Hat".into() },
            TranscribedNote { pitch: 42, start_beat: 4.20, duration_beats: 0.25, velocity: 75, label: "Hat".into() },
        ];

        let fused = fuse_hybrid_drums_with_env(&adtof, &rust_hybrid, &[], Some(&env), 120.0, 0.0, false);
        assert!(
            fused.iter().any(|n| n.pitch == 38 && (n.start_beat - 2.0).abs() <= 0.06),
            "verified missed snare at 1.00s must be recovered, aligned, and normalized to Snare (38): {fused:?}"
        );
        assert!(
            !fused.iter().any(|n| n.pitch == 42),
            "unaligned phantom rock hi-hats without drums.wav high-band transients must be pruned: {fused:?}"
        );
    }

    #[test]
    fn distorted_guitar_arrangement_routes_brass_lead_to_guitar_and_mutes_solo_brass_doubling() {
        use crate::audio::dynamics::{AudioDynamicsEnvelope, StemAudioProfile, StemDynamicsMap};
        let sr = 48_000u32;
        let samples: Vec<f32> = (0..sr as usize * 8)
            .map(|i| (std::f32::consts::TAU * 330.0 * (i as f32 / sr as f32)).sin() * 0.45)
            .collect();
        let env = AudioDynamicsEnvelope::from_samples(&samples, sr);
        let mut map = StemDynamicsMap::from_mix_only(env.clone());
        map.stems.insert("guitar".into(), StemAudioProfile::from_envelope(env.clone()));
        map.stems.insert("other".into(), StemAudioProfile::from_envelope(env));

        // 1. Distorted lead electric guitar playing solo melody at beats 0..8
        let mut lead_gtr = make_test_track(
            "Rock Electric Guitar",
            "guitar",
            false,
            0,
            30,
            Some("guitar"),
            Some("rock-lead-amp"),
        );
        lead_gtr.notes = vec![
            TranscribedNote { pitch: 67, start_beat: 0.0, duration_beats: 1.5, velocity: 105, label: "G4".into() },
            TranscribedNote { pitch: 70, start_beat: 2.0, duration_beats: 1.5, velocity: 108, label: "A#4".into() },
            TranscribedNote { pitch: 74, start_beat: 4.0, duration_beats: 2.0, velocity: 112, label: "D5".into() },
        ];

        // 2. High-register Trumpet (prog 56) misclassified on a lead melody line in `other` stem
        let mut fake_trumpet = make_test_track(
            "Trumpet",
            "brass",
            false,
            0,
            56,
            Some("other"),
            Some("epic-brass"),
        );
        fake_trumpet.notes = vec![
            TranscribedNote { pitch: 69, start_beat: 8.0, duration_beats: 1.0, velocity: 100, label: "A4".into() },
            TranscribedNote { pitch: 72, start_beat: 9.5, duration_beats: 1.0, velocity: 102, label: "C5".into() },
            TranscribedNote { pitch: 74, start_beat: 11.0, duration_beats: 1.5, velocity: 104, label: "D5".into() },
        ];

        // 3. Accidental Brass Section (prog 61) doubling the guitar solo during beats 0..6
        let mut doubling_brass = make_test_track(
            "Brass Section",
            "brass",
            false,
            0,
            61,
            Some("other"),
            Some("epic-brass"),
        );
        doubling_brass.notes = vec![
            TranscribedNote { pitch: 67, start_beat: 0.02, duration_beats: 1.0, velocity: 100, label: "G4".into() },
            TranscribedNote { pitch: 70, start_beat: 2.0, duration_beats: 1.0, velocity: 100, label: "A#4".into() },
            TranscribedNote { pitch: 62, start_beat: 4.0, duration_beats: 1.0, velocity: 100, label: "D4".into() },
        ];

        let out = enhance_ai_midi_tracks_with_stems(
            vec![lead_gtr, fake_trumpet, doubling_brass],
            &map,
            120.0,
            0.0,
            Some("G Minor"),
        );

        let gtr = out
            .iter()
            .find(|t| t.preset == "guitar" && t.program == 30)
            .expect("Lead Electric Guitar track (prog 30) must exist");
        assert!(
            gtr.notes.iter().any(|n| n.pitch == 69 && (n.start_beat - 8.0).abs() < 0.2),
            "high-register Trumpet lead line must route strictly into Lead Electric Guitar (prog 30)"
        );

        let surviving_brass_notes: usize = out
            .iter()
            .filter(|t| t.preset == "brass")
            .map(|t| t.notes.len())
            .sum();
        assert_eq!(
            surviving_brass_notes, 0,
            "accidental GM Brass/Trumpet doubling during distorted guitar solos must be eliminated, got {surviving_brass_notes} notes"
        );
    }

    #[test]
    fn intro_lowers_bowed_bass_drone_and_boosts_atmospheric_pad_with_hall_sends() {
        use crate::audio::dynamics::{AudioDynamicsEnvelope, StemAudioProfile, StemDynamicsMap};
        let sr = 48_000u32;
        let total = sr as usize * 60;
        let mut mix = vec![0.0f32; total];
        let mut bass_sig = vec![0.0f32; total];
        for i in 0..total {
            let t = i as f32 / sr as f32;
            // Quiet intro (0..40s) -> loud drop (40..60s)
            let amp = if t < 40.0 { 0.20 } else { 0.65 };
            let low = (std::f32::consts::TAU * 98.0 * t).sin();
            let mid = (std::f32::consts::TAU * 392.0 * t).sin();
            mix[i] = (low * 0.5 + mid * 0.5) * amp;
            bass_sig[i] = low * amp;
        }
        let env = AudioDynamicsEnvelope::from_samples(&mix, sr);
        let bass_env = AudioDynamicsEnvelope::from_samples(&bass_sig, sr);
        let mut map = StemDynamicsMap::from_mix_only(env.clone());
        map.stems.insert("bass".into(), StemAudioProfile::from_envelope(bass_env));
        map.stems.insert("other".into(), StemAudioProfile::from_envelope(env.clone()));
        map.stems.insert("drums".into(), StemAudioProfile::from_envelope(env));

        // Electric bass with long sustained intro/drop drones -> splits into Sub / Bowed Bass Drone (prog 43)
        let mut bass = make_test_track("Picked Bass", "bass", false, 0, 34, Some("bass"), Some("electric-bass-punch"));
        bass.notes = vec![
            TranscribedNote { pitch: 43, start_beat: 2.0, duration_beats: 8.0, velocity: 90, label: "G2".into() },
            TranscribedNote { pitch: 38, start_beat: 12.0, duration_beats: 8.0, velocity: 90, label: "D2".into() },
            TranscribedNote { pitch: 43, start_beat: 84.0, duration_beats: 4.0, velocity: 100, label: "G2".into() },
        ];

        // Atmospheric Pad (prog 89) playing in intro 0..40s
        let mut pad = make_test_track("Atmospheric Pad", "synth", false, 0, 89, Some("other"), Some("lush-synth-space"));
        pad.notes = vec![
            TranscribedNote { pitch: 67, start_beat: 2.0, duration_beats: 8.0, velocity: 70, label: "G4".into() },
            TranscribedNote { pitch: 70, start_beat: 12.0, duration_beats: 8.0, velocity: 70, label: "A#4".into() },
        ];

        // Sustain Strings + Rock Drums
        let mut strings = make_test_track("String Ensemble", "strings", false, 0, 48, Some("other"), Some("cinematic-strings"));
        strings.notes = vec![
            TranscribedNote { pitch: 67, start_beat: 80.0, duration_beats: 4.0, velocity: 90, label: "G4".into() },
        ];
        let mut drums = make_test_track("Drum Kit", "drums", true, 128, 0, Some("drums"), Some("cinematic-drums"));
        drums.notes = (0..10)
            .map(|i| TranscribedNote {
                pitch: 36,
                start_beat: 82.0 + i as f64,
                duration_beats: 0.25,
                velocity: 105,
                label: "Kick".into(),
            })
            .collect();

        let out = enhance_ai_midi_tracks_with_stems(
            vec![bass, pad, strings, drums],
            &map,
            120.0,
            0.0,
            Some("G Minor"),
        );

        let drone = out
            .iter()
            .find(|t| t.preset == "bass" && t.program == 43)
            .expect("Bowed Bass Drone track should exist");
        let pad_out = out
            .iter()
            .find(|t| t.preset == "synth" && t.program == 89)
            .expect("Atmospheric Pad track should exist");
        let str_out = out
            .iter()
            .find(|t| t.preset == "strings")
            .expect("Strings track should exist");
        let drm_out = out
            .iter()
            .find(|t| t.is_drum)
            .expect("Drums track should exist");

        assert!(
            drone.default_volume <= 78,
            "intro Bowed Bass Drone volume should be lowered <= 78, got {}",
            drone.default_volume
        );
        assert!(
            pad_out.default_volume >= 86,
            "Atmospheric Pad volume should be boosted >= 86, got {}",
            pad_out.default_volume
        );
        assert!(
            pad_out.notes[0].velocity > drone.notes[0].velocity,
            "intro Atmospheric Pad vel ({}) should sit above lowered Bowed Bass Drone vel ({})",
            pad_out.notes[0].velocity,
            drone.notes[0].velocity
        );
        assert!(
            (25..=35).contains(&str_out.default_hall_send),
            "Strings must send 25-35% to Shared Concert Hall, got {}",
            str_out.default_hall_send
        );
        assert!(
            (25..=35).contains(&pad_out.default_hall_send),
            "Pads must send 25-35% to Shared Concert Hall, got {}",
            pad_out.default_hall_send
        );
        assert!(
            (25..=35).contains(&drm_out.default_hall_send),
            "Orchestral/Rock Drums must send 25-35% to Shared Concert Hall, got {}",
            drm_out.default_hall_send
        );
        assert_eq!(
            drone.default_hall_send, 0,
            "Bass drone must stay dry (0% hall send) to avoid sub mud"
        );
    }

    #[test]
    fn distorted_guitar_remaps_all_gm_brass_56_to_63_overlapping_solo_energy() {
        use crate::audio::dynamics::{AudioDynamicsEnvelope, StemAudioProfile, StemDynamicsMap};
        let sr = 48_000u32;
        let samples = vec![0.40f32; sr as usize * 12];
        let env = AudioDynamicsEnvelope::from_samples(&samples, sr);
        let mut map = StemDynamicsMap::from_mix_only(env.clone());
        map.stems.insert("guitar".into(), StemAudioProfile::from_envelope(env.clone()));
        map.stems.insert("other".into(), StemAudioProfile::from_envelope(env));

        // Active distorted lead guitar during 0..10s (0..20 beats at 120 BPM)
        let mut lead_gtr = make_test_track(
            "Rock Electric Guitar",
            "guitar",
            false,
            0,
            30,
            Some("guitar"),
            Some("rock-lead-amp"),
        );
        lead_gtr.notes = (0..10)
            .map(|i| TranscribedNote {
                pitch: 67 + (i % 5) as u8,
                start_beat: i as f64 * 2.0,
                duration_beats: 1.5,
                velocity: 100,
                label: "G4".into(),
            })
            .collect();

        // French Horn (prog 60) single-voice melody leaking on other.wav during guitar solo
        let mut horn_lead = make_test_track(
            "French Horn",
            "brass",
            false,
            0,
            60,
            Some("other"),
            Some("epic-brass"),
        );
        horn_lead.notes = (0..8)
            .map(|i| TranscribedNote {
                pitch: 62 + (i % 4) as u8,
                start_beat: 0.5 + i as f64 * 2.0,
                duration_beats: 1.0,
                velocity: 92,
                label: "D4".into(),
            })
            .collect();

        // Brass Section (prog 61) chordal harmony leaking on other.wav during guitar solo
        let mut brass_chords = make_test_track(
            "Brass Section",
            "brass",
            false,
            0,
            61,
            Some("other"),
            Some("epic-brass"),
        );
        brass_chords.notes = vec![
            TranscribedNote { pitch: 55, start_beat: 2.0, duration_beats: 2.0, velocity: 88, label: "G3".into() },
            TranscribedNote { pitch: 62, start_beat: 2.0, duration_beats: 2.0, velocity: 88, label: "D4".into() },
            TranscribedNote { pitch: 55, start_beat: 6.0, duration_beats: 2.0, velocity: 88, label: "G3".into() },
            TranscribedNote { pitch: 62, start_beat: 6.0, duration_beats: 2.0, velocity: 88, label: "D4".into() },
            TranscribedNote { pitch: 55, start_beat: 10.0, duration_beats: 2.0, velocity: 88, label: "G3".into() },
            TranscribedNote { pitch: 62, start_beat: 10.0, duration_beats: 2.0, velocity: 88, label: "D4".into() },
        ];

        let out = enhance_ai_midi_tracks_with_stems(
            vec![lead_gtr, horn_lead, brass_chords],
            &map,
            120.0,
            0.0,
            Some("G Minor"),
        );

        let surviving_brass: usize = out
            .iter()
            .filter(|t| t.preset == "brass")
            .map(|t| t.notes.len())
            .sum();
        assert_eq!(
            surviving_brass, 0,
            "GM Brass 56..=63 overlapping distorted guitar solo energy must be remapped/suppressed, got {surviving_brass}"
        );

        let rock_gtr = out
            .iter()
            .find(|t| t.preset == "guitar" && t.program == 30)
            .expect("Rock Electric Guitar track must exist");
        assert!(
            rock_gtr.notes.len() >= 14,
            "melodic French Horn solo phrases should merge into Rock Electric Guitar, got {} notes",
            rock_gtr.notes.len()
        );
        assert!(
            rock_gtr.default_volume >= 68,
            "Rock Electric Guitar volume floor must be >= 68, got {}",
            rock_gtr.default_volume
        );

        let strings_notes: usize = out
            .iter()
            .filter(|t| t.preset == "strings")
            .map(|t| t.notes.len())
            .sum();
        assert!(
            strings_notes >= 4,
            "chordal Brass Section bleed during guitar solo should remap to Sustain Strings, got {strings_notes}"
        );
    }

    #[test]
    fn non_rock_orchestral_arrangement_preserves_legitimate_brass_section() {
        use crate::audio::dynamics::{AudioDynamicsEnvelope, StemAudioProfile, StemDynamicsMap};
        let sr = 48_000u32;
        let samples = vec![0.40f32; sr as usize * 8];
        let env = AudioDynamicsEnvelope::from_samples(&samples, sr);
        let mut map = StemDynamicsMap::from_mix_only(env.clone());
        map.stems.insert("other".into(), StemAudioProfile::from_envelope(env));

        let mut strings = make_test_track(
            "String Ensemble",
            "strings",
            false,
            0,
            48,
            Some("other"),
            Some("cinematic-strings"),
        );
        strings.notes = vec![
            TranscribedNote { pitch: 67, start_beat: 0.0, duration_beats: 4.0, velocity: 90, label: "G4".into() },
        ];

        let mut brass = make_test_track(
            "Brass Section",
            "brass",
            false,
            0,
            61,
            Some("other"),
            Some("epic-brass"),
        );
        brass.notes = (0..8)
            .map(|i| TranscribedNote {
                pitch: 55 + (i % 3) as u8 * 4,
                start_beat: i as f64 * 1.5,
                duration_beats: 1.0,
                velocity: 96,
                label: "G3".into(),
            })
            .collect();

        let out = enhance_ai_midi_tracks_with_stems(
            vec![strings, brass],
            &map,
            120.0,
            0.0,
            Some("G Minor"),
        );
        let brass_notes: usize = out
            .iter()
            .filter(|t| t.preset == "brass")
            .map(|t| t.notes.len())
            .sum();
        assert!(
            brass_notes >= 6,
            "non-rock orchestral arrangement must preserve legitimate Brass Section, got {brass_notes}"
        );
    }

    #[test]
    fn hybrid_rock_orchestral_preserves_zero_overlap_brass_and_keeps_chordal_brass_out_of_lead_guitar() {
        use crate::audio::dynamics::{AudioDynamicsEnvelope, StemAudioProfile, StemDynamicsMap};
        let sr = 48_000u32;
        let total_secs = 20usize; // 40 beats @ 120 BPM
        let mut gtr_wav = vec![0.0f32; sr as usize * total_secs];
        let mut other_wav = vec![0.35f32; sr as usize * total_secs];
        // Guitar is ONLY active in 0..8s (beats 0..16), silent in 10..20s (beats 20..40)
        for (i, s) in gtr_wav.iter_mut().enumerate().take(sr as usize * 8) {
            *s = (std::f32::consts::TAU * 330.0 * (i as f32 / sr as f32)).sin() * 0.45;
        }
        for (i, s) in other_wav.iter_mut().enumerate() {
            *s = (std::f32::consts::TAU * 440.0 * (i as f32 / sr as f32)).sin() * 0.35;
        }
        let mix_wav: Vec<f32> = gtr_wav
            .iter()
            .zip(other_wav.iter())
            .map(|(a, b)| a + b)
            .collect();
        let mut map = StemDynamicsMap::from_mix_only(AudioDynamicsEnvelope::from_samples(&mix_wav, sr));
        map.stems.insert("guitar".into(), StemAudioProfile::from_envelope(AudioDynamicsEnvelope::from_samples(&gtr_wav, sr)));
        map.stems.insert("other".into(), StemAudioProfile::from_envelope(AudioDynamicsEnvelope::from_samples(&other_wav, sr)));

        // Distorted lead guitar active during beats 0..14
        let mut lead_gtr = make_test_track(
            "Rock Electric Guitar",
            "guitar",
            false,
            0,
            30,
            Some("guitar"),
            Some("rock-lead-amp"),
        );
        lead_gtr.notes = (0..7)
            .map(|i| TranscribedNote {
                pitch: 67,
                start_beat: i as f64 * 2.0,
                duration_beats: 1.5,
                velocity: 100,
                label: "G4".into(),
            })
            .collect();

        // Legitimate Trumpet fanfare during beats 24..38 (0% guitar stem overlap!)
        let mut legit_trumpet = make_test_track(
            "Trumpet",
            "brass",
            false,
            0,
            56,
            Some("other"),
            Some("epic-brass"),
        );
        legit_trumpet.notes = (0..8)
            .map(|i| TranscribedNote {
                pitch: 67 + (i % 3) as u8,
                start_beat: 24.0 + i as f64 * 1.5,
                duration_beats: 1.0,
                velocity: 95,
                label: "G4".into(),
            })
            .collect();

        // Mixed Brass Section: 2 chord hits during guitar solo (beats 4, 8 -> 25% guitar overlap)
        // + 6 notes during non-guitar orchestral bridge (beats 24..34 -> keeps track as brass after Step 1a)
        let mut mixed_brass = make_test_track(
            "Brass Section",
            "brass",
            false,
            0,
            61,
            Some("other"),
            Some("epic-brass"),
        );
        mixed_brass.notes = vec![
            // Simultaneous 3-note chord at beat 4.0 during guitar solo (should NOT dump into lead guitar)
            TranscribedNote { pitch: 58, start_beat: 4.0, duration_beats: 1.5, velocity: 90, label: "A#3".into() },
            TranscribedNote { pitch: 62, start_beat: 4.0, duration_beats: 1.5, velocity: 90, label: "D4".into() },
            TranscribedNote { pitch: 65, start_beat: 4.0, duration_beats: 1.5, velocity: 90, label: "F4".into() },
            // Legitimate orchestral brass notes outside guitar solo (beats 24..34)
            TranscribedNote { pitch: 55, start_beat: 24.0, duration_beats: 1.5, velocity: 95, label: "G3".into() },
            TranscribedNote { pitch: 58, start_beat: 26.0, duration_beats: 1.5, velocity: 95, label: "A#3".into() },
            TranscribedNote { pitch: 62, start_beat: 28.0, duration_beats: 1.5, velocity: 95, label: "D4".into() },
            TranscribedNote { pitch: 55, start_beat: 30.0, duration_beats: 1.5, velocity: 95, label: "G3".into() },
            TranscribedNote { pitch: 58, start_beat: 32.0, duration_beats: 1.5, velocity: 95, label: "A#3".into() },
            TranscribedNote { pitch: 62, start_beat: 34.0, duration_beats: 1.5, velocity: 95, label: "D4".into() },
        ];

        let out = enhance_ai_midi_tracks_with_stems(
            vec![lead_gtr, legit_trumpet, mixed_brass],
            &map,
            120.0,
            0.0,
            Some("G Minor"),
        );

        let surviving_trumpet = out
            .iter()
            .filter(|t| t.preset == "brass" && t.program == 56)
            .map(|t| t.notes.len())
            .sum::<usize>();
        assert!(
            surviving_trumpet >= 6,
            "legitimate Trumpet with 0% guitar overlap must NOT be remapped away from Brass, got {surviving_trumpet}"
        );

        let rock_gtr = out
            .iter()
            .find(|t| t.preset == "guitar" && t.program == 30)
            .expect("Rock Electric Guitar must exist");
        let chord_at_beat_4 = rock_gtr
            .notes
            .iter()
            .filter(|n| (n.start_beat - 4.0).abs() < 0.05)
            .count();
        assert!(
            chord_at_beat_4 <= 1,
            "Step 2c must NOT dump simultaneous brass chords into Rock Electric Guitar at beat 4.0, got {chord_at_beat_4} simultaneous notes"
        );
    }
}
