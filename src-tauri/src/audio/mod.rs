//! Low-latency cross-platform audio engine built on `cpal` + `rustysynth` + lock-free atomics.
//! Designed for Windows WASAPI today and Android (Oboe) / iOS (CoreAudio) for v1.0.

pub mod analysis;
pub mod automation;
pub mod biquad;
pub mod clips;
pub mod dynamics;
pub mod export;
pub mod fx;
pub mod master;
pub mod metronome;
pub mod mic;
pub mod mixer;
pub mod sequencer;
pub mod sfz;
pub mod soundfont;
pub mod stem_midi;
pub mod stem_scorer;
pub mod stretch_cache;
pub mod studio_synth;
pub mod synth;

use automation::{
    sanitize_automation_points, AutomationLane, AutomationPoint, AutomationTarget,
    BusAutomationProcessor, BusAutomationUpdate,
};
use clips::{
    effective_tempo_rate, load_wav_mono, resolve_stretch_params, AudioClipPlayer, PreviewCommand,
    PreviewPlayer, ScheduledAudioClip, ScheduledAudioClipInput,
};
use stretch_cache::{AudioCacheStats, ClearAudioCacheResult, StretchCache, StretchKey};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use fx::{ConcertHallBus, FxParams, TrackFxChain, TrackFxUpdate, MAX_FX_BUSES};
use master::MasterBusChain;
use metronome::MetronomeVoice;
use mixer::{
    sidechain_gain_from_env, BusGainSmoother, MasterMeterSnapshot, SharedMixer,
    SidechainEnvelopeFollower,
};
use rtrb::{Consumer, Producer, RingBuffer};
use rustysynth::SoundFont;
use sequencer::{
    MidiFadePlayer, ScheduledControlEvent, ScheduledMidiFadeRegion, ScheduledNote,
    TimelineSequencer,
};
use serde::Serialize;
use sfz::{SfzBusUpdate, SfzInstrument, SfzRegistry};
use soundfont::{
    extract_soundfont_presets, find_first_sf2, load_soundfont_synthesizer, SoundFontBank,
    SoundFontPresetInfo, SoundFontStatus, SynthBackend,
};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, Ordering},
    Arc, Condvar, Mutex,
};
use std::time::{Duration, Instant};

pub const MIN_BPM: f32 = 40.0;
pub const MAX_BPM: f32 = 240.0;
pub const DEFAULT_BPM: f32 = 120.0;
pub const NO_MONITOR_BUS: u8 = u8::MAX;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TransportSnapshot {
    pub is_playing: bool,
    pub beat_position: f64,
    pub bpm: f32,
    pub metronome_enabled: bool,
    pub loop_enabled: bool,
    pub loop_start_beat: f64,
    pub loop_end_beat: f64,
    pub sample_rate: u32,
    pub audio_backend: String,
    pub soundfont: SoundFontStatus,
}

#[derive(Debug, Clone, Copy)]
pub enum AudioCommand {
    NoteOn {
        channel: u8,
        note: u8,
        velocity: u8,
        bank: u16,
        program: u8,
        is_drum: bool,
    },
    NoteOff {
        channel: u8,
        note: u8,
    },
    AllNotesOff,
    ResetToFallback,
    MetronomeClick {
        beat_index: u64,
    },
}

/// Lock-free shared transport state read directly by the real-time audio callback.
pub struct SharedTransport {
    is_playing: AtomicBool,
    metronome_enabled: AtomicBool,
    loop_enabled: AtomicBool,
    loop_start_bits: AtomicU64,
    loop_end_bits: AtomicU64,
    bpm_milli: AtomicU32,
    beat_pos_bits: AtomicU64,
    seek_version: AtomicU64,
    pending_seek_bits: AtomicU64,
    sample_rate: AtomicU32,
    monitor_bus: AtomicU8,
    shutdown: AtomicBool,
    stream_error_flag: AtomicBool,
}

impl SharedTransport {
    pub fn new(sample_rate: u32) -> Self {
        Self {
            is_playing: AtomicBool::new(false),
            metronome_enabled: AtomicBool::new(true),
            loop_enabled: AtomicBool::new(false),
            loop_start_bits: AtomicU64::new(0.0f64.to_bits()),
            loop_end_bits: AtomicU64::new(16.0f64.to_bits()),
            bpm_milli: AtomicU32::new((DEFAULT_BPM * 1000.0) as u32),
            beat_pos_bits: AtomicU64::new(0.0f64.to_bits()),
            seek_version: AtomicU64::new(0),
            pending_seek_bits: AtomicU64::new(0.0f64.to_bits()),
            sample_rate: AtomicU32::new(sample_rate),
            monitor_bus: AtomicU8::new(NO_MONITOR_BUS),
            shutdown: AtomicBool::new(false),
            stream_error_flag: AtomicBool::new(false),
        }
    }

    pub fn set_loop(&self, enabled: bool, start_beat: f64, end_beat: f64) {
        let safe_start = if start_beat.is_finite() {
            start_beat.max(0.0)
        } else {
            0.0
        };
        let safe_end = if end_beat.is_finite() {
            end_beat.max(safe_start + 1.0)
        } else {
            safe_start + 16.0
        };
        self.loop_start_bits
            .store(safe_start.to_bits(), Ordering::Relaxed);
        self.loop_end_bits
            .store(safe_end.to_bits(), Ordering::Relaxed);
        self.loop_enabled.store(enabled, Ordering::Release);
    }

    pub fn loop_enabled(&self) -> bool {
        self.loop_enabled.load(Ordering::Acquire)
    }

    pub fn loop_start_beat(&self) -> f64 {
        f64::from_bits(self.loop_start_bits.load(Ordering::Relaxed))
    }

    pub fn loop_end_beat(&self) -> f64 {
        f64::from_bits(self.loop_end_bits.load(Ordering::Relaxed))
    }

    pub fn set_bpm(&self, bpm: f32) -> f32 {
        let clamped = clamp_bpm(bpm);
        self.bpm_milli
            .store((clamped * 1000.0).round() as u32, Ordering::Relaxed);
        clamped
    }

    pub fn bpm(&self) -> f32 {
        self.bpm_milli.load(Ordering::Relaxed) as f32 / 1000.0
    }

    pub fn set_metronome(&self, enabled: bool) {
        self.metronome_enabled.store(enabled, Ordering::Relaxed);
    }

    pub fn set_monitor_bus(&self, bus: Option<u8>) {
        let encoded = bus
            .map(|b| (b as usize % MAX_FX_BUSES) as u8)
            .unwrap_or(NO_MONITOR_BUS);
        self.monitor_bus.store(encoded, Ordering::Release);
    }

    #[inline]
    pub fn monitor_bus(&self) -> Option<usize> {
        let raw = self.monitor_bus.load(Ordering::Acquire);
        if raw == NO_MONITOR_BUS {
            None
        } else {
            Some((raw as usize) % MAX_FX_BUSES)
        }
    }

    pub fn metronome_enabled(&self) -> bool {
        self.metronome_enabled.load(Ordering::Relaxed)
    }

    pub fn is_playing(&self) -> bool {
        self.is_playing.load(Ordering::Relaxed)
    }

    pub fn beat_position(&self) -> f64 {
        f64::from_bits(self.beat_pos_bits.load(Ordering::Relaxed))
    }

    pub fn resolve_recording_start_beat(&self, fallback_beat: f64) -> f64 {
        let safe_fallback = if fallback_beat.is_finite() {
            fallback_beat.max(0.0)
        } else {
            0.0
        };
        if self.is_playing() {
            self.beat_position().max(0.0)
        } else {
            safe_fallback
        }
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate.load(Ordering::Relaxed)
    }

    pub fn play(&self) {
        self.is_playing.store(true, Ordering::Release);
    }

    pub fn pause(&self) {
        self.is_playing.store(false, Ordering::Release);
    }

    pub fn seek(&self, beat: f64) {
        let clamped = beat.max(0.0);
        self.pending_seek_bits
            .store(clamped.to_bits(), Ordering::Relaxed);
        self.beat_pos_bits.store(clamped.to_bits(), Ordering::Relaxed);
        self.seek_version.fetch_add(1, Ordering::Release);
    }

    pub fn stop(&self) {
        self.is_playing.store(false, Ordering::Release);
        self.seek(0.0);
    }
}

pub fn clamp_bpm(bpm: f32) -> f32 {
    if !bpm.is_finite() {
        return DEFAULT_BPM;
    }
    bpm.clamp(MIN_BPM, MAX_BPM)
}

#[inline]
pub fn beats_per_frame(bpm: f32, sample_rate: f64) -> f64 {
    (bpm as f64) / (60.0 * sample_rate.max(1.0))
}

/// Heap-allocated values swapped out of the real-time audio callback and reclaimed on the
/// non-RT `harp-audio-host` thread so `free()`/`VirtualFree` never runs inside `cpal`.
#[allow(dead_code)]
enum AudioGarbage {
    SoundFont(Box<SoundFontBank>),
    Sfz(Arc<SfzInstrument>),
    Notes(Vec<ScheduledNote>),
    Controls(Vec<ScheduledControlEvent>),
    MidiFades(Vec<ScheduledMidiFadeRegion>),
    Clips(Vec<ScheduledAudioClip>),
    Samples(Arc<Vec<f32>>),
    Automation(Arc<Vec<AutomationPoint>>),
}

struct StretchJob {
    inputs: Vec<ScheduledAudioClipInput>,
    project_bpm: f32,
    gen: u64,
}

struct AudioConsumers {
    cmd_rx: Consumer<AudioCommand>,
    seq_rx: Consumer<Vec<ScheduledNote>>,
    ctrl_rx: Consumer<Vec<ScheduledControlEvent>>,
    midi_fade_rx: Consumer<Vec<ScheduledMidiFadeRegion>>,
    sf_rx: Consumer<Box<SoundFontBank>>,
    sfz_rx: Consumer<SfzBusUpdate>,
    clip_rx: Consumer<Vec<ScheduledAudioClip>>,
    monitor_rx: Consumer<f32>,
    fx_rx: Consumer<TrackFxUpdate>,
    auto_rx: Consumer<BusAutomationUpdate>,
    preview_rx: Consumer<PreviewCommand>,
    garbage_tx: Producer<AudioGarbage>,
}

type ClipSampleCache = Arc<Mutex<HashMap<String, (Arc<Vec<f32>>, u32)>>>;
type BusAutomationCache = [(Vec<AutomationPoint>, Vec<AutomationPoint>); MAX_FX_BUSES];

fn empty_bus_automation_cache() -> BusAutomationCache {
    std::array::from_fn(|_| (Vec::new(), Vec::new()))
}

fn diff_bus_automation_updates(
    last_sent: &mut BusAutomationCache,
    tracks: Vec<(u8, Vec<AutomationLane>)>,
) -> Vec<BusAutomationUpdate> {
    let mut by_bus = empty_bus_automation_cache();
    for (bus, lanes) in tracks {
        let idx = (bus as usize) % MAX_FX_BUSES;
        for lane in lanes {
            let cleaned = sanitize_automation_points(lane.target, lane.points);
            match lane.target {
                AutomationTarget::Volume => by_bus[idx].0 = cleaned,
                AutomationTarget::FilterCutoff => by_bus[idx].1 = cleaned,
            }
        }
    }

    let mut updates = Vec::new();
    for (bus, (vol_pts, filt_pts)) in by_bus.into_iter().enumerate() {
        if last_sent[bus].0 != vol_pts {
            updates.push(BusAutomationUpdate {
                bus: bus as u8,
                target: AutomationTarget::Volume,
                points: Arc::new(vol_pts.clone()),
            });
            last_sent[bus].0 = vol_pts;
        }
        if last_sent[bus].1 != filt_pts {
            updates.push(BusAutomationUpdate {
                bus: bus as u8,
                target: AutomationTarget::FilterCutoff,
                points: Arc::new(filt_pts.clone()),
            });
            last_sent[bus].1 = filt_pts;
        }
    }
    updates
}

