# Project Harp — Full Free Studio Stack (90% Pure-MIDI Likeness Upgrade)

**Date:** 2026-12-26  
**Status:** Ready for User Approval (Builder Check Completed)  
**Scope:** Full Project (Pure-Rust Audio & Auto-Mix, Per-Stem AI Transcription Cleanup, Upgraded Free Direct-Upstream SFZ Packs)

---

## 1. Intent & Why

Project Harp is a beginner-friendly desktop DAW (structured for future Android/iOS mobile export) anchored on a non-negotiable product philosophy: **`Full MIDI (AI Studio)` must produce 100% pure editable MIDI tracks** (zero hidden audio stems) so beginners can solo, inspect, and learn every musical layer, chord, groove, and mix move of a song.

After shipping our SFZ engine (`v1.1.0`) and Expressive Realism & Humanize upgrade (`v1.2.0`), direct side-by-side A/B listening and per-stem measurements against our reference test track (`uploaded_media_1797509401588.mp3`) exposed four concrete root causes keeping `v1.2.0` well short of our **~90% likeness** goal:

1. **Broken Drop Sustain Strings (`0` sustain notes in Drop 1):**  
   In `src-tauri/src/midi_import.rs`, the string splitter classifies any note with `n.duration_beats < 0.55 || min_ioi < 0.30` into `Spiccato Strings`. Because `min_ioi` checks adjacent notes in time order without ignoring simultaneous chord/octave onsets (`ioi == 0.0`), **every polyphonic chord and octave-doubled sustained string melody in the entire drop was dumped into choppy `Spiccato Strings`** (`579` notes in Drop 1; `Sustain Strings` received `0` notes in Drop 1 and only `10` notes in the entire song).
2. **Full-Mix Envelope Boosting Stem Bleed into Verse/Intro Clutter:**  
   Measuring the separated Demucs (`htdemucs_6s`) stems revealed:
   - `other.wav`: Intro `-28.5 dB` | Verse 1 **`-33.0 dB`** | Drop 1 **`-23.6 dB`** (a `+9.4 dB` surge in the drop!)
   - `guitar.wav`: Intro `-42.8 dB` | Verse 1 `-32.5 dB` | Drop 1 `-41.4 dB`
   - `piano.wav`: `-46.8 dB` / `-46.9 dB` / `-46.6 dB` (essentially noise floor)
   Because `enhance_ai_midi_tracks_with_key` currently reads only the **full mix WAV** (`mix_wav`, loud in Verse 1 from drums + 808), quiet stem bleed in `other.wav` and `piano.wav` gets boosted to full verse volume—spawning `174` frantic choppy spiccato notes and loud stray brass honks over the clean hypnotic verse guitar, plus `124` ghost piano notes. In addition, Demucs splits the exotic verse guitar across both `guitar.wav` and `other.wav`, causing `YourMT3+` to transcribe the same riff twice as conflicting instruments, and smudges fast 16th-note plucked phrasing.
3. **Dark, Sub-Drowned Spectral Balance (`74%` Sub / `1.6%` Highs):**  
   In `v1.2.0`, `Sub (0–80 Hz)` accounts for **`74.28%`** of total rendered energy while `Mid (0.8–4 kHz)` is only `4.76%` and `High (>4 kHz)` is only **`1.62%`**. Loud unrestrained 808 sub-bass (including during the ambient intro) plus an aggressive SFZ velocity low-pass filter (`1.8–3.2 kHz` floor on medium velocities in `src-tauri/src/audio/sfz/voice.rs`) darkens strings, guitars, and trap hi-hats far below the bright, airy reference mix.
4. **Vintage/Boxy Trap Drums & Small Chamber Strings:**  
   `studio-drums:trap-808` (`0x808`) sounds boxy and vintage compared to crisp modern trap kicks, layered snares/claps, and sizzling high-passed trap hi-hats—and irregular drum onset clustering causes the verse beat to clatter rather than lock into a crisp trap pocket. Likewise, Lean chamber VSCO 2 strings sound noticeably smaller than a full cinematic symphonic section.

**Goal Statement:** Exhaust every high-impact **free, 100% pure-Rust & built-in** option—fixing per-stem transcription/bleed/articulation, adding reference-matched editable Auto-Mix, adding Spotify's free lightweight Basic Pitch on isolated guitar stems, and upgrading our direct-upstream free SFZ libraries—to drive `Full MIDI (AI Studio)` as close to **90% likeness** as pure Rust can reach before ever considering desktop-only VST3/CLAP plugins or paid packs.

---

## 2. Goals, Non-Goals & Anti-Goals

