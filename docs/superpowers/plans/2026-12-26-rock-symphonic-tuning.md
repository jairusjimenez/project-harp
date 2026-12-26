# Project Harp — Rock & Symphonic Pure-MIDI Tuning + SFZ Studio Expansion Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Eliminate out-of-tune pitch bends, Demucs piano bleed, and trap/nylon mis-routing on symphonic rock tracks while upgrading Project Harp's pure-Rust `GuitarAmp` + SFZ engine and direct-upstream CC0 rock/symphonic SFZ packs—verified with zero regression across both **#1 Test Track** (Dark Trap/Orchestral) and **#2 Test Track** (Symphonic Rock).

**Architecture:** Fix MIDI pitch-bend hygiene (`sanitize_track_pitch_bends`) and pure-Rust acoustic timbre classifiers (`GuitarTimbre`, tightened `is_electronic_trap` & `is_808_sub`, piano cross-stem bleed arbitration) in `stem_midi.rs` and `midi_import.rs`; upgrade `FxEffectType::GuitarAmp` to a stack-allocated 5-biquad multi-stage tube + 4×12 cabinet processor (`fx.rs`) paired with `GuitarLead`/`Choir` SFZ profiles (`sfz/`); add the 6th curated CC0 `rock-band` pack plus 1-click delta updates for `vpo3-orchestra` (v2) and `studio-drums` (v3 Lean Rock Kit) in `sfz_packs.rs`; wire `stems.rs`, frontend catalogs, and dual-track `midi_studio_bench.rs` verification.

**Tech Stack:** Rust 2021 (`cpal`, `rustysynth`, `symphonia`, `midly`, `reqwest`, `tokio`), Tauri v2, React 19, TypeScript, Vite 6.

**Spec:** `docs/superpowers/specs/2026-12-26-rock-symphonic-tuning-design.md`

## Global Constraints

- **100% Pure Editable MIDI:** `Full MIDI (AI Studio)` outputs only editable MIDI notes, standard CCs (`CC 11`, `CC 64`, `PitchBend`), and editable mixer/FX settings (never hidden audio stems).
- **100% Pure-Rust Real-Time Audio Safety:** Zero heap allocations, zero mutex locks, zero `NaN`/denormal values inside `cpal` callbacks; zero C/C++ FFI dependencies in the audio engine.
- **Zero-Hosting Sound Packs:** All SFZ/sample packs download directly from upstream open-source GitHub repositories (`freepats`, `studiorack`, `sfzinstruments`, `Boochi44`).
- **Honest UI Readiness:** Schema bumps (`vpo3-orchestra` `1 -> 2`, `studio-drums` `2 -> 3`) must surface `UpdateAvailable` until delta-updated.
- **Commit Convention:** Format every git commit as `v1.4.0 - (brief explanation of our commit)`.
- **Verification Gates:** `cargo clippy --manifest-path src-tauri/Cargo.toml --offline --all-targets -- -D warnings`, `cargo test --manifest-path src-tauri/Cargo.toml --offline`, and `pnpm build` must all pass.

## Review Focus

- **Adjacent zero-gap note pitch-bend reset ordering:** When a bent lead note ends at the exact beat the next unbent note begins, the injected `PitchBend(8192)` center reset must land strictly before the new note (`beat - 0.002` clamped `>= 0.0`) so the new note's attack is never detuned (pinned in Task 1).
- **`GuitarAmp` extreme parameters and `NaN`/infinite input resilience:** Running the 5-biquad cascaded tube amp + sustain envelope follower at `drive=100, tone=100, cab=100` or feeding `NaN`/`±inf` must stay bounded (`<= 2.0`), finite, and recover cleanly to `0.0` on silence without latching `NaN` (pinned in Task 4).
- **VPO 3 Mixed Choir `CC 1 = 0` audibility & finite SFZ cutoff guard:** Loading `choir-MIXED-normal-mod-wheel.sfz` with default `CC 1 = 0` must render full audible sustain (not muted silence), and `compute_voice_cutoff_hz` must clamp `NaN`/infinite explicit SFZ cutoffs safely (pinned in Task 5).
- **Crafted manifest path traversal & `#` filename URL encoding:** `verify_pack_manifest` must reject `..`, leading `/`, and Windows drive-prefix entries; Lean `rock-band:distorted-guitar` SFZ rewriter must strip `lorand`/`hirand` on kept RR1 regions so no velocity/random dead zones occur, and `#` filenames (`F#.flac`) must URL-encode to `%23` (pinned in Task 6).
- **Solo piano preservation under piano bleed arbitration:** Cross-stem `piano` vs. `guitar`/`other` arbitration must prune harmonic bleed when `piano.wav` is weak beneath loud guitar/orchestra while preserving 100% of genuine solo piano passages and quiet outro piano (pinned in Task 3).

---

### Task 1: Universal Pitch-Bend Sanitizer (`sanitize_track_pitch_bends`)

**Files:**
- Modify: `src-tauri/src/midi_import.rs` (add `sanitize_track_pitch_bends`, invoke inside `fuse_guitar_transcriptions` and `enhance_ai_midi_tracks_with_stems`)

**Interfaces:**
- Produces: `pub fn sanitize_track_pitch_bends(notes: &[TranscribedNote], control_events: &mut Vec<TranscribedControlEvent>, bpm: f32, is_basic_pitch_source: bool)` in `src-tauri/src/midi_import.rs`.

- [ ] **Step 1: Write the failing unit tests in `src-tauri/src/midi_import.rs`**

Add unit test `pitch_bend_sanitizer_resets_stuck_bends_strips_poly_overlaps_and_smooths_basic_pitch` covering:
1. Stuck trailing bend (`13653`) on Note A (`0.0..1.0`) followed immediately by unbent Note B (`1.0..2.0`, zero gap): asserts a `PitchBend { value: 8192 }` event exists strictly before Note B (`beat < 1.0 && beat >= 0.995`), and no non-center bend remains active during Note B.
2. Polyphonic overlap (`Note C 3.0..4.0` + `Note D 3.2..4.2`) with bend `11000` at `3.5`: asserts the overlapping bend is neutralized to `8192` (zero non-center bends while `>= 2` notes overlap).
3. Basic Pitch single-bin jitter (`is_basic_pitch_source = true`, `9557` = `+1365` ticks / ~33 cents on Note E `5.0..6.0`): asserts collapsed to center (`8192`).
4. Intentional wide Basic Pitch rock bend (`is_basic_pitch_source = true`, `[8192, 10923, 13653, 13653, 8192]` on Note F `7.0..8.5`): asserts peak bend survives (`> 11500`), is smoothed by 3-point weighted average, and resets to `8192` before Note F ends.

- [ ] **Step 2: Run test to verify it fails**