/// Owned by Tauri managed state.
/// The `cpal::Stream` lives on a dedicated host thread while commands flow lock-free via `rtrb`.
pub struct AudioEngine {
    shared: Arc<SharedTransport>,
    mixer: Arc<SharedMixer>,
    cmd_tx: Mutex<Producer<AudioCommand>>,
    seq_tx: Mutex<Producer<Vec<ScheduledNote>>>,
    ctrl_tx: Mutex<Producer<Vec<ScheduledControlEvent>>>,
    midi_fade_tx: Mutex<Producer<Vec<ScheduledMidiFadeRegion>>>,
    sf_tx: Mutex<Producer<Box<SoundFontBank>>>,
    sfz_tx: Mutex<Producer<SfzBusUpdate>>,
    sfz_registry: Arc<SfzRegistry>,
    clip_tx: Arc<Mutex<Producer<Vec<ScheduledAudioClip>>>>,
    fx_tx: Mutex<Producer<TrackFxUpdate>>,
    auto_tx: Mutex<Producer<BusAutomationUpdate>>,
    last_sent_automation: Mutex<BusAutomationCache>,
    preview_tx: Mutex<Producer<PreviewCommand>>,
    monitor_tx_slot: Mutex<Option<Producer<f32>>>,
    clip_cache: ClipSampleCache,
    stretch_cache: Arc<StretchCache>,
    latest_clip_inputs: Arc<Mutex<Vec<ScheduledAudioClipInput>>>,
    clip_sync_generation: Arc<AtomicU64>,
    stretch_worker_queue: Arc<(Mutex<Option<StretchJob>>, Condvar)>,
    sf_rom: Mutex<Option<Arc<SoundFont>>>,
    sf_status: Mutex<SoundFontStatus>,
    backend_name: String,
}

impl AudioEngine {
    pub fn start() -> Self {
        let (cmd_tx, cmd_rx) = RingBuffer::<AudioCommand>::new(512);
        let (seq_tx, seq_rx) = RingBuffer::<Vec<ScheduledNote>>::new(16);
        let (ctrl_tx, ctrl_rx) = RingBuffer::<Vec<ScheduledControlEvent>>::new(16);
        let (midi_fade_tx, midi_fade_rx) = RingBuffer::<Vec<ScheduledMidiFadeRegion>>::new(16);
        let (sf_tx, sf_rx) = RingBuffer::<Box<SoundFontBank>>::new(4);
        let (sfz_tx, sfz_rx) = RingBuffer::<SfzBusUpdate>::new(64);
        let (clip_tx, clip_rx) = RingBuffer::<Vec<ScheduledAudioClip>>::new(16);
        let (monitor_tx, monitor_rx) = RingBuffer::<f32>::new(8192);
        let (fx_tx, fx_rx) = RingBuffer::<TrackFxUpdate>::new(128);
        let (auto_tx, auto_rx) = RingBuffer::<BusAutomationUpdate>::new(512);
        let (preview_tx, preview_rx) = RingBuffer::<PreviewCommand>::new(16);
        let (garbage_tx, mut garbage_rx) = RingBuffer::<AudioGarbage>::new(256);

        let shared = Arc::new(SharedTransport::new(48_000));
        let mixer = Arc::new(SharedMixer::new());
        let shared_for_thread = Arc::clone(&shared);
        let mixer_for_thread = Arc::clone(&mixer);
        let (init_tx, init_rx) = std::sync::mpsc::channel::<String>();

        let consumers = AudioConsumers {
            cmd_rx,
            seq_rx,
            ctrl_rx,
            midi_fade_rx,
            sf_rx,
            sfz_rx,
            clip_rx,
            monitor_rx,
            fx_rx,
            auto_rx,
            preview_rx,
            garbage_tx,
        };

        let spawn_res = std::thread::Builder::new()
            .name("harp-audio-host".to_string())
            .spawn(move || {
                match start_cpal_stream(
                    Arc::clone(&shared_for_thread),
                    Arc::clone(&mixer_for_thread),
                    consumers,
                ) {
                    Ok((stream, backend_label)) => {
                        let _ = init_tx.send(backend_label);
                        while !shared_for_thread.shutdown.load(Ordering::Relaxed) {
                            while let Ok(item) = garbage_rx.pop() {
                                drop(item);
                            }
                            if shared_for_thread
                                .stream_error_flag
                                .swap(false, Ordering::AcqRel)
                            {
                                eprintln!("[project-harp] audio output stream reported a device error");
                            }
                            std::thread::sleep(Duration::from_millis(10));
                        }
                        drop(stream);
                        while let Ok(item) = garbage_rx.pop() {
                            drop(item);
                        }
                    }
                    Err(err_msg) => {
                        let _ = init_tx.send(format!("fallback-clock ({err_msg})"));
                        run_fallback_clock(shared_for_thread);
                    }
                }
            });

        let backend_name = match spawn_res {
            Ok(_) => init_rx
                .recv_timeout(Duration::from_secs(2))
                .unwrap_or_else(|_| "fallback-clock".to_string()),
            Err(err) => format!("unavailable ({err})"),
        };

        let sfz_registry = Arc::new(SfzRegistry::new());
        let clip_tx = Arc::new(Mutex::new(clip_tx));
        let clip_cache = Arc::new(Mutex::new(HashMap::new()));
        let stretch_cache = Arc::new(StretchCache::new());
        let clip_sync_generation = Arc::new(AtomicU64::new(0));
        let stretch_worker_queue: Arc<(Mutex<Option<StretchJob>>, Condvar)> =
            Arc::new((Mutex::new(None), Condvar::new()));

        // Persistent single coalescing worker for background time-stretching so rapid BPM drags
        // overwrite any queued job instead of spawning a storm of OS threads.
        {
            let queue = Arc::clone(&stretch_worker_queue);
            let shared_w = Arc::clone(&shared);
            let clip_cache_w = Arc::clone(&clip_cache);
            let stretch_cache_w = Arc::clone(&stretch_cache);
            let clip_tx_w = Arc::clone(&clip_tx);
            let gen_w = Arc::clone(&clip_sync_generation);
            let _ = std::thread::Builder::new()
                .name("harp-clip-stretch".to_string())
                .spawn(move || {
                    let (lock, cvar) = &*queue;
                    loop {
                        let job = {
                            let Ok(mut slot) = lock.lock() else {
                                break;
                            };
                            while slot.is_none() && !shared_w.shutdown.load(Ordering::Relaxed) {
                                let Ok(guard) = cvar.wait(slot) else {
                                    return;
                                };
                                slot = guard;
                            }
                            if shared_w.shutdown.load(Ordering::Relaxed) {
                                break;
                            }
                            slot.take()
                        };
                        if let Some(job) = job {
                            Self::compile_and_push_clips(
                                job.inputs,
                                job.project_bpm,
                                job.gen,
                                &clip_cache_w,
                                &stretch_cache_w,
                                &clip_tx_w,
                                &gen_w,
                            );
                        }
                    }
                });
        }

        Self {
            shared,
            mixer,
            cmd_tx: Mutex::new(cmd_tx),
            seq_tx: Mutex::new(seq_tx),
            ctrl_tx: Mutex::new(ctrl_tx),
            midi_fade_tx: Mutex::new(midi_fade_tx),
            sf_tx: Mutex::new(sf_tx),
            sfz_tx: Mutex::new(sfz_tx),
            sfz_registry,
            clip_tx,
            fx_tx: Mutex::new(fx_tx),
            auto_tx: Mutex::new(auto_tx),
            last_sent_automation: Mutex::new(empty_bus_automation_cache()),
            preview_tx: Mutex::new(preview_tx),
            monitor_tx_slot: Mutex::new(Some(monitor_tx)),
            clip_cache,
            stretch_cache,
            latest_clip_inputs: Arc::new(Mutex::new(Vec::new())),
            clip_sync_generation,
            stretch_worker_queue,
            sf_rom: Mutex::new(None),
            sf_status: Mutex::new(SoundFontStatus::fallback()),
            backend_name,
        }
    }

    /// Hands off the lock-free live-monitor ring buffer producer to `MicEngine`.
    pub fn take_monitor_producer(&self) -> Option<Producer<f32>> {
        self.monitor_tx_slot.lock().ok().and_then(|mut g| g.take())
    }

    /// Caches decoded clip samples in memory so timeline edits never re-read WAVs from disk.
    pub fn cache_clip_samples(&self, file_path: String, samples: Arc<Vec<f32>>, sample_rate: u32) {
        if let Ok(mut cache) = self.clip_cache.lock() {
            cache.insert(file_path, (samples, sample_rate));
        }
    }

    /// Returns a handle to the 2-tier RAM + disk `StretchCache`.
    pub fn stretch_cache(&self) -> Arc<StretchCache> {
        Arc::clone(&self.stretch_cache)
    }

    /// Binds the disk cache tier to `<project_dir>/.cache/` (or disables disk persistence when `None`).
    /// Bumps `clip_sync_generation` so any in-flight stretch job from the previous project aborts.
    pub fn set_project_dir(&self, project_dir: Option<&Path>) {
        self.clip_sync_generation.fetch_add(1, Ordering::AcqRel);
        self.stretch_cache.set_project_dir(project_dir);
    }

    /// Returns stats for the active (or specified) project's audio stretch cache.
    pub fn audio_cache_stats(&self, override_project_dir: Option<&Path>) -> AudioCacheStats {
        self.stretch_cache.stats(override_project_dir)
    }

    /// Clears RAM-cached stretched stems and deletes `.wav`/`.tmp` files in `<project_dir>/.cache/`.
    pub fn clear_audio_cache(
        &self,
        override_project_dir: Option<&Path>,
    ) -> ClearAudioCacheResult {
        self.clip_sync_generation.fetch_add(1, Ordering::AcqRel);
        self.stretch_cache.clear_all(override_project_dir)
    }

    /// Compiles timeline audio clip metadata into lock-free playback buffers.
    /// Clips requiring pitch-preserving time-stretching or pitch-shifting are resolved via the
    /// 2-tier `StretchCache` (RAM -> `<project_dir>/.cache/` -> `timestretch::render()`) off the
    /// audio thread with generation cancellation so rapid BPM/pitch drags never block playback.
    pub fn sync_audio_clips(&self, inputs: Vec<ScheduledAudioClipInput>) {
        if let Ok(mut latest) = self.latest_clip_inputs.lock() {
            *latest = inputs.clone();
        }
        self.dispatch_clip_sync(inputs);
    }