### Goals
- **Restore Soaring Orchestral Drops & Clean Verses:**
  - Fix the `Spiccato` vs. `Sustain` string splitter so simultaneous chords and octave-doubled sustained melodies stay on `Sustain Strings`.
  - Drive per-track dynamics, `CC 11` expression swells, and silence/bleed gating from **each track's own Demucs stem WAV** (with `mix_wav` fallback when stems aren't present).
  - Deduplicate cross-stem bleed between `guitar.wav` and `other.wav` via stem-energy arbitration, eliminating verse spiccato spam, stray verse brass honks, and noise-floor piano hallucinations.
- **Crisper Guitar & Trap Drum Transcription:**
  - Integrate Spotify's free, open-source **Basic Pitch** (Apache 2.0, lightweight ONNX runtime via `uvx`, auto-installed alongside YourMT3+/ADTOF in the existing AI MIDI Engine flow with clean fallback) for isolated plucked guitar stems (`guitar.wav`) to recover sharp 16th-note riffs and expressive pitch bends.
  - Tighten Rust hybrid trap drum tracking (`stem_midi.rs` + `fuse_hybrid_drums`) with clean hi-hat band isolation, backbeat clap/snare accuracy, and soft rhythmic pocket attraction so trap grooves lock instead of clattering.
- **Reference-Matched Editable Auto-Mix & Open SFZ Brightness:**
  - Measure each separated reference stem's active loudness and Low/Mid/High balance in pure Rust, and automatically populate each imported MIDI track's **editable** `default_volume` and `suggested_fx_params` (`Eq3` bands, `Reverb`, `Compressor`, `Saturator`, `StereoWidener`) inside the existing *"Auto-enhance dynamics, sustain & studio mix"* option.
  - Open up `SfzEngine`'s velocity low-pass filter so strings, nylon guitars, brass, and trap hi-hats retain natural sheen and air (`>4 kHz`).
  - Rein in excessive 808 sub-bass dominance and gate intro sub-bass cleanly so the mix matches the original's punch and clarity.
- **Upgraded Free Direct-Upstream Sound Packs (Clean 5-Card Plugins Tab):**
  - Keep the Plugins tab focused with **5 curated packs total** (user decision):
    1. **Upgrade `studio-drums` in-place:** Add CC0 **Modern Hard Trap Kit** (`studio-drums:hard-trap` from `Boochi44/free-drum-samples`, `01-hard-trap/`) as default electronic/trap auto-route, retaining `trap-808` (0x808) and Full `acoustic-kit` as selectable kits; also sharpen built-in `Studio808Synth` trap drums as a zero-download fallback.
    2. **Upgrade `meta-guitars-piano` in-place:** Add CC0 **Spanish Classical Nylon Guitar** (`meta-guitars-piano:spanish-nylon` from `freepats/spanish-classical-guitar`) and prioritize it for Nylon/Oud guitar tracks.
    3. **Add `vpo3-orchestra` as the 5th curated pack:** **Virtual Playing Orchestra 3 — Symphonic Cinema** (full symphonic Sustain Strings, Spiccato/Staccato Strings, Epic Brass Section, and Orchestral Percussion — Lean curated default + Full option), auto-preferred over chamber VSCO 2 when installed.
    4. Retain existing `vsco2-orchestra` and `salamander-grand` cards.
- **Two-Milestone Empirical A/B Verification:**
  - Verify Milestone A (Transcription + Per-Stem Dynamics + Auto-Mix) and Milestone B (Upgraded Packs + Basic Pitch Guitar) using `midi_studio_bench` metrics (original vs. rendered 5-band spectral balance & sectional RMS) plus direct A/B listening on short Intro, Verse 1, and Drop 1 slices.

### Non-Goals
- Hosting desktop-only third-party VST3/CLAP plugins (explicitly deferred by the user until after all pure-Rust free options are exhausted).
- Implementing a DecentSampler (`.dspreset` / Pianobook) XML loader in this phase (deferred unless we still need manual user-imported Pianobook instruments later).
- Self-hosting any sound packs or models (keep direct third-party upstream downloads).
- Using hidden audio stems in `Full MIDI (AI Studio)` playback or export.

### Anti-Goals
- **Real-time audio safety regressions:** Zero heap allocations, zero mutex locks, and zero `NaN`/denormal values inside the `cpal` audio callback (`AGENTS.md`).
- **False-positive pack or AI readiness badges:** Upgraded packs with newly added instruments must never show a green `"Installed"` badge if the new instrument files are missing; Basic Pitch readiness must reflect real installation state (`AGENTS.md`).
- **C/C++ FFI audio dependencies:** Keep the entire Rust audio engine 100% pure Rust so future mobile builds stay clean (`AGENTS.md`).
- **Overfitting strictly to one song:** Every threshold, bleed gate, and auto-mix curve must operate from general relative acoustic measurements (per-stem RMS ratios, band ratios, key/scale awareness, duration/IOI geometry) so *any* imported pop, trap, rock, or orchestral song benefits.

