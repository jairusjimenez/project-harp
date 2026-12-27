# Smart Hybrid Mode Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Upgrade Project Harp's Hybrid Mode into **Smart Hybrid Mode**—automatically activating editable MIDI for high-confidence stems (`>= 82%`, configurable in Settings) while keeping synced Demucs audio stems for vocals and complex stems, with a lossless one-click `Audio Stem` ↔ `MIDI • XX%` toggle on every imported track header.

**Architecture:** A new pure-Rust module (`src-tauri/src/audio/stem_scorer.rs`) renders a fast `22_050 Hz` mono offline preview of each candidate stem MIDI track and scores it against its Demucs `.wav` stem using active-frame pitch-class chroma cosine similarity, smoothed multi-band onset correlation, RMS dynamics correlation, and a note-fragmentation penalty. `stems.rs` runs this confidence gate per stem during `StemMode::Hybrid` import (skipping vocals), returning each stem's audio clip, optional `ParsedMidiTrack`, confidence score, and default mode on `ImportedStemClip`. On the frontend and in `project.rs`, each imported Smart Hybrid stem lives as a single dual-representation `Track` storing both its synced `audioClips` and editable `notes`/`controlEvents` plus a `hybridInactiveSnapshot` so clicking the track header badge switches cleanly between Audio and MIDI without losing edits, alignment, or FX separation.

**Tech Stack:** Rust (`rustysynth`, `hound`, `stratum-dsp`, `serde`, Tauri v2), React 19, TypeScript, Zustand, Tailwind CSS v4, Python (`scripts/score_likeness.py` for end-to-end verification only).

**Spec:** User requirements in this conversation (2026-12-27): Per-Stem Confidence Gate (Vocals always Audio; Bass/Drums/Piano/Guitar/Other transcribed, preview-rendered, and scored with chroma + onset + fragmentation against Demucs `.wav`; default `>= 82%` threshold configurable in Settings), One-Click `Audio Stem` ↔ `MIDI • XX%` Track Toggle preserving edits and alignment, Smart Hybrid vs Full MIDI 2-card selector, and `>= 90%` likeness verification on `test-track.mp3` with Bass active as MIDI.

## Global Constraints

- **100% Pure-Rust Audio Engine & Real-Time Safety:** All scoring and preview rendering in `src-tauri` must remain 100% pure Rust (no C/C++ FFI, no Python runtime required for scoring), with zero heap allocations, mutex locks, or `NaN`/denormals in real-time `cpal` callbacks.
- **Full MIDI Purity Preserved:** `Full MIDI` mode remains 100% pure editable MIDI tracks with zero hidden audio stems.
- **Vocals Gate Rule:** Vocals are ALWAYS kept as a synced Audio Stem by default (`default_to_midi = false`, `midi_match_score = None`).
- **Threshold Rule:** Default confidence threshold is `82%` (configurable in Settings, clamped `50%..=99%`); stems scoring `>= threshold` activate MIDI by default, stems `< threshold` keep Audio Stem active by default.
- **Tool Readiness & UI Honesty:** Never show a positive ready state when a probe returns `false`; show explicit badges/states accurately.
- **Commit Convention & Gates:** Format every git commit as `v1.4.0 - (<brief explanation>)`; keep `cargo clippy --manifest-path src-tauri/Cargo.toml --offline --all-targets -- -D warnings`, `cargo test --manifest-path src-tauri/Cargo.toml --offline`, and `pnpm build` green.

## Review Focus

1. **Double-FX / Volume Blowup on Toggle:** Switching a track from MIDI (e.g. `rock-lead-amp` overdrive or `electric-bass-punch` + hall send) to its Demucs Audio Stem must swap in clean audio FX (`DEFAULT_FX`, `volume: 85`, `hallSend: 0`) via `hybridInactiveSnapshot`, and switching back to MIDI must restore the user's MIDI FX/volume/hallSend verbatim (pinned in Task 3).
2. **Silent / Near-Empty Stem False Positives:** A Demucs stem with near-zero energy (`RMS < -45 dBFS` or `< 3%` active frames, e.g. absent piano) must return `overall_score = 0.0` and default to `"audio"`, never promoting empty or hallucinated MIDI (pinned in Task 1).
3. **Project Save/Load & Dual-Playback Prevention:** Saving and reloading a Smart Hybrid `ProjectTrack` must round-trip `hybrid_source_mode`, `hybrid_match_score`, `hybrid_inactive_snapshot`, `audio_clips`, and `notes`, and playback/mixdown must emit ONLY `notes` when `"midi"` or ONLY `audioClips` when `"audio"`—never both at once (pinned in Task 3).
4. **Clicking `Audio Stem` Badge on Untranscribed Stems (Vocals / Legacy Imports):** Clicking the badge on a stem with `notes.length === 0` must run single-stem extraction in-place into that same track (guarded against double-clicks), switch `hybridSourceMode` to `"midi"`, and keep `audioClips` intact so the user can toggle back anytime (pinned in Task 3 & Task 4).
5. **Threshold Boundary & Corrupt Settings Storage:** `score >= threshold` (inclusive, e.g. `82.0 >= 82.0`) activates MIDI while `81.99 < 82.0` stays Audio; malformed or out-of-range `localStorage` threshold values safely clamp or fall back to `82` (pinned in Task 1, Task 2 & Task 3).

