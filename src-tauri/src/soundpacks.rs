//! In-app SoundFont plugin/pack catalog and streaming downloader.
//! Downloads SoundFonts into Tauri's writable AppData directory (`soundfonts/`)
//! with live progress events, RIFF/sfbk validation, cancellation, and zero-restart hot-swap.

use crate::audio::{soundfont::SoundFontStatus, AudioEngine};
use futures_util::StreamExt;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};
use tokio::io::AsyncWriteExt;

pub const PROGRESS_EVENT_NAME: &str = "soundpack-progress";
const HTTP_CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const HTTP_READ_TIMEOUT: Duration = Duration::from_secs(60);

struct PartFileGuard {
    path: PathBuf,
    armed: bool,
}

impl PartFileGuard {
    fn new(path: PathBuf) -> Self {
        Self { path, armed: true }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for PartFileGuard {
    fn drop(&mut self) {
        if self.armed {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

#[derive(Debug, Clone)]
pub struct SoundPackDef {
    pub id: &'static str,
    pub name: &'static str,
    pub author: &'static str,
    pub version: &'static str,
    pub description: &'static str,
    pub filename: &'static str,
    pub approx_bytes: u64,
    pub download_urls: &'static [&'static str],
    pub homepage_url: &'static str,
    pub recommended: bool,
}

pub const SOUND_PACK_CATALOG: &[SoundPackDef] = &[
    SoundPackDef {
        id: "musescore-general",
        name: "MuseScore General",
        author: "S. Christian Collins / MuseScore",
        version: "v0.2 (MIT)",
        description: "Studio-grade orchestral strings, concert piano, lush brass, expressive winds, guitars, and acoustic/trap drum kits.",
        filename: "MuseScore_General.sf2",
        approx_bytes: 215_614_036,
        download_urls: &[
            "https://ftp.osuosl.org/pub/musescore/soundfont/MuseScore_General/MuseScore_General.sf2",
        ],
        homepage_url: "https://musescore.org/en/handbook/3/soundfonts-and-sfz-files",
        recommended: true,
    },
    SoundPackDef {
        id: "fluidr3-gm",
        name: "FluidR3 GM",
        author: "Frank Wen",
        version: "v3.0 (MIT)",
        description: "Warm classic 148 MB General MIDI bank — rich grand piano, silky strings, vintage synths, and studio band kits.",
        filename: "FluidR3_GM.sf2",
        approx_bytes: 148_358_590,
        download_urls: &[
            "https://raw.githubusercontent.com/urish/cinto/master/media/FluidR3%20GM.sf2",
        ],
        homepage_url: "https://member.keymusician.com/Member/FluidR3_GM/index.html",
        recommended: false,
    },
    SoundPackDef {
        id: "generaluser-gs",
        name: "GeneralUser GS",
        author: "S. Christian Collins",
        version: "v2.0 (GM/GS)",
        description: "Lightweight 32 MB starter pack — 261 General MIDI instruments & 13 drum kits with fast download and low RAM footprint.",
        filename: "GeneralUser-GS.sf2",
        approx_bytes: 32_800_000,
        download_urls: &[
            "https://github.com/mrbumpy409/GeneralUser-GS/raw/main/GeneralUser-GS.sf2",
        ],
        homepage_url: "https://github.com/mrbumpy409/GeneralUser-GS",
        recommended: false,
    },
];

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SoundPackItem {
    pub id: String,
    pub name: String,
    pub author: String,
    pub version: String,
    pub description: String,
    pub filename: String,
    pub approx_bytes: u64,
    pub homepage_url: String,
    pub installed: bool,
    pub active: bool,
    pub installed_bytes: Option<u64>,
    pub installed_path: Option<String>,
    pub recommended: bool,
    pub custom: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SoundPackProgressEvent {
    pub pack_id: String,
    pub stage: String,
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub percent: f32,
    pub log_line: Option<String>,
}

pub struct SoundPackManager {
    installing: Arc<AtomicBool>,
    cancel_requested: Arc<AtomicBool>,
}

impl SoundPackManager {
    pub fn new() -> Self {
        Self {
            installing: Arc::new(AtomicBool::new(false)),
            cancel_requested: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn request_cancel(&self) {
        self.cancel_requested.store(true, Ordering::Release);
    }

    pub fn is_installing(&self) -> bool {
        self.installing.load(Ordering::Acquire)
    }
}

impl Default for SoundPackManager {
    fn default() -> Self {
        Self::new()
    }
}

pub fn find_pack(pack_id: &str) -> Option<&'static SoundPackDef> {
    SOUND_PACK_CATALOG.iter().find(|p| p.id == pack_id)
}

/// Resolves either a catalog pack ID or a user-imported `"custom:<filename>"` ID to `(display_name, filename)`.
/// Rejects path traversal or non-`.sf2` filenames.
pub fn resolve_pack_filename(pack_id: &str) -> Result<(String, String), String> {
    if let Some(def) = find_pack(pack_id) {
        return Ok((def.name.to_string(), def.filename.to_string()));
    }
    if let Some(filename) = pack_id.strip_prefix("custom:") {
        let mut components = Path::new(filename).components();
        let single_normal = matches!(
            (components.next(), components.next()),
            (Some(std::path::Component::Normal(_)), None)
        );
        if filename.is_empty()
            || !single_normal
            || filename.contains('/')
            || filename.contains('\\')
            || filename.contains(':')
            || filename.contains("..")
            || !filename.to_ascii_lowercase().ends_with(".sf2")
        {
            return Err(format!("Invalid custom SoundFont pack ID: {pack_id}"));
        }
        let stem = filename
            .strip_suffix(".sf2")
            .or_else(|| filename.strip_suffix(".SF2"))
            .unwrap_or(filename);
        return Ok((stem.to_string(), filename.to_string()));
    }
    Err(format!("Unknown sound pack: {pack_id}"))
}

/// Fully parses a `.sf2` file with `rustysynth::SoundFont::new` so truncated or corrupt-body
/// files (even with a valid 12-byte `RIFF/sfbk` header) are rejected before copying into AppData.
pub fn validate_sf2_file_full(path: &Path) -> Result<(), String> {
    let mut f = std::fs::File::open(path)
        .map_err(|e| format!("Failed to open {}: {e}", path.display()))?;
    rustysynth::SoundFont::new(&mut f)
        .map(|_| ())
        .map_err(|e| format!("Corrupt or unsupported SoundFont file: {e}"))
}

/// Validates and atomically copies a user-supplied local `.sf2` file into `dest_dir`.
/// Returns `(saved_filename, saved_path, size_bytes)`. Leaves zero partial files on failure.
pub fn import_local_sf2(src_path: &Path, dest_dir: &Path) -> Result<(String, PathBuf, u64), String> {
    if !src_path.is_file() {
        return Err(format!("SoundFont file not found: {}", src_path.display()));
    }
    let ext_ok = src_path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("sf2"))
        .unwrap_or(false);
    if !ext_ok {
        return Err("Only .sf2 SoundFont files can be imported.".to_string());
    }

    // Validate RIFF/sfbk header BEFORE touching `dest_dir`
    let mut header = [0u8; 12];
    {
        use std::io::Read;
        let mut f = std::fs::File::open(src_path)
            .map_err(|e| format!("Failed to open {}: {e}", src_path.display()))?;
        f.read_exact(&mut header)
            .map_err(|_| "File is too small to be a valid .sf2 SoundFont".to_string())?;
    }
    validate_sf2_header(&header)?;

    let raw_name = src_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("CustomSoundFont.sf2");
    let sanitized_stem: String = Path::new(raw_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("CustomSoundFont")
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let clean_stem = sanitized_stem.trim_matches(|c| c == '.' || c == '_');
    let filename = if clean_stem.is_empty() {
        "CustomSoundFont.sf2".to_string()
    } else {
        format!("{clean_stem}.sf2")
    };

    std::fs::create_dir_all(dest_dir)
        .map_err(|e| format!("Failed to create soundfonts directory: {e}"))?;

    let part_path = dest_dir.join(format!("{filename}.part"));
    let final_path = dest_dir.join(&filename);
    let mut part_guard = PartFileGuard::new(part_path.clone());

    let size_bytes = std::fs::copy(src_path, &part_path)
        .map_err(|e| format!("Failed to copy SoundFont file: {e}"))?;
    if final_path.exists() {
        let _ = std::fs::remove_file(&final_path);
    }
    std::fs::rename(&part_path, &final_path)
        .map_err(|e| format!("Failed to finalize imported SoundFont: {e}"))?;
    part_guard.disarm();

    Ok((filename, final_path, size_bytes))
}

pub fn soundfonts_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let base = app
        .path()
        .app_data_dir()
        .map_err(|e| format!("Could not resolve AppData directory: {e}"))?;
    Ok(base.join("soundfonts"))
}

pub fn active_marker_path(dir: &Path) -> PathBuf {
    dir.join("active.txt")
}

pub fn read_active_filename(dir: &Path) -> Option<String> {
    std::fs::read_to_string(active_marker_path(dir))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

pub fn write_active_filename(dir: &Path, filename: &str) {
    let _ = std::fs::create_dir_all(dir);
    let _ = std::fs::write(active_marker_path(dir), filename);
}

pub fn clear_active_filename(dir: &Path) {
    let _ = std::fs::remove_file(active_marker_path(dir));
}

/// Validates that the first 12 bytes match a SoundFont 2 RIFF/sfbk container header.
pub fn validate_sf2_header(bytes: &[u8]) -> Result<(), String> {
    if bytes.len() < 12 {
        return Err("File is too small to be a valid .sf2 SoundFont".to_string());
    }
    if &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"sfbk" {
        return Err(
            "Downloaded file does not have a valid RIFF/sfbk SoundFont header".to_string(),
        );
    }
    Ok(())
}

pub fn list_packs_in_dir(dir: &Path, active_status: &SoundFontStatus) -> Vec<SoundPackItem> {
    let active_name = active_status.name.as_deref();
    let mut items: Vec<SoundPackItem> = SOUND_PACK_CATALOG
        .iter()
        .map(|def| {
            let full_path = dir.join(def.filename);
            let meta = std::fs::metadata(&full_path).ok();
            let installed = meta.as_ref().map(|m| m.is_file() && m.len() > 1024).unwrap_or(false);
            let active = installed
                && active_status.loaded
                && active_name
                    .map(|n| n.eq_ignore_ascii_case(def.filename))
                    .unwrap_or(false);
            SoundPackItem {
                id: def.id.to_string(),
                name: def.name.to_string(),
                author: def.author.to_string(),
                version: def.version.to_string(),
                description: def.description.to_string(),
                filename: def.filename.to_string(),
                approx_bytes: def.approx_bytes,
                homepage_url: def.homepage_url.to_string(),
                installed,
                active,
                installed_bytes: if installed { meta.map(|m| m.len()) } else { None },
                installed_path: if installed {
                    Some(full_path.display().to_string())
                } else {
                    None
                },
                recommended: def.recommended,
                custom: false,
            }
        })
        .collect();

    // Discover any user-imported local `.sf2` files sitting in `dir`
    if let Ok(entries) = std::fs::read_dir(dir) {
        let mut custom_files: Vec<(String, PathBuf, u64)> = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let is_sf2 = path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.eq_ignore_ascii_case("sf2"))
                .unwrap_or(false);
            if !is_sf2 {
                continue;
            }
            let Some(filename) = path.file_name().and_then(|n| n.to_str()).map(str::to_string) else {
                continue;
            };
            if SOUND_PACK_CATALOG
                .iter()
                .any(|c| c.filename.eq_ignore_ascii_case(&filename))
            {
                continue;
            }
            let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
            if size > 1024 {
                custom_files.push((filename, path, size));
            }
        }
        custom_files.sort_by_key(|a| a.0.to_ascii_lowercase());

        for (filename, full_path, size) in custom_files {
            let display_name = Path::new(&filename)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or(&filename)
                .replace('_', " ");
            let active = active_status.loaded
                && active_name
                    .map(|n| n.eq_ignore_ascii_case(&filename))
                    .unwrap_or(false);
            items.push(SoundPackItem {
                id: format!("custom:{filename}"),
                name: display_name,
                author: "Local Import".to_string(),
                version: "Custom SF2".to_string(),
                description: "User-imported local SoundFont (.sf2) stored in AppData.".to_string(),
                filename: filename.clone(),
                approx_bytes: size,
                homepage_url: String::new(),
                installed: true,
                active,
                installed_bytes: Some(size),
                installed_path: Some(full_path.display().to_string()),
                recommended: false,
                custom: true,
            });
        }
    }

    items
}

fn emit_progress(
    app: &AppHandle,
    pack_id: &str,
    stage: &str,
    downloaded_bytes: u64,
    total_bytes: Option<u64>,
    percent: f32,
    log_line: Option<String>,
) {
    let _ = app.emit(
        PROGRESS_EVENT_NAME,
        SoundPackProgressEvent {
            pack_id: pack_id.to_string(),
            stage: stage.to_string(),
            downloaded_bytes,
            total_bytes,
            percent: percent.clamp(0.0, 100.0),
            log_line,
        },
    );
}

fn format_mb(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
}

/// Streams a SoundFont pack from its official URL into AppData, validates it, and hot-swaps it live.
pub async fn install_pack(
    app: AppHandle,
    pack_id: String,
    manager: &SoundPackManager,
    engine: &AudioEngine,
) -> Result<SoundFontStatus, String> {
    let def = find_pack(&pack_id).ok_or_else(|| format!("Unknown sound pack: {pack_id}"))?;

    if manager
        .installing
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return Err("Another sound pack installation is already in progress.".to_string());
    }
    manager.cancel_requested.store(false, Ordering::Release);

    // Ensure `installing` resets cleanly on any exit path.
    struct InstallGuard(Arc<AtomicBool>);
    impl Drop for InstallGuard {
        fn drop(&mut self) {
            self.0.store(false, Ordering::Release);
        }
    }
    let _guard = InstallGuard(Arc::clone(&manager.installing));

    let res = install_pack_inner(&app, def, manager, engine).await;
    if let Err(ref err) = res {
        if err != "Installation cancelled" {
            emit_progress(&app, def.id, "error", 0, None, 0.0, Some(err.clone()));
        }
    }
    res
}

async fn install_pack_inner(
    app: &AppHandle,
    def: &'static SoundPackDef,
    manager: &SoundPackManager,
    engine: &AudioEngine,
) -> Result<SoundFontStatus, String> {
    let dir = soundfonts_dir(app)?;
    tokio::fs::create_dir_all(&dir)
        .await
        .map_err(|e| format!("Failed to create soundfonts folder: {e}"))?;

    let part_path = dir.join(format!("{}.part", def.filename));
    let final_path = dir.join(def.filename);
    let mut part_guard = PartFileGuard::new(part_path.clone());

    let client = reqwest::Client::builder()
        .user_agent("ProjectHarp/1.1")
        .connect_timeout(HTTP_CONNECT_TIMEOUT)
        .read_timeout(HTTP_READ_TIMEOUT)
        .build()
        .map_err(|e| format!("Failed to initialize HTTP client: {e}"))?;

    let mut downloaded: u64 = 0;
    let mut last_mirror_err = String::from("No download mirrors configured.");
    let mut download_succeeded = false;

    for (mirror_idx, &url) in def.download_urls.iter().enumerate() {
        if manager.cancel_requested.load(Ordering::Acquire) {
            emit_progress(
                app,
                def.id,
                "cancelled",
                0,
                Some(def.approx_bytes),
                0.0,
                Some("Installation cancelled by user.".to_string()),
            );
            return Err("Installation cancelled".to_string());
        }

        let mirror_label = if mirror_idx == 0 {
            format!("Connecting to {url} ...")
        } else {
            format!("Primary mirror unavailable; trying mirror #{} ({url}) ...", mirror_idx + 1)
        };
        emit_progress(
            app,
            def.id,
            "connecting",
            0,
            Some(def.approx_bytes),
            0.0,
            Some(mirror_label),
        );

        let response = match client.get(url).send().await {
            Ok(resp) if resp.status().is_success() => resp,
            Ok(resp) => {
                last_mirror_err = format!("Mirror returned HTTP {} ({url})", resp.status());
                continue;
            }
            Err(e) => {
                last_mirror_err = format!("Network request failed ({url}): {e}");
                continue;
            }
        };

        let total_bytes = response.content_length().or(Some(def.approx_bytes));
        emit_progress(
            app,
            def.id,
            "downloading",
            0,
            total_bytes,
            0.0,
            Some(format!(
                "Connected ({}). Downloading to {} ...",
                format_mb(total_bytes.unwrap_or(def.approx_bytes)),
                dir.display()
            )),
        );

        let mut file = tokio::fs::File::create(&part_path)
            .await
            .map_err(|e| format!("Failed to create temp file: {e}"))?;

        let mut stream = response.bytes_stream();
        let mut mirror_downloaded: u64 = 0;
        let mut header_buf: Vec<u8> = Vec::with_capacity(12);
        let mut last_emit = Instant::now();
        let mut next_milestone: u32 = 25;
        let mut stream_err: Option<String> = None;

        while let Some(chunk_res) = stream.next().await {
            if manager.cancel_requested.load(Ordering::Acquire) {
                drop(file);
                emit_progress(
                    app,
                    def.id,
                    "cancelled",
                    mirror_downloaded,
                    total_bytes,
                    0.0,
                    Some("Installation cancelled by user.".to_string()),
                );
                return Err("Installation cancelled".to_string());
            }

            let chunk = match chunk_res {
                Ok(c) => c,
                Err(e) => {
                    stream_err = Some(format!("Download stream interrupted: {e}"));
                    break;
                }
            };

            if header_buf.len() < 12 {
                let needed = 12 - header_buf.len();
                let take = needed.min(chunk.len());
                header_buf.extend_from_slice(&chunk[..take]);
            }

            file.write_all(&chunk)
                .await
                .map_err(|e| format!("Failed writing SoundFont chunk: {e}"))?;
            mirror_downloaded += chunk.len() as u64;

            let denom = total_bytes.unwrap_or(def.approx_bytes).max(1);
            let pct = ((mirror_downloaded as f64 / denom as f64) * 100.0).min(99.0) as f32;

            let mut milestone_log = None;
            if pct as u32 >= next_milestone && next_milestone <= 75 {
                milestone_log = Some(format!(
                    "Downloaded {} / {} ({:.0}%)",
                    format_mb(mirror_downloaded),
                    format_mb(denom),
                    pct
                ));
                next_milestone += 25;
            }

            if milestone_log.is_some() || last_emit.elapsed().as_millis() >= 90 {
                emit_progress(
                    app,
                    def.id,
                    "downloading",
                    mirror_downloaded,
                    total_bytes,
                    pct,
                    milestone_log,
                );
                last_emit = Instant::now();
            }
        }

        if let Some(err) = stream_err {
            drop(file);
            let _ = tokio::fs::remove_file(&part_path).await;
            last_mirror_err = err;
            continue;
        }

        file.flush()
            .await
            .map_err(|e| format!("Failed to flush SoundFont file: {e}"))?;
        drop(file);

        emit_progress(
            app,
            def.id,
            "verifying",
            mirror_downloaded,
            Some(mirror_downloaded),
            99.0,
            Some(format!(
                "Download complete ({}). Verifying RIFF/sfbk SoundFont header...",
                format_mb(mirror_downloaded)
            )),
        );

        if let Err(header_err) = validate_sf2_header(&header_buf) {
            let _ = tokio::fs::remove_file(&part_path).await;
            last_mirror_err = header_err;
            continue;
        }

        downloaded = mirror_downloaded;
        download_succeeded = true;
        break;
    }

    if !download_succeeded {
        return Err(last_mirror_err);
    }

    if final_path.exists() {
        let _ = tokio::fs::remove_file(&final_path).await;
    }
    tokio::fs::rename(&part_path, &final_path)
        .await
        .map_err(|e| format!("Failed to finalize SoundFont file: {e}"))?;
    part_guard.disarm();

    emit_progress(
        app,
        def.id,
        "loading",
        downloaded,
        Some(downloaded),
        99.5,
        Some("Parsing SoundFont presets and hot-swapping into rustysynth...".to_string()),
    );

    let status = match engine.load_soundfont_path(&final_path) {
        Ok(st) => st,
        Err(err) => {
            let _ = tokio::fs::remove_file(&final_path).await;
            return Err(err);
        }
    };

    write_active_filename(&dir, def.filename);

    emit_progress(
        app,
        def.id,
        "done",
        downloaded,
        Some(downloaded),
        100.0,
        Some(format!(
            "Installed & activated {} — all 250+ General MIDI instruments are live!",
            def.name
        )),
    );

    Ok(status)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_contains_generaluser_gs() {
        let pack = find_pack("generaluser-gs").expect("GeneralUser GS should be in catalog");
        assert_eq!(pack.filename, "GeneralUser-GS.sf2");
        assert!(pack.download_urls.iter().all(|u| u.starts_with("https://")));
        assert!(find_pack("unknown-pack").is_none());
    }

    #[test]
    fn sf2_header_validator_accepts_riff_sfbk_and_rejects_html() {
        let valid = b"RIFF\x10\x20\x30\x40sfbkLIST";
        assert!(validate_sf2_header(valid).is_ok());

        let html = b"<!DOCTYPE html><html>not found</html>";
        assert!(validate_sf2_header(html).is_err());

        assert!(validate_sf2_header(b"short").is_err());
    }

    #[test]
    fn list_packs_detects_installed_and_active_state() {
        let tmp = std::env::temp_dir().join("project_harp_sf_test");
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();

        let items_before = list_packs_in_dir(&tmp, &SoundFontStatus::fallback());
        assert_eq!(items_before.len(), SOUND_PACK_CATALOG.len());
        let gu_before = items_before
            .iter()
            .find(|p| p.id == "generaluser-gs")
            .unwrap();
        assert!(!gu_before.installed);
        assert!(!gu_before.active);

        let sf_path = tmp.join("GeneralUser-GS.sf2");
        std::fs::write(&sf_path, vec![0u8; 2048]).unwrap();

        let active = SoundFontStatus::loaded(
            "GeneralUser-GS.sf2".to_string(),
            sf_path.display().to_string(),
            274,
            13,
        );
        let items_after = list_packs_in_dir(&tmp, &active);
        let gu_after = items_after
            .iter()
            .find(|p| p.id == "generaluser-gs")
            .unwrap();
        assert!(gu_after.installed);
        assert!(gu_after.active);
        assert_eq!(gu_after.installed_bytes, Some(2048));

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn catalog_lists_musescore_recommended_first_and_has_mirrors() {
        assert_eq!(SOUND_PACK_CATALOG[0].id, "musescore-general");
        assert!(SOUND_PACK_CATALOG[0].recommended);
        assert!(SOUND_PACK_CATALOG.iter().any(|p| p.id == "fluidr3-gm"));
        assert!(SOUND_PACK_CATALOG.iter().all(|p| !p.download_urls.is_empty()));
    }

    #[test]
    fn import_local_sf2_rejects_corrupt_files_and_accepts_valid_riff_sfbk() {
        let dir = std::env::temp_dir().join(format!("harp_sf2_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let dest = dir.join("soundfonts");
        std::fs::create_dir_all(&dest).unwrap();

        let bad = dir.join("fake.sf2");
        std::fs::write(&bad, b"NOT_A_SOUNDFONT_1234").unwrap();
        assert!(import_local_sf2(&bad, &dest).is_err());
        assert!(
            std::fs::read_dir(&dest).unwrap().next().is_none(),
            "must leave no partial files"
        );

        let good = dir.join("MyCustom.sf2");
        let mut header = vec![0u8; 2048];
        header[0..4].copy_from_slice(b"RIFF");
        header[8..12].copy_from_slice(b"sfbk");
        std::fs::write(&good, &header).unwrap();
        let (filename, saved, size) = import_local_sf2(&good, &dest).unwrap();
        assert_eq!(filename, "MyCustom.sf2");
        assert!(saved.is_file());
        assert_eq!(size, 2048);

        let items = list_packs_in_dir(&dest, &SoundFontStatus::fallback());
        assert!(items
            .iter()
            .any(|i| i.filename == "MyCustom.sf2" && i.custom && i.installed));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn resolve_pack_filename_rejects_windows_drive_prefix_traversal() {
        assert!(resolve_pack_filename("custom:C:evil.sf2").is_err());
        assert!(resolve_pack_filename("custom:../evil.sf2").is_err());
        assert!(resolve_pack_filename("custom:sub/evil.sf2").is_err());
        assert!(resolve_pack_filename("custom:ValidPack.sf2").is_ok());
    }

    #[test]
    fn validate_sf2_file_full_rejects_corrupt_body_with_valid_riff_sfbk_header() {
        let dir = std::env::temp_dir().join(format!("harp_sf2_corrupt_body_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let corrupt = dir.join("CorruptBody.sf2");
        let mut bytes = vec![0u8; 2048];
        bytes[0..4].copy_from_slice(b"RIFF");
        bytes[8..12].copy_from_slice(b"sfbk");
        std::fs::write(&corrupt, &bytes).unwrap();

        assert!(validate_sf2_file_full(&corrupt).is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
