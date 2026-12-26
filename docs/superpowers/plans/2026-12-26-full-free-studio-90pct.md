# Full Free Studio Stack (90% Pure-MIDI Likeness) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Upgrade Project Harp's `Full MIDI (AI Studio)` pipeline, pure-Rust SFZ/Auto-Mix engine, and direct-upstream free SFZ packs (5-card layout) to push pure-MIDI arrangement quality toward ~90% likeness against the reference test track with zero hidden audio stems.

**Architecture:** Two empirically gated milestones. **Milestone A** upgrades pure-Rust signal analysis and MIDI post-processing—adding per-stem `StemDynamicsMap` profiling, fixing chord-aware `Spiccato` vs. `Sustain` splitting, gating cross-stem bleed, computing reference-matched editable `suggested_fx_params`, tightening trap drum tracking, and opening SFZ velocity low-pass cutoffs. **Milestone B** upgrades `studio-drums` (CC0 Hard Trap) and `meta-guitars-piano` (FreePats Spanish Nylon) via schema `v1 -> v2` additive delta updates, adds Virtual Playing Orchestra 3 (`vpo3-orchestra`) as the 5th curated pack, integrates marker-gated Spotify Basic Pitch (ONNX via `uvx`) on isolated guitar stems alongside `YourMT3+`, updates honest Plugins/Importer readiness UI, and verifies both metrics and direct A/B listening.

**Tech Stack:** Rust 2021 (Tauri v2, `midly`, `hound`, `symphonia`, `reqwest`, `zip`, `rayon`, `serde`), React 19 + TypeScript + Vite 6 + Zustand + Tailwind CSS v4, desktop Python CLI runners (`uvx`, `demucs`, `mt3-infer`, `adtof-pytorch`, `basic-pitch` with `onnxruntime`).

**Spec:** `docs/superpowers/specs/2026-12-26-full-free-studio-90pct-design.md`

## Global Constraints

- **100% Pure Editable MIDI:** `Full MIDI (AI Studio)` MUST produce strictly editable MIDI notes, standard MIDI CCs (`CC 11`, `CC 64`, `PitchBend`), and editable track mixer/FX parameters—never hidden audio stems.
- **Real-Time Audio Safety & Pure Rust:** Zero heap allocations, zero mutex locks, and zero `NaN`/denormal values inside the real-time `cpal` audio callback; keep the Rust audio engine 100% pure Rust (no C/C++ FFI) so future mobile export stays clean.
- **Zero-Hosting & Storage Awareness:** Curated SFZ packs download directly from upstream open-source GitHub / official releases (no self-hosted mirrors); all temp ZIP staging stays inside the user's configured Pack Storage Folder, never hardcoded `C:`.
- **Honest Readiness Badges:** Never render a green `"Ready"` / `"Installed"` badge or checkmark when any tool, AI component (`Basic Pitch`), or upgraded pack schema (`schema_version < current`) is missing or outdated.
- **Desktop/Mobile Separation:** Desktop CLI runners (`Demucs`, `YourMT3+`, `ADTOF`, `Basic Pitch`) remain gated behind `#[cfg(desktop)]` with clean fallback when offline or unavailable.
- **Windows Shell & Sandbox:** Use PowerShell 5.1 syntax (`;` and `$LASTEXITCODE`, never `&&`/`||`). Run `cargo test`, `cargo run`, and `git` writes outside the sandbox (`BypassSandbox: true`); run `pnpm build` inside the sandbox.
- **Quality Gates:** `cargo clippy --manifest-path src-tauri/Cargo.toml --offline --all-targets -- -D warnings`, `cargo test --manifest-path src-tauri/Cargo.toml --offline`, and `pnpm build` must all pass with zero warnings/errors.
- **Versioning & Commits:** Format local git commits as `v1.3.0 - (<brief explanation>)`; never push to remote unless explicitly requested by the user.

## Review Focus

1. **Silent, zero-length, or missing stem WAVs in `StemDynamicsMap`:** Calling `StemDynamicsMap::from_mix_and_stems` with an all-zero stem WAV or missing file must never emit `NaN`, divide by zero, or drop tracks—it must gracefully fall back to the `mix` envelope (pinned in Task 1).
2. **Simultaneous drop chords & octave melodies in the string splitter:** Polyphonic 4-note sustained chords and octave-doubled leads (`|start_a - start_b| <= 0.03` beats, `duration >= 0.60` beats) must route 100% to `Sustain Strings` while rapid monophonic 16th ostinatos (`duration < 0.45`) still route to `Spiccato Strings` (pinned in Task 2).
3. **Quiet solo piano/celesta songs under near-silent stem pruning:** A genuinely soft ambient/solo piano piece (where `mix` itself is quiet or `piano` carries the mix) must NOT be deleted by the `-20 dB` near-silent stem bleed gate (pinned in Task 3).
4. **Corrupt or missing v1 files during a `schema_version 1 -> 2` delta update:** If any existing v1 file is missing or truncated on disk when the user clicks Update, `install_sfz_pack_to_dir` must detect corruption and fall back to a full atomic reinstall instead of writing a broken v2 manifest (pinned in Task 7).
5. **Pitched GM Program 47 Timpani routing (`is_drum == false`):** A non-drum Timpani track (`program == 47`, `is_drum == false`, even with `preset == "drums"`) must NEVER be hijacked by `studio-drums:hard-trap` / `trap-808` and must route to `vpo3-orchestra:timpani` when installed without being classified as `SfzVoiceProfile::Drums` (pinned in Task 8).

---

## File Structure Map

| File | Responsibility |
|---|---|
| `src-tauri/src/audio/dynamics.rs` | `StemAudioProfile`, `StemDynamicsMap`, absolute/band RMS & spectral share queries |
| `src-tauri/src/midi_import.rs` | Chord-aware string splitter, `enhance_ai_midi_tracks_with_stems`, bleed gating, cross-stem arbitration, Reference Auto-Mix `suggested_fx_params`, `fuse_guitar_transcriptions`, updated `apply_installed_sfz_routing` & trap grid attraction |
| `src-tauri/src/audio/stem_midi.rs` | Tighter trap hi-hat HPF (`7.6 kHz`), adaptive hat windowing, kick-coupled snare false-hit rejection |
| `src-tauri/src/audio/sfz/voice.rs` | Raised SFZ velocity low-pass cutoff floors + high-vel drum filter bypass |
| `src-tauri/src/audio/studio_synth.rs` | Sharper built-in `Studio808Synth` trap hi-hats and clap/snare crack |
| `src-tauri/src/audio/sfz/loader.rs` | `SfzRegistry::invalidate_pack(&self, pack_id: &str)` for post-update cache eviction |
| `src-tauri/src/sfz_packs.rs` | `schema_version` (`1 -> 2`), `SfzPackStatus::UpdateAvailable`, additive delta updater, `studio-drums:hard-trap`, `meta-guitars-piano:spanish-nylon`, 5th pack `vpo3-orchestra` |
| `src-tauri/src/commands.rs` | Call `engine.sfz_registry().invalidate_pack(&pack_id)` after `sfz_pack_install` |
| `src-tauri/src/stems.rs` | `basic_pitch_ready.marker`, `uvx` Basic Pitch runner + installer step, `StemDynamicsMap` & guitar fusion in `FullMidi`, 4-stem reuse in `StemsAndMidi` |
| `src-tauri/examples/midi_studio_bench.rs` | Full-pipeline offline harness (`StemDynamicsMap`, `suggested_fx_params`, optional `basic_pitch_guitar.mid`, 5 Lean packs, pure-Rust side-by-side Original vs. Rendered metrics table) |
| `src/types/daw.ts` | `ParsedMidiTrack.suggestedFxParams?: FxParams | null`, `SfzPackStatus` `"updateAvailable"` |
| `src/lib/instruments.ts` | Map `"orchestral"` SFZ category to `"strings"` in `sfzEntryToInstrumentDef` |
| `src/store/useDawStore.ts` | Apply `parsedTrack.suggestedFxParams` when `autoApplyFx` is enabled (fallback to `buildFxParamsFromPreset`) |
| `src/components/Dock/PluginsDock.tsx` | Honest `"Update Available"` pack badge + 1-click Update; honest `"Basic Pitch Missing (Optional)"` + `"Update Engine"` on AI MIDI Engine card |
| `src/components/SongImporterModal.tsx` | Honest Basic Pitch readiness badge alongside `YourMT3+` & `Demucs` |

---

## Milestone A — Per-Stem Transcription, Bleed Gating, Reference Auto-Mix & Open SFZ Brightness

