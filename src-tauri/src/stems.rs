//! Async Song Importer & Stem Separation backend:
//! - Accepts local `.mp3`/`.wav` files or media URLs (direct HTTP or `yt-dlp`)
//! - Normalizes audio via bundled FFmpeg sidecar into `<project_audio_dir>/imports/`
//! - Separates stems via Demucs (`htdemucs` 4-stem or `htdemucs_6s` 6-stem) with GPU->CPU fallback
//! - Streams live progress events (`song-import-progress`) and supports instant Cancel
//! - Optionally runs BPM detection and melodic stem-to-MIDI transcription
//!
//! Desktop-only CLI execution is cleanly guarded behind `#[cfg(desktop)]`.

use crate::audio::{
    analysis::{analyze_audio_file, detect_bpm, transcribe_melodic_stem, TranscribedNote},
    clips::{compute_waveform_peaks, load_wav_mono},
    mic::project_audio_dir,
    AudioEngine,
};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager};

#[cfg(desktop)]
use futures_util::StreamExt;
#[cfg(desktop)]
use tauri_plugin_shell::{process::CommandEvent, ShellExt};
#[cfg(desktop)]
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
#[cfg(desktop)]
use tokio::process::Command;

#[cfg(desktop)]
const HTTP_CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
#[cfg(desktop)]
const HTTP_READ_TIMEOUT: Duration = Duration::from_secs(30);
#[cfg(desktop)]
const MAX_DIRECT_AUDIO_BYTES: u64 = 150 * 1024 * 1024;
#[cfg(desktop)]
const FFMPEG_NORMALIZE_TIMEOUT: Duration = Duration::from_secs(300);
#[cfg(desktop)]
const YTDLP_TIMEOUT: Duration = Duration::from_secs(600);
#[cfg(desktop)]
const DEMUCS_TIMEOUT: Duration = Duration::from_secs(1200);
#[cfg(desktop)]
const STDERR_TAIL_LINES: usize = 8;

#[cfg(all(desktop, target_os = "windows"))]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub const SONG_IMPORT_PROGRESS_EVENT: &str = "song-import-progress";

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum StemMode {
    Full,
    Four,
    Six,
}

