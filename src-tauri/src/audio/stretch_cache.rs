//! 2-tier pitch-preserving time-stretch cache (RAM + `<project_dir>/.cache/<blake3>.wav`).
//!
//! Tier 1: Bounded in-memory `HashMap<StretchKey, StretchedEntry>` for zero-latency playback.
//! Tier 2: 32-bit float mono WAV files in `<project_dir>/.cache/`, written atomically via `.tmp`
//!         and preloaded in parallel with `rayon` when reopening a saved project.

use crate::audio::clips::{resolve_stretch_params, stretch_clip_samples};
use rayon::prelude::*;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc, Mutex,
};

pub const CACHE_DIR_NAME: &str = ".cache";
pub const MAX_RAM_STRETCH_ENTRIES: usize = 24;
pub const MAX_DISK_CACHE_BYTES: u64 = 250 * 1024 * 1024; // 250 MB LRU disk cap

static TMP_WRITE_SEQ: AtomicU64 = AtomicU64::new(0);

/// Deterministic cache key for a stretched / pitch-shifted audio clip.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct StretchKey {
    pub clip_id: String,
    pub tempo_millis: u32,
    pub pitch_cents: i32,
}

impl StretchKey {
    /// Resolves a source audio path to a canonical key string so split/cloned clips
    /// sharing the same file on disk share one RAM entry and one `.cache/*.wav` render.
    pub fn canonical_source_key(path: &Path) -> String {
        std::fs::canonicalize(path)
            .unwrap_or_else(|_| path.to_path_buf())
            .to_string_lossy()
            .to_string()
    }

    /// Builds a `StretchKey` keyed by canonical source file path, tempo rate
    /// (`project_bpm / original_bpm`), and pitch shift in semitones.
    pub fn from_source_path(path: &Path, tempo_rate: f64, pitch_semitones: f32) -> Self {
        Self::from_params(Self::canonical_source_key(path), tempo_rate, pitch_semitones)
    }

    /// Builds a `StretchKey` from source identity, tempo rate (`project_bpm / original_bpm`),
    /// and pitch shift in semitones.
    pub fn from_params(
        clip_id: impl Into<String>,
        tempo_rate: f64,
        pitch_semitones: f32,
    ) -> Self {
        let safe_tempo = if tempo_rate.is_finite() {
            tempo_rate.clamp(0.25, 4.0)
        } else {
            1.0
        };
        let safe_pitch = if pitch_semitones.is_finite() {
            (pitch_semitones as f64).clamp(-12.0, 12.0)
        } else {
            0.0
        };
        Self {
            clip_id: clip_id.into(),
            tempo_millis: (safe_tempo * 1000.0).round() as u32,
            pitch_cents: (safe_pitch * 100.0).round() as i32,
        }
    }

    /// Deterministic BLAKE3 filename (`<64-hex>.wav`) hashed with the `"stretch_v1:"` prefix,
    /// `clip_id`, `tempo_millis`, and `pitch_cents`.
    pub fn cache_filename(&self) -> String {
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"stretch_v1:");
        hasher.update(self.clip_id.as_bytes());
        hasher.update(b":");
        hasher.update(&self.tempo_millis.to_le_bytes());
        hasher.update(b":");
        hasher.update(&self.pitch_cents.to_le_bytes());
        format!("{}.wav", hasher.finalize().to_hex())
    }
}

/// Cached stretched audio buffer stored in RAM.
#[derive(Debug, Clone)]
pub struct StretchedEntry {
    pub samples: Arc<Vec<f32>>,
    pub sample_rate: u32,
    pub applied_tempo: f64,
}

/// Summary of the audio stretch cache for the Settings UI.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioCacheStats {
    pub file_count: usize,
    pub total_bytes: u64,
    pub ram_entries: usize,
    pub cache_dir: Option<String>,
}

/// Result returned after manually clearing the audio stretch cache.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClearAudioCacheResult {
    pub removed_files: usize,
    pub freed_bytes: u64,
}

struct RamEntry {
    entry: StretchedEntry,
    last_used: u64,
}

enum CacheReadError {
    Io,
    Corrupt,
}

