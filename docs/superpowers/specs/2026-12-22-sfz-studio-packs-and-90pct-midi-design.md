# Project Harp — Pure-Rust SFZ Studio Packs & 90% Musicality Pure-MIDI Upgrade

**Date:** 2026-12-22  
**Status:** Ready for User Approval (Builder Check Completed)  
**Scope:** Full Project

---

## 1. Intent & Why

Project Harp is a beginner-friendly desktop DAW (with a future Android/iOS v1.0 mobile roadmap) built around a clear design philosophy: **`Full MIDI (AI Studio)` must produce 100% pure editable MIDI tracks** (zero hidden audio stems) so beginners can visually inspect, solo, and learn how real music is arranged and layered.

Our current v4 pipeline produces 9 clean editable MIDI tracks rendered through `MuseScore_General.sf2` + `Studio808Synth`, reaching ~60–65% comparability to our reference test track (`uploaded_media_1797509401588.mp3`). Direct A/B listening exposed two clear ceilings blocking ~90%+ comparability:

1. **Instrument Realism Ceiling (Single GM `.sf2` + Oscillator Drums):**
   - `MuseScore_General.sf2`'s `Strings (#48)` has a slow legato swell that turns fast 16th-note drop ostinatos into a blurry wash, while GM `Solo Violin (#40)` and `Brass (#61)` sound thin and synthetic.
   - `Studio808Synth` drums lack real studio snare crack, room air, and sparkling hi-hat texture.
   - `.sf2` lacks native round-robin playback, making rapid repeated plucks, spiccato bows, and trap hi-hat rolls sound mechanical.
2. **Transcription, Articulation & Mix Gaps:**
   - Stray drum hits still fire in the quiet ambient intro (`0:00–0:15`).
   - Fast rhythmic drop strings and soaring sustained melodies aren't cleanly separated into distinct articulations (`Spiccato` vs. `Sustain`).
   - The `nylon-oud-pluck` FX preset cuts highs and washes the guitar in dark reverb/chorus, while the 65 ms dedup merges fast flamenco ornaments (especially `1:21–1:35`).
   - 808 Sub Bass dominates ~72% of total energy (vs. 61% original), leaving a 4× midrange deficit (`200–800 Hz`) in the orchestral drop.

**Goal Statement:** Add a pure-Rust **SFZ multi-sample engine** with 1-click downloadable open-source **Studio Packs** (lean curated defaults + optional full uncompressed WAV downloads + custom storage folder), and pair it with targeted transcription, articulation, and mix upgrades so `Full MIDI (AI Studio)` stays 100% pure editable MIDI while sounding **≥ 90% comparable** to our reference test track.

---

## 2. Goals, Non-Goals & Anti-Goals

### Goals
- **Pure-Rust SFZ Playback Engine:** Per-bus SFZ v1/v2 multi-sample playback inside `SynthBackend` (`HARP_SFZ_BANK = 130`), supporting WAV, OGG Vorbis, and FLAC samples, multi-velocity layers, round-robins, choke/exclusive groups, loop points, ADSR envelopes, sustain pedal (`CC 64`), expression (`CC 11`), modulation (`CC 1`), and pitch bend — running identically in real-time `cpal` playback and deterministic offline WAV/MP3 export.
- **Curated 1-Click Open-Source Studio Packs (Lean Default + Full WAV Option):**
  - Downloadable directly inside the **Plugins** tab with live progress, GB/MB heartbeat, per-file log, cancel, integrity validation, and uninstall.
  - Default to **Lean Curated** packs (~35–140 MB each, using OGG/FLAC or cherry-picked articulations) to protect tight `C:` drives, with an explicit per-pack option to install or upgrade to the **Full Uncompressed WAV** library.
  - Configurable **Pack Storage Folder** (defaulting to `<app_data_dir>/sfz_packs/`, changeable to another drive like `D:\HarpPacks`).
  - **Import Local `.sfz` Pack** (folder or `.zip`) so users can load any third-party SFZ library (from `github.com/sfzinstruments`, FreePats, Virtual Playing Orchestra, etc.).
