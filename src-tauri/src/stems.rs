//! Async Song Importer & Stem Separation backend:
//! - Accepts local `.mp3`/`.wav` files or media URLs (direct HTTP or `yt-dlp`)
//! - Normalizes audio via bundled FFmpeg sidecar into `<project_audio_dir>/imports/`
//! - Separates stems via Demucs (`htdemucs` 4-stem or `htdemucs_6s` 6-stem) with GPU->CPU fallback
//! - Streams live progress events (`song-import-progress`) and supports instant Cancel
//! - Optionally runs BPM detection and melodic stem-to-MIDI transcription
//!
//! Desktop-only CLI execution is cleanly guarded behind `#[cfg(desktop)]`.
#![cfg_attr(mobile, allow(dead_code, unused_imports))]

use crate::audio::{
    analysis::{analyze_audio_file, detect_bpm, transcribe_melodic_stem, TranscribedNote},
    clips::{compute_waveform_peaks, load_wav_mono},
    mic::project_audio_dir,
    stem_scorer::{
        render_stem_midi_preview_mono, score_stem_midi_against_wav,
        DEFAULT_SMART_HYBRID_THRESHOLD, PREVIEW_SAMPLE_RATE,
    },
    AudioEngine,
};
#[cfg(desktop)]
use crate::audio::{
    dynamics::AudioDynamicsEnvelope,
    stem_midi::{
        classify_guitar_stem_timbre, detect_drum_active_window, transcribe_bass_stem,
        transcribe_bass_stem_808, transcribe_drum_stem_hybrid, BassStemTranscription, GuitarTimbre,
    },
    studio_synth::{HARP_STUDIO_SYNTH_BANK, STUDIO_808_BASS_PROGRAM, STUDIO_TRAP_DRUMS_PROGRAM},
};
use crate::midi_import::{
    merge_drum_tracks, parse_midi_file, MidiPostProcessOptions, ParsedMidiTrack,
};
#[cfg(desktop)]
use crate::midi_import::{
    apply_installed_sfz_routing, enhance_ai_midi_tracks_with_key, fuse_hybrid_drums_with_env,
};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
    Arc, Mutex,
};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager};

#[cfg(desktop)]
use futures_util::StreamExt;
#[cfg(desktop)]
use tauri_plugin_shell::{process::CommandEvent, ShellExt};
#[cfg(desktop)]
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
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
const YOURMT3_TIMEOUT: Duration = Duration::from_secs(1800);
#[cfg(desktop)]
const ADTOF_TIMEOUT: Duration = Duration::from_secs(600);
#[cfg(desktop)]
const BASIC_PITCH_TIMEOUT: Duration = Duration::from_secs(300);
#[cfg(desktop)]
const AI_INSTALL_TIMEOUT: Duration = Duration::from_secs(1800);
#[cfg(desktop)]
const STDERR_TAIL_LINES: usize = 10;
const MIN_YOURMT3_CHECKPOINT_BYTES: u64 = 50 * 1024 * 1024;
const ADTOF_READY_MARKER: &str = "adtof_ready.marker";
pub const BASIC_PITCH_READY_MARKER: &str = "basic_pitch_ready.marker";
const PYTORCH_CUDA_INDEX_URL: &str = "https://download.pytorch.org/whl/cu128";
const TORCH_CUDA_SPEC: &str = "torch==2.7.1+cu128";
const TORCHAUDIO_CUDA_SPEC: &str = "torchaudio==2.7.1+cu128";
const TRANSFORMERS_MT3_SPEC: &str = "transformers==4.43.4";
const ADTOF_GIT_SPEC: &str = "git+https://github.com/xavriley/ADTOF-pytorch.git";

#[cfg(all(desktop, target_os = "windows"))]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub const SONG_IMPORT_PROGRESS_EVENT: &str = "song-import-progress";
pub const STEM_EXTRACT_PROGRESS_EVENT: &str = "stem-extract-progress";
pub const AI_MIDI_INSTALL_PROGRESS_EVENT: &str = "ai-midi-install-progress";

static EXTRACT_JOB_SEQ: AtomicU64 = AtomicU64::new(1);

fn next_extract_job_dir_name() -> String {
    let seq = EXTRACT_JOB_SEQ.fetch_add(1, Ordering::Relaxed);
    format!("extract-{}-{seq}", timestamp_ms())
}

/// Keeps single-stem extracted MIDI tracks from inflating to `default_volume = 92` when
/// `StemDynamicsMap` only sees the isolated stem WAV (`active_rms / mix_active == 1.0`).
fn cap_single_stem_extracted_volumes(tracks: &mut [ParsedMidiTrack]) {
    for tr in tracks.iter_mut() {
        if tr.is_drum {
            tr.default_volume = tr.default_volume.clamp(80, 88);
        } else if matches!(tr.preset.as_str(), "synth" | "strings") {
            tr.default_volume = tr.default_volume.min(82);
        } else {
            tr.default_volume = tr.default_volume.min(84);
        }
    }
}

fn default_true() -> bool {
    true
}

fn default_smart_hybrid_threshold() -> f32 {
    DEFAULT_SMART_HYBRID_THRESHOLD
}

/// Clamps a user-configured Smart Hybrid MIDI confidence threshold into `[50.0, 99.0]`,
/// falling back to `82.0` for non-finite inputs.
pub fn clamp_smart_hybrid_threshold(raw: f32) -> f32 {
    if raw.is_finite() {
        raw.clamp(50.0, 99.0)
    } else {
        DEFAULT_SMART_HYBRID_THRESHOLD
    }
}

/// Rounds a Smart Hybrid confidence score to 1 decimal place while guaranteeing that a
/// sub-threshold score (`default_to_midi == false`) never rounds up to `>= threshold`.
pub fn round_smart_hybrid_display_score(
    raw_score: f32,
    default_to_midi: bool,
    threshold: f32,
) -> f32 {
    if !raw_score.is_finite() {
        return 0.0;
    }
    let clamped = raw_score.clamp(0.0, 100.0);
    let rounded = (clamped * 10.0).round() / 10.0;
    if !default_to_midi {
        let safe_thresh = clamp_smart_hybrid_threshold(threshold);
        let max_below = (((safe_thresh * 10.0).floor() - 1.0).max(0.0)) / 10.0;
        rounded.min(max_below)
    } else {
        rounded
    }
}

/// Selects the primary editable `ParsedMidiTrack` representing a single Demucs stem in Smart Hybrid
/// mode (picking the non-empty track with the most notes, merging split bass sub-tracks back into
/// one unified bass track using the voice with longest total note duration, and always returning
/// `None` for vocals).
pub fn select_primary_stem_midi_track(
    stem_kind: &str,
    tracks: Vec<ParsedMidiTrack>,
) -> Option<ParsedMidiTrack> {
    if stem_kind.eq_ignore_ascii_case("vocals") {
        return None;
    }
    let mut non_empty: Vec<ParsedMidiTrack> = tracks
        .into_iter()
        .filter(|t| !t.notes.is_empty())
        .collect();
    if non_empty.is_empty() {
        return None;
    }
    if stem_kind.eq_ignore_ascii_case("bass") && non_empty.len() > 1 {
        let best_idx = non_empty
            .iter()
            .enumerate()
            .max_by(|(_, a), (_, b)| {
                let is_bass_voice = |t: &ParsedMidiTrack| {
                    matches!(t.program, 32..=39) || t.bank == 129 || t.sfz_instrument_id.is_some()
                };
                let ba = is_bass_voice(a);
                let bb = is_bass_voice(b);
                let da: f64 = a.notes.iter().map(|n| n.duration_beats.max(0.05)).sum();
                let db: f64 = b.notes.iter().map(|n| n.duration_beats.max(0.05)).sum();
                ba.cmp(&bb).then_with(|| da.total_cmp(&db))
            })
            .map(|(i, _)| i)
            .unwrap_or(0);
        let mut primary = non_empty.swap_remove(best_idx);
        // Strip per-subtrack CC11 Expression envelopes before merging so two independently
        // generated curves cannot silence each other's active notes on the same MIDI channel.
        primary.control_events.retain(|ev| {
            !matches!(
                ev.kind,
                crate::audio::sequencer::ControlEventKind::Cc { controller: 11, .. }
            )
        });
        for other in non_empty {
            primary.notes.extend(other.notes);
            primary.control_events.extend(
                other.control_events.into_iter().filter(|ev| {
                    !matches!(
                        ev.kind,
                        crate::audio::sequencer::ControlEventKind::Cc { controller: 11, .. }
                    )
                }),
            );
        }
        primary
            .notes
            .sort_by(|a, b| a.start_beat.total_cmp(&b.start_beat).then_with(|| a.pitch.cmp(&b.pitch)));
        primary
            .control_events
            .sort_by(|a, b| a.beat.total_cmp(&b.beat));
        // When a merged bass track carries sustained notes (>= 2.5 beats), swap short-decay
        // Picked Bass (`ampeg_decay=0.5`) to sustained Finger Bass so long bass notes ring cleanly.
        let sustained_count = primary
            .notes
            .iter()
            .filter(|n| n.duration_beats >= 2.5)
            .count();
        if sustained_count >= 2 && primary.program == 34 {
            primary.program = 33;
            primary.name = "Finger Bass".to_string();
            if primary.sfz_instrument_id.as_deref() == Some("rock-band:picked-bass") {
                primary.sfz_instrument_id = Some("rock-band:finger-bass".to_string());
            }
        }
        return Some(primary);
    }
    non_empty.into_iter().max_by_key(|t| t.notes.len())
}