impl StemMode {
    pub fn demucs_model(self) -> &'static str {
        match self {
            StemMode::Full => "none",
            StemMode::Four => "htdemucs",
            StemMode::Six => "htdemucs_6s",
        }
    }

    pub fn expected_stems(self) -> &'static [&'static str] {
        match self {
            StemMode::Full => &["full"],
            StemMode::Four => &["drums", "bass", "vocals", "other"],
            StemMode::Six => &["drums", "bass", "vocals", "guitar", "piano", "other"],
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SongImportSource {
    LocalFile { path: String },
    Url { url: String },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SongImportRequest {
    pub source: SongImportSource,
    pub stem_mode: StemMode,
    pub detect_bpm_and_midi: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SongImportProgressEvent {
    pub stage: String,
    pub percent: f32,
    pub message: String,
    pub log_line: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportedStemClip {
    pub stem_kind: String,
    pub name: String,
    pub file_path: String,
    pub sample_rate: u32,
    pub duration_secs: f64,
    pub peaks: Vec<f32>,
    pub midi_notes: Vec<TranscribedNote>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportedSongResult {
    pub song_name: String,
    pub detected_bpm: Option<f32>,
    pub bpm_confidence: Option<f32>,
    pub detected_key: Option<String>,
    pub first_downbeat_sec: f64,
    pub downbeats: Vec<f64>,
    pub stems: Vec<ImportedStemClip>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SongImportToolsStatus {
    pub ffmpeg_ready: bool,
    pub ytdlp_ready: bool,
    pub ytdlp_source: Option<String>,
    pub demucs_ready: bool,
    pub demucs_source: Option<String>,
    pub basic_pitch_ready: bool,
}

pub struct SongImportManager {
    cancelled: Arc<AtomicBool>,
    is_running: Arc<AtomicBool>,
    active_pid: Arc<Mutex<Option<u32>>>,
}

impl Default for SongImportManager {
    fn default() -> Self {
        Self::new()
    }
}

impl SongImportManager {
    pub fn new() -> Self {
        Self {
            cancelled: Arc::new(AtomicBool::new(false)),
            is_running: Arc::new(AtomicBool::new(false)),
            active_pid: Arc::new(Mutex::new(None)),
        }
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }

    pub fn reset_for_run(&self) -> Result<(), String> {
        if self
            .is_running
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return Err("A song import is already in progress.".to_string());
        }
        self.cancelled.store(false, Ordering::SeqCst);
        if let Ok(mut pid) = self.active_pid.lock() {
            *pid = None;
        }
        Ok(())
    }

    pub fn finish_run(&self) {
        if let Ok(mut pid) = self.active_pid.lock() {
            *pid = None;
        }
        self.is_running.store(false, Ordering::SeqCst);
    }

    pub fn set_active_pid(&self, pid: Option<u32>) {
        if let Ok(mut guard) = self.active_pid.lock() {
            *guard = pid;
        }
    }

    /// Atomically registers a spawned child PID and closes the TOCTOU window
    /// between `is_cancelled()` and `set_active_pid`: if cancellation occurred
    /// concurrently, the child is immediately killed and an error is returned.
    pub fn register_child(&self, pid: Option<u32>) -> Result<(), String> {
        if let Ok(mut guard) = self.active_pid.lock() {
            *guard = pid;
        }
        if self.is_cancelled() {
            let pid_opt = self.active_pid.lock().ok().and_then(|mut g| g.take());
            #[cfg(desktop)]
            if let Some(p) = pid_opt {
                kill_process_tree(p);
            }
            #[cfg(not(desktop))]
            let _ = pid_opt;
            return Err("Import cancelled.".to_string());
        }
        Ok(())
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        let pid_opt = self.active_pid.lock().ok().and_then(|mut g| g.take());
        #[cfg(desktop)]
        if let Some(pid) = pid_opt {
            kill_process_tree(pid);
        }
        #[cfg(not(desktop))]
        let _ = pid_opt;
    }
}

#[cfg(desktop)]
struct TempDirGuard(PathBuf);

#[cfg(desktop)]
impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(desktop)]
struct TempFileGuard {
    path: PathBuf,
    armed: bool,
}

#[cfg(desktop)]
impl TempFileGuard {
    fn new(path: PathBuf) -> Self {
        Self { path, armed: true }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

#[cfg(desktop)]
impl Drop for TempFileGuard {
    fn drop(&mut self) {
        if self.armed {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

#[cfg(desktop)]
fn push_stderr_tail(tail: &mut VecDeque<String>, line: String) {
    if tail.len() >= STDERR_TAIL_LINES {
        tail.pop_front();
    }
    tail.push_back(line);
}

#[cfg(desktop)]
fn join_stderr_tail(tail: &VecDeque<String>) -> String {
    tail.iter().cloned().collect::<Vec<_>>().join("\n")
}

/// Minimal, zero-dependency FIPS 180-4 SHA-256 implementation for verifying
/// downloaded helper binaries (such as `yt-dlp`) against `SHA2-256SUMS`.
struct Sha256 {
    h: [u32; 8],
    buf: [u8; 64],
    buf_len: usize,
    total_len: u64,
}

impl Sha256 {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
        0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
        0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
        0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
        0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
        0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
        0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
    ];

    fn new() -> Self {
        Self {
            h: [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a,
                0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
            ],
            buf: [0u8; 64],
            buf_len: 0,
            total_len: 0,
        }
    }

    fn compress(&mut self, block: &[u8; 64]) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                block[i * 4],
                block[i * 4 + 1],
                block[i * 4 + 2],
                block[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = self.h;
        for (i, &wi) in w.iter().enumerate() {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(Self::K[i])
                .wrapping_add(wi);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        self.h[0] = self.h[0].wrapping_add(a);
        self.h[1] = self.h[1].wrapping_add(b);
        self.h[2] = self.h[2].wrapping_add(c);
        self.h[3] = self.h[3].wrapping_add(d);
        self.h[4] = self.h[4].wrapping_add(e);
        self.h[5] = self.h[5].wrapping_add(f);
        self.h[6] = self.h[6].wrapping_add(g);
        self.h[7] = self.h[7].wrapping_add(h);
    }

    fn update(&mut self, data: &[u8]) {
        self.total_len = self.total_len.wrapping_add(data.len() as u64);
        let mut offset = 0;
        if self.buf_len > 0 {
            let take = (64 - self.buf_len).min(data.len());
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&data[..take]);
            self.buf_len += take;
            offset += take;
            if self.buf_len == 64 {
                let block = self.buf;
                self.compress(&block);
                self.buf_len = 0;
            }
        }
        while offset + 64 <= data.len() {
            let mut block = [0u8; 64];
            block.copy_from_slice(&data[offset..offset + 64]);
            self.compress(&block);
            offset += 64;
        }
        if offset < data.len() {
            let rem = data.len() - offset;
            self.buf[..rem].copy_from_slice(&data[offset..]);
            self.buf_len = rem;
        }
    }

    fn finalize_hex(mut self) -> String {
        let bit_len = self.total_len.wrapping_mul(8);
        self.update(&[0x80]);
        if self.buf_len > 56 {
            let zeros = [0u8; 64];
            let pad = 64 - self.buf_len;
            self.update(&zeros[..pad]);
        }
        let zeros = [0u8; 56];
        let pad = 56 - self.buf_len;
        if pad > 0 {
            self.update(&zeros[..pad]);
        }
        self.update(&bit_len.to_be_bytes());

        let mut out = String::with_capacity(64);
        for word in self.h {
            use std::fmt::Write;
            let _ = write!(&mut out, "{word:08x}");
        }
        out
    }
}

fn parse_sha256sums_for_file(sums_text: &str, filename: &str) -> Option<String> {
    for line in sums_text.lines() {
        let mut parts = line.split_whitespace();
        let hash = parts.next()?;
        let name = parts.next()?.trim_start_matches('*');
        if name == filename && hash.len() == 64 && hash.chars().all(|c| c.is_ascii_hexdigit()) {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

fn sanitize_audio_extension(raw: Option<&str>) -> &'static str {
    match raw.map(|s| s.to_ascii_lowercase()).as_deref() {
        Some("mp3") => "mp3",
        Some("wav") => "wav",
        Some("ogg") => "ogg",
        Some("flac") => "flac",
        Some("m4a") => "m4a",
        _ => "mp3",
    }
}

#[cfg(all(desktop, target_os = "windows"))]
fn kill_process_tree(pid: u32) {
    use std::os::windows::process::CommandExt;
    let _ = std::process::Command::new("taskkill")
        .args(["/PID", &pid.to_string(), "/T", "/F"])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
}

#[cfg(all(desktop, not(target_os = "windows")))]
fn kill_process_tree(pid: u32) {
    // Kill the entire process group first (requires `.process_group(0)` on spawn),
    // then fall back to the direct PID in case the process was not a group leader.
    let _ = std::process::Command::new("kill")
        .args(["-9", &format!("-{pid}")])
        .output();
    let _ = std::process::Command::new("kill")
        .args(["-9", &pid.to_string()])
        .output();
}

fn emit_progress(
    app: &AppHandle,
    stage: &str,
    percent: f32,
    message: impl Into<String>,
    log_line: Option<String>,
) {
    let payload = SongImportProgressEvent {
        stage: stage.to_string(),
        percent: percent.clamp(0.0, 100.0),
        message: message.into(),
        log_line,
    };
    let _ = app.emit(SONG_IMPORT_PROGRESS_EVENT, payload);
}

fn timestamp_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

fn sanitize_slug(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == ' ' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = cleaned.trim().trim_matches('_');
    if trimmed.is_empty() {
        format!("imported-song-{}", timestamp_ms())
    } else {
        trimmed.chars().take(44).collect()
    }
}

/// Parses tqdm / Demucs stderr progress lines like ` 42%|████      | 12.6/30.0 [00:08<00:11]`
/// and returns the percentage `0.0..=100.0` if present.
pub fn parse_demucs_progress(line: &str) -> Option<f32> {
    let pct_idx = line.find('%')?;
    let prefix = &line[..pct_idx];
    let num_str: String = prefix
        .chars()
        .rev()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect::<String>()
        .chars()
        .rev()
        .collect();
    if num_str.is_empty() {
        return None;
    }
    let val = num_str.parse::<f32>().ok()?;
    if (0.0..=100.0).contains(&val) {
        Some(val)
    } else {
        None
    }
}

/// Parses `yt-dlp` download progress lines like `[download]  47.3% of 4.12MiB at 1.23MiB/s`.
pub fn parse_ytdlp_progress(line: &str) -> Option<f32> {
    if !line.contains("[download]") {
        return None;
    }
    parse_demucs_progress(line)
}

fn display_stem_name(stem_kind: &str) -> &'static str {
    match stem_kind {
        "full" => "Full Song",
        "drums" => "Drums",
        "bass" => "Bass",
        "vocals" => "Vocals",
        "guitar" => "Guitar",
        "piano" => "Piano",
        _ => "Other",
    }
}

fn tools_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|e| format!("Failed to resolve AppData directory: {e}"))?
        .join("tools");
    std::fs::create_dir_all(&dir).map_err(|e| format!("Failed to create tools directory: {e}"))?;
    Ok(dir)
}

fn ytdlp_binary_name() -> &'static str {
    if cfg!(target_os = "windows") {
        "yt-dlp.exe"
    } else {
        "yt-dlp"
    }
}

#[cfg(desktop)]
fn which_exists(program: &str, args: &[&str]) -> bool {
    let mut cmd = std::process::Command::new(program);
    cmd.args(args);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd.output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

#[cfg(desktop)]
fn resolve_ytdlp(app: &AppHandle) -> Option<(PathBuf, String)> {
    if let Ok(dir) = tools_dir(app) {
        let local = dir.join(ytdlp_binary_name());
        if local.is_file() {
            return Some((local, "app".to_string()));
        }
    }
    if which_exists("yt-dlp", &["--version"]) {
        return Some((PathBuf::from("yt-dlp"), "path".to_string()));
    }
    None
}

#[cfg(desktop)]
#[derive(Debug, Clone)]
enum DemucsRunner {
    Direct,
    Uvx,
    PythonModule(String),
}

#[cfg(desktop)]
impl DemucsRunner {
    fn source_label(&self) -> String {
        match self {
            DemucsRunner::Direct => "demucs".to_string(),
            DemucsRunner::Uvx => "uvx".to_string(),
            DemucsRunner::PythonModule(py) => format!("{py} -m demucs"),
        }
    }
}

#[cfg(desktop)]
fn resolve_demucs_runner() -> Option<DemucsRunner> {
    if which_exists("demucs", &["--help"]) {
        return Some(DemucsRunner::Direct);
    }
    for py in ["python", "python3", "py"] {
        if which_exists(py, &["-m", "demucs", "--help"]) {
            return Some(DemucsRunner::PythonModule(py.to_string()));
        }
    }
    if which_exists("uvx", &["--version"]) {
        return Some(DemucsRunner::Uvx);
    }
    None
}

#[cfg(desktop)]
async fn probe_ffmpeg_ready(app: &AppHandle) -> bool {
    let Ok(cmd) = app.shell().sidecar("ffmpeg") else {
        return false;
    };
    matches!(
        tokio::time::timeout(Duration::from_secs(5), cmd.args(["-version"]).output()).await,
        Ok(Ok(out)) if out.status.success()
    )
}

pub async fn check_song_import_tools(app: AppHandle) -> SongImportToolsStatus {
    #[cfg(desktop)]
    {
        let ffmpeg_ready = probe_ffmpeg_ready(&app).await;
        let app_clone = app.clone();
        let (ytdlp, demucs, basic_pitch_ready) = tokio::task::spawn_blocking(move || {
            let ytdlp = resolve_ytdlp(&app_clone);
            let demucs = resolve_demucs_runner();
            let basic_pitch_ready = which_exists("basic-pitch", &["--help"]);
            (ytdlp, demucs, basic_pitch_ready)
        })
        .await
        .unwrap_or((None, None, false));

        SongImportToolsStatus {
            ffmpeg_ready,
            ytdlp_ready: ytdlp.is_some(),
            ytdlp_source: ytdlp.map(|(_, src)| src),
            demucs_ready: demucs.is_some(),
            demucs_source: demucs.map(|r| r.source_label()),
            basic_pitch_ready,
        }
    }
    #[cfg(mobile)]
    {
        let _ = app;
        SongImportToolsStatus {
            ffmpeg_ready: false,
            ytdlp_ready: false,
            ytdlp_source: None,
            demucs_ready: false,
            demucs_source: None,
            basic_pitch_ready: false,
        }
    }
}

/// Downloads the official `yt-dlp` standalone binary into `<AppData>/tools/` with
/// SHA-256 verification against the official GitHub release `SHA2-256SUMS`.
pub async fn install_ytdlp(app: AppHandle) -> Result<SongImportToolsStatus, String> {
    #[cfg(mobile)]
    {
        let _ = app;
        return Err("yt-dlp installation is only supported on desktop.".to_string());
    }

    #[cfg(desktop)]
    {
        let res = install_ytdlp_inner(&app).await;
        if let Err(ref err) = res {
            emit_progress(&app, "error", 0.0, err.clone(), None);
        }
        res
    }
}

#[cfg(desktop)]
async fn install_ytdlp_inner(app: &AppHandle) -> Result<SongImportToolsStatus, String> {
    let (asset_name, url) = if cfg!(target_os = "windows") {
        (
            "yt-dlp.exe",
            "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe",
        )
    } else if cfg!(target_os = "macos") {
        (
            "yt-dlp_macos",
            "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp_macos",
        )
    } else {
        (
            "yt-dlp",
            "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp",
        )
    };
    let sums_url = "https://github.com/yt-dlp/yt-dlp/releases/latest/download/SHA2-256SUMS";

    let dir = tools_dir(app)?;
    let target = dir.join(ytdlp_binary_name());
    let tmp_path = dir.join(format!("{}.part", ytdlp_binary_name()));
    let mut tmp_guard = TempFileGuard::new(tmp_path.clone());

    emit_progress(
        app,
        "downloading",
        2.0,
        "Fetching yt-dlp SHA-256 checksums...",
        Some(format!("GET {sums_url}")),
    );

    let client = reqwest::Client::builder()
        .user_agent("ProjectHarp/1.0")
        .connect_timeout(HTTP_CONNECT_TIMEOUT)
        .read_timeout(HTTP_READ_TIMEOUT)
        .build()
        .map_err(|e| format!("Failed to initialize HTTP client: {e}"))?;

    let sums_resp = client
        .get(sums_url)
        .send()
        .await
        .map_err(|e| format!("Failed to fetch yt-dlp SHA2-256SUMS: {e}"))?;
    if !sums_resp.status().is_success() {
        return Err(format!(
            "Failed to fetch yt-dlp checksums (HTTP {})",
            sums_resp.status()
        ));
    }
    let sums_text = sums_resp
        .text()
        .await
        .map_err(|e| format!("Failed reading yt-dlp SHA2-256SUMS: {e}"))?;
    let expected_sha256 = parse_sha256sums_for_file(&sums_text, asset_name).ok_or_else(|| {
        format!("Could not find SHA-256 checksum for {asset_name} in release manifest.")
    })?;

    emit_progress(
        app,
        "downloading",
        5.0,
        "Downloading yt-dlp helper...",
        Some(format!("GET {url}")),
    );

    let response = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("Failed to download yt-dlp: {e}"))?;

    if !response.status().is_success() {
        return Err(format!(
            "yt-dlp download failed with HTTP {}",
            response.status()
        ));
    }

    let total_bytes = response.content_length().unwrap_or(0);
    let mut file = tokio::fs::File::create(&tmp_path)
        .await
        .map_err(|e| format!("Failed to create yt-dlp temp file: {e}"))?;

    let mut hasher = Sha256::new();
    let mut downloaded: u64 = 0;
    let mut stream = response.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let bytes = chunk.map_err(|e| format!("Download interrupted: {e}"))?;
        hasher.update(&bytes);
        file.write_all(&bytes)
            .await
            .map_err(|e| format!("Failed writing yt-dlp: {e}"))?;
        downloaded += bytes.len() as u64;
        let pct = if total_bytes > 0 {
            5.0 + (downloaded as f32 / total_bytes as f32) * 90.0
        } else {
            50.0
        };
        emit_progress(
            app,
            "downloading",
            pct,
            format!(
                "Downloading yt-dlp ({:.1} MB)...",
                downloaded as f64 / 1_048_576.0
            ),
            None,
        );
    }
    file.flush()
        .await
        .map_err(|e| format!("Failed flushing yt-dlp: {e}"))?;
    drop(file);

    emit_progress(
        app,
        "downloading",
        97.0,
        "Verifying yt-dlp SHA-256 checksum...",
        None,
    );
    let actual_sha256 = hasher.finalize_hex();
    if actual_sha256 != expected_sha256 {
        return Err(format!(
            "yt-dlp checksum verification failed (expected {expected_sha256}, got {actual_sha256}). Aborted for safety."
        ));
    }

    if target.exists() {
        let _ = std::fs::remove_file(&target);
    }
    std::fs::rename(&tmp_path, &target)
        .map_err(|e| format!("Failed finalizing yt-dlp binary: {e}"))?;
    tmp_guard.disarm();

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o755));
    }

    emit_progress(
        app,
        "done",
        100.0,
        "yt-dlp verified and ready!",
        Some(format!("Saved to {} (SHA-256 verified)", target.display())),
    );

    Ok(check_song_import_tools(app.clone()).await)
}

#[cfg(desktop)]
fn is_direct_audio_url(url: &str) -> bool {
    let lower = url.split('?').next().unwrap_or(url).to_ascii_lowercase();
    lower.ends_with(".mp3")
        || lower.ends_with(".wav")
        || lower.ends_with(".ogg")
        || lower.ends_with(".flac")
        || lower.ends_with(".m4a")
}

#[cfg(desktop)]
async fn download_direct_audio_url(
    app: &AppHandle,
    manager: &SongImportManager,
    url: &str,
    work_dir: &Path,
) -> Result<(PathBuf, String), String> {
    let client = reqwest::Client::builder()
        .user_agent("ProjectHarp/1.0")
        .connect_timeout(HTTP_CONNECT_TIMEOUT)
        .read_timeout(HTTP_READ_TIMEOUT)
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))?;

    let resp = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("Failed to fetch URL: {e}"))?;

    if !resp.status().is_success() {
        return Err(format!("Download failed with HTTP {}", resp.status()));
    }

    let total = resp.content_length().unwrap_or(0);
    if total > MAX_DIRECT_AUDIO_BYTES {
        return Err(format!(
            "Remote audio file is too large ({:.1} MB; maximum supported is {} MB).",
            total as f64 / 1_048_576.0,
            MAX_DIRECT_AUDIO_BYTES / 1_048_576
        ));
    }

    let path_part = url.split('?').next().unwrap_or(url);
    let raw_name = path_part
        .rsplit('/')
        .next()
        .unwrap_or("imported-song.mp3");
    let ext = sanitize_audio_extension(Path::new(raw_name).extension().and_then(|s| s.to_str()));
    let song_stem = sanitize_slug(
        Path::new(raw_name)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("imported-song"),
    );

    let dest = work_dir.join(format!("source.{ext}"));
    let mut file = tokio::fs::File::create(&dest)
        .await
        .map_err(|e| format!("Failed creating download file: {e}"))?;

    let mut downloaded = 0u64;
    let mut stream = resp.bytes_stream();
    while let Some(chunk) = stream.next().await {
        if manager.is_cancelled() {
            return Err("Import cancelled.".to_string());
        }
        let bytes = chunk.map_err(|e| format!("Download stream error: {e}"))?;
        downloaded = downloaded.saturating_add(bytes.len() as u64);
        if downloaded > MAX_DIRECT_AUDIO_BYTES {
            return Err(format!(
                "Remote audio download exceeded {} MB limit.",
                MAX_DIRECT_AUDIO_BYTES / 1_048_576
            ));
        }
        file.write_all(&bytes)
            .await
            .map_err(|e| format!("Failed writing audio file: {e}"))?;
        let pct = if total > 0 {
            5.0 + (downloaded as f32 / total as f32) * 18.0
        } else {
            15.0
        };
        emit_progress(
            app,
            "downloading",
            pct,
            format!(
                "Downloading audio ({:.1} MB)...",
                downloaded as f64 / 1_048_576.0
            ),
            None,
        );
    }
    file.flush()
        .await
        .map_err(|e| format!("Failed flushing download: {e}"))?;

    Ok((dest, song_stem))
}

