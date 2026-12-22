# Pure-Rust SFZ Studio Packs & 90% Musicality Pure-MIDI Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Add a pure-Rust per-bus SFZ multi-sample engine, 1-click downloadable open-source Studio Packs (Lean defaults + Full option + custom storage folder + local `.sfz` import), and targeted transcription/articulation/mix upgrades so `Full MIDI (AI Studio)` remains 100% pure editable MIDI while sounding ≥ 90% comparable to our reference test track.

**Architecture:** Extend `SynthBackend` (`src-tauri/src/audio/soundfont.rs`) with a lock-free per-bus pure-Rust SFZ sampler (`HARP_SFZ_BANK = 130`) backed by `symphonia` (WAV/FLAC/OGG) and a shared `SfzRegistry` cache, using `rtrb` swap + off-thread `Arc` disposal so the `cpal` callback stays 100% lock-free and allocation-free. Pair this with a direct third-party upstream pack manager (`sfz_packs.rs`), category-locked `InstrumentPicker` / `PluginsDock` integration, a zero-allocation per-bus kick sidechain ducker (`SharedMixer` + `export.rs`), and upgraded `Full MIDI (AI Studio)` orchestration & mix tuning verified end-to-end against `uploaded_media_1797509401588.mp3`.

**Tech Stack:** Rust 2021, Tauri v2, `cpal`, `rtrb`, `rustysynth`, `hound`, `symphonia` (pure-Rust PCM/FLAC/Vorbis/WAV/OGG), `zip` (pure-Rust deflated/stored), `reqwest`, `tokio`, `blake3`, `rayon`, React 19, TypeScript, Zustand, Vite 6, Tailwind CSS v4.