/// 2-tier RAM + disk cache for pre-rendered stretched/transposed stems.
pub struct StretchCache {
    ram: Mutex<HashMap<StretchKey, RamEntry>>,
    cache_dir: Mutex<Option<PathBuf>>,
    epoch: AtomicU64,
    access_seq: AtomicU64,
    in_flight: Mutex<HashMap<StretchKey, Arc<Mutex<()>>>>,
}

impl StretchCache {
    pub fn new() -> Self {
        Self {
            ram: Mutex::new(HashMap::new()),
            cache_dir: Mutex::new(None),
            epoch: AtomicU64::new(0),
            access_seq: AtomicU64::new(1),
            in_flight: Mutex::new(HashMap::new()),
        }
    }

    /// Binds the disk cache tier to `<project_dir>/.cache/` (or disables disk caching if `None`).
    /// Bumps the cache epoch so in-flight renders from a previous project cannot poison this one.
    pub fn set_project_dir(&self, project_dir: Option<&Path>) {
        self.epoch.fetch_add(1, Ordering::AcqRel);
        if let Ok(mut slot) = self.cache_dir.lock() {
            *slot = project_dir.map(|dir| dir.join(CACHE_DIR_NAME));
        }
    }

    /// Returns the active `<project_dir>/.cache/` path, if a saved project is open.
    pub fn cache_dir(&self) -> Option<PathBuf> {
        self.cache_dir.lock().ok().and_then(|g| g.clone())
    }

    /// Clears all RAM-cached stretched stems and bumps the cache epoch.
    pub fn clear_ram(&self) {
        self.epoch.fetch_add(1, Ordering::AcqRel);
        if let Ok(mut ram) = self.ram.lock() {
            ram.clear();
        }
    }

    pub fn ram_len(&self) -> usize {
        self.ram.lock().map(|r| r.len()).unwrap_or(0)
    }

    /// Tier 1 lookup: checks RAM only and updates LRU recency on hit.
    pub fn get_ram(&self, key: &StretchKey) -> Option<StretchedEntry> {
        let mut ram = self.ram.lock().ok()?;
        let rec = ram.get_mut(key)?;
        rec.last_used = self.access_seq.fetch_add(1, Ordering::Relaxed);
        Some(rec.entry.clone())
    }

    /// Inserts an entry into the bounded RAM tier using LRU eviction.
    pub fn insert_ram(&self, key: StretchKey, entry: StretchedEntry) {
        let seq = self.access_seq.fetch_add(1, Ordering::Relaxed);
        if let Ok(mut ram) = self.ram.lock() {
            if ram.len() >= MAX_RAM_STRETCH_ENTRIES && !ram.contains_key(&key) {
                if let Some(lru_key) = ram
                    .iter()
                    .min_by_key(|(_, v)| v.last_used)
                    .map(|(k, _)| k.clone())
                {
                    ram.remove(&lru_key);
                }
            }
            ram.insert(
                key,
                RamEntry {
                    entry,
                    last_used: seq,
                },
            );
        }
    }

    fn insert_ram_if_epoch(&self, key: StretchKey, entry: StretchedEntry, expected_epoch: u64) {
        if self.epoch.load(Ordering::Acquire) != expected_epoch {
            return;
        }
        self.insert_ram(key, entry);
    }

    fn acquire_key_lock(&self, key: &StretchKey) -> Arc<Mutex<()>> {
        if let Ok(mut map) = self.in_flight.lock() {
            return map
                .entry(key.clone())
                .or_insert_with(|| Arc::new(Mutex::new(())))
                .clone();
        }
        Arc::new(Mutex::new(()))
    }

    fn release_key_lock(&self, key: &StretchKey, key_lock: &Arc<Mutex<()>>) {
        if let Ok(mut map) = self.in_flight.lock() {
            if Arc::strong_count(key_lock) <= 2 {
                map.remove(key);
            }
        }
    }

