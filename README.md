<div align="center">

# 🎵 Project Harp

**A beginner-friendly, zero-clutter desktop beat-making studio built with Tauri v2, 100% pure Rust audio, and React.**

[![Version](https://img.shields.io/badge/version-1.3.0-38BDF8?style=for-the-badge)](https://github.com/jairusjimenez/project-harp)
[![Tauri v2](https://img.shields.io/badge/Tauri-v2-FFC131?style=for-the-badge&logo=tauri&logoColor=121418)](https://v2.tauri.app/)
[![Rust](https://img.shields.io/badge/Rust-Audio%20DSP-F97316?style=for-the-badge&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![React 19](https://img.shields.io/badge/React-19%20%2B%20TypeScript-61DAFB?style=for-the-badge&logo=react&logoColor=121418)](https://react.dev/)
[![Platform](https://img.shields.io/badge/Platform-Windows%20(Mobile%20Ready)-A78BFA?style=for-the-badge)](#mobile-readiness)

*FL Studio-inspired multi-track workflow — without floating windows, confusing menus, or DAW jargon. Built around **100% Pure Editable MIDI** so beginners can inspect every musical layer, chord strum, and velocity contour.*

<br />

![Project Harp Main Studio](docs/screenshots/studio-melodic.png)

</div>

---

## ✨ What is Project Harp?

**Project Harp** is a lightweight, low-latency Digital Audio Workstation (DAW) designed so anyone can start making beats in seconds using just a computer keyboard, mouse, or microphone.

Everything lives in a clean **3-zone dark hardware-console layout**:
1. **Top Transport Bar** — Play/Pause, Stop, Record, Metronome, BPM with `×2` / `÷2` quick-adjust, detected Musical Key, Master Volume & live level meter, Templates, Song Importer, Save/Open Project, and MP3 Export.
2. **Center Multi-Track Timeline** — Color-coded tracks, 60 fps canvas grid with snap-to-grid & looping, live note/waveform editing, and per-track Volume, Pan, Mute, Solo, and Instrument pickers.
3. **Bottom Context-Aware Dock** — Automatically switches between a playable Melodic Keyboard, 12-pad Drum Machine, Mic Recording Strip, Modular FX Rack, Video/Audio Clip Extractor, FX Library, and SoundFont Plugin Manager.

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

- **Pure-Rust Multi-Sample SFZ Engine & Studio Sound Packs** — Direct-upstream downloads (zero self-hosted mirrors) with **Lean** and **Full** quality tiers, 1-click delta updates, custom storage folder support, and local `.sfz`/ZIP import, alongside `.sf2` SoundFont (`rustysynth`) and built-in fallback / Modern 808 & Trap synths.
- **Full MIDI (AI Studio) — Stem-Guided Song-to-MIDI Pipeline** — Drop in `.mp3`/`.wav` files or paste media URLs (`yt-dlp` + FFmpeg) for 4-stem/6-stem Demucs separation or **Full MIDI (AI Studio)** conversion combining Demucs stems, YourMT3+, Basic Pitch (ONNX) guitar fusion, hybrid trap drum & 808 sub-bass tracking, per-stem bleed gating, chord-aware Spiccato vs. Sustain string splitting, automatic BPM/Key/Bar 1 alignment (`stratum-dsp`), and reference-matched editable Auto-Mix FX chains.
- **Expressive Realism & 1-Click Track Humanization** — Velocity-responsive SFZ filter and dynamics modeling, expressive strings/brass vibrato, subtle anti-machine-gun timing/pitch variation, kick sidechain ducking, and a per-track **Humanize** button directly on each Timeline track header.
- **Playable QWERTY & Touch Instruments** — 12-pad drum machine and 1.5-octave melodic keyboard with **Strum**, **1-Key Chords**, **Octave Shift**, **Scale-Key Highlighting**, and fully customizable **Keybinds** (with smart conflict detection and JSON import/export).
- **Microphone Recording (WASAPI)** — One-click mic selector, live green/yellow/red input meter, safe **Live Monitor** toggle (off by default), latency offset compensation, and real-time waveform rendering directly on the timeline.
- **Modular Per-Track FX Rack & Studio Master Bus (Pure Rust DSP)** — Stackable, reorderable per-track effects (**3-Band EQ**, lush **FDN/Dattorro Hall Reverb**, **Delay**, **Ping-Pong Delay (BPM-synced)**, **Compressor ("Punch")**, **Guitar Amp / Overdrive**, **Lo-Fi / Bitcrusher**, **Tape Wobble**, **Chorus**, **Phaser / Flanger**, **Pitch Shifter**, **Stereo Widener**) + beginner FX presets, routed through a real-time & offline **Studio Master Bus** (bus glue compressor, analog warmth, sub-mono/stereo width, transparent loudness limiter).
- **Pitch-Preserving Time-Stretching & Disk Cache** — BPM-synced audio clips stay locked to the grid when you change tempo (`timestretch`), backed by a 2-tier RAM + `.cache/` disk cache (`blake3` + `hound` + `rayon`) for instant project reloads.
- **Video/Audio Clip Extractor & FX Library** — Extract audio from `.mp4`/`.mov`/`.mkv`/`.mp3`/`.wav` via FFmpeg, trim with interactive handles, preview, and drop straight onto the timeline.
- **Offline MP3 Export & Folder Projects** — Render full multi-track mixdowns (respecting mixer levels, panning, mute/solo, time-stretch, FX chains, and Master Bus) to high-quality MP3, and save/load self-contained project folders (`project.json` + `audio/`).

---

## 🎻 Curated SFZ Sound Packs (Direct Upstream)

| Pack | ID | Instruments | Approx. Size (Lean / Full) | License |
| :--- | :--- | :--- | :--- | :--- |
| **Virtual Playing Orchestra 3** | `vpo3-orchestra` | Strings (Sustain & Spiccato), Epic Brass Section, Orchestral Timpani | ~165 MB / ~1.1 GB | CC0 / Free |
| **VSCO 2 CE Orchestra** | `vsco2-orchestra` | Multi-sampled Orchestral Strings & Brass | ~295 MB / ~2.3 GB | CC0 1.0 |
| **Meta Open Sound + Spanish Nylon** | `meta-guitars-piano` | Spanish Classical Nylon Guitar, Meta Nylon & Steel Guitars, Upright Piano | ~98 MB / ~1.84 GB | CC0 1.0 |
| **Salamander Grand Piano** | `salamander-grand` | Yamaha C5 Concert Grand in lossless FLAC | ~110 MB / ~460 MB | CC-BY 3.0 |
| **Studio Trap / 808 & Hard Trap Drums** | `studio-drums` | Hard Trap + 0x808 Trap Kits with hat choke, plus full acoustic kit in Full | ~14 MB / ~425 MB | CC0 1.0 |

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
