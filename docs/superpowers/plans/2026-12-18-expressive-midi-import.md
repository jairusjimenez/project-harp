# Expressive MIDI Song Import & Studio Sound Packs Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Upgrade Project Harp's Song Import → Full MIDI pipeline and Rust MIDI synth engine so imported songs play back and export with audio-guided dynamics, smooth sustained phrasing, clean drum grooves, balanced auto-mix defaults, and one-click MIT-licensed Studio Sound Packs (`MuseScore General` & `FluidR3 GM`).

**Architecture:** Expand the lock-free audio engine to 32 isolated buses with single-source reverb awareness and full MIDI CC (`CC 1`, `CC 11`, `CC 64`, `CC 91/93`) + Pitch Bend sequencing in both live playback and offline MP3 export. Add a pure-Rust 4-band RMS dynamics & expression analyzer (`dynamics.rs`) that feeds an AI-only MIDI enhancement pass (`midi_import.rs` + `stems.rs`) while keeping direct `.mid` imports faithful, and expand `soundpacks.rs` + `PluginsDock` with mirror-fallback Studio Sound Packs and local `.sf2` import.

**Tech Stack:** Rust (`rustysynth 1.3`, `midly 0.5`, `cpal 0.15`, `rtrb 0.3`, `hound 3.5.1`, `reqwest 0.12`), Tauri v2, React 19 + TypeScript + Zustand + Tailwind CSS v4.

**Spec:** `docs/superpowers/specs/2026-12-18-expressive-midi-import-design.md`

## Global Constraints

- **Real-time audio safety:** Zero heap allocations, mutex locks, file I/O, or `O(N)` full-song scans inside the `cpal` callback (`src-tauri/src/audio/mod.rs`). Replaced `Vec`s must be pushed to `garbage_tx` (`AudioGarbage`) to drop on `harp-audio-host`.
- **`rustysynth 1.3` CC boundary:** Use `CC 11` (Expression), `CC 64` (Sustain), `CC 1` (Modulation), `CC 91/93` (Reverb/Chorus), and `0xE0` (Pitch Bend). Do **not** rely on `CC 72`/`CC 73` envelope overrides.
- **Cross-platform Rust:** All audio analysis, MIDI post-processing, sequencer control events, and SoundPack management must compile on both desktop and mobile targets (desktop-only subprocess/CLI code stays under `#[cfg(desktop)]`).
- **Backwards compatibility:** Existing `project.json` files without `controlEvents` must deserialize cleanly via `#[serde(default)]`.
- **Workspace rules (`AGENTS.md`):** Bare sidecar names only; never show positive "Ready"/"Active" badges when a backend readiness probe returns `false`; do not commit unrelated pre-existing uncommitted workspace files until final release (`v1.1.0 - (...)`).
- **Windows test note:** `cargo test` requires MSVC `link.exe` (run with `BypassSandbox: true` if sandboxed `link.exe` lookup fails); `cargo clippy --manifest-path src-tauri/Cargo.toml --offline --all-targets -- -D warnings` and `pnpm build` must pass with 0 warnings/errors.

## Review Focus

1. **Seek / loop / stop mid-sustain or mid-swell:** Pressing Stop or seeking/looping while `CC 64 = 127` or `CC 11 = 48` is active must reset controllers cleanly and chase the latest CC/PitchBend values at the target beat so no note hangs or stays dimmed -> pinned in **Task 2**.
2. **All-silent or ultra-quiet WAV input:** Feeding a silent or near-zero WAV into `AudioDynamicsEnvelope` must never divide by zero, emit `NaN`/`Inf`, or clamp velocities to `0` -> pinned in **Task 3**.
3. **Direct `.mid` import fidelity:** Importing a hand-authored `.mid` file via `parse_midi_file` must preserve native CCs/PitchBends, intentional staccato durations, and 32nd-note drum rolls without running AI stitching, synthetic `CC 64`, or `35 ms` drum dedup -> pinned in **Task 4**.
4. **Dense 18+ track `Stems + Full MIDI` import & untouched blank-project replacement:** Bus assignment must stay collision-free across `0..32`, replace untouched empty placeholder tracks on import, and keep user tracks that already contain notes/clips -> pinned in **Task 5**.
5. **Corrupt/non-`.sf2` local file import & failing primary mirror:** `soundpack_import_local` must reject non-RIFF/sfbk files without creating partial files in `AppData/soundfonts/`, and multi-mirror downloads must fall back cleanly to the next URL -> pinned in **Task 6**.

---

## File Structure Map

- **Create:** `src-tauri/src/audio/dynamics.rs` — 4-band RMS loudness extractor (`AudioDynamicsEnvelope`), per-note velocity mapper, and sustained-track `CC 11` expression curve generator.
- **Modify:** `src-tauri/src/audio/fx.rs` — `MAX_FX_BUSES = 32`, `FxChainConfig::has_reverb()`.
- **Modify:** `src-tauri/src/audio/soundfont.rs` — 32-bus `SoundFontBank`, `control_change`, `pitch_bend`, `reset_controllers_all`, per-bus FX reverb awareness (`set_bus_fx_has_reverb`), Bass/Drum zero-reverb rule.
- **Modify:** `src-tauri/src/audio/synth.rs` — 32-bus channel support, basic `CC 11` expression gain & `CC 64` sustain hold in `FallbackSynth`.
- **Modify:** `src-tauri/src/audio/sequencer.rs` — `ControlEventKind`, `ScheduledControlEvent`, `sort_scheduled_controls`, `replace_controls`, `chase_controls_to`, `O(log N)` control dispatch in `process_window`, `stop_all` controller reset.
- **Modify:** `src-tauri/src/audio/mod.rs` — `pub mod dynamics;`, `ctrl_tx`/`ctrl_rx` ring buffer, `AudioGarbage::Controls`, `sync_sequencer_controls`, bus reverb sync on `fx_rx`, seek/loop `chase_controls_to`.
- **Modify:** `src-tauri/src/audio/export.rs` — `MixdownTrack.control_events`, offline `TimelineSequencer` control loading + per-bus FX reverb sync.
- **Modify:** `src-tauri/src/midi_import.rs` — `TranscribedControlEvent`, native CC/PitchBend parsing, `ParsedMidiTrack.{control_events, default_volume, default_pan}`, AI enhancement pass (`enhance_ai_midi_tracks`), `45 ms` drum de-flam, GM patch softening & duplicate-program merging, `"warm-piano-hall"` / `"lush-synth-space"` FX mapping.
- **Modify:** `src-tauri/src/stems.rs` — `SongImportRequest.auto_enhance` (with serde alias `"autoApplyFx"`), wire `AudioDynamicsEnvelope` + `enhance_ai_midi_tracks` into `run_ai_full_midi_pipeline`.
- **Modify:** `src-tauri/src/project.rs` — `ProjectControlEvent`, `#[serde(default)] pub control_events` on `ProjectTrack`.
- **Modify:** `src-tauri/src/soundpacks.rs` — `MuseScore General` & `FluidR3 GM` in `SOUND_PACK_CATALOG`, `recommended` badge flag, multi-mirror `download_urls`, `60 s` read timeout, custom local `.sf2` import & discovery (`import_local_sf2`).
- **Modify:** `src-tauri/src/commands.rs` & `src-tauri/src/lib.rs` — Register `sequencer_sync_controls` and `soundpack_import_local`.
- **Modify:** `src/types/daw.ts`, `src/lib/fxCatalog.ts`, `src/lib/audioApi.ts`, `src/store/useDawStore.ts`, `src/components/SongImporterModal.tsx`, `src/store/usePluginsStore.ts`, `src/components/Dock/PluginsDock.tsx`.