---

## 3. Constraints

- **Stack:** Tauri v2, Rust 2021, React 19, TypeScript, Vite 6, Tailwind CSS v4.
- **Pure-MIDI Philosophy (`AGENTS.md`):** Output of `Full MIDI (AI Studio)` is strictly editable MIDI notes, standard MIDI CCs (`CC 11`, `CC 64`, `PitchBend`), and editable track mixer/FX parameters.
- **Zero-Hosting & Storage Awareness:** Direct upstream GitHub / official open-source ZIP/raw downloads only; respect the user's custom Pack Storage Folder and offer Lean defaults (~10–140 MB) alongside Full options to protect tight `C:` drives.
- **Offline/Mobile Safety:** Desktop-only Python tools (`Demucs`, `YourMT3+`, `ADTOF`, `Basic Pitch`) remain gated behind `#[cfg(desktop)]` with clean fallback when offline or unavailable.
- **Quality Gates:** `cargo clippy --manifest-path src-tauri/Cargo.toml --offline --all-targets -- -D warnings`, `cargo test --manifest-path src-tauri/Cargo.toml --offline`, and `pnpm build` must all pass with zero warnings/errors.

---

## 4. Approaches Considered

| Approach | Summary | Trade-offs | Decision |
|---|---|---|---|
| **1. Surgical Transcription & Auto-Mix Overhaul** | Fix Drop Sustain Strings, add per-stem dynamics/bleed gating, tighten trap drum tracking, and add reference-matched Auto-Mix using only existing models & SFZ packs. | **Pros:** Fastest, zero new downloads. **Cons:** Still held back by boxy vintage `0x808` drums, small Lean chamber strings, and YourMT3+ guitar riff smudging. | Too partial on its own |
| **2. Full Free Studio Stack (Upgraded Existing Packs + VPO 3 as 5th Pack)** | All of Approach 1, plus Spotify Basic Pitch (ONNX) on isolated guitar stems, Modern Hard Trap CC0 kit inside `studio-drums`, FreePats Spanish Nylon inside `meta-guitars-piano`, and Virtual Playing Orchestra 3 as a 5th curated pack. | **Pros:** Attacks every audible gap at once (wrong notes, missing sustain drop, bleed clutter, dark mix, boxy drums, small strings) while staying 100% pure Rust, built-in, zero-hosting, and uncluttered for beginners. **Cons:** Larger multi-module project; adds ~15–40 MB ONNX model + 1 new pack card. | **Chosen (User Pick)** |
| **3. Full Studio Stack + Pure-Rust DecentSampler (`.dspreset`) Engine** | Approach 2 plus a native XML `.dspreset` loader for Pianobook libraries. | **Pros:** Unlocks huge free Pianobook ecosystem while mobile-safe. **Cons:** Pianobook requires manual browser login/downloads (cannot 1-click auto-install on Song Import) and adds heavy parser/modulation scope before verifying Approach 2. | Deferred (next option if needed) |

*(Desktop VST3/CLAP plugin hosting was also discussed and explicitly deferred by the user unless pure-Rust free options plateau below 90%.)*

---

## 5. Architecture & Detailed Design

### 5.1 Pillar 1 — Per-Stem Transcription, Bleed Elimination & Drop Strings Fix

#### A. Fix Chord-Aware `Spiccato` vs. `Sustain` String Splitter (`src-tauri/src/midi_import.rs`)
- **Root Cause:** Lines 1441–1460 compute `prev_ioi` and `next_ioi` between consecutive elements of `base_str.notes` sorted by `start_beat`. For any chord or octave pair (`|start_a - start_b| <= 0.03` beats), `min_ioi == 0.0 < 0.30`, misclassifying all sustained chords/octaves as `Spiccato`.
- **Fix:**
  - Group simultaneous chord/octave notes within a `0.03`-beat chord window (`CHORD_WINDOW_BEATS`), or compute `prev_non_chord_ioi` and `next_non_chord_ioi` by scanning past notes within `<= 0.03` beats of `n.start_beat`.
  - Classify each note (or simultaneous chord slice) by **duration first**:
    - `duration_beats >= 0.60` → **`Sustain Strings`** (soaring legato melodies, sustained chords, octave leads).
    - `duration_beats < 0.45` → **`Spiccato Strings`** (short percussive rhythmic stabs/ostinatos).
    - Ambiguous band (`0.45..0.60` beats) → `Spiccato Strings` only when `non_chord_min_ioi < 0.35`, otherwise `Sustain Strings`.
  - Ensure `Sustain Strings` still runs sustained-note stitching (`140 ms`) and legato phrase bridging (`95 ms` gap / `30 ms` overlap) so fragmented AI string notes reconnect into sweeping melodic lines.

