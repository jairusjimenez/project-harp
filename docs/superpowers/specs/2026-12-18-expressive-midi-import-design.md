# Expressive MIDI Song Import & Studio Sound Packs — Design Document

**Date:** 2026-12-18  
**Project:** Project Harp (`d:\Antigravity\project-harp`)  
**Scope:** Full-project design (Rust Audio/MIDI Engine + Song Import Pipeline + Plugins Sound Packs)  
**Status:** Ready for user approval (builder-checked)

---

## 1. Intent & Why

Project Harp's AI Song Importer (`YourMT3+` + `ADTOF`) already transcribes the musical notes, melodies, arpeggios, orchestral runs, and drum grooves of complex songs accurately. However, side-by-side listening of the user's test track (`uploaded_media_1797509401588.mp3`, a cinematic orchestral trap track) against Project Harp's exported MIDI MP3 revealed why the output still sounds mechanical and "too basic":

1. **Abrupt on/off "button-press" notes:** Sustained strings, pads, brass, and synth lines start with a harsh click and cut off abruptly when notes end. Long held notes are often fragmented by AI transcription into short re-triggered chunks with tiny gaps, and Piano/Synth tracks import completely dry (no room reverb or tail).
2. **Flat, uniform loudness:** `YourMT3+` and `ADTOF` output near-constant note velocities, so quiet ambient intros, delicate 16th-note plucked arpeggios, ghost drum hits, and massive orchestral chorus drops all hit at identical loud volume.
3. **Harsh / mismatched GM voices & drum artifacts:** Occasional mis-classified nasal GM patches (e.g., solo reeds, harpsichord, harsh synth leads) jump out loudly over cinematic arrangements, ambient intros pick up stray noise drum hits, and `ADTOF` + `YourMT3+` can double-trigger drums just outside the current 25 ms dedup window.
4. **No expressive playback & thin starter samples:** Our MIDI parser drops all Control Change (CC) and Pitch Bend events, our sequencer only fires bare `note_on`/`note_off` events, and everything plays through the lightweight ~32 MB `GeneralUser-GS.sf2` starter sound pack.

**Focus for this milestone:** Make **Import Song → Full MIDI** sound genuinely musical, dynamic, and lush out of the box (both during live playback and offline MP3 export). Fixing expressive MIDI playback at the engine level establishes the foundation that future live keyboard recording improvements will inherit.

---

## 2. Goals, Non-Goals & Anti-Goals

### Goals
- **Audio-guided dynamics:** Imported MIDI tracks mirror the real loudness contour of the original song — soft intros stay gentle, fast arpeggios breathe with metric accents, and chorus drops hit with full energy.
- **Smooth, connected phrasing:** Fragmented held notes on sustained instruments (Strings, Pads, Brass, Choir, Bass, Synth) are stitched into smooth sustained notes with gentle CC 11 volume swells and tails; Piano/Harp/Celesta tracks get clean harmonic re-pedaling (`CC 64`) so notes ring out naturally.
- **Humanized, clean drum grooves:** Stray hits during silent/ambient intros are pruned, doubled `ADTOF` + `YourMT3+` hits are de-flammed, and drum velocities reflect real onset loudness plus groove accents.
- **Balanced, non-dry auto-mix:** Every imported instrument category (including Piano & Synth) receives tasteful default spatial/tonal FX, subtle stereo placement, balanced initial mix levels, and safer GM patch remapping for harsh AI mis-classifications.
- **Studio Sound Packs in Plugins:** Users can install and switch to MIT-licensed, higher-fidelity SoundFonts (**MuseScore General ~215 MB** and **FluidR3 GM ~148 MB**) in one click from the Plugins tab, or import any custom local `.sf2` file.
- **100% live/export & project parity:** Expressive CC/Pitch-Bend playback sounds identical in real-time WASAPI playback and offline MP3 export, and persists cleanly in `project.json` with full backwards compatibility for existing projects.