    fn dispatch_clip_sync(&self, inputs: Vec<ScheduledAudioClipInput>) {
        let project_bpm = self.shared.bpm();
        let gen = self.clip_sync_generation.fetch_add(1, Ordering::AcqRel) + 1;

        // Fast-path check: if every clip needing DSP is already in RAM (e.g., after parallel
        // rayon preload on project open), resolve synchronously (< 1ms).
        let needs_background_work = inputs.iter().any(|item| {
            let tempo_rate =
                effective_tempo_rate(item.original_bpm, item.sync_to_bpm, project_bpm);
            let (_, _, needs_dsp) = resolve_stretch_params(tempo_rate, item.pitch_semitones);
            if !needs_dsp {
                return false;
            }
            let key = StretchKey::from_source_path(
                Path::new(&item.file_path),
                tempo_rate,
                item.pitch_semitones,
            );
            self.stretch_cache.get_ram(&key).is_none()
        });

        let clip_cache = Arc::clone(&self.clip_cache);
        let stretch_cache = Arc::clone(&self.stretch_cache);
        let clip_tx = Arc::clone(&self.clip_tx);
        let generation = Arc::clone(&self.clip_sync_generation);

        if !needs_background_work {
            Self::compile_and_push_clips(
                inputs,
                project_bpm,
                gen,
                &clip_cache,
                &stretch_cache,
                &clip_tx,
                &generation,
            );
            return;
        }

        // Enqueue onto the single coalescing stretch worker (replacing any pending unstarted job).
        let (lock, cvar) = &*self.stretch_worker_queue;
        if let Ok(mut slot) = lock.lock() {
            *slot = Some(StretchJob {
                inputs,
                project_bpm,
                gen,
            });
            cvar.notify_one();
        }
    }

    fn compile_and_push_clips(
        inputs: Vec<ScheduledAudioClipInput>,
        project_bpm: f32,
        my_gen: u64,
        clip_cache: &ClipSampleCache,
        stretch_cache: &Arc<StretchCache>,
        clip_tx: &Arc<Mutex<Producer<Vec<ScheduledAudioClip>>>>,
        generation: &Arc<AtomicU64>,
    ) {
        let mut scheduled = Vec::with_capacity(inputs.len());
        for item in inputs {
            // Abort early if a newer BPM or clip edit superseded this job.
            if generation.load(Ordering::Acquire) != my_gen {
                return;
            }

            let raw_tempo =
                effective_tempo_rate(item.original_bpm, item.sync_to_bpm, project_bpm);
            let (_, _, needs_dsp) = resolve_stretch_params(raw_tempo, item.pitch_semitones);

            let (final_samples, sample_rate, applied_tempo) = if needs_dsp {
                let cache_key = StretchKey::from_source_path(
                    Path::new(&item.file_path),
                    raw_tempo,
                    item.pitch_semitones,
                );
                if let Some(hit) = stretch_cache.get_ram(&cache_key) {
                    (hit.samples, hit.sample_rate, hit.applied_tempo)
                } else {
                    let cached = clip_cache
                        .lock()
                        .ok()
                        .and_then(|c| c.get(&item.file_path).cloned());
                    let resolved = match cached {
                        Some(pair) => Some(pair),
                        None => match load_wav_mono(Path::new(&item.file_path)) {
                            Ok((samples, sr)) => {
                                let arc = Arc::new(samples);
                                if let Ok(mut c) = clip_cache.lock() {
                                    c.insert(item.file_path.clone(), (Arc::clone(&arc), sr));
                                }
                                Some((arc, sr))
                            }
                            Err(_) => None,
                        },
                    };
                    let Some((raw_samples, raw_sr)) = resolved else {
                        continue;
                    };
                    match stretch_cache.get_or_render(
                        &cache_key,
                        &raw_samples,
                        raw_sr,
                        raw_tempo,
                        item.pitch_semitones,
                    ) {
                        Ok(entry) => (entry.samples, entry.sample_rate, entry.applied_tempo),
                        Err(_) => (raw_samples, raw_sr, 1.0),
                    }
                }
            } else {
                let cached = clip_cache
                    .lock()
                    .ok()
                    .and_then(|c| c.get(&item.file_path).cloned());
                let resolved = match cached {
                    Some(pair) => Some(pair),
                    None => match load_wav_mono(Path::new(&item.file_path)) {
                        Ok((samples, sr)) => {
                            let arc = Arc::new(samples);
                            if let Ok(mut c) = clip_cache.lock() {
                                c.insert(item.file_path.clone(), (Arc::clone(&arc), sr));
                            }
                            Some((arc, sr))
                        }
                        Err(_) => None,
                    },
                };
                let Some((raw_samples, raw_sr)) = resolved else {
                    continue;
                };
                (raw_samples, raw_sr, 1.0)
            };

            scheduled.push(ScheduledAudioClip {
                samples: final_samples,
                sample_rate,
                start_beat: item.start_beat,
                trim_start_secs: item.trim_start_secs / applied_tempo,
                duration_secs: item.effective_total_secs() / applied_tempo,
                loop_unit_secs: item.duration_secs / applied_tempo,
                loop_phase_offset_secs: item.loop_phase_offset_secs / applied_tempo,
                fade_in_secs: item.fade_in_secs / applied_tempo,
                fade_out_secs: item.fade_out_secs / applied_tempo,
                gain: item.gain,
                track_bus: item.track_bus % (MAX_FX_BUSES as u8),
            });
        }

        if let Ok(mut tx) = clip_tx.lock() {
            // Re-check generation inside the lock to prevent a preempted older job from
            // overwriting newer clips in the RT ring buffer.
            if generation.load(Ordering::Acquire) != my_gen {
                return;
            }
            let _ = tx.push(scheduled);
        }
    }

    /// Scans directories for a `.sf2` SoundFont file and swaps it into the audio thread lock-free.
    pub fn load_default_soundfont(&self, search_dirs: &[PathBuf]) -> SoundFontStatus {
        if let Some(sf2_path) = find_first_sf2(search_dirs) {
            if let Ok(status) = self.load_soundfont_path(&sf2_path) {
                return status;
            }
        }
        self.soundfont_status()
    }

    pub fn load_soundfont_path(&self, path: &Path) -> Result<SoundFontStatus, String> {
        let sr = self.shared.sample_rate();
        let (synth, rom, status) = load_soundfont_synthesizer(path, sr)?;
        if let Ok(mut tx) = self.sf_tx.lock() {
            let _ = tx.push(synth);
        }
        if let Ok(mut rom_slot) = self.sf_rom.lock() {
            *rom_slot = Some(rom);
        }
        if let Ok(mut st) = self.sf_status.lock() {
            *st = status.clone();
        }
        Ok(status)
    }

    /// Returns a clone of the currently loaded `Arc<SoundFont>` ROM (if any) for offline rendering.
    pub fn active_soundfont_rom(&self) -> Option<Arc<SoundFont>> {
        self.sf_rom.lock().ok().and_then(|g| g.clone())
    }

    pub fn soundfont_status(&self) -> SoundFontStatus {
        self.sf_status
            .lock()
            .map(|s| s.clone())
            .unwrap_or_else(|_| SoundFontStatus::fallback())
    }

    pub fn soundfont_presets(&self) -> Vec<SoundFontPresetInfo> {
        self.sf_rom
            .lock()
            .ok()
            .and_then(|rom| rom.as_ref().map(|sf| extract_soundfont_presets(sf)))
            .unwrap_or_default()
    }

    pub fn reset_to_fallback(&self) -> SoundFontStatus {
        if let Ok(mut tx) = self.cmd_tx.lock() {
            let _ = tx.push(AudioCommand::ResetToFallback);
        }
        if let Ok(mut rom_slot) = self.sf_rom.lock() {
            *rom_slot = None;
        }
        let fallback = SoundFontStatus::fallback();
        if let Ok(mut st) = self.sf_status.lock() {
            *st = fallback.clone();
        }
        fallback
    }

    /// Real-time lock-free per-bus mixer update (Volume, Pan, Mute, Solo).
    pub fn set_track_mix(&self, bus: u8, volume: f32, pan: f32, muted: bool, solo: bool) {
        self.mixer.set_bus(bus, volume, pan, muted, solo);
    }

    /// Returns the live transport playhead beat when playing, or the caller's fallback beat when paused.
    pub fn resolve_recording_start_beat(&self, fallback_beat: f64) -> f64 {
        self.shared.resolve_recording_start_beat(fallback_beat)
    }

    pub fn set_track_sidechain_duck(&self, bus: u8, amount: f32) {
        self.mixer.set_bus_sidechain_duck(bus, amount);
    }

    pub fn set_track_hall_send(&self, bus: u8, amount: f32) {
        self.mixer.set_bus_hall_send(bus, amount);
    }

    pub fn sfz_registry(&self) -> Arc<SfzRegistry> {
        Arc::clone(&self.sfz_registry)
    }

    pub fn set_bus_sfz(&self, bus: u8, inst: Option<Arc<SfzInstrument>>) {
        if let Ok(mut tx) = self.sfz_tx.lock() {
            let _ = tx.push((bus as usize % MAX_FX_BUSES, inst));
        }
    }

    /// Real-time lock-free master output volume update (`0.0..1.25`).
    pub fn set_master_volume(&self, volume: f32) {
        self.mixer.set_master_volume(volume);
    }

    /// Reads and resets the latest post-fader stereo master meter peaks.
    pub fn master_meter_snapshot(&self) -> MasterMeterSnapshot {
        self.mixer.consume_meter_snapshot()
    }

    pub fn play(&self) -> TransportSnapshot {
        self.shared.play();
        self.snapshot()
    }

    pub fn pause(&self) -> TransportSnapshot {
        self.shared.pause();
        self.all_notes_off();
        self.snapshot()
    }

    pub fn stop(&self) -> TransportSnapshot {
        self.shared.stop();
        self.all_notes_off();
        self.snapshot()
    }

    pub fn seek(&self, beat: f64) -> TransportSnapshot {
        self.shared.seek(beat);
        self.snapshot()
    }

    pub fn set_bpm(&self, bpm: f32) -> TransportSnapshot {
        self.shared.set_bpm(bpm);
        let synced_inputs = self
            .latest_clip_inputs
            .lock()
            .ok()
            .and_then(|inputs| {
                if inputs.iter().any(|c| c.sync_to_bpm) {
                    Some(inputs.clone())
                } else {
                    None
                }
            });
        if let Some(inputs) = synced_inputs {
            self.dispatch_clip_sync(inputs);
        }
        self.snapshot()
    }

    pub fn set_metronome(&self, enabled: bool) -> TransportSnapshot {
        self.shared.set_metronome(enabled);
        self.snapshot()
    }

    pub fn trigger_metronome_click(&self, beat_index: u64) {
        if let Ok(mut tx) = self.cmd_tx.lock() {
            let _ = tx.push(AudioCommand::MetronomeClick { beat_index });
        }
    }

    pub fn set_monitor_bus(&self, bus: Option<u8>) {
        self.shared.set_monitor_bus(bus);
    }

    pub fn set_loop(&self, enabled: bool, start_beat: f64, end_beat: f64) -> TransportSnapshot {
        self.shared.set_loop(enabled, start_beat, end_beat);
        self.snapshot()
    }

    pub fn note_on(
        &self,
        channel: u8,
        note: u8,
        velocity: u8,
        bank: u16,
        program: u8,
        is_drum: bool,
    ) {
        if let Ok(mut tx) = self.cmd_tx.lock() {
            let _ = tx.push(AudioCommand::NoteOn {
                channel,
                note,
                velocity,
                bank,
                program,
                is_drum,
            });
        }
    }