#[cfg(desktop)]
async fn download_via_ytdlp(
    app: &AppHandle,
    manager: &SongImportManager,
    url: &str,
    work_dir: &Path,
) -> Result<(PathBuf, String), String> {
    let Some((ytdlp_bin, _)) = resolve_ytdlp(app) else {
        return Err(
            "yt-dlp is required to download links from YouTube/SoundCloud. Click 'Install yt-dlp' in the Song Importer modal, or paste a direct .mp3/.wav URL."
                .to_string(),
        );
    };

    emit_progress(
        app,
        "downloading",
        6.0,
        "Fetching audio from link via yt-dlp...",
        Some(format!("Using {}", ytdlp_bin.display())),
    );

    let out_template = work_dir.join("source.%(ext)s");
    let mut cmd = Command::new(&ytdlp_bin);
    cmd.args([
        "--no-playlist",
        "--newline",
        "--encoding",
        "utf-8",
        "-f",
        "bestaudio/best",
        "-o",
        &out_template.to_string_lossy(),
        "--print",
        "after_move:filepath",
        "--print",
        "before_dl:TITLE:%(title)s",
        url,
    ])
    .env("PYTHONUTF8", "1")
    .env("PYTHONIOENCODING", "utf-8")
    .stdout(std::process::Stdio::piped())
    .stderr(std::process::Stdio::piped());

    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);
    #[cfg(unix)]
    cmd.process_group(0);

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed to start yt-dlp: {e}"))?;
    let child_pid = child.id();
    manager.register_child(child_pid)?;

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();

    let app_err = app.clone();
    let stderr_task = tokio::spawn(async move {
        let mut tail = VecDeque::with_capacity(STDERR_TAIL_LINES);
        if let Some(err) = stderr {
            let mut reader = BufReader::new(err);
            let mut buf = Vec::new();
            while let Ok(n) = reader.read_until(b'\n', &mut buf).await {
                if n == 0 {
                    break;
                }
                let line = String::from_utf8_lossy(&buf).trim().to_string();
                buf.clear();
                if !line.is_empty() {
                    push_stderr_tail(&mut tail, line.clone());
                    let pct = parse_ytdlp_progress(&line)
                        .map(|p| 6.0 + p * 0.18)
                        .unwrap_or(14.0);
                    emit_progress(
                        &app_err,
                        "downloading",
                        pct,
                        "Downloading audio from link...",
                        Some(line),
                    );
                }
            }
        }
        join_stderr_tail(&tail)
    });

    let app_out = app.clone();
    let stdout_task = tokio::spawn(async move {
        let mut detected_title: Option<String> = None;
        let mut downloaded_path: Option<PathBuf> = None;
        if let Some(out) = stdout {
            let mut reader = BufReader::new(out);
            let mut buf = Vec::new();
            while let Ok(n) = reader.read_until(b'\n', &mut buf).await {
                if n == 0 {
                    break;
                }
                let line = String::from_utf8_lossy(&buf);
                let trimmed = line.trim();
                if let Some(title) = trimmed.strip_prefix("TITLE:") {
                    detected_title = Some(sanitize_slug(title));
                } else if let Some(p) = parse_ytdlp_progress(trimmed) {
                    emit_progress(
                        &app_out,
                        "downloading",
                        6.0 + p * 0.18,
                        format!("Downloading audio ({p:.0}%)..."),
                        Some(trimmed.to_string()),
                    );
                } else if !trimmed.is_empty() && Path::new(trimmed).is_file() {
                    downloaded_path = Some(PathBuf::from(trimmed));
                }
                buf.clear();
            }
        }
        (detected_title, downloaded_path)
    });

    let status = match tokio::time::timeout(YTDLP_TIMEOUT, child.wait()).await {
        Ok(res) => {
            manager.set_active_pid(None);
            res.map_err(|e| format!("yt-dlp process failed: {e}"))?
        }
        Err(_) => {
            manager.set_active_pid(None);
            if let Some(pid) = child_pid {
                kill_process_tree(pid);
            }
            let _ = child.wait().await;
            return Err("yt-dlp timed out while downloading audio.".to_string());
        }
    };

    let (detected_title, downloaded_path) = stdout_task.await.unwrap_or((None, None));
    let stderr_tail = stderr_task.await.unwrap_or_default();

    if manager.is_cancelled() {
        return Err("Import cancelled.".to_string());
    }
    if !status.success() {
        return Err(format!(
            "yt-dlp failed: {}",
            if stderr_tail.is_empty() {
                "Could not download audio from this link."
            } else {
                &stderr_tail
            }
        ));
    }

    let final_path = downloaded_path.or_else(|| {
        std::fs::read_dir(work_dir)
            .ok()?
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .find(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .map(|n| n.starts_with("source."))
                    .unwrap_or(false)
            })
    });

    let path = final_path.ok_or_else(|| "yt-dlp did not produce an audio file.".to_string())?;
    let name = detected_title.unwrap_or_else(|| "Imported Link".to_string());
    Ok((path, name))
}