/// Evaluates candidate MIDI tracks for one Smart Hybrid stem by rendering an in-memory `22_050 Hz`
/// preview buffer and scoring it against the stem's Demucs `.wav` audio.
/// Returns `(midi_match_score, default_to_midi, selected_track)`.
#[allow(clippy::too_many_arguments)]
pub fn evaluate_smart_hybrid_candidate(
    stem_kind: &str,
    ref_samples: &[f32],
    ref_sr: u32,
    bpm: f32,
    first_downbeat_sec: f64,
    threshold: f32,
    candidate_tracks: Vec<ParsedMidiTrack>,
    soundfont: Option<Arc<rustysynth::SoundFont>>,
    sfz_registry: Option<Arc<crate::audio::sfz::SfzRegistry>>,
) -> (Option<f32>, bool, Option<ParsedMidiTrack>) {
    if stem_kind.eq_ignore_ascii_case("vocals") {
        return (None, false, None);
    }
    let Some(track) = select_primary_stem_midi_track(stem_kind, candidate_tracks) else {
        return (Some(0.0), false, None);
    };
    let safe_threshold = clamp_smart_hybrid_threshold(threshold);
    let trimmed_secs = ((ref_samples.len() as f64 / ref_sr.max(1) as f64)
        - first_downbeat_sec.max(0.0))
    .max(0.5);
    let preview = render_stem_midi_preview_mono(
        &track,
        bpm,
        trimmed_secs,
        PREVIEW_SAMPLE_RATE,
        soundfont,
        sfz_registry,
    );
    let score = score_stem_midi_against_wav(
        stem_kind,
        ref_samples,
        ref_sr,
        first_downbeat_sec,
        &preview,
        PREVIEW_SAMPLE_RATE,
        &track,
        bpm,
    );
    let default_to_midi = score.should_use_midi(stem_kind, safe_threshold);
    let rounded_score =
        round_smart_hybrid_display_score(score.overall_score, default_to_midi, safe_threshold);
    (Some(rounded_score), default_to_midi, Some(track))
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum StemMode {
    Hybrid,
    Full,
    Four,
    Six,
    FullMidi,
    StemsAndMidi,
}

impl StemMode {
    pub fn demucs_model(self) -> &'static str {
        match self {
            StemMode::Full | StemMode::FullMidi => "none",
            StemMode::Four | StemMode::StemsAndMidi => "htdemucs",
            StemMode::Hybrid | StemMode::Six => "htdemucs_6s",
        }
    }

    pub fn expected_stems(self) -> &'static [&'static str] {
        match self {
            StemMode::Full => &["full"],
            StemMode::FullMidi => &[],
            StemMode::Four | StemMode::StemsAndMidi => &["drums", "bass", "vocals", "other"],
            StemMode::Hybrid | StemMode::Six => {
                &["drums", "bass", "vocals", "guitar", "piano", "other"]
            }
        }
    }

    pub fn needs_demucs(self) -> bool {
        matches!(
            self,
            StemMode::Hybrid | StemMode::Four | StemMode::Six | StemMode::StemsAndMidi
        )
    }

    pub fn uses_ai_full_midi(self) -> bool {
        matches!(self, StemMode::FullMidi | StemMode::StemsAndMidi)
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
    #[serde(default)]
    pub detect_bpm_and_midi: bool,
    /// When running AI Full MIDI transcription, boost drum recall with `ADTOF-pytorch`
    /// and split sub-bass foundation notes (`<= G2`) into a dedicated Bass track.
    #[serde(default = "default_true")]
    pub drum_and_bass_boost: bool,
    /// Enable audio-guided dynamics, sustain phrasing, drum cleanup, and studio FX mix defaults.
    #[serde(default = "default_true", alias = "autoEnhance")]
    pub auto_apply_fx: bool,
    /// Confidence threshold (`50..=99`, default `82`) above which Smart Hybrid Mode activates MIDI.
    #[serde(default = "default_smart_hybrid_threshold")]
    pub smart_hybrid_threshold: f32,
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
pub struct AiMidiInstallProgressEvent {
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub midi_match_score: Option<f32>,
    #[serde(default)]
    pub default_to_midi: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub midi_track: Option<ParsedMidiTrack>,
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
    pub midi_tracks: Vec<ParsedMidiTrack>,
    pub auto_apply_fx: bool,
    pub ai_engine_used: Option<String>,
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
    pub uv_ready: bool,
    pub cuda_gpu_name: Option<String>,
    pub yourmt3_ready: bool,
    pub adtof_ready: bool,
    pub mt3_models_dir: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtractStemMidiRequest {
    pub file_path: String,
    #[serde(default)]
    pub stem_kind: Option<String>,
    pub bpm: f32,
    #[serde(default)]
    pub detected_key: Option<String>,
    #[serde(default)]
    pub first_downbeat_sec: f64,
    #[serde(default = "default_true")]
    pub auto_apply_fx: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtractStemMidiResult {
    pub stem_kind: String,
    pub tracks: Vec<ParsedMidiTrack>,
    pub ai_engine_used: String,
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

    pub async fn cancel_async(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        let pid_opt = self.active_pid.lock().ok().and_then(|mut g| g.take());
        #[cfg(desktop)]
        if let Some(pid) = pid_opt {
            let _ = tokio::task::spawn_blocking(move || kill_process_tree(pid)).await;
        }
        #[cfg(not(desktop))]
        let _ = pid_opt;
    }
}

impl Drop for SongImportManager {
    fn drop(&mut self) {
        self.cancel();
    }
}

/// Separate cancellation & lifecycle guard for the one-click AI MIDI Engine installer
/// so Plugins tab installation can be cancelled independently of song imports.
pub struct AiMidiInstallManager {
    inner: SongImportManager,
}

impl Default for AiMidiInstallManager {
    fn default() -> Self {
        Self::new()
    }
}

impl AiMidiInstallManager {
    pub fn new() -> Self {
        Self {
            inner: SongImportManager::new(),
        }
    }

    pub fn is_cancelled(&self) -> bool {
        self.inner.is_cancelled()
    }

    pub fn reset_for_run(&self) -> Result<(), String> {
        self.inner
            .reset_for_run()
            .map_err(|_| "AI MIDI Engine installation is already in progress.".to_string())
    }

    pub fn finish_run(&self) {
        self.inner.finish_run();
    }

    pub fn set_active_pid(&self, pid: Option<u32>) {
        self.inner.set_active_pid(pid);
    }

    pub fn register_child(&self, pid: Option<u32>) -> Result<(), String> {
        self.inner
            .register_child(pid)
            .map_err(|_| "AI MIDI Engine installation cancelled.".to_string())
    }

    pub fn cancel(&self) {
        self.inner.cancel();
    }

    pub async fn cancel_async(&self) {
        self.inner.cancel_async().await;
    }
}

#[cfg(desktop)]
struct TempDirGuard {
    path: PathBuf,
    active: bool,
}

#[cfg(desktop)]
impl TempDirGuard {
    fn new(path: PathBuf) -> Self {
        Self { path, active: true }
    }

    fn disarm(&mut self) {
        self.active = false;
    }
}

#[cfg(desktop)]
impl Drop for TempDirGuard {
    fn drop(&mut self) {
        if self.active {
            let _ = std::fs::remove_dir_all(&self.path);
        }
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
pub(crate) fn kill_process_tree(pid: u32) {
    use std::os::windows::process::CommandExt;
    let _ = std::process::Command::new("taskkill")
        .args(["/PID", &pid.to_string(), "/T", "/F"])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
}

#[cfg(all(desktop, not(target_os = "windows")))]
pub(crate) fn kill_process_tree(pid: u32) {
    // Kill the entire process group first (requires `.process_group(0)` on spawn),
    // then fall back to the direct PID in case the process was not a group leader.
    let _ = std::process::Command::new("kill")
        .args(["-9", &format!("-{pid}")])
        .output();
    let _ = std::process::Command::new("kill")
        .args(["-9", &pid.to_string()])
        .output();
}

/// Runs the bundled `ffmpeg` sidecar via `.spawn()`, tracks its PID, enforces `timeout`,
/// and terminates the entire process tree on timeout so zombie `ffmpeg` processes cannot leak.
#[cfg(desktop)]
pub(crate) async fn run_ffmpeg_sidecar_with_timeout(
    app: &AppHandle,
    args: &[&str],
    timeout: Duration,
    label: &str,
) -> Result<(), String> {
    let (mut rx, child) = app
        .shell()
        .sidecar("ffmpeg")
        .map_err(|e| format!("FFmpeg sidecar unavailable: {e}"))?
        .args(args)
        .spawn()
        .map_err(|e| format!("Failed to start FFmpeg sidecar ({label}): {e}"))?;

    let child_pid = child.pid();
    let mut stderr_tail = VecDeque::with_capacity(STDERR_TAIL_LINES);
    let mut exit_code: Option<i32> = None;

    let drain_res = tokio::time::timeout(timeout, async {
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

    if drain_res.is_err() {
        kill_process_tree(child_pid);
        return Err(format!("FFmpeg {label} timed out."));
    }
    if exit_code != Some(0) {
        let stderr = join_stderr_tail(&stderr_tail);
        return Err(format!(
            "FFmpeg {label} failed: {}",
            if stderr.is_empty() {
                "Unknown FFmpeg error"
            } else {
                &stderr
            }
        ));
    }
    Ok(())
}

/// Drains a spawned reader task with a bounded 2-second grace period after child exit
/// so a detached descendant that inherited pipe handles can never deadlock the parent.
#[cfg(desktop)]
async fn join_reader_bounded<T: Default>(mut handle: tokio::task::JoinHandle<T>) -> T {
    match tokio::time::timeout(Duration::from_secs(2), &mut handle).await {
        Ok(Ok(val)) => val,
        _ => {
            handle.abort();
            T::default()
        }
    }
}

/// Encodes an input WAV into a lossless 16-bit Mono FLAC file via bundled FFmpeg
/// (~75-80% smaller than stereo Demucs WAVs while remaining bit-exact to mono 16-bit PCM).
#[cfg(desktop)]
async fn encode_mono_flac_with_ffmpeg(
    app: &AppHandle,
    src_wav: &Path,
    dest_flac: &Path,
) -> Result<(), String> {
    let src_str = src_wav.to_string_lossy().to_string();
    let dst_str = dest_flac.to_string_lossy().to_string();
    run_ffmpeg_sidecar_with_timeout(
        app,
        &[
            "-y",
            "-hide_banner",
            "-loglevel",
            "error",
            "-i",
            &src_str,
            "-vn",
            "-ac",
            "1",
            "-c:a",
            "flac",
            "-compression_level",
            "5",
            &dst_str,
        ],
        FFMPEG_NORMALIZE_TIMEOUT,
        "FLAC stem compression",
    )
    .await?;
    if !dest_flac.is_file() {
        return Err("FFmpeg did not produce a FLAC output file.".to_string());
    }
    Ok(())
}

/// Persists a stem WAV into `final_dir` as a lossless Mono FLAC (falling back to `.wav`
/// only if FFmpeg encoding fails) so stored project stems use ~75-80% less disk space.
#[cfg(desktop)]
async fn persist_stem_as_mono_flac(
    app: &AppHandle,
    src_wav: &Path,
    final_dir: &Path,
    stem_slug: &str,
) -> Result<PathBuf, String> {
    let dest_flac = final_dir.join(format!("{stem_slug}.flac"));
    if encode_mono_flac_with_ffmpeg(app, src_wav, &dest_flac)
        .await
        .is_ok()
    {
        return Ok(dest_flac);
    }
    let _ = std::fs::remove_file(&dest_flac);
    let dest_wav = final_dir.join(format!("{stem_slug}.wav"));
    std::fs::copy(src_wav, &dest_wav)
        .map_err(|e| format!("Failed saving {stem_slug} stem: {e}"))?;
    Ok(dest_wav)
}

/// Background startup sweep that removes orphaned crash/cancel artifacts
/// (`*.sf2.part`, `.staging_*`, `job-*`/`extract-*`, empty import dirs, and stale extractor files).
pub fn spawn_startup_storage_sweep(app: AppHandle) {
    let _ = std::thread::Builder::new()
        .name("harp-storage-sweep".to_string())
        .spawn(move || {
            let max_stale_age = Duration::from_secs(24 * 60 * 60);
            let is_older_than = |path: &Path, age: Duration| -> bool {
                std::fs::metadata(path)
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|mt| mt.elapsed().ok())
                    .map(|elapsed| elapsed >= age)
                    .unwrap_or(false)
            };

            // 1. Orphaned SoundFont partial downloads (`*.sf2.part`)
            if let Ok(sf_dir) = crate::soundpacks::soundfonts_dir(&app) {
                if let Ok(entries) = std::fs::read_dir(&sf_dir) {
                    for entry in entries.flatten() {
                        let p = entry.path();
                        if p.is_file()
                            && p.file_name()
                                .and_then(|n| n.to_str())
                                .is_some_and(|n| n.ends_with(".part") || n.ends_with(".tmp"))
                        {
                            let _ = std::fs::remove_file(&p);
                        }
                    }
                }
            }

            // 2. Orphaned SFZ staging directories (`.staging_*`) and `.tmp` manifests
            if let Ok((sfz_dir, _)) = crate::sfz_packs::resolve_pack_storage_dir(&app) {
                if let Ok(entries) = std::fs::read_dir(&sfz_dir) {
                    for entry in entries.flatten() {
                        let p = entry.path();
                        let Some(name) = p.file_name().and_then(|n| n.to_str()) else {
                            continue;
                        };
                        if p.is_dir() && name.starts_with(".staging_") {
                            let _ = std::fs::remove_dir_all(&p);
                        } else if p.is_file() && name.ends_with(".tmp") {
                            let _ = std::fs::remove_file(&p);
                        }
                    }
                }
            }

            // 3. Crashed temp job dirs (`job-*`, `extract-*`), empty import dirs, and stale extractor previews
            if let Ok(audio_root) = project_audio_dir(&app) {
                let imports_dir = audio_root.join("imports");
                if let Ok(entries) = std::fs::read_dir(&imports_dir) {
                    for entry in entries.flatten() {
                        let p = entry.path();
                        if !p.is_dir() {
                            continue;
                        }
                        let Some(name) = p.file_name().and_then(|n| n.to_str()) else {
                            continue;
                        };
                        let is_temp_job = name.starts_with("job-") || name.starts_with("extract-");
                        let is_empty = std::fs::read_dir(&p)
                            .map(|mut rd| rd.next().is_none())
                            .unwrap_or(false);
                        if is_temp_job || is_empty {
                            let _ = std::fs::remove_dir_all(&p);
                        }
                    }
                }
                let extractor_dir = audio_root.join("extractor");
                if let Ok(entries) = std::fs::read_dir(&extractor_dir) {
                    for entry in entries.flatten() {
                        let p = entry.path();
                        if p.is_file() && is_older_than(&p, max_stale_age) {
                            let _ = std::fs::remove_file(&p);
                        }
                    }
                }
            }
        });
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

#[cfg(desktop)]
fn emit_ai_install_progress(
    app: &AppHandle,
    stage: &str,
    percent: f32,
    message: impl Into<String>,
    log_line: Option<String>,
) {
    let payload = AiMidiInstallProgressEvent {
        stage: stage.to_string(),
        percent: percent.clamp(0.0, 100.0),
        message: message.into(),
        log_line,
    };
    let _ = app.emit(AI_MIDI_INSTALL_PROGRESS_EVENT, payload);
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

/// Read-only path resolution for `<appLocalData>/models/mt3` (does not create directories).
pub fn resolve_mt3_models_dir(app: &AppHandle) -> Option<PathBuf> {
    app.path()
        .app_local_data_dir()
        .or_else(|_| app.path().app_data_dir())
        .ok()
        .map(|base| base.join("models").join("mt3"))
}

#[cfg(desktop)]
fn ensure_mt3_models_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = resolve_mt3_models_dir(app)
        .ok_or_else(|| "Failed to resolve local AppData directory for AI MIDI models.".to_string())?;
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("Failed to create AI MIDI models directory: {e}"))?;
    Ok(dir)
}

/// Validates that a model checkpoint file is large enough (`>= 50 MB`) and begins
/// with a valid PyTorch ZIP (`PK\x03\x04`), legacy pickle (`0x80`), or safetensors header
/// so truncated, 0-byte, or HTML-error downloads are treated as corrupted.
pub fn is_valid_checkpoint_file(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    let len = meta.len();
    if len < MIN_YOURMT3_CHECKPOINT_BYTES {
        return false;
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();
    let Ok(mut file) = std::fs::File::open(path) else {
        return false;
    };
    let mut header = [0u8; 8];
    use std::io::Read;
    if file.read_exact(&mut header).is_err() {
        return false;
    }
    match ext.as_str() {
        "ckpt" | "pt" | "pth" => {
            // Modern PyTorch checkpoints are ZIP archives (`PK\x03\x04`); legacy pickle starts with 0x80.
            header.starts_with(b"PK\x03\x04") || header[0] == 0x80
        }
        "safetensors" => {
            let header_len = u64::from_le_bytes(header);
            header_len > 0 && header_len < 64 * 1024 * 1024 && header_len + 8 < len
        }
        _ => false,
    }
}

/// Recursively inspects `<models_dir>/yourmt3` (up to depth 4) for a valid checkpoint file
/// (`>= 50 MB` with valid header) so partial/corrupt downloads never falsely report "Ready".
pub fn has_yourmt3_checkpoint(models_dir: &Path) -> bool {
    fn scan(dir: &Path, depth: usize) -> bool {
        if depth == 0 {
            return false;
        }
        let Ok(entries) = std::fs::read_dir(dir) else {
            return false;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                if scan(&path, depth - 1) {
                    return true;
                }
            } else if path.is_file() && is_valid_checkpoint_file(&path) {
                return true;
            }
        }
        false
    }

    let sub = models_dir.join("yourmt3");
    if sub.is_dir() && scan(&sub, 4) {
        return true;
    }
    models_dir.is_dir() && scan(models_dir, 3)
}

#[derive(Debug, Default)]
pub struct Mt3ModelAudit {
    pub valid_checkpoints: Vec<(PathBuf, u64)>,
    pub removed_corrupted: Vec<String>,
    pub adtof_marker_present: bool,
}

/// Scans `<models_dir>` for existing checkpoints and deletes any partial (`.incomplete`,
/// `.tmp`, `.part`) or corrupted model files so the installer automatically replaces them.
pub fn audit_and_clean_mt3_models(models_dir: &Path) -> Mt3ModelAudit {
    fn walk(dir: &Path, depth: usize, out: &mut Mt3ModelAudit) {
        if depth == 0 {
            return;
        }
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            // Skip active temp probe directories
            if path.is_dir() {
                if !name.starts_with(".install-probe-") {
                    walk(&path, depth - 1, out);
                }
                continue;
            }
            if !path.is_file() {
                continue;
            }
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.to_ascii_lowercase())
                .unwrap_or_default();

            if matches!(ext.as_str(), "incomplete" | "tmp" | "part") {
                if std::fs::remove_file(&path).is_ok() {
                    out.removed_corrupted.push(format!("{name} (incomplete download)"));
                }
            } else if matches!(ext.as_str(), "ckpt" | "pt" | "pth" | "safetensors") {
                let size_bytes = entry.metadata().map(|m| m.len()).unwrap_or(0);
                if is_valid_checkpoint_file(&path) {
                    out.valid_checkpoints.push((path, size_bytes));
                } else if std::fs::remove_file(&path).is_ok() {
                    let mb = size_bytes as f64 / (1024.0 * 1024.0);
                    out.removed_corrupted
                        .push(format!("{name} ({mb:.1} MB, invalid/corrupted)"));
                }
            }
        }
    }

    let mut audit = Mt3ModelAudit {
        adtof_marker_present: has_adtof_marker(models_dir),
        ..Default::default()
    };
    if models_dir.is_dir() {
        walk(models_dir, 5, &mut audit);
    }
    audit
}

#[cfg(desktop)]
fn purge_yourmt3_checkpoints(models_dir: &Path) -> usize {
    let mut removed = 0usize;
    let sub = models_dir.join("yourmt3");
    if sub.is_dir() && std::fs::remove_dir_all(&sub).is_ok() {
        removed += 1;
    }
    if let Ok(entries) = std::fs::read_dir(models_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file() {
                let ext = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.to_ascii_lowercase())
                    .unwrap_or_default();
                if matches!(ext.as_str(), "ckpt" | "pt" | "pth" | "safetensors" | "incomplete" | "tmp" | "part")
                    && std::fs::remove_file(&path).is_ok()
                {
                    removed += 1;
                }
            }
        }
    }
    removed
}

/// Streams a child process pipe chunk-by-chunk and yields every line immediately upon
/// encountering EITHER `\n` (uvx/Python logs) OR `\r` (tqdm/HuggingFace progress bars).
#[cfg(desktop)]
async fn stream_process_lines<R, F>(mut reader: R, mut on_line: F)
where
    R: AsyncRead + Unpin,
    F: FnMut(String),
{
    let mut chunk = [0u8; 1024];
    let mut pending = Vec::with_capacity(256);
    while let Ok(n) = reader.read(&mut chunk).await {
        if n == 0 {
            break;
        }
        for &b in &chunk[..n] {
            if b == b'\n' || b == b'\r' {
                if !pending.is_empty() {
                    let line = String::from_utf8_lossy(&pending).trim().to_string();
                    pending.clear();
                    if !line.is_empty() {
                        on_line(line);
                    }
                }
            } else {
                pending.push(b);
                // Prevent unbounded growth on giant non-newline blobs
                if pending.len() >= 4096 {
                    let line = String::from_utf8_lossy(&pending).trim().to_string();
                    pending.clear();
                    if !line.is_empty() {
                        on_line(line);
                    }
                }
            }
        }
    }
    if !pending.is_empty() {
        let line = String::from_utf8_lossy(&pending).trim().to_string();
        if !line.is_empty() {
            on_line(line);
        }
    }
}

/// Maps `uvx` / HuggingFace / PyTorch log lines to a monotonic install progress percentage
/// and human-readable status message.
#[cfg(desktop)]
fn infer_yourmt3_install_status(
    line: &str,
    progress: ProgressRange,
    current_pct: f32,
) -> (f32, &'static str, String) {
    let lower = line.to_ascii_lowercase();
    if let Some(pct) = parse_demucs_progress(line) {
        let mapped = progress.base + progress.span * (0.45 + 0.50 * (pct / 100.0));
        return (
            mapped.max(current_pct),
            "downloading",
            format!("Downloading YourMT3+ model ({pct:.0}%)..."),
        );
    }
    if lower.starts_with("resolved ") || lower.contains("resolving") {
        return (
            (progress.base + progress.span * 0.14).max(current_pct),
            "installing",
            "Resolved Python packages — downloading dependencies...".to_string(),
        );
    }
    if lower.starts_with("downloading ")
        || lower.starts_with("downloaded ")
        || lower.contains("fetching ")
    {
        let next = (current_pct + 1.0).min(progress.base + progress.span * 0.48);
        return (
            next.max(progress.base + progress.span * 0.18),
            "downloading",
            format!(
                "Downloading packages ({})...",
                line.chars().take(48).collect::<String>()
            ),
        );
    }
    if lower.starts_with("prepared ") || lower.starts_with("built ") || lower.starts_with("installed ") {
        return (
            (progress.base + progress.span * 0.52).max(current_pct),
            "installing",
            "Python environment ready — loading YourMT3+ model...".to_string(),
        );
    }
    if lower.contains("checkpoint") || lower.contains("loading") || lower.contains("cuda") {
        return (
            (progress.base + progress.span * 0.78).max(current_pct),
            "verifying",
            "Loading YourMT3+ checkpoint & running verification...".to_string(),
        );
    }
    let nudged = (current_pct + 0.4).min(progress.base + progress.span * 0.92);
    (
        nudged,
        "installing",
        "Setting up YourMT3+ Python environment & model...".to_string(),
    )
}

/// Formats a byte count into a human-readable KB / MB / GB string.
pub fn format_byte_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

/// Current epoch timestamp in milliseconds as `u64` for lock-free atomic tracking.
#[cfg(desktop)]
fn now_epoch_ms_u64() -> u64 {
    timestamp_ms().min(u64::MAX as u128) as u64
}

/// Formats an elapsed duration as `45s` or `2m 15s`.
fn format_elapsed_short(elapsed: Duration) -> String {
    let secs = elapsed.as_secs();
    if secs < 60 {
        format!("{secs}s")
    } else {
        format!("{}m {:02}s", secs / 60, secs % 60)
    }
}

/// Atomically raises a shared progress percentage (stored as `f32::to_bits`) without
/// ever stepping backward across concurrent stdout, stderr, and heartbeat tasks.
fn atomic_max_pct(slot: &AtomicU32, candidate: f32) -> f32 {
    let mut cur_bits = slot.load(Ordering::Relaxed);
    loop {
        let cur = f32::from_bits(cur_bits);
        let next = cur.max(candidate);
        let next_bits = next.to_bits();
        if next_bits == cur_bits {
            return cur;
        }
        match slot.compare_exchange_weak(cur_bits, next_bits, Ordering::Relaxed, Ordering::Relaxed)
        {
            Ok(_) => return next,
            Err(observed) => cur_bits = observed,
        }
    }
}

/// Resolves the active `uv` cache directory (`UV_CACHE_DIR` if set, otherwise the
/// platform default `%LOCALAPPDATA%\uv\cache` on Windows / `~/Library/Caches/uv` on macOS /
/// `$XDG_CACHE_HOME/uv` or `~/.cache/uv` on Linux).
#[cfg(desktop)]
fn resolve_uv_cache_dir() -> Option<PathBuf> {
    if let Ok(custom) = std::env::var("UV_CACHE_DIR") {
        let trimmed = custom.trim();
        if !trimmed.is_empty() {
            return Some(PathBuf::from(trimmed));
        }
    }
    #[cfg(target_os = "windows")]
    {
        std::env::var("LOCALAPPDATA")
            .ok()
            .filter(|v| !v.trim().is_empty())
            .map(|local| PathBuf::from(local).join("uv").join("cache"))
    }
    #[cfg(target_os = "macos")]
    {
        std::env::var("HOME")
            .ok()
            .filter(|v| !v.trim().is_empty())
            .map(|home| PathBuf::from(home).join("Library").join("Caches").join("uv"))
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Ok(xdg) = std::env::var("XDG_CACHE_HOME") {
            let trimmed = xdg.trim();
            if !trimmed.is_empty() {
                return Some(PathBuf::from(trimmed).join("uv"));
            }
        }
        std::env::var("HOME")
            .ok()
            .filter(|v| !v.trim().is_empty())
            .map(|home| PathBuf::from(home).join(".cache").join("uv"))
    }
}

/// Iterative directory size walk that tolerates transient files being written/renamed
/// mid-download (e.g. `uv` extracting multi-GB PyTorch wheels).
fn dir_size_bytes(root: &Path) -> u64 {
    if !root.exists() {
        return 0;
    }
    let mut total: u64 = 0;
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_file() {
                if let Ok(meta) = entry.metadata() {
                    total = total.saturating_add(meta.len());
                }
            } else if ft.is_dir() {
                stack.push(entry.path());
            }
        }
    }
    total
}

/// Spawns a background heartbeat during AI MIDI Engine installation that polls the active
/// `uv` cache and `models_dir` size whenever `uvx` stdout/stderr has been silent for >= 5s.
/// Keeps the Install Log and progress bar alive while multi-GB PyTorch CUDA wheels download.
#[cfg(desktop)]
fn spawn_install_heartbeat(
    app: AppHandle,
    models_dir: PathBuf,
    label: String,
    max_pct: f32,
    shared_pct: Arc<AtomicU32>,
    last_output_ms: Arc<AtomicU64>,
) -> tokio::task::JoinHandle<()> {
    let uv_cache_dir = resolve_uv_cache_dir();
    tokio::spawn(async move {
        let started_at = Instant::now();
        let baseline_uv = uv_cache_dir.clone();
        let baseline_models = models_dir.clone();
        let (base_uv_bytes, base_model_bytes) = tokio::task::spawn_blocking(move || {
            let uv = baseline_uv.as_deref().map(dir_size_bytes).unwrap_or(0);
            let mdl = dir_size_bytes(&baseline_models);
            (uv, mdl)
        })
        .await
        .unwrap_or((0, 0));

        let mut prev_total = base_uv_bytes.saturating_add(base_model_bytes);
        let mut prev_sample_at = Instant::now();
        let mut idle_ticks: u32 = 0;

        let mut ticker = tokio::time::interval(Duration::from_secs(5));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        // Consume the immediate first tick so we wait 5s before the first check.
        ticker.tick().await;

        loop {
            ticker.tick().await;
            let now_ms = now_epoch_ms_u64();
            let last_ms = last_output_ms.load(Ordering::Relaxed);
            if now_ms.saturating_sub(last_ms) < 5_000 {
                idle_ticks = 0;
                continue;
            }

            let uv_dir_clone = uv_cache_dir.clone();
            let models_dir_clone = models_dir.clone();
            let (uv_bytes, model_bytes) = tokio::task::spawn_blocking(move || {
                let uv = uv_dir_clone.as_deref().map(dir_size_bytes).unwrap_or(0);
                let mdl = dir_size_bytes(&models_dir_clone);
                (uv, mdl)
            })
            .await
            .unwrap_or((base_uv_bytes, base_model_bytes));

            let sample_now = Instant::now();
            let dt_secs = sample_now
                .duration_since(prev_sample_at)
                .as_secs_f64()
                .max(0.5);
            let total_now = uv_bytes.saturating_add(model_bytes);
            let base_total = base_uv_bytes.saturating_add(base_model_bytes);
            let session_delta = total_now.saturating_sub(base_total);
            let step_delta = total_now.saturating_sub(prev_total);

            prev_total = total_now;
            prev_sample_at = sample_now;

            let uv_fmt = format_byte_size(uv_bytes);
            let model_fmt = format_byte_size(model_bytes);

            if step_delta > 0 {
                idle_ticks = 0;
                let mb_per_sec = (step_delta as f64) / (1024.0 * 1024.0) / dt_secs;
                let cur = f32::from_bits(shared_pct.load(Ordering::Relaxed));
                let nudged = atomic_max_pct(&shared_pct, (cur + 0.6).min(max_pct));
                let delta_fmt = format_byte_size(session_delta);
                let msg = format!(
                    "{label} ({delta_fmt} downloaded, {mb_per_sec:.1} MB/s)..."
                );
                let log = format!(
                    "[heartbeat] Active download/extract: +{delta_fmt} ({mb_per_sec:.1} MB/s) — uv cache: {uv_fmt}, models: {model_fmt}"
                );
                emit_ai_install_progress(&app, "downloading", nudged, msg, Some(log));
            } else {
                idle_ticks = idle_ticks.saturating_add(1);
                // Emit every ~10s when disk size is steady (e.g. unpacking wheels / loading CUDA)
                if idle_ticks % 2 == 1 {
                    let cur = f32::from_bits(shared_pct.load(Ordering::Relaxed));
                    let elapsed_fmt = format_elapsed_short(started_at.elapsed());
                    let msg = format!(
                        "{label} — unpacking / initializing ({uv_fmt} cached)..."
                    );
                    let log = format!(
                        "[heartbeat] Still working ({elapsed_fmt} elapsed) — uv cache: {uv_fmt}, models: {model_fmt}"
                    );
                    emit_ai_install_progress(&app, "installing", cur, msg, Some(log));
                }
            }
        }
    })
}

pub fn has_adtof_marker(models_dir: &Path) -> bool {
    models_dir.join(ADTOF_READY_MARKER).is_file()
}

pub fn has_basic_pitch_marker(models_dir: &Path) -> bool {
    models_dir.join(BASIC_PITCH_READY_MARKER).is_file()
}

/// Builds deterministic `uvx` arguments for Spotify `Basic Pitch` (ONNX runtime).
/// Pins Python 3.11 + `numpy<2` + `setuptools<81` for Windows TensorFlow/resampy wheel compatibility.
pub fn build_basic_pitch_uvx_args() -> Vec<String> {
    vec![
        "--python".to_string(),
        "3.11".to_string(),
        "--with".to_string(),
        "numpy<2".to_string(),
        "--with".to_string(),
        "setuptools<81".to_string(),
        "--with".to_string(),
        "onnxruntime".to_string(),
        "basic-pitch".to_string(),
    ]
}

/// Builds deterministic `uvx` arguments for `YourMT3+` (`mt3-infer[torch]`).
/// Always pins Python 3.12 and `transformers==4.43.4` (required by `mt3-infer` T5Stack).
/// When `use_cuda` is true, pins PyTorch 2.7.1+cu128 with `unsafe-best-match` so NVIDIA
/// Blackwell/Ada/Ampere GPUs run at full speed instead of silently pulling CPU wheels.
pub fn build_yourmt3_uvx_args(use_cuda: bool) -> Vec<String> {
    let mut args = vec!["--python".to_string(), "3.12".to_string()];
    if use_cuda {
        args.extend([
            "--index-strategy".to_string(),
            "unsafe-best-match".to_string(),
            "--extra-index-url".to_string(),
            PYTORCH_CUDA_INDEX_URL.to_string(),
            "--with".to_string(),
            TORCH_CUDA_SPEC.to_string(),
            "--with".to_string(),
            TORCHAUDIO_CUDA_SPEC.to_string(),
        ]);
    }
    args.extend([
        "--with".to_string(),
        TRANSFORMERS_MT3_SPEC.to_string(),
        "--from".to_string(),
        "mt3-infer[torch]".to_string(),
    ]);
    args
}

/// Builds deterministic `uvx` arguments for `ADTOF-pytorch` neural drum transcription.
pub fn build_adtof_uvx_args() -> Vec<String> {
    vec![
        "--python".to_string(),
        "3.12".to_string(),
        "--with".to_string(),
        ADTOF_GIT_SPEC.to_string(),
        "python".to_string(),
        "-c".to_string(),
        "import adtof_pytorch, sys; adtof_pytorch.transcribe_to_midi(sys.argv[1], sys.argv[2])"
            .to_string(),
    ]
}

#[cfg(desktop)]
fn run_probe_command_with_timeout(
    program: &str,
    args: &[&str],
    timeout: Duration,
) -> Option<std::process::Output> {
    let mut cmd = std::process::Command::new(program);
    cmd.args(args)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null());
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = cmd.spawn().ok()?;
    let pid = child.id();
    let deadline = std::time::Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return child.wait_with_output().ok(),
            Ok(None) => {
                if std::time::Instant::now() >= deadline {
                    kill_process_tree(pid);
                    let _ = child.wait();
                    return None;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(_) => {
                kill_process_tree(pid);
                let _ = child.wait();
                return None;
            }
        }
    }
}

#[cfg(desktop)]
pub fn detect_cuda_gpu() -> Option<String> {
    let output = run_probe_command_with_timeout(
        "nvidia-smi",
        &["--query-gpu=name", "--format=csv,noheader"],
        Duration::from_secs(5),
    )?;
    if !output.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    stdout
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(|s| s.to_string())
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
    run_probe_command_with_timeout(program, args, Duration::from_secs(5))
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
    run_ffmpeg_sidecar_with_timeout(app, &["-version"], Duration::from_secs(5), "version probe")
        .await
        .is_ok()
}

