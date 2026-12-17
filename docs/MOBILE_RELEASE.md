# Project Harp — Tauri v2 Mobile Release Guide (Android & iOS v1.0)

Project Harp is structured from day one as a single Tauri v2 codebase targeting **Windows desktop** today and **Android / iOS** for v1.0.

---

## Mobile Readiness Checklist (Verified in Phase 5)

- **Entry Point**: `src-tauri/src/lib.rs` exports `#[cfg_attr(mobile, tauri::mobile_entry_point)] pub fn run()` with `crate-type = ["staticlib", "cdylib", "rlib"]` in `src-tauri/Cargo.toml`.
- **Bundle Identifier**: `com.projectharp.studio` configured in `src-tauri/tauri.conf.json`.
- **Desktop-Only Guards**:
  - `tauri-plugin-shell` is scoped to `[target.'cfg(not(any(target_os = "android", target_os = "ios")))'.dependencies]` in `src-tauri/Cargo.toml` and registered under `#[cfg(desktop)]` in `src-tauri/src/lib.rs`.
  - FFmpeg sidecar extraction (`src-tauri/src/media.rs`) and FFmpeg MP3 encoding (`src-tauri/src/audio/export.rs`) are cleanly guarded with `#[cfg(desktop)]` / `#[cfg(mobile)]` fallbacks (mobile exports lossless stereo `.wav` directly and imports `.wav` samples without needing a desktop `.exe` sidecar).
- **Cross-Platform Audio (`cpal`)**:
  - Zero Windows-only Win32/WASAPI imports exist in `src-tauri/src/audio/`. `cpal` automatically routes to **WASAPI** on Windows, **Oboe / AAudio** on Android, and **CoreAudio** on iOS.
- **Touch & Viewport UX**:
  - Fixed 3-zone layout with zero floating windows, `safe-top` / `safe-bottom` inset padding, responsive bottom dock (`h-[212px] sm:h-[264px]`), horizontally scrollable transport/tab bars, and Pointer Events with `touch-action: none` on drum pads, piano keys, pan knobs, timeline notes, and audio clips.

---

## Step 1: Android Setup & Packaging (Windows, macOS, or Linux)

### Prerequisites
1. Install **Android Studio** and via SDK Manager install:
   - **Android SDK Platform** (API 34 or 35)
   - **Android SDK Build-Tools**
   - **NDK (Side by side)**
2. Set environment variables:
   - `ANDROID_HOME` (e.g., `%LOCALAPPDATA%\Android\Sdk` on Windows)
   - `NDK_HOME` (e.g., `%ANDROID_HOME%\ndk\<version>`)
3. Install Rust Android targets:
   ```bash
   rustup target add aarch64-linux-android armv7-linux-androideabi i686-linux-android x86_64-linux-android
   ```

### Initialize & Run on Android
```bash
# 1. Generate the Android Gradle project under src-tauri/gen/android
pnpm tauri android init

# 2. Add microphone permission to src-tauri/gen/android/app/src/main/AndroidManifest.xml:
#    <uses-permission android:name="android.permission.RECORD_AUDIO" />
#    <uses-permission android:name="android.permission.MODIFY_AUDIO_SETTINGS" />

# 3. Run on a connected Android device or emulator
pnpm tauri android dev

# 4. Build release APK / AAB for Google Play
pnpm tauri android build
```

---

## Step 2: iOS Setup & Packaging (macOS Required)

### Prerequisites
1. Install **Xcode** (15+) from the Mac App Store and run `xcode-select --install`.
2. Install CocoaPods (`brew install cocoapods`).
3. Install Rust iOS targets:
   ```bash
   rustup target add aarch64-apple-ios x86_64-apple-ios aarch64-apple-ios-sim
   ```

### Initialize & Run on iOS
```bash
# 1. Generate the Xcode project under src-tauri/gen/apple
pnpm tauri ios init

# 2. Add microphone usage description to src-tauri/gen/apple/project-harp_iOS/Info.plist:
#    <key>NSMicrophoneUsageDescription</key>
#    <string>Project Harp uses your microphone to record vocals and acoustic instruments.</string>

# 3. Run on iOS Simulator or a connected iPhone/iPad
pnpm tauri ios dev

# 4. Build signed .ipa for TestFlight / App Store
pnpm tauri ios build
```

---

## Recommended Mobile Settings
- **Landscape Orientation**: Lock or default to landscape on phones so the 3-zone DAW timeline, track headers, and drum pads / keyboard have optimal horizontal workspace.
- **Audio Latency**: Keep **Live Monitor** OFF by default (already enforced in Rust and React) so mobile speakers never feed back into the built-in mic.