- **Seamless UI & Project Compatibility:**
  - Installed SFZ voices appear at the top of their matching category in the category-locked **Instrument Picker** with a `Studio` badge.
  - Saved `project.json` files store `sfzInstrumentId` alongside GM fallback `(bank, program, isDrum)` so missing packs degrade gracefully to `.sf2` with a non-blocking prompt to install.
- **90% Test-Track Musicality & Mix Parity:**
  - Automatic SFZ voice assignment in `Full MIDI (AI Studio)` when Studio Packs are installed (graceful `.sf2` fallback when not).
  - Zero phantom drum hits in the ambient intro (`0:00–0:15`) and outro tail.
  - Rhythmic drop strings mapped to real **SFZ Spiccato Strings** layered with wide **SFZ Sustain Strings** and clean downbeat **SFZ Orchestral Brass** (removing GM Solo Violin/Brass glitches).
  - Bright, crisp **Nylon/Oud Guitar** tone and preserved fast-pluck ornaments.
  - Crisp real-sampled **Studio Trap/808 Drums** with hi-hat roll velocity dynamics and open/closed hi-hat choke.
  - Balanced sub/midrange spectral profile plus subtle optional **Kick Sidechain Duck ("Pump with Kick")** on Pads & Sustain Strings so the drop breathes cleanly.

### Non-Goals
- Hosting external desktop plugin formats (CLAP, VST3, AU) — deferred to a possible future desktop-only pro add-on.
- Implementing obscure SFZ v2 ARIA scripting/GUI extensions or disk-streaming for 10+ GB commercial Kontakt-scale libraries.
- Bundling or auto-downloading proprietary/closed-license sound libraries (e.g., Spitfire LABS, BBC SO Discover).
- Using hidden audio stems in `Full MIDI (AI Studio)` playback.

### Anti-Goals
- **Real-time safety violations:** Zero mutex locks, disk I/O, or heap allocations/deallocations inside the `cpal` audio callback.
- **Silent failure or false-positive readiness:** Never show a green "Ready" / "Installed" badge for missing, partial, or corrupt packs (per `AGENTS.md`).
- **Startup RAM bloat:** Do not preload every installed SFZ pack on app boot; lazy-load only instruments referenced by active tracks and release unused buffers off the audio thread.
- **Breaking backward compatibility:** Old `project.json` files and existing `.sf2` workflows must keep working without migration pain.

---

## 3. Constraints

- **Stack:** Tauri v2, Rust 2021, React 19, TypeScript, Vite 6, Tailwind CSS v4.
- **Cross-Platform / Mobile Readiness:** Pure Rust audio dependencies only (no C/C++ FFI libraries like `sfizz` or native C `libvorbis`) so Windows MSVC builds and future Android/iOS v1.0 mobile builds stay clean.
- **Sidecar & UI Rules (`AGENTS.md`):** Keep `bundle.externalBin` desktop-only; bare sidecar names in Rust; explicit negative/warning badges when tools or packs are missing.
- **Quality Gates:** `cargo clippy --all-targets -- -D warnings`, `cargo test`, and `pnpm build` must all pass with zero warnings/errors.

---

## 4. Approaches Considered

| Approach | Summary | Trade-offs | Decision |
|---|---|---|---|
| **1. Pure-Rust SFZ Multi-Sample Engine + Curated Open-Source Packs** | Add a native pure-Rust SFZ sampler per bus inside `SynthBackend` (`bank = 130`), download curated CC0/CC-BY SFZ packs (Lean default + Full WAV option) + custom `.sfz` import, and pair with transcription/mix upgrades. | **Pros:** Seamless 1-click in-app UX; multi-velocity + native round-robins; pure Rust works identically in live playback, offline MP3 export, and mobile v1.0; modular storage-friendly downloads. **Cons:** Covers sampled instruments & drums (no third-party GUI synth plugins like Surge XT yet); requires careful implementation of the core SFZ opcode subset. | **Chosen (User Pick)** |
| **2. CLAP Audio Plugin Host (`clack-host`)** | Host external `.clap` binaries (Sfizz, Surge XT, Odin 2, Decent Sampler). | **Pros:** Pro desktop plugin ecosystem & full synth GUIs. **Cons:** Desktop-only (breaks mobile v1.0); native window embedding complexity inside Tauri; OS-specific installers & crash isolation overhead; harder 1-click beginner auto-mapping. | Rejected for now (possible future desktop add-on) |
| **3. Per-Track Multi-SF2 Packs (`rustysynth`)** | Allow loading multiple specialized `.sf2` files simultaneously (one per track). | **Pros:** Minimal code change. **Cons:** `.sf2` has no native round-robin support (machine-gun effect on spiccato strings, guitar, hats), and modern top-tier CC0 libraries (VSCO 2 CE, Meta Open Sound, Salamander, Virtuosity Drums) publish natively in SFZ. | Rejected |