**Spec:** [2026-12-22-sfz-studio-packs-and-90pct-midi-design.md](file:///d:/Antigravity/project-harp/docs/superpowers/specs/2026-12-22-sfz-studio-packs-and-90pct-midi-design.md)

## Global Constraints

- **100% Pure Editable MIDI:** `Full MIDI (AI Studio)` must produce pure editable MIDI tracks only (zero hidden audio stems).
- **Pure-Rust Audio & Mobile Readiness:** Zero C/C++ FFI audio libraries (no `sfizz`, no C `libvorbis`) and zero on-device FFmpeg transcoding during pack installs so Windows MSVC and future Android/iOS v1.0 mobile builds stay clean.
- **Real-Time Audio Safety:** Zero mutex locks, disk I/O, or heap allocations/deallocations inside the `cpal` audio callback; replaced `Arc<SfzInstrument>` instances must be sent back over an `rtrb` disposal queue and dropped off-thread.
- **Tauri & UI Readiness Guardrails (`AGENTS.md`):** Keep `bundle.externalBin` desktop-only; pass bare binary names to `sidecar()`; never render positive `"Ready"` / `"Installed"` badges or checkmarks for missing, corrupt, or unverified packs—always show explicit negative/warning labels (`Not Installed`, `Corrupt — Reinstall`, `Folder Missing`).
- **Backward Compatibility:** Existing `project.json` files without `sfzInstrumentId` or `sidechainDuck` must deserialize cleanly (`#[serde(default)]`); uninstalled SFZ packs must automatically play via `.sf2` GM fallback.
- **Verification Gates:** `cargo clippy --manifest-path src-tauri/Cargo.toml --offline --all-targets -- -D warnings` (0 warnings), `cargo test --manifest-path src-tauri/Cargo.toml --offline` (Windows: run outside sandbox), and `pnpm build` (0 errors). Do not git commit/push unless explicitly requested (when committing, follow `v1.x.x - (brief explanation)`).

## Review Focus

1. **Path traversal or cyclic `#include` in third-party `.sfz` files** (e.g., `#include "../../secret.sfz"` or `a.sfz -> b.sfz -> a.sfz`): Parser must reject paths escaping the pack root and break cycles with an explicit `Err` rather than infinite recursion or arbitrary file read. *(Pinned in Task 1.)*
2. **Windows backslash paths & `#define` macros in upstream `.sfz` files** (e.g., `#define $EXT flac`, `default_path=Samples\`, `sample=A0v1.$EXT`): Parser must expand `$VAR` macros before path joining and normalize `\`/`/` case-insensitively on Windows/POSIX. *(Pinned in Task 1.)*
3. **Corrupt/truncated OGG/FLAC or missing sample referenced by an `.sfz` region**: Loader must return a descriptive `Err` without panicking, leaving `SfzRegistry` unpoisoned so other instruments continue working. *(Pinned in Task 2.)*
4. **Missing/uninstalled SFZ pack during live playback or offline MP3 export** (`bank == 130` with no loaded `SfzInstrument` on bus): Engine and offline renderer must seamlessly fall back to `.sf2` GM `(if is_drum { 128 } else { 0 }, program, is_drum)` rather than producing silence or failing export. *(Pinned in Task 4.)*
5. **Removing a locally-imported external `.sfz` folder (or moving/deleting that folder outside Harp)**: Removing must strictly unlink the entry from `custom_packs.json` and **never delete any files on disk**; a vanished external folder must report `status: "missing"` without crashing pack listing. *(Pinned in Task 5.)*

---

## File Structure

### New Files
- `src-tauri/src/audio/sfz/mod.rs` — Public SFZ engine exports (`HARP_SFZ_BANK`, `SfzInstrument`, `SfzRegistry`, `SfzEngine`, `SfzBusUpdate`).
- `src-tauri/src/audio/sfz/parser.rs` — SFZ v1 + practical SFZ v2 text preprocessor & parser (`#define`, `#include`, `<control>/<global>/<master>/<group>/<region>/<curve>`, key/vel/CC/keyswitch/round-robin/choke/AHDSR opcodes).
- `src-tauri/src/audio/sfz/loader.rs` — Pure-Rust WAV/FLAC/OGG sample decoder (`hound` + `symphonia`) and shared `SfzRegistry` cache with lazy loading and unused-entry eviction.
- `src-tauri/src/audio/sfz/voice.rs` — Fixed-size 128-voice real-time polyphonic `SfzEngine` (round-robin, choke groups, loops, AHDSR, CC 64/11/7/1, `locc`/`hicc`, `*_oncc`, keyswitches, pitch bend, voice stealing, zero-alloc render).
- `src-tauri/src/sfz_packs.rs` — Pack storage config (`pack_settings.json`), curated 4-pack catalog (`Lean` / `Full` tiers via `ZipArchive` / `RawFileManifest` / `GeneratedSfz`), atomic streaming installer with cancel/progress/validation, and custom `.sfz` folder/ZIP importer.

### Modified Files
- `src-tauri/Cargo.toml` — Add pure-Rust `symphonia` (`pcm`, `wav`, `flac`, `ogg`, `vorbis`) and `zip` (`deflate`, `default-features = false`).
- `src-tauri/src/audio/mod.rs` — Export `pub mod sfz`, add `SfzRegistry`, lock-free `rtrb` SFZ bus-swap & disposal channels, sidechain kick bus wiring, and `AudioEngine` SFZ/sidechain APIs.
- `src-tauri/src/audio/soundfont.rs` — Integrate `HARP_SFZ_BANK = 130`, `sfz_buses`, `SfzEngine`, and automatic `.sf2` fallback into `SynthBackend`.
- `src-tauri/src/audio/mixer.rs` — Add atomic `sidechain_duck` (`0.0..1.0`) per bus and a zero-alloc `SidechainEnvelopeFollower` (< 160 Hz drum/kick detector).
- `src-tauri/src/audio/export.rs` — Add `sfz_instrument_id: Option<String>` and `sidechain_duck: f32` to `MixdownTrack`; preload SFZ instruments and apply identical kick sidechain ducking during offline render.
- `src-tauri/src/audio/stem_midi.rs` — Add `detect_drum_active_window` (rolling drum-stem RMS + transient periodicity) for zero intro/outro phantom drums and 35 ms hi-hat roll velocity preservation.
- `src-tauri/src/midi_import.rs` — Add `sfz_instrument_id: Option<String>` and `default_sidechain_duck: u8` on `ParsedMidiTrack`; add SFZ auto-routing helper; replace GM Solo Violin split with rhythmic `Spiccato` vs. `Sustain` Strings split; tighten Brass glitch filter (`MIDI 40..72`, `>= 0.30 beats`, `vel >= 78`); tighten guitar dedup (`65 ms -> 42 ms`); rebalance `808 Sub Bass` (`72 -> 60`).
- `src-tauri/src/stems.rs` — Pass installed SFZ instrument IDs into `AiMidiPipelineOptions` and wire `detect_drum_active_window` + SFZ auto-routing.
- `src-tauri/src/project.rs` — Add `#[serde(default)] pub sfz_instrument_id: Option<String>` and `#[serde(default)] pub sidechain_duck: f32` to `ProjectTrack`.
- `src-tauri/src/commands.rs` & `src-tauri/src/lib.rs` — Register SFZ pack, storage-folder, custom `.sfz` import, `audio_set_bus_sfz`, and updated `mixer_set_track` commands; manage `SfzPackManager` state.
- `src-tauri/examples/midi_studio_bench.rs` — Load installed Lean SFZ Studio Packs, apply `sidechain_duck` & updated FX presets, and print spectral/loudness/intro-hit verification gates.
- `src/types/daw.ts` & `src/lib/audioApi.ts` — Add SFZ pack/instrument/storage types, `Track.sfzInstrumentId`, `Track.sidechainDuck`, `MixdownTrack` fields, and IPC bindings.
- `src/lib/fxCatalog.ts` — Retune `"nylon-oud-pluck"` (crisp highs, tight room, no chorus mud).
- `src/lib/instruments.ts` — Add helpers to merge installed SFZ voices into category-locked lists with `Studio` badges and GM fallbacks.
- `src/store/usePluginsStore.ts` & `src/components/Dock/PluginsDock.tsx` — Add **Studio Instrument Packs (SFZ)** UI (`Lean`/`Full` selector, Storage Location Bar, Import `.sfz` folder/ZIP, live logs/progress).
- `src/components/SettingsModal.tsx` — Add Pack Storage Folder selector alongside Audio Cache controls.
- `src/components/Timeline/InstrumentPicker.tsx`, `src/components/Timeline/TrackHeader.tsx`, `src/store/useDawStore.ts` — Surface SFZ voices at top of locked categories, bind bus SFZ + fallback on track/project load, expose **"Pump with Kick"** (`sidechainDuck`) control, and show missing-pack install banner on load.

---

## Tasks

### Task 1: Pure-Rust SFZ Text Preprocessor & Parser

**Files:**
- Create: `src-tauri/src/audio/sfz/mod.rs`
- Create: `src-tauri/src/audio/sfz/parser.rs`
- Modify: `src-tauri/src/audio/mod.rs:1-20` (declare `pub mod sfz;`)

**Interfaces:**
- Consumes: standard library `std::path::{Path, PathBuf}`, `std::collections::HashMap`
- Produces:
  - `pub struct ParsedSfz { pub default_path: String, pub initial_cc: HashMap<u8, f32>, pub curves: HashMap<u16, Vec<(f32, f32)>>, pub regions: Vec<SfzRegionSpec>, pub ignored_opcodes: usize }`
  - `pub struct SfzRegionSpec { pub sample: PathBuf, pub lokey: u8, pub hikey: u8, pub pitch_keycenter: u8, pub lovel: u8, pub hivel: u8, pub amp_veltrack: f32, pub tune_cents: f32, pub transpose: i8, pub volume_db: f32, pub amplitude_pct: f32, pub pan: f32, pub offset: usize, pub end: Option<usize>, pub loop_mode: SfzLoopMode, pub loop_start: Option<usize>, pub loop_end: Option<usize>, pub ampeg_attack: f32, pub ampeg_hold: f32, pub ampeg_decay: f32, pub ampeg_sustain: f32, pub ampeg_release: f32, pub trigger: SfzTrigger, pub group: Option<u32>, pub off_by: Option<u32>, pub off_mode: SfzOffMode, pub seq_length: u8, pub seq_position: u8, pub lorand: f32, pub hirand: f32, pub sw_lokey: Option<u8>, pub sw_hikey: Option<u8>, pub sw_last: Option<u8>, pub sw_default: Option<u8>, pub bend_up_cents: f32, pub bend_down_cents: f32, pub note_polyphony: Option<u8>, pub cc_gates: Vec<(u8, f32, f32)>, pub cc_mods: Vec<SfzCcMod> }`
  - `pub fn parse_sfz_file(sfz_path: &Path, pack_root: &Path) -> Result<ParsedSfz, String>`
  - `pub fn parse_note_name(token: &str) -> Option<u8>`

- [ ] **Step 1: Write failing unit tests in `src-tauri/src/audio/sfz/parser.rs`**

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_defines_includes_backslashes_and_hierarchy() {
        let tmp = tempfile_dir("sfz_hier");
        std::fs::write(
            tmp.join("inc.sfz"),
            "<group> lokey=c3 hikey=c4 ampeg_release=0.45\n<region> sample=A0v1.$EXT pitch_keycenter=c3 seq_length=2 seq_position=1\n",
        ).unwrap();
        let main = tmp.join("main.sfz");
        std::fs::write(
            &main,
            "#define $EXT flac\n<control>\ndefault_path=Samples\\\nset_cc7=100\n<global> loop_mode=one_shot\n#include \"inc.sfz\"\n",
        ).unwrap();
        let parsed = parse_sfz_file(&main, &tmp).expect("parse ok");
        assert_eq!(parsed.regions.len(), 1);
        let r = &parsed.regions[0];
        assert_eq!(r.lokey, 48);
        assert_eq!(r.hikey, 60);
        assert_eq!(r.pitch_keycenter, 48);
        assert_eq!(r.seq_length, 2);
        assert_eq!(r.seq_position, 1);
        assert_eq!(r.loop_mode, SfzLoopMode::OneShot);
        assert!(r.sample.ends_with(Path::new("Samples").join("A0v1.flac")));
        assert!((parsed.initial_cc[&7] - 100.0 / 127.0).abs() < 1e-4);
    }

    #[test]
    fn parses_cc_gates_mods_choke_and_keyswitches() {
        let tmp = tempfile_dir("sfz_v2");
        let main = tmp.join("kit.sfz");
        std::fs::write(
            &main,
            "<group> group=1 off_by=1 off_mode=fast sw_lokey=24 sw_hikey=25 sw_default=24\n\
             <region> key=46 sample=oh.wav sw_last=24 locc64=64 hicc64=127 amplitude_oncc11=100 unknown_aria_op=1\n",
        ).unwrap();
        let parsed = parse_sfz_file(&main, &tmp).expect("parse ok");
        let r = &parsed.regions[0];
        assert_eq!(r.lokey, 46);
        assert_eq!(r.hikey, 46);
        assert_eq!(r.group, Some(1));
        assert_eq!(r.off_by, Some(1));
        assert_eq!(r.off_mode, SfzOffMode::Fast);
        assert_eq!(r.sw_last, Some(24));
        assert_eq!(r.cc_gates.len(), 1);
        assert_eq!(r.cc_mods.len(), 1);
        assert_eq!(parsed.ignored_opcodes, 1);
    }

    #[test]
    fn rejects_cyclic_include_and_pack_root_escape() {
        let tmp = tempfile_dir("sfz_sec");
        let a = tmp.join("a.sfz");
        let b = tmp.join("b.sfz");
        std::fs::write(&a, "#include \"b.sfz\"\n").unwrap();
        std::fs::write(&b, "#include \"a.sfz\"\n").unwrap();
        assert!(parse_sfz_file(&a, &tmp).is_err());

        let esc = tmp.join("esc.sfz");
        std::fs::write(&esc, "#include \"../../outside.sfz\"\n").unwrap();
        assert!(parse_sfz_file(&esc, &tmp).is_err());
    }
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test --manifest-path src-tauri/Cargo.toml --offline audio::sfz::parser` (Windows: `BypassSandbox: true`)
Expected: FAIL — `audio::sfz::parser` does not exist yet.

- [ ] **Step 3: Implement `src-tauri/src/audio/sfz/parser.rs` and initial `mod.rs`**

Implement:
- `parse_sfz_file(sfz_path, pack_root)` with canonicalized pack-root containment check and `HashSet<PathBuf>` active-include stack (max include depth 16).
- `#define $KEY value` expansion across lines (sorted longest-key-first to avoid prefix collisions) and `//` comment stripping.
- Opcode tokenizer that preserves spaces inside `sample=...` paths up to the next known opcode token (`[a-z0-9_]+=`) or `<header>` / end-of-line.
- Inheritance cascade: `default -> <global> -> <master> -> <group> -> <region>`.
- Path normalization converting `\` to `/` and joining `default_path` relative to the `.sfz` directory, verifying the resolved sample path stays inside `pack_root`.
- `parse_note_name` supporting numeric `0..=127` and standard SFZ note names (`c-1` = 0, `c3` = 48, `c4` = 60, `f#4` / `gb4` = 66).

- [ ] **Step 4: Run parser tests & clippy**

Run: `cargo test --manifest-path src-tauri/Cargo.toml --offline audio::sfz::parser` (`BypassSandbox: true`) and `cargo clippy --manifest-path src-tauri/Cargo.toml --offline --all-targets -- -D warnings`
Expected: All 3 parser tests PASS, 0 clippy warnings.

---

### Task 2: Pure-Rust Multi-Format Sample Loader (`WAV`/`FLAC`/`OGG`) & `SfzRegistry`

**Files:**
- Modify: `src-tauri/Cargo.toml` (add `symphonia = { version = "0.5", default-features = false, features = ["pcm", "wav", "flac", "ogg", "vorbis"] }` and `zip = { version = "2", default-features = false, features = ["deflate"] }`)
- Create: `src-tauri/src/audio/sfz/loader.rs`
- Modify: `src-tauri/src/audio/sfz/mod.rs`

**Interfaces:**
- Consumes: `parser::{parse_sfz_file, ParsedSfz, SfzRegionSpec}`
- Produces:
  - `pub struct SfzSample { pub sample_rate: u32, pub left: Vec<f32>, pub right: Vec<f32> }`
  - `pub struct SfzRegion { pub spec: SfzRegionSpec, pub sample: Arc<SfzSample> }`
  - `pub struct SfzInstrument { pub id: String, pub name: String, pub sfz_path: PathBuf, pub initial_cc: HashMap<u8, f32>, pub curves: HashMap<u16, Vec<(f32, f32)>>, pub regions: Vec<SfzRegion>, pub approx_ram_bytes: usize }`
  - `pub fn decode_audio_sample(path: &Path) -> Result<SfzSample, String>`
  - `pub fn load_sfz_instrument(id: &str, name: &str, sfz_path: &Path, pack_root: &Path) -> Result<Arc<SfzInstrument>, String>`
  - `pub struct SfzRegistry` with `get_or_load(&self, id, name, sfz_path, pack_root) -> Result<Arc<SfzInstrument>, String>`, `get_cached(&self, id) -> Option<Arc<SfzInstrument>>`, `evict_unused(&self, keep_ids: &HashSet<String>) -> usize`, `invalidate(&self, id: &str)`

- [ ] **Step 1: Add `symphonia` and `zip` to `src-tauri/Cargo.toml` and write failing loader tests in `src-tauri/src/audio/sfz/loader.rs`**

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_wav_sfz_deduplicates_samples_and_evicts_unused() {
        let tmp = tempfile_dir("sfz_load");
        write_test_wav(&tmp.join("tone.wav"), 44_100, 2, 1024);
        let sfz = tmp.join("inst.sfz");
        std::fs::write(
            &sfz,
            "<region> lokey=48 hikey=59 sample=tone.wav\n<region> lokey=60 hikey=72 sample=tone.wav\n",
        ).unwrap();

        let reg = SfzRegistry::new();
        let inst = reg.get_or_load("test:tone", "Tone", &sfz, &tmp).expect("load ok");
        assert_eq!(inst.regions.len(), 2);
        assert!(Arc::ptr_eq(&inst.regions[0].sample, &inst.regions[1].sample));
        assert_eq!(inst.regions[0].sample.left.len(), 1024);

        let inst2 = reg.get_or_load("test:tone", "Tone", &sfz, &tmp).expect("cached");
        assert!(Arc::ptr_eq(&inst, &inst2));
        assert_eq!(reg.evict_unused(&HashSet::new()), 1);
        assert!(reg.get_cached("test:tone").is_none());
    }

    #[test]
    fn corrupt_or_missing_sample_returns_err_without_poisoning_registry() {
        let tmp = tempfile_dir("sfz_err");
        std::fs::write(tmp.join("bad.ogg"), b"not-an-ogg-file").unwrap();
        let bad_sfz = tmp.join("bad.sfz");
        std::fs::write(&bad_sfz, "<region> key=60 sample=bad.ogg\n").unwrap();
        let missing_sfz = tmp.join("missing.sfz");
        std::fs::write(&missing_sfz, "<region> key=60 sample=nope.flac\n").unwrap();

        let reg = SfzRegistry::new();
        assert!(reg.get_or_load("test:bad", "Bad", &bad_sfz, &tmp).is_err());
        assert!(reg.get_or_load("test:missing", "Missing", &missing_sfz, &tmp).is_err());
        assert!(reg.get_cached("test:bad").is_none());
    }
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test --manifest-path src-tauri/Cargo.toml audio::sfz::loader` (`BypassSandbox: true`, online first run to resolve `symphonia`/`zip` in `Cargo.lock`)
Expected: FAIL — `loader` not implemented yet.

- [ ] **Step 3: Implement `decode_audio_sample`, `load_sfz_instrument`, and `SfzRegistry` in `src-tauri/src/audio/sfz/loader.rs`**

- Fast-path uncompressed PCM/float `.wav` via `hound::WavReader`, falling back to `symphonia` for `.ogg`, `.flac`, and non-standard `.wav` (converting mono to stereo by mirroring, clamping NaN/Inf to 0.0).
- Deduplicate sample paths per instrument with a `HashMap<PathBuf, Arc<SfzSample>>` and decode unique samples in parallel via `rayon::par_iter()`.
- Store `RwLock<HashMap<String, Arc<SfzInstrument>>>` in `SfzRegistry` (accessed ONLY off the real-time audio thread).

- [ ] **Step 4: Run loader tests & clippy**

Run: `cargo test --manifest-path src-tauri/Cargo.toml --offline audio::sfz::loader` (`BypassSandbox: true`) and `cargo clippy --manifest-path src-tauri/Cargo.toml --offline --all-targets -- -D warnings`
Expected: PASS, 0 warnings.

---

### Task 3: Real-Time Zero-Allocation Polyphonic `SfzEngine`

**Files:**
- Create: `src-tauri/src/audio/sfz/voice.rs`
- Modify: `src-tauri/src/audio/sfz/mod.rs`

**Interfaces:**
- Consumes: `loader::{SfzInstrument, SfzRegion, SfzSample}`, `crate::audio::fx::MAX_FX_BUSES`
- Produces:
  - `pub const MAX_SFZ_VOICES: usize = 128;`
  - `pub struct SfzEngine` with:
    - `pub fn new() -> Self`
    - `pub fn set_bus_instrument(&mut self, bus: usize, inst: Option<Arc<SfzInstrument>>) -> Option<Arc<SfzInstrument>>` (returns replaced `Arc` so caller pushes it to disposal ring buffer off-thread)
    - `pub fn has_bus_instrument(&self, bus: usize) -> bool`
    - `pub fn note_on(&mut self, bus: usize, note: u8, velocity: u8, sample_rate: f32)`
    - `pub fn note_off(&mut self, bus: usize, note: u8)`
    - `pub fn control_change(&mut self, bus: usize, controller: u8, value: u8)`
    - `pub fn pitch_bend(&mut self, bus: usize, value: u16)`
    - `pub fn all_notes_off(&mut self)`
    - `pub fn reset_deterministic_rng(&mut self, seed: u64)` (for deterministic offline export)
    - `pub fn render_bus_stereo(&mut self, bus: usize, left: &mut [f32], right: &mut [f32], sample_rate: f32) -> bool`

- [ ] **Step 1: Write failing unit tests in `src-tauri/src/audio/sfz/voice.rs`**

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_robin_cycles_and_choke_group_silences_open_hat() {
        let inst = make_test_instrument_with_rr_and_choke();
        let mut engine = SfzEngine::new();
        engine.set_bus_instrument(0, Some(inst));

        // Open hat (note 46, group=1) rings, then closed hat (note 42, off_by=1, off_mode=fast) chokes it
        engine.note_on(0, 46, 100, 48_000.0);
        assert_eq!(engine.active_voice_count(0), 1);
        engine.note_on(0, 42, 100, 48_000.0);
        let mut l = vec![0.0f32; 2048];
        let mut r = vec![0.0f32; 2048];
        engine.render_bus_stereo(0, &mut l, &mut r, 48_000.0);
        assert!(l.iter().all(|s| s.is_finite()));
        // After 42ms fast choke fade + short closed-hat sample, open hat voice is released/stopped
        assert!(engine.active_voice_count_for_note(0, 46) == 0);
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
        engine.note_on(2, 25, 100, 48_000.0); // switch to articulation 25
        engine.note_on(2, 60, 100, 48_000.0);
        assert_eq!(engine.last_triggered_region_idx(2), Some(1));
    }
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test --manifest-path src-tauri/Cargo.toml --offline audio::sfz::voice` (`BypassSandbox: true`)
Expected: FAIL — `voice` module not implemented yet.

- [ ] **Step 3: Implement `SfzEngine` in `src-tauri/src/audio/sfz/voice.rs`**

- Pre-allocate `[SfzVoice; MAX_SFZ_VOICES]` and per-bus `[BusSfzState; MAX_FX_BUSES]` (128-entry CC array initialized from `inst.initial_cc`, active keyswitch note, 128-entry per-key round-robin step counters, pitch bend semitone offset, sustain flag, xorshift64 RNG).
- Voice playback uses cubic/linear fractional sample interpolation (`(sample_rate_src / sample_rate_out) * 2^(semitones/12)`), AHDSR envelope, `loop_continuous`/`loop_sustain`/`one_shot` handling, equal-power stereo pan, CC 11/7/`*_oncc` gain modulation, and soft NaN/Inf sanitization.
- Voice stealing reclaims oldest releasing voice first, then quietest active voice.

- [ ] **Step 4: Run voice tests & clippy**

Run: `cargo test --manifest-path src-tauri/Cargo.toml --offline audio::sfz::voice` (`BypassSandbox: true`) and `cargo clippy --manifest-path src-tauri/Cargo.toml --offline --all-targets -- -D warnings`
Expected: PASS, 0 warnings.

---

### Task 4: Per-Bus `SynthBackend` Integration, Lock-Free Swap, Kick Sidechain Duck & Offline Export Parity

**Files:**
- Modify: `src-tauri/src/audio/soundfont.rs` (`HARP_SFZ_BANK = 130`, wire `SfzEngine` + `.sf2` fallback into `SynthBackend`)
- Modify: `src-tauri/src/audio/mixer.rs` (add `sidechain_duck` atomic + `SidechainEnvelopeFollower`)
- Modify: `src-tauri/src/audio/mod.rs` (add `SfzRegistry`, `rtrb` SFZ swap + disposal queue, kick-bus sidechain envelope tapping in `cpal` callback, `AudioEngine::set_bus_sfz`, `AudioEngine::sfz_registry`)
- Modify: `src-tauri/src/audio/export.rs` (add `sfz_instrument_id: Option<String>` and `sidechain_duck: f32` to `MixdownTrack`, preload SFZ via `SfzRegistry`, apply identical kick sidechain ducking)
- Modify: `src-tauri/src/commands.rs` (add `audio_set_bus_sfz`, extend `mixer_set_track` with optional `sidechain_duck`)

**Interfaces:**
- Consumes: `audio::sfz::{SfzEngine, SfzInstrument, SfzRegistry}`
- Produces:
  - `pub const HARP_SFZ_BANK: u16 = 130;` (exported from `audio::soundfont` and `audio::sfz`)
  - `SynthBackend::set_bus_sfz(&mut self, bus: usize, inst: Option<Arc<SfzInstrument>>) -> Option<Arc<SfzInstrument>>`
  - `AudioEngine::set_bus_sfz(&self, bus: u8, inst: Option<Arc<SfzInstrument>>)`
  - `SharedMixer::set_bus_sidechain_duck(&self, bus: u8, amount: f32)` and `SharedMixer::bus_sidechain_duck(&self, bus: usize) -> f32`
  - `SidechainEnvelopeFollower::process_kick_chunk(&mut self, left: &[f32], right: &[f32], sample_rate: f32) -> f32` (returns smoothed `0.0..1.0` low-end < 160 Hz kick energy)
  - `render_mixdown_to_wav_with_sfz(request, soundfont, sfz_registry, stretch_cache, output_wav, sample_rate, on_progress) -> Result<f64, String>` (existing `render_mixdown_to_wav_with_cache` delegates with `None`)

- [ ] **Step 1: Write failing tests in `soundfont.rs`, `mixer.rs`, and `export.rs`**

Add unit tests:
1. `soundfont::tests::sfz_bank_falls_back_to_gm_when_bus_has_no_sfz_loaded` — `note_on(0, 60, 100, HARP_SFZ_BANK, 48, false)` with no SFZ loaded renders non-zero finite audio from fallback synth instead of silence.
2. `mixer::tests::sidechain_follower_ducks_on_low_kick_and_stays_finite` — feed 60 Hz kick burst into `SidechainEnvelopeFollower`, assert gain reduction `0.55..0.85` at `amount = 0.35`, and returns to `> 0.98` after 350 ms silence.
3. `export::tests::offline_export_renders_sfz_track_and_falls_back_when_missing` — renders a 2-track `MixdownRequest` (one valid SFZ, one missing SFZ ID) and asserts valid non-silent WAV with `0` NaNs.

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test --manifest-path src-tauri/Cargo.toml --offline sfz_bank_falls_back sidechain_follower_ducks offline_export_renders_sfz` (`BypassSandbox: true`)
Expected: FAIL — symbols not defined yet.

- [ ] **Step 3: Implement `SynthBackend`, `SharedMixer`/`SidechainEnvelopeFollower`, `AudioEngine` lock-free swap/disposal, and `export.rs` parity**

- In `SynthBackend`: when `bank == HARP_SFZ_BANK && self.sfz.has_bus_instrument(bus)`, route to `self.sfz`; otherwise if `bank == HARP_SFZ_BANK`, substitute `(if is_drum { 128 } else { 0 }, program)` into `self.inner`. Forward `note_off`, `control_change`, `pitch_bend`, `all_notes_off` to `self.sfz` when `bus_is_sfz[bus]`.
- In `AudioEngine`: create `rtrb::RingBuffer<(usize, Option<Arc<SfzInstrument>>)>(64)` for push and `rtrb::RingBuffer<Arc<SfzInstrument>>(64)` for off-thread disposal (drained on every `set_bus_sfz` / periodic control call).
- In both `cpal` render loop (`audio/mod.rs`) and `export.rs`: track which buses are drum buses (`is_drum`), feed their summed signal through a 1-pole 160 Hz low-pass `SidechainEnvelopeFollower` (attack 3 ms, release 140 ms), and scale any non-drum bus with `sidechain_duck > 0.0` by `1.0 - (env * sidechain_duck * 0.45).clamp(0.0, 0.55)`.

- [ ] **Step 4: Run audio & export tests + clippy**

Run: `cargo test --manifest-path src-tauri/Cargo.toml --offline audio::` (`BypassSandbox: true`) and `cargo clippy --manifest-path src-tauri/Cargo.toml --offline --all-targets -- -D warnings`
Expected: PASS, 0 warnings.

---

### Task 5: Curated Direct-Upstream SFZ Pack Manager, Storage Settings & Local `.sfz` Import

**Files:**
- Create: `src-tauri/src/sfz_packs.rs`
- Modify: `src-tauri/src/commands.rs`
- Modify: `src-tauri/src/lib.rs`

**Interfaces:**
- Consumes: `audio::sfz::parser::parse_sfz_file`, `audio::sfz::loader::decode_audio_sample`, `audio::AudioEngine`
- Produces:
  - `pub const SFZ_PROGRESS_EVENT_NAME: &str = "sfz-pack-progress";`
  - `pub enum SfzPackQuality { Lean, Full }`
  - `pub enum SfzPackStatus { NotInstalled, Installed, Corrupt, Missing }`
  - `pub struct SfzInstrumentEntry { pub id: String, pub pack_id: String, pub name: String, pub category: String, pub sfz_path: PathBuf, pub pack_root: PathBuf, pub fallback_bank: u16, pub fallback_program: u8, pub is_drum: bool }`
  - `pub struct SfzPackItem { pub id: String, pub name: String, pub author: String, pub license: String, pub description: String, pub homepage_url: String, pub lean_approx_bytes: u64, pub full_approx_bytes: u64, pub status: SfzPackStatus, pub installed_quality: Option<SfzPackQuality>, pub installed_bytes: Option<u64>, pub installed_path: Option<String>, pub custom: bool, pub external_reference: bool, pub instruments: Vec<SfzInstrumentEntry> }`
  - `pub struct PackStorageInfo { pub path: String, pub free_bytes: Option<u64>, pub is_default: bool }`
  - `pub struct SfzPackManager` (Tauri managed state) + Tauri commands:
    - `sfz_pack_list`, `sfz_pack_list_instruments`, `sfz_pack_install(pack_id, quality)`, `sfz_pack_cancel`, `sfz_pack_uninstall(pack_id)`
    - `sfz_pack_import_folder(folder_path)`, `sfz_pack_import_zip(zip_path)`, `sfz_pack_relink_folder(pack_id, new_folder_path)`
    - `sfz_pack_get_storage_info`, `sfz_pack_set_storage_dir(new_dir, move_existing)`
  - `pub fn resolve_sfz_instrument(pack_root: &Path, sfz_instrument_id: &str) -> Option<SfzInstrumentEntry>`
  - `pub fn list_installed_sfz_instrument_ids(pack_root: &Path) -> HashSet<String>`

- [ ] **Step 1: Write failing unit tests in `src-tauri/src/sfz_packs.rs`**

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_folder_import_references_in_place_and_uninstall_never_deletes_user_files() {
        let storage = tempfile_dir("sfz_storage");
        let user_dir = tempfile_dir("user_my_strings");
        let sample = user_dir.join("vln.wav");
        write_test_wav(&sample, 44_100, 2, 512);
        std::fs::write(user_dir.join("Violins_Spiccato.sfz"), "<region> lokey=55 hikey=84 sample=vln.wav\n").unwrap();

        let imported = import_custom_sfz_folder(&storage, &user_dir).expect("import ok");
        assert!(imported.external_reference);
        assert_eq!(imported.status, SfzPackStatus::Installed);
        assert_eq!(imported.instruments[0].category, "strings");

        // Uninstall must unlink only and preserve user files
        uninstall_sfz_pack(&storage, &imported.id).expect("unlink ok");
        assert!(sample.is_file());
        assert!(user_dir.join("Violins_Spiccato.sfz").is_file());
    }

    #[test]
    fn vanished_external_folder_reports_missing_status_without_crashing() {
        let storage = tempfile_dir("sfz_storage_missing");
        let user_dir = tempfile_dir("user_temp_pack");
        write_test_wav(&user_dir.join("k.wav"), 44_100, 1, 256);
        std::fs::write(user_dir.join("DrumKit.sfz"), "<region> key=36 sample=k.wav\n").unwrap();

        let imported = import_custom_sfz_folder(&storage, &user_dir).expect("import ok");
        std::fs::remove_dir_all(&user_dir).unwrap();

        let listed = list_sfz_packs_in_dir(&storage);
        let item = listed.iter().find(|p| p.id == imported.id).expect("present");
        assert_eq!(item.status, SfzPackStatus::Missing);
    }

    #[test]
    fn generated_trap_808_sfz_and_lean_salamander_sfz_parse_cleanly() {
        let dir = tempfile_dir("sfz_gen");
        let trap_sfz = generate_trap_808_sfz(&dir, &sample_trap_file_map()).expect("gen trap");
        assert!(trap_sfz.contains("off_by=1"));
        assert!(trap_sfz.contains("key=36"));
        assert!(trap_sfz.contains("key=42"));
        assert!(trap_sfz.contains("key=46"));
    }
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test --manifest-path src-tauri/Cargo.toml --offline sfz_packs::tests` (`BypassSandbox: true`)
Expected: FAIL — `sfz_packs` does not exist yet.

- [ ] **Step 3: Implement `src-tauri/src/sfz_packs.rs` and register commands in `commands.rs` & `lib.rs`**

- Implement the 3 source adapters behind `enum PackSource`:
  - `ZipArchive { urls: Vec<String> }` (streaming download -> `.part` -> pure-Rust `zip::ZipArchive` extraction into staging dir -> atomic rename; used by `meta-guitars-piano` Lean OGG & Full WAV, `vsco2-orchestra` Full, `salamander-grand` Full).
  - `RawFileManifest { files: Vec<(String, String)> }` (bounded 4-way concurrent HTTPS fetch with 3x exponential backoff retry, MB heartbeat, cancel check; used by `vsco2-orchestra` Lean curated articulations, `salamander-grand` Lean 4-layer FLAC subset, `studio-drums` Lean/Full `0x808` + `virtuosity_drums`).
  - `PostInstallGenerateSfz` hook writing Harp's clean layered *Full Strings Spiccato* / *Full Strings Sustain* (VSCO 2), *Lean 4-Layer Salamander Grand*, and GM *Studio Trap/808 Kit* (with kick/snare/clap/choked hats/crash/perc).
- Verify exact live upstream paths for all 4 packs against GitHub (`facebookincubator/Meta-open-sound` releases, `sgossner/VSCO-2-CE` `sfz` branch, `sfzinstruments/SalamanderGrandPiano`, `averagenative/0x808` + `sfzinstruments/virtuosity_drums`) during implementation so every URL resolves with HTTP 200.
- Persist pack install manifest (`pack_manifest.json`) with file list + byte sizes; on scan, verify every manifest file exists and parses cleanly, setting `SfzPackStatus::Corrupt` if damaged.
- Persist storage path in `<app_config_dir>/pack_settings.json` and external/zip custom packs in `<pack_storage>/custom_packs.json`.

- [ ] **Step 4: Run `sfz_packs` tests & clippy**

Run: `cargo test --manifest-path src-tauri/Cargo.toml --offline sfz_packs` (`BypassSandbox: true`) and `cargo clippy --manifest-path src-tauri/Cargo.toml --offline --all-targets -- -D warnings`
Expected: PASS, 0 warnings.

---

### Task 6: Frontend SFZ Pack Store, `PluginsDock` Studio Packs UI & Storage Folder Picker

**Files:**
- Modify: `src/types/daw.ts` (add `SfzPackQuality`, `SfzPackStatus`, `SfzInstrumentEntry`, `SfzPackItem`, `SfzPackProgressEvent`, `PackStorageInfo`, optional `sfzInstrumentId` & `sidechainDuck` on `Track`/`MixdownTrack`)
- Modify: `src/lib/audioApi.ts` (add IPC methods for all `sfz_pack_*` commands, `audioSetBusSfz`, `onSfzPackProgress`, and `sidechainDuck` param on `setMixerTrack`)
- Modify: `src/store/usePluginsStore.ts` (add `sfzPacks`, `sfzInstruments`, `packStorage`, `installingSfzPackId`, `sfzProgress`, actions for install/cancel/uninstall/importFolder/importZip/relink/changeStorageDir)
- Modify: `src/components/Dock/PluginsDock.tsx` (add **Studio Instrument Packs (SFZ)** cards with `Lean` / `Full` selector, license badges, Storage Location Bar with Drive Free Space + Change Folder + Import `.sfz`, and explicit warning badges for `Not Installed` / `Corrupt` / `Folder Missing`)
- Modify: `src/components/SettingsModal.tsx` (add Pack Storage Folder row in Settings)

**Interfaces:**
- Consumes: Tauri commands from Task 4 & Task 5
- Produces: `usePluginsStore` selectors (`sfzPacks`, `sfzInstruments`, `packStorage`) consumed by Task 7

- [ ] **Step 1: Add TypeScript types & IPC methods in `src/types/daw.ts` and `src/lib/audioApi.ts`**

Ensure all IPC parameter/response names match the `#[serde(rename_all = "camelCase")]` Rust structs verbatim (`sfzInstrumentId`, `sidechainDuck`, `leanApproxBytes`, `fullApproxBytes`, `installedQuality`, `externalReference`).

- [ ] **Step 2: Extend `src/store/usePluginsStore.ts`**

Listen to `"sfz-pack-progress"` events once in `init()`, stream `logLine` entries into `logs`, refresh `sfzPacks` + `sfzInstruments` + `packStorage` on completion, and trigger `useDawStore.getState().syncAllBusSfz()` when new packs finish installing so open tracks immediately upgrade from `.sf2` fallback to SFZ.

- [ ] **Step 3: Update `PluginsDock.tsx` and `SettingsModal.tsx`**

- Place **Studio Instrument Packs (SFZ)** first in `PluginsDock.tsx`, followed by **Storage Location Bar** (shows current folder, formatted free GB, `"Change Folder…"`, `"Import .sfz Folder"`, `"Import .sfz .zip"`), then existing `.sf2` SoundFonts and AI MIDI Engine.
- Each SFZ pack card has a segmented **`Lean (~XX MB)` / `Full (~X.X GB)`** toggle, explicit negative/warning status badge (`Not Installed`, `Corrupt — Reinstall`, `Folder Missing`), and `"Upgrade to Full"` when Lean is installed.
- Clicking Remove on an `externalReference` custom pack shows label `"Unlink (keeps files)"`.

- [ ] **Step 4: Verify TypeScript compilation & Vite production build**

Run: `pnpm build`
Expected: PASS, 0 TypeScript/Vite errors.

---

### Task 7: Category-Locked Instrument Picker, Project Persistence, Sidechain Control & Missing-Pack Banner

**Files:**
- Modify: `src/lib/instruments.ts` (helpers `sfzEntryToInstrumentDef`, `isSfzInstrumentId`, `getInstrumentById` resolving installed SFZ entries + GM fallback)
- Modify: `src/components/Timeline/InstrumentPicker.tsx` (render installed SFZ voices at the top of the locked category with a `Studio` badge)
- Modify: `src/components/Timeline/TrackHeader.tsx` (or `FxRackDock.tsx` — add compact beginner-friendly **"Pump with Kick"** `sidechainDuck` slider `0–100%` on non-drum melodic tracks)
- Modify: `src/store/useDawStore.ts` (add `sfzInstrumentId` & `sidechainDuck` handling in track creation, instrument change, `syncAllBusSfz`, mixer sync, project save/load, offline export, and `missingSfzPacks` non-blocking banner state)
- Modify: `src-tauri/src/project.rs` (add `#[serde(default)] pub sfz_instrument_id: Option<String>` and `#[serde(default)] pub sidechain_duck: f32` on `ProjectTrack`)

**Interfaces:**
- Consumes: `usePluginsStore.sfzInstruments`, `audioApi.setBusSfz`, `audioApi.setMixerTrack`
- Produces: Complete end-to-end UI + persistence wiring for SFZ tracks and kick sidechain ducking.

- [ ] **Step 1: Write failing backward-compatibility test in `src-tauri/src/project.rs`**

```rust
#[test]
fn project_track_deserializes_legacy_json_without_sfz_or_sidechain_and_roundtrips_new_fields() {
    let legacy = r#"{"id":"t1","name":"Strings","preset":"strings","instrumentId":"gm-strings-ensemble","midiChannel":2,"color":"#F472B6","volume":85,"octave":4,"mic":{}}"#;
    let parsed: ProjectTrack = serde_json::from_str(legacy).expect("legacy ok");
    assert_eq!(parsed.sfz_instrument_id, None);
    assert_eq!(parsed.sidechain_duck, 0.0);

    let mut upgraded = parsed;
    upgraded.sfz_instrument_id = Some("vsco2-orchestra:strings-spiccato".into());
    upgraded.sidechain_duck = 28.0;
    let json = serde_json::to_string(&upgraded).unwrap();
    let rt: ProjectTrack = serde_json::from_str(&json).unwrap();
    assert_eq!(rt.sfz_instrument_id.as_deref(), Some("vsco2-orchestra:strings-spiccato"));
    assert!((rt.sidechain_duck - 28.0).abs() < 1e-4);
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test --manifest-path src-tauri/Cargo.toml --offline project_track_deserializes_legacy_json` (`BypassSandbox: true`)
Expected: FAIL — `sfz_instrument_id` and `sidechain_duck` fields missing on `ProjectTrack`.

- [ ] **Step 3: Implement `project.rs` fields, `instruments.ts`, `InstrumentPicker.tsx`, `useDawStore.ts`, and `TrackHeader`/`FxRackDock` sidechain UI**

- When user selects an SFZ voice in `InstrumentPicker`, set `track.instrumentId = entry.id`, `track.sfzInstrumentId = entry.id`, and invoke `audioApi.setBusSfz(track.midiChannel, entry.id)`. Scheduled notes emit `bank: 130`, `program: entry.fallbackProgram`, `isDrum: entry.isDrum` so missing packs auto-fallback to `.sf2`.
- On `loadProject`: compute any tracks whose `sfzInstrumentId` is not in `usePluginsStore.getState().sfzInstruments`; populate `missingSfzPackIds` and show a dismissible banner in `App.tsx` / `TimelineZone.tsx` with a 1-click **"Install Studio Pack"** button while audio plays immediately via `.sf2`.
- Keep Instrument Picker strictly category-locked (Drums only shows Drum SFZ/SF2, Strings only shows Strings SFZ/SF2, etc.).

- [ ] **Step 4: Run Rust project tests, clippy, and `pnpm build`**

Run: `cargo test --manifest-path src-tauri/Cargo.toml --offline project::` (`BypassSandbox: true`), `cargo clippy --manifest-path src-tauri/Cargo.toml --offline --all-targets -- -D warnings`, and `pnpm build`
Expected: All PASS, 0 warnings/errors.

---

### Task 8: 90% Test-Track Musicality, Transcription, Articulation Split & Mix Upgrades

**Files:**
- Modify: `src-tauri/src/audio/stem_midi.rs` (add `detect_drum_active_window` + preserve 35 ms trap hi-hat roll velocity dynamics)
- Modify: `src-tauri/src/midi_import.rs` (add `sfz_instrument_id` & `default_sidechain_duck` to `ParsedMidiTrack`; implement `apply_installed_sfz_routing`; replace GM Solo Violin split with rhythmic `Spiccato` vs. `Sustain` Strings split; tighten Brass glitch filter; reduce guitar dedup `65 ms -> 42 ms`; rebalance `808 Sub Bass` `72 -> 60`)
- Modify: `src-tauri/src/stems.rs` (pass installed SFZ IDs into `AiMidiPipelineOptions`, call `detect_drum_active_window` on `drums.wav`, wire `apply_installed_sfz_routing`)
- Modify: `src/lib/fxCatalog.ts` (retune `"nylon-oud-pluck"` to bright flamenco/oud presence)
- Modify: `src/store/useDawStore.ts` (apply `ParsedMidiTrack.sfzInstrumentId` and `defaultSidechainDuck` when importing Full MIDI tracks)

**Interfaces:**
- Consumes: `sfz_packs::list_installed_sfz_instrument_ids`, `audio::sfz::HARP_SFZ_BANK`
- Produces:
  - `pub fn detect_drum_active_window(samples: &[f32], sample_rate: u32) -> Option<(f64, f64)>` in `stem_midi.rs`
  - `pub fn apply_installed_sfz_routing(tracks: &mut [ParsedMidiTrack], installed_sfz_ids: &HashSet<String>, is_electronic_trap: bool)` in `midi_import.rs`

- [ ] **Step 1: Write failing unit tests in `stem_midi.rs` and `midi_import.rs`**

```rust
// stem_midi.rs
#[test]
fn detect_drum_active_window_ignores_quiet_intro_booms_and_finds_beat_drop() {
    // 15s quiet low boom + 20s periodic crisp snare/hat groove + 10s quiet tail
    let sr = 48_000u32;
    let samples = synth_intro_then_groove_then_outro(sr);
    let (start_sec, end_sec) = detect_drum_active_window(&samples, sr).expect("window");
    assert!(start_sec >= 14.5 && start_sec <= 16.0, "start={start_sec}");
    assert!(end_sec >= 34.0 && end_sec <= 36.5, "end={end_sec}");
}

// midi_import.rs
#[test]
fn dense_strings_split_into_spiccato_and_sustain_and_route_to_installed_sfz() {
    let mut tracks = vec![make_dense_mixed_strings_and_glitch_brass_tracks()];
    enhance_ai_midi_tracks_with_key(&mut tracks, 120.0, None, Some("C# Minor"), true);
    let installed: HashSet<String> = [
        "vsco2-orchestra:strings-spiccato",
        "vsco2-orchestra:strings-sustain",
        "vsco2-orchestra:brass-section",
        "meta-guitars-piano:nylon-guitar",
        "studio-drums:trap-808",
    ].into_iter().map(String::from).collect();
    apply_installed_sfz_routing(&mut tracks, &installed, true);

    assert!(tracks.iter().any(|t| t.sfz_instrument_id.as_deref() == Some("vsco2-orchestra:strings-spiccato") && t.bank == HARP_SFZ_BANK));
    assert!(tracks.iter().any(|t| t.sfz_instrument_id.as_deref() == Some("vsco2-orchestra:strings-sustain") && t.default_sidechain_duck >= 20));
    assert!(!tracks.iter().any(|t| t.program == 40)); // no thin GM Solo Violin
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test --manifest-path src-tauri/Cargo.toml --offline detect_drum_active_window dense_strings_split_into_spiccato` (`BypassSandbox: true`)
Expected: FAIL — new functions not implemented yet.

- [ ] **Step 3: Implement `detect_drum_active_window`, Spiccato/Sustain split, Brass filter, Guitar dedup/FX, Hi-Hat roll preservation, Sub rebalance & SFZ auto-routing**

- `detect_drum_active_window`: compute 0.5 s hop mid+high-band (> 250 Hz) transient RMS; find first window where 3+ consecutive seconds exceed 28% of p95 mid/high RMS (filtering out slow sub-only ambient booms in intro/outro).
- Hi-hat dedup window in `fuse_hybrid_drums`: `35 ms` for `HiHatClosed`/`HiHatOpen` (preserving 1/32 trap rolls with natural velocity contour) while keeping `65 ms` for kick/snare/clap.
- Strings split in `enhance_ai_midi_tracks_with_key`: partition dense strings into **Spiccato Strings** (`duration_beats < 0.55` or fast runs with IOI `< 0.30` beats, `fx_preset = "orchestral-staccato"`, `volume = 88`, `pan = -10`) and **Sustain Strings** (`duration_beats >= 0.55` or intro/outro chords, `fx_preset = "cinematic-strings"`, `volume = 86`, `pan = +12`, `default_sidechain_duck = 28`).
- Brass filter: keep only `MIDI 40..=72`, `duration_beats >= 0.30`, `velocity >= 78`.
- Guitar: `clean_plucked_guitar_notes` dedup `42 ms`, min glitch `< 30 ms && vel < 48`; retune `"nylon-oud-pluck"` in `src/lib/fxCatalog.ts` (`eq3: 44/54/60`, `reverb: mix 20, size 40, tone 62`, no chorus, `pingPongDelay: mix 8`).
- `default_track_mix`: `"bass" => (60, 0)` (for 808 sub), `"strings" => (88, 12 * side)`, `"guitar" => (84, -14 * side)`; soften isolated intro/outro 808 sub notes outside the active drum window with gentler velocity & longer legato overlap so ambient sections feel smooth rather than dry "boops".

- [ ] **Step 4: Run Rust tests, clippy, and `pnpm build`**

Run: `cargo test --manifest-path src-tauri/Cargo.toml --offline` (`BypassSandbox: true`), `cargo clippy --manifest-path src-tauri/Cargo.toml --offline --all-targets -- -D warnings`, `pnpm build`
Expected: All PASS, 0 warnings/errors.

---

### Task 9: End-to-End Test-Track Verification & Iterative 90% Mix Tuning

**Files:**
- Modify: `src-tauri/examples/midi_studio_bench.rs` (load installed Lean SFZ packs via `SfzRegistry`, mirror updated `"nylon-oud-pluck"` FX + `sidechain_duck`, print spectral band shares + `drum_hits_0_15s` + loudness vs. original)

**Interfaces:**
- Consumes: `sfz_packs` (real Lean pack install + scan), `audio::sfz::SfzRegistry`, `audio::export::render_mixdown_to_wav_with_sfz`, `stems` / `midi_import`
- Produces: Verified pure-MIDI rendered audio (`out_v5/rendered_pure_midi.wav`) meeting all quantitative & qualitative ~90% comparability gates against `uploaded_media_1797509401588.mp3`.

- [ ] **Step 1: Update `src-tauri/examples/midi_studio_bench.rs` to support SFZ pack installation/loading and sidechain ducking**

Add optional `--sfz-dir <path>` and `--install-lean-packs` flags so the benchmark exercises the real Lean Studio Packs (`vsco2-orchestra`, `meta-guitars-piano`, `studio-drums`, `salamander-grand`) and renders through `render_mixdown_to_wav_with_sfz`.

- [ ] **Step 2: Download Lean Curated Studio Packs & run benchmark on `uploaded_media_1797509401588.mp3`**

Run `cargo run --release --manifest-path src-tauri/Cargo.toml --example midi_studio_bench -- ...` (`BypassSandbox: true`) using the cached Demucs stems (`scratch/bench/demucs_out/htdemucs_6s/input_48k`) and verify quantitative metrics:
- `drum_hits_0_15s == 0`
- `Sub (30–80 Hz)` band share within `±6%` of original (`~61.3%`)
- `LowMid (200–800 Hz)` band share in `8–15%` range (up from `2.78%`)
- Overall RMS within `±2.0 dB` of `-18.27 dBFS`, Peak `< -0.8 dBFS`, `NaNs == 0`

- [ ] **Step 3: Direct A/B Audio Listening & Final Tuning Loop**

Slice short MP3 previews (intro `0:00–0:20`, verse `0:15–0:45`, solo guitar `1:20–1:38`, orchestral drop `0:48–1:18`) via FFmpeg and listen directly with `read_file` against `uploaded_media_1797509401588.mp3`. Tune per-track gains, Spiccato/Sustain split balance, guitar EQ, or sidechain amount if any sonic flaw remains, then re-verify.

- [ ] **Step 4: Final Full-Repo Verification Gate**

Run:
1. `cargo clippy --manifest-path src-tauri/Cargo.toml --offline --all-targets -- -D warnings`
2. `cargo clippy --manifest-path src-tauri/Cargo.toml --offline --examples -- -D warnings`
3. `cargo test --manifest-path src-tauri/Cargo.toml --offline` (`BypassSandbox: true`)
4. `pnpm build`
Expected: 0 warnings, 100% tests passing, 0 frontend build errors.