    pub fn note_off(&self, channel: u8, note: u8) {
        if let Ok(mut tx) = self.cmd_tx.lock() {
            let _ = tx.push(AudioCommand::NoteOff { channel, note });
        }
    }

    pub fn all_notes_off(&self) {
        if let Ok(mut tx) = self.cmd_tx.lock() {
            let _ = tx.push(AudioCommand::AllNotesOff);
        }
    }

    pub fn sync_sequencer_notes(&self, mut notes: Vec<ScheduledNote>) {
        sequencer::sort_scheduled_notes(&mut notes);
        if let Ok(mut tx) = self.seq_tx.lock() {
            // If queue is full, we keep the most recent push attempt cleanly.
            let _ = tx.push(notes);
        }
    }

    pub fn sync_sequencer_controls(&self, mut controls: Vec<ScheduledControlEvent>) {
        sequencer::sort_scheduled_controls(&mut controls);
        if let Ok(mut tx) = self.ctrl_tx.lock() {
            let _ = tx.push(controls);
        }
    }

    pub fn sync_midi_fade_regions(&self, mut regions: Vec<ScheduledMidiFadeRegion>) {
        sequencer::sort_midi_fade_regions(&mut regions);
        if let Ok(mut tx) = self.midi_fade_tx.lock() {
            let _ = tx.push(regions);
        }
    }

    /// Updates a single track bus's FX chain lock-free (converts to stack-only Copy config on UI thread).
    pub fn set_track_fx(&self, bus: u8, params: FxParams) {
        let config = params.to_rt_config();
        if let Ok(mut tx) = self.fx_tx.lock() {
            let _ = tx.push(TrackFxUpdate {
                bus: bus % (MAX_FX_BUSES as u8),
                config,
            });
        }
    }

    /// Lock-free diffed sync of per-bus Volume & Filter Cutoff automation lanes.
    /// Only pushes `(bus, target)` pairs whose sanitized points actually changed so rapid
    /// drags never flood `auto_tx`, while deleted/undone tracks still clear cleanly.
    pub fn sync_automation_lanes(&self, tracks: Vec<(u8, Vec<AutomationLane>)>) {
        let updates = match self.last_sent_automation.lock() {
            Ok(mut cache) => diff_bus_automation_updates(&mut cache, tracks),
            Err(_) => return,
        };
        if updates.is_empty() {
            return;
        }
        if let Ok(mut tx) = self.auto_tx.lock() {
            for upd in updates {
                if let Err(rtrb::PushError::Full(rejected)) = tx.push(upd) {
                    // Revert cache entry for rejected update so the next sync retries cleanly.
                    if let Ok(mut cache) = self.last_sent_automation.lock() {
                        let idx = (rejected.bus as usize) % MAX_FX_BUSES;
                        match rejected.target {
                            AutomationTarget::Volume => cache[idx].0.clear(),
                            AutomationTarget::FilterCutoff => cache[idx].1.clear(),
                        }
                    }
                }
            }
        }
    }

    /// Plays a WAV file (or trimmed segment) through the lock-free PreviewPlayer.
    pub fn preview_play(
        &self,
        file_path: &str,
        start_secs: f64,
        end_secs: Option<f64>,
    ) -> Result<(), String> {
        let cached = self
            .clip_cache
            .lock()
            .ok()
            .and_then(|c| c.get(file_path).cloned());

        let (samples, sample_rate) = match cached {
            Some(pair) => pair,
            None => {
                let (mono, sr) = load_wav_mono(Path::new(file_path))?;
                let arc = Arc::new(mono);
                self.cache_clip_samples(file_path.to_string(), Arc::clone(&arc), sr);
                (arc, sr)
            }
        };

        let total_secs = samples.len() as f64 / (sample_rate.max(1) as f64);
        let end = end_secs.unwrap_or(total_secs).clamp(0.0, total_secs);
        if let Ok(mut tx) = self.preview_tx.lock() {
            let _ = tx.push(PreviewCommand::Play {
                samples,
                sample_rate,
                start_secs: start_secs.clamp(0.0, end),
                end_secs: end,
                gain: 0.9,
            });
        }
        Ok(())
    }

    pub fn preview_stop(&self) {
        if let Ok(mut tx) = self.preview_tx.lock() {
            let _ = tx.push(PreviewCommand::Stop);
        }
    }

    pub fn snapshot(&self) -> TransportSnapshot {
        TransportSnapshot {
            is_playing: self.shared.is_playing(),
            beat_position: self.shared.beat_position(),
            bpm: self.shared.bpm(),
            metronome_enabled: self.shared.metronome_enabled(),
            loop_enabled: self.shared.loop_enabled(),
            loop_start_beat: self.shared.loop_start_beat(),
            loop_end_beat: self.shared.loop_end_beat(),
            sample_rate: self.shared.sample_rate(),
            audio_backend: self.backend_name.clone(),
            soundfont: self.soundfont_status(),
        }
    }
}

impl Drop for AudioEngine {
    fn drop(&mut self) {
        self.shared.shutdown.store(true, Ordering::Relaxed);
        let (lock, cvar) = &*self.stretch_worker_queue;
        if let Ok(mut slot) = lock.lock() {
            *slot = None;
            cvar.notify_all();
        }
    }
}

const RENDER_CHUNK_FRAMES: usize = 64;

struct RenderState {
    local_beat: f64,
    last_seek_version: u64,
    was_playing: bool,
    metronome: MetronomeVoice,
    backend: SynthBackend,
    sequencer: TimelineSequencer,
    midi_fades: MidiFadePlayer,
    clip_player: AudioClipPlayer,
    fx_chains: Vec<TrackFxChain>,
    bus_automation: [BusAutomationProcessor; MAX_FX_BUSES],
    bus_smoothers: [BusGainSmoother; MAX_FX_BUSES],
    sidechain_follower: SidechainEnvelopeFollower,
    concert_hall: ConcertHallBus,
    master_chain: MasterBusChain,
    preview: PreviewPlayer,
    left_chunk: [f32; RENDER_CHUNK_FRAMES],
    right_chunk: [f32; RENDER_CHUNK_FRAMES],
    bus_left: [f32; RENDER_CHUNK_FRAMES],
    bus_right: [f32; RENDER_CHUNK_FRAMES],
    kick_left: [f32; RENDER_CHUNK_FRAMES],
    kick_right: [f32; RENDER_CHUNK_FRAMES],
    hall_left: [f32; RENDER_CHUNK_FRAMES],
    hall_right: [f32; RENDER_CHUNK_FRAMES],
    monitor_chunk: [f32; RENDER_CHUNK_FRAMES],
    live_held_mask: [u128; MAX_FX_BUSES],
    live_tail_frames: [u32; MAX_FX_BUSES],
    overflow_garbage: [Option<AudioGarbage>; 16],
}

impl RenderState {
    fn new() -> Self {
        let mut fx_chains = Vec::with_capacity(MAX_FX_BUSES);
        for _ in 0..MAX_FX_BUSES {
            fx_chains.push(TrackFxChain::new());
        }
        Self {
            local_beat: 0.0,
            last_seek_version: 0,
            was_playing: false,
            metronome: MetronomeVoice::new(),
            backend: SynthBackend::fallback(),
            sequencer: TimelineSequencer::new(),
            midi_fades: MidiFadePlayer::new(),
            clip_player: AudioClipPlayer::new(),
            fx_chains,
            bus_automation: std::array::from_fn(|_| BusAutomationProcessor::new()),
            bus_smoothers: std::array::from_fn(|_| BusGainSmoother::new()),
            sidechain_follower: SidechainEnvelopeFollower::new(),
            concert_hall: ConcertHallBus::new(),
            master_chain: MasterBusChain::new(48_000.0),
            preview: PreviewPlayer::new(),
            left_chunk: [0.0; RENDER_CHUNK_FRAMES],
            right_chunk: [0.0; RENDER_CHUNK_FRAMES],
            bus_left: [0.0; RENDER_CHUNK_FRAMES],
            bus_right: [0.0; RENDER_CHUNK_FRAMES],
            kick_left: [0.0; RENDER_CHUNK_FRAMES],
            kick_right: [0.0; RENDER_CHUNK_FRAMES],
            hall_left: [0.0; RENDER_CHUNK_FRAMES],
            hall_right: [0.0; RENDER_CHUNK_FRAMES],
            monitor_chunk: [0.0; RENDER_CHUNK_FRAMES],
            live_held_mask: [0; MAX_FX_BUSES],
            live_tail_frames: [0; MAX_FX_BUSES],
            overflow_garbage: std::array::from_fn(|_| None),
        }
    }

    #[inline]
    fn defer_drop(&mut self, item: AudioGarbage, garbage_tx: &mut Producer<AudioGarbage>) {
        if let Err(rtrb::PushError::Full(rejected)) = garbage_tx.push(item) {
            for slot in &mut self.overflow_garbage {
                if slot.is_none() {
                    *slot = Some(rejected);
                    return;
                }
            }
            // All 16 overflow slots + ring buffer are saturated; retain in slot 0 only as last resort.
        }
    }