### Task 1: Per-Stem Audio Profiling & `StemDynamicsMap`

**Files:**
- Modify: `src-tauri/src/audio/dynamics.rs:95-240`
- Test: `src-tauri/src/audio/dynamics.rs` (inline `#[cfg(test)] mod tests`)

**Interfaces:**
- Consumes: `crate::audio::clips::load_wav_mono`, existing `AudioDynamicsEnvelope`
- Produces:
  - `AudioDynamicsEnvelope::p95_full(&self) -> f32`
  - `AudioDynamicsEnvelope::active_rms(&self) -> f32`
  - `AudioDynamicsEnvelope::raw_rms(&self, band: DynamicsBand, start_sec: f64, end_sec: f64) -> f32`
  - `AudioDynamicsEnvelope::band_shares(&self) -> [f32; 3]` (`[low, mid, high]` summing to `1.0` when active, `[0.33, 0.34, 0.33]` when silent)
  - `pub struct StemAudioProfile { pub envelope: AudioDynamicsEnvelope, pub active_rms: f32, pub p95_rms: f32, pub band_shares: [f32; 3] }`
  - `StemAudioProfile::from_envelope(envelope: AudioDynamicsEnvelope) -> Self`
  - `pub struct StemDynamicsMap { pub mix: AudioDynamicsEnvelope, pub stems: HashMap<String, StemAudioProfile> }`
  - `StemDynamicsMap::from_mix_only(mix: AudioDynamicsEnvelope) -> Self`
  - `StemDynamicsMap::from_mix_and_stems(mix_wav: &Path, stem_paths: &[(&str, &Path)]) -> Result<Self, String>`
  - `StemDynamicsMap::envelope_for(&self, stem: Option<&str>) -> &AudioDynamicsEnvelope`
  - `StemDynamicsMap::stem_profile(&self, stem: Option<&str>) -> Option<&StemAudioProfile>`

- [ ] **Step 1: Write the failing tests in `src-tauri/src/audio/dynamics.rs`**

Add unit tests covering active RMS, spectral band shares, and Review Focus #1 (silent/missing stem safety):

```rust
#[test]
fn stem_profile_measures_band_shares_and_active_rms() {
    let sr = 48_000u32;
    let n = sr as usize;
    let sub: Vec<f32> = (0..n)
        .map(|i| 0.5 * (2.0 * PI * 60.0 * i as f32 / sr as f32).sin())
        .collect();
    let bright: Vec<f32> = (0..n)
        .map(|i| 0.4 * (2.0 * PI * 5_000.0 * i as f32 / sr as f32).sin())
        .collect();

    let sub_env = AudioDynamicsEnvelope::from_samples(&sub, sr);
    let bright_env = AudioDynamicsEnvelope::from_samples(&bright, sr);

    assert!(sub_env.p95_full() > 0.30);
    assert!(sub_env.active_rms() > 0.30);
    assert!(sub_env.band_shares()[0] > 0.70, "60Hz should dominate Low band");
    assert!(bright_env.band_shares()[2] > 0.70, "5kHz should dominate High band");
    let sum: f32 = bright_env.band_shares().iter().sum();
    assert!((sum - 1.0).abs() < 1e-4);
}

#[test]
fn stem_dynamics_map_handles_silent_and_missing_stems_without_nan() {
    let sr = 48_000u32;
    let mix_samples: Vec<f32> = (0..sr as usize)
        .map(|i| 0.4 * (2.0 * PI * 440.0 * i as f32 / sr as f32).sin())
        .collect();
    let silent = vec![0.0f32; sr as usize];

    let mix_env = AudioDynamicsEnvelope::from_samples(&mix_samples, sr);
    let silent_profile = StemAudioProfile::from_envelope(AudioDynamicsEnvelope::from_samples(&silent, sr));
    assert_eq!(silent_profile.p95_rms, 0.0);
    assert_eq!(silent_profile.active_rms, 0.0);
    assert!(silent_profile.band_shares.iter().all(|v| v.is_finite()));

    let mut map = StemDynamicsMap::from_mix_only(mix_env);
    map.stems.insert("piano".to_string(), silent_profile);
    // Missing stem falls back to mix envelope; silent stem profile stays finite
    assert!(map.envelope_for(Some("nonexistent")).p95_full() > 0.2);
    assert!(map.envelope_for(Some("piano")).raw_rms(DynamicsBand::Mid, 0.0, 0.5).is_finite());
}
```

- [ ] **Step 2: Run test to verify it fails**

Run (with `BypassSandbox: true`):
`cargo test --manifest-path src-tauri/Cargo.toml --offline audio::dynamics::tests::stem_`
Expected: FAIL with compile errors (`StemDynamicsMap`, `StemAudioProfile`, `p95_full`, `band_shares` not found).

- [ ] **Step 3: Implement `AudioDynamicsEnvelope` accessors, `StemAudioProfile`, and `StemDynamicsMap` in `src-tauri/src/audio/dynamics.rs`**

- Compute `active_rms` as mean RMS across frames where `full[i] >= p95_full * 0.25` (falling back to `0.0` when silent).
- Compute `band_shares: [f32; 3]` from mean squared energy of `(low, mid, high)` over active frames normalized by their sum (defaulting to `[1.0/3.0; 3]` if total energy `<= 1e-12`).
- `raw_rms(&self, band, start_sec, end_sec) -> f32` returns unnormalized mean linear RMS in `[start_sec, end_sec]` (`0.0` when empty/silent, always finite).
- `StemDynamicsMap::from_mix_and_stems(mix_wav, stem_paths)` loads `mix_wav` (propagating error if mix unreadable) and best-effort loads each existing `(name, path)` into `stems` (skipping missing/corrupt stem WAVs cleanly without failing the import).
- `envelope_for(&self, stem: Option<&str>)` returns `&profile.envelope` if `stem` exists in `self.stems` and `!profile.envelope.is_silent`, else `&self.mix`.

- [ ] **Step 4: Run tests to verify pass**

Run (with `BypassSandbox: true`):
`cargo test --manifest-path src-tauri/Cargo.toml --offline audio::dynamics::tests`
Expected: PASS (all dynamics tests green).

- [ ] **Step 5: Commit**

```powershell
git add src-tauri/src/audio/dynamics.rs
git commit -m "v1.3.0 - add per-stem StemDynamicsMap audio profiling"
```

---

### Task 2: Chord-Aware `Spiccato` vs. `Sustain` String Splitter

**Files:**
- Modify: `src-tauri/src/midi_import.rs:1430-1505`
- Test: `src-tauri/src/midi_import.rs` (inline `#[cfg(test)] mod tests`)

**Interfaces:**
- Consumes: `crate::audio::analysis::TranscribedNote`
- Produces:
  - `pub fn split_spiccato_and_sustain_strings(notes: &[TranscribedNote]) -> (Vec<TranscribedNote>, Vec<TranscribedNote>)` (returns `(spiccato_notes, sustain_notes)`)