### Non-Goals
- **Live keyboard/mouse recording fixes** (`MelodicKeyboardDock.tsx`, `DrumPadsDock.tsx`) are explicitly deferred to a follow-up once Song Import sounds right.
- **Piano Roll / CC automation lane UI** is out of scope for this milestone; expression curves are generated automatically on import and replayed transparently.
- **Stem-first multi-pass transcription** (splitting with Demucs before transcribing each stem separately) is out of scope for this milestone to keep song imports fast.
- **VST / CLAP plugin hosting** is out of scope.

### Anti-Goals (Failure Modes to Prevent)
- **Real-time audio glitches or stuck state:** Zero heap allocations, mutex locks, or `O(N)` full-song scans inside the `cpal` callback. Stopping, pausing, seeking, looping, or muting must **never** leave a sustain pedal (`CC 64`) stuck down, pitch bend off-center, or expression (`CC 11`) stuck near zero.
- **Harmonic mud / reverb wash:** Sustain pedal must lift cleanly on chord/phrase boundaries; rhythmic drums, bass, and plucks must stay punchy rather than drowned in reverb.
- **Breaking existing projects or user edits:** Older `project.json` files lacking `controlEvents` must load seamlessly with empty defaults; moving/deleting notes on the timeline must continue to work cleanly.
- **Broken or dishonest plugin indicators:** Follow `AGENTS.md` — never display a positive "Ready/Active" badge unless the SoundFont is genuinely installed, RIFF/sfbk-validated, and loaded.

---

## 3. Constraints & Technical Grounding

- **Real-time safety:** `src-tauri/src/audio/mod.rs` uses lock-free `rtrb` ring buffers and defers all heap drops to `harp-audio-host` via `AudioGarbage`. Any new control-event vector swapped into `TimelineSequencer` must follow the exact same garbage-return pattern.
- **`rustysynth 1.3` capabilities:** Verified supported MIDI messages via `Synthesizer::process_midi_message(channel, command, data1, data2)`:
  - `CC 0` / `CC 32` (Bank Select), `0xC0` (Program Change)
  - `CC 1` (Modulation / Vibrato), `CC 7` (Channel Volume), `CC 10` (Pan), `CC 11` (Expression), `CC 64` (Sustain / Hold Pedal), `CC 91` (Reverb Send), `CC 93` (Chorus Send)
  - `0xE0` (14-bit Pitch Bend)
  - Note: `rustysynth` does **not** reliably apply arbitrary SF2 2.01 modulators like `CC 72`/`CC 73` (release/attack overrides) across SoundFonts. Therefore, smooth attack bloom and smooth endings **must** be achieved via **CC 11 Expression ramps + CC 64 Sustain + legato note stitching + per-bus DSP FX**, not CC 72/73.
- **Cross-platform / Mobile readiness:** All new audio analysis, MIDI post-processing, sequencer CC playback, and SoundPack management must remain pure cross-platform Rust (no desktop-only crates outside `#[cfg(desktop)]`).
- **Workspace rules (`AGENTS.md`):** Bare binary names for sidecars, honest negative readiness labels, version/commit convention `v1.x.x - (...)`.

---

## 4. Approaches Considered

| Approach | Summary | Trade-offs |
|---|---|---|
| **Option 1: Audio-Guided Expression Engine only** | Upgrade Rust MIDI post-processing (audio-guided velocity + CC 11 swells + note stitching + sustain + drum cleanup + auto-mix) and expressive sequencer playback while keeping `GeneralUser-GS.sf2`. | Fast to build, zero extra downloads, fixes robotic phrasing — but raw instrument tone remains limited by the 32 MB GeneralUser GS samples. |
| **Option 2: Audio-Guided Expression Engine + Studio Sound Packs *(Selected)*** | Everything in Option 1, **plus** MIT-licensed high-fidelity SoundFonts (**MuseScore General ~215 MB** and **FluidR3 GM ~148 MB**) installable in one click in Plugins, plus local `.sf2` import. | Fixes **both** robotic performance *and* thin/cheesy 90s GM timbres while keeping Song Import fast and 100% self-contained. Requires a one-time ~150–215 MB download in Plugins for the upgraded pack. |
| **Option 3: Stem-First Deep Transcription** | Split songs via Demucs first, transcribe each stem independently, and extract per-stem loudness & pitch-bend glides. | Cleanest per-stem separation and true per-instrument dynamics, but makes imports 2–3× slower and still requires Option 2's expressive playback + richer SoundFonts. |

