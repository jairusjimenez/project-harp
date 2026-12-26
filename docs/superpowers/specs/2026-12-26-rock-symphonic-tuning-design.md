# Project Harp — Rock & Symphonic Pure-MIDI Tuning + SFZ Studio Expansion (v1.4.0)

**Date:** 2026-12-26  
**Status:** Ready for User Approval (Builder Check Completed)  
**Scope:** Full Project (Pitch-Bend Sanitization & Genre-Accurate Transcription, Multi-Stage Guitar Amp + Cabinet DSP, Curated CC0 Rock & Symphonic SFZ Expansion, Dual-Track A/B Verification)

---

## 1. Intent & Why

Project Harp is a beginner-friendly desktop DAW (structured for future Android/iOS mobile export) anchored on **100% Pure Editable MIDI** (`Full MIDI (AI Studio)` outputs only editable MIDI notes, CCs, and mixer/FX settings—never hidden audio stems) and a **100% pure-Rust** real-time audio engine (no C/C++ FFI).

Benchmarking `v1.3.0` on our **#2 Test Track** (`5-Star Summon Drop` — an epic symphonic rock track with atmospheric orchestral intro, fast spiccato ostinato, heavy rock/taiko drums, soaring high-gain distorted electric guitar solo, and solo piano outro) and listening directly to [rendered_pure_midi_track2_v1_3_0.mp3](file:///C:/Users/jairu/.gemini/antigravity/brain/a0000e88-c0fc-4c6c-ab22-1c81c0566056/scratch/render_track2_v1_3_0/rendered_pure_midi_track2_v1_3_0.mp3) exposed five concrete root causes making the render sound **out of tune**, **thin**, and **wrong-genre**:

1. **Stuck & Jagged Pitch Bends Causing Out-of-Tune Notes:**
   - Spotify's `Basic Pitch` (`basic_pitch/note_creation.py:254-260`) quantizes pitch bends into coarse **1/3-semitone (`±33.3` / `±66.7` cent)** steps (`±1365`, `±2731`, `±5461` ticks) and **never writes a center reset (`8192`)** at note-off.
   - `fuse_guitar_transcriptions` (`src-tauri/src/midi_import.rs`) copies all raw Basic Pitch bends onto a polyphonic guitar track merged with `YourMT3+` notes, leaving the channel pitch wheel permanently detuned between notes and warping simultaneous chord tones out of tune.
   - Meanwhile, our 808 sub-bass YIN pitch tracker (`src-tauri/src/audio/stem_midi.rs`) emitted `1,437` frame-by-frame pitch bends chasing upper harmonics in an electric rock bass + low strings stem.
2. **Demucs `piano.wav` Bleed Flooding the Mix (`1,397` Phantom Piano Notes):**
   - On symphonic rock, `htdemucs_6s` leaks distorted guitar overtones and orchestral string harmonics into `piano.wav`. `YourMT3+` transcribed `1,397` loud `Salamander Grand Piano` notes clashing throughout the ostinato and guitar solo (whereas the original only uses soft piano in the outro `2:45–2:57`).
   - Combined with unrestrained mid-range stacking, `LowMid` ballooned to `30.70%` (original `18.45%`) and overall RMS jumped `+3.1 dB` above the reference (`-14.70` vs `-17.83 dBFS`).
3. **Wrong Genre & Instrument Routing Across Every Lead Voice:**
   - **Distorted Lead Guitar -> Classical Spanish Nylon Guitar:** `apply_installed_sfz_routing` routed *all* `preset == "guitar"` tracks (even GM `30` Distortion Guitar) to `meta-guitars-piano:spanish-nylon` with `fx_preset: None`, and `fuse_guitar_transcriptions` merged `1,108` rock solo notes into `Guitar (clean)` (`program: 24`).
   - **Cinematic/Rock Drums -> Dry Hard Trap Kit:** `is_electronic_trap` (`stem_midi.rs:453`) fired `true` on orchestral taiko/bass drum sub energy and sustained crash/ride cymbals, replacing booming rock/cinematic drums with `studio-drums:hard-trap`.
   - **Electric Rock Bass -> Sine `Studio808Synth`:** `is_808_sub` (`stem_midi.rs:786`) fired `true` on low rock bass + cellos.
   - **Organ & Celesta -> Grand Piano; Choir -> Brass:** `apply_installed_sfz_routing` forced every `preset == "piano"` track (including `Organ` program `16` and `Celesta` program `8`) onto `salamander-grand:grand-piano`, while GM `52..=54` (`Choir & Voice`) mapped to `preset: "brass"`.
4. **Basic Single-Stage `GuitarAmp` DSP:**
   - `FxEffectType::GuitarAmp` (`src-tauri/src/audio/fx.rs:1142`) is currently a single `tanh` waveshaper between a `90 Hz` HPF and one biquad LPF—missing pre-gain sustain compression, mid-focused tube preamp voicing, cascaded saturation, and a 4×12 guitar speaker cabinet curve needed for a singing, smooth high-gain lead tone.
5. **Missing Free Multi-Sampled Rock & Symphonic Voices in Lean Packs:**
   - Our 5 Lean packs lack a multi-sampled **Distorted/Clean Electric Guitar**, **Electric Bass**, **Lean Acoustic/Rock Drum Kit** (currently only in 425 MB Full `studio-drums`), and **Symphonic Mixed Choir / Celesta / Orchestral Cymbals** (already sitting inside the `studiorack/virtual-playing-orchestra` repo we download from).

