<div align="center">

# 🎵 Project Harp

**A beginner-friendly, zero-clutter desktop beat-making studio built with Tauri v2, Rust, and React.**

[![Version](https://img.shields.io/badge/version-1.0.0-38BDF8?style=for-the-badge)](https://github.com/jairusjimenez/project-harp)
[![Tauri v2](https://img.shields.io/badge/Tauri-v2-FFC131?style=for-the-badge&logo=tauri&logoColor=121418)](https://v2.tauri.app/)
[![Rust](https://img.shields.io/badge/Rust-Audio%20DSP-F97316?style=for-the-badge&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![React 19](https://img.shields.io/badge/React-19%20%2B%20TypeScript-61DAFB?style=for-the-badge&logo=react&logoColor=121418)](https://react.dev/)
[![Platform](https://img.shields.io/badge/Platform-Windows%20(Mobile%20Ready)-A78BFA?style=for-the-badge)](#mobile-readiness)

*FL Studio-inspired multi-track workflow — without floating windows, confusing menus, or DAW jargon.*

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

- **Low-Latency Rust Audio Engine (`cpal` + `rustysynth`)** — Plays 250+ General MIDI instruments and 13 drum kits via bundled/downloadable `.sf2` SoundFonts (e.g., GeneralUser GS) with an instant built-in fallback synth.
- **Playable QWERTY & Touch Instruments** — 12-pad drum machine and 1.5-octave melodic keyboard with **Strum**, **1-Key Chords**, **Octave Shift**, **Scale-Key Highlighting**, and fully customizable **Keybinds** (with smart conflict detection and JSON import/export).
- **Microphone Recording (WASAPI)** — One-click mic selector, live green/yellow/red input meter, safe **Live Monitor** toggle (off by default), latency offset compensation, and real-time waveform rendering directly on the timeline.
- **Modular Per-Track FX Rack (Pure Rust DSP)** — Stackable, reorderable effects including **3-Band EQ**, **Reverb**, **Delay**, **Ping-Pong Delay (BPM-synced)**, **Compressor ("Punch")**, **Guitar Amp / Overdrive**, **Lo-Fi / Bitcrusher**, **Tape Wobble**, **Chorus**, **Phaser / Flanger**, **Pitch Shifter**, and **Stereo Widener** + beginner FX presets.
- **Song Importer & AI Stem Separation** — Drop in `.mp3`/`.wav` files or paste media URLs (`yt-dlp` + FFmpeg) to auto-split songs into **4 Stems** or **6 Stems** via local Demucs, with automatic **BPM, Musical Key, and Bar 1 Downbeat alignment** (`stratum-dsp`) and optional stem-to-MIDI transcription.
- **Pitch-Preserving Time-Stretching & Disk Cache** — BPM-synced audio clips stay locked to the grid when you change tempo (`timestretch`), backed by a 2-tier RAM + `.cache/` disk cache (`blake3` + `hound` + `rayon`) for instant project reloads.
- **Video/Audio Clip Extractor & FX Library** — Extract audio from `.mp4`/`.mov`/`.mkv`/`.mp3`/`.wav` via FFmpeg, trim with interactive handles, preview, and drop straight onto the timeline.
- **Offline MP3 Export & Folder Projects** — Render full multi-track mixdowns (respecting mixer levels, panning, mute/solo, time-stretch, and FX chains) to high-quality MP3, and save/load self-contained project folders (`project.json` + `audio/`).

---

## 🛠️ Tech Stack

| Layer | Technologies |
| :--- | :--- |
| **Desktop & Mobile Shell** | [Tauri v2](https://v2.tauri.app/) (`tauri-plugin-dialog`, `tauri-plugin-shell`) |
| **Audio Engine & DSP (Rust)** | `cpal`, `rustysynth`, `rtrb`, `timestretch`, `stratum-dsp`, `hound`, `blake3`, `rayon` |
| **Frontend UI** | React 19, TypeScript, Vite 6, Tailwind CSS v4, Zustand, Lucide Icons, HTML5 Canvas |
| **Media & Stem Tooling** | Bundled FFmpeg sidecar, optional `demucs` / `uvx demucs`, optional `yt-dlp` |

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