Run (`BypassSandbox: true`): `cargo test --manifest-path src-tauri/Cargo.toml --offline pitch_bend_sanitizer`
Expected: FAIL (`cannot find function sanitize_track_pitch_bends`).

- [ ] **Step 3: Implement `sanitize_track_pitch_bends` and wire calls in `src-tauri/src/midi_import.rs`**

Implement `pub fn sanitize_track_pitch_bends(notes: &[TranscribedNote], control_events: &mut Vec<TranscribedControlEvent>, bpm: f32, is_basic_pitch_source: bool)`:
- Partition `control_events` into non-`PitchBend` events (preserved unchanged) and sorted `PitchBend` events.
- Count active notes at any beat `b` via `n.start_beat <= b + 1e-4 && b < n.start_beat + n.duration_beats - 0.005`. Neutralize any bend where `active_count != 1` to `8192`.
- When `is_basic_pitch_source`: group bends by owning single active note; if `max(|v - 8192|) <= 1450`, drop the note's bends (center only); otherwise apply a 3-point `(0.25, 0.50, 0.25)` smoothing pass clamped to `0..=16383` and thin events with `|delta| < 120` within `25 ms`.
- Walk notes and bends in chronological order: whenever a note ends while `last_bend != 8192`, inject `PitchBend { value: 8192 }` at `(note_end - 0.002).max(note.start_beat)` (strictly before any adjacent next note); deduplicate consecutive identical `PitchBend` values.
- Recombine with non-`PitchBend` events and call `sort_control_events(control_events)`.
- Wire `sanitize_track_pitch_bends(&out[target_idx].notes, &mut out[target_idx].control_events, bpm, true)` at the end of `fuse_guitar_transcriptions` and `sanitize_track_pitch_bends(&tr.notes, &mut tr.control_events, bpm, false)` inside `enhance_ai_midi_tracks_with_stems` for all non-drum tracks.

- [ ] **Step 4: Run tests to verify pass**

Run (`BypassSandbox: true`): `cargo test --manifest-path src-tauri/Cargo.toml --offline pitch_bend_sanitizer`
Expected: PASS (1 passed).

- [ ] **Step 5: Commit**

```powershell
git add src-tauri/src/midi_import.rs
git commit -m "v1.4.0 - add universal pitch-bend sanitizer with center resets and overlap guard"
```

---

### Task 2: Genre-Accurate Timbre Classifiers (Guitar, Trap vs. Rock Drums, 808 vs. Electric Bass)

**Files:**
- Modify: `src-tauri/src/audio/stem_midi.rs`

