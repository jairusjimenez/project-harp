# FFmpeg Sidecar Binaries

Place target-triple-suffixed FFmpeg binaries here for Tauri v2 `bundle.externalBin`:

- Windows x64: `ffmpeg-x86_64-pc-windows-msvc.exe`
- macOS arm64: `ffmpeg-aarch64-apple-darwin`
- Linux x64: `ffmpeg-x86_64-unknown-linux-gnu`

On Windows, prefer the smaller **Essentials** build (`winget install Gyan.FFmpeg.Essentials`, ~75–85 MB vs ~220 MB for the Full build) or a minimal audio-only build (`libmp3lame` + `flac` + demuxers, ~15–35 MB) and copy `ffmpeg.exe` to `ffmpeg-x86_64-pc-windows-msvc.exe`. Project Harp only uses FFmpeg for audio extraction/normalization, lossless Mono FLAC stem compression, and MP3 export.
