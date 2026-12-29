<div align="center">

# 🎵 Project Harp

**A beginner-friendly, zero-clutter desktop beat-making studio built with Tauri v2, 100% pure Rust audio, and React.**

[![Version](https://img.shields.io/badge/version-1.9.0-38BDF8?style=for-the-badge)](https://github.com/jairusjimenez/project-harp)
[![Tauri v2](https://img.shields.io/badge/Tauri-v2-FFC131?style=for-the-badge&logo=tauri&logoColor=121418)](https://v2.tauri.app/)
[![Rust](https://img.shields.io/badge/Rust-Audio%20DSP-F97316?style=for-the-badge&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![React 19](https://img.shields.io/badge/React-19%20%2B%20TypeScript-61DAFB?style=for-the-badge&logo=react&logoColor=121418)](https://react.dev/)
[![Platform](https://img.shields.io/badge/Platform-Windows%20(Mobile%20Ready)-A78BFA?style=for-the-badge)](#mobile-readiness)

*FL Studio-inspired multi-track workflow — without floating windows, confusing menus, or DAW jargon. Import any song in **Smart Hybrid Mode** (synced stems + auto-editable MIDI with one-click switching) or **100% Pure Editable Full MIDI Mode** so beginners can inspect every musical layer, chord strum, and velocity contour.*

<br />

![Project Harp Main Studio](docs/screenshots/studio-melodic.png)

</div>

---

## ✨ What is Project Harp?

**Project Harp** is a lightweight, low-latency Digital Audio Workstation (DAW) designed so anyone can start making beats in seconds using just a computer keyboard, mouse, or microphone.

Everything lives in a clean **3-zone dark hardware-console layout**:
1. **Top Transport Bar** — Play/Pause, Stop, Record, **4-Beat Count-In** toggle, **Audio Input Device** picker with live peak meter, Metronome, BPM with `×2` / `÷2` quick-adjust, detected Musical Key, Master Volume & live level meter, Templates, Song Importer, Save/Open Project, and MP3 Export.
2. **Center Multi-Track Timeline** — Color-coded tracks, **Song Section Markers**, 60 fps canvas grid with snap-to-grid & looping, **Volume & Filter Automation Curve Overlays**, **MIDI & Audio Clip Loop-Dragging**, one-key clip splitting (`S`), visual equal-power **Fade-In / Fade-Out Handles**, and per-track Arm Record, Live Monitor, Automation, Volume, Pan, Mute, Solo, and Instrument pickers.
3. **Bottom Context-Aware Dock** — Resizable dock that switches between a playable Melodic Keyboard, **16-Step Drum Sequencer**, 12-pad Drum Machine, **60fps Piano Roll MIDI Editor**, Mic Recording Strip, Modular FX Rack, Video/Audio Clip Extractor, FX Library, and SoundFont/SFZ Plugin Manager.

---

## 📸 Screenshots

| **12-Pad Drum Machine** | **Modular Rust DSP FX Rack** |
| :---: | :---: |
| ![Drum Pads](docs/screenshots/studio-drums.png) | ![Modular FX Rack](docs/screenshots/studio-fx.png) |
| *Playable via QWERTY keys or click/touch with instant visual feedback* | *Stack up to 8 live effects per track with one-click beginner presets* |

<div align="center">

### Quick Start Beat Templates
*Jump straight into making music with pre-tuned 4-bar loops (**Lo-Fi Chill**, **Hip-Hop Beat**, **Garage Rock**) or a blank studio.*

![Quick Start Templates](docs/screenshots/templates.png)

</div>

---

## 🚀 Key Features

- **Simple Automation Curves (Volume & Filter Cutoff)** — Sculpt fade-ins, ducking, and dramatic low-pass beat drops directly on any timeline track with full Undo/Redo and backward-compatible `project.json` persistence:
  - **Two Beginner-Friendly Targets:** Toggle each track header's **Automation** menu between `Off`, **Volume** (`0%–125%` gain with live dB tooltips), and **Filter Cutoff** (`120 Hz` muffled → `20 kHz` wide-open log-mapped LPF, bit-exact bypassed at `100%`).
  - **Direct Timeline Drawing & Starter Curves:** Click the overlay line to add points, drag points with grid snapping (`Alt` to free-drag, non-destructive sweeping past neighbors), right-click or double-click to delete, or apply 3 one-click starter presets (*Fade In (2 Bars)*, *Fade Out (2 Bars)*, *Filter Sweep Drop*).
  - **Lock-Free RT DSP & Export Parity:** Diff-synced lock-free automation lanes (`Arc<Vec<AutomationPoint>>` via `rtrb` with deferred heap drops) smoothly interpolate per-block in `cpal` playback with zero zipper noise and render identically during offline FFmpeg MP3 export.
- **Live Mic & Direct Guitar Recording (WASAPI)** — Capture vocals, acoustic instruments, or direct electric guitar from built-in mics, USB mics, and audio interfaces (`F32`/`I16`/`I32`/`F64`) straight onto any Audio track (including Audio-mode Smart Hybrid tracks):
  - **FX-Bus Live Input Monitoring:** Arm any audio track with the red **Mic** button and optionally enable **Live Monitor** (off by default with a headphones feedback reminder) to route your live input through that track's full Rust FX Rack (e.g., `GuitarAmp` + `Hall Reverb`) while playing.
  - **4-Beat Count-In & Growing Live Clip:** Toggle **4-Beat Count-In** in the Top Transport Bar for a metronome countdown with a clear `4... 3... 2... 1...` visual overlay (`Esc` to cancel), followed by a growing red live waveform clip streamed via a lock-free ring buffer to `<project_dir>/audio/rec_<timestamp>.wav`.
  - **Tight Grid Alignment & Unplug Recovery:** Automatically shifts finished takes by a configurable **Input Latency Offset** (`15 ms` default, `0–200 ms` in Settings), captures the post-reopen live transport beat, pushes clips to Undo/Redo, and recovers cleanly if a device is missing, denied, or unplugged mid-recording (removing corrupted partial `.wav` files with a clear toast).
- **Timeline Arrangement & Clip Editing Tools** — Turn any 4-bar loop into a full song structure right on the Center Timeline with full Undo/Redo and backward-compatible `project.json` persistence:
  - **Song Section Markers:** Slim top marker lane with `+ Marker` / double-click ruler placement, 6 color-coded presets (*Intro*, *Verse*, *Pre-Chorus*, *Chorus*, *Bridge*, *Outro*) + custom names/colors, one-click playhead jump, bar-snapped drag repositioning, and right-click rename/recolor/delete.
  - **Effortless MIDI & Audio Clip Loop-Dragging:** Drag any clip's upper-right loop handle to repeat seamlessly across the timeline with vertical iteration notch lines and zero duplicated raw audio on disk (split/cloned BPM-synced audio clips share a single path-keyed `.cache/*.wav` stretch render); use lower-left/right handles for non-destructive trimming and `Alt` during move drags to bypass grid snap.
  - **One-Key Split (`S`), Duplicate (`Ctrl+D`), & Cross-Track `Alt+Drag` Cloning:** Press `S` (or `Alt+S` for unsnapped free split, or click **Split**) to slice selected MIDI clips (cleanly trimming crossing notes) and Audio clips (non-destructive trim/phase offsets with zero clicks); press `Ctrl+D` to duplicate clips end-to-end, or `Alt+Drag` to clone clips across bars and compatible tracks with live ghost previews (`Escape` or releasing `Alt` cancels).
  - **Visual Equal-Power Fade-In & Fade-Out Handles:** Drag top-left / top-right fade handles inward on any MIDI or Audio clip to draw translucent equal-power quarter-sine curves applied in both real-time `cpal` playback (with live-monitoring passthrough in post-fade gaps and loop-wrap accuracy) and offline FFmpeg MP3 export.
- **16-Step / 32-Step Drum Sequencer (FL Studio Channel Rack)** — Default view for Drum tracks with a 3-way dock switcher (**Step Sequencer** | **Drum Pads** | **Piano Roll**) backed by a single-source-of-truth bidirectional sync with Timeline MIDI clips and Piano Roll (plus full Undo/Redo):
  - **Hands-On Beat Programming:** 10 core General MIDI drum rows (Kick, Snare, Clap, Closed/Open Hi-Hat, High/Mid/Low Toms, Crash, Ride) with live row audition, persisted per-row **Mute** & **Solo** (honored across live playback, MP3 mixdown, and `.mid` export), 4-step alternating beat blocks, click-and-drag step painting, right-click erasing, `Shift+Click` velocity cycling, a collapsible 16-column **Velocity Strip**, and a zero-re-render 60fps live playhead.
  - **Beginner Superpowers & Touch Ready:** Switch between `1 Bar` (16 steps) and `2 Bars` (32 steps with `Bar 1 | Bar 2` pagination & **Duplicate Bar 1 → Bar 2**), per-row **Quick Fill** helpers (*Fill each 2/4/8 steps* & *Clear Row*), **Swing (0%–60%)** groove slider, 4 one-click **Starter Patterns** (*Boom-Bap*, *Trap*, *Four-on-the-Floor*, *Rock Groove*), and mobile-friendly touch step targets.
- **60fps Piano Roll MIDI Editor (FL Studio Smart Tool Workflow)** — Double-click any MIDI lane or note (or click the **Piano Roll** dock tab / track header icon) to edit melodies, chords, and drum patterns on a virtualized HTML5 Canvas grid with a clickable live-preview piano/drum keyboard:
  - **Smart Tool (`1`), Select (`2`), & Slice (`3`):** Left-click to draw & drag-size notes, drag bodies to move with live pitch preview, drag left/right edges to resize (with real-time loop-playback sync), right-click/sweep to delete, marquee box-select, split notes cleanly with Scissors, and use multi-note shortcuts (`Ctrl+C`/`V`/`D`/`A`, `↑`/`↓`, `Shift+↑`/`↓`, `Delete`, Undo/Redo).
  - **Beginner Superpowers & Velocity Lane:** Snap Grid (`1/4`–`1/32`, `1/8T`/`1/16T` triplets, `Off`, `Alt` bypass), **Scale Highlight** & non-destructive **Fold to Scale**, **Ghost Notes** from other MIDI tracks, one-click **Quantize** (`50% Tight` vs `100% Exact`), and a collapsible **Velocity Lane** with real-time drag/sweep loudness editing.
  - **One-Click Chord Progression Palette:** Toggle the collapsible **Chords** drawer on any melodic track to browse 6 key-matched 4-bar starter progressions (*Pop Anthem*, *Lo-Fi Chill 7ths*, *Dark Trap / Hip-Hop*, *Sad / Emotional*, *Rock Power Chords*, *R&B / Neo-Soul*) auto-transposed to the project's Key & Scale with smooth C3–C5 voice-leading, live 4-chord preview through the track's current instrument, **Sustained / Pumping / Strummed** rhythm styles, and one-click insertion at the playhead (or Bar 1 if empty) with auto-selection and Undo/Redo.
- **Pure-Rust Multi-Sample SFZ Engine & 6 Studio Sound Packs** — Direct-upstream downloads (zero self-hosted mirrors) with **Lean** and **Full** quality tiers, 1-click delta updates, custom storage folder support, and local `.sfz`/ZIP import, alongside `.sf2` SoundFont (`rustysynth`) and built-in fallback / Modern 808 & Trap synths.
- **Smart Hybrid & Full MIDI Song Importer** — Drop in `.mp3`/`.wav` files or paste media URLs (`yt-dlp` + FFmpeg) and choose between:
  - **Smart Hybrid Mode (Recommended):** Separates Demucs stems aligned to BPM, Key, and Bar 1 (`stratum-dsp`), scores each stem's MIDI transcription in pure Rust against its own audio stem, automatically activates editable MIDI when confidence meets your threshold (default `>= 82%`, configurable `50%–99%` in Settings), and keeps complex stems (like vocals or dense orchestral layers) as synced audio stems — with a one-click **`MIDI • XX%` ↔ `Audio Stem`** toggle badge directly on every track header (including on-demand single-stem MIDI extraction) without losing edits or timeline alignment.
  - **Full MIDI Mode (100% Editable):** Stem-guided pure-MIDI conversion combining Demucs, YourMT3+, Basic Pitch (ONNX) guitar fusion, discrete electric & 808 sub-bass pitch tracking, sub-band reinforced drum transcription, transient-aware legato note merging, universal pitch-bend sanitization, distorted-guitar brass-bleed suppression, and reference-matched editable Auto-Mix FX chains.
- **Expressive Realism & 1-Click Track Humanization** — Velocity-responsive SFZ filter and dynamics modeling, expressive strings/brass vibrato, subtle anti-machine-gun timing/pitch variation, kick sidechain ducking, and a per-track **Humanize** button directly on each Timeline track header.
- **Playable QWERTY & Touch Instruments** — 12-pad drum machine and 1.5-octave melodic keyboard with **Strum**, **1-Key Chords**, **Octave Shift**, **Scale-Key Highlighting**, and fully customizable **Keybinds** (with smart conflict detection and JSON import/export).
- **Modular Per-Track FX Rack, Shared Concert Hall & Studio Master Bus (Pure Rust DSP)** — Stackable, reorderable per-track effects (**3-Band EQ**, lush **FDN/Dattorro Hall Reverb**, **Delay**, **Ping-Pong Delay (BPM-synced)**, **Compressor ("Punch")**, multi-stage tube **Guitar Amp + 4×12 Cabinet Simulator**, **Lo-Fi / Bitcrusher**, **Tape Wobble**, **Chorus**, **Phaser / Flanger**, **Pitch Shifter**, **Stereo Widener**) + beginner FX presets, plus a **Shared Concert Hall Reverb Bus** and real-time & offline **Studio Master Bus** (bus glue compressor, analog warmth, sub-mono/stereo width, transparent soft limiter).
- **Pitch-Preserving Time-Stretching & Lean Disk Storage** — BPM-synced audio clips stay locked to the grid when you change tempo (`timestretch`), backed by a 2-tier RAM + 16-bit `.cache/` disk cache (`blake3` + `hound` + `rayon`) with a **250 MiB LRU cap**, **Mono 16-bit FLAC** persistence for imported stems, and automatic orphan/temp cleanup on startup and project save.
- **Real-Time Audio Safety & Clean Subprocess Lifecycle** — Lock-free, allocation-free `cpal` audio and mic callbacks with `NaN`/denormal protection, bounded SFZ/ZIP decompression safeguards, hardened Tauri v2 CSP/capabilities, and timeout + process-tree teardown for FFmpeg, `yt-dlp`, and AI workers so cancelling or closing the app leaves zero zombie processes.
- **Video/Audio Clip Extractor & FX Library** — Extract audio from `.mp4`/`.mov`/`.mkv`/`.mp3`/`.wav` via FFmpeg, trim with interactive handles, preview, and drop straight onto the timeline.
- **Offline MP3 Export & Folder Projects** — Render full multi-track mixdowns (respecting mixer levels, panning, mute/solo, automation curves, time-stretch, FX chains, and Master Bus) to high-quality MP3, and save/load self-contained project folders (`project.json` + `audio/`).

---

## 🎻 Curated SFZ Sound Packs (Direct Upstream)

| Pack | ID | Instruments | Approx. Size (Lean / Full) | License |
| :--- | :--- | :--- | :--- | :--- |
| **Rock Band Essentials (Guitars & Bass)** | `rock-band` | Distorted & Clean Electric Guitars (FSBS), Fingered & Picked Electric Bass (YR) | ~53 MB / ~263 MB | CC0 1.0 |
| **Virtual Playing Orchestra 3** | `vpo3-orchestra` | Symphonic Strings (Sustain & Spiccato), Epic Brass, Mixed Choir, Celesta, Timpani & Percussion | ~205 MB / ~1.1 GB | Mixed Open (CC0 / CC-BY / Sampling+) |
| **VSCO 2 CE Orchestra** | `vsco2-orchestra` | Multi-sampled Orchestral Strings & Brass | ~295 MB / ~2.3 GB | CC0 1.0 |
| **Meta Open Sound + Spanish Nylon** | `meta-guitars-piano` | Spanish Classical Nylon Guitar, Meta Nylon & Steel Guitars, Upright Piano | ~98 MB / ~1.84 GB | CC0 1.0 |
| **Salamander Grand Piano** | `salamander-grand` | Yamaha C5 Concert Grand in lossless FLAC | ~110 MB / ~460 MB | CC-BY 3.0 |
| **Studio Trap / 808, Hard Trap & Rock Drums** | `studio-drums` | Hard Trap + 0x808 Trap Kits + Virtuosity Acoustic Rock Kit | ~34 MB / ~425 MB | CC0 1.0 |

---

## 🛠️ Tech Stack

| Layer | Technologies |
| :--- | :--- |
| **Desktop & Mobile Shell** | [Tauri v2](https://v2.tauri.app/) (`tauri-plugin-dialog`, `tauri-plugin-shell`) |
| **Audio Engine & DSP (Rust)** | `cpal`, `rustysynth`, `rtrb`, `timestretch`, `stratum-dsp`, `hound`, `blake3`, `rayon`, `symphonia`, `midly`, `zip`, `reqwest`, `tokio` |
| **Frontend UI** | React 19, TypeScript, Vite 6, Tailwind CSS v4, Zustand, Lucide Icons, HTML5 Canvas |
| **Media & AI Tooling** | Bundled FFmpeg sidecar, optional `demucs`, `YourMT3+`, `ADTOF`, and `Basic Pitch (ONNX)` via `uvx`, optional `yt-dlp` |

---

## 💻 Getting Started (Development)

### Prerequisites
- **Node.js** 20+ & **pnpm**
- **Rust** (stable toolchain) & **Visual Studio C++ Build Tools** (on Windows)
- **FFmpeg sidecar** (for Clip Extractor, Song Importer, and MP3 Export): place the target-triple binary at `src-tauri/binaries/ffmpeg-x86_64-pc-windows-msvc.exe` (see [`src-tauri/binaries/README.md`](src-tauri/binaries/README.md)).

### Install & Run
```bash
# 1. Install frontend dependencies
pnpm install

# 2. Launch the desktop app in development mode
pnpm tauri dev
```

### Build & Test
```bash
# Typecheck and build frontend bundle
pnpm build

# Run Rust linter and unit tests
cargo clippy --all-targets --manifest-path src-tauri/Cargo.toml -- -D warnings
cargo test --manifest-path src-tauri/Cargo.toml

# Build production Windows installer
pnpm tauri build
```

---

## 📱 Mobile Readiness

Project Harp is structured with Tauri v2's `#[cfg_attr(mobile, tauri::mobile_entry_point)]`, desktop-gated sidecar modules, and coarse-pointer touch targets for future **Android** and **iOS** builds. See [`docs/MOBILE_RELEASE.md`](docs/MOBILE_RELEASE.md) for initialization and packaging steps.

---

## 🏷️ Versioning & Commit Convention

- **`1.0.x`** — Minor fixes & patches
- **`1.x`** — Major feature updates
- **`2.0.0+`** — Major architectural overhauls
- **Commit format:** `v1.x.x - (brief explanation of commit)`