pub async fn check_song_import_tools(app: AppHandle) -> SongImportToolsStatus {
    #[cfg(desktop)]
    {
        let ffmpeg_ready = probe_ffmpeg_ready(&app).await;
        let app_clone = app.clone();
        let (ytdlp, demucs, uv_ready, cuda_gpu_name, models_dir) =
            tokio::task::spawn_blocking(move || {
                let ytdlp = resolve_ytdlp(&app_clone);
                let demucs = resolve_demucs_runner();
                let uv_ready = which_exists("uvx", &["--version"]);
                let cuda_gpu_name = detect_cuda_gpu();
                let models_dir = resolve_mt3_models_dir(&app_clone).unwrap_or_default();
                (
                    ytdlp,
                    demucs,
                    uv_ready,
                    cuda_gpu_name,
                    models_dir,
                )
            })
            .await
            .unwrap_or((None, None, false, None, PathBuf::new()));

        let yourmt3_ready = uv_ready && has_yourmt3_checkpoint(&models_dir);
        let adtof_ready = uv_ready && has_adtof_marker(&models_dir);
        let basic_pitch_ready = uv_ready && has_basic_pitch_marker(&models_dir);

        SongImportToolsStatus {
            ffmpeg_ready,
            ytdlp_ready: ytdlp.is_some(),
            ytdlp_source: ytdlp.map(|(_, src)| src),
            demucs_ready: demucs.is_some(),
            demucs_source: demucs.map(|r| r.source_label()),
            basic_pitch_ready,
            uv_ready,
            cuda_gpu_name,
            yourmt3_ready,
            adtof_ready,
            mt3_models_dir: models_dir.to_string_lossy().to_string(),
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
            uv_ready: false,
            cuda_gpu_name: None,
            yourmt3_ready: false,
            adtof_ready: false,
            mt3_models_dir: String::new(),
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
    .stderr(std::process::Stdio::piped())
    .kill_on_drop(true);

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
            stream_process_lines(err, |line| {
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
            })
            .await;
        }
        join_stderr_tail(&tail)
    });

    let app_out = app.clone();
    let stdout_task = tokio::spawn(async move {
        let mut detected_title: Option<String> = None;
        let mut downloaded_path: Option<PathBuf> = None;
        if let Some(out) = stdout {
            stream_process_lines(out, |line| {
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
            })
            .await;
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
            stdout_task.abort();
            stderr_task.abort();
            let _ = tokio::time::timeout(Duration::from_secs(2), child.wait()).await;
            return Err("yt-dlp timed out while downloading audio.".to_string());
        }
    };

    let (detected_title, downloaded_path) = join_reader_bounded(stdout_task).await;
    let stderr_tail = join_reader_bounded(stderr_task).await;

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
#[derive(Clone, Copy)]
struct ProgressRange {
    base: f32,
    span: f32,
}

#[cfg(desktop)]
struct DemucsRunOptions<'a> {
    runner: &'a DemucsRunner,
    model: &'a str,
    input_wav: &'a Path,
    out_dir: &'a Path,
    force_cpu: bool,
    use_cuda_wheels: bool,
    progress: ProgressRange,
}

#[cfg(desktop)]
struct YourMt3RunOptions<'a> {
    input_wav: &'a Path,
    output_mid: &'a Path,
    models_dir: &'a Path,
    progress: ProgressRange,
    event_channel: &'a str,
}

#[cfg(desktop)]
struct AiMidiPipelineOptions<'a> {
    mix_wav: &'a Path,
    adtof_source_wav: &'a Path,
    work_dir: &'a Path,
    final_dir: &'a Path,
    pre_separated_stems_dir: Option<&'a Path>,
    analysis_bpm: f32,
    detected_key: Option<&'a str>,
    first_downbeat_sec: f64,
    drum_and_bass_boost: bool,
    auto_enhance: bool,
    progress: ProgressRange,
}

#[cfg(desktop)]
async fn invoke_demucs_once(
    app: &AppHandle,
    manager: &SongImportManager,
    opts: &DemucsRunOptions<'_>,
) -> Result<(), String> {
    let mut cmd = match opts.runner {
        DemucsRunner::Direct => Command::new("demucs"),
        DemucsRunner::Uvx => {
            let mut c = Command::new("uvx");
            // `demucs` omits `numpy` from its package metadata on newer PyTorch
            // wheels and needs `soundfile` for reliable WAV saving on Windows.
            if opts.use_cuda_wheels && !opts.force_cpu {
                c.args([
                    "--python",
                    "3.12",
                    "--index-strategy",
                    "unsafe-best-match",
                    "--extra-index-url",
                    PYTORCH_CUDA_INDEX_URL,
                    "--with",
                    TORCH_CUDA_SPEC,
                    "--with",
                    TORCHAUDIO_CUDA_SPEC,
                ]);
            }
            c.args([
                "--with",
                "numpy",
                "--with",
                "soundfile",
                "--from",
                "demucs",
                "demucs",
            ]);
            c
        }
        DemucsRunner::PythonModule(py) => {
            let mut c = Command::new(py);
            c.args(["-m", "demucs"]);
            c
        }
    };

    cmd.args(["-n", opts.model, "-o", &opts.out_dir.to_string_lossy()]);
    if opts.force_cpu {
        cmd.args(["-d", "cpu"]);
    }
    cmd.arg(opts.input_wav.to_string_lossy().as_ref())
        .env("PYTHONUTF8", "1")
        .env("PYTHONIOENCODING", "utf-8")
        .env("HF_HUB_DISABLE_SYMLINKS_WARNING", "1")
        // Discard stdout so Demucs/PyTorch cannot deadlock on an unread pipe buffer.
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);

    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);
    #[cfg(unix)]
    cmd.process_group(0);

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed to start Demucs ({}): {e}", opts.runner.source_label()))?;
    let child_pid = child.id();
    manager.register_child(child_pid)?;

    let stderr = child.stderr.take();
    let app_err = app.clone();
    let progress = opts.progress;
    let stderr_task = tokio::spawn(async move {
        let mut tail = VecDeque::with_capacity(STDERR_TAIL_LINES);
        if let Some(err) = stderr {
            stream_process_lines(err, |trimmed| {
                push_stderr_tail(&mut tail, trimmed.clone());
                if let Some(pct) = parse_demucs_progress(&trimmed) {
                    let overall = progress.base + (pct / 100.0) * progress.span;
                    emit_progress(
                        &app_err,
                        "separating",
                        overall,
                        format!("Separating stems ({pct:.0}%)..."),
                        Some(trimmed),
                    );
                } else {
                    emit_progress(
                        &app_err,
                        "separating",
                        progress.base + progress.span * 0.1,
                        "Separating stems with Demucs...",
                        Some(trimmed),
                    );
                }
            })
            .await;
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
            stderr_task.abort();
            let _ = tokio::time::timeout(Duration::from_secs(2), child.wait()).await;
            return Err("Demucs stem separation timed out.".to_string());
        }
    };
    let stderr_tail = join_reader_bounded(stderr_task).await;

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

#[cfg(desktop)]
async fn invoke_yourmt3_once(
    app: &AppHandle,
    manager: &SongImportManager,
    opts: &YourMt3RunOptions<'_>,
    use_cuda: bool,
) -> Result<(), String> {
    let device = if use_cuda { "cuda" } else { "cpu" };
    let mut cmd = Command::new("uvx");
    cmd.args(build_yourmt3_uvx_args(use_cuda))
        .args([
            "mt3-infer",
            "transcribe",
            &opts.input_wav.to_string_lossy(),
            "-m",
            "yourmt3",
            "-d",
            device,
            "-o",
            &opts.output_mid.to_string_lossy(),
        ])
        .env("MT3_CHECKPOINT_DIR", opts.models_dir)
        .env("HF_HUB_DISABLE_SYMLINKS_WARNING", "1")
        .env("PYTHONUTF8", "1")
        .env("PYTHONIOENCODING", "utf-8")
        .env("PYTHONUNBUFFERED", "1")
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);

    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);
    #[cfg(unix)]
    cmd.process_group(0);

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed to start YourMT3+ via uvx: {e}"))?;
    let child_pid = child.id();
    manager.register_child(child_pid)?;

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let is_install = opts.event_channel == AI_MIDI_INSTALL_PROGRESS_EVENT;
    let progress = opts.progress;
    let shared_pct = Arc::new(AtomicU32::new(progress.base.to_bits()));
    let last_output_ms = Arc::new(AtomicU64::new(now_epoch_ms_u64()));

    let heartbeat_task = if is_install {
        let label = if use_cuda {
            "Downloading CUDA PyTorch & YourMT3+ packages".to_string()
        } else {
            "Downloading PyTorch & YourMT3+ packages".to_string()
        };
        Some(spawn_install_heartbeat(
            app.clone(),
            opts.models_dir.to_path_buf(),
            label,
            progress.base + progress.span * 0.46,
            Arc::clone(&shared_pct),
            Arc::clone(&last_output_ms),
        ))
    } else {
        None
    };

    let app_out = app.clone();
    let shared_pct_out = Arc::clone(&shared_pct);
    let last_out_ms = Arc::clone(&last_output_ms);
    let stdout_task = tokio::spawn(async move {
        if let Some(out) = stdout {
            stream_process_lines(out, |line| {
                last_out_ms.store(now_epoch_ms_u64(), Ordering::Relaxed);
                if is_install {
                    let cur = f32::from_bits(shared_pct_out.load(Ordering::Relaxed));
                    let (next_pct, stage, msg) =
                        infer_yourmt3_install_status(&line, progress, cur);
                    let pct = atomic_max_pct(&shared_pct_out, next_pct);
                    emit_ai_install_progress(&app_out, stage, pct, msg, Some(line));
                } else {
                    let pct = atomic_max_pct(&shared_pct_out, progress.base + progress.span * 0.25);
                    emit_progress(
                        &app_out,
                        "transcribing",
                        pct,
                        format!(
                            "Transcribing full multi-instrument MIDI ({})...",
                            if use_cuda { "CUDA GPU" } else { "CPU" }
                        ),
                        Some(line),
                    );
                }
            })
            .await;
        }
    });

    let app_err = app.clone();
    let shared_pct_err = Arc::clone(&shared_pct);
    let last_err_ms = Arc::clone(&last_output_ms);
    let stderr_task = tokio::spawn(async move {
        let mut tail = VecDeque::with_capacity(STDERR_TAIL_LINES);
        if let Some(err) = stderr {
            stream_process_lines(err, |trimmed| {
                last_err_ms.store(now_epoch_ms_u64(), Ordering::Relaxed);
                push_stderr_tail(&mut tail, trimmed.clone());
                if is_install {
                    let cur = f32::from_bits(shared_pct_err.load(Ordering::Relaxed));
                    let (next_pct, stage, msg) =
                        infer_yourmt3_install_status(&trimmed, progress, cur);
                    let pct = atomic_max_pct(&shared_pct_err, next_pct);
                    emit_ai_install_progress(&app_err, stage, pct, msg, Some(trimmed));
                } else if let Some(pct) = parse_demucs_progress(&trimmed) {
                    let overall = progress.base + (pct / 100.0) * progress.span;
                    let monotonic = atomic_max_pct(&shared_pct_err, overall);
                    emit_progress(
                        &app_err,
                        "transcribing",
                        monotonic,
                        format!(
                            "Transcribing full MIDI ({pct:.0}% • {})...",
                            if use_cuda { "GPU" } else { "CPU" }
                        ),
                        Some(trimmed),
                    );
                } else {
                    let monotonic =
                        atomic_max_pct(&shared_pct_err, progress.base + progress.span * 0.15);
                    emit_progress(
                        &app_err,
                        "transcribing",
                        monotonic,
                        format!(
                            "Transcribing full multi-instrument MIDI ({})...",
                            if use_cuda { "CUDA GPU" } else { "CPU" }
                        ),
                        Some(trimmed),
                    );
                }
            })
            .await;
        }
        join_stderr_tail(&tail)
    });

    let timeout = if is_install {
        AI_INSTALL_TIMEOUT
    } else {
        YOURMT3_TIMEOUT
    };
    let status = match tokio::time::timeout(timeout, child.wait()).await {
        Ok(res) => {
            if let Some(hb) = heartbeat_task {
                hb.abort();
            }
            manager.set_active_pid(None);
            res.map_err(|e| format!("YourMT3+ process failed: {e}"))?
        }
        Err(_) => {
            if let Some(hb) = heartbeat_task {
                hb.abort();
            }
            manager.set_active_pid(None);
            if let Some(pid) = child_pid {
                kill_process_tree(pid);
            }
            stdout_task.abort();
            stderr_task.abort();
            let _ = tokio::time::timeout(Duration::from_secs(2), child.wait()).await;
            return Err("YourMT3+ MIDI transcription timed out.".to_string());
        }
    };

    join_reader_bounded(stdout_task).await;
    let stderr_tail = join_reader_bounded(stderr_task).await;

    if manager.is_cancelled() {
        return Err(if is_install {
            "AI MIDI Engine installation cancelled.".to_string()
        } else {
            "Import cancelled.".to_string()
        });
    }
    if !status.success() {
        return Err(if stderr_tail.is_empty() {
            "YourMT3+ exited with a non-zero status.".to_string()
        } else {
            stderr_tail
        });
    }
    if !opts.output_mid.is_file() {
        return Err("YourMT3+ finished without creating an output MIDI file.".to_string());
    }
    Ok(())
}

/// Runs `YourMT3+` with automatic NVIDIA CUDA acceleration and transparent CPU fallback.
/// Returns `Ok(used_cuda)` on success.
#[cfg(desktop)]
async fn run_yourmt3_transcribe(
    app: &AppHandle,
    manager: &SongImportManager,
    opts: &YourMt3RunOptions<'_>,
) -> Result<bool, String> {
    let gpu = tokio::task::spawn_blocking(detect_cuda_gpu)
        .await
        .ok()
        .flatten();
    let is_install = opts.event_channel == AI_MIDI_INSTALL_PROGRESS_EVENT;

    if let Some(gpu_name) = gpu {
        let msg = if is_install {
            format!("Installing YourMT3+ with CUDA GPU ({gpu_name})...")
        } else {
            format!("Transcribing full MIDI with YourMT3+ on {gpu_name}...")
        };
        if is_install {
            emit_ai_install_progress(app, "installing", opts.progress.base, msg, None);
        } else {
            emit_progress(app, "transcribing", opts.progress.base, msg, None);
        }

        match invoke_yourmt3_once(app, manager, opts, true).await {
            Ok(()) => return Ok(true),
            Err(cuda_err) => {
                if manager.is_cancelled() {
                    return Err(cuda_err);
                }
                let fallback_msg = "CUDA acceleration failed — retrying YourMT3+ on CPU...";
                if is_install {
                    emit_ai_install_progress(
                        app,
                        "installing",
                        opts.progress.base + 2.0,
                        fallback_msg,
                        Some(cuda_err),
                    );
                } else {
                    emit_progress(
                        app,
                        "transcribing",
                        opts.progress.base + 2.0,
                        fallback_msg,
                        Some(cuda_err),
                    );
                }
            }
        }
    } else {
        let msg = if is_install {
            "No NVIDIA GPU detected — installing YourMT3+ (CPU mode)..."
        } else {
            "Transcribing full MIDI with YourMT3+ (CPU mode)..."
        };
        if is_install {
            emit_ai_install_progress(app, "installing", opts.progress.base, msg, None);
        } else {
            emit_progress(app, "transcribing", opts.progress.base, msg, None);
        }
    }

    invoke_yourmt3_once(app, manager, opts, false).await?;
    Ok(false)
}

#[cfg(desktop)]
async fn await_child_with_timeout(
    child: &mut tokio::process::Child,
    timeout: Duration,
    out_task: tokio::task::JoinHandle<()>,
    err_task: tokio::task::JoinHandle<()>,
) -> Result<std::process::ExitStatus, String> {
    let child_pid = child.id();
    let wait_res = tokio::time::timeout(timeout, child.wait()).await;
    match wait_res {
        Ok(Ok(st)) => {
            join_reader_bounded(out_task).await;
            join_reader_bounded(err_task).await;
            Ok(st)
        }
        Ok(Err(e)) => {
            out_task.abort();
            err_task.abort();
            Err(format!("Basic Pitch process error: {e}"))
        }
        Err(_) => {
            if let Some(pid) = child_pid {
                kill_process_tree(pid);
            } else {
                let _ = child.kill().await;
            }
            out_task.abort();
            err_task.abort();
            let _ = tokio::time::timeout(Duration::from_secs(2), child.wait()).await;
            Err("Basic Pitch timed out".to_string())
        }
    }
}

#[cfg(desktop)]
#[allow(clippy::too_many_arguments)]
async fn invoke_basic_pitch_guitar(
    app: &AppHandle,
    manager: &SongImportManager,
    input_wav: &Path,
    output_mid: &Path,
    models_dir: &Path,
    bpm: f32,
    progress_pct: f32,
    event_channel: &str,
) -> Result<(), String> {
    let bp_out_dir = output_mid
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join(format!("bp_out_{}", timestamp_ms()));
    std::fs::create_dir_all(&bp_out_dir).map_err(|e| e.to_string())?;
    let _bp_out_guard = TempDirGuard::new(bp_out_dir.clone());

    let is_install = event_channel == AI_MIDI_INSTALL_PROGRESS_EVENT;
    let mut cmd = Command::new("uvx");
    cmd.args(build_basic_pitch_uvx_args())
        .arg("--model-serialization")
        .arg("onnx")
        .arg("--save-midi")
        .arg("--midi-tempo")
        .arg(format!("{:.2}", bpm.clamp(40.0, 240.0)))
        .arg(bp_out_dir.to_string_lossy().as_ref())
        .arg(input_wav.to_string_lossy().as_ref())
        .env("PYTHONUTF8", "1")
        .env("PYTHONIOENCODING", "utf-8")
        .env("PYTHONUNBUFFERED", "1")
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);

    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);
    #[cfg(unix)]
    cmd.process_group(0);

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed to start Basic Pitch via uvx: {e}"))?;
    let child_pid = child.id();
    manager.register_child(child_pid)?;

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let shared_pct = Arc::new(AtomicU32::new(progress_pct.to_bits()));
    let last_output_ms = Arc::new(AtomicU64::new(now_epoch_ms_u64()));

    let heartbeat_task = if is_install {
        Some(spawn_install_heartbeat(
            app.clone(),
            models_dir.to_path_buf(),
            "Downloading Basic Pitch ONNX guitar engine".to_string(),
            (progress_pct + 8.0).min(98.0),
            Arc::clone(&shared_pct),
            Arc::clone(&last_output_ms),
        ))
    } else {
        None
    };

    let stderr_lines = Arc::new(std::sync::Mutex::new(VecDeque::<String>::with_capacity(
        STDERR_TAIL_LINES,
    )));
    let app_out = app.clone();
    let last_out_ref = Arc::clone(&last_output_ms);
    let out_task = tokio::spawn(async move {
        if let Some(s) = stdout {
            stream_process_lines(s, |trimmed| {
                last_out_ref.store(now_epoch_ms_u64(), Ordering::Relaxed);
                if is_install {
                    emit_ai_install_progress(
                        &app_out,
                        "installing",
                        progress_pct,
                        "Preparing Basic Pitch ONNX...",
                        Some(trimmed),
                    );
                } else {
                    emit_progress(
                        &app_out,
                        "transcribing",
                        progress_pct,
                        "Transcribing isolated guitar with Basic Pitch...",
                        Some(trimmed),
                    );
                }
            })
            .await;
        }
    });
    let err_ref = Arc::clone(&stderr_lines);
    let last_err_ref = Arc::clone(&last_output_ms);
    let err_task = tokio::spawn(async move {
        if let Some(s) = stderr {
            stream_process_lines(s, |trimmed| {
                last_err_ref.store(now_epoch_ms_u64(), Ordering::Relaxed);
                if let Ok(mut g) = err_ref.lock() {
                    push_stderr_tail(&mut g, trimmed);
                }
            })
            .await;
        }
    });

    let wait_res = await_child_with_timeout(&mut child, BASIC_PITCH_TIMEOUT, out_task, err_task).await;
    if let Some(hb) = heartbeat_task {
        hb.abort();
    }
    let _ = manager.register_child(None);

    let status = wait_res?;

    if manager.is_cancelled() {
        return Err("Cancelled.".to_string());
    }

    if !status.success() {
        let tail = stderr_lines
            .lock()
            .map(|g| join_stderr_tail(&g))
            .unwrap_or_default();
        return Err(format!("Basic Pitch failed (exit {:?}): {tail}", status.code()));
    }

    let produced = std::fs::read_dir(&bp_out_dir)
        .ok()
        .and_then(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .find(|p| p.extension().and_then(|e| e.to_str()).map(|e| e.eq_ignore_ascii_case("mid")).unwrap_or(false))
        });
    let Some(mid_src) = produced else {
        let _ = std::fs::remove_dir_all(&bp_out_dir);
        return Err("Basic Pitch completed without generating a .mid file".to_string());
    };
    std::fs::copy(&mid_src, output_mid).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_dir_all(&bp_out_dir);
    let _ = std::fs::write(models_dir.join(BASIC_PITCH_READY_MARKER), b"ready\n");
    Ok(())
}