#### B. Per-Stem Dynamics Envelope & Bleed Gating (`src-tauri/src/audio/dynamics.rs`, `midi_import.rs`, `stems.rs`)
- **Data Structure (`StemDynamicsMap` in `dynamics.rs`):**
  - Holds `mix: AudioDynamicsEnvelope` plus an optional per-stem map (`HashMap<String, StemAudioProfile>`) keyed by Demucs stem name (`"drums"`, `"bass"`, `"guitar"`, `"piano"`, `"other"`, `"vocals"`).
  - Each `StemAudioProfile` contains:
    - `envelope: AudioDynamicsEnvelope` (4-band 20 ms RMS contour of that isolated stem WAV).
    - `active_rms: f32` and `p95_rms: f32` (absolute linear RMS of that stem, alongside `mix.p95_full()` so we know how loud this stem truly is relative to the full mix).
    - `band_shares: [f32; 3]` (`Low < 200 Hz`, `Mid 200–2500 Hz`, `High > 2500 Hz` energy fractions computed from active frames).
- **Track Provenance (`ParsedMidiTrack`):**
  - Add `#[serde(skip)] pub source_stem: Option<String>` (transient import-pipeline tag, never pollutes `project.json`) set by `stems.rs` and `midi_studio_bench.rs` (`Some("guitar")`, `Some("other")`, `Some("piano")`, `Some("drums")`, `Some("bass")`, `Some("vocals")`).
  - Keep `enhance_ai_midi_tracks_with_key(...)` backward-compatible by delegating to a new `enhance_ai_midi_tracks_with_stems(tracks, &stem_map, bpm, first_downbeat_sec, detected_key)`.
- **Three-Stage Bleed & Hallucination Filter:**
  1. **Near-Silent Stem Pruning:** If a stem's overall `p95_rms` is more than `20 dB` below `mix.p95_full()` (e.g., `piano.wav` at `-46.9 dB` when mix is `-18 dB`), discard notes from that stem unless they land during a genuinely quiet ambient section (`mix` local RMS `< 0.25 * mix.p95_full()`, preserving real intro/outro celesta/piano chimes when present).
  2. **Per-Note Stem Energy Gate:** For each melodic note from a known stem, check the stem's local RMS at `start_sec`:
     - Drop low-energy bleed notes where `stem_local_rms` is simultaneously below both a stem-relative floor (e.g. `< 0.22 * stem.p95_rms`) AND a mix-relative floor (e.g. `< 0.14 * mix.p95_full()`), while preserving quiet ambient intro/outro motifs where `mix_local_rms` itself is low (`< 0.30 * mix.p95_full()`).
     - Tighten `Brass` gating further: in dense orchestral/trap mixes, Brass notes must coincide with strong local stem energy (`stem_local_rms >= 0.45 * stem.p95_rms`) so stray mid-verse horn hallucinations vanish while real drop brass stabs/swells hit hard.
  3. **Cross-Stem Bleed Arbitration (`guitar` vs. `other`):**
     - Before final humanization, compare notes from `source_stem == Some("guitar")` and `source_stem == Some("other")`.
     - Whenever a `guitar` note and an `other` note overlap within `±45 ms` at the same pitch (or octave-equivalent pitch class), compare local mid-high RMS (`200–8000 Hz`) of `guitar.wav` vs `other.wav`: drop the weaker duplicate (with a small preference margin favoring `guitar` when `guitar.wav` is actively carrying the verse riff).
     - **Intro Plucked Riff Rescue:** When `guitar.wav` is silent (`< 0.15 * guitar.p95`) during a quiet intro/outro section (`mix < 0.45 * mix.p95`) and `other.wav` contains a dense monophonic plucked arpeggio (fast IOI `< 0.30` beats, single-voice texture) immediately preceding a `guitar`-stem track, reassign those arpeggio notes to the `Nylon Guitar` track rather than harsh `Spiccato Strings`.
- **Per-Stem Velocity & `CC 11` Shaping:**
  - Use each track's **own stem envelope** for `shape_note_velocity` and `generate_cc11_expression_curve` (clamped by stem-to-mix headroom so a quiet verse stem actually plays softly and explodes naturally into the drop).