#[cfg(desktop)]
async fn run_ffmpeg_normalize(
    app: &AppHandle,
    manager: &SongImportManager,
    input_path: &Path,
    output_wav: &Path,
    channels: &str,
) -> Result<(), String> {
    let input_str = input_path.to_string_lossy().to_string();
    let output_str = output_wav.to_string_lossy().to_string();

    let (mut rx, child) = app
        .shell()
        .sidecar("ffmpeg")
        .map_err(|e| format!("FFmpeg sidecar unavailable: {e}"))?
        .args([
            "-y",
            "-hide_banner",
            "-loglevel",
            "error",
            "-i",
            &input_str,
            "-vn",
            "-ac",
            channels,
            "-ar",
            "48000",
            "-c:a",
            "pcm_s16le",
            &output_str,
        ])
        .spawn()
        .map_err(|e| format!("Failed starting FFmpeg sidecar: {e}"))?;

    let child_pid = child.pid();
    manager.register_child(Some(child_pid))?;

    let mut stderr_tail = VecDeque::with_capacity(STDERR_TAIL_LINES);
    let mut exit_code: Option<i32> = None;

    let drain_res = tokio::time::timeout(FFMPEG_NORMALIZE_TIMEOUT, async {
        while let Some(event) = rx.recv().await {
            match event {
                CommandEvent::Stderr(bytes) => {
                    let line = String::from_utf8_lossy(&bytes).trim().to_string();
                    if !line.is_empty() {
                        push_stderr_tail(&mut stderr_tail, line);
                    }
                }
                CommandEvent::Error(err) => {
                    push_stderr_tail(&mut stderr_tail, err);
                }
                CommandEvent::Terminated(payload) => {
                    exit_code = payload.code;
                    break;
                }
                _ => {}
            }
        }
    })
    .await;

    manager.set_active_pid(None);

    if drain_res.is_err() {
        kill_process_tree(child_pid);
        return Err("FFmpeg conversion timed out.".to_string());
    }
    if manager.is_cancelled() {
        return Err("Import cancelled.".to_string());
    }
    if exit_code != Some(0) {
        let stderr = join_stderr_tail(&stderr_tail);
        return Err(format!(
            "FFmpeg conversion failed: {}",
            if stderr.is_empty() {
                "Unknown FFmpeg error"
            } else {
                &stderr
            }
        ));
    }
    if !output_wav.is_file() {
        return Err("FFmpeg did not create output WAV.".to_string());
    }
    Ok(())
}

