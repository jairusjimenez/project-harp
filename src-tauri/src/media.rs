//! FFmpeg sidecar media extraction, sample-accurate WAV trimming, and FX Library management
//! (local `.wav`/`.mp3` import + direct audio URL download).

use crate::audio::{
    clips::{compute_waveform_peaks, load_wav_mono},
    mic::project_audio_dir,
    AudioEngine,
};
use futures_util::StreamExt;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::AppHandle;
#[cfg(desktop)]
use tauri_plugin_shell::ShellExt;
use tokio::io::AsyncWriteExt;

const MAX_URL_DOWNLOAD_BYTES: u64 = 30 * 1024 * 1024; // 30 MB safety limit
const HTTP_CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const HTTP_READ_TIMEOUT: Duration = Duration::from_secs(30);
#[cfg(desktop)]
const FFMPEG_EXTRACT_TIMEOUT: Duration = Duration::from_secs(180);

struct TempFileGuard(PathBuf);

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn sanitize_url_audio_ext(raw: Option<&str>) -> &'static str {
    match raw.map(|s| s.to_ascii_lowercase()).as_deref() {
        Some("wav") => "wav",
        Some("mp3") => "mp3",
        Some("ogg") => "ogg",
        Some("flac") => "flac",
        Some("m4a") => "m4a",
        Some("aac") => "aac",
        Some("webm") => "webm",
        _ => "mp3",
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtractedAudioClip {
    pub name: String,
    pub file_path: String,
    pub sample_rate: u32,
    pub duration_secs: f64,
    pub peaks: Vec<f32>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FxLibraryItem {
    pub id: String,
    pub name: String,
    pub file_path: String,
    pub sample_rate: u32,
    pub duration_secs: f64,
    pub size_bytes: u64,
    pub peaks: Vec<f32>,
}

pub fn extractor_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = project_audio_dir(app)?.join("extractor");
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("Failed to create extractor dir: {e}"))?;
    Ok(dir)
}

pub fn fx_library_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = project_audio_dir(app)?.join("fx-library");
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("Failed to create FX library dir: {e}"))?;
    Ok(dir)
}

fn timestamp_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

fn sanitize_stem(raw: &str) -> String {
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
        format!("fx-clip-{}", timestamp_ms())
    } else {
        trimmed.chars().take(48).collect()
    }
}

/// Runs the bundled Tauri v2 FFmpeg sidecar to decode any video/audio file into
/// mono 48 kHz 16-bit PCM WAV (desktop targets only).
#[cfg(desktop)]
async fn run_ffmpeg_to_wav(
    app: &AppHandle,
    input_path: &Path,
    output_wav: &Path,
) -> Result<(), String> {
    let input_str = input_path.to_string_lossy().to_string();
    let output_str = output_wav.to_string_lossy().to_string();

    let cmd = app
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
            "1",
            "-ar",
            "48000",
            "-c:a",
            "pcm_s16le",
            &output_str,
        ]);

    let output = tokio::time::timeout(FFMPEG_EXTRACT_TIMEOUT, cmd.output())
        .await
        .map_err(|_| "FFmpeg extraction timed out.".to_string())?
        .map_err(|e| format!("Failed to execute FFmpeg sidecar: {e}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "FFmpeg extraction failed: {}",
            stderr.trim()
        ));
    }

    if !output_wav.is_file() {
        return Err("FFmpeg did not produce an output WAV file.".to_string());
    }

    Ok(())
}

#[cfg(mobile)]
async fn run_ffmpeg_to_wav(
    _app: &AppHandle,
    _input_path: &Path,
    _output_wav: &Path,
) -> Result<(), String> {
    Err("Video/MP3 extraction via FFmpeg sidecar is available on desktop. On mobile, import .wav files directly.".to_string())
}

/// Writes mono `f32` samples as 16-bit PCM WAV.
pub fn write_wav_mono(path: &Path, samples: &[f32], sample_rate: u32) -> Result<(), String> {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: sample_rate.max(8_000),
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(path, spec)
        .map_err(|e| format!("Failed to create WAV {:?}: {e}", path))?;
    for &s in samples {
        let clamped = s.clamp(-1.0, 1.0);
        let pcm = (clamped * (i16::MAX as f32)) as i16;
        writer
            .write_sample(pcm)
            .map_err(|e| format!("Failed writing WAV sample: {e}"))?;
    }
    writer
        .finalize()
        .map_err(|e| format!("Failed finalizing WAV: {e}"))?;
    Ok(())
}