#### C. Tighter Trap Drum Tracking (`src-tauri/src/audio/stem_midi.rs`, `midi_import.rs`)
- **Hi-Hat Isolation & Stability:** Raise hi-hat high-pass filter from `6.8 kHz` to `7.6 kHz` (reducing snare-crack and guitar-pluck leakage into the hat detector) and adapt local thresholding per 2-second window so steady 8th/16th verse hats track cleanly without double-triggering on snare transients.
- **Snare/Clap Backbeat Precision:** Suppress spurious snare hits that occur simultaneously with strong kick transients (`±20 ms`) unless high-mid snap energy (`2.5–6 kHz`) clearly dominates kick energy; refine clap vs. snare classification using attack spread and high-band decay.
- **Soft Rhythmic Pocket Attraction (`is_electronic_trap`):** Gently pull detected trap drum hits within `±22 ms` of the nearest 1/16th (or 1/32nd for rapid hat rolls) grid line by `65%` before applying the subtle `v1.2.0` trap pocket humanizer (`+2 ms` snare pocket, `±1 ms` kick lock, `±3 ms` hat groove). This eliminates random clatter while preserving organic bounce.

#### D. Spotify Basic Pitch (ONNX via `uvx`) on Isolated Guitar Stems (`src-tauri/src/stems.rs`)
- **Runtime & Zero-Bloat Packaging:**
  - Invoke `uvx --python 3.12 --with onnxruntime basic-pitch <out_dir> <guitar_wav> --save-midi` (exact CLI flags verified during implementation; no heavy TensorFlow install).
  - Model weights are small (`~15–40 MB` ONNX + Python deps cached in `uv`).
- **Installer, Execution Gate & Readiness Contract *(Our Call — `AGENTS.md` Compliant)*:**
  - Extend `AiMidiReadiness` with `pub basic_pitch_ready: bool` checked via `<appLocalData>/models/mt3/basic_pitch_ready.marker` (mirroring `adtof_ready`).
  - **Strict Marker Gate on Import:** Automatic Basic Pitch execution during Song Import is **strictly gated on `basic_pitch_ready.marker`** (never silently triggering an unexpected mid-import network download for existing or offline users).
  - **Honest Readiness UI (`PluginsDock.tsx` / `SongImporterModal.tsx`):** Include Basic Pitch verification as a fast final step in the existing **Install / Update AI MIDI Engine** flow. When `yourmt3_ready && adtof_ready && !basic_pitch_ready`, keep `YourMT3+ & ADTOF` usable while displaying an explicit amber warning pill **`"Basic Pitch Missing (Optional)"`** and an **`"Update Engine"` / `"Install Basic Pitch"`** action button (never collapsing into a false-positive all-green `"Installed & Ready"` state while Basic Pitch is missing).
- **Guitar Stem Fusion Policy *(Our Call)*:**
  - In `run_stem_guided_full_midi_pipeline`, when `guitar.wav` is active (`p95_rms` above silence floor) and `basic_pitch_ready` is true, run **both** `YourMT3+` (retaining guitar-family timbre classification: Nylon `24` vs. Steel `25` vs. Electric `27`/`29` and backup chordal notes) **and** `Basic Pitch` (producing `basic_pitch_guitar.mid` with sharp 16th-note onsets, clean durations, and expressive pitch-bend curves).
  - Pure-Rust `fuse_guitar_transcriptions` keeps `YourMT3+`'s classified GM guitar program/preset while taking Basic Pitch's onset timing, note durations, and pitch bends on plucked riffs (deduplicated within `42 ms` and key-cleaned). If Basic Pitch is unavailable or returns empty, transparently fall back to `YourMT3+` (`guitar.wav`).

#### E. `Stems + Full MIDI` (`StemMode::StemsAndMidi` — "Pro Remix") Scope *(Our Call)*
- Keep `StemMode::StemsAndMidi` on its existing **4-stem `htdemucs`** contract (`Drums`, `Bass`, `Vocals`, `Other`) so its `"4 audio stems"` UI promise and existing unit tests stay unchanged.
- Upgrade its MIDI generation step to reuse those 4 already-separated stems inside `StemDynamicsMap`, Rust hybrid drums + 808 sub-bass glide tracking, the chord-aware Spiccato/Sustain splitter, and Reference Auto-Mix (skipping only the 6-stem-only `guitar.wav` Basic Pitch pass).

---

### 5.2 Pillar 2 — Reference-Matched Editable Auto-Mix & Open SFZ Brightness