---

### Task 1: Expand Engine to 32 Buses & Clean Per-Bus SF2 Reverb Control

**Files:**
- Modify: `src-tauri/src/audio/fx.rs:13` (and `FxChainConfig` methods)
- Modify: `src-tauri/src/audio/soundfont.rs:86-244`
- Modify: `src-tauri/src/audio/sequencer.rs:99-165`
- Modify: `src-tauri/src/audio/mod.rs:918-922`
- Modify: `src-tauri/src/audio/export.rs:173-286`

**Interfaces:**
- Consumes: `crate::audio::fx::MAX_FX_BUSES`
- Produces:
  - `pub const MAX_FX_BUSES: usize = 32;` in `src-tauri/src/audio/fx.rs`
  - `FxChainConfig::has_reverb(&self) -> bool` in `src-tauri/src/audio/fx.rs`
  - `SynthBackend::set_bus_fx_has_reverb(&mut self, bus: usize, has_reverb: bool)` in `src-tauri/src/audio/soundfont.rs`
  - `pub fn resolve_sf2_reverb_send(is_drum: bool, program: u8, fx_has_reverb: bool) -> u8` in `src-tauri/src/audio/soundfont.rs`

- [ ] **Step 1: Write failing tests for 32-bus capacity and single-source SF2 reverb send rules**

Add unit tests in `src-tauri/src/audio/soundfont.rs` and `src-tauri/src/audio/fx.rs`:
```rust
#[test]
fn sf2_reverb_send_zeroes_bass_drums_and_fx_reverb_buses() {
    assert_eq!(resolve_sf2_reverb_send(true, 0, false), 0);   // Drums always dry internally
    assert_eq!(resolve_sf2_reverb_send(false, 33, false), 0); // Finger Bass always dry internally
    assert_eq!(resolve_sf2_reverb_send(false, 43, false), 0); // Contrabass always dry internally
    assert_eq!(resolve_sf2_reverb_send(false, 48, true), 0);  // Strings with FX Rack Reverb -> 0
    assert_eq!(resolve_sf2_reverb_send(false, 0, false), 24); // Raw Piano without FX Reverb -> gentle 24
}

#[test]
fn engine_supports_32_isolated_buses() {
    assert_eq!(MAX_FX_BUSES, 32);
    let mut backend = SynthBackend::fallback();
    backend.note_on(25, 64, 100, 0, 48, false, 48_000.0);
    let mut l = vec![0.0f32; 256];
    let mut r = vec![0.0f32; 256];
    assert!(backend.render_bus_stereo(25, &mut l, &mut r, 48_000.0));
    assert!(l.iter().any(|&s| s.abs() > 0.01));
}
```
And in `src-tauri/src/audio/fx.rs`:
```rust
#[test]
fn fx_chain_config_reports_active_reverb_respecting_bypass() {
    let mut params = FxParams::default();
    params.slots = Some(vec![FxSlot {
        id: "r1".into(),
        effect: FxEffectType::Reverb,
        enabled: true,
        mix: 40,
        param1: 50,
        param2: 50,
        param3: 50,
    }]);
    assert!(FxChainConfig::from_params(&params).has_reverb());
    params.bypassed = true;
    assert!(!FxChainConfig::from_params(&params).has_reverb());
}
```

- [ ] **Step 2: Run tests to verify failure**

Run: `cargo test --manifest-path src-tauri/Cargo.toml --offline sf2_reverb_send_zeroes_bass_drums_and_fx_reverb_buses`
Expected: FAIL (compile error: `resolve_sf2_reverb_send` not found, `MAX_FX_BUSES` is 16).

- [ ] **Step 3: Implement 32-bus constant, `has_reverb()`, and `SoundFontBank` spatial send rules**

1. In `src-tauri/src/audio/fx.rs`: change `pub const MAX_FX_BUSES: usize = 32;` and add `pub fn has_reverb(&self) -> bool` on `FxChainConfig` (returns `!self.bypassed && self.slots[..self.slot_count].iter().any(|s| s.enabled && s.effect == FxEffectType::Reverb)`).
2. In `src-tauri/src/audio/sequencer.rs`: replace hardcoded `% 16` with `% MAX_FX_BUSES` (`(n.channel as usize % MAX_FX_BUSES) as u8`).
3. In `src-tauri/src/audio/soundfont.rs`:
   - Add `pub fn resolve_sf2_reverb_send(is_drum: bool, program: u8, fx_has_reverb: bool) -> u8` returning `0` when `is_drum || matches!(program, 32..=39 | 43) || fx_has_reverb`, else `24`.
   - Track `bus_fx_has_reverb: [bool; MAX_FX_BUSES]` and `bus_is_drum: [bool; MAX_FX_BUSES]` on `SoundFontBank`.
   - In `SoundFontBank::new`, initialize every synth bus with `CC 91 = 0` and `CC 93 = 0` on MIDI channels `0` and `9`.
   - On `note_on` program/bank changes and on `set_bus_fx_has_reverb(bus, has_reverb)`, send `CC 91 = resolve_sf2_reverb_send(...)` and `CC 93 = 0` to the active MIDI channel of that bus (never forcing chorus).