    #[inline]
    fn render_buffer<T: cpal::Sample + cpal::FromSample<f32>>(
        &mut self,
        out: &mut [T],
        channels: usize,
        sample_rate: f32,
        shared: &SharedTransport,
        mixer: &SharedMixer,
        consumers: &mut AudioConsumers,
    ) {
        if channels == 0 {
            return;
        }
        // 0. Drain any previous overflow garbage into ring buffer off-thread.
        for slot in &mut self.overflow_garbage {
            if let Some(item) = slot.take() {
                if let Err(rtrb::PushError::Full(rejected)) = consumers.garbage_tx.push(item) {
                    *slot = Some(rejected);
                    break;
                }
            }
        }
        // 1. Hot-swap a newly loaded SoundFont synthesizer bank with ZERO heap allocations on RT thread.
        while let Ok(new_bank) = consumers.sf_rx.pop() {
            if let Some(old_bank) = self.backend.install_soundfont(new_bank) {
                self.defer_drop(AudioGarbage::SoundFont(old_bank), &mut consumers.garbage_tx);
            }
            for bus in 0..MAX_FX_BUSES {
                self.backend
                    .set_bus_fx_has_reverb(bus, self.fx_chains[bus].config().has_reverb());
            }
        }
        while let Ok((bus, inst)) = consumers.sfz_rx.pop() {
            if let Some(old_inst) = self.backend.set_bus_sfz(bus, inst) {
                self.defer_drop(AudioGarbage::Sfz(old_inst), &mut consumers.garbage_tx);
            }
        }

        // 2. Apply latest sequencer notes, recorded audio clips, per-track FX, and preview commands.
        while let Ok(new_notes) = consumers.seq_rx.pop() {
            let old = self.sequencer.replace_notes_with_release(
                new_notes,
                self.local_beat,
                &mut self.backend,
            );
            if old.capacity() > 0 {
                self.defer_drop(AudioGarbage::Notes(old), &mut consumers.garbage_tx);
            }
        }
        while let Ok(new_controls) = consumers.ctrl_rx.pop() {
            let old = self.sequencer.replace_controls(new_controls);
            if old.capacity() > 0 {
                self.defer_drop(AudioGarbage::Controls(old), &mut consumers.garbage_tx);
            }
            if self.was_playing {
                self.sequencer
                    .chase_controls_to(self.local_beat, &mut self.backend);
            }
        }
        while let Ok(new_fades) = consumers.midi_fade_rx.pop() {
            let old = self.midi_fades.replace_regions(new_fades);
            if old.capacity() > 0 {
                self.defer_drop(AudioGarbage::MidiFades(old), &mut consumers.garbage_tx);
            }
        }
        while let Ok(new_clips) = consumers.clip_rx.pop() {
            let old = self.clip_player.replace_clips(new_clips);
            if old.capacity() > 0 {
                self.defer_drop(AudioGarbage::Clips(old), &mut consumers.garbage_tx);
            }
        }
        while let Ok(fx_upd) = consumers.fx_rx.pop() {
            let idx = (fx_upd.bus as usize) % MAX_FX_BUSES;
            self.fx_chains[idx].set_config(fx_upd.config, sample_rate);
            self.backend
                .set_bus_fx_has_reverb(idx, self.fx_chains[idx].config().has_reverb());
        }
        while let Ok(auto_upd) = consumers.auto_rx.pop() {
            let idx = (auto_upd.bus as usize) % MAX_FX_BUSES;
            if let Some(old_arc) = self.bus_automation[idx].set_lane(auto_upd.target, auto_upd.points)
            {
                self.defer_drop(AudioGarbage::Automation(old_arc), &mut consumers.garbage_tx);
            }
        }
        while let Ok(prev_cmd) = consumers.preview_rx.pop() {
            if let Some(old_samples) = self.preview.apply(prev_cmd) {
                self.defer_drop(AudioGarbage::Samples(old_samples), &mut consumers.garbage_tx);
            }
        }

        // Prevent live-monitor latency buildup if input device runs faster than output.
        while consumers.monitor_rx.slots() > 2048 {
            let _ = consumers.monitor_rx.pop();
        }

        // 3. Handle external seek/stop cursor jumps BEFORE draining new live MIDI commands
        // so a `seek()` followed immediately by `note_on()` in the same audio buffer is heard.
        let seek_ver = shared.seek_version.load(Ordering::Acquire);
        if seek_ver != self.last_seek_version {
            self.live_held_mask = [0; MAX_FX_BUSES];
            self.live_tail_frames = [0; MAX_FX_BUSES];
            self.sequencer.stop_all(&mut self.backend);
            self.backend.all_notes_off();
            self.local_beat = f64::from_bits(shared.pending_seek_bits.load(Ordering::Relaxed));
            self.sequencer
                .chase_controls_to(self.local_beat, &mut self.backend);
            self.last_seek_version = seek_ver;
            self.was_playing = false;
        }

        // 4. Drain live MIDI / QWERTY / pad commands lock-free.
        while let Ok(cmd) = consumers.cmd_rx.pop() {
            match cmd {
                AudioCommand::NoteOn {
                    channel,
                    note,
                    velocity,
                    bank,
                    program,
                    is_drum,
                } => {
                    let bus = (channel as usize) % MAX_FX_BUSES;
                    if !is_drum {
                        self.live_held_mask[bus] |= 1u128 << (note & 127);
                    }
                    self.live_tail_frames[bus] = (sample_rate * 1.5).max(1.0) as u32;
                    self.backend
                        .note_on(channel, note, velocity, bank, program, is_drum, sample_rate);
                }
                AudioCommand::NoteOff { channel, note } => {
                    let bus = (channel as usize) % MAX_FX_BUSES;
                    self.live_held_mask[bus] &= !(1u128 << (note & 127));
                    let release_frames = (sample_rate * 0.75).max(1.0) as u32;
                    self.live_tail_frames[bus] = self.live_tail_frames[bus].max(release_frames);
                    self.backend.note_off(channel, note);
                }
                AudioCommand::AllNotesOff => {
                    self.live_held_mask = [0; MAX_FX_BUSES];
                    self.live_tail_frames = [0; MAX_FX_BUSES];
                    self.sequencer.stop_all(&mut self.backend);
                    self.backend.all_notes_off();
                }
                AudioCommand::ResetToFallback => {
                    self.live_held_mask = [0; MAX_FX_BUSES];
                    self.live_tail_frames = [0; MAX_FX_BUSES];
                    self.sequencer.stop_all(&mut self.backend);
                    if let Some(old_bank) = self.backend.reset_to_fallback() {
                        self.defer_drop(
                            AudioGarbage::SoundFont(old_bank),
                            &mut consumers.garbage_tx,
                        );
                    }
                }
                AudioCommand::MetronomeClick { beat_index } => {
                    self.metronome.trigger(beat_index, sample_rate);
                }
            }
        }

        let playing = shared.is_playing.load(Ordering::Acquire);
        let metro_on = shared.metronome_enabled.load(Ordering::Relaxed);
        let loop_on = shared.loop_enabled();
        let loop_start = shared.loop_start_beat();
        let loop_end = shared.loop_end_beat();
        let loop_active = loop_on && loop_end > loop_start;
        let bpm = shared.bpm();
        let step_beat = beats_per_frame(bpm, sample_rate as f64);

        if !playing && self.was_playing {
            self.sequencer.stop_all(&mut self.backend);
            self.was_playing = false;
        }

        let total_frames = out.len() / channels.max(1);
        let mut frame_offset = 0usize;
        let any_solo = mixer.any_solo();
        let master_vol = mixer.master_volume();
        let mut peak_l = 0.0f32;
        let mut peak_r = 0.0f32;
        let mut clipped = false;

        // Render in tiny 64-frame (~1.3ms) chunks so rustysynth, sequencer, and metronome stay
        // tightly phase-accurate with zero heap allocations!
        while frame_offset < total_frames {
            let chunk = (total_frames - frame_offset).min(RENDER_CHUNK_FRAMES);

            let chunk_start_beat = self.local_beat;
            let mut chunk_wrapped_end: Option<f64> = None;
            if playing {
                let just_started = !self.was_playing;
                if just_started && chunk_start_beat > 0.0 {
                    self.sequencer
                        .chase_controls_to(chunk_start_beat, &mut self.backend);
                }
                let chunk_end_beat = chunk_start_beat + step_beat * (chunk as f64);

                if loop_active && chunk_start_beat < loop_end && chunk_end_beat >= loop_end {
                    // Process up to loop_end, release held sequenced notes cleanly, then process
                    // the post-wrap remainder strictly when `wrapped_end > loop_start` (no +1e-6
                    // inflation, which previously double-triggered Beat 1 at 120 BPM / 48 kHz).
                    self.sequencer.process_window(
                        chunk_start_beat,
                        loop_end,
                        just_started,
                        sample_rate,
                        &mut self.backend,
                    );
                    self.sequencer.stop_all(&mut self.backend);
                    if loop_start > 0.0 {
                        self.sequencer
                            .chase_controls_to(loop_start, &mut self.backend);
                    }
                    let wrapped_end = loop_start + (chunk_end_beat - loop_end);
                    chunk_wrapped_end = Some(wrapped_end);
                    if wrapped_end > loop_start {
                        self.sequencer.process_window(
                            loop_start,
                            wrapped_end,
                            true,
                            sample_rate,
                            &mut self.backend,
                        );
                    }
                } else {
                    self.sequencer.process_window(
                        chunk_start_beat,
                        chunk_end_beat,
                        just_started,
                        sample_rate,
                        &mut self.backend,
                    );
                }
            }

            // Render drum buses first to drive kick sidechain envelope, then non-drum buses.
            self.left_chunk[..chunk].fill(0.0);
            self.right_chunk[..chunk].fill(0.0);
            self.kick_left[..chunk].fill(0.0);
            self.kick_right[..chunk].fill(0.0);
            self.hall_left[..chunk].fill(0.0);
            self.hall_right[..chunk].fill(0.0);

            // Drain live mic/guitar input samples lock-free for routing through the armed track's FX bus.
            let monitor_bus_opt = shared.monitor_bus();
            for slot in &mut self.monitor_chunk[..chunk] {
                let raw = consumers.monitor_rx.pop().unwrap_or(0.0);
                let safe = if raw.is_finite() { raw } else { 0.0 };
                *slot = if monitor_bus_opt.is_some() { safe } else { 0.0 };
            }

            for pass in 0..2 {
                let kick_env = if pass == 1 {
                    self.sidechain_follower.process_kick_chunk(
                        &self.kick_left[..chunk],
                        &self.kick_right[..chunk],
                        sample_rate,
                    )
                } else {
                    0.0
                };
                for bus in 0..MAX_FX_BUSES {
                    let is_drum = self.backend.bus_is_drum(bus);
                    if (pass == 0 && !is_drum) || (pass == 1 && is_drum) {
                        continue;
                    }
                    self.bus_left[..chunk].fill(0.0);
                    self.bus_right[..chunk].fill(0.0);

                    let synth_active = self.backend.render_bus_stereo(
                        bus,
                        &mut self.bus_left[..chunk],
                        &mut self.bus_right[..chunk],
                        sample_rate,
                    );
                    let live_monitoring =
                        self.live_held_mask[bus] != 0 || self.live_tail_frames[bus] > 0;
                    if self.live_held_mask[bus] == 0 && self.live_tail_frames[bus] > 0 {
                        self.live_tail_frames[bus] =
                            self.live_tail_frames[bus].saturating_sub(chunk as u32);
                    }
                    if playing && synth_active {
                        let loop_bounds = if loop_active {
                            Some((loop_start, loop_end))
                        } else {
                            None
                        };
                        self.midi_fades.apply_bus_chunk_ex(
                            bus as u8,
                            chunk_start_beat,
                            step_beat,
                            loop_bounds,
                            live_monitoring,
                            &mut self.bus_left[..chunk],
                            &mut self.bus_right[..chunk],
                        );
                    }

                    let clip_active = if playing {
                        self.clip_player.render_bus_chunk(
                            bus as u8,
                            chunk_start_beat,
                            bpm,
                            sample_rate,
                            &mut self.bus_left[..chunk],
                            &mut self.bus_right[..chunk],
                        )
                    } else {
                        false
                    };

                    let monitor_active = monitor_bus_opt == Some(bus);
                    if monitor_active {
                        for i in 0..chunk {
                            let m = self.monitor_chunk[i];
                            self.bus_left[i] += m;
                            self.bus_right[i] += m;
                        }
                    }

                    if synth_active
                        || clip_active
                        || monitor_active
                        || self.fx_chains[bus].config().has_tail()
                    {
                        self.fx_chains[bus].process_block(
                            &mut self.bus_left[..chunk],
                            &mut self.bus_right[..chunk],
                            sample_rate,
                            bpm,
                        );
                        let loop_bounds = if loop_active {
                            Some((loop_start, loop_end))
                        } else {
                            None
                        };
                        self.bus_automation[bus].process_block(
                            playing,
                            chunk_start_beat,
                            step_beat,
                            loop_bounds,
                            sample_rate,
                            &mut self.bus_left[..chunk],
                            &mut self.bus_right[..chunk],
                        );
                        let (mut target_l, mut target_r) = mixer.bus_target_gains(bus, any_solo);
                        if pass == 0 && (target_l > 0.0 || target_r > 0.0) {
                            for i in 0..chunk {
                                self.kick_left[i] += self.bus_left[i] * target_l;
                                self.kick_right[i] += self.bus_right[i] * target_r;
                            }
                        }
                        if pass == 1 {
                            let duck = sidechain_gain_from_env(
                                kick_env,
                                mixer.bus_sidechain_duck(bus),
                            );
                            target_l *= duck;
                            target_r *= duck;
                        }
                        self.bus_smoothers[bus].apply_chunk(
                            &mut self.bus_left[..chunk],
                            &mut self.bus_right[..chunk],
                            target_l,
                            target_r,
                        );
                        let hall_send = mixer.bus_hall_send(bus);
                        for i in 0..chunk {
                            let bl = self.bus_left[i];
                            let br = self.bus_right[i];
                            self.left_chunk[i] += bl;
                            self.right_chunk[i] += br;
                            if hall_send > 0.001 {
                                self.hall_left[i] += bl * hall_send;
                                self.hall_right[i] += br * hall_send;
                            }
                        }
                    } else if self.bus_automation[bus].has_active_lanes() {
                        let loop_bounds = if loop_active {
                            Some((loop_start, loop_end))
                        } else {
                            None
                        };
                        self.bus_automation[bus].process_block(
                            playing,
                            chunk_start_beat,
                            step_beat,
                            loop_bounds,
                            sample_rate,
                            &mut self.bus_left[..chunk],
                            &mut self.bus_right[..chunk],
                        );
                    }
                }
            }

            // Sum Shared Concert Hall Reverb return (~2.75s decay) into main stereo bus
            self.concert_hall.process_block(
                &mut self.hall_left[..chunk],
                &mut self.hall_right[..chunk],
                sample_rate,
            );
            for i in 0..chunk {
                self.left_chunk[i] += self.hall_left[i];
                self.right_chunk[i] += self.hall_right[i];
            }

            // Run Master Bus mastering chain (sub-mono, glue compression, warmth/air, lookahead limiter)
            self.master_chain.process_block(
                &mut self.left_chunk[..chunk],
                &mut self.right_chunk[..chunk],
                sample_rate,
            );

            for i in 0..chunk {
                if playing {
                    if !self.was_playing {
                        if metro_on && self.local_beat.fract() < 0.02 {
                            self.metronome
                                .trigger(self.local_beat.floor() as u64, sample_rate);
                        }
                        self.was_playing = true;
                    }

                    let prev_floor = self.local_beat.floor() as i64;
                    self.local_beat += step_beat;
                    if loop_active && self.local_beat >= loop_end {
                        self.local_beat = loop_start + (self.local_beat - loop_end);
                        if metro_on {
                            self.metronome
                                .trigger(self.local_beat.floor() as u64, sample_rate);
                        }
                    } else {
                        let curr_floor = self.local_beat.floor() as i64;
                        if metro_on && curr_floor > prev_floor {
                            self.metronome.trigger(curr_floor as u64, sample_rate);
                        }
                    }
                }

                let metro_s = self.metronome.next_sample(sample_rate);
                let prev_raw = self.preview.next_sample(sample_rate);
                let prev_s = if prev_raw.is_finite() { prev_raw } else { 0.0 };
                let raw_l = (self.left_chunk[i] + metro_s + prev_s) * master_vol;
                let raw_r = (self.right_chunk[i] + metro_s + prev_s) * master_vol;
                let safe_l = if raw_l.is_finite() { raw_l } else { 0.0 };
                let safe_r = if raw_r.is_finite() { raw_r } else { 0.0 };
                if safe_l.abs() > 0.97 || safe_r.abs() > 0.97 {
                    clipped = true;
                }
                let l = safe_l.clamp(-0.98, 0.98);
                let r = safe_r.clamp(-0.98, 0.98);
                peak_l = peak_l.max(l.abs());
                peak_r = peak_r.max(r.abs());

                let base = (frame_offset + i) * channels;
                if channels == 1 {
                    out[base] = T::from_sample((l + r) * 0.5);
                } else {
                    out[base] = T::from_sample(l);
                    out[base + 1] = T::from_sample(r);
                    for ch in 2..channels {
                        out[base + ch] = T::from_sample((l + r) * 0.5);
                    }
                }
            }

            // Keep `self.local_beat` strictly consistent with the sequencer's chunk-wrap decision
            // so 64-sample floating-point rounding never splits a wrap across adjacent chunks.
            if let Some(wrapped_end) = chunk_wrapped_end {
                self.local_beat = wrapped_end;
            }

            frame_offset += chunk;
        }

        mixer.publish_master_peaks(peak_l, peak_r, clipped);

        if playing {
            shared
                .beat_pos_bits
                .store(self.local_beat.to_bits(), Ordering::Relaxed);
        }
    }
}