---

## 5. Architecture & Detailed Design

### 5.1 Pure-Rust SFZ Multi-Sample Engine (`src-tauri/src/audio/sfz/`)

*(Our architectural call — fits directly into existing `SynthBackend` per-bus isolation without changing `AudioCommand` or `ScheduledNote` copy semantics.)*

1. **Bus Routing & Graceful Fallback (`soundfont.rs`):**
   - Define `pub const HARP_SFZ_BANK: u16 = 130;`.
   - Extend `SynthBackend` with per-bus `sfz_buses: [Option<Arc<SfzInstrument>>; MAX_FX_BUSES]` and a pre-allocated fixed-size voice pool (`SfzEngine` with e.g. 96–128 total active voices, voice stealing oldest-releasing first).
   - When `note_on(channel, note, velocity, bank, program, is_drum)` arrives:
     - If `bank == HARP_SFZ_BANK` and `sfz_buses[bus]` is `Some(inst)`, trigger matching SFZ regions on `SfzEngine` and set `bus_is_sfz[bus] = true`.
     - If `bank == HARP_SFZ_BANK` and `sfz_buses[bus]` is `None` (pack missing/uninstalled), automatically route to `SoundFontBank` / `FallbackSynth` using `(if is_drum { 128 } else { 0 }, program, is_drum)` so playback is never silent.
   - **Lock-Free Instrument Swapping:** Loading/decoding an SFZ instrument happens on a background thread. The decoded `Arc<SfzInstrument>` is sent to the audio callback via a dedicated `rtrb` command ring buffer (`SetBusSfz { bus, instrument: Option<Arc<SfzInstrument>> }`). Any replaced `Arc<SfzInstrument>` is pushed into a return `rtrb` disposal queue drained on a background/control thread so the `cpal` callback **never drops an `Arc` or frees memory**.
   - **Offline Export Parity (`export.rs`):** `MixdownTrack` gains `#[serde(default)] pub sfz_instrument_id: Option<String>`. Before rendering, `render_mixdown_to_wav_with_cache` resolves each unique `sfz_instrument_id` through the shared `SfzRegistry` cache and binds the exact same `Arc<SfzInstrument>` to each bus.

2. **Supported SFZ Opcode Subset (Practical SFZ v1 + Core SFZ v2 Compatibility):**
   *(Our call: include `#define`, `set_cc`/`set_hdcc`, `locc`/`hicc`, core `*_oncc`/`*_curvecc`, and keyswitches so upstream `github.com/sfzinstruments` packs like Salamander Grand Piano and Virtuosity Drums work unmodified; unsupported esoteric ARIA GUI/scripting opcodes are logged and safely ignored.)*
   - **Headers & Preprocessing:** `<control>` (`default_path`), `<global>`, `<master>`, `<group>`, `<region>`, `<curve>`, `#include`, `#define $VAR value` macro expansion (including inside sample paths like `sample=A0v1.$EXT`), `//` comments.
   - **Key, Velocity & Keyswitch Mapping:** `key`, `lokey`, `hikey`, `pitch_keycenter`, `lovel`, `hivel`, `amp_veltrack`, `tune`, `transpose`, `sw_lokey`, `sw_hikey`, `sw_last`, `sw_default`.
   - **Round-Robin & Randomization:** `seq_length`, `seq_position`, `lorand`, `hirand` (tracked per bus + region group, deterministic seed in offline export!).
   - **Trigger & Choke Groups:** `trigger` (`attack`, `release`), `group`, `off_by`, `off_mode` (`fast` / `normal` — essential for open/closed hi-hat choke!).
   - **Sample Playback & Looping:** `sample`, `offset`, `end`, `loop_mode` (`no_loop`, `one_shot`, `loop_continuous`, `loop_sustain`), `loop_start`, `loop_end`.
   - **Amplitude, Pan & Envelope:** `volume` (dB), `amplitude`, `pan` (-100..100), `ampeg_attack`, `ampeg_hold`, `ampeg_decay`, `ampeg_sustain`, `ampeg_release`, `note_polyphony`.
   - **MIDI Controllers & Conditional Modulation:** Per-bus 128-entry CC state initialized via `set_ccN` / `set_hdccN`; region gating via `loccN` / `hiccN`; real-time modulation via `amplitude_onccN` / `amplitude_curveccN`, `volume_onccN`, `pan_onccN`, `ampeg_release_onccN`, `cutoff_onccN`; standard `CC 64` (sustain pedal), `CC 11` (expression), `CC 7` (volume), `CC 1` (mod wheel), and Pitch Bend (`bend_up`/`bend_down`, default ±200 cents).
   - **Sample Decoding:** Pure-Rust decoding of `.wav`, `.ogg` (Vorbis), and `.flac` via `symphonia` (plus existing `hound` fast path for uncompressed PCM WAV), stored as pre-decoded stereo/mono `Arc<[f32]>` at source sample rate and pitched via linear/Hermite interpolation during playback.
   - **Shared RAM Cache (`SfzRegistry`):** Keyed by canonical instrument ID; multiple tracks using the same SFZ instrument share one `Arc<SfzInstrument>` in memory. Cache tracks active bus bindings and can evict unreferenced instruments when switching projects or clearing memory.