    /// 2-tier lookup:
    /// 1. Check RAM first.
    /// 2. Deduplicate concurrent renders for the same `StretchKey`.
    /// 3. Check `<project_dir>/.cache/<blake3>.wav` (32-bit float WAV via `hound`).
    /// 4. On miss, run `timestretch::render()`, store in RAM, and atomically write `.tmp` → `.wav`.
    pub fn get_or_render(
        &self,
        key: &StretchKey,
        source_samples: &Arc<Vec<f32>>,
        sample_rate: u32,
        tempo_rate: f64,
        pitch_semitones: f32,
    ) -> Result<StretchedEntry, String> {
        let (applied_tempo, _safe_pitch, needs_dsp) =
            resolve_stretch_params(tempo_rate, pitch_semitones);
        if !needs_dsp || source_samples.is_empty() {
            return Ok(StretchedEntry {
                samples: Arc::clone(source_samples),
                sample_rate,
                applied_tempo: 1.0,
            });
        }

        // Tier 1: RAM (fast path without per-key lock)
        if let Some(hit) = self.get_ram(key) {
            return Ok(hit);
        }

        let start_epoch = self.epoch.load(Ordering::Acquire);
        let key_lock = self.acquire_key_lock(key);
        let _render_guard = key_lock.lock().ok();

        // Re-check RAM after acquiring per-key lock in case a concurrent thread just finished it.
        if let Some(hit) = self.get_ram(key) {
            drop(_render_guard);
            self.release_key_lock(key, &key_lock);
            return Ok(hit);
        }

        let result = (|| {
            // Tier 2: Disk (<project_dir>/.cache/<hash>.wav)
            let disk_dir = self.cache_dir();
            if let Some(ref dir) = disk_dir {
                let wav_path = dir.join(key.cache_filename());
                if wav_path.is_file() {
                    match read_cached_wav_f32_typed(&wav_path) {
                        Ok((samples, disk_sr)) if !samples.is_empty() => {
                            let entry = StretchedEntry {
                                samples: Arc::new(samples),
                                sample_rate: disk_sr,
                                applied_tempo,
                            };
                            self.insert_ram_if_epoch(key.clone(), entry.clone(), start_epoch);
                            return Ok(entry);
                        }
                        Ok(_) | Err(CacheReadError::Corrupt) => {
                            // Corrupted or empty cache file — remove and re-render cleanly.
                            let _ = std::fs::remove_file(&wav_path);
                        }
                        Err(CacheReadError::Io) => {
                            // Transient I/O / AV lock — do not delete a potentially valid cache file.
                        }
                    }
                }
            }

            // Tier 3: Render via timestretch::render()
            let (stretched, rendered_tempo) =
                stretch_clip_samples(source_samples, sample_rate, tempo_rate, pitch_semitones)?;

            let entry = StretchedEntry {
                samples: Arc::clone(&stretched),
                sample_rate,
                applied_tempo: rendered_tempo,
            };

            if self.epoch.load(Ordering::Acquire) == start_epoch {
                self.insert_ram_if_epoch(key.clone(), entry.clone(), start_epoch);
                if let Some(ref dir) = disk_dir {
                    let _ = write_cached_wav_f32_atomic(
                        dir,
                        &key.cache_filename(),
                        &stretched,
                        sample_rate,
                    );
                }
            }

            Ok(entry)
        })();

        drop(_render_guard);
        self.release_key_lock(key, &key_lock);
        result
    }

    /// Persists any currently-in-RAM entries matching `pairs` (`(dest_key, optional_src_alias)`)
    /// to `<project_dir>/.cache/` under `dest_key.cache_filename()`. If found only under
    /// `src_alias` (e.g., first save copying an audio stem into `<project>/audio/`), promotes
    /// the entry under `dest_key` in RAM as well.
    pub fn persist_ram_entries_with_aliases(
        &self,
        pairs: &[(StretchKey, Option<StretchKey>)],
    ) -> usize {
        let Some(dir) = self.cache_dir() else {
            return 0;
        };
        let mut to_write: Vec<(String, StretchedEntry)> = Vec::new();
        let mut to_promote: Vec<(StretchKey, StretchedEntry)> = Vec::new();
        let mut seen = HashSet::new();

        {
            let Ok(ram) = self.ram.lock() else {
                return 0;
            };
            for (dest_key, alias_key) in pairs {
                let filename = dest_key.cache_filename();
                if !seen.insert(filename.clone()) {
                    continue;
                }
                if let Some(rec) = ram.get(dest_key) {
                    to_write.push((filename, rec.entry.clone()));
                } else if let Some(alias) = alias_key {
                    if let Some(rec) = ram.get(alias) {
                        to_promote.push((dest_key.clone(), rec.entry.clone()));
                        to_write.push((filename, rec.entry.clone()));
                    }
                }
            }
        }

        for (dest_key, entry) in to_promote {
            self.insert_ram(dest_key, entry);
        }

        let mut written = 0usize;
        for (filename, entry) in to_write {
            if dir.join(&filename).is_file() {
                continue;
            }
            if write_cached_wav_f32_atomic(&dir, &filename, &entry.samples, entry.sample_rate)
                .is_ok()
            {
                written += 1;
            }
        }
        written
    }