4. In `src-tauri/src/audio/mod.rs` (`fx_rx` handling and `sf_rx` hot-swap): call `self.backend.set_bus_fx_has_reverb(idx, self.fx_chains[idx].config().has_reverb())` (and sync all buses on SoundFont hot-swap).
5. In `src-tauri/src/audio/export.rs`: after initializing `backend` and `fx_chains`, call `backend.set_bus_fx_has_reverb(bus, fx_chains[bus].config().has_reverb())` for every bus `0..MAX_FX_BUSES`.

- [ ] **Step 4: Run tests and clippy to verify Task 1 passes**

Run: `cargo test --manifest-path src-tauri/Cargo.toml --offline` and `cargo clippy --manifest-path src-tauri/Cargo.toml --offline --all-targets -- -D warnings`
Expected: All existing + 3 new tests PASS, 0 clippy warnings.

---

### Task 2: Expressive MIDI Sequencer & Synth Control Events (`CC 11`, `CC 64`, `CC 1`, `PitchBend`)

**Files:**
- Modify: `src-tauri/src/audio/sequencer.rs`
- Modify: `src-tauri/src/audio/soundfont.rs`
- Modify: `src-tauri/src/audio/synth.rs`
- Modify: `src-tauri/src/audio/mod.rs`
- Modify: `src-tauri/src/audio/export.rs`
- Modify: `src-tauri/src/commands.rs`
- Modify: `src-tauri/src/lib.rs`

**Interfaces:**
- Consumes: `MAX_FX_BUSES` (Task 1)
- Produces:
  - `ControlEventKind` (`Cc { controller: u8, value: u8 }` | `PitchBend { value: u16 }`) and `ScheduledControlEvent { pub channel: u8, pub beat: f64, pub kind: ControlEventKind }` in `src-tauri/src/audio/sequencer.rs`
  - `pub fn sort_scheduled_controls(controls: &mut [ScheduledControlEvent])` in `src-tauri/src/audio/sequencer.rs`
  - `TimelineSequencer::replace_controls(&mut self, controls: Vec<ScheduledControlEvent>) -> Vec<ScheduledControlEvent>`
  - `TimelineSequencer::chase_controls_to(&self, target_beat: f64, backend: &mut SynthBackend)`
  - `SynthBackend::control_change(&mut self, channel: u8, controller: u8, value: u8)`, `pitch_bend(&mut self, channel: u8, value14: u16)`, `reset_controllers_all(&mut self)`
  - Tauri command `sequencer_sync_controls(controls: Vec<ScheduledControlEvent>)` registered in `src-tauri/src/lib.rs`
  - `MixdownTrack.control_events: Vec<ScheduledControlEvent>` (`#[serde(default)]`) in `src-tauri/src/audio/export.rs`

- [ ] **Step 1: Write failing tests for CC 11 / CC 64 playback, seek chasing, stop reset, and offline export parity**

