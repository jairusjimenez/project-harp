---
description: Project Harp Tauri v2 sidecar, real-time audio, storage, and UI readiness guardrails
---

# Project Harp — Workspace Rules

## Tauri v2 Sidecar, Subprocess & Security Hygiene
- In `src-tauri/tauri.*.conf.json`, declare sidecars under `bundle.externalBin` with their source path (e.g. `"binaries/ffmpeg"`).
- In Rust (`tauri_plugin_shell`), **always pass only the bare binary name** to `app.shell().sidecar("ffmpeg")` — **never** include a subdirectory prefix like `"binaries/ffmpeg"`. Tauri copies external binaries directly next to the main executable, and `sidecar()` resolves relative to `current_exe().parent()`.
- Keep `bundle.externalBin` in desktop platform configs (`tauri.windows.conf.json`, `tauri.macos.conf.json`, `tauri.linux.conf.json`) rather than base `tauri.conf.json` so mobile builds stay clean.
- **Zero Zombie Subprocesses:** Set `.kill_on_drop(true)` on every `tokio::process::Command`, stream stdout/stderr with bounded buffers (never unbounded `read_until`), enforce timeouts with `kill_process_tree(pid)` + bounded reader joins, run FFmpeg sidecars via `run_ffmpeg_sidecar_with_timeout`, and cancel active managers on `tauri::RunEvent::Exit` and `Drop`.
- **Tauri IPC, Capabilities & Archives:** Async `#[tauri::command]` handlers borrowing `State<'_, T>` must return `Result<T, E>`. Keep `src-tauri/capabilities/default.json` and CSP minimal and matched to frontend usage (including `core:window:allow-close`). Enforce Zip-Bomb caps and canonical storage-prefix checks on pack extraction/removal.

## Tool & Dependency Readiness Indicators
- Never render a positive label (e.g. `"Ready"`) or checkmark icon when a backend readiness probe returns `false`.
- Always reflect unavailable tools with an explicit negative label (e.g. `"FFmpeg Missing"`), a warning icon, and warning styling.

## Versioning & Commit Convention
- Version numbering: `1.0.x` for minor fixes, `1.x.0` (`1.x`) for major updates, and `2.0.0`+ for major overhauls.
- Always format git commit messages as: `v1.x.x - (brief explanation of our commit)`.
- When bumping versions, update `package.json`, `src-tauri/Cargo.toml` (+ `src-tauri/Cargo.lock`), `src-tauri/tauri.conf.json`, and the `README.md` badge.

## Product Philosophy & Audio Engine Guardrails
- **Full MIDI vs. Smart Hybrid Modes**: `Full MIDI Mode` must produce 100% pure editable MIDI tracks (zero hidden audio stems) so beginners can inspect every musical layer. `Smart Hybrid Mode` uses a per-stem confidence gate (`>= 82%` default) to default high-confidence stems to MIDI and complex stems to synced Demucs audio stems with lossless one-click toggling.
- **Smart Hybrid Layer Isolation**: Dual-representation tracks hold both `audioClips` and `notes`/`controlEvents` plus `hybridInactiveSnapshot`. Always gate playback, mixdown, `sidechainDuck`, FX/mix snapshots, clear/record/quick-note mutations, dock views, and `.mid` export via `isTrackMidiActive(track)` (`src/lib/smartHybrid.ts`) — never infer active mode from `notes.length` or `audioClips.length`. Never round a sub-threshold confidence score up to the threshold in UI display.
- **Musical Fidelity in Transcription**: Never hard-snap transcribed bass or melodic notes to a strict diatonic scale (it breaks chromatic cadences and melodic-minor accidentals). When merging split sub-tracks of a single stem, resolve or strip conflicting `CC11` expression envelopes so one sub-track's fade-out does not silence the other.
- **Real-Time Audio Safety & DSP Reuse**: Never allocate, lock a mutex, log to stderr (`eprintln!`), drop heap objects, or emit `NaN`/denormals inside `cpal` audio/mic callbacks — route drops through `defer_drop` + `overflow_garbage`, report stream errors via atomic flags polled on host threads, and reuse `audio::biquad::{Biquad, flush_denormal}`. Keep the Rust audio engine 100% pure Rust (no C/C++ FFI) so future mobile export stays clean.
- **Lean Audio Storage & Caching**: Persist imported stems as Mono 16-bit FLAC (decoded via `symphonia` in `load_wav_mono`), keep raw Demucs WAVs only in ephemeral temp dirs (no `audio/imports/` dir for `FullMidi`), write `StretchCache` files as 16-bit PCM WAV under the 250 MiB LRU cap, and prune orphaned project/temp files on save and startup.
- **Rust Build & Dependency Hygiene**: Keep `[profile.dev] debug = "line-tables-only"` (avoids multi-GB Windows `staticlib` bloat), keep `stratum-dsp` without its `decode` feature (decode via `clips::load_wav_mono` to avoid duplicate `symphonia`), and keep `zip` on pure-Rust `features = ["deflate"]`.
- **Zero-Hosting Sound Packs**: Curated SFZ/SF2 sound packs download directly from upstream open-source releases (no self-hosted mirrors).