#[cfg(desktop)]
async fn invoke_adtof_drums(
    app: &AppHandle,
    manager: &SongImportManager,
    input_wav: &Path,
    output_mid: &Path,
    models_dir: &Path,
    progress_pct: f32,
    event_channel: &str,
) -> Result<(), String> {
    let is_install = event_channel == AI_MIDI_INSTALL_PROGRESS_EVENT;
    let mut cmd = Command::new("uvx");
    cmd.args(build_adtof_uvx_args())
        .arg(input_wav.to_string_lossy().as_ref())
        .arg(output_mid.to_string_lossy().as_ref())
        .env("HF_HUB_DISABLE_SYMLINKS_WARNING", "1")
        .env("PYTHONUTF8", "1")
        .env("PYTHONIOENCODING", "utf-8")
        .env("PYTHONUNBUFFERED", "1")
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);

    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);
    #[cfg(unix)]
    cmd.process_group(0);

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed to start ADTOF-pytorch via uvx: {e}"))?;
    let child_pid = child.id();
    manager.register_child(child_pid)?;

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let shared_pct = Arc::new(AtomicU32::new(progress_pct.to_bits()));
    let last_output_ms = Arc::new(AtomicU64::new(now_epoch_ms_u64()));

    let heartbeat_task = if is_install {
        Some(spawn_install_heartbeat(
            app.clone(),
            models_dir.to_path_buf(),
            "Downloading ADTOF neural drum engine".to_string(),
            (progress_pct + 8.0).min(95.0),
            Arc::clone(&shared_pct),
            Arc::clone(&last_output_ms),
        ))
    } else {
        None
    };

    let app_out = app.clone();
    let last_out_ms = Arc::clone(&last_output_ms);
    let shared_pct_out = Arc::clone(&shared_pct);
    let stdout_task = tokio::spawn(async move {
        if let Some(out) = stdout {
            stream_process_lines(out, |line| {
                last_out_ms.store(now_epoch_ms_u64(), Ordering::Relaxed);
                if is_install {
                    let pct = f32::from_bits(shared_pct_out.load(Ordering::Relaxed));
                    emit_ai_install_progress(
                        &app_out,
                        "installing",
                        pct,
                        "Setting up ADTOF neural drum engine...",
                        Some(line),
                    );
                } else {
                    emit_progress(
                        &app_out,
                        "transcribing",
                        progress_pct,
                        "Boosting drum groove with ADTOF neural drums...",
                        Some(line),
                    );
                }
            })
            .await;
        }
    });

    let app_err = app.clone();
    let last_err_ms = Arc::clone(&last_output_ms);
    let shared_pct_err = Arc::clone(&shared_pct);
    let stderr_task = tokio::spawn(async move {
        let mut tail = VecDeque::with_capacity(STDERR_TAIL_LINES);
        if let Some(err) = stderr {
            stream_process_lines(err, |line| {
                last_err_ms.store(now_epoch_ms_u64(), Ordering::Relaxed);
                push_stderr_tail(&mut tail, line.clone());
                if is_install {
                    let pct = f32::from_bits(shared_pct_err.load(Ordering::Relaxed));
                    emit_ai_install_progress(
                        &app_err,
                        "installing",
                        pct,
                        "Setting up ADTOF neural drum engine...",
                        Some(line),
                    );
                } else {
                    emit_progress(
                        &app_err,
                        "transcribing",
                        progress_pct,
                        "Boosting drum groove with ADTOF neural drums...",
                        Some(line),
                    );
                }
            })
            .await;
        }
        join_stderr_tail(&tail)
    });

    let status = match tokio::time::timeout(ADTOF_TIMEOUT, child.wait()).await {
        Ok(res) => {
            if let Some(hb) = heartbeat_task {
                hb.abort();
            }
            manager.set_active_pid(None);
            res.map_err(|e| format!("ADTOF-pytorch process failed: {e}"))?
        }
        Err(_) => {
            if let Some(hb) = heartbeat_task {
                hb.abort();
            }
            manager.set_active_pid(None);
            if let Some(pid) = child_pid {
                kill_process_tree(pid);
            }
            stdout_task.abort();
            stderr_task.abort();
            let _ = tokio::time::timeout(Duration::from_secs(2), child.wait()).await;
            return Err("ADTOF drum transcription timed out.".to_string());
        }
    };
    join_reader_bounded(stdout_task).await;
    let stderr_tail = join_reader_bounded(stderr_task).await;

    if manager.is_cancelled() {
        return Err(if is_install {
            "AI MIDI Engine installation cancelled.".to_string()
        } else {
            "Import cancelled.".to_string()
        });
    }
    if !status.success() {
        return Err(if stderr_tail.is_empty() {
            "ADTOF-pytorch exited with a non-zero status.".to_string()
        } else {
            stderr_tail
        });
    }
    if !output_mid.is_file() {
        return Err("ADTOF-pytorch did not create an output MIDI file.".to_string());
    }

    // Mark ADTOF as verified in the models dir so readiness probes reflect it immediately.
    let _ = std::fs::write(models_dir.join(ADTOF_READY_MARKER), b"ready\n");
    Ok(())
}

/// Runs `YourMT3+` on multiple isolated melodic stems, reusing the verified CUDA/CPU choice.
#[cfg(desktop)]
async fn run_yourmt3_transcribe_batch(
    app: &AppHandle,
    manager: &SongImportManager,
    items: &[(PathBuf, PathBuf, String)],
    models_dir: &Path,
    progress: ProgressRange,
) -> Result<bool, String> {
    if items.is_empty() {
        return Ok(false);
    }
    let total = items.len() as f32;
    let span_each = progress.span / total;
    let mut used_cuda_any = false;

    for (idx, (input_wav, output_mid, label)) in items.iter().enumerate() {
        if manager.is_cancelled() {
            return Err("Import cancelled.".to_string());
        }
        let item_base = progress.base + (idx as f32) * span_each;
        emit_progress(
            app,
            "transcribing",
            item_base,
            format!("Transcribing {label} stem ({}/{})...", idx + 1, items.len()),
            None,
        );
        let used_cuda = run_yourmt3_transcribe(
            app,
            manager,
            &YourMt3RunOptions {
                input_wav,
                output_mid,
                models_dir,
                progress: ProgressRange {
                    base: item_base,
                    span: span_each,
                },
                event_channel: SONG_IMPORT_PROGRESS_EVENT,
            },
        )
        .await?;
        used_cuda_any |= used_cuda;
    }

    Ok(used_cuda_any)
}

#[cfg(desktop)]
fn stem_rms(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let sq: f64 = samples.iter().map(|&s| (s as f64) * (s as f64)).sum();
    (sq / samples.len() as f64).sqrt() as f32
}

/// Shared Demucs stem-separation runner (CUDA GPU first, automatic CPU fallback)
/// used by both Hybrid Mode and Full MIDI Mode so stem separation is never duplicated.
#[cfg(desktop)]
#[allow(clippy::too_many_arguments)]
async fn separate_demucs_stems(
    app: &AppHandle,
    manager: &SongImportManager,
    runner: &DemucsRunner,
    model: &str,
    input_wav: &Path,
    demucs_out: &Path,
    progress: ProgressRange,
    status_message: impl Into<String>,
) -> Result<PathBuf, String> {
    std::fs::create_dir_all(demucs_out)
        .map_err(|e| format!("Failed creating Demucs output folder: {e}"))?;

    let has_cuda = tokio::task::spawn_blocking(detect_cuda_gpu)
        .await
        .ok()
        .flatten()
        .is_some();

    emit_progress(
        app,
        "separating",
        progress.base,
        status_message,
        Some(format!(
            "Runner: {}{}",
            runner.source_label(),
            if has_cuda { " (CUDA GPU)" } else { "" }
        )),
    );

    if let Err(first_err) = invoke_demucs_once(
        app,
        manager,
        &DemucsRunOptions {
            runner,
            model,
            input_wav,
            out_dir: demucs_out,
            force_cpu: false,
            use_cuda_wheels: has_cuda,
            progress,
        },
    )
    .await
    {
        if manager.is_cancelled() {
            return Err("Import cancelled.".to_string());
        }
        emit_progress(
            app,
            "separating",
            progress.base + 2.0,
            "GPU separation unavailable — retrying Demucs on CPU...",
            Some(first_err),
        );
        invoke_demucs_once(
            app,
            manager,
            &DemucsRunOptions {
                runner,
                model,
                input_wav,
                out_dir: demucs_out,
                force_cpu: true,
                use_cuda_wheels: false,
                progress,
            },
        )
        .await?;
    }

    if manager.is_cancelled() {
        return Err("Import cancelled.".to_string());
    }

    let input_stem = input_wav
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("input_48k");
    let stem_folder = demucs_out.join(model).join(input_stem);
    if !stem_folder.is_dir() {
        return Err(format!(
            "Demucs finished but expected stem folder was missing: {}",
            stem_folder.display()
        ));
    }
    Ok(stem_folder)
}

