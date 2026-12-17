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
const HTTP_READ_TIMEOUT: Duration = Duration::from_secs(30);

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
    pub download_url: &'static str,
    pub homepage_url: &'static str,
}

pub const SOUND_PACK_CATALOG: &[SoundPackDef] = &[SoundPackDef {
    id: "generaluser-gs",
    name: "GeneralUser GS",
    author: "S. Christian Collins",
    version: "v2.0 (GM/GS)",
    description: "261 General MIDI instruments & 13 drum kits — pianos, acoustic & electric guitars, basses, synths, strings, and studio drums.",
    filename: "GeneralUser-GS.sf2",
    approx_bytes: 32_800_000,
    download_url: "https://github.com/mrbumpy409/GeneralUser-GS/raw/main/GeneralUser-GS.sf2",
    homepage_url: "https://github.com/mrbumpy409/GeneralUser-GS",
}];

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
    SOUND_PACK_CATALOG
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
            }
        })
        .collect()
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

    emit_progress(
        app,
        def.id,
        "connecting",
        0,
        Some(def.approx_bytes),
        0.0,
        Some(format!("Connecting to {} ...", def.download_url)),
    );

    let client = reqwest::Client::builder()
        .user_agent("ProjectHarp/0.1")
        .connect_timeout(HTTP_CONNECT_TIMEOUT)
        .read_timeout(HTTP_READ_TIMEOUT)
        .build()
        .map_err(|e| format!("Failed to initialize HTTP client: {e}"))?;

    let response = client
        .get(def.download_url)
        .send()
        .await
        .map_err(|e| format!("Network request failed: {e}"))?;

    if !response.status().is_success() {
        return Err(format!("Download failed with HTTP {}", response.status()));
    }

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
    let mut downloaded: u64 = 0;
    let mut header_buf: Vec<u8> = Vec::with_capacity(12);
    let mut last_emit = Instant::now();
    let mut next_milestone: u32 = 25;

    while let Some(chunk_res) = stream.next().await {
        if manager.cancel_requested.load(Ordering::Acquire) {
            drop(file);
            emit_progress(
                app,
                def.id,
                "cancelled",
                downloaded,
                total_bytes,
                0.0,
                Some("Installation cancelled by user.".to_string()),
            );
            return Err("Installation cancelled".to_string());
        }

        let chunk = chunk_res.map_err(|e| format!("Download stream interrupted: {e}"))?;

        if header_buf.len() < 12 {
            let needed = 12 - header_buf.len();
            let take = needed.min(chunk.len());
            header_buf.extend_from_slice(&chunk[..take]);
        }

        file.write_all(&chunk)
            .await
            .map_err(|e| format!("Failed writing SoundFont chunk: {e}"))?;
        downloaded += chunk.len() as u64;

        let denom = total_bytes.unwrap_or(def.approx_bytes).max(1);
        let pct = ((downloaded as f64 / denom as f64) * 100.0).min(99.0) as f32;

        let mut milestone_log = None;
        if pct as u32 >= next_milestone && next_milestone <= 75 {
            milestone_log = Some(format!(
                "Downloaded {} / {} ({:.0}%)",
                format_mb(downloaded),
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
                downloaded,
                total_bytes,
                pct,
                milestone_log,
            );
            last_emit = Instant::now();
        }
    }

    file.flush()
        .await
        .map_err(|e| format!("Failed to flush SoundFont file: {e}"))?;
    drop(file);

    emit_progress(
        app,
        def.id,
        "verifying",
        downloaded,
        Some(downloaded),
        99.0,
        Some(format!(
            "Download complete ({}). Verifying RIFF/sfbk SoundFont header...",
            format_mb(downloaded)
        )),
    );

    validate_sf2_header(&header_buf)?;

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

    let status = engine.load_soundfont_path(&final_path)?;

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
        assert!(pack.download_url.starts_with("https://"));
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
        assert_eq!(items_before.len(), 1);
        assert!(!items_before[0].installed);
        assert!(!items_before[0].active);

        let sf_path = tmp.join("GeneralUser-GS.sf2");
        std::fs::write(&sf_path, vec![0u8; 2048]).unwrap();

        let active = SoundFontStatus::loaded(
            "GeneralUser-GS.sf2".to_string(),
            sf_path.display().to_string(),
            274,
            13,
        );
        let items_after = list_packs_in_dir(&tmp, &active);
        assert!(items_after[0].installed);
        assert!(items_after[0].active);
        assert_eq!(items_after[0].installed_bytes, Some(2048));

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