    /// Loads all existing cached `.wav` stems for `items` from `<project_dir>/.cache/`
    /// in parallel using `rayon` and populates the RAM tier. Returns the count of cache hits.
    pub fn preload_from_disk_parallel(&self, items: Vec<(StretchKey, f64, f32)>) -> usize {
        let start_epoch = self.epoch.load(Ordering::Acquire);
        let Some(dir) = self.cache_dir() else {
            return 0;
        };
        if items.is_empty() || !dir.is_dir() {
            return 0;
        }

        let loaded: Vec<(StretchKey, StretchedEntry)> = items
            .into_par_iter()
            .filter_map(|(key, tempo_rate, pitch_semitones)| {
                let (applied_tempo, _, needs_dsp) =
                    resolve_stretch_params(tempo_rate, pitch_semitones);
                if !needs_dsp {
                    return None;
                }
                let wav_path = dir.join(key.cache_filename());
                if !wav_path.is_file() {
                    return None;
                }
                match read_cached_wav_f32_typed(&wav_path) {
                    Ok((samples, sr)) if !samples.is_empty() => Some((
                        key,
                        StretchedEntry {
                            samples: Arc::new(samples),
                            sample_rate: sr,
                            applied_tempo,
                        },
                    )),
                    Ok(_) | Err(CacheReadError::Corrupt) => {
                        let _ = std::fs::remove_file(&wav_path);
                        None
                    }
                    Err(CacheReadError::Io) => None,
                }
            })
            .collect();

        if self.epoch.load(Ordering::Acquire) != start_epoch {
            return 0;
        }

        let count = loaded.len();
        for (key, entry) in loaded {
            self.insert_ram_if_epoch(key, entry, start_epoch);
        }
        count
    }

    /// Returns disk + RAM stats for the active or specified project directory.
    pub fn stats(&self, override_project_dir: Option<&Path>) -> AudioCacheStats {
        let dir = override_project_dir
            .map(|p| p.join(CACHE_DIR_NAME))
            .or_else(|| self.cache_dir());
        disk_cache_stats(dir.as_deref(), self.ram_len())
    }

    /// Clears RAM cache and removes all `.wav` and `.tmp` files in `.cache/`.
    pub fn clear_all(&self, override_project_dir: Option<&Path>) -> ClearAudioCacheResult {
        self.clear_ram();
        let dir = override_project_dir
            .map(|p| p.join(CACHE_DIR_NAME))
            .or_else(|| self.cache_dir());
        clear_disk_cache(dir.as_deref())
    }
}

impl Default for StretchCache {
    fn default() -> Self {
        Self::new()
    }
}

fn read_cached_wav_f32_typed(path: &Path) -> Result<(Vec<f32>, u32), CacheReadError> {
    let mut reader = hound::WavReader::open(path).map_err(|e| match e {
        hound::Error::IoError(_) => CacheReadError::Io,
        _ => CacheReadError::Corrupt,
    })?;
    let spec = reader.spec();
    let samples: Vec<f32> = match (spec.sample_format, spec.bits_per_sample) {
        (hound::SampleFormat::Int, 16) => reader
            .samples::<i16>()
            .map(|res| res.map(|s| (s as f32 / 32_768.0).clamp(-1.0, 1.0)))
            .collect::<Result<Vec<f32>, _>>()
            .map_err(|e| match e {
                hound::Error::IoError(_) => CacheReadError::Io,
                _ => CacheReadError::Corrupt,
            })?,
        (hound::SampleFormat::Float, 32) => reader
            .samples::<f32>()
            .collect::<Result<Vec<f32>, _>>()
            .map_err(|e| match e {
                hound::Error::IoError(_) => CacheReadError::Io,
                _ => CacheReadError::Corrupt,
            })?,
        _ => return Err(CacheReadError::Corrupt),
    };
    Ok((samples, spec.sample_rate.max(1)))
}