**Interfaces:**
- Produces:
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum GuitarTimbre { AcousticNylon, CleanElectric, DistortedElectric }`
  - `pub fn classify_guitar_stem_timbre(samples: &[f32], sample_rate: u32) -> GuitarTimbre`
  - Adds `pub is_picked: bool` to `pub struct BassStemTranscription`
  - Refined `is_electronic_trap` in `transcribe_drum_stem_hybrid` and refined `is_808_sub` (plus clearing continuous YIN `control_events` when `!is_808_sub`) in `transcribe_bass_stem_808`.

- [ ] **Step 1: Write failing unit tests in `src-tauri/src/audio/stem_midi.rs`**

Add three unit tests:
1. `guitar_timbre_classifier_distinguishes_distorted_clean_and_nylon`:
   - Synthetic distorted guitar (clipped square/tanh harmonics at `330 Hz` sustained 0.4s, low crest `< 10 dB`, strong `1.4–4.8 kHz` energy) -> asserts `GuitarTimbre::DistortedElectric`.
   - Synthetic plucked nylon guitar (warm fundamental + 2nd harmonic with fast `80 ms` exponential decay, high crest) -> asserts `GuitarTimbre::AcousticNylon`.
   - Synthetic sustained clean electric guitar (moderate sustain, gentle harmonics, low `1.4–4.8 kHz` distortion density) -> asserts `GuitarTimbre::CleanElectric`.
2. `drum_classifier_separates_rock_crash_kit_from_electronic_trap`:
   - Synthetic rock beat (punchy acoustic kick + warm mid-body snare + long `450 ms` decaying broadband crash/ride wash) -> asserts `!res.is_electronic_trap`.
   - Existing `hybrid_drum_transcriber_detects_trap_kick_clap_and_hats` remains `res.is_electronic_trap == true`.
3. `bass_classifier_keeps_rock_electric_bass_discrete_without_yin_glides`:
   - Synthetic harmonic-rich picked electric bass (`110 Hz` fundamental + strong `220/330/440/550 Hz` harmonics, sharp pluck attack) -> asserts `!res.is_808_sub` AND `res.control_events.is_empty()` (no noisy YIN glides!).
   - Existing `bass_808_tracker_recovers_sub_pitch_and_glide` remains `res.is_808_sub == true` with pitch-bend glides intact.

- [ ] **Step 2: Run tests to verify they fail**

Run (`BypassSandbox: true`): `cargo test --manifest-path src-tauri/Cargo.toml --offline stem_midi::tests`
Expected: FAIL (`GuitarTimbre` / `classify_guitar_stem_timbre` not found, rock drum/bass assertions fail).

- [ ] **Step 3: Implement `classify_guitar_stem_timbre` and refine drum/bass classifiers in `src-tauri/src/audio/stem_midi.rs`**

- `classify_guitar_stem_timbre(samples, sample_rate)`:
  - Compute `100 ms` non-overlapping frame RMS, filter active frames (`rms > 0.20 * p95_rms`). If `< 3` active frames, return `GuitarTimbre::AcousticNylon`.
  - Compute median per-frame crest factor `crest_db = 20 * log10(frame_peak / frame_rms)` and `hi_mid_ratio = rms(1.4–4.8 kHz) / rms(120–700 Hz)` using existing `Biquad` filters.
  - Classify: `DistortedElectric` when `crest_db <= 12.8 && hi_mid_ratio >= 0.42`; else `CleanElectric` when `crest_db <= 15.0 && hi_mid_ratio >= 0.22`; else `AcousticNylon`.
- `transcribe_drum_stem_hybrid`:
  - Compute `tight_hat_ratio`: fraction of `hat_hits` where `hat_rms` drops below `0.35 * peak_amp` within `65 ms` (13 hops at 5 ms).
  - Set `is_electronic_trap = !kick_hits.is_empty() && ((clap_ratio >= 0.42 && tight_hat_ratio >= 0.45) || (sub_ratio >= 0.55 && tight_hat_ratio >= 0.60) || (hat_hits.len() >= kick_hits.len() * 2 && tight_hat_ratio >= 0.65))`.
- `transcribe_bass_stem_808`:
  - Add `pub is_picked: bool` to `BassStemTranscription`.
  - Measure upper harmonic RMS (`140–950 Hz` bandpass) vs. sub RMS (`30–100 Hz` lowpass) across active frames -> `harm_ratio = harm_rms / sub_rms.max(1e-6)`.
  - Set `is_808_sub = !notes.is_empty() && sub_energy > mid_energy * 1.45 && harm_ratio < 0.60`.
  - Compute `is_picked` from median onset attack sharpness (`onset_peak / pre_rms` and `600–2400 Hz` pick click energy) when `!is_808_sub`.
  - When `!is_808_sub`, call `control_events.clear()` so rock electric bass emits clean discrete MIDI notes without noisy YIN pitch-bend jitter.

- [ ] **Step 4: Run tests to verify pass**

Run (`BypassSandbox: true`): `cargo test --manifest-path src-tauri/Cargo.toml --offline stem_midi::tests`
Expected: PASS (all `stem_midi` tests pass, including existing trap/808 tests).

- [ ] **Step 5: Commit**

```powershell
git add src-tauri/src/audio/stem_midi.rs
git commit -m "v1.4.0 - add guitar timbre classifier and tighten trap vs rock drum and bass detection"
```

---

### Task 3: Smart Guitar Fusion, Piano Bleed Arbitration, Choir/Strings/Brass Rebalance & FX Presets

**Files:**
- Modify: `src-tauri/src/midi_import.rs`
- Modify: `src-tauri/src/stems.rs` (update `fuse_guitar_transcriptions` call site temporarily to compile, full wiring in Task 8)
- Modify: `src-tauri/examples/midi_studio_bench.rs` (update `fuse_guitar_transcriptions` call site to compile, full wiring in Task 9)

**Interfaces:**
- Consumes: `GuitarTimbre` (Task 2), `sanitize_track_pitch_bends` (Task 1).
- Produces:
  - Updated `pub fn fuse_guitar_transcriptions(yourmt3_tracks: Vec<ParsedMidiTrack>, basic_pitch_tracks: &[ParsedMidiTrack], bpm: f32, guitar_timbre: GuitarTimbre) -> Vec<ParsedMidiTrack>`
  - `"rock-lead-amp"` and `"electric-bass-punch"` entries in `build_base_fx_params`
  - Cross-stem piano bleed arbitration in `enhance_ai_midi_tracks_with_stems`.

- [ ] **Step 1: Write failing unit tests in `src-tauri/src/midi_import.rs`**

Add three unit tests (and update existing `fuse_guitar_transcriptions` tests to pass `GuitarTimbre::AcousticNylon`):
1. `fuse_guitar_distorted_targets_rock_lead_and_deduplicates_clean_guitar`:
   - `YourMT3+` has `Guitar (clean)` (`program 24`) + `Guitar (distortion)` (`program 30`), `Basic Pitch` has lead solo notes + bends, `guitar_timbre = GuitarTimbre::DistortedElectric`.
   - Asserts Basic Pitch notes fuse onto `program == 30`, `suggested_fx_preset == Some("rock-lead-amp")`, secondary clean guitar duplicates are removed, and stuck bends are sanitized.
2. `piano_bleed_arbitration_prunes_loud_guitar_bleed_but_keeps_solo_piano_outro`:
   - `StemDynamicsMap` has loud `guitar`/`other` (`-12 dB`) + weak `piano` (`-24 dB`) at `beat 4.0` (where guitar plays `G4` and piano plays harmonic overtone `G5` / `D5`), AND quiet `guitar`/`other` (`-45 dB`) + audible `piano` (`-22 dB`) at `beat 40.0`.
   - Asserts the `beat 4.0` piano bleed note is pruned while the `beat 40.0` solo piano outro note survives intact.
   - Second assertion: solo piano song (`piano` strong, `guitar`/`other` silent) keeps 100% of piano notes.
3. `gm_mapping_and_symphonic_strings_rebalance_preserve_choir_and_lead_melodies`:
   - Asserts GM `52` (`Choir Aahs`) maps to `preset == "strings"` (NOT `"brass"`) with `program == 52` and `"cinematic-strings"`.
   - Asserts GM `30` (`Rock Electric Guitar`) maps to `suggested_fx_preset == Some("rock-lead-amp")` and GM `33` (`Finger Bass`) maps to `Some("electric-bass-punch")`.
   - Asserts `build_base_fx_params(Some("rock-lead-amp"))` includes `GuitarAmp` (`param1 == 32`, `param2 == 64`, `param3 == 58`) and `build_base_fx_params(Some("electric-bass-punch"))` includes `Eq3`, `Saturator`, and `Compressor`.
   - Asserts a high violin melody (`pitch = 74`, `duration_beats = 0.40`) routes to `Sustain Strings` rather than `Spiccato Strings`.

- [ ] **Step 2: Run tests to verify failure**

Run (`BypassSandbox: true`): `cargo test --manifest-path src-tauri/Cargo.toml --offline piano_bleed_arbitration`
Expected: FAIL (compile error / failing assertions).

- [ ] **Step 3: Implement updates in `src-tauri/src/midi_import.rs` (and adjust call sites in `stems.rs` / `midi_studio_bench.rs`)**

- `fuse_guitar_transcriptions`: add `guitar_timbre: GuitarTimbre`.
  - On `DistortedElectric`: prefer target `t.preset == "guitar" && matches!(t.program, 29..=31)`, else primary `"guitar"` promoted to `program = 30`, `name = "Rock Lead Guitar"`, `suggested_fx_preset = Some("rock-lead-amp")`.
  - On `CleanElectric`: prefer `matches!(t.program, 26..=28)`, else promote to `program = 27`, `name = "Clean Electric Guitar"`, `suggested_fx_preset = Some("dreamy-guitar")`.
  - On `AcousticNylon`: preserve existing `program = 24` / `"nylon-oud-pluck"` behavior.
  - Sanitize fused pitch bends via `sanitize_track_pitch_bends(..., bpm, true)`.
- `map_gm_program`:
  - `29..=31` -> `("guitar", "Rock Electric Guitar", 0, Some("rock-lead-amp"))`
  - `32..=37` -> `"electric-bass-punch"` (keep `38..=39` -> `"sub-bass-glue"`)
  - `52..=54` -> `("strings", "Choir & Voice", 0, Some("cinematic-strings"))`
- `build_base_fx_params`: add `"rock-lead-amp"` (`GuitarAmp(100, 32, 64, 58)`, `Eq3(100, 44, 58, 54)`, `PingPongDelay(16, 42, 28, 50)`, `Reverb(24, 56, 52, 50)`) and `"electric-bass-punch"` (`Eq3(100, 58, 54, 42)`, `Saturator(65, 28, 52, 44)`, `Compressor(100, 56, 50, 50)`).
- `enhance_ai_midi_tracks_with_stems`:
  - Add cross-stem piano bleed arbitration right beside `guitar` vs. `other` arbitration: for `source_stem == Some("piano")` tracks (excluding genuine Celesta/Bell `program == 8..=10`), compute `piano_rms = stem_map.raw_rms("piano", t_sec)` vs `rival_rms = raw_rms("guitar", t_sec).max(raw_rms("other", t_sec))`; prune note if `piano_rms < rival_rms * 0.60` AND (a `guitar`/`other` note within `±55 ms` has `(diff % 12) == 0 || (diff % 12) == 7` OR `piano_rms < rival_rms * 0.32`).
  - Relax `split_spiccato_and_sustain_strings`: `duration_beats >= 0.45 || (n.pitch >= 67 && n.duration_beats >= 0.35)` -> Sustain; `duration_beats < 0.40` -> Spiccato; ambiguous `0.40..0.45` -> Spiccato only if `non_chord_min_ioi < 0.32`.
  - Relax Brass stem energy gate to `0.30 * stem.p95_rms` when `other` stem has `p95_rms >= mix_p95 * 0.50` (keep `0.45` otherwise).
  - Soften `compute_reference_auto_mix` mid/low-mid crowding: drop hardcoded `+4` mid bias on dense non-trap arrangements when `>= 3` mid-range melodic tracks are active simultaneously (`piano` + `guitar` + `strings`).

- [ ] **Step 4: Run tests to verify pass**

Run (`BypassSandbox: true`): `cargo test --manifest-path src-tauri/Cargo.toml --offline midi_import::tests`
Expected: PASS (all existing + 3 new tests pass).

- [ ] **Step 5: Commit**

```powershell
git add src-tauri/src/midi_import.rs src-tauri/src/stems.rs src-tauri/examples/midi_studio_bench.rs
git commit -m "v1.4.0 - add distorted guitar fusion, piano bleed filter, and symphonic string/choir balance"
```

---

### Task 4: Multi-Stage Studio `GuitarAmp` + 4×12 Cabinet DSP & Frontend FX Catalog

**Files:**
- Modify: `src-tauri/src/audio/fx.rs:900-1165`
- Modify: `src/lib/fxCatalog.ts:158-175,540-605`

**Interfaces:**
- Produces: Upgraded zero-alloc 5-biquad `FxEffectType::GuitarAmp` (`param1 = Drive`, `param2 = Tone`, `param3 = Cabinet`) in `src-tauri/src/audio/fx.rs`; `"rock-lead-amp"` and `"electric-bass-punch"` presets plus `Cabinet` (`param3`) knob on `guitarAmp` in `src/lib/fxCatalog.ts`.

- [ ] **Step 1: Write failing DSP unit tests in `src-tauri/src/audio/fx.rs`**

Add unit tests:
1. `guitar_amp_cabinet_attenuates_harsh_highs_and_sustains_cleanly`:
   - Processes an `8 kHz` sine at `drive=32, tone=64, cab=58` vs a `440 Hz` sine; asserts `8 kHz` output RMS is attenuated by at least `8 dB` relative to `440 Hz` (proving 4×12 speaker cabinet fizz rolloff).
   - Processes a `440 Hz` sine at `drive=85, tone=60, cab=55`; asserts harmonic saturation occurs and peak stays `<= 1.2`.
2. `guitar_amp_handles_extreme_params_and_recovers_from_nan_input`:
   - Runs `drive=100, tone=100, cab=100` with `NaN` and `f32::INFINITY` injected mid-buffer, followed by 512 samples of silence; asserts every post-recovery sample is finite (`!x.is_nan()`), bounded (`<= 2.0`), and decays cleanly toward `0.0`.

- [ ] **Step 2: Run tests to verify failure**

Run (`BypassSandbox: true`): `cargo test --manifest-path src-tauri/Cargo.toml --offline audio::fx::tests::guitar_amp`
Expected: FAIL (`guitar_amp_cabinet_attenuates_harsh_highs_and_sustains_cleanly` or `NaN` recovery fails on current 1-stage `tanh` amp).

- [ ] **Step 3: Upgrade `SlotDsp` & `FxEffectType::GuitarAmp` in `src-tauri/src/audio/fx.rs` and update `src/lib/fxCatalog.ts`**

- In `src-tauri/src/audio/fx.rs`:
  - Expand `bq_l: [Biquad; 5]`, `bq_r: [Biquad; 5]` (stack-allocated, zero heap allocs) and add scalar `amp_env: f32`, `amp_lp_l: f32`, `amp_lp_r: f32` (reset in `SlotDsp::reset`).
  - In `update_filters` for `FxEffectType::GuitarAmp`:
    - `bq[0]`: `110 Hz` HPF (`Q = 0.707`)
    - `bq[1]`: `780 Hz` tube-screamer mid-hump peaking (`Q = 1.1`, `+2.0..+4.8 dB` scaled by `drive_norm`)
    - `bq[2]`: `135 Hz` 4×12 cabinet punch peaking (`Q = 1.2`, `+2.5 dB`)
    - `bq[3]`: presence shelf/peaking at `2400 Hz` (`Q = 0.9`, `-3.0..+4.5 dB` from `tone_norm`)
    - `bq[4]`: 4×12 speaker cabinet LPF (`3600 + cab_norm * 2000 Hz`, `Q = 0.85`)
  - In `process` for `FxEffectType::GuitarAmp`:
    - Sanitize input (`if !dl.is_finite() { 0.0 }`) before processing.
    - Input sustain envelope follower (`attack ~8 ms`, `release ~140 ms`) giving gentle sustain boost (`1.0..2.2x` scaled by `drive_norm`).
    - Pre-EQ (`bq[0]` -> `bq[1]`) -> Stage 1 asymmetric `tanh` -> interstage 1-pole LPF (`~6.5 kHz`, denormal-flushed) -> Stage 2 warm power-amp `tanh` (calibrated so `drive=25..40` adds warm sustain/glue without heavy clipping, and `drive=65..95` delivers full high-gain lead saturation) -> 4×12 Cabinet (`bq[2]` -> `bq[3]` -> `bq[4]`) -> level compensation & wet/dry mix.
- In `src/lib/fxCatalog.ts`:
  - Add `{ key: "param3", label: "Cabinet", min: 0, max: 100, format: formatPct }` to `guitarAmp` (`defaultParam3: 58`).
  - Add `"rock-lead-amp"` and `"electric-bass-punch"` to `FX_PRESETS`.

- [ ] **Step 4: Run Rust tests and `pnpm build`**

Run (`BypassSandbox: true`): `cargo test --manifest-path src-tauri/Cargo.toml --offline audio::fx::tests`
Run (sandboxed): `pnpm build`
Expected: PASS (all FX tests green, frontend builds cleanly).

- [ ] **Step 5: Commit**

```powershell
git add src-tauri/src/audio/fx.rs src/lib/fxCatalog.ts
git commit -m "v1.4.0 - upgrade GuitarAmp to multi-stage tube preamp and 4x12 cabinet DSP"
```

---

### Task 5: SFZ `GuitarLead` & `Choir` Voice Profiles + Finite Cutoff Guard

**Files:**
- Modify: `src-tauri/src/audio/sfz/loader.rs:28-92`
- Modify: `src-tauri/src/audio/sfz/voice.rs` (`compute_voice_cutoff_hz`, vibrato LFO, attack/release profile shaping)

**Interfaces:**
- Produces: `SfzVoiceProfile::GuitarLead` and `SfzVoiceProfile::Choir` variants; finite-safe `compute_voice_cutoff_hz`.

- [ ] **Step 1: Write failing unit tests in `src-tauri/src/audio/sfz/loader.rs` and `src-tauri/src/audio/sfz/voice.rs`**

Add unit tests:
1. `infer_voice_profile_detects_guitar_lead_and_choir` (`loader.rs`):
   - `("rock-band:distorted-guitar", ...)` -> `SfzVoiceProfile::GuitarLead`
   - `("rock-band:clean-guitar", ...)` -> `SfzVoiceProfile::GuitarLead`
   - `("meta-guitars-piano:spanish-nylon", ...)` -> `SfzVoiceProfile::PluckedGuitar` (unchanged!)
   - `("vpo3-orchestra:choir-mixed", ...)` -> `SfzVoiceProfile::Choir`
2. `guitar_lead_and_choir_profiles_render_vibrato_and_clamp_nonfinite_cutoff` (`voice.rs`):
   - Asserts `compute_voice_cutoff_hz(SfzVoiceProfile::GuitarLead, 0.5, 1.0, None, 48000.0) >= 6500.0`.
   - Asserts `compute_voice_cutoff_hz(SfzVoiceProfile::StringsSustain, 0.5, 1.0, Some(f32::NAN), 48000.0).is_finite()` and `Some(f32::INFINITY)` clamps safely below Nyquist.
   - Creates a synthetic `Choir` SFZ instrument with `cc_mods` / `ampeg_attack_oncc1` (matching `choir-MIXED-normal-mod-wheel.sfz`) and asserts rendering with default `CC 1 = 0` produces audible finite stereo RMS (`> 0.01`).

- [ ] **Step 2: Run tests to verify failure**

Run (`BypassSandbox: true`): `cargo test --manifest-path src-tauri/Cargo.toml --offline audio::sfz`
Expected: FAIL (`GuitarLead` / `Choir` variants do not exist).

- [ ] **Step 3: Implement `GuitarLead` & `Choir` profiles and non-finite cutoff guard**

- In `src-tauri/src/audio/sfz/loader.rs`:
  - Add `GuitarLead` and `Choir` to `SfzVoiceProfile`.
  - In `infer_voice_profile`: match `"choir" | "vocal" | "chorus"` -> `Choir` (before strings/brass); match `"distorted" | "overdrive" | "rock-band" | "electric-guitar" | "eguitar"` -> `GuitarLead` (before `PluckedGuitar`).
- In `src-tauri/src/audio/sfz/voice.rs`:
  - Guard `if !cutoff.is_finite()` (replace with profile default before `.clamp(120.0, nyquist_cap)`) in `compute_voice_cutoff_hz`.
  - Add `GuitarLead` cutoff floor (`6.5–18 kHz`) and `Choir` cutoff floor (`3.2–14 kHz`).
  - Add delayed vibrato LFO on `GuitarLead` (`±16 cents @ 5.4 Hz`, fade-in `0.22s..0.55s`) and subtle choral warmth on `Choir` (`±8 cents @ 4.5 Hz`, fade-in `0.25s..0.60s`; enforce gentle minimum attack `0.045s` and release `0.35s` on `note_on`).

- [ ] **Step 4: Run tests to verify pass**

Run (`BypassSandbox: true`): `cargo test --manifest-path src-tauri/Cargo.toml --offline audio::sfz`
Expected: PASS (all SFZ parser, loader, and voice tests pass).

- [ ] **Step 5: Commit**

```powershell
git add src-tauri/src/audio/sfz/loader.rs src-tauri/src/audio/sfz/voice.rs
git commit -m "v1.4.0 - add GuitarLead and Choir SFZ profiles and guard non-finite cutoffs"
```

---

### Task 6: Curated CC0 `rock-band` Pack + `vpo3-orchestra` v2 + `studio-drums` v3 Lean Rock Kit + Manifest Hardening

**Files:**
- Modify: `src-tauri/src/sfz_packs.rs`

**Interfaces:**
- Produces:
  - 6 curated packs in `CURATED_PACKS`: `rock-band` (`schema 1`: `rock-band:distorted-guitar`, `rock-band:clean-guitar`, `rock-band:finger-bass`, `rock-band:picked-bass`), `vpo3-orchestra` (`schema 2`: adds `vpo3-orchestra:choir-mixed`, `vpo3-orchestra:celesta`, `vpo3-orchestra:orchestral-perc`), `studio-drums` (`schema 3`: adds Lean `studio-drums:rock-kit` + crash sample in `hard-trap`).
  - `build_lean_distorted_guitar_sfz(upstream_sfz: &str) -> String` and `build_lean_rock_kit_sfz() -> String` helper functions.
  - Path-traversal hardened `verify_pack_manifest`.

- [ ] **Step 1: Verify exact `virtuosity_drums` close-mic & overhead FLAC paths on GitHub (read-only recon)**

Run (`BypassSandbox: true`): query GitHub API tree of `sfzinstruments/virtuosity_drums` (`master`) to confirm exact `Samples/{kickmic,snaremic,oh}/...` filenames for Kick, Snare, Rimshot, Closed/Pedal/Open Hi-Hat, Low/Mid/High Toms, Crash, and Ride (2 velocity layers × 1 RR each, ~20–26 FLACs total, ~15–20 MB). Record exact verified paths for Step 4.

- [ ] **Step 2: Write failing unit tests in `src-tauri/src/sfz_packs.rs`**

Add unit tests:
1. `curated_packs_has_six_cards_and_lean_distorted_and_rock_kit_sfz_parse_cleanly`:
   - Asserts `CURATED_PACKS.len() == 6`, contains `"rock-band"` (`schema 1`), `"vpo3-orchestra"` (`schema 2`, mixed license string), `"studio-drums"` (`schema 3`).
   - Feeds a representative snippet of `EGuitarFSBS-dist2` (4 round robins with `lorand`/`hirand`) into `build_lean_distorted_guitar_sfz` and asserts: only `_01.flac` regions remain, `lorand`/`hirand` are stripped so every strike fires, `ampeg_release=0.45` is set, and `parse_sfz_file` succeeds with 0 errors.
   - Feeds `build_lean_rock_kit_sfz()` into `parse_sfz_file` and asserts Kick (36), Snare (38), Closed Hat (42), Open Hat (46 with `off_by` choke), Toms (41/45/48), Crash (49), and Ride (51) all map cleanly.
2. `verify_pack_manifest_rejects_path_traversal_and_absolute_paths`:
   - Writes a `pack_manifest.json` with `("../outside.flac", 10)` -> asserts `verify_pack_manifest` returns `Err(())`.
   - Writes `("/etc/passwd", 10)` and `("C:\\Windows\\win.ini", 10)` -> asserts `Err(())`.
3. `vpo3_v1_and_studio_drums_v2_report_update_available_and_can_delta_update`:
   - Creates mock `vpo3-orchestra` v1 manifest -> asserts `list_sfz_packs_in_dir` reports `SfzPackStatus::UpdateAvailable` and `can_apply_delta_update(..., 2).is_some()`.
   - Creates mock `studio-drums` v2 manifest -> asserts `UpdateAvailable` and `can_apply_delta_update(..., 3).is_some()`.

- [ ] **Step 3: Run tests to verify failure**

Run (`BypassSandbox: true`): `cargo test --manifest-path src-tauri/Cargo.toml --offline sfz_packs::tests`
Expected: FAIL (`CURATED_PACKS.len()` is 5, helpers missing, path traversal not rejected).

- [ ] **Step 4: Implement `rock-band`, `vpo3-orchestra` v2, `studio-drums` v3 Lean Rock Kit, and manifest hardening in `src-tauri/src/sfz_packs.rs`**

- Add `rock-band` card to `CURATED_PACKS`, bump `vpo3-orchestra` to `schema 2` (license `"Mixed Open (CC0 / CC-BY / Sampling+)"`, `lean_approx_bytes: 205 * 1024 * 1024`), bump `studio-drums` to `schema 3` (`lean_approx_bytes: 34 * 1024 * 1024`).
- Register new instruments in `discover_curated_instruments`:
  - `"rock-band"`: `rock-band:distorted-guitar` (`harp_distorted_guitar.sfz` in Lean or upstream `.sfz` in Full, `category: "guitar"`, `fallback_program: 30`), `rock-band:clean-guitar` (`category: "electric-guitar"`, `fallback_program: 27`), `rock-band:finger-bass` (`category: "bass"`, `fallback_program: 33`), `rock-band:picked-bass` (`category: "bass"`, `fallback_program: 34`).
  - `"vpo3-orchestra"`: add `vpo3-orchestra:choir-mixed` (`Vocals/choir-MIXED-normal-mod-wheel.sfz`, `category: "choir"`, `fallback_program: 52`), `vpo3-orchestra:celesta` (`Keys/celesta.sfz`, `category: "piano"`, `fallback_program: 8`), `vpo3-orchestra:orchestral-perc` (`Percussion/bassdrum-snare-cymbals.sfz`, `category: "orchestral"`, `fallback_program: 47`).
  - `"studio-drums"`: add `studio-drums:rock-kit` (`harp_rock_kit.sfz`, `category: "drums"`, `fallback_bank: 128`, `fallback_program: 0`, `is_drum: true`).
- Implement downloaders & delta updaters in `install_sfz_pack_to_dir`:
  - Add `"vpo3-orchestra"` to `is_delta_update` (v1 -> v2 downloads only the 3 new VPO 3 SFZs + their referenced FLACs).
  - Update `"studio-drums"` delta updater (v1/v2 -> v3 downloads missing `hard-trap` + crash sample + `rock-kit` cherry-picked `virtuosity_drums` FLACs + writes `harp_rock_kit.sfz`).
  - Implement `"rock-band"` installer (downloads `EGuitarFSBS-dist2`, `EGuitarFSBS-clean`, and `electric-bass-YR`, using `url_encode_path` for spaces and `#`).