Add tests in `src-tauri/src/audio/sequencer.rs` (pinning **Review Focus #1**):
```rust
#[test]
fn sequencer_chases_expression_and_sustain_on_seek_and_resets_on_stop() {
    let sr = 48_000.0;
    let mut seq = TimelineSequencer::new();
    let mut backend = SynthBackend::fallback();

    seq.replace_notes(vec![ScheduledNote {
        channel: 0, bank: 0, program: 48, is_drum: false,
        note: 60, velocity: 100, start_beat: 0.0, duration_beats: 1.0,
    }]);
    seq.replace_controls(vec![
        ScheduledControlEvent { channel: 0, beat: 0.0, kind: ControlEventKind::Cc { controller: 64, value: 127 } },
        ScheduledControlEvent { channel: 0, beat: 0.5, kind: ControlEventKind::Cc { controller: 11, value: 48 } },
    ]);

    // Trigger note with sustain ON: after end_beat=1.0, voice must still be audible until sustain lifts
    seq.process_window(0.0, 0.25, true, sr, &mut backend);
    seq.process_window(0.9, 1.1, false, sr, &mut backend);
    let (mut l, mut r) = (vec![0.0f32; 512], vec![0.0f32; 512]);
    backend.render_stereo(&mut l, &mut r, sr);
    let sustained_peak = l.iter().fold(0.0f32, |a, &x| a.max(x.abs()));
    assert!(sustained_peak > 0.02, "CC 64 sustain should hold note past note_off, got {sustained_peak}");

    // Stop must lift sustain & restore CC 11 to 127
    seq.stop_all(&mut backend);
    assert_eq!(backend.debug_channel_expression(0), 127);
    assert!(!backend.debug_channel_sustain(0));

    // Seeking to beat 0.75 must chase CC 11 = 48 and CC 64 = ON
    seq.chase_controls_to(0.75, &mut backend);
    assert_eq!(backend.debug_channel_expression(0), 48);
    assert!(backend.debug_channel_sustain(0));
}
```
And in `src-tauri/src/audio/export.rs`:
```rust
#[test]
fn offline_export_honors_cc11_expression_controls() {
    // Render identical single-note mixdown at CC 11 = 127 vs CC 11 = 40;
    // assert CC 11 = 40 RMS is measurably quieter (< 0.55x) than CC 11 = 127.
}
```

- [ ] **Step 2: Run tests to verify failure**

Run: `cargo test --manifest-path src-tauri/Cargo.toml --offline sequencer_chases_expression_and_sustain`
Expected: FAIL (`ControlEventKind` / `ScheduledControlEvent` not defined).

- [ ] **Step 3: Implement control events in `synth.rs`, `soundfont.rs`, `sequencer.rs`, `mod.rs`, `export.rs`, `commands.rs`, `lib.rs`**

1. **`synth.rs` (`FallbackSynth`):**
   - Store `channel_expression: [u8; MAX_FX_BUSES]` (default `127`), `channel_sustain: [bool; MAX_FX_BUSES]` (default `false`), and `sustained_release_pending: bool` on `Voice`.
   - When `note_off` arrives while `channel_sustain[bus]` is `true`, set `v.sustained_release_pending = true` instead of releasing immediately; when `CC 64 < 64` arrives, release all voices on that bus with `sustained_release_pending`.
   - Multiply rendered melodic voice amplitude by `(channel_expression[bus] as f32 / 127.0)`.
   - Implement `control_change`, `reset_controllers_all`, and test getters `debug_channel_expression` / `debug_channel_sustain`.
2. **`soundfont.rs` (`SynthBackend`):**
   - Add `control_change(channel, cc, value)` (clamps `cc`/`value` to `0..=127`; dispatches `0xB0` to MIDI ch `0` on melodic bus or ch `9` on drum bus), `pitch_bend(channel, value14)` (splits `value14.min(16383)` into `lsb = val & 0x7F`, `msb = (val >> 7) & 0x7F`, dispatches `0xE0`), and `reset_controllers_all()` (sends `CC 64 = 0`, `CC 11 = 127`, `CC 1 = 0`, `PitchBend = 8192` on every bus).
3. **`sequencer.rs`:**
   - Define `#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)] #[serde(tag = "type", rename_all = "camelCase")] pub enum ControlEventKind { Cc { controller: u8, value: u8 }, PitchBend { value: u16 } }` and `ScheduledControlEvent`.
   - Store `controls: Vec<ScheduledControlEvent>` on `TimelineSequencer`, sorted via `sort_scheduled_controls`.
   - In `process_window`: dispatch controls in `[start_bound, curr_beat)` via `partition_point` **before** note-ons so `CC 11`/`CC 64` at the exact same beat as a note apply before the note strikes!
   - In `stop_all`: release active notes and call `backend.reset_controllers_all()`.
   - Implement `chase_controls_to(&self, target_beat: f64, backend: &mut SynthBackend)`: calls `backend.reset_controllers_all()`, binary-searches `upper = self.controls.partition_point(|c| c.beat <= target_beat)`, and using a fixed stack array (zero heap allocation!) finds the last `CC 11`, `CC 64`, `CC 1`, and `PitchBend` per bus `0..MAX_FX_BUSES` in `&self.controls[..upper]` and applies them to `backend`.
4. **`mod.rs`, `export.rs`, `commands.rs`, `lib.rs`:**
   - Add `AudioGarbage::Controls(Vec<ScheduledControlEvent>)`, `ctrl_tx`/`ctrl_rx` (`RingBuffer::new(16)`), and `AudioEngine::sync_sequencer_controls`.
   - On seek (`seek_ver != self.last_seek_version`) and loop wrap, call `self.sequencer.chase_controls_to(target_beat, &mut self.backend)` (and on `just_started` when `chunk_start_beat > 0.0`).
   - Add `#[serde(default)] pub control_events: Vec<ScheduledControlEvent>` to `MixdownTrack` in `export.rs`, load into offline `TimelineSequencer`.
   - Register `commands::sequencer_sync_controls` in `lib.rs`.

- [ ] **Step 4: Run tests and clippy to verify Task 2 passes**

Run: `cargo test --manifest-path src-tauri/Cargo.toml --offline` and `cargo clippy --manifest-path src-tauri/Cargo.toml --offline --all-targets -- -D warnings`
Expected: All tests PASS, 0 warnings.

---

### Task 3: Audio-Guided Multi-Band Dynamics & Expression Analyzer (`dynamics.rs`)

**Files:**
- Create: `src-tauri/src/audio/dynamics.rs`
- Modify: `src-tauri/src/audio/mod.rs:4-15` (expose `pub mod dynamics;`)

**Interfaces:**
- Consumes: `crate::audio::clips::load_wav_mono`, `crate::audio::analysis::TranscribedNote`, `crate::audio::sequencer::ControlEventKind`
- Produces:
  - `pub enum DynamicsBand { Low, Mid, High, Full }`
  - `pub struct AudioDynamicsEnvelope` with:
    - `pub fn from_wav_path(path: &Path) -> Result<Self, String>`
    - `pub fn from_samples(samples: &[f32], sample_rate: u32) -> Self`
    - `pub fn normalized_rms(&self, band: DynamicsBand, start_sec: f64, end_sec: f64) -> f32` (returns `0.0..=1.2` clamped, finite)
    - `pub fn is_quiet_floor(&self, time_sec: f64, threshold_ratio: f32) -> bool`
  - `pub fn shape_note_velocity(envelope: &AudioDynamicsEnvelope, preset: &str, is_drum: bool, pitch: u8, start_sec: f64, start_beat: f64) -> u8`
  - `pub fn generate_cc11_expression_curve(envelope: &AudioDynamicsEnvelope, preset: &str, notes: &[TranscribedNote], bpm: f32, first_downbeat_sec: f64) -> Vec<(f64, u8)>` (returns `(beat, cc11_value)` pairs)

- [ ] **Step 1: Write failing tests for 4-band RMS contrast, silent-WAV safety, velocity shaping, and CC 11 swell generation**

Add tests in `src-tauri/src/audio/dynamics.rs` (pinning **Review Focus #2**):
```rust
#[test]
fn silent_audio_envelope_stays_finite_and_audible() {
    let env = AudioDynamicsEnvelope::from_samples(&vec![0.0f32; 48_000], 48_000);
    let rms = env.normalized_rms(DynamicsBand::Full, 0.0, 0.5);
    assert!(rms.is_finite());
    let vel = shape_note_velocity(&env, "strings", false, 60, 0.25, 0.5);
    assert!((38..=114).contains(&vel), "expected musical fallback velocity, got {vel}");
}

#[test]
fn quiet_intro_vs_loud_drop_maps_to_contrasting_velocities_and_cc11_swells() {
    let sr = 48_000u32;
    let mut samples = vec![0.0f32; sr as usize * 4];
    // 0..2s: quiet 440 Hz sine (amp 0.06); 2..4s: loud 440 Hz sine (amp 0.70)
    for (i, s) in samples.iter_mut().enumerate() {
        let t = i as f32 / sr as f32;
        let amp = if t < 2.0 { 0.06 } else { 0.70 };
        *s = (std::f32::consts::TAU * 440.0 * t).sin() * amp;
    }
    let env = AudioDynamicsEnvelope::from_samples(&samples, sr);
    let v_intro = shape_note_velocity(&env, "strings", false, 69, 0.5, 1.0);
    let v_drop = shape_note_velocity(&env, "strings", false, 69, 2.5, 5.0);
    assert!(v_drop > v_intro + 25, "drop ({v_drop}) should be much louder than intro ({v_intro})");

    // 4-beat held note spanning quiet->loud should produce ascending CC 11 expression points (floor >= 40)
    let notes = vec![TranscribedNote {
        pitch: 69, start_beat: 0.0, duration_beats: 8.0, velocity: 100, label: "A4".into(),
    }];
    let curve = generate_cc11_expression_curve(&env, "strings", &notes, 120.0, 0.0);
    assert!(curve.len() >= 4);
    assert!(curve.iter().all(|&(_, v)| (40..=127).contains(&v)));
    let early = curve.iter().find(|&&(b, _)| b >= 1.0).unwrap().1;
    let late = curve.iter().find(|&&(b, _)| b >= 5.0).unwrap().1;
    assert!(late > early + 15, "CC 11 should swell from {early} to {late}");
}
```

- [ ] **Step 2: Run tests to verify failure**

Run: `cargo test --manifest-path src-tauri/Cargo.toml --offline silent_audio_envelope_stays_finite`
Expected: FAIL (`dynamics` module does not exist).

- [ ] **Step 3: Implement `src-tauri/src/audio/dynamics.rs`**

Implement cleanly in pure Rust with zero external crates:
- One-pole / two-pole Butterworth low-pass (`200 Hz`) and high-pass (`2500 Hz`) splitters to derive `low`, `high`, and `mid = x - low - high` per sample, accumulating 20 ms hop RMS frames (`hop = sr / 50`).
- Compute `p95` per band (sorting a clone of non-zero frame RMS values; if max RMS `< 1e-5`, mark `is_silent = true` so `normalized_rms` safely returns `0.55` neutral musical energy instead of `0.0` or `NaN`).
- `shape_note_velocity`: blend `0.65 * band_rms + 0.35 * full_rms` over `[-15 ms, +65 ms]` (drums/plucks/piano) or `[0 ms, +120 ms]` (sustained), apply `norm.powf(0.55)`, map to spec family bounds (`strings/brass/synth`: `38..=114`, `piano/guitar`: `42..=118`, `bass`: `52..=120`, `drums`: `40..=124`), apply metric accent (beat 1 `+6`, beat 3 `+3`, off-beat 16ths `-6`) + deterministic `±3` hash variation.
- `generate_cc11_expression_curve`: for `strings | brass | synth | bass`, group notes into contiguous phrase spans (gap > 120 ms starts a new phrase); emit attack bloom ramp (~45–90 ms from ~60 to target), track smoothed band RMS every ~0.125 beats (delta-compressed `|next - prev| >= 3`), gently taper final 60–100 ms of phrases ≥ 0.75 beats toward ~68, clamp all values to `40..=127`, and reset cleanly to `115` after phrase end.

- [ ] **Step 4: Run tests and clippy to verify Task 3 passes**

Run: `cargo test --manifest-path src-tauri/Cargo.toml --offline audio::dynamics` and `cargo clippy --manifest-path src-tauri/Cargo.toml --offline --all-targets -- -D warnings`
Expected: PASS, 0 warnings.

---

### Task 4: Musical MIDI Post-Processing Overhaul, AI Enhancement Pipeline & Project Persistence

**Files:**
- Modify: `src-tauri/src/midi_import.rs`
- Modify: `src-tauri/src/stems.rs` (`SongImportRequest`, `run_ai_full_midi_pipeline`)
- Modify: `src-tauri/src/project.rs` (`ProjectControlEvent`, `ProjectTrack.control_events`)

**Interfaces:**
- Consumes: `AudioDynamicsEnvelope`, `shape_note_velocity`, `generate_cc11_expression_curve` (Task 3); `ControlEventKind` (Task 2)
- Produces:
  - `TranscribedControlEvent { pub beat: f64, pub kind: ControlEventKind }` in `src-tauri/src/midi_import.rs`
  - Extended `ParsedMidiTrack`: adds `control_events: Vec<TranscribedControlEvent>`, `default_volume: u8`, `default_pan: i8`
  - `pub fn enhance_ai_midi_tracks(tracks: Vec<ParsedMidiTrack>, envelope: &AudioDynamicsEnvelope, bpm: f32, first_downbeat_sec: f64) -> Vec<ParsedMidiTrack>` in `src-tauri/src/midi_import.rs`
  - `ProjectControlEvent { pub beat: f64, pub kind: ControlEventKind }` and `#[serde(default)] pub control_events: Vec<ProjectControlEvent>` on `ProjectTrack` in `src-tauri/src/project.rs`

- [ ] **Step 1: Write failing tests for direct `.mid` fidelity, AI sustained-note stitching, smart `CC 64` re-pedaling, drum intro pruning/de-flam, GM patch remapping+merging, and `project.json` backwards compatibility**

Add tests in `src-tauri/src/midi_import.rs` (pinning **Review Focus #3**):
```rust
#[test]
fn direct_midi_preserves_native_cc_and_staccato_rolls() {
    // Build SMF with CC 64, CC 11, PitchBend, two staccato string notes 80ms apart,
    // and two 32nd-note drum hits 30ms apart.
    // Parse with MidiPostProcessOptions::default():
    // - Native CC 64, CC 11, PitchBend are preserved in track.control_events
    // - Staccato string notes remain 2 separate notes (NOT stitched)
    // - Both 32nd-note drum hits remain (NOT eaten by 35ms dedup)
}

#[test]
fn ai_enhance_stitches_sustained_notes_repairs_harsh_gm_and_prunes_silent_intro_drums() {
    // Feed AudioDynamicsEnvelope with silent 0..1.5s intro and loud 2..4s section:
    // - Drum hit at 0.2s is pruned; drum hits at 2.0s & 2.03s de-flammed to 1 hit
    // - Two String Ensemble (48) C4 notes separated by 90ms merge into 1 held note
    // - Oboe (68) track remaps to String Ensemble (48) and merges into existing 48 track
    // - Piano track gets smart CC 64 sustain + re-pedal on chord root change + "warm-piano-hall" FX
    // - Synth track gets "lush-synth-space" FX
    // - Strings track gets CC 11 expression curve
}
```
And in `src-tauri/src/project.rs`:
```rust
#[test]
fn legacy_project_json_without_control_events_deserializes_cleanly() {
    // Deserialize a v1 ProjectFile JSON missing `controlEvents` on tracks -> Ok with empty Vec.
}
```

- [ ] **Step 2: Run tests to verify failure**

Run: `cargo test --manifest-path src-tauri/Cargo.toml --offline direct_midi_preserves_native_cc`
Expected: FAIL (`control_events` / `enhance_ai_midi_tracks` not defined).

- [ ] **Step 3: Implement `midi_import.rs`, `stems.rs`, and `project.rs` updates**

1. **`midi_import.rs`:**
   - Add `TranscribedControlEvent { pub beat: f64, pub kind: ControlEventKind }` and fields `control_events`, `default_volume`, `default_pan` on `ParsedMidiTrack` (with `default_track_mix(preset, slot_idx)` per spec Section 5.2).
   - Update `map_gm_program`: assign `Some("warm-piano-hall")` for `0..=7 | 16..=23` and `Some("lush-synth-space")` for `80..=103`.
   - In `parse_midi_bytes`: capture `MidiMessage::Controller` (`1 | 11 | 64`) and `MidiMessage::PitchBend` (`bend.as_int() + 8192` as `u16`), grouped by active `(is_drum, program)` on that channel, shifted by `first_downbeat_sec` and converted to beats. Keep direct `.mid` note durations/timings completely untouched!
   - Update `merge_drum_tracks` same-class dedup window to `45 ms` (`0.045 * bpm / 60.0`).
   - Implement `enhance_ai_midi_tracks`:
     1. Harsh GM patch remapping (Harpsichord `6` → `24`/`0`; Accordion/Harmonica `21..=23` → `48`/`89`; Solo Reeds/Oboe/Bagpipe `68..=71 | 109` → `48`/`60` when orchestral strings/drums exist; Square/Saw `80..=81` → `89`/`50` in orchestral/acoustic context) + **merge duplicate `(is_drum, program)` tracks** and re-dedup.
     2. Drum ambient-intro pruning (`envelope.is_quiet_floor(start_sec, 0.10)`) + `35 ms` same-pitch drum dedup.
     3. Sustained-note stitching (`140 ms` for Strings/Choir/Pads, `100 ms` for Brass/Synth/Bass) + `15–25 ms` legato phrase bridging for consecutive melodic notes separated by `0..=60 ms`.
     4. Acoustic/Nylon Guitar (`24..=25 | 104..=107`) `+40 ms` release tail extension when same pitch isn't immediately re-plucked.
     5. Audio-guided velocity shaping (`shape_note_velocity`) across all tracks.
     6. Audio-guided `CC 11` expression curves (`generate_cc11_expression_curve`) on sustained tracks (`strings | brass | synth | bass`) + smart `CC 64` re-pedaling on `piano` / harp (`46`) / celesta (`8..=10`) when no native `CC 64` exists.
     7. Assign balanced `default_volume` and `default_pan` (alternating L/R for paired melodic roles).
2. **`stems.rs`:**
   - In `SongImportRequest`: keep `auto_apply_fx: bool` with `#[serde(default = "default_true", alias = "autoEnhance")]` (or vice versa) so both field names deserialize cleanly.
   - In `run_ai_full_midi_pipeline`: when `opts.auto_apply_fx` is `true`, compute `AudioDynamicsEnvelope::from_wav_path(opts.mix_wav)` on `spawn_blocking` and run `enhance_ai_midi_tracks` after `YourMT3+` + optional `ADTOF` drum fusion; when `false`, return raw aligned tracks with `suggested_fx_preset = None`, neutral volume `80`, pan `0`, and no synthetic CCs (raw escape hatch).
3. **`project.rs`:**
   - Add `ProjectControlEvent` and `#[serde(default)] pub control_events: Vec<ProjectControlEvent>` on `ProjectTrack`.

- [ ] **Step 4: Run tests and clippy to verify Task 4 passes**

Run: `cargo test --manifest-path src-tauri/Cargo.toml --offline` and `cargo clippy --manifest-path src-tauri/Cargo.toml --offline --all-targets -- -D warnings`
Expected: PASS, 0 warnings.

---

### Task 5: Frontend FX Presets, Expressive Track State, 32-Bus Sync & Song Importer UX

**Files:**
- Modify: `src/types/daw.ts`
- Modify: `src/lib/fxCatalog.ts`
- Modify: `src/lib/audioApi.ts`
- Modify: `src/store/useDawStore.ts`
- Modify: `src/components/SongImporterModal.tsx`

**Interfaces:**
- Consumes: `sequencer_sync_controls` (Task 2), extended `ParsedMidiTrack` (`controlEvents`, `defaultVolume`, `defaultPan`) (Task 4), `ProjectTrack.controlEvents` (Task 4)
- Produces:
  - `ControlEventKind`, `TrackControlEvent`, `ScheduledControlEvent` in `src/types/daw.ts`
  - FX presets `"warm-piano-hall"` and `"lush-synth-space"` in `src/lib/fxCatalog.ts`
  - `audioApi.syncSequencerControls(controls: ScheduledControlEvent[])` in `src/lib/audioApi.ts`
  - `MAX_AUDIO_BUSES = 32` bus allocation & empty-blank-project track replacement in `src/store/useDawStore.ts`

- [ ] **Step 1: Add TypeScript types (`daw.ts`), new FX presets (`fxCatalog.ts`), and `audioApi.syncSequencerControls`**

1. In `src/types/daw.ts`:
   - Add `ControlEventKind = { type: "cc"; controller: number; value: number } | { type: "pitchBend"; value: number }`, `TrackControlEvent { beat: number; kind: ControlEventKind }`, and `ScheduledControlEvent { channel: number; beat: number; kind: ControlEventKind }`.
   - Add optional `controlEvents?: TrackControlEvent[]` on `Track`, `ProjectTrack`, and `ParsedMidiTrack`; add `defaultVolume?: number` and `defaultPan?: number` on `ParsedMidiTrack`; add `controlEvents?: ScheduledControlEvent[]` on `MixdownTrack`; update `SoundPackItem` with optional `recommended?: boolean` and `custom?: boolean` (for Task 6).
2. In `src/lib/fxCatalog.ts`:
   - Add `"warm-piano-hall"` (Reverb `mix 32`, `size 48`, `wet 38` + gentle warm `eq3` `bass 54`, `mid 50`, `treble 46`) and `"lush-synth-space"` (Chorus `mix 30`, `depth 45`, `rate 28` + Reverb `mix 36`, `size 58`, `wet 44` + gentle Filter LPF warm `cutoff 78`, `res 12`).
3. In `src/lib/audioApi.ts`:
   - Add `syncSequencerControls(controls: ScheduledControlEvent[]): void` invoking `"sequencer_sync_controls"`.

- [ ] **Step 2: Wire 32-bus allocation, `controlEvents` sync/export/save/load, and blank-track replacement in `src/store/useDawStore.ts`**

1. Define `const MAX_AUDIO_BUSES = 32;` and update `pickNextChannel` and `syncAllTrackMix` loops from `16` to `MAX_AUDIO_BUSES` (pinning **Review Focus #4**).
2. Add `buildScheduledControls(tracks: Track[]): ScheduledControlEvent[]` and call `audioApi.syncSequencerControls(buildScheduledControls(tracks))` inside `syncSequencer`.
3. Update `cloneTracks`, `buildMixdownRequest`, `saveProject`, `openProject`, `loadTemplate`, and `clearTrackNotes` (clearing a track's notes also clears its `controlEvents`) to preserve/sync `controlEvents`.
4. Add helper `isUntouchedBlankProject(tracks: Track[]): boolean` (true when every track has `notes.length === 0 && audioClips.length === 0` and `tracks.length <= 2` matching default blank presets). In `importSongStems` and `importMidiFile`, when `isUntouchedBlankProject(state.tracks)` is true, start from `nextTracks = []` instead of keeping empty placeholder tracks; apply `parsedTrack.defaultVolume` / `parsedTrack.defaultPan` and `parsedTrack.controlEvents ?? []`.

- [ ] **Step 3: Update `SongImporterModal.tsx` copy and add Studio Sound Pack tip banner**

1. Update the auto-enhance checkbox label to `"Auto-enhance dynamics, sustain & studio mix"` (subtitle explaining audio-guided velocity, smooth sustain/swells, cleaned drums, and studio FX — uncheck for raw AI notes) and pass `autoApplyFx` (which Rust maps to `auto_enhance`).
2. Read `soundfont` from `useDawStore`: when `usesAiMidi` is active and `!soundfont.name?.toLowerCase().includes("musescore") && !soundfont.name?.toLowerCase().includes("fluidr3")`, render a compact, non-blocking tip banner with a `"Open Plugins"` button that sets `setActiveDockTab("plugins")` and calls `onClose()`.

- [ ] **Step 4: Verify TypeScript compilation & Vite production build**

Run: `pnpm build`
Expected: `tsc` + `vite build` succeed with 0 errors.

---

### Task 6: Studio Sound Packs (`MuseScore General`, `FluidR3 GM`), Mirror Fallback & Local `.sf2` Import

**Files:**
- Modify: `src-tauri/src/soundpacks.rs`
- Modify: `src-tauri/src/commands.rs`
- Modify: `src-tauri/src/lib.rs`
- Modify: `src/lib/audioApi.ts`
- Modify: `src/store/usePluginsStore.ts`
- Modify: `src/components/Dock/PluginsDock.tsx`

**Interfaces:**
- Consumes: `validate_sf2_header`, `soundfonts_dir`, `AudioEngine::load_soundfont_path`
- Produces:
  - Updated `SOUND_PACK_CATALOG` (`musescore-general` Recommended, `fluidr3-gm`, `generaluser-gs`) with `download_urls: &'static [&'static str]` and `recommended: bool`
  - `pub fn import_local_sf2(src_path: &Path, dest_dir: &Path) -> Result<(String, PathBuf, u64), String>` in `src-tauri/src/soundpacks.rs`
  - Tauri command `soundpack_import_local(file_path: String) -> Result<SoundFontStatus, String>` registered in `src-tauri/src/lib.rs`
  - `audioApi.importLocalSoundPack(filePath: string)` and `usePluginsStore.importLocalPack()`

- [ ] **Step 1: Write failing tests for catalog order, mirror list, and local `.sf2` import validation**

Add tests in `src-tauri/src/soundpacks.rs` (pinning **Review Focus #5**):
```rust
#[test]
fn catalog_lists_musescore_recommended_first_and_has_mirrors() {
    assert_eq!(SOUND_PACK_CATALOG[0].id, "musescore-general");
    assert!(SOUND_PACK_CATALOG[0].recommended);
    assert!(SOUND_PACK_CATALOG.iter().any(|p| p.id == "fluidr3-gm"));
    assert!(SOUND_PACK_CATALOG.iter().all(|p| !p.download_urls.is_empty()));
}

#[test]
fn import_local_sf2_rejects_corrupt_files_and_accepts_valid_riff_sfbk() {
    let dir = std::env::temp_dir().join(format!("harp_sf2_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let dest = dir.join("soundfonts");
    std::fs::create_dir_all(&dest).unwrap();

    let bad = dir.join("fake.sf2");
    std::fs::write(&bad, b"NOT_A_SOUNDFONT_1234").unwrap();
    assert!(import_local_sf2(&bad, &dest).is_err());
    assert!(std::fs::read_dir(&dest).unwrap().next().is_none(), "must leave no partial files");

    let good = dir.join("MyCustom.sf2");
    let mut header = vec![0u8; 2048];
    header[0..4].copy_from_slice(b"RIFF");
    header[8..12].copy_from_slice(b"sfbk");
    std::fs::write(&good, &header).unwrap();
    let (filename, saved, size) = import_local_sf2(&good, &dest).unwrap();
    assert_eq!(filename, "MyCustom.sf2");
    assert!(saved.is_file());
    assert_eq!(size, 2048);

    // Custom local .sf2 appears in list_packs_in_dir with custom = true
    let items = list_packs_in_dir(&dest, &SoundFontStatus::fallback());
    assert!(items.iter().any(|i| i.filename == "MyCustom.sf2" && i.custom && i.installed));

    let _ = std::fs::remove_dir_all(&dir);
}
```

- [ ] **Step 2: Run tests to verify failure**

Run: `cargo test --manifest-path src-tauri/Cargo.toml --offline catalog_lists_musescore`
Expected: FAIL (`recommended`, `download_urls`, `import_local_sf2` not defined).

- [ ] **Step 3: Implement `soundpacks.rs`, commands, and `PluginsDock.tsx`**

1. **`src-tauri/src/soundpacks.rs`:**
   - Update `HTTP_READ_TIMEOUT = Duration::from_secs(60)`.
   - Replace `download_url: &'static str` with `download_urls: &'static [&'static str]` and add `recommended: bool` on `SoundPackDef` (`recommended: bool`, `custom: bool` on `SoundPackItem`).
   - Populate `SOUND_PACK_CATALOG` in order:
     1. `"musescore-general"` (`MuseScore_General.sf2`, ~215 MB, MIT, `recommended: true`, URL: `https://ftp.osuosl.org/pub/musescore/soundfont/MuseScore_General/MuseScore_General.sf2`)
     2. `"fluidr3-gm"` (`FluidR3_GM.sf2`, ~148 MB, MIT, `recommended: false`, URL: `https://raw.githubusercontent.com/urish/cinto/master/media/FluidR3%20GM.sf2`)
     3. `"generaluser-gs"` (`GeneralUser-GS.sf2`, ~32.8 MB, Free v2.0, `recommended: false`, existing URL)
   - In `install_pack`: iterate through `def.download_urls`, logging mirror fallback if an earlier mirror returns non-2xx or connection error, validating RIFF/sfbk via `validate_sf2_header` and cleaning up `.part` via `PartFileGuard`.
   - Implement `import_local_sf2(src_path: &Path, dest_dir: &Path)`: validate `.sf2` extension, read first 12 bytes & call `validate_sf2_header`, sanitize filename, copy atomically via `.part` + rename into `dest_dir`.
   - Extend `list_packs_in_dir` to append any extra user-imported `.sf2` files found in `dir` that aren't in `SOUND_PACK_CATALOG` with `id: format!("custom:{filename}")`, `custom: true`, `installed: true`, so users can activate or uninstall their imported `.sf2` files just like catalog packs!
   - Update `soundpack_activate` and `soundpack_uninstall` in `commands.rs` to also resolve `"custom:<filename>"` packs safely (rejecting any path separator or `..`).
2. **`commands.rs` & `lib.rs`:**
   - Add `soundpack_import_local(file_path: String, app: AppHandle)` -> runs `import_local_sf2` + `engine.load_soundfont_path` on `spawn_blocking`, writes active marker, returns `SoundFontStatus`. Register in `lib.rs`.
3. **`audioApi.ts`, `usePluginsStore.ts`, `PluginsDock.tsx`:**
   - Add `audioApi.importLocalSoundPack(filePath)` and `usePluginsStore.importLocalPack()` (opens native `.sf2` file picker via `@tauri-apps/plugin-dialog`, installs, refreshes pack list & SoundFont presets, logs to Install Log).
   - In `PluginsDock.tsx`: display a violet `"Recommended"` badge on `pack.recommended`, a subtle `"Custom"` badge on `pack.custom`, and an **"Import .sf2"** button next to the Sound Packs header.

- [ ] **Step 4: Run tests, clippy, and frontend build to verify Task 6 passes**

Run: `cargo test --manifest-path src-tauri/Cargo.toml --offline`, `cargo clippy --manifest-path src-tauri/Cargo.toml --offline --all-targets -- -D warnings`, and `pnpm build`
Expected: All tests PASS, 0 clippy warnings, 0 TS/Vite errors.

---

### Task 7: End-to-End Verification & Offline Mixdown Regression Check

**Files:**
- Modify: `src-tauri/src/audio/export.rs` (add multi-track expressive integration test)

**Interfaces:**
- Consumes: Tasks 1–6 end-to-end (`AudioDynamicsEnvelope`, `enhance_ai_midi_tracks`, `TimelineSequencer` with CC 11 / CC 64, 32 buses, `render_mixdown_to_wav`)
- Produces: Verified passing full Rust & frontend build + verified downloadable mirror URLs (`HEAD` check).

- [ ] **Step 1: Add end-to-end Rust pipeline integration test in `src-tauri/src/audio/export.rs`**

```rust
#[test]
fn expressive_ai_midi_pipeline_renders_dynamic_non_clipping_wav() {
    // 1. Synthesize a 4-second WAV with quiet intro (0..2s) and loud drop (2..4s).
    // 2. Build raw ParsedMidiTracks (fragmented Strings, Piano chords, noisy intro Drum hit + drop Drums).
    // 3. Run AudioDynamicsEnvelope + enhance_ai_midi_tracks.
    // 4. Feed enhanced tracks + control_events into render_mixdown_to_wav.
    // 5. Assert WAV exists, has finite non-clipping samples, and drop RMS > intro RMS * 1.5.
}
```

- [ ] **Step 2: Verify SoundFont mirror URLs are live (HTTP 200 / `HEAD` check)**

Run a quick PowerShell `Invoke-WebRequest -Method Head` check against the `MuseScore_General.sf2` and `FluidR3_GM.sf2` URLs; if either returns non-200 or redirects to an HTML page, swap in a verified working mirror before finishing.

- [ ] **Step 3: Run full verification suite**

Run:
1. `cargo clippy --manifest-path src-tauri/Cargo.toml --offline --all-targets -- -D warnings`
2. `cargo test --manifest-path src-tauri/Cargo.toml --offline`
3. `pnpm build`

Expected: 0 clippy warnings, 100% Rust unit + integration tests PASS, clean TypeScript & Vite production build.