fn start_cpal_stream(
    shared: Arc<SharedTransport>,
    mixer: Arc<SharedMixer>,
    mut consumers: AudioConsumers,
) -> Result<(cpal::Stream, String), String> {
    let host = cpal::default_host();
    let device = host
        .default_output_device()
        .ok_or_else(|| "no output device".to_string())?;

    let supported = device
        .default_output_config()
        .map_err(|e| format!("default config error: {e}"))?;

    let sample_rate = supported.sample_rate().0;
    let channels = supported.channels() as usize;
    if channels == 0 {
        return Err("output device reported 0 channels".to_string());
    }
    let sample_format = supported.sample_format();
    let mut stream_config: cpal::StreamConfig = supported.into();
    stream_config.buffer_size = cpal::BufferSize::Default;
    shared.sample_rate.store(sample_rate, Ordering::Relaxed);

    let host_label = format!("cpal-{:?} ({}Hz)", host.id(), sample_rate);
    let err_shared = Arc::clone(&shared);
    let err_fn = move |_err| {
        // Lock-free atomic flag only — never lock stderr or allocate inside a cpal error callback.
        err_shared.stream_error_flag.store(true, Ordering::Release);
    };

    let mut state = RenderState::new();
    let sr_f32 = sample_rate as f32;
    let shared_cb = Arc::clone(&shared);
    let mixer_cb = Arc::clone(&mixer);

    let stream = match sample_format {
        cpal::SampleFormat::F32 => device.build_output_stream(
            &stream_config,
            move |data: &mut [f32], _| {
                state.render_buffer(data, channels, sr_f32, &shared_cb, &mixer_cb, &mut consumers);
            },
            err_fn,
            None,
        ),
        cpal::SampleFormat::I16 => device.build_output_stream(
            &stream_config,
            move |data: &mut [i16], _| {
                state.render_buffer(data, channels, sr_f32, &shared_cb, &mixer_cb, &mut consumers);
            },
            err_fn,
            None,
        ),
        cpal::SampleFormat::U16 => device.build_output_stream(
            &stream_config,
            move |data: &mut [u16], _| {
                state.render_buffer(data, channels, sr_f32, &shared_cb, &mixer_cb, &mut consumers);
            },
            err_fn,
            None,
        ),
        other => return Err(format!("unsupported sample format: {other:?}")),
    }
    .map_err(|e| format!("stream build failed: {e}"))?;

    stream
        .play()
        .map_err(|e| format!("stream play failed: {e}"))?;

    Ok((stream, host_label))
}