#[cfg(desktop)]
async fn invoke_demucs_once(
    app: &AppHandle,
    manager: &SongImportManager,
    runner: &DemucsRunner,
    model: &str,
    input_wav: &Path,
    out_dir: &Path,
    force_cpu: bool,
) -> Result<(), String> {
    let mut cmd = match runner {
        DemucsRunner::Direct => Command::new("demucs"),
        DemucsRunner::Uvx => {
            let mut c = Command::new("uvx");
            c.args(["--from", "demucs", "demucs"]);
            c
        }
        DemucsRunner::PythonModule(py) => {
            let mut c = Command::new(py);
            c.args(["-m", "demucs"]);
            c
        }
    };

    cmd.args(["-n", model, "-o", &out_dir.to_string_lossy()]);
    if force_cpu {
        cmd.args(["-d", "cpu"]);
    }
    cmd.arg(input_wav.to_string_lossy().as_ref())
        .env("PYTHONUTF8", "1")
        .env("PYTHONIOENCODING", "utf-8")
        // Discard stdout so Demucs/PyTorch cannot deadlock on an unread pipe buffer.
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped());

    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);
    #[cfg(unix)]
    cmd.process_group(0);

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed to start Demucs ({}): {e}", runner.source_label()))?;
    let child_pid = child.id();
    manager.register_child(child_pid)?;

    let stderr = child.stderr.take();
    let app_err = app.clone();
    let stderr_task = tokio::spawn(async move {
        let mut tail = VecDeque::with_capacity(STDERR_TAIL_LINES);
        if let Some(err) = stderr {
            // Read by bytes/chunks because tqdm emits `\r` carriage returns without `\n`.
            let mut reader = BufReader::new(err);
            let mut buf = Vec::new();
            while let Ok(n) = reader.read_until(b'\r', &mut buf).await {
                if n == 0 {
                    break;
                }
                let text = String::from_utf8_lossy(&buf).to_string();
                buf.clear();
                for subline in text.split('\n') {
                    let trimmed = subline.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    push_stderr_tail(&mut tail, trimmed.to_string());
                    if let Some(pct) = parse_demucs_progress(trimmed) {
                        let overall = 30.0 + pct * 0.52;
                        emit_progress(
                            &app_err,
                            "separating",
                            overall,
                            format!("Separating stems ({pct:.0}%)..."),
                            Some(trimmed.to_string()),
                        );
                    } else {
                        emit_progress(
                            &app_err,
                            "separating",
                            35.0,
                            "Separating stems with Demucs...",
                            Some(trimmed.to_string()),
                        );
                    }
                }
            }
        }
        join_stderr_tail(&tail)
    });

    let status = match tokio::time::timeout(DEMUCS_TIMEOUT, child.wait()).await {
        Ok(res) => {
            manager.set_active_pid(None);
            res.map_err(|e| format!("Demucs process failed: {e}"))?
        }
        Err(_) => {
            manager.set_active_pid(None);
            if let Some(pid) = child_pid {
                kill_process_tree(pid);
            }
            let _ = child.wait().await;
            return Err("Demucs stem separation timed out.".to_string());
        }
    };
    let stderr_tail = stderr_task.await.unwrap_or_default();

    if manager.is_cancelled() {
        return Err("Import cancelled.".to_string());
    }
    if !status.success() {
        return Err(if stderr_tail.is_empty() {
            "Demucs exited with a non-zero status.".to_string()
        } else {
            stderr_tail
        });
    }
    Ok(())
}