- Harden `verify_pack_manifest`: reject any `rel` containing `..`, starting with `/` or `\`, or containing `:` (Windows drive prefix).

- [ ] **Step 5: Run tests to verify pass**

Run (`BypassSandbox: true`): `cargo test --manifest-path src-tauri/Cargo.toml --offline sfz_packs::tests`
Expected: PASS (all existing + 3 new tests pass).

- [ ] **Step 6: Commit**

```powershell
git add src-tauri/src/sfz_packs.rs
git commit -m "v1.4.0 - add CC0 rock-band pack, VPO 3 v2 choir/celesta, Lean rock kit, and manifest hardening"
```

---

### Task 7: Precision Smart SFZ Routing & Frontend Category Mapping

**Files:**
- Modify: `src-tauri/src/midi_import.rs` (`apply_installed_sfz_routing`)
- Modify: `src/lib/instruments.ts:708-725` (`sfzEntryToInstrumentDef`)

**Interfaces:**
- Consumes: New SFZ IDs from Task 6 (`rock-band:{distorted-guitar,clean-guitar,finger-bass,picked-bass}`, `vpo3-orchestra:{choir-mixed,celesta}`, `studio-drums:rock-kit`).

- [ ] **Step 1: Write failing unit tests in `src-tauri/src/midi_import.rs`**

Add unit test `sfz_routing_separates_rock_drums_distorted_guitar_electric_bass_organ_celesta_and_choir`:
- With all 6 packs installed and `is_electronic_trap = false`:
  - Drums (`is_drum = true`) -> `studio-drums:rock-kit` (NEVER `hard-trap`!).
  - Distortion Guitar (`program = 30`) -> `rock-band:distorted-guitar` (NEVER `spanish-nylon`!).
  - Clean Electric Guitar (`program = 27`) -> `rock-band:clean-guitar`.
  - Picked Bass (`program = 34`, `bank = 0`) -> `rock-band:picked-bass`; Finger Bass (`program = 33`, `bank = 0`) -> `rock-band:finger-bass`; 808 Sub (`bank = 129`) -> stays `None` (`Studio808Synth`).
  - Organ (`program = 16`, `preset = "piano"`) -> stays `None` (SF2 Organ, NEVER `salamander-grand`!).
  - Celesta (`program = 8`, `preset = "piano"`) -> `vpo3-orchestra:celesta`.
  - Choir (`program = 52`, `preset = "strings"`) -> `vpo3-orchestra:choir-mixed` (NEVER `strings-sustain` or `brass-section`!).
  - Timpani (`program = 47`, `bank = 0`) -> `vpo3-orchestra:timpani`; non-zero bank `program = 47` -> NOT hijacked.
- With `is_electronic_trap = true`: Drums -> `studio-drums:hard-trap`, Nylon Guitar (`program = 24`) -> `meta-guitars-piano:spanish-nylon` (verifying #1 Test Track routing).

- [ ] **Step 2: Run test to verify failure**

Run (`BypassSandbox: true`): `cargo test --manifest-path src-tauri/Cargo.toml --offline sfz_routing_separates_rock`
Expected: FAIL (current router sends Distortion Guitar to `spanish-nylon`, Organ to `salamander-grand`, Rock Drums to `hard-trap`, Choir to `strings-sustain`).

- [ ] **Step 3: Update `apply_installed_sfz_routing` (`midi_import.rs`) and `sfzEntryToInstrumentDef` (`src/lib/instruments.ts`)**

- Implement the exact routing priority table from Spec §5.3.D in `apply_installed_sfz_routing`:
  1. `tr.is_drum` -> trap priority vs. rock/acoustic priority (`acoustic-kit` -> `rock-kit` -> `None`, never `hard-trap` when `!is_electronic_trap`).
  2. `tr.program == 47 && tr.bank == 0` -> `vpo3-orchestra:timpani`.
  3. `matches!(tr.program, 52..=54) && tr.bank == 0` -> `vpo3-orchestra:choir-mixed` (checked BEFORE `match tr.preset.as_str()`).
  4. `match tr.preset.as_str()`: `"guitar"` branches by `29..=31` / `26..=28` / `25` / `24`, `"bass"` skips `HARP_STUDIO_SYNTH_BANK` and routes `34` -> `picked-bass`, `32..=37` -> `finger-bass`, `"piano"` routes `8` -> `celesta`, `9..=23` -> `None`, `0..=7` -> `salamander-grand` / `upright-piano`.
- In `src/lib/instruments.ts`: add `choir: "strings"` to `catMap` in `sfzEntryToInstrumentDef`.

- [ ] **Step 4: Run Rust tests and `pnpm build`**

Run (`BypassSandbox: true`): `cargo test --manifest-path src-tauri/Cargo.toml --offline sfz_routing`
Run (sandboxed): `pnpm build`
Expected: PASS.

- [ ] **Step 5: Commit**

```powershell
git add src-tauri/src/midi_import.rs src/lib/instruments.ts
git commit -m "v1.4.0 - update smart SFZ routing for rock guitar, bass, drums, choir, celesta, and organ"
```

---

### Task 8: Wire Live `Full MIDI (AI Studio)` Pipeline in `src-tauri/src/stems.rs`

**Files:**
- Modify: `src-tauri/src/stems.rs` (guitar timbre classification, guarded `25 -> 24` remap, non-808 electric bass track creation)

**Interfaces:**
- Consumes: `classify_guitar_stem_timbre`, `GuitarTimbre`, `BassStemTranscription::is_picked` (Task 2), updated `fuse_guitar_transcriptions` (Task 3).

- [ ] **Step 1: Inspect lines 2990–3220 of `src-tauri/src/stems.rs` and write failing unit test**

Add unit test `bass_and_guitar_stem_routing_helpers_preserve_rock_presets` in `src-tauri/src/stems.rs` (testing a small extracted pure helper `build_bass_track_from_stem(bass_tr: BassStemTranscription) -> ParsedMidiTrack` so both `stems.rs` and unit tests pin the exact 808 vs. Finger/Picked Electric Bass mapping):
- When `is_808_sub = true` -> `bank == HARP_STUDIO_SYNTH_BANK`, `program == STUDIO_808_BASS_PROGRAM`, `suggested_fx_preset == Some("sub-bass-glue")`.
- When `is_808_sub = false, is_picked = true` -> `bank == 0`, `program == 34`, `name == "Picked Bass"`, `suggested_fx_preset == Some("electric-bass-punch")`.
- When `is_808_sub = false, is_picked = false` -> `bank == 0`, `program == 33`, `name == "Finger Bass"`, `suggested_fx_preset == Some("electric-bass-punch")`.

- [ ] **Step 2: Run test to verify failure**

Run (`BypassSandbox: true`): `cargo test --manifest-path src-tauri/Cargo.toml --offline bass_and_guitar_stem_routing_helpers`
Expected: FAIL (`build_bass_track_from_stem` not defined).

- [ ] **Step 3: Wire `classify_guitar_stem_timbre`, guarded `25 -> 24` remap, and `build_bass_track_from_stem` in `src-tauri/src/stems.rs`**

- Classify `guitar.wav` timbre (`GuitarTimbre`) when `guitar.wav` exists (default `AcousticNylon` if missing).
- Guard the `stem_kind == "guitar" && matches!(tr.program, 0..=7 | 24..=25)` remap so it ONLY converts to `program = 24` (`Nylon Guitar`) when `guitar_timbre == GuitarTimbre::AcousticNylon`.
- Pass `guitar_timbre` into `fuse_guitar_transcriptions(...)`.
- Replace inline bass `ParsedMidiTrack` construction with `build_bass_track_from_stem(bass_tr)` so non-808 bass uses `Finger Bass` / `Picked Bass` with `"electric-bass-punch"`.

- [ ] **Step 4: Run `stems::tests` and `cargo clippy`**

Run (`BypassSandbox: true`): `cargo test --manifest-path src-tauri/Cargo.toml --offline stems::tests; if ($LASTEXITCODE -eq 0) { cargo clippy --manifest-path src-tauri/Cargo.toml --offline --all-targets -- -D warnings }`
Expected: PASS with 0 warnings.

- [ ] **Step 5: Commit**

```powershell
git add src-tauri/src/stems.rs
git commit -m "v1.4.0 - wire guitar timbre and non-808 electric bass routing in Full MIDI pipeline"
```

---

### Task 9: Upgrade `midi_studio_bench.rs` for 6 Lean Packs, Rock Presets & Pitch-Bend Health Gates

**Files:**
- Modify: `src-tauri/examples/midi_studio_bench.rs`

**Interfaces:**
- Consumes: `classify_guitar_stem_timbre`, `GuitarTimbre`, `BassStemTranscription::is_picked`, `rock-band` pack ID, `vpo3-orchestra` v2, `studio-drums` v3.

- [ ] **Step 1: Update `src-tauri/examples/midi_studio_bench.rs`**

- Add `"rock-lead-amp"` and `"electric-bass-punch"` to `fx_from_preset_id`.
- Classify `guitar.wav` with `classify_guitar_stem_timbre` and pass `guitar_timbre` to `fuse_guitar_transcriptions`; guard the `25 -> 24` remap identically to `stems.rs`.
- Route `!bass_res.is_808_sub` to `bank = 0`, `program = if bass_res.is_picked { 34 } else { 33 }`, `suggested_fx_preset = Some("electric-bass-punch")`, `default_volume = 78`.
- Update `--install-lean-packs` pack list to all 6 curated packs (`["rock-band", "vpo3-orchestra", "vsco2-orchestra", "meta-guitars-piano", "salamander-grand", "studio-drums"]`), installing/updating whenever status is `NotInstalled | UpdateAvailable | Corrupt`.
- Add `guitar_timbre: String`, `stuck_pitch_bends: usize`, and `poly_overlap_bends: usize` to `BenchSummary` and print them in `[GATES]` so every benchmark run objectively verifies 0 stuck bends and 0 polyphonic overlap bends!

- [ ] **Step 2: Compile benchmark example and run `cargo clippy` + `cargo test`**

Run (`BypassSandbox: true`): `cargo clippy --manifest-path src-tauri/Cargo.toml --offline --all-targets -- -D warnings; if ($LASTEXITCODE -eq 0) { cargo test --manifest-path src-tauri/Cargo.toml --offline }`
Expected: 0 warnings, all unit tests passing.

- [ ] **Step 3: Commit**

```powershell
git add src-tauri/examples/midi_studio_bench.rs
git commit -m "v1.4.0 - upgrade midi_studio_bench with 6 Lean packs, rock presets, and pitch-bend gates"
```

---

### Task 10: Dual-Track Empirical Benchmark (#2 Symphonic Rock + #1 Dark Trap Regression) & Direct A/B Listening

**Files:**
- Verify (and tune thresholds if any acceptance gate misses): `src-tauri/src/audio/stem_midi.rs`, `src-tauri/src/midi_import.rs`, `src-tauri/src/audio/fx.rs`, `src-tauri/src/sfz_packs.rs`

- [ ] **Step 1: Install `rock-band` + delta-update `vpo3-orchestra` (v2) & `studio-drums` (v3) into `.superpowers/sdd/bench_packs` and render #2 Test Track**

Run (`BypassSandbox: true`):
```powershell
cargo run --release --offline --manifest-path src-tauri/Cargo.toml --example midi_studio_bench -- `
  "C:\Users\jairu\.gemini\antigravity\brain\a0000e88-c0fc-4c6c-ab22-1c81c0566056\scratch\bench_track2\demucs_out\htdemucs_6s\input_48k" `
  "C:\Users\jairu\.gemini\antigravity\brain\a0000e88-c0fc-4c6c-ab22-1c81c0566056\scratch\bench_track2\input_48k.wav" `
  "C:\Users\jairu\AppData\Roaming\com.projectharp.studio\soundfonts\MuseScore_General.sf2" `
  "C:\Users\jairu\.gemini\antigravity\brain\a0000e88-c0fc-4c6c-ab22-1c81c0566056\scratch\render_track2_v1_4_0" `
  --sfz-dir "d:\Antigravity\project-harp\.superpowers\sdd\bench_packs" --install-lean-packs
```
Check Spec §5.4 Gate #1 metrics:
- `is_electronic_trap_drums == false`, `is_808_sub_bass == false`, `guitar_timbre == "DistortedElectric"`
- `stuck_pitch_bends == 0`, `poly_overlap_bends == 0`, `NaNs == 0`, `Peak <= -1.0 dBFS`
- Drums -> `studio-drums:rock-kit`, Lead Guitar -> `rock-band:distorted-guitar`, Bass -> `rock-band:{finger-bass|picked-bass}`, Organ NOT hijacked, Piano bleed sharply reduced, `RMS` within `±2.0 dB` of `-17.83 dBFS`, `LowMid <= 24%`.