---

### 5.2 Curated Open-Source Studio Packs & Storage Management

*(User decided: Lean Curated packs as default + explicit option for Full Studio / Lossless libraries, fetched directly from third-party upstream open-source repositories with zero self-hosted infrastructure for now. Our call: abstract pack sources behind `ZipArchive` / `RawFileManifest` / `GeneratedSfz` so migrating to self-hosted curated ZIPs later is a catalog-only swap; no on-device FFmpeg transcoding so downloads stay 100% mobile-safe.)*

1. **Pack Storage Folder:**
   - Default root: `<app_data_dir>/sfz_packs/`.
   - Configurable in **Settings** and via a compact **"Storage Folder: … [Change]"** bar in the **Plugins** tab so users with low `C:` space can select e.g. `D:\ProjectHarp\Packs`.
   - Persisted in app config (`<app_config_dir>/pack_settings.json`). Changing the folder rescans installed packs at the new location (with an option to move managed packs or leave them, while external in-place folder references remain untouched).

2. **Curated Open-Source Pack Catalog (Direct Third-Party Upstream):**
   Each catalog pack supports `quality: "lean" | "full"` (Lean selected by default, with a clear toggle/button to install or upgrade to the Full library). Downloader handles both single-stream GitHub Release ZIPs and bounded concurrent multi-file raw GitHub manifests (with retry/backoff):

   | Pack ID | Display Name | Upstream Source & License | Lean Curated (Default) | Full Library (Optional) |
   |---|---|---|---|---|
   | `vsco2-orchestra` | **Studio Orchestra** | `sgossner/VSCO-2-CE` (`sfz` branch) — **CC0 1.0** | ~100–140 MB: Bounded concurrent manifest fetch of cherry-picked `.sfz` + `.wav` files only (*Violin Section Spiccato & Sustain*, *Cello Section Spiccato & Sustain*, *French Horn / Brass Section Sustain & Staccato*, *Harp*, *Celesta / Glockenspiel*, *Timpani*) + clean Harp-generated layered *Full Strings Spiccato* & *Full Strings Sustain* `.sfz` patches. | ~2.3 GB: Full VSCO 2 CE `sfz` branch archive ZIP (all solo & section strings, brass, woodwinds, orchestral percussion, uncompressed WAV). |
   | `meta-guitars-piano` | **Acoustic Guitars & Piano** | `facebookincubator/Meta-open-sound` Releases — **CC0 1.0** | ~50–80 MB: Official GitHub Release **OGG ZIPs** for *Meta Nylon Guitar* (picked + fingerstyle), *Meta Steel Guitar*, and *Meta Upright Piano* + `.sfz` maps. | ~1.0–1.5 GB: Official GitHub Release **24-bit/48 kHz WAV ZIPs** for all three instruments. |
   | `salamander-grand` | **Salamander Grand Piano** | `sfzinstruments/SalamanderGrandPiano` (`master`) — **CC-BY 3.0** | ~90–110 MB: Curated 4-velocity-layer **FLAC** subset (`v3/v7/v11/v15`) fetched via manifest + clean Harp-generated `.sfz` mapping. | ~400–480 MB: Full 16-velocity-layer lossless **FLAC** Yamaha C5 Grand Piano (`master` archive + upstream `Salamander Grand Piano V3.sfz`). |
   | `studio-drums` | **Studio Trap & Acoustic Drums** | `averagenative/0x808` (CC0 trap/808 samples) + `sfzinstruments/virtuosity_drums` (CC0 acoustic kit) — **CC0 1.0** | ~40–85 MB: Fetches CC0 Trap/808 samples from `0x808` + generates Harp's tuned GM *Studio Trap/808 Kit* `.sfz` at install time (punchy layered kicks, snappy snare/clap, round-robin hi-hat variations with open/closed choke group, crash/perc) + Lean velocity subset of *Virtuosity Acoustic Drums*. | ~350–500 MB: Full Trap/808 Kit + complete uncompressed multi-velocity *Virtuosity Drums* WAV/FLAC library. |