/// Enforces an mtime-based LRU byte budget on `.wav` files in `cache_dir`,
/// deleting oldest entries first while protecting `protect_filename` (if provided).
pub fn enforce_disk_cache_lru_cap(
    cache_dir: &Path,
    max_bytes: u64,
    protect_filename: Option<&str>,
) -> usize {
    if !cache_dir.is_dir() {
        return 0;
    }
    let Ok(entries) = std::fs::read_dir(cache_dir) else {
        return 0;
    };
    let mut files: Vec<(PathBuf, String, u64, std::time::SystemTime)> = Vec::new();
    let mut total_bytes = 0u64;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !name.to_ascii_lowercase().ends_with(".wav") {
            continue;
        }
        if let Ok(meta) = entry.metadata() {
            let len = meta.len();
            let mtime = meta.modified().unwrap_or(std::time::UNIX_EPOCH);
            let name_owned = name.to_string();
            total_bytes = total_bytes.saturating_add(len);
            files.push((path, name_owned, len, mtime));
        }
    }
    if total_bytes <= max_bytes {
        return 0;
    }
    // Evict oldest modified files first until total size fits under `max_bytes`.
    files.sort_by_key(|(_, _, _, mtime)| *mtime);
    let mut evicted = 0usize;
    for (path, name, len, _) in files {
        if total_bytes <= max_bytes {
            break;
        }
        if protect_filename.is_some_and(|p| p == name) {
            continue;
        }
        if std::fs::remove_file(&path).is_ok() {
            total_bytes = total_bytes.saturating_sub(len);
            evicted += 1;
        }
    }
    evicted
}

/// Writes a 16-bit PCM mono WAV (50% smaller than f32) to a `.tmp` file first,
/// atomically renames it to `<filename>`, and enforces the 250 MB LRU disk cap.
pub fn write_cached_wav_f32_atomic(
    cache_dir: &Path,
    filename: &str,
    samples: &[f32],
    sample_rate: u32,
) -> Result<PathBuf, String> {
    std::fs::create_dir_all(cache_dir)
        .map_err(|e| format!("Failed creating cache directory {}: {e}", cache_dir.display()))?;

    let final_path = cache_dir.join(filename);
    let seq = TMP_WRITE_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_name = format!("{filename}.{}-{seq}.tmp", std::process::id());
    let tmp_path = cache_dir.join(tmp_name);

    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: sample_rate.max(1),
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };

    let write_res: Result<(), String> = (|| {
        let mut writer = hound::WavWriter::create(&tmp_path, spec)
            .map_err(|e| format!("Failed creating temp cache WAV: {e}"))?;
        for &sample in samples {
            let clean = if sample.is_finite() {
                sample.clamp(-1.0, 1.0)
            } else {
                0.0
            };
            let q = (clean * 32_767.0).round().clamp(-32_768.0, 32_767.0) as i16;
            writer
                .write_sample(q)
                .map_err(|e| format!("Failed writing cache sample: {e}"))?;
        }
        writer
            .finalize()
            .map_err(|e| format!("Failed finalizing temp cache WAV: {e}"))?;
        Ok(())
    })();

    if let Err(err) = write_res {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(err);
    }

    match std::fs::rename(&tmp_path, &final_path) {
        Ok(()) => {
            enforce_disk_cache_lru_cap(cache_dir, MAX_DISK_CACHE_BYTES, Some(filename));
            Ok(final_path)
        }
        Err(err) => {
            // On Windows, `rename` fails if the destination already exists (e.g., concurrent render).
            if final_path.is_file() {
                let _ = std::fs::remove_file(&tmp_path);
                Ok(final_path)
            } else {
                let _ = std::fs::remove_file(&tmp_path);
                Err(format!(
                    "Failed renaming temp cache WAV to {}: {err}",
                    final_path.display()
                ))
            }
        }
    }
}