---

### Task 1: Pure-Rust Per-Stem MIDI Preview Renderer & Confidence Scorer

**Files:**
- Create: `src-tauri/src/audio/stem_scorer.rs`
- Modify: `src-tauri/src/audio/mod.rs` (add `pub mod stem_scorer;`)
- Test: inline `#[cfg(test)] mod tests` in `src-tauri/src/audio/stem_scorer.rs`

**Interfaces:**
- Consumes: `crate::audio::fx::TrackFxChain`, `crate::audio::sequencer::{ScheduledControlEvent, ScheduledNote, TimelineSequencer}`, `crate::audio::sfz::SfzRegistry`, `crate::audio::soundfont::{SoundFontBank, SynthBackend}`, `crate::midi_import::ParsedMidiTrack`.
- Produces:
  - `pub const DEFAULT_SMART_HYBRID_THRESHOLD: f32 = 82.0;`
  - `pub const PREVIEW_SAMPLE_RATE: u32 = 22_050;`
  - `pub struct StemConfidenceScore { pub chroma_score: f32, pub onset_score: f32, pub dynamics_score: f32, pub fragmentation_penalty: f32, pub overall_score: f32, pub active_frame_ratio: f32 }`
  - `impl StemConfidenceScore { pub fn should_use_midi(&self, stem_kind: &str, threshold: f32) -> bool }`
  - `pub fn render_stem_midi_preview_mono(track: &ParsedMidiTrack, bpm: f32, duration_secs: f64, sample_rate: u32, soundfont: Option<Arc<SoundFont>>, sfz_registry: Option<Arc<SfzRegistry>>) -> Vec<f32>`
  - `pub fn score_stem_midi_against_wav(stem_kind: &str, ref_samples: &[f32], ref_sr: u32, first_downbeat_sec: f64, midi_preview: &[f32], preview_sr: u32, track: &ParsedMidiTrack, bpm: f32) -> StemConfidenceScore`

- [ ] **Step 1: Write failing unit tests in `src-tauri/src/audio/stem_scorer.rs`**

