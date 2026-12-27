---
description: Project Harp Tauri v2 sidecar and UI readiness guardrails
---

# Project Harp — Workspace Rules

## Tauri v2 Sidecar Execution
- In `src-tauri/tauri.*.conf.json`, declare sidecars under `bundle.externalBin` with their source path (e.g. `"binaries/ffmpeg"`).
- In Rust (`tauri_plugin_shell`), **always pass only the bare binary name** to `app.shell().sidecar("ffmpeg")` — **never** include a subdirectory prefix like `"binaries/ffmpeg"`. Tauri copies external binaries directly next to the main executable, and `sidecar()` resolves relative to `current_exe().parent()`.
- Keep `bundle.externalBin` in desktop platform configs (`tauri.windows.conf.json`, `tauri.macos.conf.json`, `tauri.linux.conf.json`) rather than base `tauri.conf.json` so mobile builds stay clean.

## Tool & Dependency Readiness Indicators
- Never render a positive label (e.g. `"Ready"`) or checkmark icon when a backend readiness probe returns `false`.
- Always reflect unavailable tools with an explicit negative label (e.g. `"FFmpeg Missing"`), a warning icon, and warning styling.

## Versioning & Commit Convention
- Version numbering: `1.0.x` for minor fixes, `1.x.0` (`1.x`) for major updates, and `2.0.0`+ for major overhauls.
- Always format git commit messages as: `v1.x.x - (brief explanation of our commit)`.

## Product Philosophy & Audio Engine Guardrails
- **Full MIDI vs. Smart Hybrid Modes**: `Full MIDI Mode` must produce 100% pure editable MIDI tracks (zero hidden audio stems) so beginners can inspect every musical layer. `Smart Hybrid Mode` uses a per-stem confidence gate (`>= 82%` default) to default high-confidence stems to MIDI and complex stems to synced Demucs audio stems with lossless one-click toggling.
- **Smart Hybrid Layer Isolation**: Dual-representation tracks hold both `audioClips` and `notes`/`controlEvents` plus `hybridInactiveSnapshot`. Always gate playback, mixdown, `sidechainDuck`, FX/mix snapshots, clear/record/quick-note mutations, dock views, and `.mid` export via `isTrackMidiActive(track)` (`src/lib/smartHybrid.ts`) — never infer active mode from `notes.length` or `audioClips.length`. Never round a sub-threshold confidence score up to the threshold in UI display.
- **Musical Fidelity in Transcription**: Never hard-snap transcribed bass or melodic notes to a strict diatonic scale (it breaks chromatic cadences and melodic-minor accidentals). When merging split sub-tracks of a single stem, resolve or strip conflicting `CC11` expression envelopes so one sub-track's fade-out does not silence the other.
- **Real-Time Audio Safety**: Never allocate on the heap, lock a mutex, or emit `NaN`/denormal values inside the real-time `cpal` audio callback. Keep the Rust audio engine 100% pure Rust (no C/C++ FFI) so future mobile export stays clean.
- **Zero-Hosting Sound Packs**: Curated SFZ/SF2 sound packs download directly from upstream open-source releases (no self-hosted mirrors).