/// Returns `true` if a `.tmp` file is safe to prune (either belongs to another PID,
/// has an unrecognized name, or is older than 60 seconds).
fn is_stale_tmp_file(name: &str, path: &Path) -> bool {
    let my_pid = std::process::id();
    // Format: `<filename>.<pid>-<seq>.tmp`
    if let Some(stem) = name.strip_suffix(".tmp") {
        if let Some((_, pid_seq)) = stem.rsplit_once('.') {
            if let Some((pid_str, _)) = pid_seq.split_once('-') {
                if let Ok(pid) = pid_str.parse::<u32>() {
                    if pid == my_pid {
                        // Our own process may still be writing this file; only prune if > 60s old.
                        let is_old = std::fs::metadata(path)
                            .and_then(|m| m.modified())
                            .ok()
                            .and_then(|mtime| mtime.elapsed().ok())
                            .map(|age| age.as_secs() >= 60)
                            .unwrap_or(false);
                        return is_old;
                    }
                }
            }
        }
    }
    true
}

/// Removes any orphaned `.wav` (not in `active_filenames`) and stale `.tmp` files
/// inside `cache_dir`. Returns the number of deleted files.
pub fn prune_disk_cache(cache_dir: &Path, active_filenames: &HashSet<String>) -> usize {
    if !cache_dir.is_dir() {
        return 0;
    }
    let Ok(entries) = std::fs::read_dir(cache_dir) else {
        return 0;
    };

    let mut pruned = 0usize;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let lower = name.to_ascii_lowercase();
        let should_delete = if lower.ends_with(".tmp") {
            is_stale_tmp_file(name, &path)
        } else if lower.ends_with(".wav") {
            !active_filenames.contains(name)
        } else {
            false
        };

        if should_delete && std::fs::remove_file(&path).is_ok() {
            pruned += 1;
        }
    }
    pruned
}

/// Measures the `.wav` and `.tmp` files inside `cache_dir`.
pub fn disk_cache_stats(cache_dir: Option<&Path>, ram_entries: usize) -> AudioCacheStats {
    let mut file_count = 0usize;
    let mut total_bytes = 0u64;

    if let Some(dir) = cache_dir {
        if let Ok(entries) = std::fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if !path.is_file() {
                    continue;
                }
                let lower = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if lower.ends_with(".wav") || lower.ends_with(".tmp") {
                    file_count += 1;
                    if let Ok(meta) = entry.metadata() {
                        total_bytes += meta.len();
                    }
                }
            }
        }
    }

    AudioCacheStats {
        file_count,
        total_bytes,
        ram_entries,
        cache_dir: cache_dir.map(|p| p.to_string_lossy().to_string()),
    }
}

