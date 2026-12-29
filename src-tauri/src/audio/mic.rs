//! Beginner-friendly Windows WASAPI (and cross-platform) microphone capture engine.
//! Enumerates input devices via `cpal`, meters live input levels lock-free, optionally
//! feeds a lock-free monitor ring buffer (OFF by default), and records 16-bit PCM `.wav`
//! files on a background writer thread with live waveform peak streaming.

use crate::audio::clips::{apply_latency_offset, compute_waveform_peaks};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use rtrb::{Consumer, Producer, RingBuffer};
use serde::Serialize;
use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering},
    Arc, Mutex,
};
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioInputDevice {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MicStatus {
    pub active_device: Option<String>,
    pub sample_rate: u32,
    pub is_open: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MicMeterSnapshot {
    pub level: f32,
    pub peak: f32,
    pub clipping: bool,
    pub active_device: Option<String>,
    pub sample_rate: u32,
    pub is_recording: bool,
    pub monitor_enabled: bool,
    pub is_open: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActiveRecordingInfo {
    pub clip_id: String,
    pub track_id: String,
    pub start_beat: f64,
    pub file_path: String,
    pub file_name: String,
    pub sample_rate: u32,
}

pub type StoppedRecording = (RecordedAudioClip, Arc<Vec<f32>>);

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordedAudioClip {
    pub id: String,
    pub track_id: String,
    pub name: String,
    pub file_path: String,
    pub sample_rate: u32,
    pub total_duration_secs: f64,
    pub start_beat: f64,
    pub trim_start_secs: f64,
    pub duration_secs: f64,
    pub peaks: Vec<f32>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MicLivePeaksEvent {
    pub clip_id: String,
    pub track_id: String,
    pub new_peaks: Vec<f32>,
    pub duration_secs: f64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MicStreamErrorEvent {
    pub message: String,
    pub was_recording: bool,
}

const STREAM_ERR_NONE: u8 = 0;
const STREAM_ERR_DISCONNECTED: u8 = 1;
const STREAM_ERR_PERMISSION: u8 = 2;
const STREAM_ERR_GENERIC: u8 = 3;

fn stream_error_code_from_cpal(err: &cpal::StreamError) -> u8 {
    match err {
        cpal::StreamError::DeviceNotAvailable => STREAM_ERR_DISCONNECTED,
        cpal::StreamError::BackendSpecific { err } => {
            let d = err.description.as_str();
            if d.contains("0x80070005")
                || d.contains("Access is denied")
                || d.contains("access is denied")
                || d.contains("Permission")
                || d.contains("permission")
                || d.contains("Unauthorized")
            {
                STREAM_ERR_PERMISSION
            } else if d.contains("INVALIDATED")
                || d.contains("disconnected")
                || d.contains("Disconnected")
                || d.contains("unplugged")
                || d.contains("device not available")
            {
                STREAM_ERR_DISCONNECTED
            } else {
                STREAM_ERR_GENERIC
            }
        }
    }
}

fn stream_error_message_from_code(code: u8) -> String {
    match code {
        STREAM_ERR_DISCONNECTED => classify_mic_error("AUDCLNT_E_DEVICE_INVALIDATED"),
        STREAM_ERR_PERMISSION => classify_mic_error("Access is denied"),
        _ => "Audio input stream stopped due to a driver error. Re-select your input device to continue.".to_string(),
    }
}

pub fn classify_mic_error(raw: &str) -> String {
    let lower = raw.to_ascii_lowercase();
    if lower.contains("access is denied")
        || lower.contains("0x80070005")
        || lower.contains("permission")
        || lower.contains("unauthorized")
        || lower.contains("not allowed")
    {
        return "Microphone permission denied. Enable microphone access for Project Harp in your OS privacy settings.".to_string();
    }
    if lower.contains("no microphone")
        || lower.contains("no device")
        || lower.contains("not found")
        || lower.contains("no input")
    {
        return "No microphone or audio interface detected. Connect an input device and try again."
            .to_string();
    }
    if lower.contains("invalidated")
        || lower.contains("disconnected")
        || lower.contains("unplugged")
        || lower.contains("device not available")
        || lower.contains("device lost")
    {
        return "Audio input device was unplugged or disconnected. Check your connection and re-select your input device.".to_string();
    }
    raw.to_string()
}

/// Enumerates available audio input devices via `cpal`, placing the system default first.
pub fn list_input_devices() -> Vec<AudioInputDevice> {
    let host = cpal::default_host();
    let default_name = host
        .default_input_device()
        .and_then(|d| d.name().ok());

    let mut devices = Vec::new();
    if let Ok(iter) = host.input_devices() {
        for dev in iter {
            if let Ok(name) = dev.name() {
                if name.trim().is_empty() {
                    continue;
                }
                let is_default = default_name
                    .as_deref()
                    .map(|dn| dn == name)
                    .unwrap_or(false);
                if !devices.iter().any(|d: &AudioInputDevice| d.name == name) {
                    devices.push(AudioInputDevice {
                        id: name.clone(),
                        name,
                        is_default,
                    });
                }
            }
        }
    }

    devices.sort_by(|a, b| b.is_default.cmp(&a.is_default).then_with(|| a.name.cmp(&b.name)));
    devices
}

/// Lock-free shared state between the UI/IPC layer and the real-time `cpal` input callback.
struct SharedMicState {
    gain_milli: AtomicU32, // 0..1500 (1000 = 100%)
    monitor_enabled: AtomicBool, // OFF by default for beginner feedback safety
    is_recording: AtomicBool,
    meter_level_bits: AtomicU32,
    meter_peak_bits: AtomicU32,
    clip_hold_ticks: AtomicU32,
    sample_rate: AtomicU32,
    shutdown: AtomicBool,
    stream_error_flag: AtomicBool,
    stream_error_kind: AtomicU8,
}

impl SharedMicState {
    fn new() -> Self {
        Self {
            gain_milli: AtomicU32::new(750),
            monitor_enabled: AtomicBool::new(false),
            is_recording: AtomicBool::new(false),
            meter_level_bits: AtomicU32::new(0.0f32.to_bits()),
            meter_peak_bits: AtomicU32::new(0.0f32.to_bits()),
            clip_hold_ticks: AtomicU32::new(0),
            sample_rate: AtomicU32::new(48_000),
            shutdown: AtomicBool::new(false),
            stream_error_flag: AtomicBool::new(false),
            stream_error_kind: AtomicU8::new(STREAM_ERR_NONE),
        }
    }
}

enum MicHostCmd {
    SwitchDevice {
        device_name: Option<String>,
        reply: std::sync::mpsc::Sender<MicStatus>,
    },
    AttachRecorder(Producer<f32>),
    DetachRecorder,
}

struct ActiveRecordingSession {
    clip_id: String,
    track_id: String,
    file_name: String,
    file_path: PathBuf,
    start_beat: f64,
    sample_rate: u32,
    stop_flag: Arc<AtomicBool>,
    abort_flag: Arc<AtomicBool>,
    writer_handle: JoinHandle<Result<Vec<f32>, String>>,
}

/// Owned by Tauri managed state. Manages WASAPI mic capture, live metering, safe monitoring,
/// and non-blocking WAV recording.
pub struct MicEngine {
    shared: Arc<SharedMicState>,
    host_tx: Mutex<std::sync::mpsc::Sender<MicHostCmd>>,
    status: Arc<Mutex<MicStatus>>,
    active_rec: Arc<Mutex<Option<ActiveRecordingSession>>>,
    app_handle: Arc<Mutex<Option<AppHandle>>>,
}

impl MicEngine {
    pub fn start(monitor_tx: Option<Producer<f32>>) -> Self {
        let shared = Arc::new(SharedMicState::new());
        let status = Arc::new(Mutex::new(MicStatus {
            active_device: None,
            sample_rate: 48_000,
            is_open: false,
            error: None,
        }));
        let active_rec = Arc::new(Mutex::new(None));
        let app_handle = Arc::new(Mutex::new(None));

        let (host_tx, host_rx) = std::sync::mpsc::channel::<MicHostCmd>();
        let shared_thread = Arc::clone(&shared);
        let status_thread = Arc::clone(&status);
        let active_rec_thread = Arc::clone(&active_rec);
        let app_handle_thread = Arc::clone(&app_handle);

        if let Err(err) = std::thread::Builder::new()
            .name("harp-mic-host".to_string())
            .spawn(move || {
                run_mic_host_thread(
                    shared_thread,
                    status_thread,
                    active_rec_thread,
                    app_handle_thread,
                    host_rx,
                    monitor_tx,
                );
            })
        {
            if let Ok(mut st) = status.lock() {
                st.is_open = false;
                st.error = Some(format!("Microphone thread unavailable: {err}"));
            }
        }

        Self {
            shared,
            host_tx: Mutex::new(host_tx),
            status,
            active_rec,
            app_handle,
        }
    }

    pub fn attach_app_handle(&self, app: AppHandle) {
        if let Ok(mut guard) = self.app_handle.lock() {
            *guard = Some(app);
        }
    }

    pub fn select_device(&self, device_name: Option<String>) -> Result<MicStatus, String> {
        let (reply_tx, reply_rx) = std::sync::mpsc::channel();
        if let Ok(tx) = self.host_tx.lock() {
            tx.send(MicHostCmd::SwitchDevice {
                device_name,
                reply: reply_tx,
            })
            .map_err(|_| "Mic host thread unavailable".to_string())?;
        }
        let st = reply_rx
            .recv_timeout(Duration::from_secs(3))
            .map_err(|_| "Timed out switching microphone device".to_string())?;
        Ok(st)
    }

    pub fn set_settings(&self, gain_percent: f32, monitor_enabled: bool) {
        let clamped_gain = gain_percent.clamp(0.0, 150.0);
        self.shared
            .gain_milli
            .store((clamped_gain * 10.0).round() as u32, Ordering::Relaxed);
        self.shared
            .monitor_enabled
            .store(monitor_enabled, Ordering::Relaxed);
    }

    pub fn meter_snapshot(&self) -> MicMeterSnapshot {
        let st = self
            .status
            .lock()
            .map(|s| s.clone())
            .unwrap_or(MicStatus {
                active_device: None,
                sample_rate: 48_000,
                is_open: false,
                error: None,
            });
        let level = f32::from_bits(self.shared.meter_level_bits.load(Ordering::Relaxed));
        let peak = f32::from_bits(self.shared.meter_peak_bits.load(Ordering::Relaxed));
        let clipping = self.shared.clip_hold_ticks.load(Ordering::Relaxed) > 0;
        MicMeterSnapshot {
            level,
            peak,
            clipping,
            active_device: st.active_device,
            sample_rate: self.shared.sample_rate.load(Ordering::Relaxed),
            is_recording: self.shared.is_recording.load(Ordering::Relaxed),
            monitor_enabled: self.shared.monitor_enabled.load(Ordering::Relaxed),
            is_open: st.is_open,
            error: st.error,
        }
    }

    pub fn start_recording<F>(
        &self,
        track_id: String,
        audio_dir: PathBuf,
        app: AppHandle,
        resolve_start_beat: F,
    ) -> Result<ActiveRecordingInfo, String>
    where
        F: FnOnce() -> f64,
    {
        // Ensure a mic stream is open (try system default if not already open).
        let is_open = self.status.lock().map(|s| s.is_open).unwrap_or(false);
        if !is_open {
            let st = self.select_device(None)?;
            if !st.is_open {
                return Err(st
                    .error
                    .unwrap_or_else(|| "No microphone device available".to_string()));
            }
        }

        let mut active_guard = self
            .active_rec
            .lock()
            .map_err(|_| "Mic recorder lock poisoned".to_string())?;
        if active_guard.is_some() {
            return Err("A microphone recording is already in progress".to_string());
        }

        std::fs::create_dir_all(&audio_dir)
            .map_err(|e| format!("Failed to create audio folder {:?}: {e}", audio_dir))?;

        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let clip_id = format!("clip-{ts}");
        let file_name = format!("rec_{ts}.wav");
        let file_path = audio_dir.join(&file_name);
        let sample_rate = self.shared.sample_rate.load(Ordering::Relaxed).max(8_000);

        let (rec_tx, rec_rx) = RingBuffer::<f32>::new((sample_rate as usize) * 3);
        let stop_flag = Arc::new(AtomicBool::new(false));
        let abort_flag = Arc::new(AtomicBool::new(false));

        let writer_path = file_path.clone();
        let writer_stop = Arc::clone(&stop_flag);
        let writer_abort = Arc::clone(&abort_flag);
        let writer_clip_id = clip_id.clone();
        let writer_track_id = track_id.clone();

        let writer_handle = std::thread::Builder::new()
            .name("harp-wav-writer".to_string())
            .spawn(move || {
                run_wav_writer_thread(
                    rec_rx,
                    writer_stop,
                    writer_abort,
                    writer_path,
                    sample_rate,
                    writer_clip_id,
                    writer_track_id,
                    app,
                )
            })
            .map_err(|e| format!("Failed to spawn WAV writer thread: {e}"))?;

        // Capture the live transport beat right as the recorder attaches (after any device reopen).
        let raw_start_beat = resolve_start_beat();
        let start_beat = if raw_start_beat.is_finite() {
            raw_start_beat.max(0.0)
        } else {
            0.0
        };

        self.shared.is_recording.store(true, Ordering::Release);
        if let Ok(tx) = self.host_tx.lock() {
            let _ = tx.send(MicHostCmd::AttachRecorder(rec_tx));
        }

        let info = ActiveRecordingInfo {
            clip_id: clip_id.clone(),
            track_id: track_id.clone(),
            start_beat,
            file_path: file_path.to_string_lossy().to_string(),
            file_name: file_name.clone(),
            sample_rate,
        };

        *active_guard = Some(ActiveRecordingSession {
            clip_id,
            track_id,
            file_name,
            file_path,
            start_beat,
            sample_rate,
            stop_flag,
            abort_flag,
            writer_handle,
        });

        Ok(info)
    }

    pub fn stop_recording(
        &self,
        latency_offset_ms: f64,
        bpm: f32,
    ) -> Result<Option<StoppedRecording>, String> {
        let session = {
            let mut active_guard = self
                .active_rec
                .lock()
                .map_err(|_| "Mic recorder lock poisoned".to_string())?;
            active_guard.take()
        };

        let Some(session) = session else {
            self.shared.is_recording.store(false, Ordering::Relaxed);
            return Ok(None);
        };

        self.shared.is_recording.store(false, Ordering::Release);
        if let Ok(tx) = self.host_tx.lock() {
            let _ = tx.send(MicHostCmd::DetachRecorder);
        }
        // Small grace period so the audio callback flushes its final buffer into rec_tx
        std::thread::sleep(Duration::from_millis(25));
        session.stop_flag.store(true, Ordering::Release);

        let samples = session
            .writer_handle
            .join()
            .map_err(|_| "WAV writer thread panicked".to_string())??;

        if samples.len() < (session.sample_rate as usize / 20) {
            let _ = std::fs::remove_file(&session.file_path);
            return Ok(None);
        }

        let total_duration_secs = (samples.len() as f64) / (session.sample_rate as f64);
        let (start_beat, trim_start_secs, duration_secs) = apply_latency_offset(
            session.start_beat,
            total_duration_secs,
            latency_offset_ms,
            bpm,
        );
        let peaks = compute_waveform_peaks(&samples, 256);

        let clip = RecordedAudioClip {
            id: session.clip_id,
            track_id: session.track_id,
            name: session.file_name.trim_end_matches(".wav").to_string(),
            file_path: session.file_path.to_string_lossy().to_string(),
            sample_rate: session.sample_rate,
            total_duration_secs,
            start_beat,
            trim_start_secs,
            duration_secs,
            peaks,
        };

        Ok(Some((clip, Arc::new(samples))))
    }
}

impl Drop for MicEngine {
    fn drop(&mut self) {
        self.shared.shutdown.store(true, Ordering::Relaxed);
    }
}

fn run_mic_host_thread(
    shared: Arc<SharedMicState>,
    status: Arc<Mutex<MicStatus>>,
    active_rec: Arc<Mutex<Option<ActiveRecordingSession>>>,
    app_handle: Arc<Mutex<Option<AppHandle>>>,
    host_rx: std::sync::mpsc::Receiver<MicHostCmd>,
    monitor_tx: Option<Producer<f32>>,
) {
    let monitor_slot = Arc::new(Mutex::new(monitor_tx));

    // Auto-open the system default microphone on desktop startup so the live meter works right away.
    // On mobile (Android/iOS), defer opening until the user explicitly selects/arms a mic track
    // so runtime microphone permissions can be requested cleanly.
    #[cfg(desktop)]
    let (mut current_stream, mut rec_swap_tx, mut rec_garbage_rx, init_status) = open_input_stream(
        None,
        Arc::clone(&shared),
        Arc::clone(&monitor_slot),
    );
    #[cfg(mobile)]
    let (mut current_stream, mut rec_swap_tx, mut rec_garbage_rx, init_status): OpenInputResult = (
        None,
        None,
        None,
        MicStatus {
            active_device: None,
            sample_rate: 48_000,
            is_open: false,
            error: None,
        },
    );
    if let Ok(mut st) = status.lock() {
        *st = init_status;
    }

    let mut last_meter_emit = std::time::Instant::now();

    while !shared.shutdown.load(Ordering::Relaxed) {
        if let Some(ref mut rx) = rec_garbage_rx {
            while let Ok(old_prod) = rx.pop() {
                drop(old_prod);
            }
        }
        if shared.stream_error_flag.swap(false, Ordering::AcqRel) {
            // Drop broken stream immediately so monitor_tx returns to monitor_slot cleanly.
            drop(current_stream.take());
            let err_code = shared
                .stream_error_kind
                .swap(STREAM_ERR_NONE, Ordering::AcqRel);
            let err_msg = stream_error_message_from_code(err_code);
            let active_device = if let Ok(mut st) = status.lock() {
                st.is_open = false;
                st.error = Some(err_msg.clone());
                st.active_device.clone()
            } else {
                None
            };
            let aborted_session = active_rec.lock().ok().and_then(|mut g| g.take());
            let was_recording = aborted_session.is_some();
            if let Some(session) = aborted_session {
                shared.is_recording.store(false, Ordering::Release);
                session.abort_flag.store(true, Ordering::Release);
                session.stop_flag.store(true, Ordering::Release);
                let _ = session.writer_handle.join();
                let _ = std::fs::remove_file(&session.file_path);
            }
            if let Some(app) = app_handle.lock().ok().and_then(|g| g.clone()) {
                // Emit one zeroed meter snapshot so TransportBar & MicStripDock reset LEDs immediately.
                let _ = app.emit(
                    "mic-meter",
                    MicMeterSnapshot {
                        level: 0.0,
                        peak: 0.0,
                        clipping: false,
                        active_device,
                        sample_rate: shared.sample_rate.load(Ordering::Relaxed),
                        is_recording: false,
                        monitor_enabled: shared.monitor_enabled.load(Ordering::Relaxed),
                        is_open: false,
                        error: Some(err_msg.clone()),
                    },
                );
                let _ = app.emit(
                    "mic-stream-error",
                    MicStreamErrorEvent {
                        message: err_msg,
                        was_recording,
                    },
                );
            }
        }

        // Emit ~30fps live input meter snapshots when an input device is open.
        if current_stream.is_some() && last_meter_emit.elapsed() >= Duration::from_millis(33) {
            if let Some(app) = app_handle.lock().ok().and_then(|g| g.clone()) {
                let st = status.lock().map(|s| s.clone()).unwrap_or(MicStatus {
                    active_device: None,
                    sample_rate: 48_000,
                    is_open: false,
                    error: None,
                });
                let snap = MicMeterSnapshot {
                    level: f32::from_bits(shared.meter_level_bits.load(Ordering::Relaxed)),
                    peak: f32::from_bits(shared.meter_peak_bits.load(Ordering::Relaxed)),
                    clipping: shared.clip_hold_ticks.load(Ordering::Relaxed) > 0,
                    active_device: st.active_device,
                    sample_rate: shared.sample_rate.load(Ordering::Relaxed),
                    is_recording: shared.is_recording.load(Ordering::Relaxed),
                    monitor_enabled: shared.monitor_enabled.load(Ordering::Relaxed),
                    is_open: st.is_open,
                    error: st.error,
                };
                let _ = app.emit("mic-meter", snap);
            }
            last_meter_emit = std::time::Instant::now();
        }

        match host_rx.recv_timeout(Duration::from_millis(33)) {
            Ok(MicHostCmd::SwitchDevice { device_name, reply }) => {
                // Drop old stream first so monitor_tx returns cleanly to monitor_slot
                drop(current_stream.take());
                if let Some(ref mut rx) = rec_garbage_rx {
                    while let Ok(old_prod) = rx.pop() {
                        drop(old_prod);
                    }
                }
                let (s_opt, sw_opt, g_opt, new_st) = open_input_stream(
                    device_name.as_deref(),
                    Arc::clone(&shared),
                    Arc::clone(&monitor_slot),
                );
                current_stream = s_opt;
                rec_swap_tx = sw_opt;
                rec_garbage_rx = g_opt;
                if let Ok(mut st) = status.lock() {
                    *st = new_st.clone();
                }
                let _ = reply.send(new_st);
            }
            Ok(MicHostCmd::AttachRecorder(prod)) => {
                if let Some(ref mut swap) = rec_swap_tx {
                    let _ = swap.push(Some(prod));
                }
            }
            Ok(MicHostCmd::DetachRecorder) => {
                if let Some(ref mut swap) = rec_swap_tx {
                    let _ = swap.push(None);
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }

    drop(current_stream);
}

struct InputCallbackState {
    shared: Arc<SharedMicState>,
    channels: usize,
    smoothed_level: f32,
    rec_tx: Option<Producer<f32>>,
    rec_swap_rx: Consumer<Option<Producer<f32>>>,
    rec_garbage_tx: Producer<Producer<f32>>,
    overflow_garbage: [Option<Producer<f32>>; 8],
    monitor_tx: Option<Producer<f32>>,
    monitor_slot: Arc<Mutex<Option<Producer<f32>>>>,
}

impl Drop for InputCallbackState {
    fn drop(&mut self) {
        // Return the monitor producer back to the slot so a newly selected mic can reuse it.
        if let Some(prod) = self.monitor_tx.take() {
            if let Ok(mut guard) = self.monitor_slot.lock() {
                *guard = Some(prod);
            }
        }
    }
}

impl InputCallbackState {
    fn process_samples<T: cpal::Sample>(&mut self, data: &[T])
    where
        f32: cpal::FromSample<T>,
    {
        for slot in &mut self.overflow_garbage {
            if let Some(item) = slot.take() {
                if let Err(rtrb::PushError::Full(rejected)) = self.rec_garbage_tx.push(item) {
                    *slot = Some(rejected);
                    break;
                }
            }
        }
        // Lock-free recorder attach/detach (reclaim old Producer off the RT thread)
        while let Ok(next_rec) = self.rec_swap_rx.pop() {
            if let Some(old_rec) = std::mem::replace(&mut self.rec_tx, next_rec) {
                if let Err(rtrb::PushError::Full(rejected)) = self.rec_garbage_tx.push(old_rec) {
                    for slot in &mut self.overflow_garbage {
                        if slot.is_none() {
                            *slot = Some(rejected);
                            break;
                        }
                    }
                }
            }
        }

        let gain = self.shared.gain_milli.load(Ordering::Relaxed) as f32 / 1000.0;
        let monitor_on = self.shared.monitor_enabled.load(Ordering::Relaxed);
        let recording = self.shared.is_recording.load(Ordering::Relaxed);
        let ch = self.channels.max(1);
        let frames = data.len() / ch;
        if frames == 0 {
            return;
        }

        let inv_ch = 1.0 / (ch as f32);
        let mut block_peak = 0.0f32;
        let mut sum_sq = 0.0f32;

        for f in 0..frames {
            let base = f * ch;
            let mut mono = 0.0f32;
            for c in 0..ch {
                let s = cpal::Sample::to_sample::<f32>(data[base + c]);
                if s.is_finite() {
                    mono += s;
                }
            }
            let scaled = mono * inv_ch * gain;
            mono = if scaled.is_finite() {
                scaled.clamp(-1.0, 1.0)
            } else {
                0.0
            };

            let abs_s = mono.abs();
            if abs_s > block_peak {
                block_peak = abs_s;
            }
            sum_sq += mono * mono;

            if recording {
                if let Some(ref mut tx) = self.rec_tx {
                    let _ = tx.push(mono);
                }
            }

            if monitor_on {
                if let Some(ref mut mtx) = self.monitor_tx {
                    let _ = mtx.push(mono);
                }
            }
        }

        let rms_raw = (sum_sq / frames as f32).sqrt();
        let rms = if rms_raw.is_finite() { rms_raw } else { 0.0 };
        if !self.smoothed_level.is_finite() {
            self.smoothed_level = 0.0;
        }
        // Fast attack, smooth release for an easy-to-read beginner meter
        if rms > self.smoothed_level {
            self.smoothed_level = self.smoothed_level * 0.35 + rms * 0.65;
        } else {
            self.smoothed_level = self.smoothed_level * 0.82 + rms * 0.18;
        }

        let visual_level = (self.smoothed_level * 2.2).min(1.0);
        self.shared
            .meter_level_bits
            .store(visual_level.to_bits(), Ordering::Relaxed);
        self.shared
            .meter_peak_bits
            .store(block_peak.min(1.0).to_bits(), Ordering::Relaxed);

        if block_peak >= 0.95 {
            self.shared.clip_hold_ticks.store(24, Ordering::Relaxed);
        } else {
            let prev = self.shared.clip_hold_ticks.load(Ordering::Relaxed);
            if prev > 0 {
                self.shared.clip_hold_ticks.store(prev - 1, Ordering::Relaxed);
            }
        }
    }
}

type OpenInputResult = (
    Option<cpal::Stream>,
    Option<Producer<Option<Producer<f32>>>>,
    Option<Consumer<Producer<f32>>>,
    MicStatus,
);

fn open_input_stream(
    requested_name: Option<&str>,
    shared: Arc<SharedMicState>,
    monitor_slot: Arc<Mutex<Option<Producer<f32>>>>,
) -> OpenInputResult {
    let host = cpal::default_host();

    let device = if let Some(target_name) = requested_name {
        host.input_devices()
            .ok()
            .and_then(|mut iter| {
                iter.find(|d| d.name().ok().as_deref() == Some(target_name))
            })
            .or_else(|| host.default_input_device())
    } else {
        host.default_input_device()
    };

    let Some(device) = device else {
        return (
            None,
            None,
            None,
            MicStatus {
                active_device: None,
                sample_rate: 48_000,
                is_open: false,
                error: Some(classify_mic_error("No microphone input device detected")),
            },
        );
    };

    let active_name = device.name().ok().unwrap_or_else(|| "System Microphone".to_string());
    let supported = match device.default_input_config() {
        Ok(cfg) => cfg,
        Err(err) => {
            return (
                None,
                None,
                None,
                MicStatus {
                    active_device: Some(active_name),
                    sample_rate: 48_000,
                    is_open: false,
                    error: Some(classify_mic_error(&format!("Mic config error: {err}"))),
                },
            );
        }
    };

    let sample_rate = supported.sample_rate().0;
    let channels = supported.channels() as usize;
    let sample_format = supported.sample_format();
    let stream_config: cpal::StreamConfig = supported.into();
    shared.sample_rate.store(sample_rate, Ordering::Relaxed);

    let (swap_tx, swap_rx) = RingBuffer::<Option<Producer<f32>>>::new(8);
    let (garbage_tx, garbage_rx) = RingBuffer::<Producer<f32>>::new(8);
    let monitor_tx = monitor_slot.lock().ok().and_then(|mut g| g.take());

    let mut cb_state = InputCallbackState {
        shared: Arc::clone(&shared),
        channels,
        smoothed_level: 0.0,
        rec_tx: None,
        rec_swap_rx: swap_rx,
        rec_garbage_tx: garbage_tx,
        overflow_garbage: std::array::from_fn(|_| None),
        monitor_tx,
        monitor_slot,
    };

    shared.stream_error_flag.store(false, Ordering::Release);
    shared
        .stream_error_kind
        .store(STREAM_ERR_NONE, Ordering::Release);
    let err_shared = Arc::clone(&shared);
    let err_fn = move |err: cpal::StreamError| {
        // Lock-free atomic updates only — never lock a Mutex, allocate, or log inside cpal err_fn.
        let code = stream_error_code_from_cpal(&err);
        err_shared.is_recording.store(false, Ordering::Release);
        err_shared.meter_level_bits.store(0, Ordering::Relaxed);
        err_shared.meter_peak_bits.store(0, Ordering::Relaxed);
        err_shared.stream_error_kind.store(code, Ordering::Release);
        err_shared.stream_error_flag.store(true, Ordering::Release);
    };

    let stream_res = match sample_format {
        cpal::SampleFormat::F32 => device.build_input_stream(
            &stream_config,
            move |data: &[f32], _| cb_state.process_samples(data),
            err_fn,
            None,
        ),
        cpal::SampleFormat::I16 => device.build_input_stream(
            &stream_config,
            move |data: &[i16], _| cb_state.process_samples(data),
            err_fn,
            None,
        ),
        cpal::SampleFormat::U16 => device.build_input_stream(
            &stream_config,
            move |data: &[u16], _| cb_state.process_samples(data),
            err_fn,
            None,
        ),
        cpal::SampleFormat::I32 => device.build_input_stream(
            &stream_config,
            move |data: &[i32], _| cb_state.process_samples(data),
            err_fn,
            None,
        ),
        cpal::SampleFormat::F64 => device.build_input_stream(
            &stream_config,
            move |data: &[f64], _| cb_state.process_samples(data),
            err_fn,
            None,
        ),
        other => {
            return (
                None,
                None,
                None,
                MicStatus {
                    active_device: Some(active_name),
                    sample_rate,
                    is_open: false,
                    error: Some(format!("Unsupported mic sample format: {other:?}")),
                },
            );
        }
    };

    match stream_res {
        Ok(stream) => {
            if let Err(err) = stream.play() {
                return (
                    None,
                    None,
                    None,
                    MicStatus {
                        active_device: Some(active_name),
                        sample_rate,
                        is_open: false,
                        error: Some(classify_mic_error(&format!(
                            "Failed to start mic stream: {err}"
                        ))),
                    },
                );
            }
            (
                Some(stream),
                Some(swap_tx),
                Some(garbage_rx),
                MicStatus {
                    active_device: Some(active_name),
                    sample_rate,
                    is_open: true,
                    error: None,
                },
            )
        }
        Err(err) => (
            None,
            None,
            None,
            MicStatus {
                active_device: Some(active_name),
                sample_rate,
                is_open: false,
                error: Some(classify_mic_error(&format!(
                    "Failed to open mic stream: {err}"
                ))),
            },
        ),
    }
}

#[allow(clippy::too_many_arguments)]
fn write_wav_from_consumer<F>(
    mut rec_rx: Consumer<f32>,
    stop_flag: Arc<AtomicBool>,
    abort_flag: Arc<AtomicBool>,
    file_path: PathBuf,
    sample_rate: u32,
    clip_id: String,
    track_id: String,
    mut on_peaks: F,
) -> Result<Vec<f32>, String>
where
    F: FnMut(MicLivePeaksEvent),
{
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };

    let mut writer = hound::WavWriter::create(&file_path, spec)
        .map_err(|e| format!("Failed to create WAV file {:?}: {e}", file_path))?;

    let mut all_samples: Vec<f32> = Vec::with_capacity(sample_rate as usize * 10);
    let bucket_samples = (sample_rate as usize / 20).max(256); // ~20 waveform peaks per second
    let mut bucket_count = 0usize;
    let mut bucket_peak = 0.0f32;
    let mut pending_peaks: Vec<f32> = Vec::new();
    let mut last_emit = std::time::Instant::now();

    loop {
        if abort_flag.load(Ordering::Acquire) {
            drop(writer);
            let _ = std::fs::remove_file(&file_path);
            return Err(classify_mic_error("AUDCLNT_E_DEVICE_INVALIDATED"));
        }

        let mut drained_any = false;
        while let Ok(sample) = rec_rx.pop() {
            drained_any = true;
            let clamped = if sample.is_finite() {
                sample.clamp(-1.0, 1.0)
            } else {
                0.0
            };
            all_samples.push(clamped);
            let i16_sample = (clamped * i16::MAX as f32) as i16;
            if let Err(e) = writer.write_sample(i16_sample) {
                drop(writer);
                let _ = std::fs::remove_file(&file_path);
                return Err(format!(
                    "Recording stopped — failed writing audio to disk (disk full?): {e}"
                ));
            }

            let a = clamped.abs();
            if a > bucket_peak {
                bucket_peak = a;
            }
            bucket_count += 1;
            if bucket_count >= bucket_samples {
                pending_peaks.push(bucket_peak.min(1.0));
                bucket_peak = 0.0;
                bucket_count = 0;
            }
        }

        if !pending_peaks.is_empty() && last_emit.elapsed() >= Duration::from_millis(55) {
            let duration_secs = (all_samples.len() as f64) / (sample_rate as f64);
            on_peaks(MicLivePeaksEvent {
                clip_id: clip_id.clone(),
                track_id: track_id.clone(),
                new_peaks: std::mem::take(&mut pending_peaks),
                duration_secs,
            });
            last_emit = std::time::Instant::now();
        }

        if stop_flag.load(Ordering::Acquire) && !drained_any {
            break;
        }
        if !drained_any {
            std::thread::sleep(Duration::from_millis(8));
        }
    }

    if abort_flag.load(Ordering::Acquire) {
        drop(writer);
        let _ = std::fs::remove_file(&file_path);
        return Err(classify_mic_error("AUDCLNT_E_DEVICE_INVALIDATED"));
    }

    if let Err(e) = writer.finalize() {
        let _ = std::fs::remove_file(&file_path);
        return Err(format!("Failed to finalize WAV file: {e}"));
    }

    Ok(all_samples)
}

#[allow(clippy::too_many_arguments)]
fn run_wav_writer_thread(
    rec_rx: Consumer<f32>,
    stop_flag: Arc<AtomicBool>,
    abort_flag: Arc<AtomicBool>,
    file_path: PathBuf,
    sample_rate: u32,
    clip_id: String,
    track_id: String,
    app: AppHandle,
) -> Result<Vec<f32>, String> {
    write_wav_from_consumer(
        rec_rx,
        stop_flag,
        abort_flag,
        file_path,
        sample_rate,
        clip_id,
        track_id,
        |ev| {
            let _ = app.emit("mic-live-peaks", ev);
        },
    )
}

/// Resolves the project's `audio/` folder for saving recorded `.wav` takes.
/// In dev/workspace runs, writes to `<project_root>/audio/`; falls back to `<AppData>/audio/`
/// when running from a read-only installed location.
pub fn project_audio_dir(app: &AppHandle) -> Result<PathBuf, String> {
    #[cfg(debug_assertions)]
    if let Ok(cwd) = std::env::current_dir() {
        // When launched via `pnpm tauri dev`, cwd may be `<project>` or `<project>/src-tauri`
        let candidate_root = if cwd
            .file_name()
            .and_then(|n| n.to_str())
            .map(|n| n.eq_ignore_ascii_case("src-tauri"))
            .unwrap_or(false)
        {
            cwd.parent().unwrap_or(&cwd).to_path_buf()
        } else {
            cwd
        };
        if candidate_root.join("package.json").is_file()
            || candidate_root.join("src-tauri").is_dir()
        {
            let dir = candidate_root.join("audio");
            if std::fs::create_dir_all(&dir).is_ok() {
                return Ok(dir);
            }
        }
    }

    use tauri::Manager;
    let base = app
        .path()
        .app_data_dir()
        .map_err(|e| format!("Failed to resolve AppData directory: {e}"))?;
    let dir = base.join("audio");
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("Failed to create audio directory: {e}"))?;
    Ok(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_monitor_defaults_off_and_passes_audio_only_when_enabled() {
        let shared = Arc::new(SharedMicState::new());
        assert!(
            !shared.monitor_enabled.load(Ordering::Relaxed),
            "Live Monitor MUST default to OFF for beginner feedback safety"
        );

        let (mon_tx, mut mon_rx) = RingBuffer::<f32>::new(256);
        let (_swap_tx, swap_rx) = RingBuffer::<Option<Producer<f32>>>::new(4);
        let (garbage_tx, _garbage_rx) = RingBuffer::<Producer<f32>>::new(4);
        let slot = Arc::new(Mutex::new(None));

        let mut cb = InputCallbackState {
            shared: Arc::clone(&shared),
            channels: 1,
            smoothed_level: 0.0,
            rec_tx: None,
            rec_swap_rx: swap_rx,
            rec_garbage_tx: garbage_tx,
            overflow_garbage: std::array::from_fn(|_| None),
            monitor_tx: Some(mon_tx),
            monitor_slot: slot,
        };

        let input = [0.5f32; 64];
        // Monitor OFF -> ring buffer stays empty
        cb.process_samples(&input);
        assert!(mon_rx.pop().is_err());

        // Monitor ON -> samples flow lock-free
        shared.monitor_enabled.store(true, Ordering::Relaxed);
        shared.gain_milli.store(1000, Ordering::Relaxed);
        cb.process_samples(&input);
        let popped = mon_rx.pop().expect("expected monitored sample when enabled");
        assert!((popped - 0.5).abs() < 1e-5);
    }

    #[test]
    fn nan_input_never_latches_meter_or_poisons_monitor() {
        let shared = Arc::new(SharedMicState::new());
        shared.monitor_enabled.store(true, Ordering::Relaxed);
        shared.gain_milli.store(1000, Ordering::Relaxed);

        let (mon_tx, mut mon_rx) = RingBuffer::<f32>::new(256);
        let (_swap_tx, swap_rx) = RingBuffer::<Option<Producer<f32>>>::new(4);
        let (garbage_tx, _garbage_rx) = RingBuffer::<Producer<f32>>::new(4);
        let slot = Arc::new(Mutex::new(None));

        let mut cb = InputCallbackState {
            shared: Arc::clone(&shared),
            channels: 1,
            smoothed_level: 0.0,
            rec_tx: None,
            rec_swap_rx: swap_rx,
            rec_garbage_tx: garbage_tx,
            overflow_garbage: std::array::from_fn(|_| None),
            monitor_tx: Some(mon_tx),
            monitor_slot: slot,
        };

        let bad_input = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 0.25];
        cb.process_samples(&bad_input);

        let level = f32::from_bits(shared.meter_level_bits.load(Ordering::Relaxed));
        let peak = f32::from_bits(shared.meter_peak_bits.load(Ordering::Relaxed));
        assert!(level.is_finite() && level >= 0.0);
        assert!(peak.is_finite() && peak >= 0.0);
        while let Ok(sample) = mon_rx.pop() {
            assert!(sample.is_finite(), "monitor sample must be finite");
        }
    }

    #[test]
    fn classify_mic_error_formats_permission_missing_and_disconnect_messages() {
        let perm = classify_mic_error("WASAPI Access is denied (0x80070005)");
        assert!(
            perm.to_ascii_lowercase().contains("permission"),
            "expected permission guidance, got: {perm}"
        );

        let missing = classify_mic_error("No microphone input device detected");
        assert!(
            missing.to_ascii_lowercase().contains("connect")
                || missing.to_ascii_lowercase().contains("no microphone"),
            "expected missing device guidance, got: {missing}"
        );

        let unplugged = classify_mic_error("AUDCLNT_E_DEVICE_INVALIDATED");
        assert!(
            unplugged.to_ascii_lowercase().contains("unplugged")
                || unplugged.to_ascii_lowercase().contains("disconnected"),
            "expected disconnect guidance, got: {unplugged}"
        );
    }

    #[test]
    fn abort_recording_on_stream_error_cleans_up_empty_partial_wav() {
        let dir = std::env::temp_dir().join(format!("harp_mic_abort_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let wav_path = dir.join("rec_abort_test.wav");

        let (_tx, rx) = RingBuffer::<f32>::new(4096);
        let stop_flag = Arc::new(AtomicBool::new(false));
        let abort_flag = Arc::new(AtomicBool::new(true)); // Simulate mid-recording stream error

        let res = write_wav_from_consumer(
            rx,
            Arc::clone(&stop_flag),
            Arc::clone(&abort_flag),
            wav_path.clone(),
            48_000,
            "clip-abort".to_string(),
            "track-1".to_string(),
            |_| {},
        );
        assert!(
            res.is_err(),
            "aborted empty recording must return error, got Ok"
        );
        assert!(
            !wav_path.exists(),
            "aborted empty partial WAV must be deleted from disk"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn stream_error_code_preserves_unplug_permission_and_generic_categories() {
        let unplug = stream_error_code_from_cpal(&cpal::StreamError::DeviceNotAvailable);
        assert_eq!(unplug, STREAM_ERR_DISCONNECTED);
        assert!(stream_error_message_from_code(unplug)
            .to_ascii_lowercase()
            .contains("unplugged"));

        let perm = stream_error_code_from_cpal(&cpal::StreamError::BackendSpecific {
            err: cpal::BackendSpecificError {
                description: "WASAPI Access is denied (0x80070005)".to_string(),
            },
        });
        assert_eq!(perm, STREAM_ERR_PERMISSION);
        assert!(stream_error_message_from_code(perm)
            .to_ascii_lowercase()
            .contains("permission"));

        let generic = stream_error_code_from_cpal(&cpal::StreamError::BackendSpecific {
            err: cpal::BackendSpecificError {
                description: "Buffer overrun in driver".to_string(),
            },
        });
        assert_eq!(generic, STREAM_ERR_GENERIC);
        assert!(
            !stream_error_message_from_code(generic)
                .to_ascii_lowercase()
                .contains("unplugged"),
            "generic driver error must not be misreported as unplugged"
        );
    }
}