/// Stem-Guided Pure-MIDI pipeline:
/// 1. Demucs `htdemucs_6s` separates stems into temporary `work_dir` (deleted afterwards).
/// 2. `drums.wav`: Rust multi-band hybrid detector + optional isolated `ADTOF-pytorch` fused via
///    `fuse_hybrid_drums`; selects built-in Trap/808 Studio Kit (`bank = 129`) when electronic.
/// 3. `bass.wav`: Rust 808/sub-bass YIN pitch + `PitchBend` glide tracker (`bank = 129` if sub).
/// 4. `guitar.wav`, `piano.wav`, `other.wav` (+ `vocals.wav` if prominent): clean YourMT3+ per stem.
/// 5. Post-processes via `enhance_ai_midi_tracks` and returns 100% pure editable MIDI tracks.
#[cfg(desktop)]
#[allow(clippy::too_many_arguments)]
async fn run_stem_guided_full_midi_pipeline(
    app: &AppHandle,
    manager: &SongImportManager,
    runner: &DemucsRunner,
    opts: &AiMidiPipelineOptions<'_>,
) -> Result<(Vec<ParsedMidiTrack>, String), String> {
    let models_dir = ensure_mt3_models_dir(app)?;
    let demucs_progress = ProgressRange {
        base: opts.progress.base,
        span: opts.progress.span * 0.34,
    };

    let (stem_folder, mut engine_parts) = if let Some(pre_dir) = opts.pre_separated_stems_dir {
        emit_progress(
            app,
            "transcribing",
            demucs_progress.base + demucs_progress.span,
            "Reusing isolated stem audio for MIDI transcription...",
            None,
        );
        (pre_dir.to_path_buf(), vec!["Demucs".to_string()])
    } else {
        let demucs_out = opts.work_dir.join("demucs_out");
        let folder = separate_demucs_stems(
            app,
            manager,
            runner,
            "htdemucs_6s",
            opts.mix_wav,
            &demucs_out,
            demucs_progress,
            "Isolating instruments with Demucs (6 stems) for clean MIDI...",
        )
        .await?;
        (folder, vec!["Demucs 6s".to_string()])
    };

    let mut collected_tracks: Vec<ParsedMidiTrack> = Vec::new();

    // 1. Drums stem: pure-Rust hybrid onset detector + optional isolated ADTOF-pytorch
    let drums_wav = stem_folder.join("drums.wav");
    if drums_wav.is_file() {
        let drums_pct = demucs_progress.base + demucs_progress.span + 2.0;
        emit_progress(
            app,
            "transcribing",
            drums_pct,
            "Detecting drum groove & trap/808 kit character...",
            None,
        );
        let d_path = drums_wav.clone();
        let bpm = opts.analysis_bpm;
        let db_sec = opts.first_downbeat_sec;
        let rust_drums = tokio::task::spawn_blocking(move || {
            let (samples, sr) = load_wav_mono(&d_path)?;
            let active_win = detect_drum_active_window(&samples, sr);
            let drums_env = AudioDynamicsEnvelope::from_samples(&samples, sr);
            Ok::<_, String>((
                transcribe_drum_stem_hybrid(&samples, sr, bpm, db_sec),
                active_win,
                drums_env,
            ))
        })
        .await
        .map_err(|e| format!("Drum stem worker failed: {e}"))??;
        let drums_env = rust_drums.2;
        let drum_active_window = rust_drums.1;
        let rust_drums = rust_drums.0;

        let mut adtof_hits: Vec<TranscribedNote> = Vec::new();
        if opts.drum_and_bass_boost {
            let adtof_mid = opts.work_dir.join("adtof_isolated_drums.mid");
            if invoke_adtof_drums(
                app,
                manager,
                &drums_wav,
                &adtof_mid,
                &models_dir,
                drums_pct + 3.0,
                SONG_IMPORT_PROGRESS_EVENT,
            )
            .await
            .is_ok()
            {
                let adtof_opts = MidiPostProcessOptions {
                    target_bpm: Some(opts.analysis_bpm.clamp(40.0, 240.0)),
                    first_downbeat_sec: opts.first_downbeat_sec.max(0.0),
                    min_note_duration_ms: 20.0,
                    dedup_window_ms: 20.0,
                    min_track_notes: 1,
                    smart_bass_split: false,
                    quantize_grid_beats: None,
                };
                if let Ok(Ok(ap)) = tokio::task::spawn_blocking(move || {
                    parse_midi_file(&adtof_mid, &adtof_opts)
                })
                .await
                {
                    adtof_hits = ap.tracks.into_iter().flat_map(|t| t.notes).collect();
                    if !adtof_hits.is_empty() {
                        engine_parts.push("ADTOF".to_string());
                    }
                }
            } else if manager.is_cancelled() {
                return Err("Import cancelled.".to_string());
            }
        }

        let mut fused_notes = fuse_hybrid_drums_with_env(
            &adtof_hits,
            &rust_drums.notes,
            &[],
            Some(&drums_env),
            opts.analysis_bpm,
            opts.first_downbeat_sec,
            rust_drums.is_electronic_trap,
        );
        if let Some((win_start, win_end)) = drum_active_window {
            let secs_per_beat = 60.0 / (opts.analysis_bpm.clamp(40.0, 240.0) as f64);
            fused_notes.retain(|n| {
                let t_sec = n.start_beat * secs_per_beat + opts.first_downbeat_sec;
                t_sec >= (win_start - 0.15) && t_sec <= (win_end + 0.25)
            });
        }
        if !fused_notes.is_empty() {
            let (bank, program, name, fx) = if rust_drums.is_electronic_trap {
                (
                    HARP_STUDIO_SYNTH_BANK,
                    STUDIO_TRAP_DRUMS_PROGRAM,
                    "Trap / 808 Drums",
                    "trap-808-drums",
                )
            } else {
                (128, 0, "Drum Kit", "cinematic-drums")
            };
            collected_tracks.push(ParsedMidiTrack {
                name: name.to_string(),
                preset: "drums".to_string(),
                is_drum: true,
                bank,
                program,
                suggested_fx_preset: Some(fx.to_string()),
                suggested_fx_params: None,
                sfz_instrument_id: None,
                default_sidechain_duck: 0,
                default_hall_send: 0,
                source_stem: Some("drums".to_string()),
                notes: fused_notes,
                control_events: Vec::new(),
                default_volume: 86,
                default_pan: 0,
            });
        }
    }

    // 2. Bass stem: pure-Rust 808/sub-bass pitch + PitchBend glide tracker
    let bass_wav = stem_folder.join("bass.wav");
    if bass_wav.is_file() {
        let b_path = bass_wav.clone();
        let bpm = opts.analysis_bpm;
        let db_sec = opts.first_downbeat_sec;
        let has_rock_drums = collected_tracks
            .iter()
            .any(|t| t.is_drum && t.bank != HARP_STUDIO_SYNTH_BANK && t.notes.len() >= 16);
        if let Ok(Ok(bass_res)) = tokio::task::spawn_blocking(move || {
            let (samples, sr) = load_wav_mono(&b_path)?;
            Ok::<_, String>(transcribe_bass_stem(
                &samples,
                sr,
                bpm,
                db_sec,
                has_rock_drums,
            ))
        })
        .await
        {
            if !bass_res.notes.is_empty() {
                collected_tracks.push(build_bass_track_from_stem(bass_res));
            }
        }
    }

    // 3. Melodic stems: filter non-silent stems and transcribe cleanly via YourMT3+
    // Use a sensitive threshold for piano/other so quiet intro/outro bells & cello are preserved.
    let melodic_candidates = [
        ("guitar", "Guitar", 0.004f32),
        ("piano", "Piano / Bells", 0.0015f32),
        ("other", "Strings / Pads", 0.0015f32),
        ("vocals", "Vocals", 0.015f32),
    ];
    let mut batch_items: Vec<(PathBuf, PathBuf, String)> = Vec::new();
    let mut stem_kinds: Vec<(&'static str, PathBuf)> = Vec::new();

    for (stem_kind, label, min_rms) in melodic_candidates {
        let wav_path = stem_folder.join(format!("{stem_kind}.wav"));
        if !wav_path.is_file() {
            continue;
        }
        let check_path = wav_path.clone();
        let rms = tokio::task::spawn_blocking(move || {
            load_wav_mono(&check_path)
                .map(|(s, _)| stem_rms(&s))
                .unwrap_or(0.0)
        })
        .await
        .unwrap_or(0.0);
        if rms >= min_rms {
            let out_mid = opts.work_dir.join(format!("yourmt3_{stem_kind}.mid"));
            batch_items.push((wav_path, out_mid.clone(), label.to_string()));
            stem_kinds.push((stem_kind, out_mid));
        }
    }

    let mt3_base = demucs_progress.base + demucs_progress.span + 6.0;
    let mt3_span = (opts.progress.base + opts.progress.span - mt3_base - 4.0).max(10.0);
    let used_cuda = run_yourmt3_transcribe_batch(
        app,
        manager,
        &batch_items,
        &models_dir,
        ProgressRange {
            base: mt3_base,
            span: mt3_span,
        },
    )
    .await?;

    engine_parts.push(if used_cuda {
        "YourMT3+ (CUDA)".to_string()
    } else {
        "YourMT3+ (CPU)".to_string()
    });

    let guitar_stem_active = stem_kinds.iter().any(|(k, _)| *k == "guitar");
    let guitar_wav = stem_folder.join("guitar.wav");
    let guitar_timbre = if guitar_stem_active && guitar_wav.is_file() {
        let g_path = guitar_wav.clone();
        tokio::task::spawn_blocking(move || {
            load_wav_mono(&g_path)
                .map(|(s, sr)| classify_guitar_stem_timbre(&s, sr))
                .unwrap_or(GuitarTimbre::AcousticNylon)
        })
        .await
        .unwrap_or(GuitarTimbre::AcousticNylon)
    } else {
        GuitarTimbre::AcousticNylon
    };

    for (stem_kind, mid_path) in stem_kinds {
        if !mid_path.is_file() {
            continue;
        }
        let min_notes = if stem_kind == "vocals" { 12 } else { 6 };
        let parse_opts = MidiPostProcessOptions {
            target_bpm: Some(opts.analysis_bpm.clamp(40.0, 240.0)),
            first_downbeat_sec: opts.first_downbeat_sec.max(0.0),
            min_note_duration_ms: 35.0,
            dedup_window_ms: 25.0,
            min_track_notes: min_notes,
            smart_bass_split: false,
            quantize_grid_beats: None,
        };
        if let Ok(Ok(parsed)) =
            tokio::task::spawn_blocking(move || parse_midi_file(&mid_path, &parse_opts)).await
        {
            let has_distorted_guitar_lead = stem_kind == "guitar"
                && guitar_timbre == GuitarTimbre::DistortedElectric
                && parsed.tracks.iter().any(|t| {
                    !t.is_drum && matches!(t.program, 24..=31 | 56..=67 | 80..=81)
                });
            let mut stem_tracks: Vec<ParsedMidiTrack> = Vec::new();
            for mut tr in parsed.tracks {
                // Drop stray drum bleed from melodic stems, and bass bleed from guitar stem
                if tr.is_drum || (stem_kind == "guitar" && tr.preset == "bass") {
                    continue;
                }
                // On distorted electric guitar stems, YourMT3+ often labels singing legato lead solos
                // as Trumpet/Brass (56..=63) or Alto/Soprano Sax (64..=67) and leaks orchestral bleed.
                if has_distorted_guitar_lead {
                    if matches!(tr.program, 24..=31 | 56..=67 | 80..=81) {
                        tr.program = 30;
                        tr.preset = "guitar".to_string();
                        tr.name = "Rock Electric Guitar".to_string();
                        tr.suggested_fx_preset = Some("rock-lead-amp".to_string());
                    } else {
                        continue;
                    }
                } else if stem_kind == "guitar"
                    && guitar_timbre == GuitarTimbre::AcousticNylon
                    && matches!(tr.program, 0..=7 | 24..=25)
                {
                    tr.program = 24;
                    tr.preset = "guitar".to_string();
                    tr.name = "Nylon Guitar".to_string();
                    tr.suggested_fx_preset = Some("nylon-oud-pluck".to_string());
                } else if stem_kind == "guitar"
                    && guitar_timbre == GuitarTimbre::CleanElectric
                    && matches!(tr.program, 0..=7 | 24..=28)
                {
                    tr.program = 27;
                    tr.preset = "guitar".to_string();
                    tr.name = "Clean Electric Guitar".to_string();
                    tr.suggested_fx_preset = Some("dreamy-guitar".to_string());
                } else if stem_kind == "guitar"
                    && guitar_timbre == GuitarTimbre::DistortedElectric
                    && matches!(tr.program, 0..=7 | 24..=31 | 64..=67 | 80..=81)
                {
                    tr.program = 30;
                    tr.preset = "guitar".to_string();
                    tr.name = "Rock Electric Guitar".to_string();
                    tr.suggested_fx_preset = Some("rock-lead-amp".to_string());
                } else if stem_kind == "piano" && !tr.name.to_ascii_lowercase().contains("bell") {
                    tr.name = format!("Piano / {}", tr.name);
                } else if stem_kind == "vocals" {
                    tr.name = format!("Lead / {}", tr.name);
                }
                tr.source_stem = Some(stem_kind.to_string());
                stem_tracks.push(tr);
            }
            collected_tracks.extend(stem_tracks);
        }
    }

    // 3b. Optional Basic Pitch (ONNX) guitar onset & pitch-bend fusion on isolated guitar.wav
    if guitar_stem_active && guitar_wav.is_file() && has_basic_pitch_marker(&models_dir) {
        let bp_mid = opts.work_dir.join("basic_pitch_guitar.mid");
        let bp_pct = (opts.progress.base + opts.progress.span - 3.0).min(95.0);
        if invoke_basic_pitch_guitar(
            app,
            manager,
            &guitar_wav,
            &bp_mid,
            &models_dir,
            opts.analysis_bpm,
            bp_pct,
            SONG_IMPORT_PROGRESS_EVENT,
        )
        .await
        .is_ok()
        {
            let bp_opts = MidiPostProcessOptions {
                target_bpm: Some(opts.analysis_bpm.clamp(40.0, 240.0)),
                first_downbeat_sec: opts.first_downbeat_sec.max(0.0),
                min_note_duration_ms: 30.0,
                dedup_window_ms: 20.0,
                min_track_notes: 4,
                smart_bass_split: false,
                quantize_grid_beats: None,
            };
            if let Ok(Ok(bp_parsed)) =
                tokio::task::spawn_blocking(move || parse_midi_file(&bp_mid, &bp_opts)).await
            {
                if bp_parsed.tracks.iter().any(|t| !t.is_drum && !t.notes.is_empty()) {
                    let mut ym_guitar = Vec::new();
                    let mut others = Vec::new();
                    for t in collected_tracks {
                        if !t.is_drum && t.source_stem.as_deref() == Some("guitar") {
                            ym_guitar.push(t);
                        } else {
                            others.push(t);
                        }
                    }
                    let fused_guitar = crate::midi_import::fuse_guitar_transcriptions(
                        ym_guitar,
                        &bp_parsed.tracks,
                        opts.analysis_bpm,
                        guitar_timbre,
                    );
                    collected_tracks = others;
                    collected_tracks.extend(fused_guitar);
                    engine_parts.push("Basic Pitch".to_string());
                }
            }
        } else if manager.is_cancelled() {
            return Err("Import cancelled.".to_string());
        }
    }

    let mut final_tracks = if opts.auto_enhance {
        emit_progress(
            app,
            "transcribing",
            (opts.progress.base + opts.progress.span - 2.0).min(97.0),
            "Shaping audio-guided dynamics, sustain & studio mix...",
            None,
        );
        let env_wav = opts.mix_wav.to_path_buf();
        let stem_dir_owned = stem_folder.clone();
        let bpm = opts.analysis_bpm;
        let db = opts.first_downbeat_sec;
        let key_owned = opts.detected_key.map(str::to_string);
        tokio::task::spawn_blocking(move || {
            let stem_paths_owned: Vec<(&str, PathBuf)> =
                ["drums", "bass", "guitar", "piano", "other", "vocals"]
                    .into_iter()
                    .map(|k| (k, stem_dir_owned.join(format!("{k}.wav"))))
                    .collect();
            let stem_refs: Vec<(&str, &Path)> = stem_paths_owned
                .iter()
                .map(|(k, p)| (*k, p.as_path()))
                .collect();
            match crate::audio::dynamics::StemDynamicsMap::from_mix_and_stems(&env_wav, &stem_refs)
            {
                Ok(stem_map) => crate::midi_import::enhance_ai_midi_tracks_with_stems(
                    collected_tracks,
                    &stem_map,
                    bpm,
                    db,
                    key_owned.as_deref(),
                ),
                Err(_) => collected_tracks,
            }
        })
        .await
        .map_err(|e| format!("Audio dynamics enhancement worker failed: {e}"))?
    } else {
        collected_tracks
    };

    if let Ok((storage, _)) = crate::sfz_packs::resolve_pack_storage_dir(app) {
        let is_trap = final_tracks
            .iter()
            .any(|t| t.is_drum && t.bank == HARP_STUDIO_SYNTH_BANK);
        let installed = crate::sfz_packs::list_installed_sfz_instrument_ids(&storage);
        apply_installed_sfz_routing(&mut final_tracks, &installed, is_trap);
    }

    Ok((final_tracks, engine_parts.join(" + ")))
}

/// Runs the full neural Audio-to-MIDI pipeline (`YourMT3+` + optional `ADTOF` drum boost
/// + Smart Bass Split + Bar 1 downbeat alignment) and returns clean `ParsedMidiTrack`s.
#[cfg(desktop)]
async fn run_ai_full_midi_pipeline(
    app: &AppHandle,
    manager: &SongImportManager,
    opts: &AiMidiPipelineOptions<'_>,
) -> Result<(Vec<ParsedMidiTrack>, String), String> {
    let models_dir = ensure_mt3_models_dir(app)?;
    let yourmt3_mid = opts.work_dir.join("yourmt3.mid");

    let mt3_span = if opts.drum_and_bass_boost {
        opts.progress.span * 0.72
    } else {
        opts.progress.span * 0.92
    };

    let used_cuda = run_yourmt3_transcribe(
        app,
        manager,
        &YourMt3RunOptions {
            input_wav: opts.mix_wav,
            output_mid: &yourmt3_mid,
            models_dir: &models_dir,
            progress: ProgressRange {
                base: opts.progress.base,
                span: mt3_span,
            },
            event_channel: SONG_IMPORT_PROGRESS_EVENT,
        },
    )
    .await?;

    if manager.is_cancelled() {
        return Err("Import cancelled.".to_string());
    }

    // Archive raw YourMT3+ MIDI next to the imported song for easy inspection/re-use
    let _ = std::fs::copy(&yourmt3_mid, opts.final_dir.join("yourmt3_arrangement.mid"));

    let parse_path = yourmt3_mid.clone();
    let parse_opts = MidiPostProcessOptions::for_ai_transcription(
        opts.analysis_bpm,
        opts.first_downbeat_sec,
        opts.drum_and_bass_boost,
    );
    let mut parsed = tokio::task::spawn_blocking(move || parse_midi_file(&parse_path, &parse_opts))
        .await
        .map_err(|e| format!("MIDI post-processing worker failed: {e}"))??;

    let mut engine_label = if used_cuda {
        "YourMT3+ (CUDA GPU)".to_string()
    } else {
        "YourMT3+ (CPU)".to_string()
    };

    if opts.drum_and_bass_boost {
        let adtof_pct = opts.progress.base + mt3_span + 2.0;
        emit_progress(
            app,
            "transcribing",
            adtof_pct,
            "Enhancing drum hits with ADTOF neural drum engine...",
            None,
        );
        let adtof_mid = opts.work_dir.join("adtof_drums.mid");
        match invoke_adtof_drums(
            app,
            manager,
            opts.adtof_source_wav,
            &adtof_mid,
            &models_dir,
            adtof_pct + 4.0,
            SONG_IMPORT_PROGRESS_EVENT,
        )
        .await
        {
            Ok(()) => {
                let adtof_parse_path = adtof_mid.clone();
                let adtof_opts = MidiPostProcessOptions {
                    target_bpm: Some(opts.analysis_bpm.clamp(40.0, 240.0)),
                    first_downbeat_sec: opts.first_downbeat_sec.max(0.0),
                    min_note_duration_ms: 20.0,
                    dedup_window_ms: 20.0,
                    min_track_notes: 1,
                    smart_bass_split: false,
                    quantize_grid_beats: None,
                };
                if let Ok(Ok(adtof_parsed)) = tokio::task::spawn_blocking(move || {
                    parse_midi_file(&adtof_parse_path, &adtof_opts)
                })
                .await
                {
                    let adtof_hits: Vec<TranscribedNote> = adtof_parsed
                        .tracks
                        .into_iter()
                        .flat_map(|t| t.notes)
                        .collect();
                    if !adtof_hits.is_empty() {
                        if let Some(drum_track) = parsed.tracks.iter_mut().find(|t| t.is_drum) {
                            drum_track.notes =
                                merge_drum_tracks(&drum_track.notes, &adtof_hits, opts.analysis_bpm);
                        } else {
                            parsed.tracks.insert(
                                0,
                                ParsedMidiTrack {
                                    name: "Drum Kit (ADTOF)".to_string(),
                                    preset: "drums".to_string(),
                                    is_drum: true,
                                    bank: 128,
                                    program: 0,
                                    suggested_fx_preset: Some("cinematic-drums".to_string()),
                                    suggested_fx_params: None,
                                    sfz_instrument_id: None,
                                    default_sidechain_duck: 0,
                                    default_hall_send: 0,
                                    source_stem: None,
                                    notes: adtof_hits,
                                    control_events: Vec::new(),
                                    default_volume: 84,
                                    default_pan: 0,
                                },
                            );
                        }
                        engine_label.push_str(" + ADTOF Drums");
                    }
                }
            }
            Err(adtof_err) => {
                if manager.is_cancelled() {
                    return Err(adtof_err);
                }
                // Non-fatal: keep YourMT3+'s own drums and inform the log.
                emit_progress(
                    app,
                    "transcribing",
                    adtof_pct + 6.0,
                    "Keeping YourMT3+ drums (ADTOF drum boost skipped).",
                    Some(format!("ADTOF note: {adtof_err}")),
                );
            }
        }
    }

    let mut final_tracks = if opts.auto_enhance {
        emit_progress(
            app,
            "transcribing",
            (opts.progress.base + opts.progress.span - 2.0).min(97.0),
            "Shaping audio-guided dynamics, sustain & studio mix...",
            None,
        );
        let env_wav = opts.mix_wav.to_path_buf();
        let raw_tracks = parsed.tracks;
        let bpm = opts.analysis_bpm;
        let first_downbeat = opts.first_downbeat_sec;
        let key_owned = opts.detected_key.map(str::to_string);
        tokio::task::spawn_blocking(move || match AudioDynamicsEnvelope::from_wav_path(&env_wav) {
            Ok(env) => enhance_ai_midi_tracks_with_key(
                raw_tracks,
                &env,
                bpm,
                first_downbeat,
                key_owned.as_deref(),
            ),
            Err(_) => raw_tracks,
        })
        .await
        .map_err(|e| format!("Audio dynamics enhancement worker failed: {e}"))?
    } else {
        // Raw escape hatch: bypass expressive shaping, FX defaults, and mix staging
        parsed
            .tracks
            .into_iter()
            .map(|mut t| {
                t.suggested_fx_preset = None;
                t.default_volume = 80;
                t.default_pan = 0;
                t
            })
            .collect()
    };

    if let Ok((storage, _)) = crate::sfz_packs::resolve_pack_storage_dir(app) {
        let is_trap = final_tracks
            .iter()
            .any(|t| t.is_drum && t.bank == HARP_STUDIO_SYNTH_BANK);
        let installed = crate::sfz_packs::list_installed_sfz_instrument_ids(&storage);
        apply_installed_sfz_routing(&mut final_tracks, &installed, is_trap);
    }

    Ok((final_tracks, engine_label))
}

#[cfg(desktop)]
fn write_silent_probe_wav(path: &Path, sample_rate: u32, duration_secs: f32) -> Result<(), String> {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(path, spec)
        .map_err(|e| format!("Failed creating probe WAV: {e}"))?;
    let total_samples = ((sample_rate as f32) * duration_secs).round().max(1.0) as usize;
    for _ in 0..total_samples {
        writer
            .write_sample(0i16)
            .map_err(|e| format!("Failed writing probe WAV: {e}"))?;
    }
    writer
        .finalize()
        .map_err(|e| format!("Failed finalizing probe WAV: {e}"))?;
    Ok(())
}

/// One-click installer for the AI MIDI Studio Engine (`YourMT3+` + `ADTOF-pytorch`).
/// Streams live setup progress via `ai-midi-install-progress`, supports cancellation,
/// stores checkpoints in `<appLocalData>/models/mt3`, and returns fresh readiness status.
pub async fn install_ai_midi_engine(
    app: AppHandle,
    manager: &AiMidiInstallManager,
) -> Result<SongImportToolsStatus, String> {
    #[cfg(mobile)]
    {
        let _ = (app, manager);
        return Err("AI MIDI Engine installation is only supported on desktop.".to_string());
    }

    #[cfg(desktop)]
    {
        manager.reset_for_run()?;
        let res = install_ai_midi_engine_inner(&app, manager).await;
        manager.finish_run();
        if let Err(ref err) = res {
            let stage = if manager.is_cancelled() {
                "cancelled"
            } else {
                "error"
            };
            emit_ai_install_progress(&app, stage, 0.0, err.clone(), None);
        }
        res
    }
}

#[cfg(desktop)]
async fn install_ai_midi_engine_inner(
    app: &AppHandle,
    manager: &AiMidiInstallManager,
) -> Result<SongImportToolsStatus, String> {
    emit_ai_install_progress(
        app,
        "preparing",
        3.0,
        "Checking uv runtime & NVIDIA GPU...",
        None,
    );

    let uv_ok = tokio::task::spawn_blocking(|| which_exists("uvx", &["--version"]))
        .await
        .unwrap_or(false);
    if !uv_ok {
        return Err(
            "The `uv` Python tool runner is required (`uvx` was not found in PATH). Install it once from https://docs.astral.sh/uv/ (or run `winget install --id=astral-sh.uv`) and restart Project Harp."
                .to_string(),
        );
    }

    let models_dir = ensure_mt3_models_dir(app)?;

    // Step 0: Inspect existing model files & auto-delete any partial/corrupted files
    emit_ai_install_progress(
        app,
        "preparing",
        5.0,
        "Checking existing model files & integrity...",
        Some(format!("Scanning {}", models_dir.display())),
    );
    let audit_dir = models_dir.clone();
    let audit = tokio::task::spawn_blocking(move || audit_and_clean_mt3_models(&audit_dir))
        .await
        .map_err(|e| format!("Model integrity check failed: {e}"))?;

    for removed in &audit.removed_corrupted {
        emit_ai_install_progress(
            app,
            "preparing",
            6.0,
            "Removed corrupted/incomplete model files — will download fresh copy...",
            Some(format!("Deleted corrupted file: {removed}")),
        );
    }

    let had_valid_checkpoint = !audit.valid_checkpoints.is_empty();
    if let Some((ckpt_path, bytes)) = audit.valid_checkpoints.first() {
        let mb = *bytes as f64 / (1024.0 * 1024.0);
        let fname = ckpt_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("checkpoint");
        emit_ai_install_progress(
            app,
            "verifying",
            7.0,
            format!("Found existing YourMT3+ checkpoint ({mb:.1} MB) — verifying..."),
            Some(format!(
                "Existing valid checkpoint found: {fname} ({mb:.1} MB). Skipping re-download unless verification fails."
            )),
        );
    } else {
        emit_ai_install_progress(
            app,
            "installing",
            7.0,
            "Downloading Python 3.12 + PyTorch CUDA + YourMT3+ (~536 MB)...",
            Some(
                "No valid YourMT3+ checkpoint found locally. First-time install downloads PyTorch CUDA wheels + model checkpoint."
                    .to_string(),
            ),
        );
    }

    let probe_dir = models_dir.join(format!(".install-probe-{}", timestamp_ms()));
    std::fs::create_dir_all(&probe_dir)
        .map_err(|e| format!("Failed creating AI installer temp folder: {e}"))?;
    let _probe_guard = TempDirGuard::new(probe_dir.clone());

    let probe_wav = probe_dir.join("probe_1s.wav");
    write_silent_probe_wav(&probe_wav, 16_000, 1.0)?;

    // Step 1: Warm YourMT3+ uvx environment + download ~536 MB checkpoint + verify inference.
    // If an existing checkpoint fails to load (e.g. internal CRC corruption), purge & re-download once.
    let probe_mt3_mid = probe_dir.join("probe_mt3.mid");
    let mt3_opts = YourMt3RunOptions {
        input_wav: &probe_wav,
        output_mid: &probe_mt3_mid,
        models_dir: &models_dir,
        progress: ProgressRange {
            base: 8.0,
            span: 62.0,
        },
        event_channel: AI_MIDI_INSTALL_PROGRESS_EVENT,
    };

    let used_cuda = match run_yourmt3_transcribe(app, &manager.inner, &mt3_opts).await {
        Ok(cuda) => cuda,
        Err(first_err) if had_valid_checkpoint && !manager.is_cancelled() => {
            emit_ai_install_progress(
                app,
                "installing",
                12.0,
                "Existing checkpoint failed verification — deleting corrupted files & re-downloading...",
                Some(format!("Verification error: {first_err}")),
            );
            let purge_dir = models_dir.clone();
            let removed = tokio::task::spawn_blocking(move || purge_yourmt3_checkpoints(&purge_dir))
                .await
                .unwrap_or(0);
            emit_ai_install_progress(
                app,
                "downloading",
                15.0,
                "Downloading fresh YourMT3+ checkpoint...",
                Some(format!(
                    "Cleared {removed} corrupted checkpoint folder/file(s). Retrying clean download..."
                )),
            );
            run_yourmt3_transcribe(app, &manager.inner, &mt3_opts).await?
        }
        Err(err) => return Err(err),
    };

    if !has_yourmt3_checkpoint(&models_dir) {
        let purge_dir = models_dir.clone();
        let _ = tokio::task::spawn_blocking(move || purge_yourmt3_checkpoints(&purge_dir)).await;
        return Err(format!(
            "YourMT3+ ran, but no valid model checkpoint (>= 50 MB) was found in {}. Cleaned up partial files — please click Install again.",
            models_dir.display()
        ));
    }

    // Step 2: Warm ADTOF-pytorch neural drum booster + verify inference
    emit_ai_install_progress(
        app,
        "installing",
        74.0,
        if audit.adtof_marker_present {
            "Verifying ADTOF neural drum booster..."
        } else {
            "Installing ADTOF neural drum booster..."
        },
        Some("Running 1-second verification probe on ADTOF-pytorch...".to_string()),
    );
    let probe_adtof_mid = probe_dir.join("probe_adtof.mid");
    if let Err(adtof_err) = invoke_adtof_drums(
        app,
        &manager.inner,
        &probe_wav,
        &probe_adtof_mid,
        &models_dir,
        86.0,
        AI_MIDI_INSTALL_PROGRESS_EVENT,
    )
    .await
    {
        if manager.is_cancelled() {
            return Err(adtof_err);
        }
        // Remove stale marker so readiness accurately reflects ADTOF state
        let _ = std::fs::remove_file(models_dir.join(ADTOF_READY_MARKER));
        emit_ai_install_progress(
            app,
            "verifying",
            88.0,
            "ADTOF had a warning — will retry on demand",
            Some(adtof_err),
        );
    }

    // Step 3: Warm Basic Pitch ONNX guitar booster + verify inference
    emit_ai_install_progress(
        app,
        "installing",
        88.0,
        if has_basic_pitch_marker(&models_dir) {
            "Verifying Basic Pitch ONNX guitar engine..."
        } else {
            "Installing Basic Pitch ONNX guitar engine..."
        },
        Some("Running 1-second verification probe on Basic Pitch ONNX...".to_string()),
    );
    let probe_bp_mid = probe_dir.join("probe_basic_pitch.mid");
    if let Err(bp_err) = invoke_basic_pitch_guitar(
        app,
        &manager.inner,
        &probe_wav,
        &probe_bp_mid,
        &models_dir,
        120.0,
        94.0,
        AI_MIDI_INSTALL_PROGRESS_EVENT,
    )
    .await
    {
        if manager.is_cancelled() {
            return Err(bp_err);
        }
        let _ = std::fs::remove_file(models_dir.join(BASIC_PITCH_READY_MARKER));
        emit_ai_install_progress(
            app,
            "verifying",
            98.0,
            "YourMT3+ & ADTOF ready! (Basic Pitch guitar boost had a warning)",
            Some(bp_err),
        );
    }

    emit_ai_install_progress(
        app,
        "done",
        100.0,
        if used_cuda {
            "AI MIDI Engine installed & verified with CUDA GPU!"
        } else {
            "AI MIDI Engine installed & verified (CPU mode)!"
        },
        Some(format!("Models stored in {}", models_dir.display())),
    );

    Ok(check_song_import_tools(app.clone()).await)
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

    let runner = if request.stem_mode.needs_demucs() {
        Some(resolve_demucs_runner().ok_or_else(|| {
            "Demucs stem separator was not found on your system. Install Python + Demucs (`pip install demucs`) or `uv` (`uvx demucs`), or choose \"Full MIDI (AI Studio)\" / \"Full Song\"."
                .to_string()
        })?)
    } else {
        None
    };

    if request.stem_mode.uses_ai_full_midi() {
        let uv_ok = tokio::task::spawn_blocking(|| which_exists("uvx", &["--version"]))
            .await
            .unwrap_or(false);
        if !uv_ok {
            return Err(
                "Full MIDI AI transcription requires `uv` (`uvx` was not found). Install `uv` from https://docs.astral.sh/uv/ or set up the AI MIDI Engine in the Plugins tab."
                    .to_string(),
            );
        }
    }

    let imports_root = project_audio_dir(app)?.join("imports");
    std::fs::create_dir_all(&imports_root)
        .map_err(|e| format!("Failed to create imports folder: {e}"))?;

    let work_dir = imports_root.join(format!("job-{}", timestamp_ms()));
    std::fs::create_dir_all(&work_dir)
        .map_err(|e| format!("Failed to create import job folder: {e}"))?;
    // Guarantees temp job directory cleanup on every error, cancel, or early return path.
    let _work_dir_guard = TempDirGuard::new(work_dir.clone());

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

    // Fast path 1: Full MIDI (AI Studio) — Stem-Guided Pure-MIDI transcription!
    // Never creates an `audio/imports/<song>-*` directory (zero audio stems are persisted).
    if request.stem_mode == StemMode::FullMidi {
        let ai_opts = AiMidiPipelineOptions {
            mix_wav: &normalized_wav,
            adtof_source_wav: &normalized_wav,
            work_dir: &work_dir,
            final_dir: &work_dir,
            pre_separated_stems_dir: None,
            analysis_bpm,
            detected_key: detected_key.as_deref(),
            first_downbeat_sec,
            drum_and_bass_boost: request.drum_and_bass_boost,
            auto_enhance: request.auto_apply_fx,
            progress: ProgressRange {
                base: 30.0,
                span: 66.0,
            },
        };
        let demucs_runner = tokio::task::spawn_blocking(resolve_demucs_runner)
            .await
            .ok()
            .flatten();

        let (midi_tracks, ai_engine_used) = if let Some(ref d_runner) = demucs_runner {
            match run_stem_guided_full_midi_pipeline(app, manager, d_runner, &ai_opts).await {
                Ok(res) => res,
                Err(err) => {
                    if manager.is_cancelled() {
                        return Err(err);
                    }
                    emit_progress(
                        app,
                        "transcribing",
                        40.0,
                        "Demucs stem isolation unavailable — falling back to full-mix YourMT3+...",
                        Some(err),
                    );
                    run_ai_full_midi_pipeline(app, manager, &ai_opts).await?
                }
            }
        } else {
            run_ai_full_midi_pipeline(app, manager, &ai_opts).await?
        };

        let _ = std::fs::remove_dir_all(&work_dir);

        if midi_tracks.is_empty() {
            return Err("AI transcription produced no playable MIDI notes for this track.".to_string());
        }

        let total_notes: usize = midi_tracks.iter().map(|t| t.notes.len()).sum();
        emit_progress(
            app,
            "done",
            100.0,
            format!(
                "Transcribed {} MIDI tracks ({} notes) for \"{song_name}\"!",
                midi_tracks.len(),
                total_notes
            ),
            Some(format!("Engine: {ai_engine_used}")),
        );

        return Ok(ImportedSongResult {
            song_name,
            detected_bpm,
            bpm_confidence,
            detected_key,
            first_downbeat_sec,
            downbeats,
            stems: Vec::new(),
            midi_tracks,
            auto_apply_fx: request.auto_apply_fx,
            ai_engine_used: Some(ai_engine_used),
        });
    }

    let final_dir = imports_root.join(format!("{}-{}", sanitize_slug(&song_name), timestamp_ms()));
    std::fs::create_dir_all(&final_dir)
        .map_err(|e| format!("Failed creating final stem folder: {e}"))?;
    let mut final_dir_guard = TempDirGuard::new(final_dir.clone());

    // Fast path 2: Full Song import without Demucs stem splitting (stored as lossless Mono FLAC)
    if request.stem_mode == StemMode::Full {
        emit_progress(
            app,
            "analyzing",
            72.0,
            "Compressing lossless stem & aligning song to Bar 1...",
            None,
        );
        let dest_audio = persist_stem_as_mono_flac(app, &normalized_wav, &final_dir, "full").await?;
        let (samples, sr) = load_wav_mono(&dest_audio)?;
        if samples.is_empty() {
            return Err("Imported audio file was empty.".to_string());
        }
        let duration_secs = samples.len() as f64 / (sr.max(1) as f64);
        let peak_bins = ((duration_secs * 6.0).round() as usize).clamp(180, 1200);
        let peaks = compute_waveform_peaks(&samples, peak_bins);
        let dest_str = dest_audio.to_string_lossy().to_string();
        engine.cache_clip_samples(dest_str.clone(), Arc::new(samples), sr);

        let _ = std::fs::remove_dir_all(&work_dir);
        final_dir_guard.disarm();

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
                midi_match_score: None,
                default_to_midi: false,
                midi_track: None,
            }],
            midi_tracks: Vec::new(),
            auto_apply_fx: request.auto_apply_fx,
            ai_engine_used: None,
        });
    }

    let Some(runner) = runner else {
        return Err("Demucs stem separator is not installed.".to_string());
    };

    // Step 4: Run shared Demucs stem separation (auto CUDA GPU first, fallback to CPU)
    let model = request.stem_mode.demucs_model();
    let demucs_out = work_dir.join("demucs_out");
    let (demucs_base, demucs_span) = if matches!(
        request.stem_mode,
        StemMode::StemsAndMidi | StemMode::Hybrid
    ) {
        (30.0, 30.0)
    } else {
        (30.0, 52.0)
    };
    let demucs_progress = ProgressRange {
        base: demucs_base,
        span: demucs_span,
    };

    let stem_folder = separate_demucs_stems(
        app,
        manager,
        &runner,
        model,
        &normalized_wav,
        &demucs_out,
        demucs_progress,
        format!(
            "Separating into {} stems ({model})...",
            request.stem_mode.expected_stems().len()
        ),
    )
    .await?;

    // Step 5: Locate stem WAVs, compute peaks, cache samples, and optionally transcribe MIDI
    let post_demucs_pct = demucs_base + demucs_span + 2.0;
    emit_progress(
        app,
        "analyzing",
        post_demucs_pct,
        "Building waveforms & aligning stems to Bar 1...",
        None,
    );

    let expected = request.stem_mode.expected_stems();
    let mut imported_stems: Vec<ImportedStemClip> = Vec::with_capacity(expected.len());
    let downbeat_offset_beats = first_downbeat_sec * (analysis_bpm as f64 / 60.0);
    let mut saved_drums_wav: Option<PathBuf> = None;

    for (idx, &stem_kind) in expected.iter().enumerate() {
        if manager.is_cancelled() {
            return Err("Import cancelled.".to_string());
        }
        let src_wav = stem_folder.join(format!("{stem_kind}.wav"));
        if !src_wav.is_file() {
            continue;
        }

        let dest_audio = persist_stem_as_mono_flac(app, &src_wav, &final_dir, stem_kind).await?;
        if stem_kind == "drums" {
            saved_drums_wav = Some(src_wav.clone());
        }

        let (samples, sr) = load_wav_mono(&src_wav)?;
        if samples.is_empty() {
            continue;
        }

        let duration_secs = samples.len() as f64 / (sr.max(1) as f64);
        // More waveform peaks for full-length songs so zooming stays crisp.
        let peak_bins = ((duration_secs * 6.0).round() as usize).clamp(180, 1200);
        let peaks = compute_waveform_peaks(&samples, peak_bins);

        let raw_midi_notes = if request.detect_bpm_and_midi
            && !request.stem_mode.uses_ai_full_midi()
            && request.stem_mode != StemMode::Hybrid
        {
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

        let dest_str = dest_audio.to_string_lossy().to_string();
        engine.cache_clip_samples(dest_str.clone(), Arc::new(samples), sr);

        imported_stems.push(ImportedStemClip {
            stem_kind: stem_kind.to_string(),
            name: format!("{} — {}", song_name, display_stem_name(stem_kind)),
            file_path: dest_str,
            sample_rate: sr,
            duration_secs,
            peaks,
            midi_notes,
            midi_match_score: None,
            default_to_midi: false,
            midi_track: None,
        });
    }

    // Step 6a (Smart Hybrid): Transcribe non-vocal stems, render quick mono preview buffers,
    // score each against its Demucs `.wav`, and activate MIDI for stems >= threshold.
    let mut smart_hybrid_engine: Option<String> = None;
    if request.stem_mode == StemMode::Hybrid && !imported_stems.is_empty() {
        let threshold = clamp_smart_hybrid_threshold(request.smart_hybrid_threshold);
        let hybrid_engine_label = evaluate_smart_hybrid_stems_in_place(
            app,
            manager,
            engine,
            &normalized_wav,
            &work_dir,
            &stem_folder,
            &mut imported_stems,
            analysis_bpm,
            detected_key.as_deref(),
            first_downbeat_sec,
            request.drum_and_bass_boost,
            request.auto_apply_fx,
            threshold,
        )
        .await?;
        smart_hybrid_engine = Some(hybrid_engine_label);
    }

    // Step 6b (StemsAndMidi): Reuse the Demucs WAVs in `stem_folder` before `work_dir` cleanup
    let (midi_tracks, ai_engine_used) = if request.stem_mode == StemMode::StemsAndMidi {
        let adtof_src = saved_drums_wav.as_deref().unwrap_or(&normalized_wav);
        let ai_opts = AiMidiPipelineOptions {
            mix_wav: &normalized_wav,
            adtof_source_wav: adtof_src,
            work_dir: &work_dir,
            final_dir: &final_dir,
            pre_separated_stems_dir: Some(&stem_folder),
            analysis_bpm,
            detected_key: detected_key.as_deref(),
            first_downbeat_sec,
            drum_and_bass_boost: request.drum_and_bass_boost,
            auto_enhance: request.auto_apply_fx,
            progress: ProgressRange {
                base: 60.0,
                span: 37.0,
            },
        };
        let (tracks, engine_label) = match run_stem_guided_full_midi_pipeline(app, manager, &runner, &ai_opts).await {
            Ok(res) => res,
            Err(err) => {
                if manager.is_cancelled() {
                    return Err(err);
                }
                run_ai_full_midi_pipeline(app, manager, &ai_opts).await?
            }
        };
        (tracks, Some(engine_label))
    } else {
        (Vec::new(), smart_hybrid_engine)
    };

    // Clean up temporary job folder (final lossless Mono FLAC stems live safely in `final_dir`).
    let _ = std::fs::remove_dir_all(&work_dir);

    if imported_stems.is_empty() && midi_tracks.is_empty() {
        return Err("No stem audio files or MIDI tracks were produced.".to_string());
    }
    final_dir_guard.disarm();

    let done_msg = if request.stem_mode == StemMode::Hybrid {
        let midi_active = imported_stems.iter().filter(|s| s.default_to_midi).count();
        let audio_active = imported_stems.len().saturating_sub(midi_active);
        format!(
            "Smart Hybrid ready for \"{song_name}\" ({midi_active} MIDI, {audio_active} Audio Stems)!"
        )
    } else if !midi_tracks.is_empty() {
        format!(
            "Imported {} stems + {} MIDI tracks for \"{song_name}\"!",
            imported_stems.len(),
            midi_tracks.len()
        )
    } else {
        format!("Imported {} stems for \"{song_name}\"!", imported_stems.len())
    };
    emit_progress(app, "done", 100.0, done_msg, None);

    Ok(ImportedSongResult {
        song_name,
        detected_bpm,
        bpm_confidence,
        detected_key,
        first_downbeat_sec,
        downbeats,
        stems: imported_stems,
        midi_tracks,
        auto_apply_fx: request.auto_apply_fx,
        ai_engine_used,
    })
}