**Decision:** The user selected **Option 2**. Option 3 can be layered on as an optional "High-Precision Stem Mode" in a future release without redoing any of Option 2's architecture.

---

## 5. Architecture & Design

The system splits into **four clean subsystems**:

### 5.1 Audio-Guided Dynamics & Expression Analyzer (Rust)
A new pure-Rust module (`src-tauri/src/audio/dynamics.rs`) analyzes the prepared WAV audio (`mix_wav`, already on disk during `run_ai_full_midi_pipeline` in `src-tauri/src/stems.rs`) before/during MIDI post-processing.

- **Multi-Band RMS Envelope (20 ms hop):**
  - Downmix WAV to mono and compute frame-by-frame RMS across 4 lightweight zero-dependency IIR-filtered bands:
    - **Sub/Low (`< 200 Hz`)**: guides Bass, Contrabass, Timpani, and Kick drum energy.
    - **Mid (`200 Hz – 2.5 kHz`)**: guides Piano, Guitar/Oud, Strings, Brass, Choir, Synth, and Snare energy.
    - **High (`> 2.5 kHz`)**: guides Hi-Hats, Shakers, Cymbals, Bells/Celesta, and high string brightness.
    - **Full-band RMS**: macro song loudness contour (intro vs verse vs drop) and silence-floor detection.
  - Compute the 95th-percentile RMS (`p95`) per band for stable normalization (immune to single-sample clipping spikes).
- **Per-Note Velocity Assignment:**
  - For each transcribed note, look up the band RMS over a short window around `note.start_sec` (`[-15 ms, +65 ms]` for percussive/plucked, `[0 ms, +120 ms]` for sustained) blended with macro full-band RMS (`0.65 * band + 0.35 * full`), mapped through a gentle musical power curve (`rms_norm.powf(0.55)`) into instrument-family velocity ranges:
    - Sustained orchestral (`strings`, `brass`, `synth`, `choir`): `38..=114`
    - Plucked / Keys (`piano`, `guitar`, `harp`, `pluck`): `42..=118`
    - Bass (`bass`): `52..=120`
    - Drums (`drums`): `40..=124` (Kick/Snare weighted toward Low/Mid; Hats/Cymbals weighted toward High).
  - Add subtle **metric groove accenting** (beat 1: `+6`, beat 3: `+3`, off-beat 16ths: `-6`) and deterministic micro-variation (`±3` seeded from beat index) so rapid 16th-note arpeggios and hi-hats feel played by a human rather than a machine gun.
- **Audio-Guided `CC 11` Expression Curves (Sustained Tracks):**
  - For sustained tracks (`strings`, `brass`, `synth`, `bass`), generate `MidiControlEvent` (`CC 11`) automation points sampled along active note spans (~80 ms / 1/8-beat resolution, delta-compressed to emit only when value changes by ≥ 3):
    - **Attack bloom:** When a sustained phrase begins after ≥ 120 ms of silence on that track, ramp `CC 11` smoothly from ~60 → target level over ~45–90 ms (family-dependent: slower for Strings/Pads/Choir, tighter for Brass/Bass) so sustained voices swell in smoothly instead of clicking.
    - **Intra-phrase dynamics:** Track the smoothed band RMS envelope during long held notes (≥ 0.5 beats) so swells and fade-outs follow the real recording!
    - **Gentle release taper:** Just before a sustained phrase ends into silence (final 60–100 ms of notes ≥ 0.75 beats), taper `CC 11` smoothly down toward ~68 before `note_off`, then reset `CC 11` ready for the next phrase.
  - Ensure `CC 11` never drops below a safe musical floor (`40`) during active notes so tracks never vanish unexpectedly.