**Goal Statement:** Fix all out-of-tune pitch-bend, piano-bleed, and genre-classification bugs; upgrade our pure-Rust `GuitarAmp` cabinet DSP and SFZ expressive lead/choir profiles; and expand our direct-upstream free CC0 SFZ library with **Rock & Electric Band**, **Lean Rock/Acoustic Drums**, and **VPO 3 Choir/Celesta/Orchestral Percussion**—so **#2 Test Track** sounds genuinely in-tune, rich, and symphonic-rock faithful with **zero regression** on **#1 Test Track** (Dark Trap/Orchestral).

---

## 2. Goals, Non-Goals & Anti-Goals

### Goals
- **Rock-Solid Pitch Accuracy (Zero Stuck or Warped Bends):**
  - Sanitize all imported MIDI pitch bends (Basic Pitch, YourMT3+, bass): always inject `PitchBend(8192)` center resets at note-off / before next onset, strip pitch bends across polyphonic note overlaps, dead-zone/smooth single-bin `±33`-cent Basic Pitch staircase noise while preserving real wide bends (`>= 55` cents), and disable continuous YIN glide bends on non-808 electric bass.
- **Genre-Accurate Instrument & Timbre Detection:**
  - Accurately classify **Trap/808** vs. **Acoustic/Rock/Cinematic** drums and **808 Sub** vs. **Electric Finger/Picked** bass across both #1 and #2 test tracks.
  - Detect **Distorted Electric** vs. **Clean Electric** vs. **Plucked Acoustic/Nylon** guitar timbre from `guitar.wav` so Basic Pitch fusion targets the right guitar track and never overwrites a distorted rock solo into Spanish Nylon.
  - Suppress Demucs `piano.wav` harmonic bleed over dense guitar/orchestral sections via cross-stem arbitration while keeping genuine solo piano passages (like #2's outro and solo piano songs) intact.
  - Rebalance `Spiccato` vs. `Sustain Strings`, Brass energy gating, and Choir/Celesta/Organ routing.
- **Studio-Grade Pure-Rust Lead Guitar & Symphonic Sound:**
  - Upgrade `FxEffectType::GuitarAmp` in `src-tauri/src/audio/fx.rs` to a real-time safe, zero-alloc multi-stage tube preamp + sustain compressor + 4×12 speaker cabinet filter, paired with `"rock-lead-amp"` and `"electric-bass-punch"` presets.
  - Add `SfzVoiceProfile::GuitarLead` (delayed lead vibrato + open harmonics) and `SfzVoiceProfile::Choir` (smooth choral swell/legato).
- **Direct-Upstream Free CC0 Rock & Symphonic SFZ Expansion:**
  - Add 6th curated pack **`rock-band`** (~53 MB Lean / ~263 MB Full, CC0 1.0): `freepats/electric-guitar-FSBS-dist2`, `freepats/electric-guitar-FSBS-clean`, and `freepats/electric-bass-YR` (Finger & Picked Bass).
  - Upgrade **`vpo3-orchestra`** in-place (`schema_version: 1 -> 2`, 1-click delta update): add `choir-mixed`, `celesta`, and `orchestral-perc` (`Vocals/choir-MIXED-normal-mod-wheel.sfz`, `Keys/celesta.sfz`, `Percussion/bassdrum-snare-cymbals.sfz`).
  - Upgrade **`studio-drums`** in-place (`schema_version: 2 -> 3`, 1-click delta update): add a **Lean Studio Rock / Acoustic Kit** (`studio-drums:rock-kit`, ~15–20 MB cherry-picked from CC0 `sfzinstruments/virtuosity_drums`) available in both Lean and Full tiers, plus add a dedicated crash cymbal sample to `hard-trap`.
- **Clean Up Prior Review Hardening Items:**
  - Guard `!cutoff.is_finite()` in `compute_voice_cutoff_hz`, guard `tr.bank == 0` on Timpani routing, harden `verify_pack_manifest` against `..`/absolute paths, and display accurate mixed license metadata on `vpo3-orchestra`.
- **Dual-Track Empirical & Listening Verification:**
  - Verify both **#2 Test Track** (Symphonic Rock) and **#1 Test Track** (Dark Trap/Orchestral) via `midi_studio_bench` metrics and token-lean A/B excerpt listening (`read_file`).

### Non-Goals
- Desktop-only VST3/CLAP plugin hosting (remains deferred unless pure-Rust free options plateau).
- DecentSampler (`.dspreset`) XML loader (remains deferred).
- Self-hosting any sound packs or AI models (strictly direct upstream GitHub downloads).
- Hidden audio stems in `Full MIDI (AI Studio)` playback or export.

### Anti-Goals
- **Breaking #1 Test Track:** All Trap/808 detection, Spanish Nylon routing, Hard Trap kit, and Drop Sustain Strings on `#1 Test Track` must remain equal or better than `v1.3.0`.
- **Real-time audio safety violations:** Zero heap allocations, zero mutex locks, and zero `NaN`/denormals inside `cpal` callbacks (`AGENTS.md`).
- **Dishonest readiness badges:** Upgraded `vpo3-orchestra` (v1 -> v2) and `studio-drums` (v2 -> v3) must show amber `Update Available` until delta-updated (`AGENTS.md`).
- **C/C++ FFI in the audio engine:** Must remain 100% pure Rust (`AGENTS.md`).

---

## 3. Constraints

- **Stack:** Tauri v2, Rust 2021, React 19, TypeScript, Vite 6, Tailwind CSS v4.
- **Pure-MIDI & Pure-Rust Rules (`AGENTS.md`):** Pure editable MIDI output; pure Rust audio engine; zero self-hosted mirrors; version commits formatted `v1.4.0 - (...)`.
- **Lean Storage Discipline:** New `rock-band` Lean pack (~53 MB) + `vpo3-orchestra` v2 delta (~38 MB) + `studio-drums` v3 Lean Rock Kit delta (~15–20 MB) keeps total added Lean footprint to ~110 MB, honoring custom Pack Storage Folder settings.
- **Quality Gates:** `cargo clippy --manifest-path src-tauri/Cargo.toml --offline --all-targets -- -D warnings`, `cargo test --manifest-path src-tauri/Cargo.toml --offline`, and `pnpm build` must all pass cleanly.

---

## 4. Approaches Considered

| Approach | Summary | Trade-offs | Decision |
|---|---|---|---|
| **1. Tuning, Bleed & Routing Fix Only** | Fix pitch-bend resets/smoothing, piano bleed, Trap/808 false positives, SFZ routing guards, and `GuitarAmp` cabinet DSP while relying on `MuseScore_General.sf2` for rock guitar, bass, drums, and choir. | **Pros:** Fastest, zero new downloads. **Cons:** GM SoundFont rock guitar, bass, rock drums, and choir remain thin and synthetic. | Too limited on richness |
| **2. Tuning/Bleed Overhaul + Rock & Symphonic SFZ Studio Expansion** | All of Approach 1, plus curated CC0 `rock-band` pack (`FreePats` Distorted & Clean Electric Guitar + Finger/Picked Bass), `studio-drums` v3 Lean Rock Kit (`Virtuosity Drums`), `vpo3-orchestra` v2 (`Choir`, `Celesta`, `Orchestral Percussion`), upgraded `GuitarAmp` cabinet DSP, and `GuitarLead`/`Choir` SFZ profiles. | **Pros:** Fixes out-of-tune notes and bleed while giving rock/symphonic songs genuine multi-sampled FLAC instruments and singing high-gain tone, staying 100% pure-Rust and mobile-ready. **Cons:** ~110 MB extra Lean downloads; dual-track benchmark verification required. | **Chosen (User Pick)** |
| **3. Pure-Rust Synthesized Rock Instruments** | Approach 1 plus physical-modeling/wavetable electric guitar, rock drums, and choir synths in `studio_synth.rs`. | **Pros:** Zero downloads. **Cons:** Pure synthesis rarely matches real multi-sampled FLAC recordings for distorted guitar, live rock cymbals, and symphonic choir when we already have an SFZ sampler. | Rejected |

*(Desktop VST3/CLAP plugin hosting was explicitly deferred by the user in favor of exhausting pure-Rust free options first.)*

---

## 5. Architecture & Detailed Design

### 5.1 Pillar 1 — Pitch-Bend Sanitization, Genre Classifiers & Bleed Arbitration

#### A. Universal Pitch-Bend Sanitizer (`src-tauri/src/midi_import.rs`)
Add `pub fn sanitize_track_pitch_bends(notes: &[TranscribedNote], control_events: &mut Vec<TranscribedControlEvent>, bpm: f32, is_basic_pitch_source: bool)`:
1. **Polyphonic Overlap Guard:** Sort notes by `start_beat`. For every `PitchBend` event at beat `b`, count how many notes satisfy `n.start_beat <= b && b < n.start_beat + n.duration_beats - 0.005`. If `active_count != 1` (either silent gap or `>= 2` overlapping chord notes), replace the bend with center (`8192`) or drop redundant center duplicates so chords are never warped out of tune.
2. **Basic Pitch Staircase Dead-Zone & Smoothing (when `is_basic_pitch_source == true`):**
   - For each contiguous run of pitch-bend events inside a single monophonic note:
     - Compute the run's peak deviation `max_dev = max(|val - 8192|)`.
     - If `max_dev <= 1450` (~`±35` cents, i.e., `±1` Basic Pitch quantization bin), collapse the run to center (`8192`) so subtle vibrato/pitch-estimation jitter doesn't sound flat/sharp.
     - Otherwise (true intentional guitar bends/slides `>= 55` cents), apply a 3-point weighted moving average `(0.25, 0.50, 0.25)` clamped to `0..=16383` and drop near-duplicate bends (`|delta| < 120` within `25 ms`).
3. **Guaranteed Center Reset (`8192`):**
   - Walk merged `PitchBend` events in time order alongside note boundaries. Whenever a note ends while the last emitted `PitchBend != 8192`, inject `PitchBend { value: 8192 }` at `note_end_beat` (clamped just before the next note onset by `0.002` beats if adjacent) and at the start of any note that has no bend of its own.
   - Deduplicate consecutive identical `PitchBend` values.
- Call `sanitize_track_pitch_bends(..., true)` inside `fuse_guitar_transcriptions` on Basic Pitch bends, AND call `sanitize_track_pitch_bends(..., false)` in `enhance_ai_midi_tracks_with_stems` on all melodic tracks so no track can ever carry stuck bends into playback or export.

#### B. Guitar Stem Timbre Classifier & Smart Guitar Fusion (`stem_midi.rs`, `midi_import.rs`)
Add `pub enum GuitarTimbre { AcousticNylon, CleanElectric, DistortedElectric }` and `pub fn classify_guitar_stem_timbre(samples: &[f32], sample_rate: u32) -> GuitarTimbre` in `src-tauri/src/audio/stem_midi.rs`:
- Analyze active frames (`RMS > 0.20 * p95_rms`) of `guitar.wav`:
  - **Crest / Sustain Factor:** Compute median `peak / rms` over `100 ms` active windows (`crest_db`). High-gain distorted electric guitars are heavily compressed/sustained (`crest_db` low, typically `< 11–12 dB` with sustained energy across `150–400 ms`), whereas plucked nylon/acoustic guitars have high transient crest (`> 14 dB`) and fast pluck decay.
  - **High-Mid Harmonic Density:** Ratio of `1.4–4.8 kHz` RMS to `120–700 Hz` RMS (`hi_mid_ratio`). High-gain distorted guitars carry strong sustained upper-mid harmonic density (`hi_mid_ratio >= 0.45`) with low crest (`crest_db <= 13.0`), whereas nylon guitars have lower sustained `1.4–4.8 kHz` energy and rapid attack-to-decay drop.
- Update `fuse_guitar_transcriptions(yourmt3_tracks, basic_pitch_tracks, bpm, guitar_timbre)`:
  - When `guitar_timbre == GuitarTimbre::DistortedElectric`:
    - Prefer targeting an existing distortion/overdrive guitar track (`program 29..=31`), or promote the primary `"guitar"` track to `program = 30`, `name = "Rock Lead Guitar"`, `suggested_fx_preset = Some("rock-lead-amp")`.
    - Merge Basic Pitch's crisp lead notes + sanitized bends onto that Rock Lead Guitar track, deduplicating overlapping notes from any secondary `Guitar (clean)` track so the distorted solo doesn't double-trigger on Spanish Nylon!
  - When `guitar_timbre == GuitarTimbre::CleanElectric`:
    - Target/preserve `program = 27` (`Clean Electric Guitar`, `fx_preset = Some("dreamy-guitar")`).
  - When `guitar_timbre == GuitarTimbre::AcousticNylon`:
    - Preserve existing v1.3.0 behavior (`program = 24`, `Nylon Guitar`, `nylon-oud-pluck`) so `#1 Test Track` is untouched!
  - Guard the pre-existing `25 -> 24` guitar remap in `src-tauri/src/stems.rs` (`~line 3118`) and `src-tauri/examples/midi_studio_bench.rs` (`~line 480`) so it never touches `program 26..=31` (Electric/Distorted guitars) and only remaps `25 -> 24` when `guitar_timbre == AcousticNylon`.

#### C. Genre-Accurate Drum & Bass Classification (`src-tauri/src/audio/stem_midi.rs`)
1. **Refine `is_electronic_trap` in `transcribe_drum_stem_hybrid`:**
   - Track two additional measurements over `drums.wav` without extra passes:
     - **Hat/Cymbal Decay Crispness (`tight_hat_ratio`):** Fraction of `>7.6 kHz` onsets whose energy drops below `35%` of peak within `65 ms` (trap closed hi-hats decay in `20–50 ms`; rock crash/ride cymbals wash out for `200–1500 ms`!).
     - **Snare Sustain/Body-vs-Snap:** Acoustic rock snares have rich mid-body (`160–420 Hz`) + metallic wire ring; trap claps have short broadband `1.4–4.5 kHz` transients with high `clap_ratio`.
   - Update classifier:
     - `is_electronic_trap = !kick_hits.is_empty() && ((clap_ratio >= 0.42 && tight_hat_ratio >= 0.45) || (sub_ratio >= 0.55 && tight_hat_ratio >= 0.60) || (hat_hits.len() >= kick_hits.len() * 2 && tight_hat_ratio >= 0.65))`
   - Result: `#1 Test Track` (crisp 808 sub kicks + dry tight 16th hats + claps) remains `is_electronic_trap = true`; `#2 Test Track` (orchestral taiko/kick + booming rock snare + long crash/ride cymbals) cleanly classifies as `is_electronic_trap = false`!
2. **Refine `is_808_sub` & Clean Electric Bass Tracking in `transcribe_bass_stem_808`:**
   - Measure **Upper Harmonic Ratio (`harm_ratio`)** on active frames of `bass.wav`: energy in `140–950 Hz` divided by energy in `30–100 Hz` (`sub_energy`). Pure/saturated 808 sub-bass is overwhelmingly fundamental-heavy (`harm_ratio < 0.60` and `sub_energy > mid_energy * 1.45`); picked/fingered rock electric bass (or bass + cellos) has strong `140–950 Hz` harmonic body (`harm_ratio >= 0.55`).
   - Also inspect note pitch-glide prevalence: when `is_808_sub == false`:
     - **Clear continuous YIN pitch-bend events** from `BassStemTranscription::control_events` so rock/electric bass outputs clean, rock-solid discrete MIDI notes (zero 1,437-event harmonic pitch wobble!).
     - In `stems.rs` and `midi_studio_bench.rs`, route `!is_808_sub` bass to `bank = 0`, `program = 33` (`Finger Bass`) or `34` (`Picked Bass`, when attack crest is sharp), `suggested_fx_preset = Some("electric-bass-punch")`, `default_volume = 78` (instead of `Studio808Synth` bank `129`!).

#### D. Piano-Stem Cross-Stem Bleed Arbitration, Choir Routing & String/Brass Balance (`midi_import.rs`)
1. **Cross-Stem Piano Bleed Filter (`source_stem == Some("piano")`):**
   - When `stem_map` contains `"piano"` alongside `"guitar"` and/or `"other"`:
     - For each note on a `source_stem == Some("piano")` track at `t_sec`:
       - Read `piano_rms = stem_map.raw_rms("piano", t_sec)` and `rival_rms = max(raw_rms("guitar", t_sec), raw_rms("other", t_sec))`.
       - Check if an existing `guitar` or `other` note occurs within `±55 ms` that shares the same pitch class (`diff % 12 == 0`) or harmonic fifth/fourth (`diff % 12 == 7`).
       - Prune the piano note if **`piano_rms < rival_rms * 0.60` AND (a harmonic/pitch-class match exists in `guitar`/`other` OR `piano_rms < rival_rms * 0.32`)**.
     - Genuine solo piano passages (e.g., `#2 Test Track` outro `2:45–2:57`, or solo piano songs where `rival_rms` is quiet or `piano_rms >= rival_rms * 0.60`) pass 100% unharmed!
2. **GM Preset Mapping Fixes (`map_gm_program` in `midi_import.rs` — No `TrackPreset` Schema Expansion):**
   - Keep the existing 9 `TrackPreset` values (`drums`, `piano`, `guitar`, `bass`, `strings`, `brass`, `synth`, `mic`, `fx`) so `project.json`, `TRACK_PRESETS`, and `useDawStore` stay 100% backward-compatible *(Builder Call)*.
   - `52..=54` (`Choir Aahs`, `Voice Oohs`, `Synth Voice`): change preset from `"brass"` to **`"strings"`** (`fx_preset = Some("cinematic-strings")`, `sidechain_duck = 28`) so Choir inherits orchestral reverb floor (`36..=46`), orchestral track sort rank, and key-aware ghost cleanup, while `apply_installed_sfz_routing` routes `matches!(tr.program, 52..=54)` strictly to `vpo3-orchestra:choir-mixed` BEFORE the `tr.preset` match (same pattern as Timpani `program == 47`).
   - `29..=31` (`Overdriven` / `Distortion` / `Guitar Harmonics`): set `suggested_fx_preset = Some("rock-lead-amp")` (instead of `None`).
   - `32..=37` (Acoustic/Electric/Slap Bass): set `suggested_fx_preset = Some("electric-bass-punch")` (reserving `"sub-bass-glue"` for `38..=39` Synth/808 Bass).
   - Map `SfzInstrumentEntry.category == "choir"` -> `"strings"` inside `sfzEntryToInstrumentDef` (`src/lib/instruments.ts`), matching `"orchestral"` -> `"strings"`.
3. **Symphonic String & Brass Balance (`midi_import.rs`):**
   - In `split_spiccato_and_sustain_strings`: treat notes with `duration_beats >= 0.45` (lowered from `0.60`) OR high melodic violin lines (`pitch >= 67 && duration_beats >= 0.35`) as **`Sustain Strings`**, keeping genuinely percussive rhythmic stabs (`duration_beats < 0.40` or short fast repeated notes `< 0.45 && non_chord_min_ioi < 0.32`) in **`Spiccato Strings`**.
   - In brass stem energy gating: when `other.wav` is a dominant active stem (`other.p95_rms >= mix.p95_full() * 0.50`, i.e., symphonic arrangement), relax the brass stem-relative gate from `0.45` to `0.30` of `stem.p95_rms` so epic orchestral brass chords & counter-melodies aren't starved out (while preserving the strict `0.45` gate for trap/sparse tracks like `#1 Test Track` where `brass verse_1_notes == 0`).
   - Fix Auto-Mix general bias (`compute_reference_auto_mix`): ensure `Eq3` trims excessive `LowMid` crowding when `Acoustic Piano` + `Spiccato Strings` + `Guitar` are all active simultaneously, and avoid over-boosting mid gain on non-trap rock mixes (`Minor #1` improvement).

---

### 5.2 Pillar 2 — Upgraded Studio `GuitarAmp` + 4×12 Cabinet DSP & SFZ Voice Profiles

#### A. Multi-Stage Tube Amp + 4×12 Speaker Cabinet (`src-tauri/src/audio/fx.rs`)
Upgrade `FxEffectType::GuitarAmp` in place (same 3 params: `param1 = Drive`, `param2 = Tone`, `param3 = Cab/Presence`, zero heap allocations, strictly `NaN`/denormal-safe inside `cpal`!; expand `SlotDsp::bq_l` / `bq_r` from `[Biquad; 3]` to `[Biquad; 5]` stack-allocated + add `param3` (`Cabinet`) to `guitarAmp` in `src/lib/fxCatalog.ts`, defaulting gracefully to `50` on legacy projects):
- **Signal chain per channel (`L/R`) using stack-allocated biquads + 1 scalar envelope follower state (no heap allocations):**
  1. **Pre-Sustain Input Compressor (mild, fast):** Smooths plucked attack spikes and boosts sustaining guitar tails (`+0..+8 dB` scaled by `drive_norm`), giving SFZ lead guitar notes singing sustain through long bends and solos.
  2. **Pre-Amp Tube-Screamer Voicing:** `110 Hz` tight HPF (`bq[0]`) + `+4.5 dB` mid-hump peaking filter at `780 Hz` (`bq[1]`, `Q = 1.1`) so distortion cuts cleanly through an orchestra without low-mid mud.
  3. **Cascaded Dual-Stage Asymmetric Tube Clipping (calibrated across `drive = 0..100`):**
     - Low-to-moderate `drive` (`25..40`): acts as a warm singing lead sustain + light tube harmonic polish (ideal on pre-distorted `rock-band:distorted-guitar` and SF2 `program 30` without harsh double-clipping!).
     - High `drive` (`65..95`): delivers full cascaded high-gain lead saturation for clean DI guitars (`rock-band:clean-guitar`), mics, or synths.
     - Interstage 1-pole LPF (`~6.5 kHz`) between Stage 1 (preamp) and Stage 2 (power amp) with automatic output-level compensation so toggling `GuitarAmp` doesn't blow out track volume.
  4. **4×12 Guitar Speaker Cabinet Filter:**
     - `135 Hz` resonant cabinet punch (`bq[2]`, `+2.5 dB` peak) + `Tone`-controlled upper-mid presence (`bq[3]`, `1.8–3.8 kHz`) + steep 2-pole cabinet LPF (`bq[4]`, `3.6–5.6 kHz`, `Q = 0.9` scaled by `Tone` & `Cab/Presence`) removing buzzy solid-state fizz above `6 kHz`.
- **New FX Presets (wired in `midi_import.rs::build_base_fx_params`, `midi_studio_bench.rs`, and frontend FX presets):**
  - `"rock-lead-amp"` *(Builder Call — avoids double-clipping `dist2`)*: `GuitarAmp (mix=100, drive=32, tone=64, cab=58)` (warm singing sustain + 4×12 cabinet polish on top of `rock-band:distorted-guitar` / SF2 `program 30`) -> `Eq3 (low=44, mid=58, high=54)` -> `PingPongDelay (mix=16, time=42, fb=28)` -> `Reverb (mix=24, size=56, damp=52)`.
  - `"electric-bass-punch"`: `Eq3 (low=58, mid=54, high=42)` -> `Saturator (mix=65, drive=28, warm=52, tone=44)` -> `Compressor (mix=100, punch=56)`.

#### B. SFZ Voice Profiles (`src-tauri/src/audio/sfz/loader.rs`, `voice.rs`)
- Add two new `SfzVoiceProfile` variants:
  - `SfzVoiceProfile::GuitarLead` (matched by `distorted-guitar` / `rock-lead` / `electric-guitar` IDs):
    - Wide velocity filter ceiling (`compute_voice_cutoff_hz` opens up to `18 kHz`, floor `6.5 kHz` so amp harmonics are never muffled).
    - Smooth delayed vibrato LFO (`±16 cents @ 5.4 Hz`, fading in smoothly from `0.22s` to `0.55s` of held note duration) so long lead rock notes sing expressively even without raw Basic Pitch jitter!
  - `SfzVoiceProfile::Choir` (matched by `choir` / `vocals` IDs):
    - Gentle attack floor (`>= 0.045s` if SFZ attack is instantaneous) + warm release (`>= 0.35s`), subtle wide stereo choral drift (`±8 cents @ 4.5 Hz`), warm filter floor (`3.2–14 kHz`).
- Harden `compute_voice_cutoff_hz` (`voice.rs`): guard `!cutoff.is_finite()` before `.clamp(...)` (fixing v1.3.0 Review Minor #3).

---

### 5.3 Pillar 3 — Curated CC0 Rock & Symphonic SFZ Expansion (6 Packs, Zero Hosting)

#### A. New 6th Curated Pack: `rock-band` (`src-tauri/src/sfz_packs.rs`)
- **Card metadata:**
  - `id`: `"rock-band"`
  - `name`: `"Rock & Electric Band"`
  - `author`: `"FreePats Project (CC0)"`
  - `license`: `"CC0 1.0"`
  - `description`: `"High-gain Distorted Lead Guitar, Clean Electric Guitar, and Finger/Picked Electric Bass in lossless FLAC."`
  - `homepage_url`: `"https://freepats.zenvoid.org/ElectricGuitar/"`
  - `lean_approx_bytes`: `55 * 1024 * 1024` (~53 MB verified)
  - `full_approx_bytes`: `265 * 1024 * 1024` (~263 MB verified)
  - `current_schema_version`: `1`
- **Instruments inside `rock-band` (all live-verified GitHub repos):**
  1. **`rock-band:distorted-guitar`** (`fallback_program: 30`, `category: "guitar"`, `is_drum: false`):
     - Source: `freepats/electric-guitar-FSBS-dist2` (`main`, `EGuitarFSBS-dist2 bridge 20220911.sfz`, `max_hikey=86`).
     - **Lean strategy:** Download the upstream `.sfz`, rewrite into `harp_distorted_guitar.sfz` keeping round-robin 1 (`lorand=0` / `_01.flac`, dropping `lorand`/`hirand` so every strike fires reliably — 30 FLACs across both `soft` & `hard` velocity layers, ~33 MB!), and enforce `ampeg_release=0.45`.
     - **Full strategy:** Download original `.sfz` + all 120 FLACs (all 4 round robins, ~131 MB).
  2. **`rock-band:clean-guitar`** (`fallback_program: 27`, `category: "guitar"`, `is_drum: false`):
     - Source: `freepats/electric-guitar-FSBS-clean` (`main`).
     - **Lean:** `EGuitarFSBS-clean bridge small 20260807.sfz` (13 looped FLACs, ~14 MB, `max_hikey=86`).
     - **Full:** `EGuitarFSBS-clean bridge 20260807.sfz` (122 FLACs, ~126 MB).
  3. **`rock-band:finger-bass`** (`fallback_program: 33`, `category: "bass"`, `is_drum: false`) & **`rock-band:picked-bass`** (`fallback_program: 34`, `category: "bass"`, `is_drum: false`):
     - Source: `freepats/electric-bass-YR` (`main`, `FingerBassYR 20190930.sfz` + `PickedBassYR 20190930.sfz`, 25 FLACs total, **6 MB** in both Lean and Full). Note: `url_encode_path` already encodes `#` -> `%23` for `F#.flac`, `G#.flac`, etc.

#### B. Upgrade `vpo3-orchestra` in-place (`schema_version: 1 -> 2`)
- Add 3 instruments directly from `studiorack/virtual-playing-orchestra` (`master`, live-verified):
  - **`vpo3-orchestra:choir-mixed`** -> `Vocals/choir-MIXED-normal-mod-wheel.sfz` (`category: "choir"`, `fallback_program: 52`, `is_drum: false`, 37 looped FLACs)
  - **`vpo3-orchestra:celesta`** -> `Keys/celesta.sfz` (`category: "piano"`, `fallback_program: 8`, `is_drum: false`, 20 FLACs)
  - **`vpo3-orchestra:orchestral-perc`** -> `Percussion/bassdrum-snare-cymbals.sfz` (`category: "orchestral"`, `fallback_program: 47`, `is_drum: false`, 36 FLACs)
- Update `vpo3-orchestra` `current_schema_version = 2`, update `lean_approx_bytes` (~205 MB), and refine license string to `"Mixed Open (CC0 / CC-BY / Sampling+)"` (fixing v1.3.0 Minor #5).
- Support 1-click delta update (`can_apply_delta_update` + `is_delta_update` in `sfz_packs.rs` updated to include `"vpo3-orchestra"` `schema 1 -> 2`) so existing v1 users only download the 3 new SFZs + their referenced FLACs! Verify in unit tests that `Vocals/choir-MIXED-normal-mod-wheel.sfz` renders full audible sustain at default `CC 1 = 0`.

#### C. Upgrade `studio-drums` in-place (`schema_version: 2 -> 3`)
- Add **`studio-drums:rock-kit`** (`harp_rock_kit.sfz`, `category: "drums"`, `fallback_bank: 128`, `fallback_program: 0`, `is_drum: true`) available in **BOTH Lean and Full** tiers!
  - Source: Cherry-pick ~20–26 verified close-mic + overhead FLAC samples directly from CC0 `sfzinstruments/virtuosity_drums` (`master/Samples/...`, ~15–20 MB total):
    - Kick (`35, 36`): 2 velocity layers (`kickmic` + `oh` punch)
    - Snare (`38, 40`) & Rimshot/Sidestick (`37, 39`): 2 velocity layers (`snaremic` / `oh`)
    - Closed Hi-Hat (`42`), Pedal Hat (`44`), Open Hi-Hat (`46`) with choke group (`group=1 off_by=1`)
    - Low / Mid / High Toms (`41, 43, 45, 47, 48, 50`)
    - Crash Cymbal (`49, 55, 57`) & Ride Cymbal / Bell (`51, 53, 59`)
  - Also add a proper crash sample to `hard-trap` (using `oh_crash_crash_vl2_rr1.flac` or Boochi44 crash so `hard-trap` stops aliasing crash onto open-hat — fixing v1.3.0 Minor #4).
- Update `studio-drums` `current_schema_version = 3` (`lean_approx_bytes`: ~34 MB), supporting 1-click delta update from v1/v2 -> v3!
- Harden `verify_pack_manifest` (`sfz_packs.rs`): reject any manifest entry containing `..`, leading `/`, or Windows drive prefixes (`Minor #6`).

#### D. Precision Smart SFZ Routing (`apply_installed_sfz_routing` in `src-tauri/src/midi_import.rs`)
- **Drums (`tr.is_drum`):**
  - If `is_electronic_trap`: `studio-drums:hard-trap` -> `studio-drums:trap-808` -> `studio-drums:rock-kit` -> `studio-drums:acoustic-kit`.
  - If `!is_electronic_trap`: `studio-drums:acoustic-kit` -> `studio-drums:rock-kit` -> `None` (SF2 Acoustic/Rock Kit; NEVER hijack non-trap drums with `hard-trap` or `trap-808`!).
- **Timpani (`tr.program == 47 && tr.bank == 0`):** `vpo3-orchestra:timpani`.
- **Choir (`matches!(tr.program, 52..=54)` — checked before `tr.preset` match):** `vpo3-orchestra:choir-mixed` -> `None` (SF2 Choir).
- **Guitar (`tr.preset == "guitar"`):**
  - `matches!(tr.program, 29..=31)` (Overdrive/Distortion/Rock): `rock-band:distorted-guitar` -> `None` (SF2 Prog 30; NEVER route to `spanish-nylon`!).
  - `matches!(tr.program, 26..=28)` (Jazz/Clean/Muted Electric): `rock-band:clean-guitar` -> `None` (SF2 Prog 27).
  - `tr.program == 25` (Steel Acoustic): `meta-guitars-piano:steel-guitar` -> `meta-guitars-piano:spanish-nylon`.
  - Otherwise (`24` Nylon / `104..=107` Oud/Sitar): `meta-guitars-piano:spanish-nylon` -> `meta-guitars-piano:nylon-guitar` -> `meta-guitars-piano:steel-guitar`.
- **Bass (`tr.preset == "bass"`):**
  - If `tr.bank == HARP_STUDIO_SYNTH_BANK`: keep `Studio808Synth` (`None`).
  - If `tr.program == 34` (Picked Bass): `rock-band:picked-bass` -> `rock-band:finger-bass`.
  - If `matches!(tr.program, 32..=37)`: `rock-band:finger-bass` -> `rock-band:picked-bass`.
- **Piano (`tr.preset == "piano"`):**
  - If `tr.program == 8` (Celesta): `vpo3-orchestra:celesta` -> `None` (SF2 Celesta).
  - If `matches!(tr.program, 9..=23)` (Glockenspiel/Mallets/Organ): `None` (SF2 Organ/Mallet — NEVER hijack with `salamander-grand`!).
  - Otherwise (`0..=7` Pianos): `salamander-grand:grand-piano` -> `meta-guitars-piano:upright-piano`.
- **Strings & Brass:** Unchanged VPO 3 -> VSCO 2 priority (`strings-spiccato`, `strings-sustain`, `brass-section`).

---

### 5.4 Pillar 4 — Dual-Track Benchmark & Acceptance Gates

Update `src-tauri/examples/midi_studio_bench.rs` to wire `classify_guitar_stem_timbre`, `sanitize_track_pitch_bends`, non-808 electric bass routing, `"rock-lead-amp"` / `"electric-bass-punch"` presets, and 6 Lean pack installs (`--install-lean-packs`).

**Acceptance Gates (Both Tracks Must Pass Simultaneously):**
1. **#2 Test Track (`5-Star Summon Drop` — Symphonic Rock):**
   - `is_electronic_trap_drums == false`, `is_808_sub_bass == false`.
   - `Rock Lead Guitar` routed to `rock-band:distorted-guitar` + `rock-lead-amp`; **0 stuck pitch bends** and **0 polyphonic-overlap pitch bends**.
   - Drums routed to `studio-drums:rock-kit`; Bass routed to `rock-band:finger-bass` or `picked-bass` with `0` noisy YIN glides; `Organ` NOT hijacked by `salamander-grand`; Choir (if present) routed to `vpo3-orchestra:choir-mixed`.
   - `Acoustic Piano` bleed notes reduced dramatically during dense guitar/orchestral sections while preserving outro piano (`2:45–2:57`).
   - `Sustain Strings` and `Brass Section` carry full symphonic weight; `RMS` within `±2.0 dB` of original (`-17.83 dBFS`), `LowMid <= 24%`, `Peak <= -1.0 dBFS`, `NaNs == 0`.
   - Direct A/B listening (`read_file` on intro, ostinato, guitar solo climax) confirms **in-tune lead guitar, singing high-gain amp tone, punching rock drums, and lush symphonic richness**.
2. **#1 Test Track (`uploaded_media_1797509401588.mp3` — Dark Trap/Orchestral, Zero Regression):**
   - `is_electronic_trap_drums == true`, `is_808_sub_bass == true`.
   - Still routes to `studio-drums:hard-trap`, `Studio808Synth`, `meta-guitars-piano:spanish-nylon`, `vpo3-orchestra:{strings-spiccato, strings-sustain, brass-section}`.
   - `drum_hits_0_15s == 0`, `Sustain Strings drop_1_notes >= 35`, `Brass verse_1_notes <= 2`, `Peak <= -1.0 dBFS`, `NaNs == 0`, overall RMS and 5-band spectral balance equal or better than `v1.3.0`.

---

## 6. Decisions Made & What's Left to the Builder

### Decided by User
- Stay **100% pure-Rust & built-in SFZ/DSP** (defer VST3/CLAP plugins for now).
- **Approach 2** chosen; ~100–130 MB additional Lean pack size is approved.
- Keep **100% pure editable MIDI** (`Full MIDI (AI Studio)`) and **zero self-hosted mirrors** (`AGENTS.md`).

### Engineering Calls Made (Please Check While Reading)
- **No Double-Clipping on `rock-band:distorted-guitar`:** Since `EGuitarFSBS-dist2` (and SF2 `program 30`) are already amp-distorted recordings, the auto-applied `"rock-lead-amp"` preset runs `GuitarAmp` at moderate `drive=32` (adding singing sustain compression, tube warmth, and 4×12 cabinet sculpting without harsh second clipping), while `GuitarAmp` still provides full high-gain distortion at `drive=65–95` when used manually on clean guitars or mics.
- **No `TrackPreset` Schema Expansion for Choir:** GM `52..=54` (`Choir & Voice`) maps to existing `preset: "strings"` (inheriting orchestral reverb floor, sort order, and sidechain ducking) and routes to `vpo3-orchestra:choir-mixed` by GM program (`52..=54`) — avoiding any `project.json` schema break or Track UI churn.
- **Stack-Allocated 5-Biquad `SlotDsp` + `Cabinet` Knob:** Expanded `SlotDsp::bq_l`/`bq_r` from 3 to 5 fixed-size stack biquads (zero heap allocations) and exposed `param3` (`Cabinet`) on `GuitarAmp` in `fxCatalog.ts` (defaulting safely on old saved projects).

### Left to the Builder (Implementation Details)
- Exact `virtuosity_drums` sample filenames to cherry-pick for `studio-drums:rock-kit` (verified via live GitHub API during implementation so 100% of URLs return HTTP 200 and parse cleanly).
- Exact DSP filter coefficients and drive/cab calibration for `GuitarAmp`, verified by unit tests (`NaN`-safety, bounded output, high-frequency cabinet rolloff `>6 kHz` attenuation) and direct listening on `#2 Test Track`.
- Exact numeric tuning of `classify_guitar_stem_timbre`, `is_electronic_trap`, `is_808_sub`, and piano cross-stem arbitration thresholds within the architectural bounds above, backed by unit tests on synthetic signals plus empirical verification against both `#1` and `#2` test tracks.
- Frontend FX preset registry updates (`rock-lead-amp`, `electric-bass-punch`) and `"choir"` category icon/color mapping in `src/lib/instruments.ts` and `PluginsDock.tsx` (which dynamically renders `CURATED_PACKS` from Rust).