/// Deletes all `.wav` and `.tmp` files inside `cache_dir`.
pub fn clear_disk_cache(cache_dir: Option<&Path>) -> ClearAudioCacheResult {
    let Some(dir) = cache_dir else {
        return ClearAudioCacheResult {
            removed_files: 0,
            freed_bytes: 0,
        };
    };
    if !dir.is_dir() {
        return ClearAudioCacheResult {
            removed_files: 0,
            freed_bytes: 0,
        };
    }

    let mut removed_files = 0usize;
    let mut freed_bytes = 0u64;
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let lower = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if lower.ends_with(".wav") || lower.ends_with(".tmp") {
                let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
                if std::fs::remove_file(&path).is_ok() {
                    removed_files += 1;
                    freed_bytes += size;
                }
            }
        }
    }

    ClearAudioCacheResult {
        removed_files,
        freed_bytes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    fn sine_wave(sr: u32, secs: f32, freq: f32) -> Arc<Vec<f32>> {
        let len = (sr as f32 * secs) as usize;
        let samples: Vec<f32> = (0..len)
            .map(|i| (TAU * freq * (i as f32) / (sr as f32)).sin() * 0.4)
            .collect();
        Arc::new(samples)
    }

    #[test]
    fn stretch_key_cache_filename_is_deterministic_and_sensitive() {
        let k1 = StretchKey::from_params("clip-drums-1", 1.25, 0.0);
        let k2 = StretchKey::from_params("clip-drums-1", 1.25, 0.0);
        let k_other_clip = StretchKey::from_params("clip-bass-1", 1.25, 0.0);
        let k_other_tempo = StretchKey::from_params("clip-drums-1", 1.26, 0.0);
        let k_other_pitch = StretchKey::from_params("clip-drums-1", 1.25, 1.0);

        let f1 = k1.cache_filename();
        assert_eq!(f1, k2.cache_filename());
        assert!(f1.ends_with(".wav"));
        assert_eq!(f1.len(), 64 + 4);
        assert_ne!(f1, k_other_clip.cache_filename());
        assert_ne!(f1, k_other_tempo.cache_filename());
        assert_ne!(f1, k_other_pitch.cache_filename());
    }

    #[test]
    fn two_tier_cache_writes_atomically_and_reloads_from_disk() {
        let root = std::env::temp_dir().join("project_harp_test_stretch_cache_2tier");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();

        let cache = StretchCache::new();
        cache.set_project_dir(Some(&root));

        let sr = 48_000u32;
        let source = sine_wave(sr, 0.35, 220.0);
        let key = StretchKey::from_params("clip-1", 1.25, 2.0);

        // Tier 3 miss -> renders & persists to <root>/.cache/<hash>.wav
        let rendered = cache
            .get_or_render(&key, &source, sr, 1.25, 2.0)
            .expect("stretch render should succeed");
        assert!(!rendered.samples.is_empty());

        let cache_dir = root.join(CACHE_DIR_NAME);
        let expected_wav = cache_dir.join(key.cache_filename());
        assert!(expected_wav.is_file(), "expected cached wav on disk");

        // Ensure no leftover .tmp files exist
        let has_tmp = std::fs::read_dir(&cache_dir)
            .unwrap()
            .flatten()
            .any(|e| e.file_name().to_string_lossy().ends_with(".tmp"));
        assert!(!has_tmp, "no leftover .tmp files should remain");

        // Clear RAM and verify Tier 2 disk hit returns identical samples
        cache.clear_ram();
        assert!(cache.get_ram(&key).is_none());

        // Pass an empty/dummy source? No, pass source so needs_dsp runs; compare exact samples.
        let reloaded = cache
            .get_or_render(&key, &source, sr, 1.25, 2.0)
            .expect("disk cache hit should succeed");
        assert_eq!(reloaded.sample_rate, sr);
        assert_eq!(reloaded.samples.len(), rendered.samples.len());
        let max_err = reloaded
            .samples
            .iter()
            .zip(rendered.samples.iter())
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        assert!(
            max_err <= 1e-4,
            "16-bit PCM cache round-trip max quantization error too high: {max_err}"
        );
        assert!(cache.get_ram(&key).is_some(), "disk hit should promote to RAM");

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn prune_disk_cache_removes_orphans_and_tmp_files() {
        let root = std::env::temp_dir().join("project_harp_test_stretch_cache_prune");
        let _ = std::fs::remove_dir_all(&root);
        let cache_dir = root.join(CACHE_DIR_NAME);
        std::fs::create_dir_all(&cache_dir).unwrap();

        let keep_key = StretchKey::from_params("clip-active", 1.1, 0.0);
        let keep_name = keep_key.cache_filename();
        write_cached_wav_f32_atomic(&cache_dir, &keep_name, &[0.1, -0.1, 0.2], 48_000).unwrap();
        write_cached_wav_f32_atomic(&cache_dir, "orphan_old.wav", &[0.0, 0.0], 48_000).unwrap();
        std::fs::write(cache_dir.join("interrupted.wav.123-0.tmp"), b"partial").unwrap();

        let mut active = HashSet::new();
        active.insert(keep_name.clone());

        let pruned = prune_disk_cache(&cache_dir, &active);
        assert_eq!(pruned, 2);
        assert!(cache_dir.join(&keep_name).is_file());
        assert!(!cache_dir.join("orphan_old.wav").exists());
        assert!(!cache_dir.join("interrupted.wav.123-0.tmp").exists());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn parallel_preload_warms_ram_from_disk_cache() {
        let root = std::env::temp_dir().join("project_harp_test_stretch_cache_rayon");
        let _ = std::fs::remove_dir_all(&root);
        let cache_dir = root.join(CACHE_DIR_NAME);
        std::fs::create_dir_all(&cache_dir).unwrap();

        let k1 = StretchKey::from_params("stem-drums", 1.2, 0.0);
        let k2 = StretchKey::from_params("stem-bass", 1.2, -2.0);
        let k3 = StretchKey::from_params("stem-missing", 1.2, 0.0);

        write_cached_wav_f32_atomic(&cache_dir, &k1.cache_filename(), &[0.5, -0.5, 0.25], 48_000)
            .unwrap();
        write_cached_wav_f32_atomic(&cache_dir, &k2.cache_filename(), &[-0.25, 0.75], 44_100)
            .unwrap();

        let cache = StretchCache::new();
        cache.set_project_dir(Some(&root));

        let hits = cache.preload_from_disk_parallel(vec![
            (k1.clone(), 1.2, 0.0),
            (k2.clone(), 1.2, -2.0),
            (k3.clone(), 1.2, 0.0),
        ]);
        assert_eq!(hits, 2);
        assert!(cache.get_ram(&k1).is_some());
        assert!(cache.get_ram(&k2).is_some());
        assert!(cache.get_ram(&k3).is_none());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn ram_cache_evicts_only_lru_entry_instead_of_clearing_all() {
        let cache = StretchCache::new();
        let dummy = StretchedEntry {
            samples: Arc::new(vec![0.1, 0.2]),
            sample_rate: 48_000,
            applied_tempo: 1.0,
        };

        for i in 0..MAX_RAM_STRETCH_ENTRIES {
            let key = StretchKey::from_params(format!("clip-{i}"), 1.1, 0.0);
            cache.insert_ram(key, dummy.clone());
        }
        assert_eq!(cache.ram_len(), MAX_RAM_STRETCH_ENTRIES);

        // Touch clip-0 so clip-1 becomes the least recently used entry
        let k0 = StretchKey::from_params("clip-0", 1.1, 0.0);
        let k1 = StretchKey::from_params("clip-1", 1.1, 0.0);
        assert!(cache.get_ram(&k0).is_some());

        // Inserting one more entry should evict only clip-1, preserving all others
        let k_extra = StretchKey::from_params("clip-extra", 1.1, 0.0);
        cache.insert_ram(k_extra.clone(), dummy);

        assert_eq!(cache.ram_len(), MAX_RAM_STRETCH_ENTRIES);
        assert!(cache.get_ram(&k1).is_none(), "clip-1 should be evicted as LRU");
        assert!(cache.get_ram(&k0).is_some(), "clip-0 should remain after touch");
        assert!(cache.get_ram(&k_extra).is_some(), "new entry should be present");
    }

    #[test]
    fn disk_cache_lru_cap_evicts_oldest_files_and_protects_newest() {
        let root = std::env::temp_dir().join("project_harp_test_stretch_cache_lru_cap");
        let _ = std::fs::remove_dir_all(&root);
        let cache_dir = root.join(CACHE_DIR_NAME);
        std::fs::create_dir_all(&cache_dir).unwrap();

        let payload = vec![0.25f32; 2048]; // ~4 KB each as 16-bit PCM WAV
        write_cached_wav_f32_atomic(&cache_dir, "oldest.wav", &payload, 48_000).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(25));
        write_cached_wav_f32_atomic(&cache_dir, "middle.wav", &payload, 48_000).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(25));
        write_cached_wav_f32_atomic(&cache_dir, "newest.wav", &payload, 48_000).unwrap();

        // Cap at 5 KB -> must evict oldest + middle, keeping protected newest.wav
        let evicted = enforce_disk_cache_lru_cap(&cache_dir, 5_000, Some("newest.wav"));
        assert_eq!(evicted, 2);
        assert!(!cache_dir.join("oldest.wav").exists());
        assert!(!cache_dir.join("middle.wav").exists());
        assert!(cache_dir.join("newest.wav").is_file());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn stretch_key_from_source_path_deduplicates_equivalent_paths_and_aliases() {
        let root = std::env::temp_dir().join(format!(
            "project_harp_test_stretch_source_key_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let audio_dir = root.join("audio");
        std::fs::create_dir_all(&audio_dir).unwrap();
        let file_a = audio_dir.join("stem.wav");
        std::fs::write(&file_a, b"stub").unwrap();
        let unnormalized = audio_dir.join(".").join("stem.wav");

        let k_a = StretchKey::from_source_path(&file_a, 1.25, 2.0);
        let k_b = StretchKey::from_source_path(&unnormalized, 1.25, 2.0);
        assert_eq!(k_a, k_b);
        assert_eq!(k_a.cache_filename(), k_b.cache_filename());

        let _ = std::fs::remove_dir_all(&root);
    }
}