### 5.2 Musical MIDI Post-Processing Overhaul (`src-tauri/src/midi_import.rs`)

**Pipeline boundary (Direct `.mid` vs AI Song Import — Our Call):**
- `parse_midi_bytes` remains clean and faithful for **direct `.mid` file imports**: it parses notes + native MIDI Control Changes (`CC 1`, `CC 11`, `CC 64`) and `PitchBend` (`0xE0`) without altering authored staccato timings, 32nd-note drum rolls, velocities, or GM instruments.
- All **AI-only expressive & cleanup passes** (audio-guided velocity & `CC 11`, sustained-note stitching & legato bridging, smart `CC 64` re-pedaling, ambient-intro drum pruning, `45 ms` drum de-flam, harsh GM patch remapping, auto-vol/pan, and auto-FX) are gated behind `SongImportRequest.auto_enhance` (default `true`, exposed in `SongImporterModal` as `"Auto-enhance dynamics, sustain & studio mix"`). Unchecking this toggle acts as a **raw-transcription escape hatch**, bypassing all expressive/mix post-processing and returning the raw aligned `YourMT3+` (+ optional `ADTOF`) notes.

1. **Preserve Native MIDI Control & Pitch-Bend Events (All `.mid` & AI Imports):**
   - Extend `parse_midi_bytes` to capture `MidiMessage::Controller` (`CC 1`, `CC 11`, `CC 64`) and `MidiMessage::PitchBend` (14-bit `0..=16383`) into `ParsedMidiTrack.control_events: Vec<TranscribedControlEvent>` alongside notes, shifted by `first_downbeat_sec` and mapped to beats identically to notes.
   - When AI enhancement runs during song import, merge audio-guided `CC 11` / smart `CC 64` cleanly without overwriting valid pitch bends.