/// Runs Smart Hybrid per-stem MIDI transcription + preview confidence gating in-place on
/// `imported_stems`. Vocals are always kept as synced Audio Stems; non-vocal stems (`drums`,
/// `bass`, `piano`, `guitar`, `other`) are transcribed, enhanced using the full 6-stem dynamics
/// map, preview-rendered at `22_050 Hz`, and scored against their own Demucs `.wav` stems.
#[cfg(desktop)]
#[allow(clippy::too_many_arguments)]
async fn evaluate_smart_hybrid_stems_in_place(
    app: &AppHandle,
    manager: &SongImportManager,
    engine: &AudioEngine,
    mix_wav: &Path,
    work_dir: &Path,
    final_dir: &Path,
    imported_stems: &mut [ImportedStemClip],
    analysis_bpm: f32,
    detected_key: Option<&str>,
    first_downbeat_sec: f64,
    drum_and_bass_boost: bool,
    auto_apply_fx: bool,
    threshold: f32,
) -> Result<String, String> {
    let safe_bpm = analysis_bpm.clamp(40.0, 240.0);
    let safe_db = first_downbeat_sec.max(0.0);
    let downbeat_offset_beats = safe_db * (safe_bpm as f64 / 60.0);

    let models_dir = ensure_mt3_models_dir(app).ok();
    let uv_ok = tokio::task::spawn_blocking(|| which_exists("uvx", &["--version"]))
        .await
        .unwrap_or(false);
    let yourmt3_ready = uv_ok
        && models_dir
            .as_deref()
            .map(has_yourmt3_checkpoint)
            .unwrap_or(false);
    let adtof_ready = drum_and_bass_boost
        && uv_ok
        && models_dir
            .as_deref()
            .map(has_adtof_marker)
            .unwrap_or(false);

    let mut engine_parts: Vec<String> = vec!["Smart Hybrid".to_string()];
    let mut collected_tracks: Vec<ParsedMidiTrack> = Vec::new();
    let total_stems = imported_stems.len().max(1);

    for (idx, stem) in imported_stems.iter().enumerate() {
        if manager.is_cancelled() {
            return Err("Import cancelled.".to_string());
        }
        let kind = stem.stem_kind.as_str();
        if kind == "vocals" {
            continue;
        }
        let wav_path = PathBuf::from(&stem.file_path);
        if !wav_path.is_file() {
            continue;
        }
        let pct_base = 63.0 + (idx as f32 / total_stems as f32) * 22.0;
        emit_progress(
            app,
            "transcribing",
            pct_base,
            format!("Transcribing {} stem for confidence check...", display_stem_name(kind)),
            None,
        );

        match kind {
            "drums" => {
                let d_path = wav_path.clone();
                let (rust_drums, active_win, drums_env) = tokio::task::spawn_blocking(move || {
                    let (samples, sr) = load_wav_mono(&d_path)?;
                    let active_win = detect_drum_active_window(&samples, sr);
                    let drums_env = AudioDynamicsEnvelope::from_samples(&samples, sr);
                    Ok::<_, String>((
                        transcribe_drum_stem_hybrid(&samples, sr, safe_bpm, safe_db),
                        active_win,
                        drums_env,
                    ))
                })
                .await
                .map_err(|e| format!("Smart Hybrid drum worker failed: {e}"))??;

                let mut adtof_hits: Vec<TranscribedNote> = Vec::new();
                if adtof_ready {
                    if let Some(ref m_dir) = models_dir {
                        let adtof_mid = work_dir.join("smart_hybrid_adtof_drums.mid");
                        if invoke_adtof_drums(
                            app,
                            manager,
                            &wav_path,
                            &adtof_mid,
                            m_dir,
                            pct_base + 1.5,
                            SONG_IMPORT_PROGRESS_EVENT,
                        )
                        .await
                        .is_ok()
                        {
                            let adtof_opts = MidiPostProcessOptions {
                                target_bpm: Some(safe_bpm),
                                first_downbeat_sec: safe_db,
                                min_note_duration_ms: 20.0,
                                dedup_window_ms: 20.0,
                                min_track_notes: 1,
                                smart_bass_split: false,
                                quantize_grid_beats: None,
                            };
                            if let Ok(Ok(ap)) = tokio::task::spawn_blocking(move || {
                                parse_midi_file(&adtof_mid, &adtof_opts)
                            })
                            .await
                            {
                                adtof_hits = ap.tracks.into_iter().flat_map(|t| t.notes).collect();
                            }
                        } else if manager.is_cancelled() {
                            return Err("Import cancelled.".to_string());
                        }
                    }
                }

                let mut fused_notes = fuse_hybrid_drums_with_env(
                    &adtof_hits,
                    &rust_drums.notes,
                    &[],
                    Some(&drums_env),
                    safe_bpm,
                    safe_db,
                    rust_drums.is_electronic_trap,
                );
                if let Some((win_start, win_end)) = active_win {
                    let secs_per_beat = 60.0 / (safe_bpm as f64);
                    fused_notes.retain(|n| {
                        let t_sec = n.start_beat * secs_per_beat + safe_db;
                        t_sec >= (win_start - 0.15) && t_sec <= (win_end + 0.25)
                    });
                }
                if !fused_notes.is_empty() {
                    let (bank, program, name, fx) = if rust_drums.is_electronic_trap {
                        (
                            HARP_STUDIO_SYNTH_BANK,
                            STUDIO_TRAP_DRUMS_PROGRAM,
                            "Trap / 808 Drums",
                            "trap-808-drums",
                        )
                    } else {
                        (128, 0, "Drum Kit", "cinematic-drums")
                    };
                    collected_tracks.push(ParsedMidiTrack {
                        name: name.to_string(),
                        preset: "drums".to_string(),
                        is_drum: true,
                        bank,
                        program,
                        suggested_fx_preset: Some(fx.to_string()),
                        suggested_fx_params: None,
                        sfz_instrument_id: None,
                        default_sidechain_duck: 0,
                        default_hall_send: 0,
                        source_stem: Some("drums".to_string()),
                        notes: fused_notes,
                        control_events: Vec::new(),
                        default_volume: 86,
                        default_pan: 0,
                    });
                }
            }
            "bass" => {
                let b_path = wav_path.clone();
                let prefer_discrete = collected_tracks
                    .iter()
                    .any(|t| t.is_drum && t.bank != HARP_STUDIO_SYNTH_BANK && t.notes.len() >= 16);
                let tracks = tokio::task::spawn_blocking(move || {
                    let (samples, sr) = load_wav_mono(&b_path)?;
                    let bass_res = transcribe_bass_stem(
                        &samples,
                        sr,
                        safe_bpm,
                        safe_db,
                        prefer_discrete,
                    );
                    if bass_res.notes.is_empty() {
                        Ok::<_, String>(Vec::new())
                    } else {
                        Ok(vec![build_bass_track_from_stem(bass_res)])
                    }
                })
                .await
                .map_err(|e| format!("Smart Hybrid bass worker failed: {e}"))??;
                collected_tracks.extend(tracks);
            }
            "piano" | "guitar" | "other" => {
                if yourmt3_ready {
                    if let Some(ref m_dir) = models_dir {
                        let out_mid = work_dir.join(format!("smart_hybrid_{kind}.mid"));
                        if let Ok(used_cuda) = run_yourmt3_transcribe(
                            app,
                            manager,
                            &YourMt3RunOptions {
                                input_wav: &wav_path,
                                output_mid: &out_mid,
                                models_dir: m_dir,
                                progress: ProgressRange {
                                    base: pct_base,
                                    span: 3.5,
                                },
                                event_channel: SONG_IMPORT_PROGRESS_EVENT,
                            },
                        )
                        .await
                        {
                            let tag = if used_cuda {
                                "YourMT3+ (CUDA)"
                            } else {
                                "YourMT3+ (CPU)"
                            };
                            if !engine_parts.iter().any(|p| p == tag) {
                                engine_parts.push(tag.to_string());
                            }
                            let guitar_timbre = if kind == "guitar" {
                                let g_path = wav_path.clone();
                                tokio::task::spawn_blocking(move || {
                                    load_wav_mono(&g_path)
                                        .map(|(s, sr)| classify_guitar_stem_timbre(&s, sr))
                                        .unwrap_or(GuitarTimbre::AcousticNylon)
                                })
                                .await
                                .unwrap_or(GuitarTimbre::AcousticNylon)
                            } else {
                                GuitarTimbre::AcousticNylon
                            };

                            let parse_opts = MidiPostProcessOptions {
                                target_bpm: Some(safe_bpm),
                                first_downbeat_sec: safe_db,
                                min_note_duration_ms: 35.0,
                                dedup_window_ms: 25.0,
                                min_track_notes: 4,
                                smart_bass_split: false,
                                quantize_grid_beats: None,
                            };
                            if let Ok(Ok(parsed)) = tokio::task::spawn_blocking(move || {
                                parse_midi_file(&out_mid, &parse_opts)
                            })
                            .await
                            {
                                let has_distorted_guitar_lead = kind == "guitar"
                                    && guitar_timbre == GuitarTimbre::DistortedElectric
                                    && parsed.tracks.iter().any(|t| {
                                        !t.is_drum
                                            && matches!(t.program, 24..=31 | 56..=67 | 80..=81)
                                    });
                                for mut tr in parsed.tracks {
                                    if tr.is_drum || (kind == "guitar" && tr.preset == "bass") {
                                        continue;
                                    }
                                    if has_distorted_guitar_lead {
                                        if matches!(tr.program, 24..=31 | 56..=67 | 80..=81) {
                                            tr.program = 30;
                                            tr.preset = "guitar".to_string();
                                            tr.name = "Rock Electric Guitar".to_string();
                                            tr.suggested_fx_preset =
                                                Some("rock-lead-amp".to_string());
                                        } else {
                                            continue;
                                        }
                                    } else if kind == "guitar"
                                        && guitar_timbre == GuitarTimbre::AcousticNylon
                                        && matches!(tr.program, 0..=7 | 24..=25)
                                    {
                                        tr.program = 24;
                                        tr.preset = "guitar".to_string();
                                        tr.name = "Nylon Guitar".to_string();
                                        tr.suggested_fx_preset =
                                            Some("nylon-oud-pluck".to_string());
                                    } else if kind == "guitar"
                                        && guitar_timbre == GuitarTimbre::CleanElectric
                                        && matches!(tr.program, 0..=7 | 24..=28)
                                    {
                                        tr.program = 27;
                                        tr.preset = "guitar".to_string();
                                        tr.name = "Clean Electric Guitar".to_string();
                                        tr.suggested_fx_preset = Some("dreamy-guitar".to_string());
                                    }
                                    tr.source_stem = Some(kind.to_string());
                                    collected_tracks.push(tr);
                                }
                            }
                            continue;
                        } else if manager.is_cancelled() {
                            return Err("Import cancelled.".to_string());
                        }
                    }
                }

                // Pure-Rust fallback when YourMT3+ is unavailable
                let m_path = wav_path.clone();
                let kind_owned = kind.to_string();
                let fallback_notes = tokio::task::spawn_blocking(move || {
                    let (samples, sr) = load_wav_mono(&m_path)?;
                    let (lo, hi) = match kind_owned.as_str() {
                        "guitar" => (40, 84),
                        "piano" => (36, 96),
                        _ => (48, 84),
                    };
                    let raw = transcribe_melodic_stem(&samples, sr, safe_bpm, lo, hi);
                    let shifted: Vec<TranscribedNote> = if downbeat_offset_beats > 0.001 {
                        raw.into_iter()
                            .filter_map(|mut n| {
                                let end = n.start_beat + n.duration_beats - downbeat_offset_beats;
                                if end <= 0.05 {
                                    return None;
                                }
                                let s = (n.start_beat - downbeat_offset_beats).max(0.0);
                                n.start_beat = s;
                                n.duration_beats = (end - s).max(0.125);
                                Some(n)
                            })
                            .collect()
                    } else {
                        raw
                    };
                    Ok::<_, String>(shifted)
                })
                .await
                .map_err(|e| format!("Smart Hybrid fallback worker failed: {e}"))??;

                if !fallback_notes.is_empty() {
                    let (preset, program, name, fx) = match kind {
                        "piano" => ("piano", 0, "Acoustic Grand Piano", "warm-piano-hall"),
                        "guitar" => ("guitar", 27, "Electric Guitar", "dreamy-guitar"),
                        _ => ("synth", 81, "Lead Synth", "lush-synth-space"),
                    };
                    collected_tracks.push(ParsedMidiTrack {
                        name: name.to_string(),
                        preset: preset.to_string(),
                        is_drum: false,
                        bank: 0,
                        program,
                        suggested_fx_preset: Some(fx.to_string()),
                        suggested_fx_params: None,
                        sfz_instrument_id: None,
                        default_sidechain_duck: 0,
                        default_hall_send: 15,
                        source_stem: Some(kind.to_string()),
                        notes: fallback_notes,
                        control_events: Vec::new(),
                        default_volume: 76,
                        default_pan: 0,
                    });
                }
            }
            _ => {}
        }
    }

    // Enhance all candidate tracks together against the full 6-stem dynamics map
    let mut enhanced_tracks = if auto_apply_fx && !collected_tracks.is_empty() {
        let mix_owned = mix_wav.to_path_buf();
        let dir_owned = final_dir.to_path_buf();
        let key_owned = detected_key.map(|s| s.to_string());
        tokio::task::spawn_blocking(move || {
            let candidates = [
                ("drums", dir_owned.join("drums.wav")),
                ("bass", dir_owned.join("bass.wav")),
                ("guitar", dir_owned.join("guitar.wav")),
                ("piano", dir_owned.join("piano.wav")),
                ("other", dir_owned.join("other.wav")),
                ("vocals", dir_owned.join("vocals.wav")),
            ];
            let stem_refs: Vec<(&str, &Path)> = candidates
                .iter()
                .filter(|(_, p)| p.is_file())
                .map(|(k, p)| (*k, p.as_path()))
                .collect();
            match crate::audio::dynamics::StemDynamicsMap::from_mix_and_stems(
                &mix_owned,
                &stem_refs,
            ) {
                Ok(stem_map) => crate::midi_import::enhance_ai_midi_tracks_with_stems(
                    collected_tracks,
                    &stem_map,
                    safe_bpm,
                    safe_db,
                    key_owned.as_deref(),
                ),
                Err(_) => collected_tracks,
            }
        })
        .await
        .map_err(|e| format!("Smart Hybrid enhancement failed: {e}"))?
    } else {
        collected_tracks
    };

    let sfz_reg = engine.sfz_registry();
    if let Ok((storage, _)) = crate::sfz_packs::resolve_pack_storage_dir(app) {
        let is_trap = enhanced_tracks
            .iter()
            .any(|t| t.is_drum && t.bank == HARP_STUDIO_SYNTH_BANK);
        let installed = crate::sfz_packs::list_installed_sfz_instrument_ids(&storage);
        apply_installed_sfz_routing(&mut enhanced_tracks, &installed, is_trap);
        // Ensure any routed SFZ instruments are cached in `sfz_reg` so preview scoring uses
        // the exact same SFZ samples as live playback.
        for tr in &enhanced_tracks {
            if let Some(ref sfz_id) = tr.sfz_instrument_id {
                if sfz_reg.get_cached(sfz_id).is_none() {
                    if let Some(entry) =
                        crate::sfz_packs::resolve_sfz_instrument(&storage, sfz_id)
                    {
                        let _ = sfz_reg.get_or_load(
                            &entry.id,
                            &entry.name,
                            &entry.sfz_path,
                            &entry.pack_root,
                        );
                    }
                }
            }
        }
    }

    let sf_rom = engine.active_soundfont_rom();

    // Score each non-vocal stem's rendered MIDI preview against its Demucs WAV
    for (idx, stem) in imported_stems.iter_mut().enumerate() {
        if manager.is_cancelled() {
            return Err("Import cancelled.".to_string());
        }
        if stem.stem_kind == "vocals" {
            stem.midi_match_score = None;
            stem.default_to_midi = false;
            stem.midi_track = None;
            continue;
        }
        let pct = 86.0 + (idx as f32 / total_stems as f32) * 12.0;
        emit_progress(
            app,
            "analyzing",
            pct,
            format!(
                "Scoring {} MIDI accuracy against audio stem...",
                display_stem_name(&stem.stem_kind)
            ),
            None,
        );

        let stem_tracks: Vec<ParsedMidiTrack> = enhanced_tracks
            .iter()
            .filter(|t| t.source_stem.as_deref() == Some(stem.stem_kind.as_str()))
            .cloned()
            .collect();
        if stem_tracks.is_empty() {
            stem.midi_match_score = Some(0.0);
            stem.default_to_midi = false;
            stem.midi_track = None;
            continue;
        }

        let wav_path = PathBuf::from(&stem.file_path);
        let kind_owned = stem.stem_kind.clone();
        let sf_clone = sf_rom.clone();
        let sfz_clone = sfz_reg.clone();
        let (score, default_midi, picked_track) = tokio::task::spawn_blocking(move || {
            let (samples, sr) = load_wav_mono(&wav_path)?;
            Ok::<_, String>(evaluate_smart_hybrid_candidate(
                &kind_owned,
                &samples,
                sr,
                safe_bpm,
                safe_db,
                threshold,
                stem_tracks,
                sf_clone,
                Some(sfz_clone),
            ))
        })
        .await
        .map_err(|e| format!("Smart Hybrid scoring worker failed: {e}"))??;

        stem.midi_match_score = score;
        stem.default_to_midi = default_midi;
        stem.midi_track = picked_track;
    }

    Ok(engine_parts.join(" + "))
}