Create `src-tauri/src/audio/stem_scorer.rs` with stub structs/functions returning zeroes and unit tests covering:
- `identical_harmonic_signal_scores_above_threshold`: synthesized G-minor bassline (G2-Bb2-C3-D3) scored against itself with matching `ParsedMidiTrack` -> `chroma_score >= 95.0`, `onset_score >= 90.0`, `overall_score >= 90.0`, `should_use_midi("bass", 82.0) == true`.
- `wrong_pitch_melodic_signal_scores_below_threshold`: G-minor ref vs F#-major (semitone-shifted) preview -> `chroma_score < 40.0`, `overall_score < 70.0`, `should_use_midi("bass", 82.0) == false`.
- `fragmented_notes_receive_penalty`: same audio paired with a `ParsedMidiTrack` shredded into 30 ms micro-notes at 16 notes/sec -> `fragmentation_penalty >= 10.0` and `overall_score` lower than clean legato track by at least `10.0`.
- `drum_onset_alignment_vs_misaligned`: percussive impulse train scored against aligned drum hits (`overall_score >= 85.0`) vs half-beat shifted drum hits (`overall_score < 60.0`).
- `silent_stem_returns_zero_and_stays_audio` (Review Focus #2): near-silent reference buffer (`amplitude = 1e-4`, `-80 dBFS`) returns `overall_score == 0.0` and `should_use_midi("piano", 82.0) == false`.
- `vocals_and_threshold_boundary` (Review Focus #5): `should_use_midi("vocals", 82.0)` is always `false` even when `overall_score == 100.0`; `overall_score == 82.0` -> `should_use_midi("bass", 82.0) == true`; `overall_score == 81.99` -> `should_use_midi("bass", 82.0) == false`.

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test --manifest-path src-tauri/Cargo.toml --offline stem_scorer`
Expected: FAIL on assertions from the stub implementation.

- [ ] **Step 3: Implement `render_stem_midi_preview_mono` and `score_stem_midi_against_wav` in `src-tauri/src/audio/stem_scorer.rs`**

Key algorithm details (pure Rust, no external DSP crates):
1. `render_stem_midi_preview_mono`:
   - Instantiate `SynthBackend` from `soundfont` (fallback synth if `None`), attach `sfz_registry.get_cached(id)` on bus `0` when `track.sfz_instrument_id` is set, configure `TrackFxChain` from `track.suggested_fx_params`, load `track.notes` + `track.control_events` on channel `0` into `TimelineSequencer`.
   - Render in `64`-frame chunks for `duration_secs` at `sample_rate` (`22_050 Hz`), summing stereo `(l + r) * 0.5` into `Vec<f32>`.
2. Reference preprocessing:
   - Slice `ref_samples` starting at `(first_downbeat_sec.max(0.0) * ref_sr as f64).round() as usize` so frame `0` aligns with beat `0` of `midi_preview`.
   - Linearly resample `ref_samples` and `midi_preview` (if `!= 22_050 Hz`) to `PREVIEW_SAMPLE_RATE` (`22_050 Hz`) and truncate both to `min(ref.len(), midi.len())`.
   - Silence gate: compute RMS of `ref_mono`; if `rms < 0.0056` (`-45 dBFS`) or `ref_mono.len() < 4096`, return `StemConfidenceScore::zero()`.
3. Active-frame pitch-class chromagram (`chroma_score`):
   - Hop `512` samples (`~23.2 ms`), Hann window `2048` samples (`~92.9 ms`).
   - Goertzel resonator bank across MIDI `28..=67` (for `"bass"`) or `36..=92` (for `"piano"`, `"guitar"`, `"other"`), folding energy into 12 semitone bins and L2-normalizing each frame.
   - Mask to active reference frames whose RMS exceeds `peak_rms * 0.03` (`~-30 dB` below stem peak); if active frame ratio `< 0.03`, return `StemConfidenceScore::zero()`.
   - Search lag `-2..=2` frames (`±46 ms`) and take max mean cosine similarity across active frames, scaled `0.0..=100.0`.
4. Multi-band onset correlation (`onset_score`) & RMS contour (`dynamics_score`):
   - Split signal into 3 bands via 1-pole filters (`< 180 Hz`, `180..2000 Hz`, `> 2000 Hz`); at hop `512`, compute log-compressed half-wave rectified spectral flux per band, sum across bands, and smooth with `[0.25, 0.5, 0.25]`.
   - Search lag `-3..=3` frames (`±70 ms`) for maximum Pearson correlation (clamped `0.0..=1.0`, scaled `0.0..=100.0`).
   - Compute RMS contour correlation across `0.25 s` windows (clamped `0.0..=1.0`, scaled `0.0..=100.0`).
5. Fragmentation penalty (`fragmentation_penalty`, `0.0..=25.0`):
   - For melodic stems: compute `short_ratio` (notes with duration `< 90 ms`), `retrigger_ratio` (consecutive same-pitch notes with gap `< 120 ms`), and `excess_density` (`max(0, midi_notes_per_active_sec - ref_onsets_per_active_sec * 1.6)`). Combine smoothly: `((short_ratio - 0.18).max(0.0) * 28.0 + (retrigger_ratio - 0.12).max(0.0) * 24.0 + excess_density * 2.5).clamp(0.0, 25.0)`.
   - For drums: compute `excess_density` only when `midi_hits_per_active_sec > ref_onsets_per_active_sec * 2.0`, capped at `15.0`.
6. Final `overall_score`:
   - `"vocals"` -> `0.0`
   - `"drums"` -> `(0.70 * onset_score + 0.30 * dynamics_score - fragmentation_penalty).clamp(0.0, 100.0)`
   - Melodic (`"bass"`, `"piano"`, `"guitar"`, `"other"`) -> `(0.55 * chroma_score + 0.30 * onset_score + 0.15 * dynamics_score - fragmentation_penalty).clamp(0.0, 100.0)`

- [ ] **Step 4: Run tests and verify they pass**

Run: `cargo test --manifest-path src-tauri/Cargo.toml --offline stem_scorer`
Expected: All 6 tests PASS.

- [ ] **Step 5: Commit**

```bash
git add src-tauri/src/audio/stem_scorer.rs src-tauri/src/audio/mod.rs
git commit -m "v1.4.0 - add pure-Rust per-stem MIDI preview renderer and confidence scorer"
```

---

### Task 2: Per-Stem Confidence Gate in Smart Hybrid Backend Pipeline

**Files:**
- Modify: `src-tauri/src/stems.rs` (`SongImportRequest`, `ImportedStemClip`, `import_song_stems`, plus new helpers `select_primary_stem_midi_track` and `evaluate_smart_hybrid_stem`)
- Test: inline `#[cfg(test)] mod tests` in `src-tauri/src/stems.rs`

**Interfaces:**
- Consumes: `crate::audio::stem_scorer::{DEFAULT_SMART_HYBRID_THRESHOLD, PREVIEW_SAMPLE_RATE, render_stem_midi_preview_mono, score_stem_midi_against_wav, StemConfidenceScore}`, `AudioEngine::active_soundfont_rom`, `AudioEngine::sfz_registry`.
- Produces:
  - `SongImportRequest.smart_hybrid_threshold: f32` (serde `camelCase`, default `82.0`)
  - `ImportedStemClip.midi_match_score: Option<f32>` (serde `camelCase`, `skip_serializing_if = "Option::is_none"`)
  - `ImportedStemClip.default_to_midi: bool` (serde `camelCase`, `#[serde(default)]`)
  - `ImportedStemClip.midi_track: Option<ParsedMidiTrack>` (serde `camelCase`, `skip_serializing_if = "Option::is_none"`)
  - `pub fn clamp_smart_hybrid_threshold(raw: f32) -> f32` (clamps non-finite -> `82.0`, otherwise `50.0..=99.0`)
  - `pub fn select_primary_stem_midi_track(stem_kind: &str, tracks: Vec<ParsedMidiTrack>) -> Option<ParsedMidiTrack>`

- [ ] **Step 1: Write failing unit tests in `src-tauri/src/stems.rs`**

Add unit tests covering:
- `song_import_request_defaults_smart_hybrid_threshold_to_82`: deserializing JSON without `smartHybridThreshold` yields `82.0`.
- `clamp_smart_hybrid_threshold_bounds`: `NaN -> 82.0`, `10.0 -> 50.0`, `82.0 -> 82.0`, `105.0 -> 99.0`.
- `select_primary_stem_midi_track_picks_dominant_non_empty_track`: empty vec -> `None`; vocals -> `None`; multiple tracks on `"other"` -> returns the track with highest note count while preserving its instrument/FX/control events.
- `smart_hybrid_gate_always_keeps_vocals_as_audio`: evaluating `"vocals"` returns `midi_match_score == None`, `default_to_midi == false`, `midi_track == None`.

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test --manifest-path src-tauri/Cargo.toml --offline smart_hybrid`
Expected: FAIL with missing fields/functions.

- [ ] **Step 3: Implement Smart Hybrid fields and per-stem gate in `src-tauri/src/stems.rs`**

1. Add `default_smart_hybrid_threshold() -> f32 { DEFAULT_SMART_HYBRID_THRESHOLD }` and `pub smart_hybrid_threshold: f32` on `SongImportRequest`.
2. Add `midi_match_score`, `default_to_midi`, and `midi_track` on `ImportedStemClip`.
3. Implement `clamp_smart_hybrid_threshold` and `select_primary_stem_midi_track`.
4. Add desktop async helper `transcribe_and_score_smart_hybrid_stem(...)` called inside `import_song_stems` when `request.stem_mode == StemMode::Hybrid`:
   - If `stem_kind == "vocals"`: immediately return `(None, false, None)`.
   - For `"drums"` and `"bass"`: run `extract_pure_rust_stem_tracks` (plus optional ADTOF for drums if `drum_and_bass_boost` and `has_adtof_marker`).
   - For `"piano"`, `"guitar"`, `"other"`: if YourMT3+ is installed (`has_yourmt3_marker`), transcribe the single stem WAV via existing `invoke_yourmt3_stem`; otherwise fall back to pure-Rust `transcribe_melodic_stem` wrapped in a `ParsedMidiTrack` (with `first_downbeat_sec` shift applied).
   - Run `enhance_ai_midi_tracks_with_stems` (single-stem dynamics envelope) + `apply_installed_sfz_routing` + `cap_single_stem_extracted_volumes`, then call `select_primary_stem_midi_track`.
   - Render `render_stem_midi_preview_mono` at `PREVIEW_SAMPLE_RATE` (`22_050 Hz`) using `engine.active_soundfont_rom()` + `Some(engine.sfz_registry())`, call `score_stem_midi_against_wav(...)`, and compute `default_to_midi = score.should_use_midi(stem_kind, threshold)`.
   - Emit progress updates (`"Evaluating MIDI confidence for <Stem>..."`) across the `82%..98%` progress band, and include summary counts (e.g. `"2 MIDI, 4 Audio Stems"`) in the final `"done"` message.

- [ ] **Step 4: Run tests and clippy to verify they pass**

Run: `cargo test --manifest-path src-tauri/Cargo.toml --offline smart_hybrid`
Expected: All Smart Hybrid tests PASS.

- [ ] **Step 5: Commit**

```bash
git add src-tauri/src/stems.rs
git commit -m "v1.4.0 - add per-stem MIDI confidence gate to Smart Hybrid import"
```

---

### Task 3: Dual-Mode Track State, Project Persistence & Configurable Threshold Store

**Files:**
- Modify: `src-tauri/src/project.rs` (`ProjectTrack`, new `ProjectHybridStemSnapshot`)
- Modify: `src/types/daw.ts` (`HybridSourceMode`, `HybridStemSnapshot`, `Track`, `SongImportRequest`, `ImportedStemClip`)
- Modify: `src/store/useDawStore.ts` (`smartHybridThreshold`, `setSmartHybridThreshold`, `importSongStems`, `toggleHybridTrackMode`, `buildScheduledNotes`, `buildScheduledControls`, `buildScheduledAudioClips`, `buildMixdownRequest`)
- Test: inline `#[cfg(test)] mod tests` in `src-tauri/src/project.rs` + TypeScript typecheck via `pnpm build`

**Interfaces:**
- Consumes: Task 2's `ImportedStemClip.{midiMatchScore, defaultToMidi, midiTrack}` and `SongImportRequest.smartHybridThreshold`.
- Produces:
  - `src/types/daw.ts`:
    - `export type HybridSourceMode = "audio" | "midi";`
    - `export interface HybridStemSnapshot { volume: number; pan: number; hallSend: number; fx: FxParams; }`
    - `Track.{ hybridSourceMode?: HybridSourceMode | null; hybridMatchScore?: number | null; hybridInactiveSnapshot?: HybridStemSnapshot | null; }`
  - `src/store/useDawStore.ts`:
    - `smartHybridThreshold: number` (default `82`, persisted in `localStorage` key `"project-harp:smart-hybrid-threshold"`, clamped `50..99`)
    - `setSmartHybridThreshold: (threshold: number) => void`
    - `toggleHybridTrackMode: (trackId: string) => Promise<void>`
    - `isTrackAudioActive(track: Track): boolean` and `isTrackMidiActive(track: Track): boolean` (exported pure helpers)

- [ ] **Step 1: Write failing Rust persistence test in `src-tauri/src/project.rs`**

Add `smart_hybrid_project_track_roundtrips_mode_score_and_snapshot` (Review Focus #1 & #3):
- Construct a `ProjectTrack` with `hybrid_source_mode: Some("midi".to_string())`, `hybrid_match_score: Some(88)`, `hall_send: 22.0`, `hybrid_inactive_snapshot: Some(ProjectHybridStemSnapshot { volume: 85.0, pan: 0.0, hall_send: 0.0, fx: FxParams::default() })`, both `notes` and `audio_clips` populated.
- Serialize to JSON and deserialize back -> assert all fields equal, AND deserialize a legacy `ProjectTrack` JSON without those fields -> assert they default to `None` / `0.0`.

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test --manifest-path src-tauri/Cargo.toml --offline smart_hybrid_project_track`
Expected: FAIL with unknown struct/fields.

- [ ] **Step 3: Implement Rust persistence + TS types + Zustand Smart Hybrid store actions**

1. In `src-tauri/src/project.rs`: add `ProjectHybridStemSnapshot` and optional `#[serde(default, skip_serializing_if = "Option::is_none")]` fields `hybrid_source_mode`, `hybrid_match_score`, `hybrid_inactive_snapshot`, plus `#[serde(default)] pub hall_send: f32` on `ProjectTrack`.
2. In `src/types/daw.ts`: add `HybridSourceMode`, `HybridStemSnapshot`, new optional fields on `Track`, `SongImportRequest.smartHybridThreshold`, and `ImportedStemClip.{midiMatchScore, defaultToMidi, midiTrack}`.
3. In `src/store/useDawStore.ts`:
   - Add `SMART_HYBRID_THRESHOLD_KEY = "project-harp:smart-hybrid-threshold"`, `DEFAULT_SMART_HYBRID_THRESHOLD = 82`, `loadSmartHybridThreshold()` (parses + clamps `50..99`, falls back to `82` on `NaN`/invalid JSON/storage error — Review Focus #5), `smartHybridThreshold` state, and `setSmartHybridThreshold(value)`.
   - Export helpers:
     - `isTrackMidiActive(track)`: returns `false` for `"mic"`/`"fx"` unless `hybridSourceMode === "midi"`; returns `track.hybridSourceMode !== "audio"`.
     - `isTrackAudioActive(track)`: returns `track.hybridSourceMode !== "midi"`.
   - Guard `buildScheduledNotes`, `buildScheduledControls`, `buildScheduledAudioClips`, and `buildMixdownRequest` with `isTrackMidiActive` / `isTrackAudioActive` (Review Focus #3 — never play both audio and MIDI simultaneously on a Smart Hybrid track!).
   - Update `importSongStems`: when `result.stems` contains Smart Hybrid metadata (`stem.midiTrack` or `stem.midiMatchScore != null` or `stem.defaultToMidi` or 6-stem hybrid with `stemKind`), build a single dual-mode `Track` per stem:
     - Attach `audioClips: [clip]`.
     - If `stem.midiTrack` exists: resolve `preset`, `instrumentId`, `sfzInstrumentId`, `notes`, `controlEvents`, and MIDI `fx`/`volume`/`pan`/`hallSend`.
     - If `stem.defaultToMidi` is `true`: active track gets MIDI `fx`/`volume`/`pan`/`hallSend`, `hybridSourceMode: "midi"`, and `hybridInactiveSnapshot: { volume: 85, pan: 0, hallSend: 0, fx: { ...DEFAULT_FX } }`.
     - If `stem.defaultToMidi` is `false`: active track gets clean audio `{ volume: 85, pan: 0, hallSend: 0, fx: { ...DEFAULT_FX } }`, `hybridSourceMode: "audio"`, and `hybridInactiveSnapshot` stores the MIDI `{ volume, pan, hallSend, fx }` (if `stem.midiTrack` exists) so switching to MIDI restores studio FX cleanly without ever applying MIDI FX to the Audio Stem (Review Focus #1).
   - Implement `toggleHybridTrackMode(trackId)`:
     - If `track.hybridSourceMode === "midi"`: push undo history, swap `{ volume, pan, hallSend, fx }` with `hybridInactiveSnapshot ?? { volume: 85, pan: 0, hallSend: 0, fx: DEFAULT_FX }`, set `hybridSourceMode: "audio"`, call `syncSequencer(nextTracks)`.
     - If `track.hybridSourceMode === "audio"` (or null on a legacy stem track):
       - If `track.notes.length > 0`: push undo history, swap `{ volume, pan, hallSend, fx }` with `hybridInactiveSnapshot ?? ...`, set `hybridSourceMode: "midi"`, call `syncSequencer(nextTracks)` + `void get().syncAllBusSfz()`.
       - If `track.notes.length === 0` (e.g. Vocals or untranscribed stem — Review Focus #4): guard with `extractingStemTrackIds[trackId]`, call `audioApi.extractStemMidi(...)`, populate `notes`/`controlEvents`/`preset`/`instrumentId`/`sfzInstrumentId` directly on that track (shifting notes by `clip.startBeat`), stash current audio mix in `hybridInactiveSnapshot`, apply extracted MIDI mix/FX, set `hybridSourceMode: "midi"`, sync sequencer + SFZ, and clear `extractingStemTrackIds[trackId]` in `finally`.

- [ ] **Step 4: Run Rust tests and TypeScript build**

Run: `cargo test --manifest-path src-tauri/Cargo.toml --offline project::tests` and `pnpm build`
Expected: PASS with 0 errors.

- [ ] **Step 5: Commit**

```bash
git add src-tauri/src/project.rs src/types/daw.ts src/store/useDawStore.ts
git commit -m "v1.4.0 - add dual-mode Smart Hybrid track state, toggle action, and persistence"
```

---

### Task 4: One-Click Audio ↔ MIDI Badge in TrackHeader & Dual-Mode Timeline/Dock UI

**Files:**
- Modify: `src/components/Timeline/TrackHeader.tsx`
- Modify: `src/components/Timeline/TimelineZone.tsx`
- Modify: `src/components/Dock/BottomDock.tsx`
- Test: `pnpm build` (strict TS check + Vite production bundle)

**Interfaces:**
- Consumes: `isTrackMidiActive`, `isTrackAudioActive`, `toggleHybridTrackMode`, `track.hybridSourceMode`, `track.hybridMatchScore` from Task 3.
- Produces:
  - `TrackHeaderProps.onToggleHybridMode?: (id: string) => void`
  - Clickable status pill badge on every imported Smart Hybrid track header:
    - MIDI active: emerald pill `MIDI • 88%` (or `MIDI` when score is null)
    - Audio active: sky-blue pill `Audio Stem` (with score in tooltip if available, e.g. `"Audio Stem (MIDI match 64%) — Click to switch to editable MIDI"`; spinner `"Extracting..."` while extracting on-demand for Vocals)

- [ ] **Step 1: Update `TrackHeader.tsx` with clickable `MIDI • XX%` / `Audio Stem` badge**

1. Add `onToggleHybridMode?: (id: string) => void` to `TrackHeaderProps`.
2. Compute `const isHybridTrack = track.hybridSourceMode === "audio" || track.hybridSourceMode === "midi";` and `const isMidiActive = isTrackMidiActive(track);` (`track.preset !== "mic" && track.preset !== "fx" && track.hybridSourceMode !== "audio"`).
3. On Row 1 (right after track name / before FX badge) OR cleanly in Row 2: place the clickable status badge for `isHybridTrack`:
   - `track.hybridSourceMode === "midi"`: emerald pill (`bg-[#34D399]/18 border-[#34D399]/50 text-[#A7F3D0]`) showing `track.hybridMatchScore != null ? \`MIDI • ${Math.round(track.hybridMatchScore)}%\` : "MIDI"`, `title="Playing editable MIDI — click to switch back to synced Audio Stem"`, `aria-label={\`Switch ${track.name} to Audio Stem\`}`.
   - `track.hybridSourceMode === "audio"`: sky-blue pill (`bg-[#38BDF8]/16 border-[#38BDF8]/45 text-[#BAE6FD]`) showing `isExtractingMidi ? "Extracting..." : "Audio Stem"`, with tooltip including `hybridMatchScore` when present, `aria-label={\`Switch ${track.name} to editable MIDI\`}`.
4. On Row 2:
   - When `isMidiActive`: show `InstrumentPicker` (so users can immediately swap SFZ/SF2 instruments on Smart Hybrid MIDI tracks!) + Humanize sparkle icon on Row 1.
   - When `isHybridTrack && !isMidiActive`: hide the redundant legacy "Extract MIDI" button (the `Audio Stem` badge IS the 1-click toggle!) and keep the volume slider wide and uncluttered.
   - Keep legacy "Extract MIDI" button intact for non-hybrid audio tracks (`track.preset === "fx" && track.audioClips.length > 0 && !isHybridTrack`).

- [ ] **Step 2: Update `TimelineZone.tsx` and `BottomDock.tsx` for clean dual-mode rendering**

1. In `TimelineZone.tsx`:
   - Select `toggleHybridTrackMode` from `useDawStore` and pass `onToggleHybridMode={(id) => void toggleHybridTrackMode(id)}` to `TrackHeader`.
   - In each track lane:
     - Render `track.audioClips` ONLY when `isTrackAudioActive(track)`.
     - Render `track.notes` ONLY when `isTrackMidiActive(track)`.
     - Guard lane `onDoubleClick` (`addQuickNote`) so double-clicking an Audio Stem lane doesn't silently insert hidden MIDI notes while in Audio mode.
2. In `BottomDock.tsx`:
   - Compute `isInstrumentTrack` via `isTrackMidiActive(selectedTrack)` so selecting a Smart Hybrid track in `"midi"` mode shows its keyboard/drum pads, while selecting an `"audio"` stem shows the clean audio state instead of a disconnected keyboard.

- [ ] **Step 3: Verify TypeScript & Vite build**

Run: `pnpm build`
Expected: PASS (`tsc --noEmit` + `vite build` succeed with 0 errors).

- [ ] **Step 4: Commit**

```bash
git add src/components/Timeline/TrackHeader.tsx src/components/Timeline/TimelineZone.tsx src/components/Dock/BottomDock.tsx
git commit -m "v1.4.0 - add one-click Audio/MIDI badge toggle on Smart Hybrid track headers"
```

---

### Task 5: Settings Confidence Threshold Control & Smart Hybrid Modal Selector

**Files:**
- Modify: `src/components/SettingsModal.tsx` (General tab)
- Modify: `src/components/SongImporterModal.tsx` (2-card selector copy + request `smartHybridThreshold`)
- Modify: `src/lib/audioApi.ts` (verify `startSongImport` forwards `smartHybridThreshold`)
- Test: `pnpm build`

**Interfaces:**
- Consumes: `smartHybridThreshold` and `setSmartHybridThreshold` from `useDawStore` (Task 3).
- Produces: User-facing threshold slider (`50%`–`99%`, default `82%`) in Settings -> General, and updated **Smart Hybrid (Recommended)** + **Full MIDI** 2-card selector in `SongImporterModal.tsx`.

- [ ] **Step 1: Add Smart Hybrid Confidence Threshold card to `SettingsModal.tsx`**

In the General tab of `SettingsModal.tsx`, add a **"Smart Hybrid Import"** settings card:
- Header with live percentage badge (`{smartHybridThreshold}%`) and a `Reset (82%)` button (visible when `smartHybridThreshold !== 82`).
- Range slider (`min={50}`, `max={99}`, `step={1}`, `value={smartHybridThreshold}`, `aria-label="Smart Hybrid MIDI confidence threshold"`).
- Concise helper text explaining: *"Stems whose MIDI match score meets or exceeds this threshold activate as editable MIDI automatically. Lower-scoring stems (and Vocals) stay as synced Audio Stems so the song stays faithful."*

- [ ] **Step 2: Update `SongImporterModal.tsx` mode cards & request payload**

1. Read `smartHybridThreshold` from `useDawStore`.
2. Update the first card title to **`Smart Hybrid`** with badge **`Recommended`** and description:
   *"Auto-activates editable MIDI for high-confidence stems (≥ {smartHybridThreshold}%) and keeps synced Demucs Audio Stems for vocals & complex parts. Toggle any track Audio ↔ MIDI in 1 click."*
3. Keep the second card as **`Full MIDI`** with badge **`Fully Editable`**.
4. Pass `smartHybridThreshold` on `SongImportRequest` inside `handleStartImport`, and update the initial progress message for `hybrid` mode to `"Starting Smart Hybrid separation, MIDI scoring & beat alignment..."`.
5. Ensure `src/lib/audioApi.ts` forwards `request` untouched to `invoke("song_import_start", { request })`.

- [ ] **Step 3: Verify TypeScript & Vite build**

Run: `pnpm build`
Expected: PASS with 0 errors.

- [ ] **Step 4: Commit**

```bash
git add src/components/SettingsModal.tsx src/components/SongImporterModal.tsx src/lib/audioApi.ts
git commit -m "v1.4.0 - add Smart Hybrid threshold setting and update importer mode cards"
```

---

### Task 6: End-to-End Smart Hybrid Benchmark & Full Verification on `test-track.mp3`

**Files:**
- Modify: `src-tauri/examples/midi_studio_bench.rs` (add `--smart-hybrid [threshold]` CLI mode)
- Output (scratch, untracked): `generated_hybrid.wav`, `generated_hybrid.mp3`, `smart_hybrid_summary.json`

**Interfaces:**
- Consumes: `stem_scorer::{DEFAULT_SMART_HYBRID_THRESHOLD, PREVIEW_SAMPLE_RATE, render_stem_midi_preview_mono, score_stem_midi_against_wav}`, `stems::select_primary_stem_midi_track`, `export::render_mixdown_to_wav_with_sfz`.
- Produces: Verified `generated_hybrid.mp3` with `score_likeness.py` overall score `>= 90.0%` and Bass active as editable MIDI.

- [ ] **Step 1: Add `--smart-hybrid [threshold]` mode to `src-tauri/examples/midi_studio_bench.rs`**

When `--smart-hybrid` is passed after `<out_dir>` (with optional float threshold defaulting to `82.0`):
1. Run Demucs-stem analysis (`analyze_audio_file`), build each non-vocal stem's candidate `ParsedMidiTrack` using the exact same Rust transcription + enhancement + SFZ routing pipeline (`select_primary_stem_midi_track`).
2. Render each stem's `22_050 Hz` mono preview via `render_stem_midi_preview_mono`, score against its Demucs `.wav` stem via `score_stem_midi_against_wav`, and print a per-stem confidence table (`stem | chroma | onset | dynamics | frag_pen | overall | mode`).
3. Build `MixdownRequest` (at rounded `project_bpm`, `master_volume = 88.0`) where:
   - Stems with `should_use_midi(stem_kind, threshold) == true` contribute their editable MIDI `notes` + `control_events` + SFZ/SF2 + FX + `hall_send`.
   - Stems with `should_use_midi == false` (including `vocals`) contribute their synced Demucs `ScheduledAudioClipInput` (`trim_start_secs = first_downbeat`, `original_bpm = exact_source_bpm`, `sync_to_bpm = true`, `volume = 85.0`, clean `FxParams::default()`).
4. Render to `<out_dir>/generated_hybrid.wav` and write `<out_dir>/smart_hybrid_summary.json`.

- [ ] **Step 2: Run Smart Hybrid benchmark on `test-track.mp3` and score with `score_likeness.py`**

Run:
1. `cargo run --manifest-path src-tauri/Cargo.toml --offline --release --example midi_studio_bench -- <track2_stems_dir> <track2_mix_wav> <MuseScore_General.sf2> <scratch_iter_loop> --smart-hybrid 82`
2. Encode `<scratch_iter_loop>/generated_hybrid.wav` to `<scratch_iter_loop>/generated_hybrid.mp3` (`320 kbps`) with bundled `ffmpeg`.
3. `python scripts/score_likeness.py <test_track_mp3> <scratch_iter_loop>/generated_hybrid.mp3`

Expected:
- Per-stem gate activates **Bass** as `MIDI` (`>= 82%`) and keeps **Vocals** + complex high-gain Guitar/dense orchestral Other as `Audio Stem` (`< 82%`).
- `score_likeness.py` reports `overall_score >= 90.0%`.
- *(If calibration of `stem_scorer.rs` weights/tolerances is needed so clean Bass clears `>= 82%` while distorted Guitar/Other stay `< 82%`, update `stem_scorer.rs` via TDD RED->GREEN, re-run, and commit.)*

- [ ] **Step 3: Run all workspace quality gates**

Run:
1. `cargo clippy --manifest-path src-tauri/Cargo.toml --offline --all-targets -- -D warnings`
2. `cargo test --manifest-path src-tauri/Cargo.toml --offline`
3. `pnpm build`

Expected: 0 warnings, all Rust tests pass, TypeScript + Vite production build succeeds.

- [ ] **Step 4: Commit**

```bash
git add src-tauri/examples/midi_studio_bench.rs
git commit -m "v1.4.0 - add Smart Hybrid mode to benchmark harness and verify >=90% likeness"
```
