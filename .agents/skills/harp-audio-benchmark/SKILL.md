---
name: harp-audio-benchmark
description: >-
  Run Project Harp's static checks, offline pure-MIDI benchmark (`midi_studio_bench`),
  and token-lean A/B audio listening verification after changing MIDI transcription,
  SFZ synthesis, or Master Bus DSP.
---

# Project Harp — Audio & MIDI Verification Workflow

Use this skill after modifying `src-tauri/src/midi_import.rs`, `src-tauri/src/audio/sfz/`,
`src-tauri/src/audio/master.rs`, or the offline renderer.

## 1. Static & Build Checks
Run all three gates (use `BypassSandbox: true` for `cargo test` on Windows):
1. `cargo clippy --manifest-path src-tauri/Cargo.toml --offline --all-targets -- -D warnings`
2. `cargo test --manifest-path src-tauri/Cargo.toml --offline`
3. `pnpm build` (inside sandbox)

## 2. Offline Pure-MIDI Benchmark
Run the release benchmark example (`src-tauri/examples/midi_studio_bench.rs`) against
cached Demucs stems, `MuseScore_General.sf2`, and installed Lean SFZ packs so Demucs
and YourMT3+ do not need to re-run:
- Inspect `tracks_summary.json` and console metrics (`drum_hits_0_15s`, `RMS`, `Peak`,
  `NaNs`, and 5-band spectral balance).
- Verify `NaNs=0` and headroom (`Peak <= -1.0 dBFS`).

## 3. Token-Lean A/B Listening
- Rely on objective metrics during intermediate tuning iterations.
- When listening directly via `read_file`, slice short 20–25s verse (`0:15–0:40`) and
  drop (`0:48–1:12`) MP3 excerpts with FFmpeg into the scratch directory instead of
  loading full-length audio repeatedly.