- [ ] **Step 2: Run #1 Test Track Regression Benchmark (`render_track1_v1_4_0`)**

Run (`BypassSandbox: true`):
```powershell
& "d:\Antigravity\project-harp\src-tauri\target\release\examples\midi_studio_bench.exe" `
  "C:\Users\jairu\.gemini\antigravity\brain\a0000e88-c0fc-4c6c-ab22-1c81c0566056\scratch\bench\demucs_out\htdemucs_6s\input_48k" `
  "C:\Users\jairu\.gemini\antigravity\brain\a0000e88-c0fc-4c6c-ab22-1c81c0566056\scratch\bench\input_48k.wav" `
  "C:\Users\jairu\AppData\Roaming\com.projectharp.studio\soundfonts\MuseScore_General.sf2" `
  "C:\Users\jairu\.gemini\antigravity\brain\a0000e88-c0fc-4c6c-ab22-1c81c0566056\scratch\render_track1_v1_4_0" `
  --sfz-dir "d:\Antigravity\project-harp\.superpowers\sdd\bench_packs"
```
Check Spec §5.4 Gate #2 metrics:
- `is_electronic_trap_drums == true`, `is_808_sub_bass == true`, `guitar_timbre == "AcousticNylon"`
- `drum_hits_0_15s == 0`, `stuck_pitch_bends == 0`, `Sustain Strings drop_1_notes >= 35`, `Brass verse_1_notes <= 2`, `NaNs == 0`, `Peak <= -1.0 dBFS`.
- Still routes to `studio-drums:hard-trap`, `Studio808Synth`, `meta-guitars-piano:spanish-nylon`, `vpo3-orchestra:{strings-spiccato, strings-sustain, brass-section}`.

- [ ] **Step 3: Encode full MP3s and slice 22s A/B excerpts for direct listening (`read_file`)**

Encode `rendered_pure_midi_track2_v1_4_0.mp3` (320 kbps) and slice Intro (`0:05–0:28`), Ostinato (`0:35–0:58`), and Guitar Solo Climax (`1:25–1:53`) with bundled FFmpeg. Listen directly via `read_file` to verify:
- Zero out-of-tune pitch drift or wobble on the guitar solo or bass.
- Singing high-gain rock guitar tone, punching rock drums, clean symphonic balance, and intact piano outro.
- If any gate or audible issue surfaces, tune and re-run Steps 1–3 until both tracks pass cleanly!

- [ ] **Step 4: Final Full Verification Suite**

Run all three mandatory gates after final edit:
1. `cargo clippy --manifest-path src-tauri/Cargo.toml --offline --all-targets -- -D warnings` (`BypassSandbox: true`) -> 0 warnings
2. `cargo test --manifest-path src-tauri/Cargo.toml --offline` (`BypassSandbox: true`) -> 100% pass
3. `pnpm build` (sandboxed) -> exit 0

- [ ] **Step 5: Commit any calibration tweaks (if needed)**

```powershell
git add -A
git commit -m "v1.4.0 - calibrate rock/symphonic classifiers and verify dual-track A/B gates"
```