3. **Custom `.sfz` Pack Import:**
   *(Our call: reference local desktop folders in-place to avoid duplicating multi-GB libraries on disk; extract `.zip` archives into Pack Storage.)*
   - **Local Folder Import (Desktop):** Stores an in-place path reference in `<pack_storage>/custom_packs.json` (zero disk duplication, instant import). Removing a folder-referenced pack strictly **unlinks** it from Harp and **never deletes** files on disk. If the referenced folder is later moved/deleted, Harp displays an explicit `Folder Missing — Re-link or Remove` warning badge and plays via `.sf2` fallback.
   - **Local `.zip` Import (Desktop & Mobile):** Atomically extracts into `<pack_storage>/custom/<slug>/` so it is self-contained and cleanly deleted on uninstall.
   - Both import paths scan `.sfz` files, verify referenced sample files exist (rejecting broken/empty packs with a clear error message), and register instruments under `custom-sfz:<slug>/<patch>` with auto-inferred category (editable if misclassified).

4. **Download Robustness & UI Feedback:**
   - Reuses the proven streaming downloader architecture (`reqwest` + `tokio` + atomic staging dir + cancellation + live MB/GB progress heartbeat + per-file log output).
   - Verifies manifest completeness & sample readability before marking a pack installed. Corrupt/incomplete packs display an explicit warning badge (`Corrupt — Reinstall`) rather than a green checkmark.

---

### 5.3 UI, Instrument Picker & Project Persistence

1. **Plugins Dock (`Plugins` tab):**
   - Organized into three clear sections:
     1. **Studio Instrument Packs (SFZ)** — Recommended for studio realism; each card shows pack contents, license badge (`CC0` / `CC-BY`), a **`Lean (~XX MB)` / `Full (~X.X GB)`** selector, Install / Cancel / Upgrade to Full / Uninstall actions, and installed disk size.
     2. **Storage Location Bar** — Shows current pack folder + free space on that drive + **"Change Folder…"** and **"Import `.sfz`"** buttons.
     3. **General MIDI SoundFonts (`.sf2`)** & **AI MIDI Engine** — Existing cards preserved cleanly below.
2. **Category-Locked Instrument Picker:**
   - Keeps the existing category lock (selecting an instrument on a Drums track only shows Drum kits; Strings only shows Strings, etc.).
   - Installed SFZ instruments appear at the **top** of their matching category with a crisp `Studio` badge (e.g., `Spiccato Strings [Studio]`, `Sustain Strings [Studio]`, `Meta Nylon Guitar [Studio]`, `Studio Trap/808 Kit [Studio]`), followed by built-in Studio Synth voices and active `.sf2` presets.
3. **Project Schema (`project.rs` & `useDawStore.ts`):**
   - Add `#[serde(default)] pub sfz_instrument_id: Option<String>` to `ProjectTrack` (and `sfzInstrumentId?: string` to frontend `Track`).
   - Existing `instrumentId`, `bank`, `program`, `isDrum` remain populated as the automatic `.sf2` fallback.
   - Opening a project referencing an uninstalled SFZ pack shows a concise top toast/banner naming the missing pack with a 1-click **"Install Pack"** shortcut while playing cleanly via the `.sf2` fallback.