/// Extracts audio from a local video/audio file (`.mp4`, `.mov`, `.mkv`, `.wav`, `.mp3`)
/// into the staging directory, computes waveform peaks, and caches it for instant preview.
pub async fn extract_audio_file(
    app: &AppHandle,
    engine: &AudioEngine,
    source_path: &str,
) -> Result<ExtractedAudioClip, String> {
    let src = Path::new(source_path);
    if !src.is_file() {
        return Err(format!("File not found: {source_path}"));
    }

    let stem = src
        .file_stem()
        .and_then(|s| s.to_str())
        .map(sanitize_stem)
        .unwrap_or_else(|| format!("clip-{}", timestamp_ms()));

    let ext = src
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    let staging_dir = extractor_dir(app)?;
    let out_wav = staging_dir.join(format!("{}-{}.wav", stem, timestamp_ms()));

    if ext == "wav" {
        let (mono, sr) = load_wav_mono(src)?;
        write_wav_mono(&out_wav, &mono, sr)?;
    } else {
        run_ffmpeg_to_wav(app, src, &out_wav).await?;
    }

    let (samples, sr) = load_wav_mono(&out_wav)?;
    if samples.is_empty() {
        return Err("Extracted audio contains no samples.".to_string());
    }

    let duration_secs = samples.len() as f64 / (sr.max(1) as f64);
    let peaks = compute_waveform_peaks(&samples, 180);
    let out_str = out_wav.to_string_lossy().to_string();

    engine.cache_clip_samples(out_str.clone(), Arc::new(samples), sr);

    Ok(ExtractedAudioClip {
        name: stem,
        file_path: out_str,
        sample_rate: sr,
        duration_secs,
        peaks,
    })
}

/// Sample-accurately slices `[start_secs .. end_secs]` from `source_wav` into `dest_wav`,
/// applying a tiny 2ms anti-click fade on both edges.
pub fn slice_wav_segment(
    source_wav: &Path,
    dest_wav: &Path,
    start_secs: f64,
    end_secs: f64,
) -> Result<(Vec<f32>, u32, f64), String> {
    let (samples, sr) = load_wav_mono(source_wav)?;
    if samples.is_empty() {
        return Err("Source WAV is empty.".to_string());
    }

    let total_secs = samples.len() as f64 / (sr.max(1) as f64);
    let s = start_secs.clamp(0.0, total_secs);
    let e = end_secs.clamp(s, total_secs);
    let start_idx = ((s * sr as f64).floor() as usize).min(samples.len());
    let end_idx = ((e * sr as f64).ceil() as usize).clamp(start_idx, samples.len());

    if end_idx <= start_idx {
        return Err("Trim selection is empty.".to_string());
    }

    let mut sliced = samples[start_idx..end_idx].to_vec();
    let fade_samples = ((sr as f64 * 0.002) as usize).min(sliced.len() / 2);
    for i in 0..fade_samples {
        let gain = (i as f32) / (fade_samples.max(1) as f32);
        sliced[i] *= gain;
        let tail = sliced.len() - 1 - i;
        sliced[tail] *= gain;
    }

    write_wav_mono(dest_wav, &sliced, sr)?;
    let duration_secs = sliced.len() as f64 / (sr.max(1) as f64);
    Ok((sliced, sr, duration_secs))
}

/// Saves a trimmed segment from an extracted WAV either into the FX Library or into `audio/`
/// ready to drop onto a timeline track.
pub fn save_trimmed_clip(
    app: &AppHandle,
    engine: &AudioEngine,
    source_wav: &str,
    name: &str,
    start_secs: f64,
    end_secs: f64,
    to_library: bool,
) -> Result<FxLibraryItem, String> {
    let clean_name = sanitize_stem(name);
    let target_dir = if to_library {
        fx_library_dir(app)?
    } else {
        project_audio_dir(app)?
    };

    let filename = format!("{}-{}.wav", clean_name, timestamp_ms());
    let dest_path = target_dir.join(&filename);

    let (samples, sr, duration_secs) =
        slice_wav_segment(Path::new(source_wav), &dest_path, start_secs, end_secs)?;

    let peaks = compute_waveform_peaks(&samples, 96);
    let size_bytes = std::fs::metadata(&dest_path).map(|m| m.len()).unwrap_or(0);
    let dest_str = dest_path.to_string_lossy().to_string();

    engine.cache_clip_samples(dest_str.clone(), Arc::new(samples), sr);

    Ok(FxLibraryItem {
        id: filename,
        name: clean_name,
        file_path: dest_str,
        sample_rate: sr,
        duration_secs,
        size_bytes,
        peaks,
    })
}