/// Main async Song Import pipeline:
/// 1. Download (if URL) or validate local file
/// 2. Normalize via FFmpeg sidecar to 48 kHz WAV
/// 3. Separate stems via Demucs (`htdemucs` or `htdemucs_6s`, auto GPU->CPU fallback)
/// 4. Precompute waveform peaks + cache audio samples in `AudioEngine`
/// 5. Optionally detect BPM and transcribe melodic stems to editable MIDI notes
pub async fn start_song_import(
    app: AppHandle,
    engine: &AudioEngine,
    manager: &SongImportManager,
    request: SongImportRequest,
) -> Result<ImportedSongResult, String> {
    #[cfg(mobile)]
    {
        let _ = (app, engine, manager, request);
        return Err(
            "AI stem separation is available on Windows/desktop. On mobile, import .wav files directly."
                .to_string(),
        );
    }

    #[cfg(desktop)]
    {
        manager.reset_for_run()?;
        let result = run_song_import_inner(&app, engine, manager, request).await;
        manager.finish_run();
        if let Err(ref err) = result {
            let stage = if manager.is_cancelled() {
                "cancelled"
            } else {
                "error"
            };
            emit_progress(&app, stage, 0.0, err.clone(), None);
        }
        result
    }
}

#[cfg(desktop)]
async fn run_song_import_inner(
    app: &AppHandle,
    engine: &AudioEngine,
    manager: &SongImportManager,
    request: SongImportRequest,
) -> Result<ImportedSongResult, String> {
    emit_progress(
        app,
        "preparing",
        2.0,
        "Preparing workspace for song import...",
        None,
    );

    let runner = if request.stem_mode == StemMode::Full {
        None
    } else {
        Some(resolve_demucs_runner().ok_or_else(|| {
            "Demucs stem separator was not found on your system. Install Python + Demucs (`pip install demucs`) or `uv` (`uvx demucs`), or choose \"Full Song (Grid Align Only)\"."
                .to_string()
        })?)
    };

    let imports_root = project_audio_dir(app)?.join("imports");
    std::fs::create_dir_all(&imports_root)
        .map_err(|e| format!("Failed to create imports folder: {e}"))?;

    let work_dir = imports_root.join(format!("job-{}", timestamp_ms()));
    std::fs::create_dir_all(&work_dir)
        .map_err(|e| format!("Failed to create import job folder: {e}"))?;
    // Guarantees temp job directory cleanup on every error, cancel, or early return path.
    let _work_dir_guard = TempDirGuard(work_dir.clone());

    // Step 1: Acquire input file
    let (raw_input_path, song_name) = match &request.source {
        SongImportSource::LocalFile { path } => {
            let p = PathBuf::from(path);
            if !p.is_file() {
                return Err(format!("File not found: {path}"));
            }
            let name = p
                .file_stem()
                .and_then(|s| s.to_str())
                .map(sanitize_slug)
                .unwrap_or_else(|| "Imported Song".to_string());
            (p, name)
        }
        SongImportSource::Url { url } => {
            let trimmed = url.trim();
            if !(trimmed.starts_with("http://") || trimmed.starts_with("https://")) {
                return Err("Please enter a valid http:// or https:// media URL.".to_string());
            }
            if is_direct_audio_url(trimmed) {
                download_direct_audio_url(app, manager, trimmed, &work_dir).await?
            } else {
                download_via_ytdlp(app, manager, trimmed, &work_dir).await?
            }
        }
    };

    if manager.is_cancelled() {
        return Err("Import cancelled.".to_string());
    }

    // Step 2: Normalize to 48 kHz stereo WAV for Demucs (and mono copy if BPM detection is enabled)
    emit_progress(
        app,
        "converting",
        25.0,
        "Converting audio to 48 kHz WAV...",
        Some(format!("Source: {}", raw_input_path.display())),
    );
    let normalized_wav = work_dir.join("input_48k.wav");
    run_ffmpeg_normalize(app, manager, &raw_input_path, &normalized_wav, "2").await?;

    if manager.is_cancelled() {
        return Err("Import cancelled.".to_string());
    }

    // Step 3: Run automatic BPM, Musical Key, and Downbeat Grid analysis via stratum-dsp
    emit_progress(
        app,
        "analyzing",
        28.0,
        "Analyzing BPM, Musical Key, and downbeat grid...",
        None,
    );
    let analysis_path = normalized_wav.clone();
    let stratum_res = tokio::task::spawn_blocking(move || analyze_audio_file(&analysis_path))
        .await
        .ok()
        .and_then(|r| r.ok());

    let (detected_bpm, bpm_confidence, detected_key, first_downbeat_sec, downbeats) =
        if let Some(a) = stratum_res {
            let bpm_opt = if a.bpm > 0.0 {
                Some(a.bpm)
            } else {
                let (mix_mono, mix_sr) = load_wav_mono(&normalized_wav)?;
                Some(detect_bpm(&mix_mono, mix_sr))
            };
            (
                bpm_opt,
                Some(a.bpm_confidence),
                a.key,
                a.first_downbeat_sec,
                a.downbeats,
            )
        } else {
            let (mix_mono, mix_sr) = load_wav_mono(&normalized_wav)?;
            (Some(detect_bpm(&mix_mono, mix_sr)), None, None, 0.0, Vec::new())
        };

    if manager.is_cancelled() {
        return Err("Import cancelled.".to_string());
    }

    let analysis_bpm = detected_bpm.unwrap_or(120.0);
    let final_dir = imports_root.join(format!("{}-{}", sanitize_slug(&song_name), timestamp_ms()));
    std::fs::create_dir_all(&final_dir)
        .map_err(|e| format!("Failed creating final stem folder: {e}"))?;

    // Fast path: Full Song import without Demucs stem splitting
    if request.stem_mode == StemMode::Full {
        emit_progress(
            app,
            "analyzing",
            72.0,
            "Building waveform & aligning song to Bar 1...",
            None,
        );
        let dest_wav = final_dir.join("full.wav");
        std::fs::copy(&normalized_wav, &dest_wav)
            .map_err(|e| format!("Failed saving imported song: {e}"))?;
        let (samples, sr) = load_wav_mono(&dest_wav)?;
        if samples.is_empty() {
            return Err("Imported audio file was empty.".to_string());
        }
        let duration_secs = samples.len() as f64 / (sr.max(1) as f64);
        let peak_bins = ((duration_secs * 6.0).round() as usize).clamp(180, 1200);
        let peaks = compute_waveform_peaks(&samples, peak_bins);
        let dest_str = dest_wav.to_string_lossy().to_string();
        engine.cache_clip_samples(dest_str.clone(), Arc::new(samples), sr);

        let _ = std::fs::remove_dir_all(&work_dir);

        emit_progress(
            app,
            "done",
            100.0,
            format!("Imported \"{song_name}\" & aligned to Bar 1!"),
            None,
        );

        return Ok(ImportedSongResult {
            song_name: song_name.clone(),
            detected_bpm,
            bpm_confidence,
            detected_key,
            first_downbeat_sec,
            downbeats,
            stems: vec![ImportedStemClip {
                stem_kind: "full".to_string(),
                name: song_name,
                file_path: dest_str,
                sample_rate: sr,
                duration_secs,
                peaks,
                midi_notes: Vec::new(),
            }],
        });
    }

    let runner = runner.expect("Demucs runner checked above");

    // Step 4: Run Demucs stem separation (auto device first, fallback to CPU if GPU errors)
    let model = request.stem_mode.demucs_model();
    let demucs_out = work_dir.join("demucs_out");
    std::fs::create_dir_all(&demucs_out)
        .map_err(|e| format!("Failed to create Demucs output folder: {e}"))?;

    emit_progress(
        app,
        "separating",
        30.0,
        format!(
            "Separating into {} stems ({model})...",
            request.stem_mode.expected_stems().len()
        ),
        Some(format!("Runner: {}", runner.source_label())),
    );

    if let Err(first_err) = invoke_demucs_once(
        app,
        manager,
        &runner,
        model,
        &normalized_wav,
        &demucs_out,
        false,
    )
    .await
    {
        if manager.is_cancelled() {
            return Err("Import cancelled.".to_string());
        }
        emit_progress(
            app,
            "separating",
            32.0,
            "GPU acceleration unavailable — switching to CPU mode...",
            Some(first_err),
        );
        invoke_demucs_once(
            app,
            manager,
            &runner,
            model,
            &normalized_wav,
            &demucs_out,
            true,
        )
        .await?;
    }

    if manager.is_cancelled() {
        return Err("Import cancelled.".to_string());
    }

    // Step 5: Locate stem WAVs, compute peaks, cache samples, and optionally transcribe MIDI
    emit_progress(
        app,
        "analyzing",
        84.0,
        "Building waveforms & aligning stems to Bar 1...",
        None,
    );

    let stem_folder = demucs_out.join(model).join("input_48k");
    if !stem_folder.is_dir() {
        return Err(format!(
            "Demucs finished but expected output folder was missing: {}",
            stem_folder.display()
        ));
    }

    let expected = request.stem_mode.expected_stems();
    let mut imported_stems: Vec<ImportedStemClip> = Vec::with_capacity(expected.len());
    let downbeat_offset_beats = first_downbeat_sec * (analysis_bpm as f64 / 60.0);

    for (idx, &stem_kind) in expected.iter().enumerate() {
        if manager.is_cancelled() {
            return Err("Import cancelled.".to_string());
        }
        let src_wav = stem_folder.join(format!("{stem_kind}.wav"));
        if !src_wav.is_file() {
            continue;
        }

        let dest_wav = final_dir.join(format!("{stem_kind}.wav"));
        std::fs::copy(&src_wav, &dest_wav)
            .map_err(|e| format!("Failed saving {stem_kind} stem: {e}"))?;

        let (samples, sr) = load_wav_mono(&dest_wav)?;
        if samples.is_empty() {
            continue;
        }

        let duration_secs = samples.len() as f64 / (sr.max(1) as f64);
        // More waveform peaks for full-length songs so zooming stays crisp.
        let peak_bins = ((duration_secs * 6.0).round() as usize).clamp(180, 1200);
        let peaks = compute_waveform_peaks(&samples, peak_bins);

        let raw_midi_notes = if request.detect_bpm_and_midi {
            let pct = 89.0 + ((idx as f32) / (expected.len().max(1) as f32)) * 9.0;
            match stem_kind {
                "bass" => {
                    emit_progress(app, "analyzing", pct, "Transcribing Bass stem to MIDI...", None);
                    transcribe_melodic_stem(&samples, sr, analysis_bpm, 28, 64)
                }
                "guitar" => {
                    emit_progress(app, "analyzing", pct, "Transcribing Guitar stem to MIDI...", None);
                    transcribe_melodic_stem(&samples, sr, analysis_bpm, 40, 84)
                }
                "piano" => {
                    emit_progress(app, "analyzing", pct, "Transcribing Piano stem to MIDI...", None);
                    transcribe_melodic_stem(&samples, sr, analysis_bpm, 36, 96)
                }
                "other" if request.stem_mode == StemMode::Four => {
                    emit_progress(app, "analyzing", pct, "Transcribing Melody stem to MIDI...", None);
                    transcribe_melodic_stem(&samples, sr, analysis_bpm, 48, 84)
                }
                _ => Vec::new(),
            }
        } else {
            Vec::new()
        };

        // Shift transcribed MIDI notes by -first_downbeat_sec so they stay locked to Bar 1, Beat 1
        let midi_notes: Vec<TranscribedNote> = if downbeat_offset_beats > 0.001 {
            raw_midi_notes
                .into_iter()
                .filter_map(|mut n| {
                    let end = n.start_beat + n.duration_beats - downbeat_offset_beats;
                    if end <= 0.05 {
                        return None;
                    }
                    let shifted_start = (n.start_beat - downbeat_offset_beats).max(0.0);
                    n.start_beat = shifted_start;
                    n.duration_beats = (end - shifted_start).max(0.125);
                    Some(n)
                })
                .collect()
        } else {
            raw_midi_notes
        };

        let dest_str = dest_wav.to_string_lossy().to_string();
        engine.cache_clip_samples(dest_str.clone(), Arc::new(samples), sr);

        imported_stems.push(ImportedStemClip {
            stem_kind: stem_kind.to_string(),
            name: format!("{} — {}", song_name, display_stem_name(stem_kind)),
            file_path: dest_str,
            sample_rate: sr,
            duration_secs,
            peaks,
            midi_notes,
        });
    }

    // Clean up temporary job folder (final stems live safely in `final_dir`).
    let _ = std::fs::remove_dir_all(&work_dir);

    if imported_stems.is_empty() {
        return Err("No stem audio files were produced.".to_string());
    }

    emit_progress(
        app,
        "done",
        100.0,
        format!("Imported {} stems for \"{song_name}\"!", imported_stems.len()),
        None,
    );

    Ok(ImportedSongResult {
        song_name,
        detected_bpm,
        bpm_confidence,
        detected_key,
        first_downbeat_sec,
        downbeats,
        stems: imported_stems,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_demucs_progress_extracts_percentage() {
        assert_eq!(
            parse_demucs_progress(" 42%|████      | 12.6/30.0 [00:08<00:11, 1.54seconds/s]"),
            Some(42.0)
        );
        assert_eq!(
            parse_demucs_progress("100%|██████████| 30.0/30.0 [00:19<00:00]"),
            Some(100.0)
        );
        assert_eq!(parse_demucs_progress("Loading model htdemucs..."), None);
    }

    #[test]
    fn parse_ytdlp_progress_extracts_percentage() {
        assert_eq!(
            parse_ytdlp_progress("[download]  47.3% of 4.12MiB at 1.23MiB/s ETA 00:02"),
            Some(47.3)
        );
        assert_eq!(
            parse_ytdlp_progress("[download] 100% of 4.12MiB in 00:03"),
            Some(100.0)
        );
        assert_eq!(parse_ytdlp_progress("[youtube] Extracting URL..."), None);
    }

    #[test]
    fn stem_mode_maps_to_expected_model_and_stem_names() {
        assert_eq!(StemMode::Four.demucs_model(), "htdemucs");
        assert_eq!(
            StemMode::Four.expected_stems(),
            &["drums", "bass", "vocals", "other"]
        );
        assert_eq!(StemMode::Six.demucs_model(), "htdemucs_6s");
        assert_eq!(
            StemMode::Six.expected_stems(),
            &["drums", "bass", "vocals", "guitar", "piano", "other"]
        );
    }

    #[test]
    fn sha256_matches_nist_test_vectors() {
        let mut h = Sha256::new();
        h.update(b"abc");
        assert_eq!(
            h.finalize_hex(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );

        let mut h2 = Sha256::new();
        h2.update(b"");
        assert_eq!(
            h2.finalize_hex(),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn parse_sha256sums_extracts_matching_asset_hash() {
        let sums = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa  yt-dlp\n\
                    BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB *yt-dlp.exe\n";
        assert_eq!(
            parse_sha256sums_for_file(sums, "yt-dlp.exe").as_deref(),
            Some("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb")
        );
        assert_eq!(parse_sha256sums_for_file(sums, "missing.bin"), None);
    }

    #[test]
    fn sanitize_audio_extension_uses_strict_allowlist() {
        assert_eq!(sanitize_audio_extension(Some("WAV")), "wav");
        assert_eq!(sanitize_audio_extension(Some("flac")), "flac");
        assert_eq!(sanitize_audio_extension(Some("exe")), "mp3");
        assert_eq!(sanitize_audio_extension(Some("../../evil")), "mp3");
        assert_eq!(sanitize_audio_extension(None), "mp3");
    }
}