---

### 5.4 90% Test-Track Musicality, Transcription & Mix Upgrades

These upgrades run inside the pure-MIDI `Full MIDI (AI Studio)` pipeline (`stems.rs`, `stem_midi.rs`, `midi_import.rs`), `fxCatalog.ts`, and `audio/mixer.rs` / `audio/export.rs`:

1. **Smart SFZ Auto-Routing in `Full MIDI (AI Studio)`:**
   - Pass the set of currently installed SFZ instrument IDs into `AiMidiPipelineOptions`.
   - Map each role to its best installed Studio SFZ voice (with `.sf2` fallback):
     - Trap/Electronic Drums → `studio-drums:trap-808` (fallback: `Studio808Synth` bank 129 / prog 25)
     - Acoustic Drums → `studio-drums:virtuosity-acoustic` (fallback: SF2 Standard Kit)
     - Rhythmic / Staccato Drop Strings → `vsco2-orchestra:strings-spiccato` (fallback: SF2 Strings `#48`)
     - Sustained / Soaring / Pad Strings → `vsco2-orchestra:strings-sustain` (fallback: SF2 Strings `#48`)
     - Orchestral Brass Hits & Swells → `vsco2-orchestra:brass-section` (fallback: SF2 Brass `#61`)
     - Nylon / Plucked Acoustic Guitar → `meta-guitars-piano:nylon-guitar` (fallback: SF2 Nylon `#24`)
     - Steel Acoustic Guitar → `meta-guitars-piano:steel-guitar` (fallback: SF2 Steel `#25`)
     - Concert / Upright Piano → `salamander-grand:piano` or `meta-guitars-piano:piano` (fallback: SF2 Grand `#0`)
     - High Bells / Chimes → `vsco2-orchestra:celesta` (fallback: SF2 Celesta `#8`)
     - 808 Sub Bass → keep `Studio808Synth` (`bank = 129, program = 38`) for smooth pitch-bend sub-glides.

2. **Zero Intro/Outro Phantom Drums (`stem_midi.rs` & `midi_import.rs`):**
   - Compute a rolling beat-activity envelope over the `drums.wav` stem (requiring sustained rhythmic density + mid/high transient activity—not just low ambient booms—to detect the true `beat_start_sec` and `beat_end_sec`).
   - Suppress all drum hits prior to `beat_start_sec` (except a single intentional downbeat impact right at the drop transition if energy spikes sharply) and after `beat_end_sec`, eliminating the stray `0:00–0:01` and `0:08–0:10` hits while keeping `0:15`–`2:39` groove intact.

3. **Drop Orchestration Split (`Spiccato` vs. `Sustain`) & Glitch Removal (`midi_import.rs`):**
   - Replace the current GM `Solo Violin (#40)` lead split (which sounded thin and squeaky) with a cleaner articulation-based split on dense string tracks:
     - **Spiccato Strings track:** Fast rhythmic / staccato notes (`duration_beats < 0.55` or dense 16th-note runs) driving the drop ostinato with crisp bow attack, positioned wide/centered in the midrange (`200 Hz–3 kHz`) to close the 4× LowMid deficit.
     - **Sustain Strings Ensemble track:** Sustained notes (`duration_beats >= 0.55`), soaring high-register octave melodies, and dark intro/outro pad swells, with smooth `CC 11` expression contouring and lush FDN hall reverb.
   - Tighten **Orchestral Brass** filtering: keep only genuine loud, medium/long (`>= 0.30 beats`) low-to-mid register (`MIDI 40..72`, `velocity >= 78`) downbeat swells/hits; drop isolated short high-register glitches (`> MIDI 74`) that caused the `1:04` and `2:38` squeaks.