fn build_bass_track_from_stem(bass_res: BassStemTranscription) -> ParsedMidiTrack {
    let (bank, program, name, fx_preset, default_volume) = if bass_res.is_808_sub {
        (
            HARP_STUDIO_SYNTH_BANK,
            STUDIO_808_BASS_PROGRAM,
            "808 Sub Bass",
            "sub-bass-glue",
            82,
        )
    } else if bass_res.is_picked {
        (0, 34, "Picked Bass", "electric-bass-punch", 78)
    } else {
        (0, 33, "Finger Bass", "electric-bass-punch", 78)
    };
    ParsedMidiTrack {
        name: name.to_string(),
        preset: "bass".to_string(),
        is_drum: false,
        bank,
        program,
        suggested_fx_preset: Some(fx_preset.to_string()),
        suggested_fx_params: None,
        sfz_instrument_id: None,
        default_sidechain_duck: 0,
        default_hall_send: 0,
        source_stem: Some("bass".to_string()),
        notes: bass_res.notes,
        control_events: bass_res.control_events,
        default_volume,
        default_pan: 0,
    }
}

/// Infers a canonical stem kind (`drums`, `bass`, `guitar`, `piano`, `vocals`, or `other`)
/// from a stem audio file's filename so legacy saved projects without explicit `stemKind`
/// metadata still work seamlessly with per-track "Extract MIDI".
pub fn infer_stem_kind_from_path(path: &Path) -> &'static str {
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    if stem.contains("drum") || stem.contains("perc") {
        "drums"
    } else if stem.contains("bass") {
        "bass"
    } else if stem.contains("guitar") {
        "guitar"
    } else if stem.contains("piano") || stem.contains("keys") {
        "piano"
    } else if stem.contains("vocal") || stem.contains("vox") {
        "vocals"
    } else {
        "other"
    }
}

/// Pure-Rust single-stem MIDI extractor for `"drums"` and `"bass"`, aligned to `first_downbeat_sec`.
#[cfg(desktop)]
pub fn extract_pure_rust_stem_tracks(
    stem_kind: &str,
    samples: &[f32],
    sr: u32,
    bpm: f32,
    first_downbeat_sec: f64,
) -> Result<Vec<ParsedMidiTrack>, String> {
    let safe_bpm = bpm.clamp(40.0, 240.0);
    let safe_db = first_downbeat_sec.max(0.0);
    match stem_kind {
        "bass" => {
            let bass_res = transcribe_bass_stem_808(samples, sr, safe_bpm, safe_db);
            if bass_res.notes.is_empty() {
                Ok(Vec::new())
            } else {
                Ok(vec![build_bass_track_from_stem(bass_res)])
            }
        }
        "drums" => {
            let rust_drums = transcribe_drum_stem_hybrid(samples, sr, safe_bpm, safe_db);
            let active_win = detect_drum_active_window(samples, sr);
            let drums_env = AudioDynamicsEnvelope::from_samples(samples, sr);
            let mut fused_notes = fuse_hybrid_drums_with_env(
                &[],
                &rust_drums.notes,
                &[],
                Some(&drums_env),
                safe_bpm,
                safe_db,
                rust_drums.is_electronic_trap,
            );
            if let Some((win_start, win_end)) = active_win {
                let secs_per_beat = 60.0 / (safe_bpm as f64);
                fused_notes.retain(|n| {
                    let t_sec = n.start_beat * secs_per_beat + safe_db;
                    t_sec >= (win_start - 0.15) && t_sec <= (win_end + 0.25)
                });
            }
            if fused_notes.is_empty() {
                return Ok(Vec::new());
            }
            let (bank, program, name, fx) = if rust_drums.is_electronic_trap {
                (
                    HARP_STUDIO_SYNTH_BANK,
                    STUDIO_TRAP_DRUMS_PROGRAM,
                    "Trap / 808 Drums",
                    "trap-808-drums",
                )
            } else {
                (128, 0, "Drum Kit", "cinematic-drums")
            };
            Ok(vec![ParsedMidiTrack {
                name: name.to_string(),
                preset: "drums".to_string(),
                is_drum: true,
                bank,
                program,
                suggested_fx_preset: Some(fx.to_string()),
                suggested_fx_params: None,
                sfz_instrument_id: None,
                default_sidechain_duck: 0,
                default_hall_send: 0,
                source_stem: Some("drums".to_string()),
                notes: fused_notes,
                control_events: Vec::new(),
                default_volume: 86,
                default_pan: 0,
            }])
        }
        _ => Err(format!(
            "Stem kind '{stem_kind}' requires AI melodic transcription."
        )),
    }
}

