---
name: harp-audio-benchmark
description: >-
  Run Project Harp's static checks, offline Full MIDI and Smart Hybrid benchmarks
  (`midi_studio_bench`), objective likeness scoring (`scripts/score_likeness.py`),
  and token-lean A/B audio verification after changing MIDI transcription, stem
  scoring, SFZ synthesis, FX, or Master Bus DSP.
---

# Project Harp — Audio & MIDI Verification Workflow

Use this skill after modifying `src-tauri/src/midi_import.rs`, `src-tauri/src/stems.rs`,
`src-tauri/src/audio/stem_midi.rs`, `src-tauri/src/audio/stem_scorer.rs`,
`src-tauri/src/audio/sfz/`, `src-tauri/src/audio/fx.rs`, `src-tauri/src/audio/master.rs`,
or the offline renderer.

## 1. Static & Build Gates
Run all gates before claiming completion (on Windows, `cargo` link/test/run and `python`
need `BypassSandbox: true`; `pnpm build`, `node`, and bundled `ffmpeg` run sandboxed):
1. `cargo clippy --manifest-path src-tauri/Cargo.toml --offline --all-targets -- -D warnings`
2. `cargo test --manifest-path src-tauri/Cargo.toml --offline`
3. `pnpm build`
4. Run pure-TS helper tests if Smart Hybrid logic changed (e.g., `node --test` against
   compiled `src/lib/smartHybrid.ts`).

## 2. Offline Benchmark (`midi_studio_bench`)
Run the release benchmark example (`src-tauri/examples/midi_studio_bench.rs`) against
cached Demucs stems, `MuseScore_General.sf2`, and Lean SFZ packs (`--sfz-dir`) so
Demucs and YourMT3+ do not re-run:
- **Full MIDI mode:**
  `cargo run --manifest-path src-tauri/Cargo.toml --release --example midi_studio_bench -- <stems_dir> <mix_wav> <sf2_path> <out_dir> --sfz-dir <sfz_dir>`
- **Smart Hybrid mode** (per-stem confidence gate, default `82`%):
  Append `--smart-hybrid 82` to produce `rendered_smart_hybrid.wav` and
  `smart_hybrid_summary.json` with per-stem scores and active modes.
- Verify `NaNs=0`, headroom (`Peak <= -1.0 dBFS`), and expected active MIDI/Audio stems.

## 3. Objective Likeness Scoring & Iteration Discipline
Convert the rendered WAV to 320 kbps MP3 via bundled FFmpeg, then score against the
reference track:
`python scripts/score_likeness.py <reference.mp3> <generated.mp3> --sections`

- Metrics: `chroma_score` (50%), `rhythm_score` (30%), `dynamics_score` (20%),
  `overall_score` (weighted sum).
- **One change at a time:** Diagnose the lowest-scoring metric or section, apply a
  single focused fix, re-render, and re-score. Keep improvements; revert regressions
  immediately.
- Prefer architectural root-cause fixes (fragmentation, transient alignment, timbre
  routing, pitch tracking) over blind threshold tweaking.

## 4. Known DSP & Scoring Pitfalls
- **Bass pitch tracking (`stem_midi.rs`):** Pass `prefer_discrete = true` for rock/acoustic
  bass so 1–2 semitone steps are not swallowed as 808 pitch glides. Keep YIN sub-octave
  guards strict (`cmndf[2*tau]` must dip strictly deeper) and use a `>= 100 ms` window +
  steady-state median pitch so `G1`/`D1` fundamentals stay in tune.
- **Per-stem bass scoring (`stem_scorer.rs`):** Keep 4x decimation (`5_512 Hz`) with a
  `4096`-sample Goertzel window (`1.35 Hz` resolution) over `C1..E3` (`24..=52`) using
  magnitude (not squared power) so low bass semitones (`D1` vs `D#1`) resolve cleanly
  without over-penalizing cross-timbre 5th overtones.

## 5. Token-Lean A/B Listening
- Rely on `score_likeness.py` and `midi_studio_bench` metrics during intermediate tuning.
- When listening directly via `read_file`, slice short 20–25s verse and drop/solo MP3
  excerpts with FFmpeg into the scratch directory instead of loading full-length audio
  repeatedly.