4. **Crisp Flamenco / Oud Guitar Tone & Ornament Retention (`fxCatalog.ts`, `midi_import.rs`):**
   - Retune `"nylon-oud-pluck"` FX preset: crisp pick presence (`eq3: low 44, mid 54, high 60`), light tight room ambience (`reverb: mix 20, size 40, tone 62`), zero chorus wash, and subtle stereo width (`pingPongDelay: mix 8`).
   - Lower plucked-guitar same-pitch deduplication from `65 ms` to `42 ms` and preserve fast alternating 16th/32nd ornament plucks (especially in the `1:21–1:35` solo guitar break) while still stripping `< 30 ms` sub-threshold (`vel < 48`) bleed artifacts.

5. **Trap Hi-Hat Roll Dynamics & Balanced Sub / Sidechain Glue (`stem_midi.rs`, `audio/mixer.rs`, `audio/export.rs`):**
   - Preserve rapid 16th/32nd hi-hat rolls (35 ms minimum spacing for hats instead of 65 ms) with natural velocity accents (stronger downbeats, lighter rapid-roll ghost hits) and real open/closed hi-hat choke via the SFZ drum kit.
   - Rebalance default AI mix: tame `808 Sub Bass` level (`72 → 60`, targeting ~58–62% sub-band energy matching the original instead of 72%), route soft isolated intro/outro sub notes into smooth sustained low cello/drone velocity contours, and boost Spiccato/Sustain Strings & Guitar presence cleanly.
   - Add an optional per-track **"Pump with Kick" (Sidechain Duck)** parameter (`sidechainDuck: 0..100`, default `0`, auto-set to `25–30` on Sustain Strings & Synth Pads in trap/orchestral AI imports): a lightweight zero-allocation envelope follower tapped from kick/drum-bus low-end energy (< 160 Hz) that gently ducks the bus gain by 2–4 dB on kick transients in both live playback and offline export.

---

## 6. Verification & Success Criteria

1. **Automated Checks:**
   - Rust unit tests covering: SFZ parser (`<global>`/`<group>`/`<region>`, `#include`, `default_path`), round-robin cycling, open/closed choke groups, WAV/OGG/FLAC sample decoding, lock-free `Arc<SfzInstrument>` swap & disposal, offline/live render parity, sidechain duck envelope stability (zero NaN/Inf), and `project.json` backward compatibility.
   - `cargo clippy --manifest-path src-tauri/Cargo.toml --offline --all-targets -- -D warnings` → 0 warnings.
   - `cargo test --manifest-path src-tauri/Cargo.toml --offline` → all tests pass.
   - `pnpm build` → 0 TypeScript/Vite errors.
2. **End-to-End Test-Track Verification (`uploaded_media_1797509401588.mp3`):**
   - Download the **Lean Curated SFZ Studio Packs** through the real pack installer, run `Full MIDI (AI Studio)` via `midi_studio_bench.rs` (updated to load SFZ packs + sidechain ducking), and render `rendered_pure_midi.wav`.
   - Quantitative gates:
     - `drum_hits_0_15s == 0` (clean ambient intro)
     - `Sub (30–80 Hz)` band share within `±6%` of original (`~61%`) and `LowMid (200–800 Hz)` raised from `2.8%` into `8–15%` range
     - Overall RMS within `±2.0 dB` of original (`-18.27 dBFS`), Peak `< -0.8 dBFS`, `NaNs == 0`
   - Qualitative gate: direct A/B listening of rendered intro (`0:00–0:20`), verse (`0:15–0:45`), solo guitar (`1:20–1:38`), and orchestral drops (`0:48–1:18`, `2:08–2:40`) against the original test track, iterating mix/articulation tuning until it reaches ~90% studio comparability.

---

## 7. What's Left to the Builder

- Exact Rust crate versions and feature selections (`symphonia` codecs for WAV/OGG/FLAC, `zip` crate for release archive extraction, etc.).
- Exact upstream GitHub release URLs, pinned commit SHAs / release tags, and curated file manifests for each of the 4 packs (verified live during implementation, with graceful error handling if an upstream URL changes).
- Exact SFZ voice-stealing heuristics, interpolation kernel (linear vs. 4-point Hermite), and memory eviction threshold.
- Exact UI Tailwind styling, pack card layout, and Settings storage-folder picker placement.
- Exact DSP threshold constants for intro beat-drop detection, spiccato/sustain split cutoffs, sidechain attack/release times, and per-track mix levels (tuned empirically during the benchmark verification loop).