/// Lists all `.wav` samples stored in the project's FX Library directory.
pub fn list_fx_library(app: &AppHandle) -> Result<Vec<FxLibraryItem>, String> {
    let dir = fx_library_dir(app)?;
    let entries = std::fs::read_dir(&dir)
        .map_err(|e| format!("Failed to read FX library dir: {e}"))?;

    let mut items = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let is_wav = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("wav"))
            .unwrap_or(false);
        if !is_wav {
            continue;
        }

        let Ok((samples, sr)) = load_wav_mono(&path) else {
            continue;
        };
        let duration_secs = samples.len() as f64 / (sr.max(1) as f64);
        let peaks = compute_waveform_peaks(&samples, 64);
        let size_bytes = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("sample.wav")
            .to_string();
        let display_name = path
            .file_stem()
            .and_then(|n| n.to_str())
            .unwrap_or("sample")
            .to_string();

        items.push(FxLibraryItem {
            id: file_name,
            name: display_name,
            file_path: path.to_string_lossy().to_string(),
            sample_rate: sr,
            duration_secs,
            size_bytes,
            peaks,
        });
    }

    items.sort_by(|a, b| b.id.cmp(&a.id));
    Ok(items)
}

/// Imports one or more local `.wav` / `.mp3` files into the FX Library.
pub async fn import_local_samples(
    app: &AppHandle,
    engine: &AudioEngine,
    paths: Vec<String>,
) -> Result<Vec<FxLibraryItem>, String> {
    let lib_dir = fx_library_dir(app)?;
    let mut imported = Vec::new();

    for raw_path in paths {
        let src = Path::new(&raw_path);
        if !src.is_file() {
            continue;
        }
        let stem = src
            .file_stem()
            .and_then(|s| s.to_str())
            .map(sanitize_stem)
            .unwrap_or_else(|| format!("sample-{}", timestamp_ms()));
        let ext = src
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();

        let filename = format!("{}-{}.wav", stem, timestamp_ms());
        let dest = lib_dir.join(&filename);

        if ext == "wav" {
            let (samples, sr) = load_wav_mono(src)?;
            write_wav_mono(&dest, &samples, sr)?;
        } else {
            run_ffmpeg_to_wav(app, src, &dest).await?;
        }

        let (samples, sr) = load_wav_mono(&dest)?;
        if samples.is_empty() {
            let _ = std::fs::remove_file(&dest);
            return Err("Imported audio file contains no samples.".to_string());
        }
        let duration_secs = samples.len() as f64 / (sr.max(1) as f64);
        let peaks = compute_waveform_peaks(&samples, 64);
        let size_bytes = std::fs::metadata(&dest).map(|m| m.len()).unwrap_or(0);
        let dest_str = dest.to_string_lossy().to_string();

        engine.cache_clip_samples(dest_str.clone(), Arc::new(samples), sr);

        imported.push(FxLibraryItem {
            id: filename,
            name: stem,
            file_path: dest_str,
            sample_rate: sr,
            duration_secs,
            size_bytes,
            peaks,
        });
    }

    if imported.is_empty() {
        return Err("No valid audio files were imported.".to_string());
    }

    Ok(imported)
}