#### A. Reference-Matched Auto-Mix (`dynamics.rs`, `midi_import.rs`, `useDawStore.ts`, `midi_studio_bench.rs`)
- **Zero Extra UI Clutter (Our Call):** Runs automatically whenever *"Auto-enhance dynamics, sustain & studio mix"* is checked during Song Import. Every computed volume and FX slider is stored as normal editable track parameters so beginners can see *why* the mix works and modify anything freely.
- **IPC / Data Contract:**
  - Add `#[serde(default)] pub suggested_fx_params: Option<FxParams>` to `ParsedMidiTrack` (Rust) and `suggestedFxParams?: FxParams | null` to `ParsedMidiTrack` (TypeScript `src/types/daw.ts`).
  - Frontend (`src/store/useDawStore.ts`): when `autoApplyFx` is enabled, use `parsedTrack.suggestedFxParams` if present, otherwise fall back to `buildFxParamsFromPreset(parsedTrack.suggestedFxPreset)`.
- **How Auto-Mix Computes Values (Pure Rust, Bounded & Musical):**
  - Start from each instrument family's curated base FX chain (e.g., `trap-808-drums`, `sub-bass-glue`, `nylon-oud-pluck`, `orchestral-staccato`, `cinematic-strings`, `epic-brass`, `warm-piano-hall`).
  - Compare each track's real Demucs stem `active_rms` against the mix `active_rms` to adjust `default_volume` within safe musical bounds (e.g. `52..=92`):
    - **808 Sub Bass Guardrail:** Cap 808 Sub Bass relative level so `Sub (0–80 Hz)` stays in the crisp modern range (`~50–62%` of mix energy rather than `74%` mud), and apply a subtle `Eq3` low-mid harmonic warmth (`+1–2 dB`) + controlled low shelf so the 808 hits hard without drowning mids/highs. Also prune/attenuate 808 notes during quiet ambient intro/outro regions where `bass.wav` has no true tonal bass fundamental.
    - **3-Band Spectral Tilt Matching (`Eq3`):** Compare each melodic/drum stem's measured `(Low, Mid, High)` energy ratios against canonical baseline ratios for that instrument family and nudge the track's `Eq3` Bass/Mid/Treble controls within `±6 dB` (`32..=68` on the `0..100` knob scale) — automatically giving bright nylon guitars, soaring drop strings, and crisp trap hi-hats the exact air and midrange presence of the original recording!
    - **Reverb & Width Matching:** Scale track `Reverb` mix gently from stem spaciousness (cleaner/tighter on fast verse guitar plucks `12–18%`, lush cinematic hall on drop Sustain Strings & Brass `36–46%`, crisp slap/hall on modern trap snare/clap `16–22%`).

#### B. Open Up SFZ Velocity Low-Pass & Modernize Built-In Fallback (`sfz/voice.rs`, `studio_synth.rs`)
- **Fix SFZ Darkening (`src-tauri/src/audio/sfz/voice.rs`):**
  - Current `v1.2.0` filter clamps medium-velocity notes (`dyn_drive ≈ 0.5`) down to ~`5–6 kHz` (and soft notes to `1.8–3.2 kHz`), stripping bow sheen, guitar pick sparkle, and hi-hat air.
  - Raise the un-overridden profile cutoff floors while preserving subtle velocity-to-brightness warmth:
    - `StringsSustain`: `4_500 Hz .. 20_000 Hz`
    - `StringsSpiccato`: `5_500 Hz .. 20_000 Hz`
    - `PluckedGuitar`: `5_500 Hz .. 20_000 Hz`
    - `Brass`: `3_500 Hz .. 18_000 Hz`
    - `Piano`: `4_000 Hz .. 20_000 Hz`
    - `Drums`: `8_500 Hz .. 20_000 Hz` (or fully bypassed for high-velocity hits `>= 0.75` so modern trap hi-hat sizzle at `10–16 kHz` is untouched!)
  - Keep explicit SFZ `cutoff` / `fil_veltrack` / `cutoff_oncc` opcodes honored verbatim when authored by a pack.
- **Sharpen Built-In `Studio808Synth` Trap Fallback (`studio_synth.rs`):**
  - Brighten closed/open hi-hat metallic/noise filter (`> 8.5 kHz` air boost + crisp `35–65 ms` tight closed trap envelope) and tighten clap/snare crack so even users with zero packs installed get modern trap punch.

---

### 5.3 Pillar 3 — Upgraded Direct-Upstream Free Sound Packs (5-Card Layout)

Per user decision, keep the **Plugins** tab clean with **5 curated packs total**—upgrading `studio-drums` and `meta-guitars-piano` in-place and adding **Virtual Playing Orchestra 3** as the 5th card:

| # | Pack ID | Display Name | Upstream Source (Direct, Zero-Hosting) | License | New / Upgraded Voices | Approx. Size (Lean / Full) |
|---|---|---|---|---|---|---|
| 1 | `vpo3-orchestra` *(NEW)* | **Virtual Playing Orchestra 3 — Symphonic Cinema** | `atsushieno/aap-sfz-vpo3` (FLAC GitHub mirror) / `studiorack/virtual-playing-orchestra`, with official `virtualplaying.com` / `archive.org` ZIP fallback | Free for commercial music (CC Sampling+ / Attribution) | `vpo3-orchestra:strings-sustain`, `vpo3-orchestra:strings-spiccato`, `vpo3-orchestra:brass-section`, `vpo3-orchestra:timpani` | ~95–140 MB Lean / ~600 MB Full |
| 2 | `vsco2-orchestra` | VSCO 2 CE Chamber Orchestra | `sgossner/VSCO-2-CE` (GitHub) | CC0 1.0 | Existing chamber strings & brass (kept as lightweight/intimate alternative) | ~295 MB / ~2.3 GB |
| 3 | `meta-guitars-piano` *(UPGRADED)* | **Studio Guitars & Upright Piano** | `freepats/spanish-classical-guitar` (GitHub) + `facebookincubator/Meta-open-sound` (GitHub) | CC0 1.0 | **NEW:** `meta-guitars-piano:spanish-nylon` (FreePats Spanish Classical Nylon FLAC/SFZ) + existing Steel Guitar, Nylon Guitar, Upright Piano | ~110 MB Lean / ~1.85 GB Full |
| 4 | `salamander-grand` | Salamander Grand Piano | `sfzinstruments/SalamanderGrandPiano` (GitHub) | CC-BY 3.0 | Existing Yamaha C5 concert grand | ~110 MB / ~460 MB |
| 5 | `studio-drums` *(UPGRADED)* | **Modern Trap / 808 & Acoustic Drums** | `Boochi44/free-drum-samples` (`01-hard-trap/`, GitHub) + `averagenative/0x808` + Virtuosity Drums | CC0 1.0 | **NEW:** `studio-drums:hard-trap` (generated SFZ mapping punchy Hard Trap kick, snare, wide layered clap, crisp closed/open hi-hats with choke group 1, perc, crash) + existing `trap-808` (0x808) & Full `acoustic-kit` | ~22 MB Lean / ~435 MB Full |

