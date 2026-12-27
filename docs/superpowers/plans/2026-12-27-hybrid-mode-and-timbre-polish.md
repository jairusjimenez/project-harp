# Hybrid Song Importer, Per-Track Extract MIDI & Full MIDI Timbre Polish — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Upgrade Project Harp's Song Importer to a clean 2-card **Hybrid Mode** / **Full MIDI Mode** workflow with 1-click per-track **"Extract MIDI"** on imported audio stems, while eliminating remaining brass bleed on guitar solos and upgrading lead guitar sustain and drum punch in the pure-Rust DSP engine.

**Architecture:** Both Hybrid Mode and Full MIDI Mode share a single deduplicated backend pipeline (`yt-dlp` / local file -> `ffmpeg` 48 kHz WAV -> `stratum-dsp` BPM/Key/downbeat -> `demucs` `htdemucs_6s` separation). Hybrid Mode returns grid-synced `.wav` stems with exact `originalBpm`, `firstDownbeatSec`, and `stemKind` metadata routed through `StretchCache`; clicking "Extract MIDI" on any stem track header runs a new `extract_stem_midi` Tauri command reusing our stem-specialized transcription helpers, inserts the aligned MIDI track(s) directly beneath the stem, and mutes the original stem. Full MIDI Mode stays 100% pure editable MIDI (zero hidden audio stems) with upgraded guitar-solo brass suppression (`midi_import.rs`), pre-gain optical/FET sustainer + higher-gain cascaded saturation in `GuitarAmp` (`fx.rs`), and transient-preserving punch + 75 Hz low-end boost in `Compressor` (`fx.rs`).

**Tech Stack:** Rust (Tauri v2, `cpal`, `symphonia`, `midly`, `stratum-dsp`, pure-Rust DSP/SFZ), React 19 + TypeScript + Vite 6 + Tailwind CSS v4 + Zustand, Python (`librosa` + `numpy` for `scripts/score_likeness.py`).