/// Downloads a direct audio URL (`.wav` or `.mp3`) and imports it into the FX Library.
pub async fn import_url_sample(
    app: &AppHandle,
    engine: &AudioEngine,
    url: &str,
    custom_name: Option<String>,
) -> Result<FxLibraryItem, String> {
    let trimmed = url.trim();
    if !trimmed.starts_with("http://") && !trimmed.starts_with("https://") {
        return Err("URL must start with http:// or https://".to_string());
    }

    let client = reqwest::Client::builder()
        .user_agent("ProjectHarp/0.1")
        .connect_timeout(HTTP_CONNECT_TIMEOUT)
        .read_timeout(HTTP_READ_TIMEOUT)
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))?;

    let resp = client
        .get(trimmed)
        .send()
        .await
        .map_err(|e| format!("Failed to fetch URL: {e}"))?;

    if !resp.status().is_success() {
        return Err(format!("Server returned HTTP {}", resp.status().as_u16()));
    }

    if let Some(len) = resp.content_length() {
        if len > MAX_URL_DOWNLOAD_BYTES {
            return Err("Audio file exceeds 30 MB limit.".to_string());
        }
    }

    let url_tail = trimmed
        .split('?')
        .next()
        .unwrap_or(trimmed)
        .rsplit('/')
        .next()
        .unwrap_or("sample");

    let ext = sanitize_url_audio_ext(Path::new(url_tail).extension().and_then(|e| e.to_str()));

    let stem = custom_name
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .map(sanitize_stem)
        .unwrap_or_else(|| {
            Path::new(url_tail)
                .file_stem()
                .and_then(|s| s.to_str())
                .map(sanitize_stem)
                .unwrap_or_else(|| format!("web-fx-{}", timestamp_ms()))
        });

    let staging = extractor_dir(app)?;
    let tmp_in = staging.join(format!("dl-{}.{}", timestamp_ms(), ext));
    let _tmp_guard = TempFileGuard(tmp_in.clone());

    let mut file = tokio::fs::File::create(&tmp_in)
        .await
        .map_err(|e| format!("Failed creating temp download file: {e}"))?;

    let mut downloaded: u64 = 0;
    let mut header = Vec::with_capacity(12);
    let mut stream = resp.bytes_stream();
    while let Some(chunk_res) = stream.next().await {
        let chunk = chunk_res.map_err(|e| format!("Failed reading audio download: {e}"))?;
        downloaded = downloaded.saturating_add(chunk.len() as u64);
        if downloaded > MAX_URL_DOWNLOAD_BYTES {
            return Err("Audio file exceeds 30 MB limit.".to_string());
        }
        if header.len() < 12 {
            let need = 12 - header.len();
            header.extend_from_slice(&chunk[..need.min(chunk.len())]);
        }
        file.write_all(&chunk)
            .await
            .map_err(|e| format!("Failed saving downloaded audio: {e}"))?;
    }
    file.flush()
        .await
        .map_err(|e| format!("Failed flushing downloaded audio: {e}"))?;
    drop(file);

    if downloaded == 0 {
        return Err("Downloaded file is empty.".to_string());
    }

    let lib_dir = fx_library_dir(app)?;
    let filename = format!("{}-{}.wav", stem, timestamp_ms());
    let dest = lib_dir.join(&filename);

    let is_riff_wav = header.len() >= 12 && &header[0..4] == b"RIFF" && &header[8..12] == b"WAVE";
    let convert_res = if is_riff_wav {
        match load_wav_mono(&tmp_in) {
            Ok((samples, sr)) => write_wav_mono(&dest, &samples, sr),
            Err(_) => run_ffmpeg_to_wav(app, &tmp_in, &dest).await,
        }
    } else {
        run_ffmpeg_to_wav(app, &tmp_in, &dest).await
    };

    convert_res?;

    let (samples, sr) = load_wav_mono(&dest)?;
    if samples.is_empty() {
        let _ = std::fs::remove_file(&dest);
        return Err("Downloaded audio contains no samples.".to_string());
    }
    let duration_secs = samples.len() as f64 / (sr.max(1) as f64);
    let peaks = compute_waveform_peaks(&samples, 64);
    let size_bytes = std::fs::metadata(&dest).map(|m| m.len()).unwrap_or(0);
    let dest_str = dest.to_string_lossy().to_string();

    engine.cache_clip_samples(dest_str.clone(), Arc::new(samples), sr);

    Ok(FxLibraryItem {
        id: filename,
        name: stem,
        file_path: dest_str,
        sample_rate: sr,
        duration_secs,
        size_bytes,
        peaks,
    })
}

/// Deletes a sample from the FX Library directory (scoped strictly inside `fx-library/`).
pub fn delete_fx_library_item(app: &AppHandle, file_path: &str) -> Result<(), String> {
    let lib_dir = fx_library_dir(app)?;
    let target = Path::new(file_path);
    let canon_dir = std::fs::canonicalize(&lib_dir).unwrap_or(lib_dir);
    let canon_target = std::fs::canonicalize(target)
        .map_err(|e| format!("Sample file not found: {e}"))?;

    if !canon_target.starts_with(&canon_dir) {
        return Err("Refused to delete file outside FX library directory.".to_string());
    }

    std::fs::remove_file(&canon_target)
        .map_err(|e| format!("Failed to delete sample: {e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slice_wav_segment_trims_exact_duration() {
        let dir = std::env::temp_dir().join("project_harp_test_slice");
        let _ = std::fs::create_dir_all(&dir);
        let src = dir.join("source.wav");
        let dst = dir.join("trimmed.wav");

        let sr = 48_000u32;
        let samples: Vec<f32> = (0..sr)
            .map(|i| (2.0 * std::f32::consts::PI * 330.0 * (i as f32) / (sr as f32)).sin() * 0.6)
            .collect();
        write_wav_mono(&src, &samples, sr).unwrap();

        let (sliced, out_sr, dur) = slice_wav_segment(&src, &dst, 0.25, 0.75).unwrap();
        assert_eq!(out_sr, sr);
        assert!((dur - 0.5).abs() < 0.002, "expected 0.5s trim, got {dur}");
        assert_eq!(sliced.len(), 24_000);

        let (reloaded, _) = load_wav_mono(&dst).unwrap();
        assert_eq!(reloaded.len(), 24_000);

        let _ = std::fs::remove_file(&src);
        let _ = std::fs::remove_file(&dst);
    }
}