- [ ] **Step 1: Write the failing test (pinning Review Focus #2)**

Add to `src-tauri/src/midi_import.rs` tests:

```rust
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
```

- [ ] **Step 2: Run test to verify it fails**

Run (with `BypassSandbox: true`):
`cargo test --manifest-path src-tauri/Cargo.toml --offline midi_import::tests::string_splitter_keeps_simultaneous_drop_chords`
Expected: FAIL (`split_spiccato_and_sustain_strings` not found).

- [ ] **Step 3: Implement `split_spiccato_and_sustain_strings` and wire into Step 1b of `midi_import.rs`**

- Constants: `const CHORD_WINDOW_BEATS: f64 = 0.03;`.
- Sort a cloned copy by `(start_beat, pitch)`.
- For each note `n` at index `idx`:
  - Find `prev_non_chord_ioi`: scan backwards past notes with `(n.start_beat - notes[k].start_beat).abs() <= CHORD_WINDOW_BEATS` (default `1.0` if none).
  - Find `next_non_chord_ioi`: scan forwards past notes with `(notes[k].start_beat - n.start_beat).abs() <= CHORD_WINDOW_BEATS` (default `1.0` if none).
  - `non_chord_min_ioi = prev_non_chord_ioi.min(next_non_chord_ioi)`.
  - Classification:
    - `n.duration_beats >= 0.60` → `sustain_notes`
    - `n.duration_beats < 0.45` → `spiccato_notes`
    - Otherwise (`0.45..0.60`) → `spiccato_notes` if `non_chord_min_ioi < 0.35`, else `sustain_notes`.
- Replace the inline loop in `enhance_ai_midi_tracks_with_key` (Step 1b) with a call to `split_spiccato_and_sustain_strings(&base_str.notes)`.

- [ ] **Step 4: Run tests to verify pass**

Run (with `BypassSandbox: true`):
`cargo test --manifest-path src-tauri/Cargo.toml --offline midi_import::tests`
Expected: PASS.

- [ ] **Step 5: Commit**

```powershell
git add src-tauri/src/midi_import.rs
git commit -m "v1.3.0 - fix chord-aware Spiccato vs Sustain string splitter"
```

---

### Task 3: Per-Stem Bleed Gating, Cross-Stem Arbitration & Intro Plucked Riff Rescue

**Files:**
- Modify: `src-tauri/src/midi_import.rs:385-415` (`ParsedMidiTrack` fields), `src-tauri/src/midi_import.rs:1280-1760` (`enhance_ai_midi_tracks_with_stems`)
- Modify: `src-tauri/src/stems.rs` & `src-tauri/examples/midi_studio_bench.rs` (initialize new `source_stem: None` and `suggested_fx_params: None` fields on existing struct literals)
- Test: `src-tauri/src/midi_import.rs` (inline `#[cfg(test)] mod tests`)

**Interfaces:**
- Consumes: `StemDynamicsMap`, `StemAudioProfile`, `AudioDynamicsEnvelope::{p95_full, raw_rms, normalized_rms}`, `split_spiccato_and_sustain_strings`
- Produces:
  - `ParsedMidiTrack` gains `#[serde(skip)] pub source_stem: Option<String>` and `#[serde(default)] pub suggested_fx_params: Option<FxParams>`
  - `pub fn enhance_ai_midi_tracks_with_stems(tracks: Vec<ParsedMidiTrack>, stem_map: &StemDynamicsMap, bpm: f32, first_downbeat_sec: f64, detected_key: Option<&str>) -> Vec<ParsedMidiTrack>`
  - `enhance_ai_midi_tracks_with_key` delegates to `enhance_ai_midi_tracks_with_stems` with `StemDynamicsMap::from_mix_only(envelope.clone())`

- [ ] **Step 1: Write the failing tests (including Review Focus #3)**

Add 3 targeted unit tests in `src-tauri/src/midi_import.rs`:
1. `per_stem_bleed_gate_prunes_noise_floor_piano_and_verse_brass_but_keeps_drop_brass`:
   - Build a 4-second synthetic `StemDynamicsMap` where `mix` is loud (`0.40` amp) in `0..4s`, `piano` is noise-floor (`0.015` amp, >20 dB below mix), and `other` is quiet bleed (`0.04` amp) in `0..2s` then surges (`0.35` amp) in `2..4s`.
   - Pass a `piano` track (`source_stem: Some("piano")`) with notes at `0.5s, 1.0s, 2.5s` and a `brass` track (`source_stem: Some("other")`) with notes at `0.5s` (verse bleed) and `2.5s` (drop).
   - Assert `piano` track is pruned (`0` notes), verse brass note at `0.5s` is pruned, and drop brass note at `2.5s` survives.
2. `quiet_solo_piano_song_is_not_pruned_by_bleed_gate` *(Review Focus #3)*:
   - Build `StemDynamicsMap` where `mix` and `piano` both have the same soft ambient level (`0.05` amp).
   - Pass a `piano` track (`source_stem: Some("piano")`) with 12 notes.
   - Assert all 12 notes survive (`piano` track is NOT pruned).
3. `cross_stem_arbitration_deduplicates_guitar_bleed_and_rescues_intro_pluck`:
   - Build `StemDynamicsMap` where `0..2s` is quiet intro (`mix=0.08`, `guitar=0.002`, `other=0.075`) and `2..4s` is verse (`mix=0.35`, `guitar=0.22`, `other=0.08`).
   - Pass a `Nylon Guitar` track (`source_stem: Some("guitar")`) with verse notes at `2.0..3.5s` and an `other` track (`source_stem: Some("other")`, program `48`) with a fast monophonic plucked arpeggio in intro `0.2..1.6s` (IOI `0.25` beats) plus duplicate verse notes overlapping the guitar notes within `±20 ms`.
   - Assert intro arpeggio notes are rescued onto the `Nylon Guitar` track, and duplicate verse `other` notes are dropped while `Nylon Guitar` keeps its verse notes.

- [ ] **Step 2: Run tests to verify failure**

Run (with `BypassSandbox: true`):
`cargo test --manifest-path src-tauri/Cargo.toml --offline midi_import::tests::per_stem_bleed_gate`
Expected: FAIL (`enhance_ai_midi_tracks_with_stems`, `source_stem`, `suggested_fx_params` not found).

- [ ] **Step 3: Implement `source_stem`, `suggested_fx_params`, and `enhance_ai_midi_tracks_with_stems` in `src-tauri/src/midi_import.rs`**

- Add `#[serde(skip)] pub source_stem: Option<String>` and `#[serde(default)] pub suggested_fx_params: Option<FxParams>` to `ParsedMidiTrack`, updating struct literals in `midi_import.rs`, `stems.rs`, and `midi_studio_bench.rs`. Preserve `source_stem` across Step 1 merging and Step 1b Spiccato/Sustain splitting (propagating `base_str.source_stem.clone()` to both split tracks).
- Before velocity shaping, run the 3-stage bleed filter when `stem_map.stems` contains `tr.source_stem`:
  1. **Near-Silent Stem Pruning:** If `stem.p95_rms < mix_p95 * 0.10` (`-20 dB`), retain only notes where `mix_local_rms < mix_p95 * 0.25` (real quiet ambient intro/outro).
  2. **Per-Note Stem Energy Gate:**
     - For melodic notes, query `stem_local = stem.envelope.raw_rms(DynamicsBand::Full, t - 0.03, t + 0.07)` and `mix_local = stem_map.mix.raw_rms(DynamicsBand::Full, t - 0.03, t + 0.07)`.
     - Drop note if `stem_local < stem.p95_rms * 0.22 && stem_local < mix_p95 * 0.14` unless `mix_local < mix_p95 * 0.30`.
     - For `tr.preset == "brass"`, require `stem_local >= stem.p95_rms * 0.45` (eliminates stray mid-verse horn hallucinations while keeping drop brass stabs/swells).
     - For `tr.preset == "bass"` (`808 Sub Bass`), when `bass` stem profile exists, drop notes where `stem.envelope.raw_rms(DynamicsBand::Low, t - 0.03, t + 0.08) < stem.p95_rms * 0.26 && mix_local < mix_p95 * 0.35` (gates ambient intro sub mud).
  3. **Cross-Stem Arbitration (`guitar` vs. `other`) & Intro Plucked Riff Rescue:**
     - Run before humanization when both a `guitar`-stem track and `other`-stem melodic tracks exist.
     - **Intro Plucked Riff Rescue:** Identify notes in `other`-stem string/pluck tracks landing where `mix_local < mix_p95 * 0.45` AND `guitar_local < guitar.p95_rms * 0.15` AND local phrasing is a fast monophonic arpeggio (`<= 1` simultaneous voice within `0.03` beats, `non_chord_min_ioi < 0.32` beats, `>= 4` consecutive notes). Move those notes to the primary `Nylon Guitar` track.
     - **Overlap Deduplication:** Whenever a `guitar` note and an `other` note overlap within `±45 ms` at the same pitch or octave-equivalent pitch class (`p1 % 12 == p2 % 12`), compare local mid+high linear RMS (`raw_rms(Mid) + raw_rms(High)`) of `guitar` (`* 1.15` preference margin) vs `other` and drop the weaker duplicate.
- Drive `shape_note_velocity` and `generate_cc11_expression_curve` from `stem_map.envelope_for(tr.source_stem.as_deref())`, clamping velocity ceiling gently when `stem_local / mix_p95` is quiet so quiet verses stay intimate and drops surge naturally.

- [ ] **Step 4: Run tests to verify pass**

Run (with `BypassSandbox: true`):
`cargo test --manifest-path src-tauri/Cargo.toml --offline midi_import::tests`
Expected: PASS (all existing + 3 new tests green).

- [ ] **Step 5: Commit**

```powershell
git add src-tauri/src/midi_import.rs src-tauri/src/stems.rs src-tauri/examples/midi_studio_bench.rs
git commit -m "v1.3.0 - add per-stem bleed gating, guitar/other arbitration, and intro riff rescue"
```

---

### Task 4: Reference-Matched Editable Auto-Mix (`suggested_fx_params` + Frontend Wiring)

**Files:**
- Modify: `src-tauri/src/midi_import.rs` (add `build_base_fx_params`, `compute_reference_auto_mix`, wire at end of `enhance_ai_midi_tracks_with_stems`)
- Modify: `src/types/daw.ts:472-490` (`ParsedMidiTrack`)
- Modify: `src/store/useDawStore.ts:1645-1660` & `src/store/useDawStore.ts:1755-1770` (`importSongStems` & `importMidiFile`)
- Test: `src-tauri/src/midi_import.rs` (inline `#[cfg(test)] mod tests`)

**Interfaces:**
- Consumes: `crate::audio::fx::{FxEffectType, FxParams, FxSlot}`, `StemDynamicsMap`
- Produces:
  - `pub fn build_base_fx_params(preset_id: &str) -> FxParams`
  - `pub fn compute_reference_auto_mix(track: &mut ParsedMidiTrack, stem_map: &StemDynamicsMap, is_808_sub: bool)`
  - `ParsedMidiTrack.suggestedFxParams?: FxParams | null` in TypeScript

- [ ] **Step 1: Write the failing test in `src-tauri/src/midi_import.rs`**

Add a small `#[cfg(test)]` helper `fn make_test_track(name: &str, preset: &str, is_drum: bool, bank: u16, program: u8, source_stem: Option<&str>, fx_preset: Option<&str>) -> ParsedMidiTrack` (reused in Task 8) and this test:

```rust
#[test]
fn reference_auto_mix_populates_bounded_eq3_reverb_and_caps_808_sub() {
    let sr = 48_000u32;
    let n = sr as usize;
    let mix: Vec<f32> = (0..n)
        .map(|i| 0.35 * (2.0 * PI * 300.0 * i as f32 / sr as f32).sin())
        .collect();
    let bright_gtr: Vec<f32> = (0..n)
        .map(|i| 0.25 * (2.0 * PI * 4_500.0 * i as f32 / sr as f32).sin())
        .collect();
    let loud_sub: Vec<f32> = (0..n)
        .map(|i| 0.65 * (2.0 * PI * 50.0 * i as f32 / sr as f32).sin())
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
```

- [ ] **Step 2: Run test to verify it fails**

Run (with `BypassSandbox: true`):
`cargo test --manifest-path src-tauri/Cargo.toml --offline midi_import::tests::reference_auto_mix`
Expected: FAIL (`compute_reference_auto_mix` not found).

- [ ] **Step 3: Implement `build_base_fx_params` & `compute_reference_auto_mix` in Rust and wire TypeScript/Zustand**

- In `src-tauri/src/midi_import.rs`:
  - `build_base_fx_params(preset_id)` constructs the curated slot chains matching `src/lib/fxCatalog.ts` (`trap-808-drums`, `cinematic-drums`, `sub-bass-glue`, `nylon-oud-pluck`, `orchestral-staccato`, `cinematic-strings`, `epic-brass`, `warm-piano-hall`, `lush-synth-space`).
  - `compute_reference_auto_mix(track, stem_map, is_808_sub)`:
    - Starts from `build_base_fx_params(track.suggested_fx_preset.as_deref().unwrap_or(""))`, ensuring an `Eq3` slot exists (inserted first if absent).
    - Adjusts `track.default_volume` from `(stem.active_rms / mix.active_rms)` mapped smoothly into `52..=92` (for `is_808_sub`, capped at `52..=72`, with `Eq3` low shelf controlled `42..=48` and low-mid harmonic warmth `54..=58` so sub doesn't drown mids/highs).
    - Compares `stem.band_shares` `[low, mid, high]` against canonical family baselines (e.g., guitar `[0.12, 0.58, 0.30]`, strings `[0.16, 0.60, 0.24]`, brass `[0.22, 0.62, 0.16]`, drums `[0.42, 0.34, 0.24]`, piano `[0.20, 0.58, 0.22]`) and nudges `Eq3` `(param1, param2, param3)` proportionally, strictly clamped to `32..=68`.
    - Bounds `Reverb` slot `mix` by role: plucked guitar `12..=18`, Sustain Strings & Brass `36..=46`, trap drums `16..=22`, Spiccato Strings `26..=34`.
    - Sets `track.suggested_fx_params = Some(fx)`.
  - Call `compute_reference_auto_mix` for every track at the end of `enhance_ai_midi_tracks_with_stems`.
- In `src/types/daw.ts`: add `suggestedFxParams?: FxParams | null;` to `ParsedMidiTrack`.
- In `src/store/useDawStore.ts`: in both `importSongStems` and `importMidiFile`, resolve track `fx` as:
  `autoApplyFx ? (parsedTrack.suggestedFxParams ?? (parsedTrack.suggestedFxPreset ? buildFxParamsFromPreset(parsedTrack.suggestedFxPreset) : null) ?? { ...DEFAULT_FX }) : { ...DEFAULT_FX }`.

- [ ] **Step 4: Run Rust tests and frontend build to verify pass**

Run (with `BypassSandbox: true`):
`cargo test --manifest-path src-tauri/Cargo.toml --offline midi_import::tests`
Run (sandboxed):
`pnpm build`
Expected: Both PASS with zero errors.

- [ ] **Step 5: Commit**

```powershell
git add src-tauri/src/midi_import.rs src/types/daw.ts src/store/useDawStore.ts
git commit -m "v1.3.0 - add reference-matched editable Auto-Mix FX generation"
```

---

### Task 5: Tighter Trap Drum Tracking & Open SFZ Velocity Filter / `Studio808Synth` Polish

**Files:**
- Modify: `src-tauri/src/audio/stem_midi.rs:190-330`
- Modify: `src-tauri/src/midi_import.rs:2065-2105` (`fuse_hybrid_drums`)
- Modify: `src-tauri/src/audio/sfz/voice.rs:682-715`
- Modify: `src-tauri/src/audio/studio_synth.rs:265-295, 575-625`
- Test: `src-tauri/src/audio/stem_midi.rs`, `src-tauri/src/audio/sfz/voice.rs`

**Interfaces:**
- Consumes: `transcribe_drum_stem_hybrid`, `fuse_hybrid_drums`, `SfzEngine`, `Studio808Synth`
- Produces:
  - Helper `pub(crate) fn compute_voice_cutoff_hz(profile: SfzVoiceProfile, velocity_norm: f32, cc_expr: f32, explicit_sfz_cutoff: Option<f32>, sr: f32) -> f32` in `sfz/voice.rs` (directly unit-testable)
  - Cleaner kick/snare/hat isolation in `stem_midi.rs` & soft `±22 ms` / `65%` pocket attraction in `fuse_hybrid_drums`

- [ ] **Step 1: Write the failing tests**

1. In `src-tauri/src/audio/sfz/voice.rs` tests:
```rust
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
```
2. In `src-tauri/src/audio/stem_midi.rs` tests:
   - `kick_transient_alone_does_not_spawn_false_snare`: Synthesize 4 pure punchy kicks (with 160 Hz click) and assert `snare_clap_count == 0` while `kick_count >= 4`.

- [ ] **Step 2: Run tests to verify failure**

Run (with `BypassSandbox: true`):
`cargo test --manifest-path src-tauri/Cargo.toml --offline velocity_filter_preserves_high_frequency_air`
Expected: FAIL (`compute_voice_cutoff_hz` not found).

- [ ] **Step 3: Implement the four DSP/tracking upgrades**

- `src-tauri/src/audio/stem_midi.rs`:
  - Raise `hat_hp` from `6_800.0` to `7_600.0` Hz.
  - Add 2-second local window adaptation in `pick_band_onsets` (or a `pick_hat_onsets_adaptive` helper) so steady verse 8th/16th hats track cleanly across quiet verses and loud drops without double-triggering on snare transients.
  - Suppress detected snare hits that land within `±20 ms` (`±4` frames at 5 ms hop) of a detected kick frame unless `snare_snap_rms` (`2.5–6 kHz`) at that frame exceeds `kick_rms[frame] * 0.65`.
- `src-tauri/src/midi_import.rs` (`fuse_hybrid_drums`):
  - Replace the broad `0.11`-beat pull with soft rhythmic pocket attraction when `is_electronic_trap`: pull hits within `±22 ms` (`0.022 * bps`) by `65%` toward the nearest 1/16th grid (`0.25` beats), or nearest 1/32nd grid (`0.125` beats) for rapid hi-hat rolls (adjacent hat IOI `< 0.19` beats).
- `src-tauri/src/audio/sfz/voice.rs`:
  - Extract `compute_voice_cutoff_hz` with the raised floors:
    - `StringsSustain`: `(4_500.0, 20_000.0)`
    - `StringsSpiccato`: `(5_500.0, 20_000.0)`
    - `PluckedGuitar`: `(5_500.0, 20_000.0)`
    - `Brass`: `(3_500.0, 18_000.0)`
    - `Piano`: `(4_000.0, 20_000.0)`
    - `Drums`: `(8_500.0, 20_000.0)` — and when `velocity_norm >= 0.75` and `explicit_sfz_cutoff.is_none()`, return `sr * 0.45` (bypass LP filter completely).
    - `Generic`: `(5_000.0, 20_000.0)`
  - When `explicit_sfz_cutoff` is `Some(sfz_fc)`, apply `cutoff = cutoff.min(sfz_fc)` clamped to `200.0..=sr * 0.45`.
- `src-tauri/src/audio/studio_synth.rs`:
  - Raise closed hat HPF (`8_800.0 + variation * 350.0`), widen closed hat brightness (`lp_l` coeff `0.85` instead of `0.65`) and crisp `0.014..0.036s` decay (`trap_drum_duration_sec` `0.055`), boost closed/open hat output slightly (`0.16` / `0.17`), and crisp up clap/snare transient crack (`2_600 Hz` snare HPF, `2_000 Hz` clap HPF, `lp_l` coeff `0.78`).

- [ ] **Step 4: Run tests to verify pass**

Run (with `BypassSandbox: true`):
`cargo test --manifest-path src-tauri/Cargo.toml --offline audio::sfz::voice::tests`
`cargo test --manifest-path src-tauri/Cargo.toml --offline audio::stem_midi::tests`
`cargo test --manifest-path src-tauri/Cargo.toml --offline midi_import::tests`
Expected: PASS across all 3 modules.

- [ ] **Step 5: Commit**

```powershell
git add src-tauri/src/audio/stem_midi.rs src-tauri/src/midi_import.rs src-tauri/src/audio/sfz/voice.rs src-tauri/src/audio/studio_synth.rs
git commit -m "v1.3.0 - tighten trap drum tracking and open SFZ velocity brightness"
```

---

### Task 6: Milestone A Benchmark Upgrade & Empirical Gate Verification

**Files:**
- Modify: `src-tauri/examples/midi_studio_bench.rs`

**Interfaces:**
- Consumes: `StemDynamicsMap`, `enhance_ai_midi_tracks_with_stems`, `ParsedMidiTrack::{source_stem, suggested_fx_params}`
- Produces: Pure-Rust side-by-side **Original vs. Rendered** 5-band spectral `%` + Intro/Verse 1/Drop 1 RMS delta report inside `midi_studio_bench`

- [ ] **Step 1: Update `src-tauri/examples/midi_studio_bench.rs`**

- Tag `source_stem: Some(stem_kind.to_string())` on drums, bass, guitar, piano, other, and vocals tracks.
- Build `StemDynamicsMap::from_mix_and_stems(&mix_wav, &[("drums", ...), ("bass", ...), ("guitar", ...), ("piano", ...), ("other", ...), ("vocals", ...)])` and call `enhance_ai_midi_tracks_with_stems`.
- In `MixdownTrack`, use `tr.suggested_fx_params.clone().unwrap_or_else(|| fx_from_preset_id(tr.suggested_fx_preset.as_deref()))`.
- Extend `print_audio_gates(&out_wav, &mix_wav, drum_hits_0_15s)` to compute 5-band spectral `%` (`Sub`, `Low`, `LowMid`, `Mid`, `High`) and sectional RMS dBFS (`Intro 0-15s`, `Verse1 16-33s`, `Drop1 48-78s`) for **both** `mix_wav` (Original) and `out_wav` (Rendered) and print a side-by-side comparison table.

- [ ] **Step 2: Run Milestone A benchmark on the cached test track & check gates**

Run (with `BypassSandbox: true`):
```powershell
cargo run --manifest-path src-tauri/Cargo.toml --release --offline --example midi_studio_bench -- "C:\Users\jairu\.gemini\antigravity\brain\a0000e88-c0fc-4c6c-ab22-1c81c0566056\scratch\bench\demucs_out\htdemucs_6s\input_48k" "C:\Users\jairu\.gemini\antigravity\brain\a0000e88-c0fc-4c6c-ab22-1c81c0566056\scratch\bench\input_48k.wav" "C:\Users\jairu\AppData\Roaming\com.projectharp.studio\soundfonts\MuseScore_General.sf2" "d:\Antigravity\project-harp\.superpowers\sdd\out_milestone_a" --sfz-dir "d:\Antigravity\project-harp\.superpowers\sdd\bench_packs"
```
Verify **all Milestone A gates** from stdout & `tracks_summary.json`:
- `Sustain Strings` has `drop_1_notes >= 40`
- Verse 1 `Spiccato Strings` notes drop sharply vs `v1.2.0` (`174`) and Verse 1 `Brass` has `verse_1_notes == 0`
- `drum_hits_0_15s == 0`, `NaNs == 0`, `Peak <= -1.0 dBFS`
- `Sub(0-80Hz)` drops from `74.3%` into `~50–64%` and `Mid`/`High` rise toward the original test track.
*(If any gate misses, tune thresholds in Tasks 3–5, keep all unit tests green, and re-run until every Milestone A gate passes.)*

- [ ] **Step 3: Commit Milestone A benchmark harness**

```powershell
git add src-tauri/examples/midi_studio_bench.rs
git commit -m "v1.3.0 - upgrade midi_studio_bench with per-stem Auto-Mix and original A/B metrics"
```

---

## Milestone B — Upgraded Direct-Upstream Packs (5-Card Layout), Basic Pitch Guitar & Final A/B Verification

### Task 7: Live Upstream Verification & Pack Schema `v1 -> v2` Additive Delta Engine

**Files:**
- Modify: `src-tauri/src/audio/sfz/loader.rs:145-165` (`SfzRegistry::invalidate_pack`)
- Modify: `src-tauri/src/sfz_packs.rs:25-170, 560-715, 1185-1460`
- Modify: `src-tauri/src/commands.rs:480-495` (`sfz_pack_install` cache eviction)
- Test: `src-tauri/src/sfz_packs.rs`, `src-tauri/src/audio/sfz/loader.rs`

**Interfaces:**
- Consumes: `SfzRegistry`, `verify_pack_manifest`
- Produces:
  - `SfzRegistry::invalidate_pack(&self, pack_id: &str) -> usize` (removes all cached keys starting with `"{pack_id}:"`)
  - `SfzPackStatus::UpdateAvailable`
  - `InstalledManifest { pack_id, quality, #[serde(default = "default_schema_v1")] schema_version: u32, files }`
  - `CuratedPackDef::current_schema_version: u32`
  - `can_apply_delta_update(pack_dir: &Path, target_quality: SfzPackQuality, target_schema: u32) -> Option<InstalledManifest>` (returns `Some(manifest)` iff `verify_pack_manifest` succeeds with all v1 files intact, `manifest.quality == target_quality`, and `manifest.schema_version < target_schema`)

- [ ] **Step 1: Verify live upstream GitHub file trees before coding manifests**

Run (with `BypassSandbox: true`, read-only GitHub API / `curl` checks):
- Inspect `https://api.github.com/repos/Boochi44/free-drum-samples/contents/01-hard-trap`
- Inspect `https://api.github.com/repos/freepats/spanish-classical-guitar/contents`
- Inspect `https://api.github.com/repos/atsushieno/aap-sfz-vpo3/contents` and `https://api.github.com/repos/studiorack/virtual-playing-orchestra/contents`
Record exact verified filenames/paths for Task 8 (selecting `atsushieno/aap-sfz-vpo3` or `studiorack/virtual-playing-orchestra` raw FLAC/WAV paths if loose files exist, or confirming the Archive.org/official VPO 3 ZIP fallback URLs).

- [ ] **Step 2: Write the failing tests (including Review Focus #4)**

In `src-tauri/src/sfz_packs.rs` tests:
```rust
#[test]
fn v1_manifest_reports_update_available_keeps_v1_voices_and_detects_corrupt_delta_fallback() {
    let storage = tempfile_dir("sfz_schema_v2");
    let pack_dir = storage.join("studio-drums");
    std::fs::create_dir_all(pack_dir.join("samples/trap-808")).unwrap();
    write_test_wav(&pack_dir.join("samples/trap-808/kick.wav"), 44_100, 1, 256);
    std::fs::write(pack_dir.join("harp_trap_808.sfz"), "<region> key=36 sample=samples/trap-808/kick.wav\n").unwrap();
    let k_len = std::fs::metadata(pack_dir.join("samples/trap-808/kick.wav")).unwrap().len();
    let s_len = std::fs::metadata(pack_dir.join("harp_trap_808.sfz")).unwrap().len();
    // Legacy v1 manifest without `schema_version` field
    let v1_json = format!(
        r#"{{"pack_id":"studio-drums","quality":"lean","files":[["harp_trap_808.sfz",{s_len}],["samples/trap-808/kick.wav",{k_len}]]}}"#
    );
    std::fs::write(pack_dir.join("pack_manifest.json"), v1_json).unwrap();

    let listed = list_sfz_packs_in_dir(&storage);
    let drums = listed.iter().find(|p| p.id == "studio-drums").unwrap();
    assert_eq!(drums.status, SfzPackStatus::UpdateAvailable);
    // Existing v1 voice still playable; missing v2 voice NOT advertised
    let ids = list_installed_sfz_instrument_ids(&storage);
    assert!(ids.contains("studio-drums:trap-808"));
    assert!(!ids.contains("studio-drums:hard-trap"));
    assert!(can_apply_delta_update(&pack_dir, SfzPackQuality::Lean, 2).is_some());

    // Review Focus #4: corrupt/delete a v1 sample -> delta must return None (forces full atomic reinstall)
    std::fs::remove_file(pack_dir.join("samples/trap-808/kick.wav")).unwrap();
    assert!(can_apply_delta_update(&pack_dir, SfzPackQuality::Lean, 2).is_none());
    let listed_after = list_sfz_packs_in_dir(&storage);
    let drums_after = listed_after.iter().find(|p| p.id == "studio-drums").unwrap();
    assert_eq!(drums_after.status, SfzPackStatus::Corrupt);
    let _ = std::fs::remove_dir_all(&storage);
}
```
And in `src-tauri/src/audio/sfz/loader.rs`: add a unit test confirming `SfzRegistry::invalidate_pack("studio-drums")` evicts `studio-drums:*` while leaving other packs cached.

- [ ] **Step 3: Run tests to verify failure**

Run (with `BypassSandbox: true`):
`cargo test --manifest-path src-tauri/Cargo.toml --offline v1_manifest_reports_update_available`
Expected: FAIL (`UpdateAvailable` / `can_apply_delta_update` not found).

- [ ] **Step 4: Implement schema versioning, delta eligibility check, and `SfzRegistry::invalidate_pack`**

- `src-tauri/src/audio/sfz/loader.rs`: implement `pub fn invalidate_pack(&self, pack_id: &str) -> usize`.
- `src-tauri/src/sfz_packs.rs`:
  - Add `SfzPackStatus::UpdateAvailable`.
  - Add `#[serde(default = "default_schema_v1")] schema_version: u32` to `InstalledManifest` and `current_schema_version: u32` to `CuratedPackDef` (`2` for `studio-drums` and `meta-guitars-piano`; `1` for the other packs).
  - In `list_sfz_packs_in_dir`: when `verify_pack_manifest` succeeds and `instruments` is non-empty, set `status = if manifest.schema_version < def.current_schema_version { SfzPackStatus::UpdateAvailable } else { SfzPackStatus::Installed }`.
  - In `list_installed_sfz_instruments_in_dir`: accept `matches!(p.status, SfzPackStatus::Installed | SfzPackStatus::UpdateAvailable)` (every entry in `curated_instruments_for_dir` already checks `sfz.is_file()`, so only on-disk voices are returned).
  - Implement `can_apply_delta_update` and update `install_sfz_pack_to_dir` to support additive delta staging (copying delta files into `final_dir` and rewriting `pack_manifest.json` with `schema_version = def.current_schema_version`) when eligible, or falling back cleanly to full atomic staging + rename.
- `src-tauri/src/commands.rs`: in `sfz_pack_install`, inject `engine: State<'_, AudioEngine>` and call `engine.sfz_registry().invalidate_pack(&pack_id)` after successful install/update.

- [ ] **Step 5: Run tests to verify pass**

Run (with `BypassSandbox: true`):
`cargo test --manifest-path src-tauri/Cargo.toml --offline sfz_packs::tests`
`cargo test --manifest-path src-tauri/Cargo.toml --offline audio::sfz::loader::tests`
Expected: PASS.

- [ ] **Step 6: Commit**

```powershell
git add src-tauri/src/audio/sfz/loader.rs src-tauri/src/sfz_packs.rs src-tauri/src/commands.rs
git commit -m "v1.3.0 - add SFZ pack schema_version v2 status, delta updater, and cache eviction"
```

---

### Task 8: Curated Pack Additions (`hard-trap`, `spanish-nylon`, `vpo3-orchestra`) & Smart Auto-Routing

**Files:**
- Modify: `src-tauri/src/sfz_packs.rs` (`CURATED_PACKS`, `curated_instruments_for_dir`, `generate_hard_trap_sfz`, download/delta branches for `studio-drums`, `meta-guitars-piano`, `vpo3-orchestra`)
- Modify: `src-tauri/src/midi_import.rs:2125-2210` (`apply_installed_sfz_routing`)
- Modify: `src/lib/instruments.ts:710-735` (`sfzEntryToInstrumentDef`)
- Test: `src-tauri/src/sfz_packs.rs`, `src-tauri/src/midi_import.rs`, `src-tauri/src/audio/sfz/loader.rs`

**Interfaces:**
- Consumes: Task 7 schema/delta engine + live verified upstream URLs from Task 7 Step 1
- Produces:
  - 5 curated packs in `CURATED_PACKS`: `vpo3-orchestra`, `vsco2-orchestra`, `meta-guitars-piano`, `salamander-grand`, `studio-drums`
  - New SFZ IDs: `studio-drums:hard-trap`, `meta-guitars-piano:spanish-nylon`, `vpo3-orchestra:strings-sustain`, `vpo3-orchestra:strings-spiccato`, `vpo3-orchestra:brass-section`, `vpo3-orchestra:timpani`
  - `pub fn generate_hard_trap_sfz(files: &HashMap<String, String>) -> Result<String, String>`
  - Updated `apply_installed_sfz_routing` (checks `tr.is_drum`, routes Timpani & prioritizes VPO 3 / Hard Trap / Spanish Nylon)

- [ ] **Step 1: Write the failing tests (including Review Focus #5)**

1. In `src-tauri/src/midi_import.rs` tests:
```rust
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
```
2. In `src-tauri/src/audio/sfz/loader.rs` tests: assert `infer_voice_profile("vpo3-orchestra:timpani", "Orchestral Timpani (VPO 3)", Path::new("harp_vpo3_timpani.sfz"), &[]) != SfzVoiceProfile::Drums`.
3. In `src-tauri/src/sfz_packs.rs` tests: assert `CURATED_PACKS.len() == 5`, `generate_hard_trap_sfz` contains `off_by=1`, `key=36`, `key=39`, `key=42`, `key=46`, and `curated_instruments_for_dir("vpo3-orchestra", ...)` returns `vpo3-orchestra:timpani` with `is_drum == false`, `category == "orchestral"`, `fallback_program == 47`.

- [ ] **Step 2: Run tests to verify failure**

Run (with `BypassSandbox: true`):
`cargo test --manifest-path src-tauri/Cargo.toml --offline sfz_routing_prioritizes_vpo3_hard_trap`
Expected: FAIL (currently routes drums to `trap-808`, Timpani to `trap-808`, strings to `vsco2-orchestra`, guitar to `nylon-guitar`).

- [ ] **Step 3: Implement pack definitions, downloaders/delta installers, routing, and frontend category map**

- `src-tauri/src/sfz_packs.rs`:
  - Update `CURATED_PACKS` to the 5 cards (`vpo3-orchestra`, `vsco2-orchestra`, `meta-guitars-piano` v2, `salamander-grand`, `studio-drums` v2) with accurate descriptions and approximate sizes.
  - `studio-drums` (v2): add `download_hard_trap_delta` fetching verified CC0 files from `Boochi44/free-drum-samples` (`01-hard-trap/`) + writing `harp_hard_trap.sfz` via `generate_hard_trap_sfz`; expose `studio-drums:hard-trap` in `curated_instruments_for_dir`.
  - `meta-guitars-piano` (v2): add `download_spanish_nylon_delta` fetching verified CC0 SFZ + FLAC samples from `freepats/spanish-classical-guitar` into `spanish-nylon/`; expose `meta-guitars-piano:spanish-nylon` in `curated_instruments_for_dir`.
  - `vpo3-orchestra` (v1):
    - Primary Lean path: fetch cherry-picked Strings Sustain, Strings Spiccato/Staccato, Brass Section, and Timpani `.sfz` + `.flac`/`.wav` via `download_raw_manifest` from the verified GitHub tree (`atsushieno/aap-sfz-vpo3` / `studiorack/virtual-playing-orchestra`), generating wrapper SFZs (`harp_vpo3_strings_sustain.sfz`, `harp_vpo3_strings_spiccato.sfz`, `harp_vpo3_brass_section.sfz`, `harp_vpo3_timpani.sfz`).
    - Deterministic ZIP fallback (and Full quality): stream official/Archive.org Wave + Standard Scripts ZIPs into `stage_dir` (inside user's configured Pack Storage Folder — never `C:`), extract the Lean subset (or Full library), generate wrapper SFZs, and delete ZIPs immediately.
    - Expose `vpo3-orchestra:strings-sustain`, `vpo3-orchestra:strings-spiccato`, `vpo3-orchestra:brass-section`, and `vpo3-orchestra:timpani` (`is_drum: false`, `category: "orchestral"`, `fallback_bank: 0`, `fallback_program: 47`).
- `src-tauri/src/midi_import.rs` (`apply_installed_sfz_routing`):
  - Check `if tr.is_drum { ... }` FIRST (instead of matching `tr.preset == "drums"`), routing trap drums `hard-trap -> trap-808 -> Studio808Synth` and acoustic drums `acoustic-kit -> hard-trap -> .sf2`.
  - For `!tr.is_drum && tr.program == 47`: route to `vpo3-orchestra:timpani` if installed.
  - Prioritize `vpo3-orchestra` over `vsco2-orchestra` for Sustain Strings, Spiccato Strings, and Brass; prioritize `meta-guitars-piano:spanish-nylon` over `nylon-guitar` for GM `24`, and `steel-guitar` over `spanish-nylon` for GM `25`.
- `src/lib/instruments.ts`: add `orchestral: "strings",` to `catMap` in `sfzEntryToInstrumentDef`.

- [ ] **Step 4: Run tests & frontend build to verify pass**

Run (with `BypassSandbox: true`):
`cargo test --manifest-path src-tauri/Cargo.toml --offline sfz_packs::tests`
`cargo test --manifest-path src-tauri/Cargo.toml --offline midi_import::tests::sfz_routing`
`cargo test --manifest-path src-tauri/Cargo.toml --offline audio::sfz::loader::tests`
Run (sandboxed):
`pnpm build`
Expected: All PASS.

- [ ] **Step 5: Commit**

```powershell
git add src-tauri/src/sfz_packs.rs src-tauri/src/midi_import.rs src/lib/instruments.ts
git commit -m "v1.3.0 - add VPO 3 pack, Hard Trap kit, Spanish Nylon guitar, and smart SFZ routing"
```

---

### Task 9: Spotify Basic Pitch (ONNX via `uvx`), Guitar Fusion & `StemsAndMidi` Upgrade

**Files:**
- Modify: `src-tauri/src/midi_import.rs` (`fuse_guitar_transcriptions`)
- Modify: `src-tauri/src/stems.rs:60-75, 1185-1240, 1345-1390, 2600-3460, 3850-3930`
- Test: `src-tauri/src/midi_import.rs`, `src-tauri/src/stems.rs`

**Interfaces:**
- Consumes: `StemDynamicsMap`, `enhance_ai_midi_tracks_with_stems`, `apply_installed_sfz_routing`
- Produces:
  - `pub fn fuse_guitar_transcriptions(yourmt3_tracks: Vec<ParsedMidiTrack>, basic_pitch_tracks: &[ParsedMidiTrack], bpm: f32) -> Vec<ParsedMidiTrack>` (`midi_import.rs`)
  - `pub fn has_basic_pitch_marker(models_dir: &Path) -> bool` (`stems.rs`)
  - `pub fn build_basic_pitch_uvx_args() -> Vec<String>` (`stems.rs`)
  - `invoke_basic_pitch_guitar(...)` (`stems.rs`, `#[cfg(desktop)]`)

- [ ] **Step 1: Verify `uvx --python 3.12 --with onnxruntime basic-pitch --help` CLI flags**

Run (with `BypassSandbox: true`):
`uvx --python 3.12 --with onnxruntime basic-pitch --help`
Confirm the exact positional/flag syntax for writing a `.mid` file with ONNX runtime (`--save-midi` / `<output_dir> <audio_path>`).

- [ ] **Step 2: Write the failing tests**

1. In `src-tauri/src/midi_import.rs` tests:
```rust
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
        source_stem: Some("guitar".into()),
        notes: vec![
            TranscribedNote { pitch: 64, start_beat: 0.00, duration_beats: 0.24, velocity: 92, label: "E4".into() },
            TranscribedNote { pitch: 66, start_beat: 0.25, duration_beats: 0.24, velocity: 86, label: "F#4".into() },
        ],
        control_events: vec![TranscribedControlEvent {
            beat: 0.12,
            kind: ControlEventKind::PitchBend { value: 9200 },
        }],
        default_volume: 80,
        default_pan: 0,
    };

    let fused = fuse_guitar_transcriptions(vec![ym_track.clone()], &[bp_track], 120.0);
    assert_eq!(fused.len(), 1);
    assert_eq!(fused[0].program, 25, "must keep YourMT3+ guitar program classification");
    assert_eq!(fused[0].preset, "guitar");
    // 0.00 (BP wins over 0.02 within 42ms), 0.25 (BP new 16th), 2.00 (YM chordal backup kept)
    assert_eq!(fused[0].notes.len(), 3);
    assert!((fused[0].notes[0].start_beat - 0.0).abs() < 1e-3);
    assert_eq!(fused[0].control_events.len(), 1);

    // Empty Basic Pitch -> transparently returns YourMT3+ intact
    let fallback = fuse_guitar_transcriptions(vec![ym_track], &[], 120.0);
    assert_eq!(fallback.len(), 1);
    assert_eq!(fallback[0].notes.len(), 2);
}
```
2. In `src-tauri/src/stems.rs` tests:
   - Assert `build_basic_pitch_uvx_args()` pins `--python 3.12`, `onnxruntime`, and `basic-pitch`.
   - Assert `has_basic_pitch_marker(&tmp)` returns `false` when absent and `true` after writing `basic_pitch_ready.marker`.

- [ ] **Step 3: Run tests to verify failure**

Run (with `BypassSandbox: true`):
`cargo test --manifest-path src-tauri/Cargo.toml --offline fuse_guitar_transcriptions`
Expected: FAIL (`fuse_guitar_transcriptions` not found).

- [ ] **Step 4: Implement guitar fusion, Basic Pitch runner/installer, and `StemDynamicsMap` wiring in `FullMidi` & `StemsAndMidi`**

- `src-tauri/src/midi_import.rs`: implement `fuse_guitar_transcriptions` keeping YourMT3+'s primary guitar track metadata (`program`, `preset`, `name`, `suggested_fx_preset`, `source_stem: Some("guitar")`), starting from Basic Pitch's notes + pitch-bend `control_events`, and adding any YourMT3+ guitar notes that don't overlap a Basic Pitch note of the same pitch within `42 ms` (`0.042 * bps`). If Basic Pitch has no notes, return `yourmt3_tracks` unchanged.
- `src-tauri/src/stems.rs`:
  - Add `const BASIC_PITCH_READY_MARKER: &str = "basic_pitch_ready.marker";`, `const BASIC_PITCH_TIMEOUT: Duration = Duration::from_secs(300);`, `has_basic_pitch_marker`, `build_basic_pitch_uvx_args`, and `invoke_basic_pitch_guitar` (which writes `BASIC_PITCH_READY_MARKER` on verified `.mid` output).
  - In `check_song_import_tools`: set `basic_pitch_ready = uv_ready && has_basic_pitch_marker(&models_dir)` (honest marker probe).
  - In `install_ai_midi_engine_inner`: add Step 3 after ADTOF (progress `88% -> 98%`) running `invoke_basic_pitch_guitar` on `probe_wav`; on failure (non-cancel), remove any stale `basic_pitch_ready.marker` and log warning while keeping `YourMT3+`/`ADTOF` usable.
  - In `run_stem_guided_full_midi_pipeline`:
    - Tag `source_stem` on drums, bass, guitar, piano, other, vocals tracks.
    - When `guitar.wav` is active AND `has_basic_pitch_marker(&models_dir)` is true, run `invoke_basic_pitch_guitar` on `guitar.wav`, parse the resulting `.mid`, and fuse with YourMT3+'s guitar tracks via `fuse_guitar_transcriptions` (adding `"Basic Pitch"` to `engine_parts`).
    - Build `StemDynamicsMap::from_mix_and_stems(opts.mix_wav, &stem_entries)` and call `enhance_ai_midi_tracks_with_stems`.
  - In `run_song_import_inner` Step 6 (`StemMode::StemsAndMidi`):
    - Keep 4-stem `htdemucs` (`drums`, `bass`, `vocals`, `other`) unchanged.
    - Reuse those 4 saved stem WAVs with a shared helper (Rust hybrid drums + ADTOF on `drums.wav`, Rust 808 bass on `bass.wav`, `YourMT3+` on `other.wav` & prominent `vocals.wav`, `StemDynamicsMap` + `enhance_ai_midi_tracks_with_stems` + `apply_installed_sfz_routing`).

- [ ] **Step 5: Run tests to verify pass**

Run (with `BypassSandbox: true`):
`cargo test --manifest-path src-tauri/Cargo.toml --offline midi_import::tests`
`cargo test --manifest-path src-tauri/Cargo.toml --offline stems::tests`
Expected: PASS (all existing `StemMode::StemsAndMidi` contract tests + new Basic Pitch & guitar fusion tests green).

- [ ] **Step 6: Commit**

```powershell
git add src-tauri/src/midi_import.rs src-tauri/src/stems.rs
git commit -m "v1.3.0 - integrate marker-gated Basic Pitch guitar fusion and 4-stem Pro Remix upgrade"
```

---

### Task 10: Honest Plugins Tab & Song Importer Readiness UI

**Files:**
- Modify: `src/types/daw.ts:535-545` (`SfzPackStatus`)
- Modify: `src/components/Dock/PluginsDock.tsx:160-330, 500-615`
- Modify: `src/components/SongImporterModal.tsx:740-820`
- Modify: `src/store/usePluginsStore.ts` (update toast text if needed when updating a pack)

**Interfaces:**
- Consumes: `SfzPackStatus = "notInstalled" | "installed" | "updateAvailable" | "corrupt" | "missing"`, `SongImportToolsStatus.basicPitchReady`
- Produces: Zero false-positive green badges on outdated SFZ packs or AI MIDI Engine missing Basic Pitch

- [ ] **Step 1: Update TypeScript types and UI components**

- `src/types/daw.ts`: update `export type SfzPackStatus = "notInstalled" | "installed" | "updateAvailable" | "corrupt" | "missing";`.
- `src/components/Dock/PluginsDock.tsx`:
  - On SFZ pack cards:
    - Style `pack.status === "updateAvailable"` with amber border/tint (`bg-[#F59E0B]/[0.07] border-[#F59E0B]/40`), never green.
    - Render an amber badge with `AlertTriangle`: **`Update Available ({pack.installedQuality === "full" ? "Full" : "Lean"})`**.
    - Render a 1-click **`Update`** button calling `handleInstallSfz(pack, pack.installedQuality ?? "lean")` plus Uninstall button.
  - On the **AI MIDI Engine** card:
    - Update badge subtitle to `YourMT3+, ADTOF & Basic Pitch`.
    - Only show all-green **`Installed & Ready`** when `importTools?.yourmt3Ready && importTools?.adtofReady && importTools?.basicPitchReady`.
    - When `importTools?.yourmt3Ready && importTools?.adtofReady && !importTools?.basicPitchReady`:
      - Show green `YourMT3+ & ADTOF Ready` AND an explicit amber warning pill with `AlertCircle`: **`Basic Pitch Missing (Optional)`**.
      - Show a primary **`Update Engine`** button (calling `handleInstallAiEngine()`) instead of only `Verify`.
- `src/components/SongImporterModal.tsx`:
  - In the readiness strip when `usesAiMidi`:
    - If `tools.basicPitchReady`, show green **`Basic Pitch Ready`** pill (`CheckCircle2`).
    - Else if `tools.yourmt3Ready`, show amber **`Basic Pitch Missing (Optional)`** pill (`AlertCircle`) with tooltip explaining guitar riff boost is optional and installable via Plugins -> Update Engine.

- [ ] **Step 2: Run TypeScript + Vite production build to verify**

Run (sandboxed):
`pnpm build`
Expected: PASS (`tsc -b` + `vite build` exit 0 with zero errors).

- [ ] **Step 3: Commit**

```powershell
git add src/types/daw.ts src/components/Dock/PluginsDock.tsx src/components/SongImporterModal.tsx
git commit -m "v1.3.0 - add honest Update Available SFZ badge and Basic Pitch readiness UI"
```

---

### Task 11: Milestone B End-to-End Verification, Full Static Checks & A/B Listening Gate

**Files:**
- Modify: `src-tauri/examples/midi_studio_bench.rs` (include `vpo3-orchestra` in `--install-lean-packs`, update packs in `UpdateAvailable` state, and fuse `basic_pitch_guitar.mid` if present in `stems_dir`)

**Interfaces:**
- Consumes: All Milestone A + B crates, packs, and Basic Pitch ONNX CLI
- Produces: Verified passing static checks, Milestone B `midi_studio_bench` metrics table, and direct A/B listening verification on Intro / Verse 1 / Drop 1 slices

- [ ] **Step 1: Wire `vpo3-orchestra`, `UpdateAvailable` refresh, and `basic_pitch_guitar.mid` into `midi_studio_bench.rs`**

- In `--install-lean-packs`: loop over `["vpo3-orchestra", "vsco2-orchestra", "meta-guitars-piano", "studio-drums", "salamander-grand"]` and skip only when `p.status == SfzPackStatus::Installed` (so `UpdateAvailable` triggers the v2 delta update automatically).
- If `stems_dir.join("basic_pitch_guitar.mid").is_file()`, parse it and fuse with YourMT3+ guitar tracks via `fuse_guitar_transcriptions` before `enhance_ai_midi_tracks_with_stems`.

- [ ] **Step 2: Run Basic Pitch ONNX on the cached `guitar.wav` stem & run Milestone B benchmark**

Run (with `BypassSandbox: true`):
1. Run `basic-pitch` via `uvx` on `C:\Users\jairu\.gemini\antigravity\brain\a0000e88-c0fc-4c6c-ab22-1c81c0566056\scratch\bench\demucs_out\htdemucs_6s\input_48k\guitar.wav`, saving/copying the output to `basic_pitch_guitar.mid` in that folder.
2. Run `midi_studio_bench` with `--sfz-dir "d:\Antigravity\project-harp\.superpowers\sdd\bench_packs" --install-lean-packs` writing to `d:\Antigravity\project-harp\.superpowers\sdd\out_milestone_b`.
3. Confirm in logs:
   - `vpo3-orchestra:strings-sustain`, `vpo3-orchestra:strings-spiccato`, `vpo3-orchestra:brass-section`, `studio-drums:hard-trap`, and `meta-guitars-piano:spanish-nylon` all load cleanly.
   - All numeric gates pass (`Sustain Strings drop_1_notes >= 40`, `Brass verse_1_notes == 0`, `drum_hits_0_15s == 0`, `NaNs == 0`, `Peak <= -1.0 dBFS`, 5-band spectral balance & sectional RMS closely track the Original column).

- [ ] **Step 3: Slice 20–25s A/B excerpts & listen directly against the original test track**

Run `ffmpeg` to slice matching MP3 excerpts (`0–20s` Intro, `16–36s` Verse 1, `48–73s` Drop 1) of `out_milestone_b/rendered_pure_midi.wav` into `C:\Users\jairu\.gemini\antigravity\brain\a0000e88-c0fc-4c6c-ab22-1c81c0566056\scratch\` and inspect them directly via `read_file` side-by-side with `orig_intro.mp3`, `orig_verse.mp3`, and `orig_drop.mp3`.
- If listening reveals any remaining balance, articulation, bleed, or harshness issue, tune constants in Rust, re-run `midi_studio_bench`, and re-listen on the affected slice until cohesive and musical.

- [ ] **Step 4: Run all final quality gates**

Run (with `BypassSandbox: true`):
```powershell
cargo clippy --manifest-path src-tauri/Cargo.toml --offline --all-targets -- -D warnings; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
cargo test --manifest-path src-tauri/Cargo.toml --offline; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
```
Run (sandboxed):
```powershell
pnpm build
```
Expected: All 3 exit 0 with zero warnings and zero test failures.

- [ ] **Step 5: Commit final verification updates**

```powershell
git add src-tauri/examples/midi_studio_bench.rs
git commit -m "v1.3.0 - complete Milestone B benchmark harness with VPO 3 and Basic Pitch verification"
```