**Spec:** User requirements in conversation turn (2026-12-27) + workspace guardrails in [AGENTS.md](file:///d:/Antigravity/project-harp/AGENTS.md).

## Global Constraints

- **100% Pure Editable MIDI in Full MIDI Mode:** `Full MIDI Mode` (`StemMode::FullMidi`) must produce only pure editable MIDI tracks (zero hidden audio stems). `Hybrid Mode` (`StemMode::Hybrid`) explicitly loads visible Demucs `.wav` stems onto the timeline.
- **100% Pure-Rust & Real-Time Safe Audio:** Zero C/C++ FFI; zero heap allocations, mutex locks, or `NaN`/denormals inside real-time `cpal` callbacks (`fx.rs`, `mixer.rs`, `mod.rs`).
- **No Duplicated Import Pipeline:** Hybrid Mode and Full MIDI Mode share one `yt-dlp` download, `ffmpeg` normalize, `stratum-dsp` analysis, and `demucs` separation implementation in `src-tauri/src/stems.rs`.
- **Tool Readiness Indicators:** Never show positive `"Ready"` badges when a backend tool probe returns `false`.
- **Versioning & Commits:** Format every commit as `v1.4.0 - <brief explanation>`. Never push to remote unless explicitly asked.
- **Quality Gates:** `cargo clippy --manifest-path src-tauri/Cargo.toml --offline --all-targets -- -D warnings`, `cargo test --manifest-path src-tauri/Cargo.toml --offline`, `pnpm build`, and `python scripts/score_likeness.py test-track.mp3 generated.mp3` must all pass.

## Review Focus

1. **Fractional BPM Grid Drift in Hybrid Mode:** `stratum-dsp` returns fractional BPM (e.g., `130.0427`), whereas the transport rounds BPM (`130`). Storing the unrounded `detectedBpm` on `AudioClip.originalBpm` with `syncToBpm: true` ensures `StretchCache` locks long stems to the grid without drifting out of sync by Bar 60, and `extract_stem_midi` must use the clip's `originalBpm` (not the rounded/edited project BPM) when computing beat timestamps so extracted MIDI notes align with the stretched stem.
2. **Double-Click / Concurrent "Extract MIDI" & Track Index Shift:** Clicking "Extract MIDI" twice on the same track, or deleting/reordering tracks while async transcription runs, must not duplicate tracks, crash on stale indices, or overwrite user mute changes on unrelated tracks. Look up the stem track by `trackId` at completion time, guard per-track in-flight state in Zustand, and fall back to appending if the source track was deleted.
3. **Legacy Saved Stems Missing `stemKind` or `firstDownbeatSec`:** Older saved projects or manually imported stem `.wav` files lack `stemKind` and `firstDownbeatSec`. Infer `stemKind` safely from filename (`drums`, `bass`, `guitar`, `piano`, `vocals`, `other`) and fall back to `clip.trimStartSecs` for `firstDownbeatSec`.
4. **Legitimate Orchestral Brass vs. Guitar-Solo Brass Bleed:** Suppressing brass bleed during distorted guitar solos (`#2 Test Track`) must NOT kill legitimate orchestral/trap brass in arrangements without distorted lead guitar (`#1 Test Track` regression check).
5. **Real-Time DSP Stability under Extreme Parameters:** High-gain pre-compression in `GuitarAmp` (drive=100) and transient-preserving low-thump `Compressor` (punch=100, param2=100) must remain finite (`!is_nan()`, bounded peak `<= 2.0`), zero-allocation, and backwards-compatible when `Compressor.param2 == 50`.

---

### Task 0: Commit Verified Sound Design & Routing Baseline

**Files:**
- Stage & commit the 14 already-verified modified files from the previous Sound Design & Routing session (do NOT stage untracked `scripts/__pycache__/`).

- [ ] **Step 1: Verify clean diff and commit baseline**

Run: `git status --short`
Then stage the 14 tracked modified files and commit:
`git commit -m "v1.4.0 - upgrade guitar cabinet, shared concert hall bus, master glue, and brass-free lead routing"`
Expected: Clean working tree (except untracked `scripts/__pycache__/`).

---

### Task 1: Shared Demucs Helper & `StemMode::Hybrid` Backend Pipeline

**Files:**
- Modify: `src-tauri/src/stems.rs` (`StemMode`, shared `separate_demucs_stems` helper, `run_song_import_inner`, `run_stem_guided_full_midi_pipeline`)

**Interfaces:**
- Produces:
  - `StemMode::Hybrid` (serializes as `"hybrid"`, uses `"htdemucs_6s"`, returns 6 `.wav` stems `["drums", "bass", "vocals", "guitar", "piano", "other"]` with `needs_demucs() == true`, `uses_ai_full_midi() == false`). Legacy `Full`, `Four`, `Six`, `StemsAndMidi` remain deserializable.
  - `async fn separate_demucs_stems(app: &AppHandle, manager: &SongImportManager, runner: &DemucsRunner, model: &str, input_wav: &Path, demucs_out: &Path, progress: ProgressRange) -> Result<PathBuf, String>` — single GPU-first -> CPU-fallback Demucs helper returning the `stem_folder` path, called by BOTH `run_song_import_inner` (Hybrid / Four / Six / StemsAndMidi) and `run_stem_guided_full_midi_pipeline` (FullMidi).
  - Pre-warms `engine.cache_clip_samples(...)` for every loaded stem in Hybrid Mode so `StretchCache` plays back immediately on Bar 1 aligned to `first_downbeat_sec`.

- [ ] **Step 1: Write failing unit tests in `src-tauri/src/stems.rs`**

Add tests in `stems::tests`:
- `stem_mode_hybrid_uses_six_stem_demucs_without_full_midi`: asserts `StemMode::Hybrid.demucs_model() == "htdemucs_6s"`, `StemMode::Hybrid.needs_demucs() == true`, `!StemMode::Hybrid.uses_ai_full_midi()`, `StemMode::Hybrid.expected_stems() == &["drums", "bass", "vocals", "guitar", "piano", "other"]`, and serde round-trip `"\"hybrid\""`.

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test --manifest-path src-tauri/Cargo.toml --offline stems::tests::stem_mode_hybrid`
Expected: FAIL (`no variant or associated item named Hybrid`).

- [ ] **Step 3: Implement `StemMode::Hybrid` and extract shared `separate_demucs_stems` helper**

In `src-tauri/src/stems.rs`:
- Add `Hybrid` variant to `StemMode` and update `demucs_model`, `expected_stems`, `needs_demucs`.
- Extract the duplicated CUDA-detect + `invoke_demucs_once` GPU -> CPU fallback + `stem_folder` check into `separate_demucs_stems(...)`.
- Call `separate_demucs_stems(...)` from both `run_song_import_inner` and `run_stem_guided_full_midi_pipeline` (eliminating duplicated Demucs invocation blocks).
- Ensure `StemMode::Hybrid` saves all available stems (`drums`, `bass`, `vocals`, `guitar`, `piano`, `other`), skips legacy basic-pitch melodic loop, caches mono samples in `AudioEngine`, and returns `ImportedSongResult` with exact `detected_bpm`, `detected_key`, `first_downbeat_sec`, and `stems`.

- [ ] **Step 4: Run tests and clippy**

Run: `cargo test --manifest-path src-tauri/Cargo.toml --offline stems::tests`
Expected: PASS.

- [ ] **Step 5: Commit**

`git commit -m "v1.4.0 - unify Demucs stem separation and add Hybrid song import mode"`

---

### Task 2: Single-Stem `extract_stem_midi` Backend Command

**Files:**
- Modify: `src-tauri/src/stems.rs` (`ExtractStemMidiRequest`, `ExtractStemMidiResult`, `infer_stem_kind_from_path`, `extract_single_stem_midi`)
- Modify: `src-tauri/src/commands.rs` (`song_import_extract_stem_midi` Tauri command)
- Modify: `src-tauri/src/lib.rs` (register `commands::song_import_extract_stem_midi`)

**Interfaces:**
- Consumes: existing `transcribe_drum_stem_hybrid`, `invoke_adtof_drums`, `fuse_hybrid_drums_with_env`, `transcribe_bass_stem_808`, `build_bass_track_from_stem`, `classify_guitar_stem_timbre`, `run_yourmt3_transcribe`, `invoke_basic_pitch_guitar`, `fuse_guitar_transcriptions`, `enhance_ai_midi_tracks_with_stems`, `apply_installed_sfz_routing`.
- Produces:
  - `#[derive(Deserialize)] #[serde(rename_all = "camelCase")] pub struct ExtractStemMidiRequest { pub file_path: String, pub stem_kind: Option<String>, pub bpm: f32, pub detected_key: Option<String>, pub first_downbeat_sec: f64, #[serde(default = "default_true")] pub auto_apply_fx: bool }`
  - `#[derive(Serialize)] #[serde(rename_all = "camelCase")] pub struct ExtractStemMidiResult { pub stem_kind: String, pub tracks: Vec<ParsedMidiTrack>, pub ai_engine_used: String }`
  - Tauri IPC command: `song_import_extract_stem_midi(request: ExtractStemMidiRequest) -> Result<ExtractStemMidiResult, String>`.
  - Uses its own local cancellation/temp-dir cleanup (does NOT block on `SongImportManager` lock if idle, or checks cleanly so per-track extraction runs independently in the background).

- [ ] **Step 1: Write failing unit tests in `src-tauri/src/stems.rs`**

Add tests:
- `infer_stem_kind_from_path_handles_standard_and_fallback_names`: checks `"C:/audio/drums.wav" -> "drums"`, `"bass.wav" -> "bass"`, `"guitar.wav" -> "guitar"`, `"piano.wav" -> "piano"`, `"vocals.wav" -> "vocals"`, `"custom_mix.wav" -> "other"`.
- `extract_single_stem_pure_rust_aligns_bass_and_drums_to_first_downbeat`: generates a synthetic 48 kHz mono WAV (e.g., 120 BPM bass note at `t = 0.50s` and `first_downbeat_sec = 0.50`), runs pure-Rust stem extraction helper (`extract_pure_rust_stem_tracks`), and asserts the resulting bass/drum MIDI track has notes aligned near `start_beat ≈ 0.0` (within `0.15` beats) rather than `1.0`.

- [ ] **Step 2: Run tests to verify failure**

Run: `cargo test --manifest-path src-tauri/Cargo.toml --offline stems::tests::infer_stem_kind`
Expected: FAIL (`cannot find function`).

- [ ] **Step 3: Implement `extract_single_stem_midi` and wire Tauri command**

In `src-tauri/src/stems.rs`:
- Add `ExtractStemMidiRequest`, `ExtractStemMidiResult`, `infer_stem_kind_from_path`, and `extract_pure_rust_stem_tracks` (handles `"drums"` and `"bass"` purely in Rust, shifting by `first_downbeat_sec` at `bpm`).
- Add `pub async fn extract_single_stem_midi(app: AppHandle, request: ExtractStemMidiRequest) -> Result<ExtractStemMidiResult, String>`:
  - Validates `file_path` exists and is a WAV/audio file.
  - Resolves `stem_kind` from `request.stem_kind` or `infer_stem_kind_from_path`.
  - `"drums"`: runs `transcribe_drum_stem_hybrid` (+ optional `invoke_adtof_drums` when installed) + `fuse_hybrid_drums_with_env` + `enhance_ai_midi_tracks_with_stems`.
  - `"bass"`: runs `transcribe_bass_stem_808` -> `build_bass_track_from_stem` + `enhance_ai_midi_tracks_with_stems`.
  - `"guitar" | "piano" | "vocals" | "other"`: checks YourMT3+ availability (returns clear actionable error if not installed), runs `run_yourmt3_transcribe` on the single stem WAV into a temp job dir (`TempDirGuard`), applies guitar timbre classification + optional `invoke_basic_pitch_guitar` fusion for `"guitar"`, runs `enhance_ai_midi_tracks_with_stems` using a single-stem `StemDynamicsMap` built from the stem WAV, and runs `apply_installed_sfz_routing`.
- Register `song_import_extract_stem_midi` in `src-tauri/src/commands.rs` and `src-tauri/src/lib.rs`.

- [ ] **Step 4: Run tests and clippy**

Run: `cargo test --manifest-path src-tauri/Cargo.toml --offline stems::tests` and `cargo clippy --manifest-path src-tauri/Cargo.toml --offline --all-targets -- -D warnings`
Expected: PASS, 0 warnings.

- [ ] **Step 5: Commit**

`git commit -m "v1.4.0 - add single-stem extract_stem_midi backend command"`

---

### Task 3: React UI — 2-Card Song Importer & Per-Track "Extract MIDI" Workflow

**Files:**
- Modify: `src/types/daw.ts` (`StemMode`, `AudioClip`, `ExtractStemMidiRequest`, `ExtractStemMidiResult`)
- Modify: `src/lib/audioApi.ts` (`extractStemMidi`)
- Modify: `src/store/useDawStore.ts` (`importSongStems`, `extractingStemTrackIds`, `extractStemMidi`)
- Modify: `src/components/SongImporterModal.tsx` (clean 2-card mode selector: Hybrid Mode vs Full MIDI Mode)
- Modify: `src/components/Timeline/TrackHeader.tsx` ("Extract MIDI" button + extracting spinner on audio stem tracks)
- Modify: `src/components/Timeline/TimelineZone.tsx` (wire `isExtractingMidi` and `onExtractMidi`)

**Interfaces:**
- Consumes: `song_import_start` with `stemMode: "hybrid" | "full_midi"`, `song_import_extract_stem_midi` IPC command.
- Produces:
  - `AudioClip.stemKind?: string` and `AudioClip.firstDownbeatSec?: number` (optional, backward-compatible with saved projects).
  - `audioApi.extractStemMidi(req: ExtractStemMidiRequest): Promise<ExtractStemMidiResult>`.
  - `useDawStore`: `extractingStemTrackIds: Record<string, boolean>` and `extractStemMidi: (trackId: string) => Promise<void>`.
  - `TrackHeaderProps`: `isExtractingMidi?: boolean` and `onExtractMidi?: (id: string) => void`.

- [ ] **Step 1: Update TypeScript types and IPC wrapper**

In `src/types/daw.ts`:
- Add `"hybrid"` to `StemMode`.
- Add optional `stemKind?: string` and `firstDownbeatSec?: number` to `AudioClip`.
- Add `ExtractStemMidiRequest` and `ExtractStemMidiResult`.
In `src/lib/audioApi.ts`:
- Add `extractStemMidi(request: ExtractStemMidiRequest): Promise<ExtractStemMidiResult>` invoking `"song_import_extract_stem_midi"` (with graceful non-Tauri browser fallback error).

- [ ] **Step 2: Update `useDawStore.ts` (`importSongStems` + `extractStemMidi`)**

In `src/store/useDawStore.ts`:
- In `importSongStems`:
  - Preserve unrounded `originalBpm: result.detectedBpm && result.detectedBpm > 0 ? result.detectedBpm : nextBpm` on each stem `AudioClip` so `StretchCache` locks cleanly to the rounded project BPM grid without drift.
  - Save `stemKind: stem.stemKind` and `firstDownbeatSec: firstDownbeat` on each stem `AudioClip`.
- Add `extractingStemTrackIds: Record<string, boolean>` state and `extractStemMidi(trackId: string)` action:
  - Guards against double-invocation (`if (get().extractingStemTrackIds[trackId]) return`).
  - Finds `track` and its primary audio clip (`track.audioClips[0]`).
  - Resolves `bpm = clip.originalBpm && clip.originalBpm > 0 ? clip.originalBpm : get().bpm`, `firstDownbeatSec = clip.firstDownbeatSec ?? clip.trimStartSecs ?? 0`, `stemKind = clip.stemKind` (or backend infers from `filePath`).
  - Sets `extractingStemTrackIds[trackId] = true`, invokes `audioApi.extractStemMidi(...)`.
  - On success: maps returned `ParsedMidiTrack`s into `Track` objects (reusing the same preset/SFZ/FX/volume/pan/hallSend builder as `importSongStems`, with `muted: false`), locates the current index of `trackId` (guards against reorder/deletion), sets `muted: true` on `trackId`, inserts the new MIDI track(s) at `idx + 1` directly beneath it, selects the first new MIDI track, syncs sequencer + mixer (`audioApi.setTrackMixer` / `syncAllBusSfz`), and displays a toast.
  - On error: shows toast with the error message. Always clears `extractingStemTrackIds[trackId]` in `finally`.

- [ ] **Step 3: Upgrade `SongImporterModal.tsx` to a clean 2-card mode selector**

In `src/components/SongImporterModal.tsx`:
- Default `stemMode` to `"hybrid"`.
- Replace the 5-card grid with a clean **2-card mode selector**:
  1. **Hybrid Mode** with badge `Recommended — Best Sound`: *"Loads separated Demucs `.wav` stems synced to BPM, Key & Bar 1 via StretchCache. Click 'Extract MIDI' on any track anytime."*
  2. **Full MIDI Mode** with badge `Fully Editable`: *"Runs our full AI audio-to-MIDI pipeline to generate 100% pure editable MIDI tracks for every stem."*
- Keep the AI MIDI options (`Pro Drum & Bass Boost`, `Auto-enhance dynamics, sustain & studio mix`) visible when `stemMode === "full_midi"`.
- Keep local engine readiness indicators strictly truthful (`Demucs Ready` vs `Demucs Missing`, `AI MIDI Ready` vs `AI MIDI Not Installed`, `FFmpeg Ready` vs `FFmpeg Missing`).

- [ ] **Step 4: Add "Extract MIDI" button to `TrackHeader.tsx` & wire in `TimelineZone.tsx`**

In `src/components/Timeline/TrackHeader.tsx`:
- Add `isExtractingMidi?: boolean` and `onExtractMidi?: (id: string) => void` props.
- For audio stem tracks (`track.audioClips.length > 0 && track.preset === "fx"`), replace the static `"FX Track"` badge in Row 2 with a compact, high-contrast **"Extract MIDI"** button (with `Wand2` icon, or `Loader2` spinning + `"Extracting..."` while `isExtractingMidi` is true, `disabled={isExtractingMidi}`).
- Wire `extractingStemTrackIds` and `extractStemMidi` in `src/components/Timeline/TimelineZone.tsx`.

- [ ] **Step 5: Verify TypeScript build**

Run: `pnpm build` (sandbox)
Expected: `tsc --noEmit && vite build` succeeds with 0 errors.

- [ ] **Step 6: Commit**

`git commit -m "v1.4.0 - add Hybrid/Full MIDI selector and per-track Extract MIDI UI"`

---

### Task 4: Kill Remaining Brass Bleed on Guitar Solos (`midi_import.rs`)

**Files:**
- Modify: `src-tauri/src/midi_import.rs` (Step 1a GM softening, Step 2c Guitar-Solo Brass De-Doubling, and `Rock Electric Guitar` volume floor)

**Interfaces:**
- Consumes: `StemDynamicsMap`, `has_distorted_guitar`, `lead_intervals`.
- Produces: Zero GM Brass (`56..=63`) surviving on `guitar.wav` or high-energy guitar-solo sections on `other.wav`/`vocals.wav`/`piano.wav`; solo-window melodic brass notes rerouted onto `Rock Electric Guitar` (prog `30`, deduplicated within `±90 ms`) or chordal harmonies onto `Sustain Strings` (prog `48`), while preserving legitimate brass in non-rock/orchestral arrangements (`#1 Test Track`).

- [ ] **Step 1: Audit `#2 Test Track` (`1:35–2:45`) & write failing unit tests in `src-tauri/src/midi_import.rs`**

Before editing, run a quick read-only inspection on `scratch/bench_track2` (or `midi_studio_bench` raw tracks) to confirm every GM program triggering during `95s–165s`.
Write failing tests in `midi_import::tests`:
- `distorted_guitar_remaps_all_gm_brass_56_to_63_overlapping_solo_energy`: builds a distorted guitar track + an `other.wav` French Horn (`prog=60`) solo melody overlapping guitar energy + an `other.wav` Trombone/Brass Section (`prog=61`) chordal harmony overlapping guitar energy; asserts `surviving_brass_notes == 0`, melodic notes route to `Rock Electric Guitar` (`prog=30`), and chordal notes route to Strings (`prog=48`).
- `non_rock_orchestral_arrangement_preserves_legitimate_brass_section`: builds Strings + Brass Section (`prog=61`, no distorted guitar) and asserts Brass Section survives intact.

- [ ] **Step 2: Run new tests to verify failure**

Run: `cargo test --manifest-path src-tauri/Cargo.toml --offline midi_import::tests::distorted_guitar_remaps_all_gm_brass`
Expected: FAIL (prog `60`/`61` on `other` still survive as Brass).

- [ ] **Step 3: Implement comprehensive guitar-solo brass suppression & remapping**

In `src-tauri/src/midi_import.rs`:
- Expand Step 1a when `has_distorted_guitar`:
  - Cover all GM Brass `56..=63` (Trumpet, Trombone, Tuba, Muted Trumpet, French Horn, Brass Section, Synth Brass) and `64..=67` (Sax):
    - On `source_stem == Some("guitar")` -> strictly `30` (`Rock Electric Guitar`).
    - On `other` / `vocals` / `piano`: compute fraction of notes overlapping active `guitar.wav` RMS (`>= 18% p95`). If `>= 40%` overlap (or high-register `56 | 59 | 62..=63` with `median_pitch >= 56`), remap melodic lines (`poly_ratio < 0.40`) to `30` (`Rock Electric Guitar`) and chordal lines (`poly_ratio >= 0.40`) to `48` (`Sustain Strings`).
- Strengthen Step 2c (`Guitar-Solo Brass De-Doubling`):
  - Expand `solo_pad_beats` to `0.65 * beats_per_sec` and check `guitar.wav >= 18% p95`.
  - For any brass note in a solo window or hot guitar stem window: if `pitch >= 55` or doubling lead guitar (unison/octave/fifth), remove from Brass and rescue non-duplicate (`> 90 ms` from existing lead note) melodic notes onto `Rock Electric Guitar` (or drop if already doubled).
  - Merge any newly remapped `Rock Electric Guitar` tracks cleanly so there is one cohesive Lead Guitar track.
- In `compute_reference_auto_mix`: lift `rock-lead-amp` volume floor to `76..=88` (fixing the `volume: 64` thinning seen in `tracks_summary.json`).

- [ ] **Step 4: Run all `midi_import` tests**

Run: `cargo test --manifest-path src-tauri/Cargo.toml --offline midi_import::tests`
Expected: PASS.

- [ ] **Step 5: Commit**

`git commit -m "v1.4.0 - eliminate remaining brass bleed during distorted guitar solos"`

---

### Task 5: High-Gain Singing Lead Guitar & Drum Punch DSP (`fx.rs`, `midi_import.rs`, `fxCatalog.ts`)

**Files:**
- Modify: `src-tauri/src/audio/fx.rs` (`GuitarAmp` pre-gain sustainer + high-gain cascaded saturation; `Compressor` transient-preserving attack + 75 Hz low-end thump via `param2`)
- Modify: `src-tauri/src/midi_import.rs` (`rock-lead-amp` & `cinematic-drums` FX preset tuning + `compute_reference_auto_mix` drum low-end floor)
- Modify: `src/lib/fxCatalog.ts` (sync `rock-lead-amp` / `cinematic-drums` presets and document `Compressor` `param2` as `"Low Thump"` with default `50`)

**Interfaces:**
- Consumes: Pre-allocated `SlotDsp` fields (`bq_l`/`bq_r`, `amp_env`, `comp_env`) — zero heap allocations.
- Produces:
  - `GuitarAmp`: tighter pre-gain optical/FET sustainer (`4 ms` attack / `140 ms` release, up to `~2.4x` tail lift at high drive), stronger cascaded tube saturation (`stage1_gain` up to `20.0`, `stage2_gain` up to `3.6`), fuller post-cab level (`0.46 / (1.0 + drive_norm * 0.25)`), bounded `[-2.0, 2.0]` and NaN-safe.
  - `Compressor`: `15 ms` transient-preserving attack (lets kick/snare crack through before clamping sustain) + optional `75 Hz` low-end peaking boost (`Q = 0.85`, `+0..+6 dB` for `param2` in `51..=100`, `0 dB` bypass at `param2 <= 50`).
  - `rock-lead-amp`: `GuitarAmp(drive=68, tone=58, cab=52)`, `Eq3(50, 56, 48)`, `PingPongDelay(mix=28, sync=42, fb=40)`, `Reverb(mix=30, size=74, damp=52)`, `default_hall_send=28`.
  - `cinematic-drums`: `Eq3(64, 48, 56)`, `Saturator(mix=92, warmth=46, sub=82, air=54)`, `Compressor(mix=100, punch=72, low_thump=70)`, `Reverb(mix=8, size=38, damp=50)`.

- [ ] **Step 1: Write failing DSP tests in `src-tauri/src/audio/fx.rs`**

Add tests:
- `guitar_amp_high_gain_sustains_decaying_lead_note_with_rich_harmonics`: feeds a decaying 330 Hz sine pluck (`0.35 -> 0.04` over 1.2s) through `GuitarAmp(drive=68, tone=58, cab=52)` and asserts the sustained tail (`0.6s–1.1s`) RMS is lifted relative to input (`tail_rms / input_tail_rms >= 1.8`), odd/even harmonic energy is present, and all samples are finite and bounded `<= 2.0`.
- `compressor_preserves_drum_transient_and_boosts_75hz_low_end`: feeds a sharp 75 Hz kick impulse + sustained body through `Compressor(punch=72, param2=75)` and asserts (a) peak-to-sustain punch is preserved (`peak > body * 1.4`), (b) 75 Hz energy increases vs `param2=50` (`+2.0 dB` to `+5.5 dB`), and (c) `param2=50` produces flat frequency response (backwards-compatible).

- [ ] **Step 2: Run tests to verify failure**

Run: `cargo test --manifest-path src-tauri/Cargo.toml --offline audio::fx::tests::guitar_amp_high_gain` and `compressor_preserves_drum_transient`
Expected: FAIL.

- [ ] **Step 3: Implement DSP upgrades & preset updates**

- Update `FxEffectType::GuitarAmp` in `src-tauri/src/audio/fx.rs` (pre-gain optical/FET sustainer + cascaded high-gain saturation + fuller output gain before the 4×12 cab filter).
- Update `FxEffectType::Compressor` in `src-tauri/src/audio/fx.rs` (`sync_coefficients` configures `bq_l[0]`/`bq_r[0]` peaking filter at `75 Hz`, `Q = 0.85` when `param2 > 50`; `process_slot_block` uses `15 ms` transient-preserving attack and applies `bq[0]` when `param2 > 50`).
- Update `rock-lead-amp` and `cinematic-drums` in `src-tauri/src/midi_import.rs` and `src/lib/fxCatalog.ts`, and preserve drum low-end (`eq.param1 >= 58`) + volume (`86..=92`) in `compute_reference_auto_mix`.
- Update any existing preset-value unit test assertions in `midi_import.rs` that checked old `rock-lead-amp` params `(56, 56, 48)` -> `(68, 58, 52)`.

- [ ] **Step 4: Run all Rust tests, clippy, and frontend build**

Run:
- `cargo clippy --manifest-path src-tauri/Cargo.toml --offline --all-targets -- -D warnings`
- `cargo test --manifest-path src-tauri/Cargo.toml --offline`
- `pnpm build` (sandbox)
Expected: All pass with 0 warnings/errors.

- [ ] **Step 5: Commit**

`git commit -m "v1.4.0 - boost lead guitar sustain/delay and drum transient punch"`

---

### Task 6: End-to-End Verification (Hybrid Mode, Extract MIDI & Full MIDI Likeness Benchmark)

**Files:**
- Test / verify outputs in `C:\Users\jairu\.gemini\antigravity\brain\a0000e88-c0fc-4c6c-ab22-1c81c0566056\scratch\iter_loop\`

- [ ] **Step 1: Verify Hybrid Mode grid alignment & single-stem Extract MIDI**

- Run unit/integration tests confirming:
  - `StemMode::Hybrid` produces 6 stems aligned to `first_downbeat_sec` with exact `originalBpm` + `syncToBpm: true` (`StretchCache` tempo ratio verification).
  - `extract_single_stem_midi` on `#2 Test Track`'s cached `drums.wav` and `bass.wav` (using `bpm = 130.0427`, `first_downbeat_sec = 0.0655`) returns non-empty, beat-aligned MIDI tracks.

- [ ] **Step 2: Re-render Full MIDI `generated.mp3` on `#2 Test Track` and regression-check `#1 Test Track`**

Run `midi_studio_bench` on `#2 Test Track` (reusing cached Demucs stems) -> encode `generated.mp3` via `ffmpeg` -> run `python scripts/score_likeness.py test-track.mp3 generated.mp3`.
Also re-render `#1 Test Track` and run `score_likeness.py` to confirm zero brass/overall regression.
Audit `tracks_summary.json` for `#2 Test Track`:
- Confirm `0` GM Brass tracks/notes during guitar solos.
- Confirm `Rock Electric Guitar` volume (`>= 76`) and `Drum Kit` punch/low-end energy.
- Listen to a short 25s solo clip (`1:35–2:00` of `generated.mp3`) to subjectively verify brass-free singing lead guitar + stereo delay/hall tail + punchy drums.

- [ ] **Step 3: Run final static & test gates**

Run:
- `cargo clippy --manifest-path src-tauri/Cargo.toml --offline --all-targets -- -D warnings`
- `cargo test --manifest-path src-tauri/Cargo.toml --offline`
- `pnpm build`
Expected: All green. Report full before/after Chroma, Rhythm, Dynamics, and Overall scores alongside verification results.