/// Runs single-stem MIDI transcription for Hybrid Mode's per-track "Extract MIDI" button.
/// Aligns all extracted notes to `request.first_downbeat_sec` using `request.bpm`, applies
/// stem-guided dynamics/FX enhancement and installed SFZ routing, and returns editable MIDI tracks.
pub async fn extract_single_stem_midi(
    app: AppHandle,
    manager: &SongImportManager,
    request: ExtractStemMidiRequest,
) -> Result<ExtractStemMidiResult, String> {
    #[cfg(mobile)]
    {
        let _ = (app, manager, request);
        return Err("Single-stem MIDI extraction is available on desktop builds.".to_string());
    }

    #[cfg(desktop)]
    {
        struct ManagerRunGuard<'a>(&'a SongImportManager);
        impl Drop for ManagerRunGuard<'_> {
            fn drop(&mut self) {
                self.0.finish_run();
            }
        }
        manager.reset_for_run()?;
        let _run_guard = ManagerRunGuard(manager);

        let wav_path = PathBuf::from(request.file_path.trim());
        if !wav_path.is_file() {
            return Err(format!("Stem audio file not found: {}", wav_path.display()));
        }

        let canonical_kind = request
            .stem_kind
            .as_deref()
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty() && s != "full")
            .unwrap_or_else(|| infer_stem_kind_from_path(&wav_path).to_string());
        let safe_bpm = if request.bpm.is_finite() && request.bpm > 1.0 {
            request.bpm.clamp(40.0, 240.0)
        } else {
            120.0
        };
        let safe_db = if request.first_downbeat_sec.is_finite() {
            request.first_downbeat_sec.max(0.0)
        } else {
            0.0
        };

        let imports_root = project_audio_dir(&app)?.join("imports");
        std::fs::create_dir_all(&imports_root)
            .map_err(|e| format!("Failed to create imports folder: {e}"))?;
        let work_dir = imports_root.join(next_extract_job_dir_name());
        std::fs::create_dir_all(&work_dir)
            .map_err(|e| format!("Failed to create extract job folder: {e}"))?;
        let _work_dir_guard = TempDirGuard::new(work_dir.clone());

        let mut engine_parts: Vec<String> = Vec::new();
        let mut collected_tracks: Vec<ParsedMidiTrack> = Vec::new();

        match canonical_kind.as_str() {
            "drums" => {
                let d_path = wav_path.clone();
                let (rust_drums, active_win, drums_env) = tokio::task::spawn_blocking(move || {
                    let (samples, sr) = load_wav_mono(&d_path)?;
                    let active_win = detect_drum_active_window(&samples, sr);
                    let drums_env = AudioDynamicsEnvelope::from_samples(&samples, sr);
                    Ok::<_, String>((
                        transcribe_drum_stem_hybrid(&samples, sr, safe_bpm, safe_db),
                        active_win,
                        drums_env,
                    ))
                })
                .await
                .map_err(|e| format!("Drum extraction worker failed: {e}"))??;
                engine_parts.push("Hybrid Drums".to_string());

                let mut adtof_hits: Vec<TranscribedNote> = Vec::new();
                if let Ok(models_dir) = ensure_mt3_models_dir(&app) {
                    if has_adtof_marker(&models_dir) {
                        let adtof_mid = work_dir.join("adtof_single_drums.mid");
                        if invoke_adtof_drums(
                            &app,
                            manager,
                            &wav_path,
                            &adtof_mid,
                            &models_dir,
                            65.0,
                            STEM_EXTRACT_PROGRESS_EVENT,
                        )
                        .await
                        .is_ok()
                        {
                            let adtof_opts = MidiPostProcessOptions {
                                target_bpm: Some(safe_bpm),
                                first_downbeat_sec: safe_db,
                                min_note_duration_ms: 20.0,
                                dedup_window_ms: 20.0,
                                min_track_notes: 1,
                                smart_bass_split: false,
                                quantize_grid_beats: None,
                            };
                            if let Ok(Ok(ap)) = tokio::task::spawn_blocking(move || {
                                parse_midi_file(&adtof_mid, &adtof_opts)
                            })
                            .await
                            {
                                adtof_hits = ap.tracks.into_iter().flat_map(|t| t.notes).collect();
                                if !adtof_hits.is_empty() {
                                    engine_parts.push("ADTOF".to_string());
                                }
                            }
                        }
                    }
                }

                let mut fused_notes = fuse_hybrid_drums_with_env(
                    &adtof_hits,
                    &rust_drums.notes,
                    &[],
                    Some(&drums_env),
                    safe_bpm,
                    safe_db,
                    rust_drums.is_electronic_trap,
                );
                if let Some((win_start, win_end)) = active_win {
                    let secs_per_beat = 60.0 / (safe_bpm as f64);
                    fused_notes.retain(|n| {
                        let t_sec = n.start_beat * secs_per_beat + safe_db;
                        t_sec >= (win_start - 0.15) && t_sec <= (win_end + 0.25)
                    });
                }
                if !fused_notes.is_empty() {
                    let (bank, program, name, fx) = if rust_drums.is_electronic_trap {
                        (
                            HARP_STUDIO_SYNTH_BANK,
                            STUDIO_TRAP_DRUMS_PROGRAM,
                            "Trap / 808 Drums",
                            "trap-808-drums",
                        )
                    } else {
                        (128, 0, "Drum Kit", "cinematic-drums")
                    };
                    collected_tracks.push(ParsedMidiTrack {
                        name: name.to_string(),
                        preset: "drums".to_string(),
                        is_drum: true,
                        bank,
                        program,
                        suggested_fx_preset: Some(fx.to_string()),
                        suggested_fx_params: None,
                        sfz_instrument_id: None,
                        default_sidechain_duck: 0,
                        default_hall_send: 0,
                        source_stem: Some("drums".to_string()),
                        notes: fused_notes,
                        control_events: Vec::new(),
                        default_volume: 86,
                        default_pan: 0,
                    });
                }
            }
            "bass" => {
                let b_path = wav_path.clone();
                let tracks = tokio::task::spawn_blocking(move || {
                    let (samples, sr) = load_wav_mono(&b_path)?;
                    extract_pure_rust_stem_tracks("bass", &samples, sr, safe_bpm, safe_db)
                })
                .await
                .map_err(|e| format!("Bass extraction worker failed: {e}"))??;
                engine_parts.push("Rust Bass Tracker".to_string());
                collected_tracks.extend(tracks);
            }
            _ => {
                let uv_ok = tokio::task::spawn_blocking(|| which_exists("uvx", &["--version"]))
                    .await
                    .unwrap_or(false);
                if !uv_ok {
                    return Err(
                        "Extracting melodic MIDI requires `uv` (`uvx` not found). Install `uv` or set up the AI MIDI Engine in the Plugins tab."
                            .to_string(),
                    );
                }
                let models_dir = ensure_mt3_models_dir(&app)?;
                if !has_yourmt3_checkpoint(&models_dir) {
                    return Err(
                        "AI MIDI Engine (YourMT3+) is not installed yet. Open the Plugins tab to install it first."
                            .to_string(),
                    );
                }

                let out_mid = work_dir.join(format!("extract_{canonical_kind}.mid"));
                let used_cuda = run_yourmt3_transcribe(
                    &app,
                    manager,
                    &YourMt3RunOptions {
                        input_wav: &wav_path,
                        output_mid: &out_mid,
                        models_dir: &models_dir,
                        progress: ProgressRange {
                            base: 10.0,
                            span: 75.0,
                        },
                        event_channel: STEM_EXTRACT_PROGRESS_EVENT,
                    },
                )
                .await?;
                engine_parts.push(if used_cuda {
                    "YourMT3+ (CUDA)".to_string()
                } else {
                    "YourMT3+ (CPU)".to_string()
                });

                let guitar_timbre = if canonical_kind == "guitar" {
                    let g_path = wav_path.clone();
                    tokio::task::spawn_blocking(move || {
                        load_wav_mono(&g_path)
                            .map(|(s, sr)| classify_guitar_stem_timbre(&s, sr))
                            .unwrap_or(GuitarTimbre::AcousticNylon)
                    })
                    .await
                    .unwrap_or(GuitarTimbre::AcousticNylon)
                } else {
                    GuitarTimbre::AcousticNylon
                };

                let parse_opts = MidiPostProcessOptions {
                    target_bpm: Some(safe_bpm),
                    first_downbeat_sec: safe_db,
                    min_note_duration_ms: 35.0,
                    dedup_window_ms: 25.0,
                    min_track_notes: 4,
                    smart_bass_split: false,
                    quantize_grid_beats: None,
                };
                let parsed = tokio::task::spawn_blocking(move || {
                    parse_midi_file(&out_mid, &parse_opts)
                })
                .await
                .map_err(|e| format!("MIDI parser worker failed: {e}"))??;

                let has_distorted_guitar_lead = canonical_kind == "guitar"
                    && guitar_timbre == GuitarTimbre::DistortedElectric
                    && parsed.tracks.iter().any(|t| {
                        !t.is_drum && matches!(t.program, 24..=31 | 56..=67 | 80..=81)
                    });

                for mut tr in parsed.tracks {
                    if tr.is_drum || (canonical_kind == "guitar" && tr.preset == "bass") {
                        continue;
                    }
                    if has_distorted_guitar_lead {
                        if matches!(tr.program, 24..=31 | 56..=67 | 80..=81) {
                            tr.program = 30;
                            tr.preset = "guitar".to_string();
                            tr.name = "Rock Electric Guitar".to_string();
                            tr.suggested_fx_preset = Some("rock-lead-amp".to_string());
                        } else {
                            continue;
                        }
                    } else if canonical_kind == "guitar"
                        && guitar_timbre == GuitarTimbre::AcousticNylon
                        && matches!(tr.program, 0..=7 | 24..=25)
                    {
                        tr.program = 24;
                        tr.preset = "guitar".to_string();
                        tr.name = "Nylon Guitar".to_string();
                        tr.suggested_fx_preset = Some("nylon-oud-pluck".to_string());
                    } else if canonical_kind == "guitar"
                        && guitar_timbre == GuitarTimbre::CleanElectric
                        && matches!(tr.program, 0..=7 | 24..=28)
                    {
                        tr.program = 27;
                        tr.preset = "guitar".to_string();
                        tr.name = "Clean Electric Guitar".to_string();
                        tr.suggested_fx_preset = Some("dreamy-guitar".to_string());
                    } else if canonical_kind == "guitar"
                        && guitar_timbre == GuitarTimbre::DistortedElectric
                        && matches!(tr.program, 0..=7 | 24..=31 | 56..=67 | 80..=81)
                    {
                        tr.program = 30;
                        tr.preset = "guitar".to_string();
                        tr.name = "Rock Electric Guitar".to_string();
                        tr.suggested_fx_preset = Some("rock-lead-amp".to_string());
                    } else if canonical_kind == "vocals" {
                        tr.name = format!("Lead / {}", tr.name);
                    }
                    tr.source_stem = Some(canonical_kind.clone());
                    collected_tracks.push(tr);
                }

                if canonical_kind == "guitar" && has_basic_pitch_marker(&models_dir) {
                    let bp_mid = work_dir.join("basic_pitch_single_guitar.mid");
                    if invoke_basic_pitch_guitar(
                        &app,
                        manager,
                        &wav_path,
                        &bp_mid,
                        &models_dir,
                        safe_bpm,
                        90.0,
                        STEM_EXTRACT_PROGRESS_EVENT,
                    )
                    .await
                    .is_ok()
                    {
                        let bp_opts = MidiPostProcessOptions {
                            target_bpm: Some(safe_bpm),
                            first_downbeat_sec: safe_db,
                            min_note_duration_ms: 30.0,
                            dedup_window_ms: 20.0,
                            min_track_notes: 4,
                            smart_bass_split: false,
                            quantize_grid_beats: None,
                        };
                        if let Ok(Ok(bp_parsed)) = tokio::task::spawn_blocking(move || {
                            parse_midi_file(&bp_mid, &bp_opts)
                        })
                        .await
                        {
                            if bp_parsed.tracks.iter().any(|t| !t.is_drum && !t.notes.is_empty()) {
                                collected_tracks = crate::midi_import::fuse_guitar_transcriptions(
                                    collected_tracks,
                                    &bp_parsed.tracks,
                                    safe_bpm,
                                    guitar_timbre,
                                );
                                engine_parts.push("Basic Pitch".to_string());
                            }
                        }
                    }
                }
            }
        }

        let mut final_tracks = if request.auto_apply_fx && !collected_tracks.is_empty() {
            let env_wav = wav_path.clone();
            let kind_owned = canonical_kind.clone();
            let key_owned = request.detected_key.clone();
            tokio::task::spawn_blocking(move || {
                let stem_refs = [(kind_owned.as_str(), env_wav.as_path())];
                match crate::audio::dynamics::StemDynamicsMap::from_mix_and_stems(
                    &env_wav,
                    &stem_refs,
                ) {
                    Ok(stem_map) => crate::midi_import::enhance_ai_midi_tracks_with_stems(
                        collected_tracks,
                        &stem_map,
                        safe_bpm,
                        safe_db,
                        key_owned.as_deref(),
                    ),
                    Err(_) => collected_tracks,
                }
            })
            .await
            .map_err(|e| format!("Stem MIDI enhancement worker failed: {e}"))?
        } else {
            collected_tracks
        };

        if let Ok((storage, _)) = crate::sfz_packs::resolve_pack_storage_dir(&app) {
            let is_trap = final_tracks
                .iter()
                .any(|t| t.is_drum && t.bank == HARP_STUDIO_SYNTH_BANK);
            let installed = crate::sfz_packs::list_installed_sfz_instrument_ids(&storage);
            apply_installed_sfz_routing(&mut final_tracks, &installed, is_trap);
        }
        cap_single_stem_extracted_volumes(&mut final_tracks);

        final_tracks.retain(|t| !t.notes.is_empty());
        if final_tracks.is_empty() {
            return Err(format!(
                "No playable MIDI notes were detected in the {canonical_kind} stem."
            ));
        }

        Ok(ExtractStemMidiResult {
            stem_kind: canonical_kind,
            tracks: final_tracks,
            ai_engine_used: engine_parts.join(" + "),
        })
    }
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
        assert_eq!(StemMode::Full.demucs_model(), "none");
        assert!(!StemMode::Full.needs_demucs());
        assert!(!StemMode::Full.uses_ai_full_midi());

        assert_eq!(StemMode::Four.demucs_model(), "htdemucs");
        assert!(StemMode::Four.needs_demucs());
        assert!(!StemMode::Four.uses_ai_full_midi());
        assert_eq!(
            StemMode::Four.expected_stems(),
            &["drums", "bass", "vocals", "other"]
        );

        assert_eq!(StemMode::Six.demucs_model(), "htdemucs_6s");
        assert!(StemMode::Six.needs_demucs());
        assert_eq!(
            StemMode::Six.expected_stems(),
            &["drums", "bass", "vocals", "guitar", "piano", "other"]
        );

        assert_eq!(StemMode::FullMidi.demucs_model(), "none");
        assert!(!StemMode::FullMidi.needs_demucs());
        assert!(StemMode::FullMidi.uses_ai_full_midi());
        assert!(StemMode::FullMidi.expected_stems().is_empty());

        assert_eq!(StemMode::StemsAndMidi.demucs_model(), "htdemucs");
        assert!(StemMode::StemsAndMidi.needs_demucs());
        assert!(StemMode::StemsAndMidi.uses_ai_full_midi());
        assert_eq!(
            StemMode::StemsAndMidi.expected_stems(),
            &["drums", "bass", "vocals", "other"]
        );
    }

    #[test]
    fn stem_mode_hybrid_uses_six_stem_demucs_without_full_midi() {
        assert_eq!(StemMode::Hybrid.demucs_model(), "htdemucs_6s");
        assert!(StemMode::Hybrid.needs_demucs());
        assert!(!StemMode::Hybrid.uses_ai_full_midi());
        assert_eq!(
            StemMode::Hybrid.expected_stems(),
            &["drums", "bass", "vocals", "guitar", "piano", "other"]
        );

        let serialized = serde_json::to_string(&StemMode::Hybrid).expect("serialize hybrid");
        assert_eq!(serialized, "\"hybrid\"");
        let parsed: StemMode = serde_json::from_str("\"hybrid\"").expect("deserialize hybrid");
        assert_eq!(parsed, StemMode::Hybrid);
    }

    #[test]
    fn smart_hybrid_request_defaults_threshold_to_82() {
        let json = r#"{
            "source": { "kind": "localFile", "path": "C:/music/test.mp3" },
            "stemMode": "hybrid"
        }"#;
        let req: SongImportRequest = serde_json::from_str(json).expect("parse hybrid req");
        assert!((req.smart_hybrid_threshold - 82.0).abs() < 1e-5);
    }

    #[test]
    fn smart_hybrid_clamp_threshold_bounds() {
        assert!((clamp_smart_hybrid_threshold(f32::NAN) - 82.0).abs() < 1e-5);
        assert!((clamp_smart_hybrid_threshold(10.0) - 50.0).abs() < 1e-5);
        assert!((clamp_smart_hybrid_threshold(82.0) - 82.0).abs() < 1e-5);
        assert!((clamp_smart_hybrid_threshold(105.0) - 99.0).abs() < 1e-5);
    }

    #[test]
    fn smart_hybrid_display_score_never_rounds_sub_threshold_up_to_threshold() {
        // Sub-threshold scores like 81.96 or 81.55 with threshold 82.0 must stay strictly < 82.0
        assert!(round_smart_hybrid_display_score(81.96, false, 82.0) < 82.0);
        assert!(round_smart_hybrid_display_score(81.55, false, 82.0) < 82.0);
        assert!((round_smart_hybrid_display_score(81.96, false, 82.0) - 81.9).abs() < 1e-4);
        // Passing scores round normally to 1 decimal
        assert!((round_smart_hybrid_display_score(82.04, true, 82.0) - 82.0).abs() < 1e-4);
        assert!((round_smart_hybrid_display_score(87.58, true, 82.0) - 87.6).abs() < 1e-4);
    }

    #[test]
    fn smart_hybrid_select_primary_stem_midi_track_picks_dominant_non_empty_track() {
        let make = |name: &str, count: usize| ParsedMidiTrack {
            name: name.to_string(),
            preset: "strings".to_string(),
            is_drum: false,
            bank: 0,
            program: 48,
            suggested_fx_preset: None,
            suggested_fx_params: None,
            sfz_instrument_id: None,
            default_sidechain_duck: 0,
            default_hall_send: 20,
            source_stem: Some("other".to_string()),
            notes: (0..count)
                .map(|i| TranscribedNote {
                    pitch: 60,
                    start_beat: i as f64,
                    duration_beats: 0.5,
                    velocity: 90,
                    label: "C4".to_string(),
                })
                .collect(),
            control_events: Vec::new(),
            default_volume: 76,
            default_pan: 0,
        };
        assert!(select_primary_stem_midi_track("other", Vec::new()).is_none());
        assert!(select_primary_stem_midi_track("vocals", vec![make("Lead", 10)]).is_none());
        let picked = select_primary_stem_midi_track("other", vec![make("Pad", 4), make("Strings", 18)])
            .expect("should pick dominant track");
        assert_eq!(picked.name, "Strings");
        assert_eq!(picked.notes.len(), 18);
    }

    #[test]
    fn smart_hybrid_select_primary_stem_midi_track_merges_split_bass_tracks() {
        let short_bass = ParsedMidiTrack {
            name: "Picked Bass".to_string(),
            preset: "bass".to_string(),
            is_drum: false,
            bank: 0,
            program: 34,
            suggested_fx_preset: Some("electric-bass-punch".to_string()),
            suggested_fx_params: None,
            sfz_instrument_id: None,
            default_sidechain_duck: 0,
            default_hall_send: 0,
            source_stem: Some("bass".to_string()),
            notes: vec![
                TranscribedNote {
                    pitch: 43,
                    start_beat: 0.0,
                    duration_beats: 0.5,
                    velocity: 95,
                    label: "G2".to_string(),
                },
                TranscribedNote {
                    pitch: 46,
                    start_beat: 1.0,
                    duration_beats: 0.5,
                    velocity: 92,
                    label: "A#2".to_string(),
                },
            ],
            control_events: vec![
                crate::midi_import::TranscribedControlEvent {
                    beat: 2.5,
                    kind: crate::audio::sequencer::ControlEventKind::Cc {
                        controller: 11,
                        value: 10,
                    },
                },
                crate::midi_import::TranscribedControlEvent {
                    beat: 0.5,
                    kind: crate::audio::sequencer::ControlEventKind::PitchBend { value: 8400 },
                },
            ],
            default_volume: 86,
            default_pan: 0,
        };
        let drone_bass = ParsedMidiTrack {
            name: "Sub / Bowed Bass Drone".to_string(),
            preset: "bass".to_string(),
            is_drum: false,
            bank: 0,
            program: 43,
            suggested_fx_preset: Some("sub-bass-glue".to_string()),
            suggested_fx_params: None,
            sfz_instrument_id: None,
            default_sidechain_duck: 0,
            default_hall_send: 0,
            source_stem: Some("bass".to_string()),
            notes: vec![TranscribedNote {
                pitch: 43,
                start_beat: 2.0,
                duration_beats: 6.0,
                velocity: 90,
                label: "G2".to_string(),
            }],
            control_events: vec![crate::midi_import::TranscribedControlEvent {
                beat: 2.0,
                kind: crate::audio::sequencer::ControlEventKind::Cc {
                    controller: 11,
                    value: 120,
                },
            }],
            default_volume: 78,
            default_pan: 0,
        };
        let merged = select_primary_stem_midi_track("bass", vec![short_bass, drone_bass])
            .expect("merged bass track");
        assert_eq!(merged.notes.len(), 3, "must preserve all split bass notes");
        // Dedicated bass instrument (Picked Bass prog 34) is preferred over bowed drone split (prog 43)
        assert_eq!(merged.program, 34);
        assert!(
            !merged.control_events.iter().any(|ev| matches!(
                ev.kind,
                crate::audio::sequencer::ControlEventKind::Cc { controller: 11, .. }
            )),
            "conflicting CC11 Expression envelopes must be cleared when merging split bass tracks"
        );
        assert!(
            merged.control_events.iter().any(|ev| matches!(
                ev.kind,
                crate::audio::sequencer::ControlEventKind::PitchBend { .. }
            )),
            "PitchBend glides must be preserved"
        );
    }

    #[test]
    fn smart_hybrid_gate_always_keeps_vocals_as_audio() {
        let samples = vec![0.25f32; 48_000 * 3];
        let dummy = ParsedMidiTrack {
            name: "Lead".to_string(),
            preset: "synth".to_string(),
            is_drum: false,
            bank: 0,
            program: 80,
            suggested_fx_preset: None,
            suggested_fx_params: None,
            sfz_instrument_id: None,
            default_sidechain_duck: 0,
            default_hall_send: 0,
            source_stem: Some("vocals".to_string()),
            notes: vec![TranscribedNote {
                pitch: 60,
                start_beat: 0.0,
                duration_beats: 2.0,
                velocity: 100,
                label: "C4".to_string(),
            }],
            control_events: Vec::new(),
            default_volume: 80,
            default_pan: 0,
        };
        let (score, default_midi, track) = evaluate_smart_hybrid_candidate(
            "vocals",
            &samples,
            48_000,
            120.0,
            0.0,
            82.0,
            vec![dummy],
            None,
            None,
        );
        assert!(score.is_none());
        assert!(!default_midi);
        assert!(track.is_none());
    }

    #[test]
    fn song_import_request_deserializes_legacy_and_full_midi_payloads() {
        // Legacy payload (before Batch 2) omits drumAndBassBoost & autoApplyFx
        let legacy_json = r#"{
            "source": { "kind": "localFile", "path": "C:/music/test.mp3" },
            "stemMode": "four",
            "detectBpmAndMidi": false
        }"#;
        let legacy: SongImportRequest = serde_json::from_str(legacy_json).expect("legacy parse");
        assert_eq!(legacy.stem_mode, StemMode::Four);
        assert!(legacy.drum_and_bass_boost);
        assert!(legacy.auto_apply_fx);

        let full_midi_json = r#"{
            "source": { "kind": "localFile", "path": "C:/music/test.mp3" },
            "stemMode": "full_midi",
            "detectBpmAndMidi": true,
            "drumAndBassBoost": false,
            "autoApplyFx": false
        }"#;
        let modern: SongImportRequest =
            serde_json::from_str(full_midi_json).expect("full_midi parse");
        assert_eq!(modern.stem_mode, StemMode::FullMidi);
        assert!(!modern.drum_and_bass_boost);
        assert!(!modern.auto_apply_fx);

        let stems_and_midi_json = r#"{
            "source": { "kind": "url", "url": "https://example.com/a.mp3" },
            "stemMode": "stems_and_midi"
        }"#;
        let both: SongImportRequest =
            serde_json::from_str(stems_and_midi_json).expect("stems_and_midi parse");
        assert_eq!(both.stem_mode, StemMode::StemsAndMidi);
        assert!(both.drum_and_bass_boost);
    }

    #[test]
    fn yourmt3_and_adtof_uvx_args_pin_compatible_python_and_cuda_wheels() {
        let cuda_args = build_yourmt3_uvx_args(true);
        assert!(cuda_args.windows(2).any(|w| w == ["--python", "3.12"]));
        assert!(cuda_args
            .windows(2)
            .any(|w| w == ["--index-strategy", "unsafe-best-match"]));
        assert!(cuda_args.iter().any(|a| a == TORCH_CUDA_SPEC));
        assert!(cuda_args.iter().any(|a| a == TORCHAUDIO_CUDA_SPEC));
        assert!(cuda_args.iter().any(|a| a == TRANSFORMERS_MT3_SPEC));
        assert!(cuda_args.iter().any(|a| a == "mt3-infer[torch]"));

        let cpu_args = build_yourmt3_uvx_args(false);
        assert!(cpu_args.windows(2).any(|w| w == ["--python", "3.12"]));
        assert!(!cpu_args.iter().any(|a| a.contains("cu128")));
        assert!(cpu_args.iter().any(|a| a == TRANSFORMERS_MT3_SPEC));

        let adtof_args = build_adtof_uvx_args();
        assert!(adtof_args.windows(2).any(|w| w == ["--python", "3.12"]));
        assert!(adtof_args.iter().any(|a| a == ADTOF_GIT_SPEC));
        assert!(adtof_args
            .iter()
            .any(|a| a.contains("adtof_pytorch.transcribe_to_midi")));
    }

    #[test]
    fn checkpoint_probe_rejects_empty_or_tiny_files_and_detects_marker() {
        let tmp = std::env::temp_dir().join(format!("harp-mt3-probe-test-{}", timestamp_ms()));
        let nested = tmp.join("yourmt3").join("run_dir");
        std::fs::create_dir_all(&nested).expect("mkdir");

        // Empty directory => false
        assert!(!has_yourmt3_checkpoint(&tmp));
        assert!(!has_adtof_marker(&tmp));

        // Tiny / corrupt .ckpt (< 50 MB) => still false (honest readiness!)
        let bad_ckpt = nested.join("last.ckpt");
        let incomplete = nested.join("model.ckpt.incomplete");
        std::fs::write(&bad_ckpt, b"<html>502 Bad Gateway</html>").expect("write tiny ckpt");
        std::fs::write(&incomplete, b"partial").expect("write incomplete");
        assert!(!has_yourmt3_checkpoint(&tmp));

        // Audit should automatically delete both corrupted/incomplete files
        let audit = audit_and_clean_mt3_models(&tmp);
        assert!(audit.valid_checkpoints.is_empty());
        assert_eq!(audit.removed_corrupted.len(), 2);
        assert!(!bad_ckpt.exists());
        assert!(!incomplete.exists());

        // ADTOF marker file => true
        std::fs::write(tmp.join(ADTOF_READY_MARKER), b"ready\n").expect("write marker");
        assert!(has_adtof_marker(&tmp));

        let _ = std::fs::remove_dir_all(&tmp);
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

    #[test]
    fn heartbeat_helpers_format_sizes_and_advance_progress_monotonically() {
        assert_eq!(format_byte_size(512), "512 B");
        assert_eq!(format_byte_size(2048), "2 KB");
        assert_eq!(format_byte_size(536 * 1024 * 1024), "536.0 MB");
        assert_eq!(format_byte_size(2_587_717_632), "2.41 GB");

        assert_eq!(format_elapsed_short(Duration::from_secs(42)), "42s");
        assert_eq!(format_elapsed_short(Duration::from_secs(125)), "2m 05s");

        let slot = AtomicU32::new(10.0f32.to_bits());
        assert_eq!(atomic_max_pct(&slot, 24.5), 24.5);
        assert_eq!(atomic_max_pct(&slot, 12.0), 24.5);
        assert_eq!(atomic_max_pct(&slot, 30.0), 30.0);

        let tmp = std::env::temp_dir().join(format!("harp-dirsize-test-{}", timestamp_ms()));
        let nested = tmp.join("sub");
        std::fs::create_dir_all(&nested).expect("mkdir");
        std::fs::write(tmp.join("a.bin"), vec![0u8; 1024]).expect("write a");
        std::fs::write(nested.join("b.bin"), vec![1u8; 2048]).expect("write b");
        assert_eq!(dir_size_bytes(&tmp), 3072);
        let _ = std::fs::remove_dir_all(&tmp);
        assert_eq!(dir_size_bytes(&tmp), 0);
    }

    #[test]
    fn basic_pitch_uvx_args_and_marker_helper() {
        let args = build_basic_pitch_uvx_args();
        assert!(args.contains(&"3.11".to_string()));
        assert!(args.contains(&"onnxruntime".to_string()));
        assert!(args.contains(&"basic-pitch".to_string()));

        let tmp = std::env::temp_dir().join(format!("harp-bp-marker-{}", timestamp_ms()));
        std::fs::create_dir_all(&tmp).unwrap();
        assert!(!has_basic_pitch_marker(&tmp));
        std::fs::write(tmp.join(BASIC_PITCH_READY_MARKER), b"ok\n").unwrap();
        assert!(has_basic_pitch_marker(&tmp));
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[cfg(desktop)]
    #[test]
    fn await_child_with_timeout_kills_hanging_child_without_reader_deadlock() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let mut cmd = if cfg!(windows) {
                let mut c = Command::new("cmd");
                c.args(["/C", "ping -n 10 127.0.0.1 >nul"]);
                c
            } else {
                let mut c = Command::new("sleep");
                c.arg("10");
                c
            };
            cmd.stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped());
            let mut child = cmd.spawn().expect("spawn sleep");
            let stdout = child.stdout.take();
            let stderr = child.stderr.take();
            let out_task = tokio::spawn(async move {
                if let Some(s) = stdout {
                    stream_process_lines(s, |_| {}).await;
                }
            });
            let err_task = tokio::spawn(async move {
                if let Some(s) = stderr {
                    stream_process_lines(s, |_| {}).await;
                }
            });
            let t0 = std::time::Instant::now();
            let res = await_child_with_timeout(&mut child, Duration::from_millis(80), out_task, err_task).await;
            assert!(res.is_err(), "expected timeout error");
            assert!(t0.elapsed() < Duration::from_secs(2), "timeout deadlocked: {:?}", t0.elapsed());
        });
    }

    #[test]
    fn bass_and_guitar_stem_routing_helpers_preserve_rock_presets() {
        let sub_tr = build_bass_track_from_stem(crate::audio::stem_midi::BassStemTranscription {
            notes: vec![],
            control_events: vec![],
            is_808_sub: true,
            is_picked: false,
        });
        assert_eq!(sub_tr.bank, HARP_STUDIO_SYNTH_BANK);
        assert_eq!(sub_tr.program, STUDIO_808_BASS_PROGRAM);
        assert_eq!(sub_tr.suggested_fx_preset.as_deref(), Some("sub-bass-glue"));

        let picked_tr = build_bass_track_from_stem(crate::audio::stem_midi::BassStemTranscription {
            notes: vec![],
            control_events: vec![],
            is_808_sub: false,
            is_picked: true,
        });
        assert_eq!(picked_tr.bank, 0);
        assert_eq!(picked_tr.program, 34);
        assert_eq!(picked_tr.name, "Picked Bass");
        assert_eq!(picked_tr.suggested_fx_preset.as_deref(), Some("electric-bass-punch"));

        let finger_tr = build_bass_track_from_stem(crate::audio::stem_midi::BassStemTranscription {
            notes: vec![],
            control_events: vec![],
            is_808_sub: false,
            is_picked: false,
        });
        assert_eq!(finger_tr.bank, 0);
        assert_eq!(finger_tr.program, 33);
        assert_eq!(finger_tr.name, "Finger Bass");
        assert_eq!(finger_tr.suggested_fx_preset.as_deref(), Some("electric-bass-punch"));
    }

    #[test]
    fn infer_stem_kind_from_path_handles_standard_and_fallback_names() {
        assert_eq!(infer_stem_kind_from_path(Path::new("C:/audio/drums.wav")), "drums");
        assert_eq!(infer_stem_kind_from_path(Path::new("/tmp/song/bass.wav")), "bass");
        assert_eq!(infer_stem_kind_from_path(Path::new("guitar.wav")), "guitar");
        assert_eq!(infer_stem_kind_from_path(Path::new("Song - Piano.WAV")), "piano");
        assert_eq!(infer_stem_kind_from_path(Path::new("vocals.wav")), "vocals");
        assert_eq!(infer_stem_kind_from_path(Path::new("custom_mix.wav")), "other");
    }

    #[test]
    fn extract_single_stem_pure_rust_aligns_bass_and_drums_to_first_downbeat() {
        let sr = 48_000u32;
        let bpm = 120.0f32;
        let first_downbeat_sec = 0.50f64;
        // 2.0s mono bass clip: silent 0.0..0.5s, steady A1 (55 Hz) 0.50..1.50s
        let total = (sr as usize) * 2;
        let mut bass_samples = vec![0.0f32; total];
        for (i, s) in bass_samples.iter_mut().enumerate() {
            let t = i as f64 / sr as f64;
            if (0.50..1.50).contains(&t) {
                let env = ((t - 0.50) / 0.015).min(1.0) * ((1.50 - t) / 0.03).min(1.0);
                *s = (2.0 * std::f64::consts::PI * 55.0 * t).sin() as f32 * 0.65 * env as f32;
            }
        }
        let bass_tracks = extract_pure_rust_stem_tracks(
            "bass",
            &bass_samples,
            sr,
            bpm,
            first_downbeat_sec,
        )
        .expect("bass extraction");
        assert_eq!(bass_tracks.len(), 1);
        assert!(
            !bass_tracks[0].notes.is_empty(),
            "expected detected bass note"
        );
        let first_beat = bass_tracks[0].notes[0].start_beat;
        assert!(
            first_beat <= 0.15,
            "expected bass note aligned to Bar 1 (beat ~0.0), got beat {first_beat:.3}"
        );

        // 2.0s mono drum clip: punchy 70 Hz kick burst at t = 0.50s and t = 1.00s
        let mut drum_samples = vec![0.0f32; total];
        for hit_t in [0.50f64, 1.00f64] {
            let start = (hit_t * sr as f64) as usize;
            let len = (0.14 * sr as f64) as usize;
            for k in 0..len {
                if start + k >= total {
                    break;
                }
                let dt = k as f64 / sr as f64;
                let decay = (-dt * 26.0).exp();
                let freq = 60.0 + 95.0 * (-dt * 45.0).exp();
                drum_samples[start + k] +=
                    (2.0 * std::f64::consts::PI * freq * dt).sin() as f32 * 0.85 * decay as f32;
            }
        }
        let drum_tracks = extract_pure_rust_stem_tracks(
            "drums",
            &drum_samples,
            sr,
            bpm,
            first_downbeat_sec,
        )
        .expect("drum extraction");
        assert_eq!(drum_tracks.len(), 1);
        assert!(
            !drum_tracks[0].notes.is_empty(),
            "expected detected drum hits"
        );
        let first_hit = drum_tracks[0].notes[0].start_beat;
        assert!(
            first_hit <= 0.15,
            "expected first drum hit aligned to Bar 1 (beat ~0.0), got beat {first_hit:.3}"
        );
    }

    #[test]
    fn single_stem_extract_helpers_generate_unique_dirs_and_bound_volume() {
        let a = next_extract_job_dir_name();
        let b = next_extract_job_dir_name();
        assert_ne!(a, b, "same-millisecond extract job dirs must be unique");
        assert!(a.starts_with("extract-"));

        let mut pad_track = ParsedMidiTrack {
            name: "Synth Pad".into(),
            preset: "synth".into(),
            is_drum: false,
            bank: 0,
            program: 89,
            suggested_fx_preset: Some("lush-synth-space".into()),
            suggested_fx_params: None,
            sfz_instrument_id: None,
            default_sidechain_duck: 0,
            default_hall_send: 34,
            source_stem: Some("other".into()),
            notes: vec![],
            control_events: vec![],
            default_volume: 92,
            default_pan: 0,
        };
        let mut tracks = vec![pad_track.clone()];
        pad_track.preset = "piano".into();
        pad_track.default_volume = 92;
        tracks.push(pad_track);
        cap_single_stem_extracted_volumes(&mut tracks);
        assert!(
            tracks[0].default_volume <= 82,
            "single-stem pad volume should be capped <= 82, got {}",
            tracks[0].default_volume
        );
        assert!(
            tracks[1].default_volume <= 84,
            "single-stem melodic volume should be capped <= 84, got {}",
            tracks[1].default_volume
        );
    }
}