#### `vpo3-orchestra` Download & Fallback Strategy *(Our Call)*
- **Primary Lean Path (`download_raw_manifest`):** Fetch only the cherry-picked Symphonic Strings (Sustain & Spiccato), Brass Section, and Timpani `.sfz` + `.flac`/`.wav` files directly from GitHub (`atsushieno/aap-sfz-vpo3` FLAC mirror first, or `studiorack/virtual-playing-orchestra`) — zero monolithic ZIP overhead, minimal temp space (~95–140 MB).
- **Deterministic Fallback (if live GitHub tree lacks loose per-sample files):** Download the official/Archive.org Wave ZIP + Standard Scripts ZIP into temp staging inside the user's configured **Pack Storage Folder** (never hardcoded `C:`), extract only the Lean Strings/Brass/Timpani subset, and delete the staging ZIP immediately. Full quality extracts the complete official Wave + Scripts ZIPs.
- **Timpani Voice Role (`vpo3-orchestra:timpani`, *Our Call*):** Configured as a **pitched melodic Timpani** (`is_drum: false`, `category: "orchestral"`, `fallback_bank: 0`, `fallback_program: 47`, playable on `MelodicKeyboardDock`, and named `timpani` rather than `perc` so `sfz/loader.rs` doesn't misclassify it as `SfzVoiceProfile::Drums`).

#### Pack Schema Upgrades, Additive Updates & Auto-Routing Rules (`sfz_packs.rs`, `midi_import.rs`)
- **Upgrade Detection & Additive Delta Update (`AGENTS.md` Compliant, *Our Call*):**
  - Add `#[serde(default = "default_schema_v1")] pub schema_version: u32` to `InstalledManifest` (`pack_manifest.json`). Bump upgraded packs (`studio-drums`, `meta-guitars-piano`) to `schema_version = 2`.
  - When a previously installed pack has `schema_version < current_schema_version`, report an explicit non-green status (`UpdateAvailable` badge + 1-click **Update** button in `PluginsDock.tsx`). Existing v1 voices keep working until updated; `list_installed_sfz_instrument_ids` only reports voices whose `.sfz` and sample files exist on disk.
  - **Additive Delta Update:** Clicking **Update** first verifies existing v1 manifest files on disk. If intact, it downloads **only the new v2 voices** (~10–25 MB) into staging, moves them into the pack folder, rewrites `pack_manifest.json` with `schema_version = 2`, and evicts stale `pack_id` entries from `SfzRegistry` (avoiding a wasteful `1.85 GB` Full re-download on tight drives). If any v1 file is missing or corrupt, it falls back cleanly to a full atomic reinstall.
- **Smart Auto-Routing Priority (`apply_installed_sfz_routing`):**
  - **Fix Drum vs. Pitched Timpani Check:** Gate drum-kit routing on `tr.is_drum` (not `tr.preset == "drums"`) so non-drum GM Program `47` Timpani is never hijacked by a drum kit.
  - **Trap Drums (`tr.is_drum && is_electronic_trap`):** `studio-drums:hard-trap` → `studio-drums:trap-808` → built-in `Studio808Synth` (`bank=129`).
  - **Acoustic Drums (`tr.is_drum && !is_electronic_trap`):** `studio-drums:acoustic-kit` → `studio-drums:hard-trap` → `.sf2`.
  - **Pitched Timpani (`!tr.is_drum && tr.program == 47`):** `vpo3-orchestra:timpani` → `.sf2`.
  - **Sustain Strings:** `vpo3-orchestra:strings-sustain` → `vsco2-orchestra:strings-sustain` → `.sf2`.
  - **Spiccato Strings:** `vpo3-orchestra:strings-spiccato` → `vsco2-orchestra:strings-spiccato` → `.sf2`.
  - **Brass Section:** `vpo3-orchestra:brass-section` → `vsco2-orchestra:brass-section` → `.sf2`.
  - **Nylon / Plucked Guitar (`program == 24`):** `meta-guitars-piano:spanish-nylon` → `meta-guitars-piano:nylon-guitar` → `.sf2`.
  - **Steel Guitar (`program == 25`):** `meta-guitars-piano:steel-guitar` → `meta-guitars-piano:spanish-nylon` → `.sf2`.

---

### 5.4 Pillar 4 — Two-Milestone Verification & A/B Listening Gate

Extend `src-tauri/examples/midi_studio_bench.rs` so it mirrors the full production pipeline (`StemDynamicsMap`, optional `basic_pitch_guitar.mid`, `suggested_fx_params`, and all 5 packs) and prints a **side-by-side Original vs. Rendered comparison table** (5-band spectral `%` delta + Intro/Verse 1/Drop 1 RMS delta) directly in pure Rust (zero Python dependency needed for metrics!):

- **Milestone A Gate (Transcription, Per-Stem Bleed Gating & Reference Auto-Mix — before swapping packs):**
  - `Sustain Strings` restored in Drop 1 (`drop_1_notes >= 40`).
  - Verse 1 `Spiccato Strings` notes drop sharply (clean verse breathing room) and stray Verse 1 `Brass` honks eliminated (`verse_1_notes == 0`).
  - `drum_hits_0_15s == 0`, `NaNs == 0`, `Peak <= -1.0 dBFS`.
  - `Sub (0–80 Hz)` drops from `74.3%` into `~50–64%`; `Mid (0.8–4 kHz)` and `High (>4 kHz)` rise substantially closer to the original test track.
- **Milestone B Gate (Upgraded Packs + Basic Pitch Guitar + Final A/B Listen):**
  - Install `vpo3-orchestra` (Lean), upgraded `studio-drums` (`hard-trap`), and upgraded `meta-guitars-piano` (`spanish-nylon`), plus run `basic-pitch` on `guitar.wav`.
  - Render full pure-MIDI mixdown, verify all static checks (`cargo clippy -- -D warnings`, `cargo test`, `pnpm build`) and numeric gates, then slice short 20–25s **Intro, Verse 1, and Drop 1** MP3 excerpts and listen directly side-by-side against the original test track, iterating tuning constants until the groove, guitar clarity, soaring orchestral drop, and mix polish sound genuinely cohesive and alive.

---

## 6. What's Left to the Builder

The following implementation details are intentionally left to the builder to determine from live upstream inspection and empirical benchmark tuning:
1. Exact live filenames/paths selected from `Boochi44/free-drum-samples` (`01-hard-trap/`) and `vpo3-orchestra` Lean articulation subset (verified against live GitHub/ZIP trees before coding the downloader manifest).
2. Exact numeric thresholds for per-stem bleed gating, Basic Pitch onset/frame CLI parameters, soft drum grid attraction strength, and `Eq3` spectral-matching gain curves — tuned iteratively against the Milestone A & B A/B benchmark gates.
3. Exact unit test fixtures covering chord-aware Spiccato/Sustain splitting, per-stem bleed gating, cross-stem guitar/other arbitration, `StemMixProfile` Auto-Mix FX generation, SFZ filter brightness bounds, and `schema_version` upgrade status reporting.
4. Any minor UI copy or badge styling updates in `PluginsDock.tsx` and `SongImporterModal.tsx` to display the `"Update Available"` pack state and `Basic Pitch` readiness alongside `YourMT3+` & `ADTOF`.