2. **Fragmented Sustained-Note Stitching & Legato Bridging (AI Enhance):**
   - For sustained families (`strings`, `brass`, `synth`, `bass`):
     - **Same-pitch stitching:** Merge adjacent notes of the exact same MIDI pitch when `next.start_sec - prev.end_sec <= gap_threshold` (`140 ms` for Strings/Choir/Pads, `100 ms` for Brass/Synth/Bass) into a single continuous note, preserving the combined span.
     - **Legato phrase bridging:** When consecutive notes on a monophonic/melodic sustained line change pitch with a tiny gap (`0..=60 ms`), extend the outgoing note by `15–25 ms` (clamped so it doesn't overlap the next note excessively) to remove staccato gaps between connected phrase notes.
   - Do **not** stitch drums or percussive/plucked instruments (`drums`, `guitar`, `piano`, `harp`) so fast repeated notes and arpeggios keep crisp rhythmic articulation.
3. **Smart Sustain Pedal (`CC 64`) for Keys & Plucked Harp/Bells (AI Enhance):**
   - For `piano` and `harp`/`celesta`/`music box` tracks (when the source MIDI doesn't already carry `CC 64` pedal data):
     - Emit `CC 64 = 127` (Sustain On) at phrase starts and perform crisp **re-pedaling** (`CC 64 = 0` followed 15 ms later by `CC 64 = 127`) whenever the lowest active pitch (harmonic root) changes or every 4 beats (bar boundary), lifting cleanly (`CC 64 = 0`) after the final note of a phrase.
   - For Acoustic/Nylon Guitar (`program 24..=25`, `104..=107`), apply a subtle release tail extension (`+40 ms` when the same pitch isn't immediately re-plucked) instead of full sustain pedal so fast arpeggios ring warmly without blurring.
4. **Drum Track Cleanup & De-Flam (AI Enhance):**
   - **Ambient-intro noise pruning:** Drop isolated drum hits whose local full-band RMS is below `10%` of the song's `p95` RMS (eliminating phantom kicks/crashes during silent/ambient intros).
   - **Wider de-flam fusion:** Increase `merge_drum_tracks` same-class dedup window from `25 ms` to `45 ms` (and run same-pitch drum dedup within `35 ms` in the AI enhancement pass) so Kick/Snare/Hat/Cymbal hits never double-trigger.
5. **Safer GM Patch Cleanup, Track Consolidation & Complete Auto-Mix Defaults (AI Enhance):**
   - **Harsh GM patch softening (AI Enhance only):** When `YourMT3+` classifies a track as a notoriously harsh/nasal GM patch in a dense mix, remap to a cleaner, more musical GM voice:
     - Harpsichord (`6`) → Nylon Guitar (`24`) or Acoustic Grand (`0`) depending on note density
     - Accordion / Harmonica (`21..=23`) → String Ensemble (`48`) or Warm Pad (`89`)
     - Solo Reed / Oboe / Bassoon / Bagpipe (`68..=71`, `109`) → Warm String Ensemble (`48`) or French Horn (`60`) when accompanied by orchestral strings/drums
     - Harsh Square / Saw Lead (`80..=81`) in acoustic/orchestral context → Warm Pad (`89`) or Synth Strings (`50`) unless the song is predominantly synth-driven
   - **Merge Remapped Duplicate Programs (Our Call):** If remapping lands on a `(is_drum, program)` that already exists in the imported arrangement (e.g., Oboe `68` → String Ensemble `48` alongside an existing `48`), merge and re-deduplicate their notes into that single track so the timeline stays tidy with no redundant duplicate instrument lanes.
   - **Replace Untouched Blank-Project Tracks on Import (Our Call):** When importing a song into an untouched default project (where existing tracks contain zero notes and zero audio clips), replace those empty placeholder tracks instead of leaving empty lanes cluttering the top of the timeline.
   - **Complete FX Preset Coverage (`fxCatalog.ts` + `map_gm_program`):**
     - Add two new clean beginner FX presets in `src/lib/fxCatalog.ts`:
       - `"warm-piano-hall"` (gentle Reverb + subtle warm 3-Band EQ) — assigned to Piano (`0..=7`, `16..=23`) so Piano is never bone-dry.
       - `"lush-synth-space"` (subtle Chorus + Reverb + gentle Filter warmth) — assigned to Synth Leads & Pads (`80..=103`).
   - **Automatic Mix Balance & Stereo Staging (`ParsedMidiTrack`):**
     - Include recommended `defaultVolume: u8` and `defaultPan: i8` (`-100..=100`) on `ParsedMidiTrack` so imported tracks land pre-balanced instead of everything stacked mono at volume 80:
       - Drums: vol `84`, pan `0`
       - Bass: vol `80`, pan `0`
       - Lead/Guitar/Pluck: vol `78`, pan `-14` / `+14` (alternating if multiple)
       - Piano: vol `76`, pan `-10`
       - Strings/Choir: vol `74`, pan `+12` (with stereo widener / hall reverb)
       - Brass: vol `72`, pan `-12`
       - Synth/Other: vol `68`, pan `+16`

### 5.3 Expressive Real-Time Sequencer, Synth Engine & Offline Export Parity
- **Expanded Bus Headroom (`MAX_FX_BUSES = 32` — Our Call):**
  - Expand `MAX_FX_BUSES` from `16` to `32` across Rust (`fx.rs`, `mixer.rs`, `soundfont.rs`, `sequencer.rs`, `mod.rs`, `export.rs`) and `pickNextChannel` in `useDawStore.ts`.
  - Why: Dense orchestral `Full MIDI` or `Stems + Full MIDI` imports (e.g., 6 stems + 12+ MIDI tracks) would otherwise wrap overflow tracks back onto bus `0`, causing colliding `CC 11` swells, `CC 64` sustain pedals, `PitchBend`, volume/pan, and FX chains. Because all 32 `SoundFontBank` buses share a single `Arc<SoundFont>` ROM and `channel_used[bus]` skips idle buses, unused buses cost zero CPU and negligible memory.
- **Data Model (`sequencer.rs`, `daw.ts`, `project.rs`, `export.rs`):**
  - New `ScheduledControlEvent`:
    ```rust
    pub struct ScheduledControlEvent {
        pub channel: u8, // bus index 0..MAX_FX_BUSES
        pub beat: f64,
        pub kind: ControlEventKind, // Cc { controller: u8, value: u8 } | PitchBend { value: u16 }
    }
    ```
  - Frontend `Track` gains `controlEvents?: TrackControlEvent[]` (optional for 100% backwards compatibility with existing `project.json` files).
  - `sequencer_sync_notes` (or a new companion/extended payload accepting optional `controls`) sorts `controls` off the RT thread and swaps them into `TimelineSequencer` via a lock-free `rtrb` channel (dropping old `Vec`s on `harp-audio-host` via `AudioGarbage::Controls`).
- **Lock-Free Playback & State Chasing (`sequencer.rs` & `soundfont.rs`):**
  - `TimelineSequencer::process_window` advances both `notes` and `controls` using `O(log N)` `partition_point` lookups.
  - `SynthBackend` gains:
    - `control_change(channel, cc, value)` → dispatches `synth.process_midi_message(midi_ch, 0xB0, cc, value)` on `SoundFontBank`, and applies basic `CC 11` gain + `CC 64` sustain hold on `FallbackSynth`.
    - `pitch_bend(channel, value14)` → dispatches `synth.process_midi_message(midi_ch, 0xE0, lsb, msb)` on `SoundFontBank`.
    - `reset_controllers_all()` → sends `CC 64 = 0`, `CC 11 = 127`, `CC 1 = 0`, `PitchBend = 8192` across all `MAX_FX_BUSES` buses.
    - **Clean SF2 Spatial Send Control (No Double-Reverb / Bass Mud — Our Call):** Because `rustysynth 1.3` enables internal Freeverb at `CC 91 = 40` by default on every channel, `SoundFontBank` will **never** force `CC 93` chorus, will always zero `CC 91 = 0` & `CC 93 = 0` on **Bass** (`programs 32..=39, 43`) and **Drums** (`is_drum`) so low end stays razor-tight, and will zero `CC 91 = 0` on any melodic bus whose active `TrackFxChain` already has Reverb enabled (so the visible, bypassable FX Rack is the single reverb source with zero double-wash, while raw tracks without FX Rack Reverb keep a light `CC 91 = 24` room body so existing projects/templates don't regress dry).
  - **Seek / Loop / Stop Safety:**
    - `stop_all()` always calls `reset_controllers_all()`.
    - When playback seeks or loops to beat `T`, `sequencer.chase_controls_to(T, &mut backend)` resets controllers and replays the latest value of each `(channel, controller/pitch_bend)` occurring at or before `T` so seeking anywhere in the song immediately matches the exact expression and sustain state.
- **Offline MP3 Export Parity (`export.rs`):**
  - Add `#[serde(default)] pub control_events: Vec<ScheduledControlEvent>` to `MixdownTrack`, sort & load them into the offline `TimelineSequencer`, and apply the identical per-bus `CC 91` FX-awareness rule, ensuring exported MP3s reproduce every swell, sustain pedal, reverb level, and pitch bend identically to live playback.

### 5.4 Studio Sound Packs in Plugins Tab (`soundpacks.rs`, `PluginsDock.tsx`, `SongImporterModal.tsx`)
- **Expanded Catalog (`SOUND_PACK_CATALOG` in `src-tauri/src/soundpacks.rs`):**
  1. **MuseScore General** (`id: "musescore-general"`, `MuseScore_General.sf2`, ~215 MB, MIT License, author: S. Christian Collins / MuseScore) — marked with a `"Studio Orchestral • Recommended"` badge. Primary URL: `https://ftp.osuosl.org/pub/musescore/soundfont/MuseScore_General/MuseScore_General.sf2` (with fallback mirror support).
  2. **FluidR3 GM** (`id: "fluidr3-gm"`, `FluidR3_GM.sf2`, ~148 MB, MIT License, author: Frank Wen) — warm classic piano, strings, synth, and studio band kit.
  3. **GeneralUser GS** (`id: "generaluser-gs"`, `GeneralUser-GS.sf2`, ~32.8 MB, Free v2.0) — lightweight starter pack (already present).
- **Resilient Mirror Downloads:**
  - Extend `SoundPackDef` to support `download_urls: &'static [&'static str]` (primary + mirror fallbacks) and longer read timeouts (`60 s`) for 200 MB+ files, while keeping streaming progress, cancellation, `.part` cleanup, and RIFF/sfbk validation.
- **Custom Local `.sf2` Import:**
  - Add a new Tauri command `soundpack_import_local(file_path: String)` + **"Import .sf2 File"** button in `PluginsDock` (using `tauri-plugin-dialog`) that validates the RIFF/sfbk header, copies the `.sf2` into `AppData/soundfonts/`, registers it in the user pack list, and hot-swaps it live.
- **Helpful In-Context Tip:**
  - In `SongImporterModal`, when Full MIDI or Stems+MIDI is selected and neither `MuseScore General` nor `FluidR3 GM` is active, show a compact, non-blocking tip: *"For richer orchestral & band realism, install MuseScore General in the Plugins tab."* with a button that closes the modal and switches the bottom dock to Plugins.

---

## 6. Decisions Made vs. Left to the Builder

### Decided by User
- Focus exclusively on **Import Song → Full MIDI** quality and playback first (defer live keyboard recording fixes).
- Selected **Option 2**: Audio-Guided Expression Engine + Studio Sound Packs (MIT-licensed SF2s in Plugins).

### Proposed Defaults (Our Calls — Check While Reading)
- **32-Bus Engine Headroom + Clean Track Replacement:** Expand `MAX_FX_BUSES` from `16` to `32` so dense multi-track / `Stems + Full MIDI` imports never collide on expression, sustain, volume, or FX; replace untouched empty blank-project tracks on import; and merge remapped duplicate GM programs into a single clean lane.
- **Direct `.mid` Imports Untouched & Raw AI Escape Hatch:** Direct `.mid` file imports preserve authored timings, drum rolls, velocities, and native CCs untouched. On AI Song Import, `"Auto-enhance dynamics, sustain & studio mix"` is ON by default; unchecking it cleanly bypasses all AI expressive/cleanup passes for raw transcription output.
- **Single-Source Reverb (No Bass Mud or Double-Wash):** Explicitly zero `rustysynth`'s built-in reverb/chorus on Bass, Drums, and any melodic bus that already has Reverb active in the FX Rack, so the visible FX Rack controls space cleanly without muddying low end or stacking double reverb.
- **Catalog order in Plugins:** Show **MuseScore General** (Recommended) first, followed by **FluidR3 GM**, then **GeneralUser GS**, plus a compact **"Import Local .sf2"** button in the header.
- **Note editing interaction:** If a user manually edits/deletes notes on a track, existing track `controlEvents` stay intact (never blocking edits), and clearing all notes on a track also clears its `controlEvents`.

### Left to the Builder
- Exact biquad filter coefficients and smoothing window constants for the 3-band RMS extractor (tuned and verified against `uploaded_media_1797509401588.mp3`).
- Exact IPC payload shape for syncing control events (either extending `sequencer_sync_notes` with a defaulted `controls` parameter or adding a paired `sequencer_sync_controls` command).
- Exact fallback mirror URLs for `FluidR3_GM.sf2` and `MuseScore_General.sf2` (verified reachable via `HEAD` request before finalizing).
- Unit test coverage across all new Rust modules and TypeScript store hydration/serialization.