fn run_fallback_clock(shared: Arc<SharedTransport>) {
    let mut last_tick = Instant::now();
    let mut local_beat = 0.0f64;
    let mut last_seek_version = 0u64;

    while !shared.shutdown.load(Ordering::Relaxed) {
        let now = Instant::now();
        let dt_secs = (now - last_tick).as_secs_f64();
        last_tick = now;

        let seek_ver = shared.seek_version.load(Ordering::Acquire);
        if seek_ver != last_seek_version {
            local_beat = f64::from_bits(shared.pending_seek_bits.load(Ordering::Relaxed));
            last_seek_version = seek_ver;
        }

        if shared.is_playing.load(Ordering::Acquire) {
            let bpm = shared.bpm() as f64;
            local_beat += dt_secs * (bpm / 60.0);
            if shared.loop_enabled() {
                let start = shared.loop_start_beat();
                let end = shared.loop_end_beat();
                if end > start && local_beat >= end {
                    local_beat = start + ((local_beat - start) % (end - start));
                }
            }
            shared
                .beat_pos_bits
                .store(local_beat.to_bits(), Ordering::Relaxed);
        }

        std::thread::sleep(Duration::from_millis(5));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bpm_clamps_to_safe_musical_range() {
        assert_eq!(clamp_bpm(10.0), MIN_BPM);
        assert_eq!(clamp_bpm(999.0), MAX_BPM);
        assert_eq!(clamp_bpm(f32::NAN), DEFAULT_BPM);
        assert_eq!(clamp_bpm(128.0), 128.0);
    }

    #[test]
    fn render_advances_exact_beats_for_120_bpm_at_48khz() {
        let sr = 48_000u32;
        let shared = SharedTransport::new(sr);
        shared.set_bpm(120.0);
        shared.set_metronome(true);
        shared.play();

        let (_cmd_tx, cmd_rx) = RingBuffer::<AudioCommand>::new(16);
        let (_seq_tx, seq_rx) = RingBuffer::<Vec<ScheduledNote>>::new(4);
        let (_ctrl_tx, ctrl_rx) = RingBuffer::<Vec<ScheduledControlEvent>>::new(4);
        let (_mf_tx, midi_fade_rx) = RingBuffer::<Vec<ScheduledMidiFadeRegion>>::new(4);
        let (_sf_tx, sf_rx) = RingBuffer::<Box<SoundFontBank>>::new(2);
        let (_sfz_tx, sfz_rx) = RingBuffer::<SfzBusUpdate>::new(4);
        let (_clip_tx, clip_rx) = RingBuffer::<Vec<ScheduledAudioClip>>::new(4);
        let (_mon_tx, monitor_rx) = RingBuffer::<f32>::new(64);
        let (_fx_tx, fx_rx) = RingBuffer::<TrackFxUpdate>::new(16);
        let (_auto_tx, auto_rx) = RingBuffer::<BusAutomationUpdate>::new(16);
        let (_prev_tx, preview_rx) = RingBuffer::<PreviewCommand>::new(4);
        let (garbage_tx, _garbage_rx) = RingBuffer::<AudioGarbage>::new(16);
        let mut consumers = AudioConsumers {
            cmd_rx,
            seq_rx,
            ctrl_rx,
            midi_fade_rx,
            sf_rx,
            sfz_rx,
            clip_rx,
            monitor_rx,
            fx_rx,
            auto_rx,
            preview_rx,
            garbage_tx,
        };
        let mut state = RenderState::new();

        // Render 1 full second (48,000 stereo frames = 96,000 samples) -> exactly 2.0 beats.
        let mixer = SharedMixer::new();
        let mut buf = vec![0.0f32; 48_000 * 2];
        state.render_buffer(&mut buf, 2, sr as f32, &shared, &mixer, &mut consumers);

        let beat = shared.beat_position();
        assert!(
            (beat - 2.0).abs() < 1e-6,
            "expected 2.0 beats after 1s at 120 BPM, got {beat}"
        );

        let peak = buf.iter().fold(0.0f32, |acc, &s| acc.max(s.abs()));
        assert!(peak > 0.1, "expected audible metronome clicks in rendered buffer");
    }

    #[test]
    fn stop_resets_playhead_to_zero() {
        let shared = SharedTransport::new(48_000);
        shared.seek(8.5);
        assert!((shared.beat_position() - 8.5).abs() < 1e-6);
        shared.stop();
        assert!(!shared.is_playing());
        assert_eq!(shared.beat_position(), 0.0);
    }

    #[test]
    fn render_buffer_plays_scheduled_notes_even_with_metronome_off() {
        let sr = 48_000u32;
        let shared = SharedTransport::new(sr);
        shared.set_bpm(120.0);
        shared.set_metronome(false);
        shared.play();

        let (_cmd_tx, cmd_rx) = RingBuffer::<AudioCommand>::new(16);
        let (mut seq_tx, seq_rx) = RingBuffer::<Vec<ScheduledNote>>::new(4);
        let (_ctrl_tx, ctrl_rx) = RingBuffer::<Vec<ScheduledControlEvent>>::new(4);
        let (_mf_tx, midi_fade_rx) = RingBuffer::<Vec<ScheduledMidiFadeRegion>>::new(4);
        let (_sf_tx, sf_rx) = RingBuffer::<Box<SoundFontBank>>::new(2);
        let (_sfz_tx, sfz_rx) = RingBuffer::<SfzBusUpdate>::new(4);
        let (_clip_tx, clip_rx) = RingBuffer::<Vec<ScheduledAudioClip>>::new(4);
        let (_mon_tx, monitor_rx) = RingBuffer::<f32>::new(64);
        let (_fx_tx, fx_rx) = RingBuffer::<TrackFxUpdate>::new(16);
        let (_auto_tx, auto_rx) = RingBuffer::<BusAutomationUpdate>::new(16);
        let (_prev_tx, preview_rx) = RingBuffer::<PreviewCommand>::new(4);
        let (garbage_tx, _garbage_rx) = RingBuffer::<AudioGarbage>::new(16);

        seq_tx
            .push(vec![ScheduledNote {
                channel: 9,
                bank: 128,
                program: 0,
                is_drum: true,
                note: 36, // Kick
                velocity: 115,
                start_beat: 0.0,
                duration_beats: 0.25,
            }])
            .unwrap();

        let mut consumers = AudioConsumers {
            cmd_rx,
            seq_rx,
            ctrl_rx,
            midi_fade_rx,
            sf_rx,
            sfz_rx,
            clip_rx,
            monitor_rx,
            fx_rx,
            auto_rx,
            preview_rx,
            garbage_tx,
        };
        let mut state = RenderState::new();
        let mixer = SharedMixer::new();
        let mut buf = vec![0.0f32; 4096 * 2];
        state.render_buffer(&mut buf, 2, sr as f32, &shared, &mixer, &mut consumers);

        let peak = buf.iter().fold(0.0f32, |acc, &s| acc.max(s.abs()));
        assert!(
            peak > 0.1,
            "expected audible scheduled kick drum with metronome off, got {peak}"
        );
    }

    #[test]
    fn render_buffer_loops_cleanly_at_four_bar_boundary() {
        let sr = 48_000u32;
        let shared = SharedTransport::new(sr);
        shared.set_bpm(120.0);
        shared.set_metronome(false);
        shared.set_loop(true, 0.0, 16.0);
        shared.seek(15.5);
        shared.play();

        let (_cmd_tx, cmd_rx) = RingBuffer::<AudioCommand>::new(16);
        let (mut seq_tx, seq_rx) = RingBuffer::<Vec<ScheduledNote>>::new(4);
        let (_ctrl_tx, ctrl_rx) = RingBuffer::<Vec<ScheduledControlEvent>>::new(4);
        let (_mf_tx, midi_fade_rx) = RingBuffer::<Vec<ScheduledMidiFadeRegion>>::new(4);
        let (_sf_tx, sf_rx) = RingBuffer::<Box<SoundFontBank>>::new(2);
        let (_sfz_tx, sfz_rx) = RingBuffer::<SfzBusUpdate>::new(4);
        let (_clip_tx, clip_rx) = RingBuffer::<Vec<ScheduledAudioClip>>::new(4);
        let (_mon_tx, monitor_rx) = RingBuffer::<f32>::new(64);
        let (_fx_tx, fx_rx) = RingBuffer::<TrackFxUpdate>::new(16);
        let (_auto_tx, auto_rx) = RingBuffer::<BusAutomationUpdate>::new(16);
        let (_prev_tx, preview_rx) = RingBuffer::<PreviewCommand>::new(4);
        let (garbage_tx, _garbage_rx) = RingBuffer::<AudioGarbage>::new(16);

        // Beat 0 downbeat kick should retrigger cleanly right after beat 16 wraps to 0.
        seq_tx
            .push(vec![ScheduledNote {
                channel: 9,
                bank: 128,
                program: 0,
                is_drum: true,
                note: 36,
                velocity: 115,
                start_beat: 0.0,
                duration_beats: 0.25,
            }])
            .unwrap();

        let mut consumers = AudioConsumers {
            cmd_rx,
            seq_rx,
            ctrl_rx,
            midi_fade_rx,
            sf_rx,
            sfz_rx,
            clip_rx,
            monitor_rx,
            fx_rx,
            auto_rx,
            preview_rx,
            garbage_tx,
        };
        let mut state = RenderState::new();
        let mixer = SharedMixer::new();

        // Render 0.5 seconds at 120 BPM = 1.0 beat: 15.5 -> wraps at 16.0 -> ends at 0.5.
        let mut buf = vec![0.0f32; 24_000 * 2];
        state.render_buffer(&mut buf, 2, sr as f32, &shared, &mixer, &mut consumers);

        let beat = shared.beat_position();
        assert!(
            (beat - 0.5).abs() < 1e-4,
            "expected wrapped playhead near 0.5 beats, got {beat}"
        );

        let peak = buf.iter().fold(0.0f32, |acc, &s| acc.max(s.abs()));
        assert!(
            peak > 0.1,
            "expected beat-0 kick to retrigger after loop wrap, got peak={peak}"
        );
    }

    #[test]
    fn render_buffer_allows_live_note_monitoring_during_post_fade_gap() {
        let sr = 48_000u32;
        let shared = SharedTransport::new(sr);
        shared.set_bpm(120.0);
        shared.set_metronome(false);
        shared.seek(5.0); // Inside post-fade-out gap after clip [0, 4]
        shared.play();

        let (mut cmd_tx, cmd_rx) = RingBuffer::<AudioCommand>::new(16);
        let (_seq_tx, seq_rx) = RingBuffer::<Vec<ScheduledNote>>::new(4);
        let (_ctrl_tx, ctrl_rx) = RingBuffer::<Vec<ScheduledControlEvent>>::new(4);
        let (mut mf_tx, midi_fade_rx) = RingBuffer::<Vec<ScheduledMidiFadeRegion>>::new(4);
        let (_sf_tx, sf_rx) = RingBuffer::<Box<SoundFontBank>>::new(2);
        let (_sfz_tx, sfz_rx) = RingBuffer::<SfzBusUpdate>::new(4);
        let (_clip_tx, clip_rx) = RingBuffer::<Vec<ScheduledAudioClip>>::new(4);
        let (_mon_tx, monitor_rx) = RingBuffer::<f32>::new(64);
        let (_fx_tx, fx_rx) = RingBuffer::<TrackFxUpdate>::new(16);
        let (_auto_tx, auto_rx) = RingBuffer::<BusAutomationUpdate>::new(16);
        let (_prev_tx, preview_rx) = RingBuffer::<PreviewCommand>::new(4);
        let (garbage_tx, _garbage_rx) = RingBuffer::<AudioGarbage>::new(16);

        mf_tx
            .push(vec![ScheduledMidiFadeRegion {
                bus: 0,
                start_beat: 0.0,
                end_beat: 4.0,
                fade_in_beats: 0.0,
                fade_out_beats: 1.0,
            }])
            .unwrap();
        cmd_tx
            .push(AudioCommand::NoteOn {
                channel: 0,
                note: 60,
                velocity: 110,
                bank: 0,
                program: 0,
                is_drum: false,
            })
            .unwrap();

        let mut consumers = AudioConsumers {
            cmd_rx,
            seq_rx,
            ctrl_rx,
            midi_fade_rx,
            sf_rx,
            sfz_rx,
            clip_rx,
            monitor_rx,
            fx_rx,
            auto_rx,
            preview_rx,
            garbage_tx,
        };
        let mut state = RenderState::new();
        let mixer = SharedMixer::new();
        let mut buf = vec![0.0f32; 2048 * 2];
        state.render_buffer(&mut buf, 2, sr as f32, &shared, &mixer, &mut consumers);

        let peak = buf.iter().fold(0.0f32, |acc, &s| acc.max(s.abs()));
        assert!(
            peak > 0.05,
            "live note played during post-fade-out gap must be audible, got peak={peak}"
        );
    }

    #[test]
    fn render_buffer_applies_volume_and_filter_automation_and_defers_drop() {
        let sr = 48_000u32;
        let shared = SharedTransport::new(sr);
        shared.set_bpm(120.0);
        shared.set_metronome(false);
        shared.play();

        let (mut cmd_tx, cmd_rx) = RingBuffer::<AudioCommand>::new(16);
        let (mut seq_tx, seq_rx) = RingBuffer::<Vec<ScheduledNote>>::new(4);
        let (_ctrl_tx, ctrl_rx) = RingBuffer::<Vec<ScheduledControlEvent>>::new(4);
        let (_mf_tx, midi_fade_rx) = RingBuffer::<Vec<ScheduledMidiFadeRegion>>::new(4);
        let (_sf_tx, sf_rx) = RingBuffer::<Box<SoundFontBank>>::new(2);
        let (_sfz_tx, sfz_rx) = RingBuffer::<SfzBusUpdate>::new(4);
        let (_clip_tx, clip_rx) = RingBuffer::<Vec<ScheduledAudioClip>>::new(4);
        let (_mon_tx, monitor_rx) = RingBuffer::<f32>::new(64);
        let (_fx_tx, fx_rx) = RingBuffer::<TrackFxUpdate>::new(16);
        let (mut auto_tx, auto_rx) = RingBuffer::<BusAutomationUpdate>::new(16);
        let (_prev_tx, preview_rx) = RingBuffer::<PreviewCommand>::new(4);
        let (garbage_tx, mut garbage_rx) = RingBuffer::<AudioGarbage>::new(16);

        seq_tx
            .push(vec![ScheduledNote {
                channel: 0,
                bank: 0,
                program: 48,
                is_drum: false,
                note: 60,
                velocity: 115,
                start_beat: 0.0,
                duration_beats: 4.0,
            }])
            .unwrap();

        let first_lane = Arc::new(vec![
            AutomationPoint {
                beat: 0.0,
                value: 0.0,
            },
            AutomationPoint {
                beat: 2.0,
                value: 0.0,
            },
        ]);
        auto_tx
            .push(BusAutomationUpdate {
                bus: 0,
                target: AutomationTarget::Volume,
                points: Arc::clone(&first_lane),
            })
            .unwrap();

        let mut consumers = AudioConsumers {
            cmd_rx,
            seq_rx,
            ctrl_rx,
            midi_fade_rx,
            sf_rx,
            sfz_rx,
            clip_rx,
            monitor_rx,
            fx_rx,
            auto_rx,
            preview_rx,
            garbage_tx,
        };
        let mut state = RenderState::new();
        let mixer = SharedMixer::new();

        // Render 0.25s while volume automation is 0.0 -> tail of buffer must be near-silent
        let mut buf = vec![0.0f32; 12_000 * 2];
        state.render_buffer(&mut buf, 2, sr as f32, &shared, &mixer, &mut consumers);
        let tail_peak = buf[16_000..]
            .iter()
            .fold(0.0f32, |acc, &s| acc.max(s.abs()));
        assert!(
            tail_peak < 0.01,
            "volume=0.0 automation during playback should silence bus 0, got tail_peak={tail_peak}"
        );

        // Now pause at beat 0.0 and trigger a live NoteOn: paused must relax to unity so live key is audible!
        shared.pause();
        shared.seek(0.0);
        cmd_tx
            .push(AudioCommand::NoteOn {
                channel: 0,
                note: 64,
                velocity: 115,
                bank: 0,
                program: 48,
                is_drum: false,
            })
            .unwrap();
        let mut paused_buf = vec![0.0f32; 12_000 * 2];
        state.render_buffer(
            &mut paused_buf,
            2,
            sr as f32,
            &shared,
            &mixer,
            &mut consumers,
        );
        let paused_tail_peak = paused_buf[8_000..]
            .iter()
            .fold(0.0f32, |acc, &s| acc.max(s.abs()));
        assert!(
            paused_tail_peak > 0.03,
            "live NoteOn while paused must NOT be silenced by beat-0 volume=0 automation, got {paused_tail_peak}"
        );

        // Replace the lane and verify the old Arc is deferred to garbage_rx (zero RT drop)
        auto_tx
            .push(BusAutomationUpdate {
                bus: 0,
                target: AutomationTarget::Volume,
                points: Arc::new(Vec::new()),
            })
            .unwrap();
        let mut tiny = vec![0.0f32; 128 * 2];
        state.render_buffer(&mut tiny, 2, sr as f32, &shared, &mixer, &mut consumers);
        let mut saw_auto_garbage = false;
        while let Ok(item) = garbage_rx.pop() {
            if matches!(item, AudioGarbage::Automation(_)) {
                saw_auto_garbage = true;
            }
        }
        assert!(
            saw_auto_garbage,
            "replacing an automation lane must defer-drop the old Arc via garbage_tx"
        );
    }

    #[test]
    fn render_buffer_routes_live_monitor_through_armed_bus_fx_chain() {
        use std::f32::consts::PI;

        let sr = 48_000u32;
        let shared = SharedTransport::new(sr);
        shared.set_bpm(120.0);
        shared.set_metronome(false);
        shared.pause(); // Live monitoring must work while paused (e.g. rehearsing guitar)
        shared.set_monitor_bus(Some(3));

        let (_cmd_tx, cmd_rx) = RingBuffer::<AudioCommand>::new(16);
        let (_seq_tx, seq_rx) = RingBuffer::<Vec<ScheduledNote>>::new(4);
        let (_ctrl_tx, ctrl_rx) = RingBuffer::<Vec<ScheduledControlEvent>>::new(4);
        let (_mf_tx, midi_fade_rx) = RingBuffer::<Vec<ScheduledMidiFadeRegion>>::new(4);
        let (_sf_tx, sf_rx) = RingBuffer::<Box<SoundFontBank>>::new(2);
        let (_sfz_tx, sfz_rx) = RingBuffer::<SfzBusUpdate>::new(4);
        let (_clip_tx, clip_rx) = RingBuffer::<Vec<ScheduledAudioClip>>::new(4);
        let (mut mon_tx, monitor_rx) = RingBuffer::<f32>::new(4096);
        let (mut fx_tx, fx_rx) = RingBuffer::<TrackFxUpdate>::new(16);
        let (_auto_tx, auto_rx) = RingBuffer::<BusAutomationUpdate>::new(16);
        let (_prev_tx, preview_rx) = RingBuffer::<PreviewCommand>::new(4);
        let (garbage_tx, _garbage_rx) = RingBuffer::<AudioGarbage>::new(16);

        // Configure a steep low-pass filter on Bus 3 so a 6 kHz live input is heavily attenuated
        // ONLY if monitor audio actually flows through Bus 3's FX chain!
        let fx_params = FxParams {
            slots: Some(vec![fx::FxSlot {
                id: "lpf-mon".to_string(),
                effect: fx::FxEffectType::Filter,
                enabled: true,
                mix: 100,
                param1: 5,  // ~150 Hz low cutoff
                param2: 10, // gentle Q
                param3: 0,  // Low-Pass mode
            }]),
            ..FxParams::default()
        };
        fx_tx
            .push(TrackFxUpdate {
                bus: 3,
                config: fx_params.to_rt_config(),
            })
            .unwrap();

        let n = 1024usize;
        for i in 0..n {
            let s = (2.0 * PI * 6_000.0 * i as f32 / sr as f32).sin() * 0.5;
            mon_tx.push(s).unwrap();
        }

        let mut consumers = AudioConsumers {
            cmd_rx,
            seq_rx,
            ctrl_rx,
            midi_fade_rx,
            sf_rx,
            sfz_rx,
            clip_rx,
            monitor_rx,
            fx_rx,
            auto_rx,
            preview_rx,
            garbage_tx,
        };
        let mut state = RenderState::new();
        let mixer = SharedMixer::new();
        mixer.set_bus(3, 100.0, 0.0, false, false);
        mixer.set_master_volume(100.0);

        let mut buf = vec![0.0f32; n * 2];
        state.render_buffer(&mut buf, 2, sr as f32, &shared, &mixer, &mut consumers);

        // Check second half after biquad settles: 6 kHz through 180 Hz LPF must be < 0.05 RMS
        // (whereas raw bypassed monitor would be ~0.35 RMS!)
        let tail = &buf[n..];
        let rms_filtered =
            (tail.iter().map(|s| s * s).sum::<f32>() / tail.len().max(1) as f32).sqrt();
        assert!(
            rms_filtered < 0.05,
            "live monitor routed through bus 3 LPF should attenuate 6 kHz sine (got rms={rms_filtered:.4})"
        );

        // And when monitor_bus is None, incoming monitor samples must stay silent
        shared.set_monitor_bus(None);
        for i in 0..512 {
            let s = (2.0 * PI * 440.0 * i as f32 / sr as f32).sin() * 0.5;
            let _ = mon_tx.push(s);
        }
        let mut silent_buf = vec![0.0f32; 512 * 2];
        state.render_buffer(
            &mut silent_buf,
            2,
            sr as f32,
            &shared,
            &mixer,
            &mut consumers,
        );
        let peak_off = silent_buf
            .iter()
            .fold(0.0f32, |acc, &s| acc.max(s.abs()));
        assert!(
            peak_off < 0.01,
            "monitor_bus=None must not pass monitor samples to master (peak={peak_off})"
        );
    }

    #[test]
    fn render_buffer_plays_standalone_metronome_click_while_paused() {
        let sr = 48_000u32;
        let shared = SharedTransport::new(sr);
        shared.set_bpm(120.0);
        shared.set_metronome(false);
        shared.pause();

        let (mut cmd_tx, cmd_rx) = RingBuffer::<AudioCommand>::new(16);
        let (_seq_tx, seq_rx) = RingBuffer::<Vec<ScheduledNote>>::new(4);
        let (_ctrl_tx, ctrl_rx) = RingBuffer::<Vec<ScheduledControlEvent>>::new(4);
        let (_mf_tx, midi_fade_rx) = RingBuffer::<Vec<ScheduledMidiFadeRegion>>::new(4);
        let (_sf_tx, sf_rx) = RingBuffer::<Box<SoundFontBank>>::new(2);
        let (_sfz_tx, sfz_rx) = RingBuffer::<SfzBusUpdate>::new(4);
        let (_clip_tx, clip_rx) = RingBuffer::<Vec<ScheduledAudioClip>>::new(4);
        let (_mon_tx, monitor_rx) = RingBuffer::<f32>::new(64);
        let (_fx_tx, fx_rx) = RingBuffer::<TrackFxUpdate>::new(16);
        let (_auto_tx, auto_rx) = RingBuffer::<BusAutomationUpdate>::new(16);
        let (_prev_tx, preview_rx) = RingBuffer::<PreviewCommand>::new(4);
        let (garbage_tx, _garbage_rx) = RingBuffer::<AudioGarbage>::new(16);

        cmd_tx
            .push(AudioCommand::MetronomeClick { beat_index: 0 })
            .unwrap();

        let mut consumers = AudioConsumers {
            cmd_rx,
            seq_rx,
            ctrl_rx,
            midi_fade_rx,
            sf_rx,
            sfz_rx,
            clip_rx,
            monitor_rx,
            fx_rx,
            auto_rx,
            preview_rx,
            garbage_tx,
        };
        let mut state = RenderState::new();
        let mixer = SharedMixer::new();
        let mut buf = vec![0.0f32; 2048 * 2];
        state.render_buffer(&mut buf, 2, sr as f32, &shared, &mixer, &mut consumers);

        let peak = buf.iter().fold(0.0f32, |acc, &s| acc.max(s.abs()));
        assert!(
            peak > 0.1,
            "standalone MetronomeClick while paused should produce audible click peak > 0.1, got {peak}"
        );
    }

    #[test]
    fn diff_automation_updates_skips_unchanged_buses_and_handles_rapid_drags() {
        let mut last_sent = empty_bus_automation_cache();
        let (mut tx, mut rx) = RingBuffer::<BusAutomationUpdate>::new(128);

        // Simulate 100 rapid pointermove drag updates on bus 0 Volume (without RT thread draining yet).
        // Previously this pushed 100 * 64 = 6,400 updates and dropped everything after drag #2!
        for step in 0..100 {
            let val = (step as f32) / 99.0;
            let updates = diff_bus_automation_updates(
                &mut last_sent,
                vec![(
                    0,
                    vec![AutomationLane {
                        target: AutomationTarget::Volume,
                        points: vec![AutomationPoint {
                            beat: 2.0,
                            value: val,
                        }],
                    }],
                )],
            );
            assert_eq!(
                updates.len(),
                1,
                "only the 1 modified (bus, target) lane should be pushed per drag step, got {}",
                updates.len()
            );
            for upd in updates {
                tx.push(upd)
                    .expect("100 single-lane drag updates must fit cleanly without dropping");
            }
        }

        // Verify the final value (1.0) landed intact at the tail of the ring buffer
        let mut last_val = -1.0f32;
        while let Ok(upd) = rx.pop() {
            last_val = upd.points[0].value;
        }
        assert!(
            (last_val - 1.0).abs() < 1e-6,
            "final dragged automation point must arrive intact, got {last_val}"
        );

        // Verify clearing bus 0 emits exactly 1 clearing update (not 64)
        let clear_updates = diff_bus_automation_updates(&mut last_sent, vec![]);
        assert_eq!(clear_updates.len(), 1);
        assert!(clear_updates[0].points.is_empty());
    }

    #[test]
    fn resolve_recording_start_beat_uses_live_playhead_when_playing() {
        let transport = SharedTransport::new(48_000);
        transport.seek(2.5);
        assert!((transport.resolve_recording_start_beat(1.0) - 1.0).abs() < 1e-6);

        transport.play();
        transport.seek(3.75);
        assert!((transport.resolve_recording_start_beat(1.0) - 3.75).abs() < 1e-6);
    }
}
