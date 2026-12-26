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
- **100% Pure Editable MIDI**: `Full MIDI (AI Studio)` must produce only pure editable MIDI tracks (never hidden audio stems) so beginners can inspect every musical layer, chord strum, and velocity contour.
- **Real-Time Audio Safety**: Never allocate on the heap, lock a mutex, or emit `NaN`/denormal values inside the real-time `cpal` audio callback. Keep the Rust audio engine 100% pure Rust (no C/C++ FFI) so future mobile export stays clean.
- **Zero-Hosting Sound Packs**: Curated SFZ/SF2 sound packs download directly from upstream open-source releases (no self-hosted mirrors).
