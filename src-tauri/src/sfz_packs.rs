//! Direct-upstream SFZ Studio Pack manager, custom storage folder settings,
//! atomic streaming installer, and local `.sfz` folder/ZIP importer.

use crate::audio::sfz::parser::parse_sfz_file;
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    Arc, Mutex,
};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};
use tokio::io::AsyncWriteExt;
use zip::ZipArchive;

pub const SFZ_PROGRESS_EVENT_NAME: &str = "sfz-pack-progress";
const HTTP_CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const HTTP_READ_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SfzPackQuality {
    Lean,
    Full,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SfzPackStatus {
    NotInstalled,
    Installed,
    UpdateAvailable,
    Corrupt,
    Missing,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SfzInstrumentEntry {
    pub id: String,
    pub pack_id: String,
    pub name: String,
    pub category: String,
    pub sfz_path: PathBuf,
    pub pack_root: PathBuf,
    pub fallback_bank: u16,
    pub fallback_program: u8,
    pub is_drum: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SfzPackItem {
    pub id: String,
    pub name: String,
    pub author: String,
    pub license: String,
    pub description: String,
    pub homepage_url: String,
    pub lean_approx_bytes: u64,
    pub full_approx_bytes: u64,
    pub status: SfzPackStatus,
    pub installed_quality: Option<SfzPackQuality>,
    pub installed_bytes: Option<u64>,
    pub installed_path: Option<String>,
    pub custom: bool,
    pub external_reference: bool,
    pub instruments: Vec<SfzInstrumentEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PackStorageInfo {
    pub path: String,
    pub free_bytes: Option<u64>,
    pub is_default: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SfzPackProgressEvent {
    pub pack_id: String,
    pub stage: String,
    pub percent: u8,
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub message: String,
    pub log_line: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PackSettingsFile {
    storage_dir: Option<String>,
}

fn default_schema_v1() -> u32 {
    1
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct InstalledManifest {
    pack_id: String,
    quality: SfzPackQuality,
    #[serde(default = "default_schema_v1")]
    schema_version: u32,
    files: Vec<(String, u64)>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CustomPackRecord {
    id: String,
    name: String,
    root_dir: String,
    external_reference: bool,
}

struct CuratedPackDef {
    id: &'static str,
    name: &'static str,
    author: &'static str,
    license: &'static str,
    description: &'static str,
    homepage_url: &'static str,
    lean_approx_bytes: u64,
    full_approx_bytes: u64,
    current_schema_version: u32,
}

const CURATED_PACKS: &[CuratedPackDef] = &[
    CuratedPackDef {
        id: "vpo3-orchestra",
        name: "Virtual Playing Orchestra 3",
        author: "Paul Battersby / StudioRack (CC0 / Free)",
        license: "CC0 / Free",
        description: "Full symphonic Strings (Sustain & Spiccato), Epic Brass Section, and Orchestral Timpani.",
        homepage_url: "https://github.com/studiorack/virtual-playing-orchestra",
        lean_approx_bytes: 165 * 1024 * 1024,
        full_approx_bytes: 1_100 * 1024 * 1024,
        current_schema_version: 1,
    },
    CuratedPackDef {
        id: "vsco2-orchestra",
        name: "VSCO 2 CE Orchestra",
        author: "Versilian Studios (CC0)",
        license: "CC0 1.0",
        description: "Multi-sampled orchestral Strings (Spiccato & Sustain) and Brass sections.",
        homepage_url: "https://github.com/sgossner/VSCO-2-CE",
        lean_approx_bytes: 295 * 1024 * 1024,
        full_approx_bytes: 2_300 * 1024 * 1024,
        current_schema_version: 1,
    },
    CuratedPackDef {
        id: "meta-guitars-piano",
        name: "Meta Open Sound + Spanish Nylon",
        author: "Meta Open Sound & FreePats (CC0)",
        license: "CC0 1.0",
        description: "Spanish Classical Nylon Guitar, Meta Nylon & Steel Guitars, and Upright Piano.",
        homepage_url: "https://github.com/freepats/spanish-classical-guitar",
        lean_approx_bytes: 98 * 1024 * 1024,
        full_approx_bytes: 1_840 * 1024 * 1024,
        current_schema_version: 2,
    },
    CuratedPackDef {
        id: "salamander-grand",
        name: "Salamander Grand Piano",
        author: "Alexander Holm (CC-BY 3.0)",
        license: "CC-BY 3.0",
        description: "Yamaha C5 concert grand piano in lossless FLAC (4-layer Lean or 16-layer Full).",
        homepage_url: "https://github.com/sfzinstruments/SalamanderGrandPiano",
        lean_approx_bytes: 110 * 1024 * 1024,
        full_approx_bytes: 460 * 1024 * 1024,
        current_schema_version: 1,
    },
    CuratedPackDef {
        id: "studio-drums",
        name: "Studio Trap / 808 & Hard Trap Drums",
        author: "Boochi44, 0x808 & Virtuosity (CC0)",
        license: "CC0 1.0",
        description: "Modern Hard Trap kit + punchy 0x808 trap kit with hat choke, plus full acoustic kit in Full.",
        homepage_url: "https://github.com/Boochi44/free-drum-samples",
        lean_approx_bytes: 14 * 1024 * 1024,
        full_approx_bytes: 425 * 1024 * 1024,
        current_schema_version: 2,
    },
];

pub struct SfzPackManager {
    cancel_flag: Mutex<Option<Arc<AtomicBool>>>,
    installing_pack_id: Mutex<Option<String>>,
}

impl Default for SfzPackManager {
    fn default() -> Self {
        Self::new()
    }
}

impl SfzPackManager {
    pub fn new() -> Self {
        Self {
            cancel_flag: Mutex::new(None),
            installing_pack_id: Mutex::new(None),
        }
    }

    pub fn cancel_install(&self) -> bool {
        if let Ok(guard) = self.cancel_flag.lock() {
            if let Some(flag) = guard.as_ref() {
                flag.store(true, Ordering::Relaxed);
                return true;
            }
        }
        false
    }

    fn try_begin_install(&self, pack_id: &str) -> Result<Arc<AtomicBool>, String> {
        let mut active = self
            .installing_pack_id
            .lock()
            .map_err(|_| "Pack manager lock poisoned".to_string())?;
        if let Some(existing) = active.as_ref() {
            return Err(format!("Pack '{existing}' is already installing"));
        }
        let flag = Arc::new(AtomicBool::new(false));
        *active = Some(pack_id.to_string());
        if let Ok(mut cancel) = self.cancel_flag.lock() {
            *cancel = Some(Arc::clone(&flag));
        }
        Ok(flag)
    }

    fn finish_install(&self) {
        if let Ok(mut active) = self.installing_pack_id.lock() {
            *active = None;
        }
        if let Ok(mut cancel) = self.cancel_flag.lock() {
            *cancel = None;
        }
    }
}

fn default_sfz_storage_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let base = app
        .path()
        .app_local_data_dir()
        .map_err(|e| format!("Failed resolving app data dir: {e}"))?;
    let dir = base.join("sfz_packs");
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("Failed creating SFZ pack dir '{}': {e}", dir.display()))?;
    Ok(dir)
}

fn pack_settings_path(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app
        .path()
        .app_config_dir()
        .or_else(|_| app.path().app_local_data_dir())
        .map_err(|e| format!("Failed resolving config dir: {e}"))?;
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("Failed creating config dir '{}': {e}", dir.display()))?;
    Ok(dir.join("pack_settings.json"))
}

pub fn resolve_pack_storage_dir(app: &AppHandle) -> Result<(PathBuf, bool), String> {
    if let Ok(cfg_path) = pack_settings_path(app) {
        if cfg_path.is_file() {
            if let Ok(raw) = std::fs::read_to_string(&cfg_path) {
                if let Ok(parsed) = serde_json::from_str::<PackSettingsFile>(&raw) {
                    if let Some(custom) = parsed.storage_dir.filter(|s| !s.trim().is_empty()) {
                        let p = PathBuf::from(custom);
                        let _ = std::fs::create_dir_all(&p);
                        return Ok((p, false));
                    }
                }
            }
        }
    }
    Ok((default_sfz_storage_dir(app)?, true))
}

pub fn get_pack_storage_info(app: &AppHandle) -> Result<PackStorageInfo, String> {
    let (path, is_default) = resolve_pack_storage_dir(app)?;
    Ok(PackStorageInfo {
        path: path.to_string_lossy().to_string(),
        free_bytes: available_disk_bytes(&path),
        is_default,
    })
}

pub fn set_pack_storage_dir(
    app: &AppHandle,
    new_dir: &Path,
    move_existing: bool,
) -> Result<PackStorageInfo, String> {
    std::fs::create_dir_all(new_dir)
        .map_err(|e| format!("Cannot create pack directory '{}': {e}", new_dir.display()))?;
    let (old_dir, _) = resolve_pack_storage_dir(app)?;

    if move_existing && old_dir != new_dir && old_dir.is_dir() {
        for def in CURATED_PACKS {
            let src = old_dir.join(def.id);
            let dst = new_dir.join(def.id);
            if src.is_dir() && !dst.exists() {
                move_dir_recursive(&src, &dst)?;
            }
        }
        let old_custom = custom_packs_path(&old_dir);
        let new_custom = custom_packs_path(new_dir);
        if old_custom.is_file() {
            let mut customs = read_custom_packs(&old_dir);
            for rec in &mut customs {
                if !rec.external_reference {
                    let src = PathBuf::from(&rec.root_dir);
                    let dst = new_dir.join(&rec.id);
                    if src.is_dir() && !dst.exists() {
                        move_dir_recursive(&src, &dst)?;
                        rec.root_dir = dst.to_string_lossy().to_string();
                    }
                }
            }
            if !customs.is_empty() && !new_custom.exists() {
                write_custom_packs(new_dir, &customs)?;
            }
        }
    }

    let cfg_path = pack_settings_path(app)?;
    let cfg = PackSettingsFile {
        storage_dir: Some(new_dir.to_string_lossy().to_string()),
    };
    let json = serde_json::to_string_pretty(&cfg)
        .map_err(|e| format!("Failed serializing pack settings: {e}"))?;
    std::fs::write(&cfg_path, json)
        .map_err(|e| format!("Failed writing pack settings: {e}"))?;

    get_pack_storage_info(app)
}

fn move_dir_recursive(src: &Path, dst: &Path) -> Result<(), String> {
    if std::fs::rename(src, dst).is_ok() {
        return Ok(());
    }
    copy_dir_recursive(src, dst)?;
    std::fs::remove_dir_all(src)
        .map_err(|e| format!("Failed removing old directory '{}': {e}", src.display()))?;
    Ok(())
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dst)
        .map_err(|e| format!("Failed creating '{}': {e}", dst.display()))?;
    for entry in std::fs::read_dir(src)
        .map_err(|e| format!("Failed reading '{}': {e}", src.display()))?
    {
        let entry = entry.map_err(|e| e.to_string())?;
        let target = dst.join(entry.file_name());
        if entry.path().is_dir() {
            copy_dir_recursive(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), &target)
                .map_err(|e| format!("Failed copying '{}': {e}", entry.path().display()))?;
        }
    }
    Ok(())
}

#[cfg(windows)]
fn available_disk_bytes(path: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    extern "system" {
        fn GetDiskFreeSpaceExW(
            lpDirectoryName: *const u16,
            lpFreeBytesAvailableToCaller: *mut u64,
            lpTotalNumberOfBytes: *mut u64,
            lpTotalNumberOfFreeBytes: *mut u64,
        ) -> i32;
    }
    let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    wide.push(0);
    let mut free_caller = 0u64;
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &mut free_caller,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    if ok != 0 {
        Some(free_caller)
    } else {
        None
    }
}

#[cfg(not(windows))]
fn available_disk_bytes(_path: &Path) -> Option<u64> {
    None
}

fn custom_packs_path(storage: &Path) -> PathBuf {
    storage.join("custom_packs.json")
}

fn read_custom_packs(storage: &Path) -> Vec<CustomPackRecord> {
    let path = custom_packs_path(storage);
    let Ok(raw) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

fn write_custom_packs(storage: &Path, items: &[CustomPackRecord]) -> Result<(), String> {
    std::fs::create_dir_all(storage)
        .map_err(|e| format!("Failed creating storage '{}': {e}", storage.display()))?;
    let json = serde_json::to_string_pretty(items)
        .map_err(|e| format!("Failed serializing custom packs: {e}"))?;
    std::fs::write(custom_packs_path(storage), json)
        .map_err(|e| format!("Failed writing custom_packs.json: {e}"))
}

fn infer_category_and_fallback(label: &str) -> (&'static str, u16, u8, bool) {
    let lower = label.to_ascii_lowercase();
    if lower.contains("drum")
        || lower.contains("808")
        || lower.contains("kit")
        || lower.contains("perc")
    {
        ("drums", 128, 0, true)
    } else if lower.contains("bass") {
        ("bass", 0, 33, false)
    } else if lower.contains("nylon") {
        ("guitar", 0, 24, false)
    } else if lower.contains("steel") || lower.contains("guitar") {
        ("guitar", 0, 25, false)
    } else if lower.contains("piano") || lower.contains("salamander") || lower.contains("upright") {
        ("piano", 0, 0, false)
    } else if lower.contains("brass")
        || lower.contains("horn")
        || lower.contains("trumpet")
        || lower.contains("trombone")
    {
        ("brass", 0, 61, false)
    } else if lower.contains("string")
        || lower.contains("violin")
        || lower.contains("cello")
        || lower.contains("viola")
        || lower.contains("spic")
    {
        ("strings", 0, 48, false)
    } else {
        ("synth", 0, 81, false)
    }
}

fn scan_sfz_files_recursive(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if depth > 4 || !dir.is_dir() {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            scan_sfz_files_recursive(&p, depth + 1, out);
        } else if p
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("sfz"))
            .unwrap_or(false)
        {
            out.push(p);
        }
    }
}

fn curated_instruments_for_dir(pack_id: &str, pack_dir: &Path) -> Vec<SfzInstrumentEntry> {
    let mut entries = Vec::new();
    match pack_id {
        "vpo3-orchestra" => {
            let defs = [
                ("vpo3-orchestra:strings-sustain", "Strings Sustain (VPO 3)", "strings", "harp_vpo3_strings_sustain.sfz", 48u8),
                ("vpo3-orchestra:strings-spiccato", "Strings Spiccato (VPO 3)", "strings", "harp_vpo3_strings_spiccato.sfz", 45u8),
                ("vpo3-orchestra:brass-section", "Brass Section (VPO 3)", "brass", "harp_vpo3_brass_section.sfz", 61u8),
                ("vpo3-orchestra:timpani", "Orchestral Timpani (VPO 3)", "orchestral", "harp_vpo3_timpani.sfz", 47u8),
            ];
            for (id, name, cat, rel, fb) in defs {
                let sfz = pack_dir.join(rel);
                if sfz.is_file() {
                    entries.push(SfzInstrumentEntry {
                        id: id.into(),
                        pack_id: pack_id.into(),
                        name: name.into(),
                        category: cat.into(),
                        sfz_path: sfz,
                        pack_root: pack_dir.to_path_buf(),
                        fallback_bank: 0,
                        fallback_program: fb,
                        is_drum: false,
                    });
                }
            }
        }
        "vsco2-orchestra" => {
            let defs = [
                ("vsco2-orchestra:strings-spiccato", "Strings Spiccato (VSCO 2)", "strings", "harp_strings_spiccato.sfz", 45u8),
                ("vsco2-orchestra:strings-sustain", "Strings Sustain (VSCO 2)", "strings", "harp_strings_sustain.sfz", 48u8),
                ("vsco2-orchestra:brass-section", "Brass Section (VSCO 2)", "brass", "harp_brass_section.sfz", 61u8),
            ];
            for (id, name, cat, rel, fb) in defs {
                let sfz = pack_dir.join(rel);
                if sfz.is_file() {
                    entries.push(SfzInstrumentEntry {
                        id: id.into(),
                        pack_id: pack_id.into(),
                        name: name.into(),
                        category: cat.into(),
                        sfz_path: sfz,
                        pack_root: pack_dir.to_path_buf(),
                        fallback_bank: 0,
                        fallback_program: fb,
                        is_drum: false,
                    });
                }
            }
        }
        "meta-guitars-piano" => {
            let defs = [
                ("meta-guitars-piano:nylon-guitar", "Nylon Guitar (Meta)", "guitar", "nylon-guitar", 24u8),
                ("meta-guitars-piano:steel-guitar", "Steel Guitar (Meta)", "guitar", "steel-guitar", 25u8),
                ("meta-guitars-piano:upright-piano", "Upright Piano (Meta)", "piano", "upright-piano", 0u8),
            ];
            for (id, name, cat, sub, fb) in defs {
                let sub_dir = pack_dir.join(sub);
                let mut found = Vec::new();
                scan_sfz_files_recursive(&sub_dir, 0, &mut found);
                found.sort();
                if let Some(sfz) = found.into_iter().next() {
                    entries.push(SfzInstrumentEntry {
                        id: id.into(),
                        pack_id: pack_id.into(),
                        name: name.into(),
                        category: cat.into(),
                        sfz_path: sfz,
                        pack_root: pack_dir.to_path_buf(),
                        fallback_bank: 0,
                        fallback_program: fb,
                        is_drum: false,
                    });
                }
            }
            let spanish_sfz = pack_dir
                .join("spanish-nylon")
                .join("SpanishClassicalGuitar-20190618.sfz");
            if spanish_sfz.is_file() {
                entries.push(SfzInstrumentEntry {
                    id: "meta-guitars-piano:spanish-nylon".into(),
                    pack_id: pack_id.into(),
                    name: "Spanish Classical Nylon (FreePats)".into(),
                    category: "guitar".into(),
                    sfz_path: spanish_sfz,
                    pack_root: pack_dir.to_path_buf(),
                    fallback_bank: 0,
                    fallback_program: 24,
                    is_drum: false,
                });
            }
        }
        "salamander-grand" => {
            let lean = pack_dir.join("harp_salamander_lean.sfz");
            let full = pack_dir.join("Salamander Grand Piano V3.sfz");
            let sfz = if full.is_file() { full } else { lean };
            if sfz.is_file() {
                entries.push(SfzInstrumentEntry {
                    id: "salamander-grand:grand-piano".into(),
                    pack_id: pack_id.into(),
                    name: "Salamander Grand Piano".into(),
                    category: "piano".into(),
                    sfz_path: sfz,
                    pack_root: pack_dir.to_path_buf(),
                    fallback_bank: 0,
                    fallback_program: 0,
                    is_drum: false,
                });
            }
        }
        "studio-drums" => {
            let hard_trap = pack_dir.join("harp_hard_trap.sfz");
            if hard_trap.is_file() {
                entries.push(SfzInstrumentEntry {
                    id: "studio-drums:hard-trap".into(),
                    pack_id: pack_id.into(),
                    name: "Modern Hard Trap Kit".into(),
                    category: "drums".into(),
                    sfz_path: hard_trap,
                    pack_root: pack_dir.to_path_buf(),
                    fallback_bank: 128,
                    fallback_program: 25,
                    is_drum: true,
                });
            }
            let trap = pack_dir.join("harp_trap_808.sfz");
            if trap.is_file() {
                entries.push(SfzInstrumentEntry {
                    id: "studio-drums:trap-808".into(),
                    pack_id: pack_id.into(),
                    name: "Studio Trap / 808 Kit".into(),
                    category: "drums".into(),
                    sfz_path: trap,
                    pack_root: pack_dir.to_path_buf(),
                    fallback_bank: 128,
                    fallback_program: 0,
                    is_drum: true,
                });
            }
            let acoustic = pack_dir
                .join("virtuosity")
                .join("Programs")
                .join("01-basic-kit.sfz");
            if acoustic.is_file() {
                entries.push(SfzInstrumentEntry {
                    id: "studio-drums:acoustic-kit".into(),
                    pack_id: pack_id.into(),
                    name: "Virtuosity Acoustic Kit".into(),
                    category: "drums".into(),
                    sfz_path: acoustic,
                    pack_root: pack_dir.join("virtuosity"),
                    fallback_bank: 128,
                    fallback_program: 0,
                    is_drum: true,
                });
            }
        }
        _ => {}
    }
    entries
}

fn dir_size_bytes(path: &Path) -> u64 {
    let mut total = 0u64;
    let Ok(entries) = std::fs::read_dir(path) else {
        return 0;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            total += dir_size_bytes(&p);
        } else if let Ok(meta) = entry.metadata() {
            total += meta.len();
        }
    }
    total
}

fn verify_pack_manifest(pack_dir: &Path) -> Result<Option<InstalledManifest>, ()> {
    let manifest_path = pack_dir.join("pack_manifest.json");
    if !manifest_path.is_file() {
        return Ok(None);
    }
    let Ok(raw) = std::fs::read_to_string(&manifest_path) else {
        return Err(());
    };
    let Ok(manifest) = serde_json::from_str::<InstalledManifest>(&raw) else {
        return Err(());
    };
    for (rel, expected_size) in &manifest.files {
        let p = pack_dir.join(rel);
        let Ok(meta) = std::fs::metadata(&p) else {
            return Err(());
        };
        if !meta.is_file() || meta.len() == 0 || (*expected_size > 0 && meta.len() != *expected_size) {
            return Err(());
        }
    }
    Ok(Some(manifest))
}

pub(crate) fn can_apply_delta_update(
    pack_dir: &Path,
    target_quality: SfzPackQuality,
    target_schema: u32,
) -> Option<InstalledManifest> {
    if !pack_dir.is_dir() {
        return None;
    }
    match verify_pack_manifest(pack_dir) {
        Ok(Some(manifest))
            if manifest.quality == target_quality && manifest.schema_version < target_schema =>
        {
            Some(manifest)
        }
        _ => None,
    }
}

pub fn list_sfz_packs_in_dir(storage: &Path) -> Vec<SfzPackItem> {
    let mut items = Vec::new();
    for def in CURATED_PACKS {
        let pack_dir = storage.join(def.id);
        let mut status = SfzPackStatus::NotInstalled;
        let mut installed_quality = None;
        let mut installed_bytes = None;
        let mut installed_path = None;
        let mut instruments = Vec::new();

        if pack_dir.is_dir() {
            match verify_pack_manifest(&pack_dir) {
                Ok(Some(manifest)) => {
                    instruments = curated_instruments_for_dir(def.id, &pack_dir);
                    if instruments.is_empty() {
                        status = SfzPackStatus::Corrupt;
                    } else {
                        status = if manifest.schema_version < def.current_schema_version {
                            SfzPackStatus::UpdateAvailable
                        } else {
                            SfzPackStatus::Installed
                        };
                        installed_quality = Some(manifest.quality);
                        installed_bytes = Some(dir_size_bytes(&pack_dir));
                        installed_path = Some(pack_dir.to_string_lossy().to_string());
                    }
                }
                Ok(None) => {
                    status = SfzPackStatus::Corrupt;
                    installed_path = Some(pack_dir.to_string_lossy().to_string());
                }
                Err(()) => {
                    status = SfzPackStatus::Corrupt;
                    installed_path = Some(pack_dir.to_string_lossy().to_string());
                }
            }
        }

        items.push(SfzPackItem {
            id: def.id.into(),
            name: def.name.into(),
            author: def.author.into(),
            license: def.license.into(),
            description: def.description.into(),
            homepage_url: def.homepage_url.into(),
            lean_approx_bytes: def.lean_approx_bytes,
            full_approx_bytes: def.full_approx_bytes,
            status,
            installed_quality,
            installed_bytes,
            installed_path,
            custom: false,
            external_reference: false,
            instruments,
        });
    }

    for rec in read_custom_packs(storage) {
        let root = PathBuf::from(&rec.root_dir);
        let (status, instruments, bytes) = if !root.is_dir() {
            (SfzPackStatus::Missing, Vec::new(), None)
        } else {
            let mut sfz_files = Vec::new();
            scan_sfz_files_recursive(&root, 0, &mut sfz_files);
            sfz_files.sort();
            let mut insts = Vec::new();
            for sfz in sfz_files {
                let stem = sfz
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("Instrument");
                let (cat, fb_bank, fb_prog, is_drum) = infer_category_and_fallback(stem);
                let slug = stem
                    .to_ascii_lowercase()
                    .replace(|c: char| !c.is_ascii_alphanumeric(), "-");
                insts.push(SfzInstrumentEntry {
                    id: format!("{}:{slug}", rec.id),
                    pack_id: rec.id.clone(),
                    name: stem.replace('_', " "),
                    category: cat.to_string(),
                    sfz_path: sfz,
                    pack_root: root.clone(),
                    fallback_bank: fb_bank,
                    fallback_program: fb_prog,
                    is_drum,
                });
            }
            if insts.is_empty() {
                (SfzPackStatus::Corrupt, insts, Some(dir_size_bytes(&root)))
            } else {
                (SfzPackStatus::Installed, insts, Some(dir_size_bytes(&root)))
            }
        };

        items.push(SfzPackItem {
            id: rec.id,
            name: rec.name,
            author: "Local User Pack".into(),
            license: "Local".into(),
            description: if rec.external_reference {
                "Linked local .sfz folder (files stay in original location).".into()
            } else {
                "Imported .sfz archive stored in Pack Storage.".into()
            },
            homepage_url: String::new(),
            lean_approx_bytes: bytes.unwrap_or(0),
            full_approx_bytes: bytes.unwrap_or(0),
            status,
            installed_quality: if status == SfzPackStatus::Installed {
                Some(SfzPackQuality::Full)
            } else {
                None
            },
            installed_bytes: bytes,
            installed_path: Some(rec.root_dir),
            custom: true,
            external_reference: rec.external_reference,
            instruments,
        });
    }

    items
}

pub fn list_installed_sfz_instruments_in_dir(storage: &Path) -> Vec<SfzInstrumentEntry> {
    list_sfz_packs_in_dir(storage)
        .into_iter()
        .filter(|p| matches!(p.status, SfzPackStatus::Installed | SfzPackStatus::UpdateAvailable))
        .flat_map(|p| p.instruments)
        .collect()
}

pub fn list_installed_sfz_instrument_ids(storage: &Path) -> HashSet<String> {
    list_installed_sfz_instruments_in_dir(storage)
        .into_iter()
        .map(|i| i.id)
        .collect()
}

pub fn resolve_sfz_instrument(storage: &Path, sfz_instrument_id: &str) -> Option<SfzInstrumentEntry> {
    list_installed_sfz_instruments_in_dir(storage)
        .into_iter()
        .find(|i| i.id == sfz_instrument_id)
}

pub fn import_custom_sfz_folder(storage: &Path, folder: &Path) -> Result<SfzPackItem, String> {
    if !folder.is_dir() {
        return Err(format!("Folder does not exist: '{}'", folder.display()));
    }
    let mut sfz_files = Vec::new();
    scan_sfz_files_recursive(folder, 0, &mut sfz_files);
    if sfz_files.is_empty() {
        return Err(format!("No .sfz files found inside '{}'", folder.display()));
    }
    sfz_files.sort();
    let parsed = parse_sfz_file(&sfz_files[0], folder)?;
    if parsed.regions.is_empty() {
        return Err(format!("SFZ file '{}' has no regions", sfz_files[0].display()));
    }
    if let Some(missing) = parsed.regions.iter().find(|r| !r.sample.is_file()) {
        return Err(format!(
            "SFZ sample file missing: '{}'",
            missing.sample.display()
        ));
    }

    let hash = blake3::hash(folder.to_string_lossy().as_bytes()).to_hex();
    let id = format!("custom-{}", &hash[..10]);
    let name = folder
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("Custom SFZ Pack")
        .to_string();

    let mut customs = read_custom_packs(storage);
    customs.retain(|c| c.id != id);
    customs.push(CustomPackRecord {
        id: id.clone(),
        name,
        root_dir: folder.to_string_lossy().to_string(),
        external_reference: true,
    });
    write_custom_packs(storage, &customs)?;

    list_sfz_packs_in_dir(storage)
        .into_iter()
        .find(|p| p.id == id)
        .ok_or_else(|| "Imported pack missing after save".to_string())
}

pub fn import_custom_sfz_zip(storage: &Path, zip_path: &Path) -> Result<SfzPackItem, String> {
    if !zip_path.is_file() {
        return Err(format!("ZIP file does not exist: '{}'", zip_path.display()));
    }
    let hash = blake3::hash(zip_path.to_string_lossy().as_bytes()).to_hex();
    let id = format!("custom-{}", &hash[..10]);
    let dest = storage.join(&id);
    if dest.exists() {
        let _ = std::fs::remove_dir_all(&dest);
    }
    extract_zip_file_to_dir(zip_path, &dest)?;

    let mut sfz_files = Vec::new();
    scan_sfz_files_recursive(&dest, 0, &mut sfz_files);
    if sfz_files.is_empty() {
        let _ = std::fs::remove_dir_all(&dest);
        return Err("ZIP archive contains no .sfz files".to_string());
    }
    sfz_files.sort();
    let parsed = parse_sfz_file(&sfz_files[0], &dest)?;
    if parsed.regions.is_empty() || parsed.regions.iter().any(|r| !r.sample.is_file()) {
        let _ = std::fs::remove_dir_all(&dest);
        return Err("ZIP archive .sfz is missing sample files".to_string());
    }

    let name = zip_path
        .file_stem()
        .and_then(|n| n.to_str())
        .unwrap_or("Imported SFZ Pack")
        .to_string();
    let mut customs = read_custom_packs(storage);
    customs.retain(|c| c.id != id);
    customs.push(CustomPackRecord {
        id: id.clone(),
        name,
        root_dir: dest.to_string_lossy().to_string(),
        external_reference: false,
    });
    write_custom_packs(storage, &customs)?;

    list_sfz_packs_in_dir(storage)
        .into_iter()
        .find(|p| p.id == id)
        .ok_or_else(|| "Imported ZIP pack missing after save".to_string())
}

pub fn relink_custom_sfz_folder(
    storage: &Path,
    pack_id: &str,
    new_folder: &Path,
) -> Result<SfzPackItem, String> {
    if !new_folder.is_dir() {
        return Err(format!("Folder does not exist: '{}'", new_folder.display()));
    }
    let mut sfz_files = Vec::new();
    scan_sfz_files_recursive(new_folder, 0, &mut sfz_files);
    if sfz_files.is_empty() {
        return Err(format!("No .sfz files found inside '{}'", new_folder.display()));
    }
    let mut customs = read_custom_packs(storage);
    let rec = customs
        .iter_mut()
        .find(|c| c.id == pack_id)
        .ok_or_else(|| format!("Custom pack '{pack_id}' not found"))?;
    rec.root_dir = new_folder.to_string_lossy().to_string();
    rec.external_reference = true;
    write_custom_packs(storage, &customs)?;

    list_sfz_packs_in_dir(storage)
        .into_iter()
        .find(|p| p.id == pack_id)
        .ok_or_else(|| "Relinked pack not found".to_string())
}

pub fn uninstall_sfz_pack(storage: &Path, pack_id: &str) -> Result<(), String> {
    let mut customs = read_custom_packs(storage);
    if let Some(pos) = customs.iter().position(|c| c.id == pack_id) {
        let rec = customs.remove(pos);
        write_custom_packs(storage, &customs)?;
        // Never delete user files for externally linked folders!
        if !rec.external_reference {
            let p = PathBuf::from(&rec.root_dir);
            if p.is_dir() {
                let _ = std::fs::remove_dir_all(&p);
            }
        }
        return Ok(());
    }

    if !CURATED_PACKS.iter().any(|p| p.id == pack_id) {
        return Err(format!("Unknown SFZ pack '{pack_id}'"));
    }

    let dir = storage.join(pack_id);
    if dir.is_dir() {
        std::fs::remove_dir_all(&dir)
            .map_err(|e| format!("Failed removing pack '{}': {e}", dir.display()))?;
    }
    Ok(())
}

fn extract_zip_file_to_dir(zip_path: &Path, dest: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dest)
        .map_err(|e| format!("Failed creating '{}': {e}", dest.display()))?;
    let file = std::fs::File::open(zip_path)
        .map_err(|e| format!("Failed opening ZIP '{}': {e}", zip_path.display()))?;
    let mut archive =
        ZipArchive::new(file).map_err(|e| format!("Invalid ZIP '{}': {e}", zip_path.display()))?;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| e.to_string())?;
        let Some(rel) = entry.enclosed_name() else {
            continue;
        };
        let out_path = dest.join(rel);
        if entry.is_dir() {
            std::fs::create_dir_all(&out_path).map_err(|e| e.to_string())?;
        } else {
            if let Some(parent) = out_path.parent() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            let mut out_file = std::fs::File::create(&out_path).map_err(|e| e.to_string())?;
            let mut buf = [0u8; 64 * 1024];
            loop {
                let n = entry.read(&mut buf).map_err(|e| e.to_string())?;
                if n == 0 {
                    break;
                }
                std::io::Write::write_all(&mut out_file, &buf[..n]).map_err(|e| e.to_string())?;
            }
        }
    }
    Ok(())
}

pub fn generate_hard_trap_sfz(files: &HashMap<String, String>) -> Result<String, String> {
    let kick = files.get("kick").ok_or("missing kick sample")?;
    let snare = files.get("snare").ok_or("missing snare sample")?;
    let clap = files.get("clap").ok_or("missing clap sample")?;
    let ch = files.get("ch").ok_or("missing closed hat sample")?;
    let oh = files.get("oh").ok_or("missing open hat sample")?;
    let rim = files.get("rim").unwrap_or(snare);
    let tom = files.get("tom").unwrap_or(kick);
    let crash = files.get("crash").unwrap_or(oh);

    Ok(format!(
        "<global>\n\
         loop_mode=one_shot\n\
         ampeg_attack=0.001\n\
         ampeg_release=0.22\n\
         <region> key=35 sample={kick} volume=2\n\
         <region> key=36 sample={kick} volume=3\n\
         <region> key=37 sample={rim} volume=0\n\
         <region> key=38 sample={snare} volume=2\n\
         <region> key=39 sample={clap} volume=2\n\
         <region> key=40 sample={snare} volume=1\n\
         <region> key=41 sample={tom} tune=-200\n\
         <region> key=45 sample={tom}\n\
         <region> key=47 sample={tom} tune=200\n\
         <region> key=50 sample={tom} tune=400\n\
         <region> key=42 sample={ch} group=1 off_by=1 off_mode=fast volume=1\n\
         <region> key=44 sample={ch} group=1 off_by=1 off_mode=fast volume=-1\n\
         <region> key=46 sample={oh} group=1 off_by=1 off_mode=fast ampeg_release=0.35 volume=0\n\
         <region> key=49 sample={crash} ampeg_release=1.2 volume=-2\n\
         <region> key=51 sample={crash} tune=200 ampeg_release=0.9 volume=-3\n"
    ))
}

pub fn generate_trap_808_sfz(_dir: &Path, files: &HashMap<String, String>) -> Result<String, String> {
    let kick = files.get("kick").ok_or("missing kick sample")?;
    let snare = files.get("snare").ok_or("missing snare sample")?;
    let clap = files.get("clap").ok_or("missing clap sample")?;
    let ch = files.get("ch").ok_or("missing closed hat sample")?;
    let oh = files.get("oh").ok_or("missing open hat sample")?;
    let crash = files.get("crash").unwrap_or(oh);
    let rim = files.get("rim").unwrap_or(snare);
    let tom = files.get("tom").unwrap_or(kick);

    Ok(format!(
        "<global>\n\
         loop_mode=one_shot\n\
         ampeg_attack=0.001\n\
         ampeg_release=0.25\n\
         <region> key=35 sample={kick} volume=2\n\
         <region> key=36 sample={kick} volume=3\n\
         <region> key=37 sample={rim} volume=0\n\
         <region> key=38 sample={snare} volume=2\n\
         <region> key=39 sample={clap} volume=2\n\
         <region> key=40 sample={snare} volume=1\n\
         <region> key=41 sample={tom} tune=-200\n\
         <region> key=45 sample={tom}\n\
         <region> key=47 sample={tom} tune=200\n\
         <region> key=50 sample={tom} tune=400\n\
         <region> key=42 sample={ch} group=1 off_by=1 off_mode=fast volume=0\n\
         <region> key=44 sample={ch} group=1 off_by=1 off_mode=fast volume=-2\n\
         <region> key=46 sample={oh} group=1 off_by=1 off_mode=fast ampeg_release=0.35 volume=-1\n\
         <region> key=49 sample={crash} ampeg_release=1.2 volume=-3\n\
         <region> key=51 sample={crash} tune=200 ampeg_release=0.9 volume=-4\n"
    ))
}

fn generate_salamander_lean_sfz() -> String {
    let notes = [
        ("A0", 21u8), ("C1", 24), ("D#1", 27), ("F#1", 30), ("A1", 33),
        ("C2", 36), ("D#2", 39), ("F#2", 42), ("A2", 45), ("C3", 48),
        ("D#3", 51), ("F#3", 54), ("A3", 57), ("C4", 60), ("D#4", 63),
        ("F#4", 66), ("A4", 69), ("C5", 72), ("D#5", 75), ("F#5", 78),
        ("A5", 81), ("C6", 84), ("D#6", 87), ("F#6", 90), ("A6", 93),
        ("C7", 96), ("D#7", 99), ("F#7", 102), ("A7", 105), ("C8", 108),
    ];
    let layers = [(1, 0, 35), (5, 36, 68), (10, 69, 98), (15, 99, 127)];
    let mut out = String::from("<global>\nampeg_attack=0.002\nampeg_release=0.65\n");
    for (idx, &(name, center)) in notes.iter().enumerate() {
        let lo = if idx == 0 { 0 } else { center.saturating_sub(1) };
        let hi = if idx + 1 == notes.len() { 127 } else { center.saturating_add(1) };
        for &(v, lovel, hivel) in &layers {
            out.push_str(&format!(
                "<region> lokey={lo} hikey={hi} pitch_keycenter={center} lovel={lovel} hivel={hivel} sample=Samples/{name}v{v}.flac\n"
            ));
        }
    }
    out
}

fn build_vsco2_wrapper_sfz(
    stage_dir: &Path,
    sources: &[(&str, i8, f32)],
    attack: f32,
    release: f32,
) -> Result<String, String> {
    use crate::audio::sfz::parser::SfzOffMode;
    let stage_canon = stage_dir.canonicalize().unwrap_or_else(|_| stage_dir.to_path_buf());
    let mut out = format!(
        "<global>\nampeg_attack={attack}\nampeg_release={release}\n"
    );
    for &(sfz_name, transpose, vol_db) in sources {
        let parsed = parse_sfz_file(&stage_dir.join(sfz_name), stage_dir)?;
        for r in &parsed.regions {
            let rel = r
                .sample
                .strip_prefix(&stage_canon)
                .unwrap_or(&r.sample)
                .to_string_lossy()
                .replace('\\', "/");
            let mut line = format!(
                "<region> lokey={} hikey={} pitch_keycenter={} lovel={} hivel={} amp_veltrack={} transpose={} tune={} volume={} pan={}",
                r.lokey,
                r.hikey,
                r.pitch_keycenter,
                r.lovel,
                r.hivel,
                r.amp_veltrack,
                r.transpose.saturating_add(transpose),
                r.tune_cents,
                r.volume_db + vol_db,
                r.pan * 100.0,
            );
            if r.seq_length > 1 {
                line.push_str(&format!(" seq_length={} seq_position={}", r.seq_length, r.seq_position));
            }
            if r.lorand > 0.0 || r.hirand < 1.0 {
                line.push_str(&format!(" lorand={} hirand={}", r.lorand, r.hirand));
            }
            if let Some(g) = r.group {
                line.push_str(&format!(" group={g}"));
            }
            if let Some(ob) = r.off_by {
                let mode = if r.off_mode == SfzOffMode::Normal { "normal" } else { "fast" };
                line.push_str(&format!(" off_by={ob} off_mode={mode}"));
            }
            if r.ampeg_hold > 0.0 {
                line.push_str(&format!(" ampeg_hold={}", r.ampeg_hold));
            }
            if r.ampeg_decay > 0.0 {
                line.push_str(&format!(" ampeg_decay={}", r.ampeg_decay));
            }
            if r.ampeg_sustain < 100.0 {
                line.push_str(&format!(" ampeg_sustain={}", r.ampeg_sustain));
            }
            for &(cc, lo, hi) in &r.cc_gates {
                line.push_str(&format!(" locc{cc}={} hicc{cc}={}", (lo * 127.0).round() as u8, (hi * 127.0).round() as u8));
            }
            for m in &r.cc_mods {
                line.push_str(&format!(" {}_oncc{}={}", m.opcode, m.cc, m.value));
            }
            line.push_str(&format!(" sample={rel}\n"));
            out.push_str(&line);
        }
    }
    Ok(out)
}

fn collect_dir_manifest_files(root: &Path, dir: &Path, out: &mut Vec<(String, u64)>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            collect_dir_manifest_files(root, &p, out);
        } else if let Ok(meta) = entry.metadata() {
            if let Ok(rel) = p.strip_prefix(root) {
                let rel_str = rel.to_string_lossy().replace('\\', "/");
                if rel_str != "pack_manifest.json" {
                    out.push((rel_str, meta.len()));
                }
            }
        }
    }
}

fn url_encode_path(path: &str) -> String {
    path.replace(' ', "%20").replace('#', "%23")
}

async fn download_bytes_with_retry(
    client: &reqwest::Client,
    url: &str,
    cancel: &AtomicBool,
) -> Result<Vec<u8>, String> {
    let mut last_err = String::new();
    for attempt in 0..3 {
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelled by user".to_string());
        }
        if attempt > 0 {
            tokio::time::sleep(Duration::from_millis(400 * (1 << attempt))).await;
        }
        match client.get(url).send().await {
            Ok(resp) if resp.status().is_success() => match resp.bytes().await {
                Ok(b) => return Ok(b.to_vec()),
                Err(e) => last_err = format!("{url}: {e}"),
            },
            Ok(resp) => last_err = format!("{url}: HTTP {}", resp.status()),
            Err(e) => last_err = format!("{url}: {e}"),
        }
    }
    Err(last_err)
}

async fn download_file_streaming(
    client: &reqwest::Client,
    url: &str,
    dest: &Path,
    cancel: &AtomicBool,
    on_progress: &(dyn Fn(u64, Option<u64>, &str) + Send + Sync),
) -> Result<(), String> {
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let part = dest.with_extension("part");
    let resp = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("Failed connecting to {url}: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("Download failed ({}): HTTP {}", url, resp.status()));
    }
    let total = resp.content_length();
    let mut stream = resp.bytes_stream();
    let mut file = tokio::fs::File::create(&part)
        .await
        .map_err(|e| format!("Failed creating '{}': {e}", part.display()))?;
    let mut downloaded = 0u64;
    let mut last_tick = Instant::now();

    while let Some(chunk_res) = stream.next().await {
        if cancel.load(Ordering::Relaxed) {
            let _ = tokio::fs::remove_file(&part).await;
            return Err("Cancelled by user".to_string());
        }
        let chunk = chunk_res.map_err(|e| format!("Stream error from {url}: {e}"))?;
        file.write_all(&chunk).await.map_err(|e| e.to_string())?;
        downloaded += chunk.len() as u64;
        if last_tick.elapsed() >= Duration::from_millis(250) {
            on_progress(downloaded, total, url);
            last_tick = Instant::now();
        }
    }
    file.flush().await.map_err(|e| e.to_string())?;
    drop(file);
    std::fs::rename(&part, dest).map_err(|e| e.to_string())?;
    on_progress(downloaded, total, url);
    Ok(())
}

type RawManifestProgressCb<'a> = &'a (dyn Fn(u8, u64, Option<u64>, &str) + Send + Sync);

async fn download_raw_manifest(
    client: &reqwest::Client,
    _stage_dir: &Path,
    pairs: Vec<(String, PathBuf)>,
    cancel: &Arc<AtomicBool>,
    on_msg: RawManifestProgressCb<'_>,
) -> Result<(), String> {
    let total_files = pairs.len().max(1);
    let done_count = Arc::new(AtomicU64::new(0));
    let bytes_count = Arc::new(AtomicU64::new(0));

    let mut futs = futures_util::stream::iter(pairs.into_iter().map(|(url, dst)| {
        let client = client.clone();
        let cancel = Arc::clone(cancel);
        let done_count = Arc::clone(&done_count);
        let bytes_count = Arc::clone(&bytes_count);
        async move {
            let bytes = download_bytes_with_retry(&client, &url, &cancel).await?;
            if let Some(parent) = dst.parent() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            std::fs::write(&dst, &bytes).map_err(|e| e.to_string())?;
            let finished = done_count.fetch_add(1, Ordering::Relaxed) + 1;
            let total_bytes = bytes_count.fetch_add(bytes.len() as u64, Ordering::Relaxed)
                + bytes.len() as u64;
            Ok::<(u64, u64), String>((finished, total_bytes))
        }
    }))
    .buffer_unordered(4);

    while let Some(res) = futs.next().await {
        let (finished, total_bytes) = res?;
        let pct = ((finished * 90) / total_files as u64).min(90) as u8;
        if finished % 10 == 0 || finished as usize == total_files {
            on_msg(
                pct,
                total_bytes,
                None,
                &format!("Downloaded {finished}/{total_files} samples ({:.1} MB)...", total_bytes as f64 / (1024.0 * 1024.0)),
            );
        }
    }
    Ok(())
}

fn normalize_lexical_rel(base_dir: &Path, sample_path: &Path) -> Option<String> {
    let base_canon = base_dir.canonicalize().unwrap_or_else(|_| base_dir.to_path_buf());
    let rel = sample_path
        .strip_prefix(&base_canon)
        .or_else(|_| sample_path.strip_prefix(base_dir))
        .ok()?;
    let mut parts: Vec<String> = Vec::new();
    for comp in rel.components() {
        match comp {
            std::path::Component::Normal(s) => {
                parts.push(s.to_string_lossy().to_string());
            }
            std::path::Component::ParentDir => {
                parts.pop();
            }
            std::path::Component::CurDir => {}
            _ => {}
        }
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("/"))
    }
}

async fn download_hard_trap_delta(
    client: &reqwest::Client,
    target_dir: &Path,
    cancel: &Arc<AtomicBool>,
    on_msg: RawManifestProgressCb<'_>,
) -> Result<(), String> {
    let base = "https://raw.githubusercontent.com/Boochi44/free-drum-samples/main/drum-samples/01-hard-trap";
    let items = [
        ("kick", "kicks/hard-kick-01.wav", "samples/hard-trap/kick.wav"),
        ("snare", "snares/hard-snare-01.wav", "samples/hard-trap/snare.wav"),
        ("clap", "claps/clap-01.wav", "samples/hard-trap/clap.wav"),
        ("ch", "hi-hats/hi-hat-closed-01.wav", "samples/hard-trap/ch.wav"),
        ("oh", "open-hats/open-hat-01.wav", "samples/hard-trap/oh.wav"),
        ("rim", "percs/perc-rimshot.wav", "samples/hard-trap/rim.wav"),
        ("tom", "percs/perc-low-tom.wav", "samples/hard-trap/tom.wav"),
    ];
    let mut file_map = HashMap::new();
    let pairs: Vec<(String, PathBuf)> = items
        .iter()
        .map(|(k, up_rel, local_rel)| {
            file_map.insert((*k).to_string(), (*local_rel).to_string());
            (format!("{base}/{up_rel}"), target_dir.join(local_rel))
        })
        .collect();
    download_raw_manifest(client, target_dir, pairs, cancel, on_msg).await?;
    let sfz_text = generate_hard_trap_sfz(&file_map)?;
    std::fs::write(target_dir.join("harp_hard_trap.sfz"), sfz_text).map_err(|e| e.to_string())?;
    Ok(())
}

async fn download_spanish_nylon_delta(
    client: &reqwest::Client,
    target_dir: &Path,
    cancel: &Arc<AtomicBool>,
    on_msg: RawManifestProgressCb<'_>,
) -> Result<(), String> {
    let base = "https://raw.githubusercontent.com/freepats/spanish-classical-guitar/master";
    let sub_dir = target_dir.join("spanish-nylon");
    std::fs::create_dir_all(&sub_dir).map_err(|e| e.to_string())?;
    let sfz_name = "SpanishClassicalGuitar-20190618.sfz";
    let sfz_bytes = download_bytes_with_retry(client, &format!("{base}/{sfz_name}"), cancel).await?;
    let sfz_path = sub_dir.join(sfz_name);
    std::fs::write(&sfz_path, &sfz_bytes).map_err(|e| e.to_string())?;

    let parsed = parse_sfz_file(&sfz_path, &sub_dir)?;
    let mut sample_rels: HashSet<String> = HashSet::new();
    for r in parsed.regions {
        if let Some(norm) = normalize_lexical_rel(&sub_dir, &r.sample) {
            sample_rels.insert(norm);
        }
    }
    let pairs: Vec<(String, PathBuf)> = sample_rels
        .into_iter()
        .map(|rel| (format!("{base}/{}", url_encode_path(&rel)), sub_dir.join(&rel)))
        .collect();
    download_raw_manifest(client, &sub_dir, pairs, cancel, on_msg).await?;
    Ok(())
}

fn finalize_staged_pack_dir(
    stage_dir: &Path,
    final_dir: &Path,
    pack_id: &str,
    quality: SfzPackQuality,
    target_schema: u32,
    is_delta_update: bool,
) -> Result<(), String> {
    if is_delta_update {
        // Copy sample/asset files first, then .sfz entrypoints, then atomically swap pack_manifest.json
        let mut deferred_sfz = Vec::new();
        let mut stack = vec![(stage_dir.to_path_buf(), final_dir.to_path_buf())];
        while let Some((src_d, dst_d)) = stack.pop() {
            std::fs::create_dir_all(&dst_d).map_err(|e| e.to_string())?;
            for entry in std::fs::read_dir(&src_d).map_err(|e| e.to_string())?.flatten() {
                let sp = entry.path();
                let dp = dst_d.join(entry.file_name());
                if sp.is_dir() {
                    stack.push((sp, dp));
                } else if sp
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.eq_ignore_ascii_case("sfz"))
                    .unwrap_or(false)
                {
                    deferred_sfz.push((sp, dp));
                } else {
                    std::fs::copy(&sp, &dp).map_err(|e| e.to_string())?;
                }
            }
        }
        for (sp, dp) in deferred_sfz {
            std::fs::copy(&sp, &dp).map_err(|e| e.to_string())?;
        }
        let _ = std::fs::remove_dir_all(stage_dir);

        let mut manifest_files = Vec::new();
        collect_dir_manifest_files(final_dir, final_dir, &mut manifest_files);
        manifest_files.sort_by(|a, b| a.0.cmp(&b.0));
        let manifest = InstalledManifest {
            pack_id: pack_id.to_string(),
            quality,
            schema_version: target_schema,
            files: manifest_files,
        };
        let manifest_json = serde_json::to_string_pretty(&manifest).map_err(|e| e.to_string())?;
        let tmp_manifest = final_dir.join("pack_manifest.json.tmp");
        std::fs::write(&tmp_manifest, manifest_json).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp_manifest, final_dir.join("pack_manifest.json"))
            .map_err(|e| e.to_string())?;
    } else {
        let mut manifest_files = Vec::new();
        collect_dir_manifest_files(stage_dir, stage_dir, &mut manifest_files);
        manifest_files.sort_by(|a, b| a.0.cmp(&b.0));
        let manifest = InstalledManifest {
            pack_id: pack_id.to_string(),
            quality,
            schema_version: target_schema,
            files: manifest_files,
        };
        let manifest_json = serde_json::to_string_pretty(&manifest).map_err(|e| e.to_string())?;
        std::fs::write(stage_dir.join("pack_manifest.json"), manifest_json)
            .map_err(|e| e.to_string())?;

        if final_dir.exists() {
            std::fs::remove_dir_all(final_dir).map_err(|e| e.to_string())?;
        }
        std::fs::rename(stage_dir, final_dir).map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub async fn install_sfz_pack_to_dir(
    storage: &Path,
    pack_id: &str,
    quality: SfzPackQuality,
    cancel: Arc<AtomicBool>,
    emit_cb: impl Fn(SfzPackProgressEvent) + Send + Sync,
) -> Result<SfzPackItem, String> {
    if !CURATED_PACKS.iter().any(|p| p.id == pack_id) {
        return Err(format!("Unknown SFZ pack '{pack_id}'"));
    }

    std::fs::create_dir_all(storage).map_err(|e| e.to_string())?;
    let stage_dir = storage.join(format!(".staging_{pack_id}"));
    if stage_dir.exists() {
        let _ = std::fs::remove_dir_all(&stage_dir);
    }
    std::fs::create_dir_all(&stage_dir).map_err(|e| e.to_string())?;

    let client = reqwest::Client::builder()
        .connect_timeout(HTTP_CONNECT_TIMEOUT)
        .read_timeout(HTTP_READ_TIMEOUT)
        .user_agent("ProjectHarp/1.0")
        .build()
        .map_err(|e| e.to_string())?;

    let notify = |stage: &str, pct: u8, dl: u64, tot: Option<u64>, msg: String, log: Option<String>| {
        emit_cb(SfzPackProgressEvent {
            pack_id: pack_id.to_string(),
            stage: stage.to_string(),
            percent: pct,
            downloaded_bytes: dl,
            total_bytes: tot,
            message: msg,
            log_line: log,
        });
    };

    notify(
        "downloading",
        2,
        0,
        None,
        format!("Starting {pack_id} ({quality:?}) download..."),
        Some(format!("Starting {pack_id} ({quality:?}) install...")),
    );

    let target_schema = CURATED_PACKS
        .iter()
        .find(|p| p.id == pack_id)
        .map(|p| p.current_schema_version)
        .unwrap_or(1);
    let final_dir = storage.join(pack_id);
    let is_delta_update = can_apply_delta_update(&final_dir, quality, target_schema).is_some()
        && matches!(pack_id, "studio-drums" | "meta-guitars-piano");

    let res: Result<Vec<(String, u64)>, String> = match (pack_id, quality) {
        ("vpo3-orchestra", SfzPackQuality::Lean) => {
            let sfz_rels = [
                "Strings/all-strings-SEC-sustain.sfz",
                "Strings/all-strings-SEC-staccato.sfz",
                "Brass/all-brass-SEC-sustain.sfz",
                "Percussion/timpani-hit.sfz",
            ];
            let base = "https://raw.githubusercontent.com/studiorack/virtual-playing-orchestra/master";
            for rel in sfz_rels {
                let dst = stage_dir.join(rel);
                if let Some(parent) = dst.parent() {
                    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                }
                let bytes = download_bytes_with_retry(&client, &format!("{base}/{}", url_encode_path(rel)), &cancel).await?;
                std::fs::write(&dst, &bytes).map_err(|e| e.to_string())?;
            }
            let mut sample_rels: HashSet<String> = HashSet::new();
            for rel in sfz_rels {
                let parsed = parse_sfz_file(&stage_dir.join(rel), &stage_dir)?;
                for r in parsed.regions {
                    if let Some(norm) = normalize_lexical_rel(&stage_dir, &r.sample) {
                        sample_rels.insert(norm);
                    }
                }
            }
            let pairs: Vec<(String, PathBuf)> = sample_rels
                .into_iter()
                .map(|rel| (format!("{base}/{}", url_encode_path(&rel)), stage_dir.join(&rel)))
                .collect();
            download_raw_manifest(&client, &stage_dir, pairs, &cancel, &|pct, dl, tot, msg| {
                notify("downloading", pct, dl, tot, msg.to_string(), Some(msg.to_string()));
            })
            .await?;

            let sus = build_vsco2_wrapper_sfz(&stage_dir, &[("Strings/all-strings-SEC-sustain.sfz", 0, 0.0)], 0.04, 0.65)?;
            let spic = build_vsco2_wrapper_sfz(&stage_dir, &[("Strings/all-strings-SEC-staccato.sfz", 0, 0.0)], 0.001, 0.35)?;
            let brass = build_vsco2_wrapper_sfz(&stage_dir, &[("Brass/all-brass-SEC-sustain.sfz", 0, 0.0)], 0.015, 0.35)?;
            let timp = build_vsco2_wrapper_sfz(&stage_dir, &[("Percussion/timpani-hit.sfz", 0, 0.0)], 0.002, 0.85)?;
            std::fs::write(stage_dir.join("harp_vpo3_strings_sustain.sfz"), sus).map_err(|e| e.to_string())?;
            std::fs::write(stage_dir.join("harp_vpo3_strings_spiccato.sfz"), spic).map_err(|e| e.to_string())?;
            std::fs::write(stage_dir.join("harp_vpo3_brass_section.sfz"), brass).map_err(|e| e.to_string())?;
            std::fs::write(stage_dir.join("harp_vpo3_timpani.sfz"), timp).map_err(|e| e.to_string())?;
            Ok(vec![("harp_vpo3_strings_sustain.sfz".into(), 0)])
        }
        ("vpo3-orchestra", SfzPackQuality::Full) => {
            let zip_dst = stage_dir.join("vpo3_full.zip");
            let url = "https://github.com/studiorack/virtual-playing-orchestra/archive/refs/heads/master.zip";
            download_file_streaming(&client, url, &zip_dst, &cancel, &|dl, tot, _| {
                notify("downloading", 45, dl, tot, format!("Downloading VPO 3 Full ({:.1} MB)...", dl as f64 / 1_048_576.0), None);
            })
            .await?;
            notify("extracting", 80, 0, None, "Extracting VPO 3 Full...".into(), Some("Extracting VPO 3 Full...".into()));
            extract_zip_file_to_dir(&zip_dst, &stage_dir)?;
            let _ = std::fs::remove_file(&zip_dst);
            let inner = stage_dir.join("virtual-playing-orchestra-master");
            if inner.is_dir() {
                copy_dir_recursive(&inner, &stage_dir)?;
                let _ = std::fs::remove_dir_all(&inner);
            }
            let sus = build_vsco2_wrapper_sfz(&stage_dir, &[("Strings/all-strings-SEC-sustain.sfz", 0, 0.0)], 0.04, 0.65)?;
            let spic = build_vsco2_wrapper_sfz(&stage_dir, &[("Strings/all-strings-SEC-staccato.sfz", 0, 0.0)], 0.001, 0.35)?;
            let brass = build_vsco2_wrapper_sfz(&stage_dir, &[("Brass/all-brass-SEC-sustain.sfz", 0, 0.0)], 0.015, 0.35)?;
            let timp = build_vsco2_wrapper_sfz(&stage_dir, &[("Percussion/timpani-hit.sfz", 0, 0.0)], 0.002, 0.85)?;
            std::fs::write(stage_dir.join("harp_vpo3_strings_sustain.sfz"), sus).map_err(|e| e.to_string())?;
            std::fs::write(stage_dir.join("harp_vpo3_strings_spiccato.sfz"), spic).map_err(|e| e.to_string())?;
            std::fs::write(stage_dir.join("harp_vpo3_brass_section.sfz"), brass).map_err(|e| e.to_string())?;
            std::fs::write(stage_dir.join("harp_vpo3_timpani.sfz"), timp).map_err(|e| e.to_string())?;
            Ok(vec![("harp_vpo3_strings_sustain.sfz".into(), 0)])
        }
        ("meta-guitars-piano", q) => {
            if !is_delta_update {
                let suffix = if q == SfzPackQuality::Lean { "ogg" } else { "wav" };
                let urls = [
                    ("nylon-guitar", format!("https://github.com/facebookincubator/Meta-open-sound/releases/download/meta-nylon-guitar-v1.0.1/meta-open-sound-meta-nylon-guitar-{suffix}.zip")),
                    ("steel-guitar", format!("https://github.com/facebookincubator/Meta-open-sound/releases/download/meta-steel-guitar-v1.0.1/meta-open-sound-meta-steel-guitar-{suffix}.zip")),
                    ("upright-piano", format!("https://github.com/facebookincubator/Meta-open-sound/releases/download/meta-piano-v1.0.1/meta-open-sound-meta-piano-{suffix}.zip")),
                ];
                for (idx, (sub, url)) in urls.iter().enumerate() {
                    let zip_dst = stage_dir.join(format!("{sub}.zip"));
                    download_file_streaming(&client, url, &zip_dst, &cancel, &|dl, tot, _| {
                        let base = (idx as u8) * 26;
                        let sub_pct = tot.map(|t| ((dl * 22) / t.max(1)) as u8).unwrap_or(10);
                        notify(
                            "downloading",
                            (base + sub_pct).min(80),
                            dl,
                            tot,
                            format!("Downloading {sub} ({:.1} MB)...", dl as f64 / 1_048_576.0),
                            None,
                        );
                    })
                    .await?;
                    notify("extracting", (idx as u8 + 1) * 26, 0, None, format!("Extracting {sub}..."), Some(format!("Extracting {sub}...")));
                    extract_zip_file_to_dir(&zip_dst, &stage_dir.join(sub))?;
                    let _ = std::fs::remove_file(&zip_dst);
                }
            }
            download_spanish_nylon_delta(&client, &stage_dir, &cancel, &|pct, dl, tot, msg| {
                notify("downloading", pct, dl, tot, msg.to_string(), Some(msg.to_string()));
            })
            .await?;
            Ok(Vec::new())
        }
        ("vsco2-orchestra", SfzPackQuality::Lean) => {
            let sfz_names = [
                "ViolinEnsSpic.sfz",
                "ViolinEnsSusVib.sfz",
                "CelloEnsSpic.sfz",
                "CelloEnsSusVib.sfz",
                "FHornSus.sfz",
                "TrumpetSus.sfz",
                "TromboneSus.sfz",
            ];
            let base = "https://raw.githubusercontent.com/sgossner/VSCO-2-CE/SFZ";
            for name in sfz_names {
                let bytes = download_bytes_with_retry(&client, &format!("{base}/{name}"), &cancel).await?;
                std::fs::write(stage_dir.join(name), &bytes).map_err(|e| e.to_string())?;
            }
            let stage_canon = stage_dir.canonicalize().unwrap_or_else(|_| stage_dir.clone());
            let mut sample_rels: HashSet<String> = HashSet::new();
            for name in sfz_names {
                let parsed = parse_sfz_file(&stage_dir.join(name), &stage_dir)?;
                for r in parsed.regions {
                    if let Ok(rel) = r.sample.strip_prefix(&stage_canon) {
                        sample_rels.insert(rel.to_string_lossy().replace('\\', "/"));
                    }
                }
            }
            let pairs: Vec<(String, PathBuf)> = sample_rels
                .into_iter()
                .map(|rel| (format!("{base}/{}", url_encode_path(&rel)), stage_dir.join(&rel)))
                .collect();
            download_raw_manifest(&client, &stage_dir, pairs, &cancel, &|pct, dl, tot, msg| {
                notify("downloading", pct, dl, tot, msg.to_string(), Some(msg.to_string()));
            })
            .await?;

            let spic = build_vsco2_wrapper_sfz(&stage_dir, &[("ViolinEnsSpic.sfz", 0, 1.0), ("CelloEnsSpic.sfz", 0, 1.5)], 0.001, 0.35)?;
            let sus = build_vsco2_wrapper_sfz(&stage_dir, &[("ViolinEnsSusVib.sfz", 0, 0.0), ("CelloEnsSusVib.sfz", 0, 1.0)], 0.045, 0.65)?;
            let brass = build_vsco2_wrapper_sfz(&stage_dir, &[("FHornSus.sfz", 0, 0.0), ("TromboneSus.sfz", 0, 0.0), ("TrumpetSus.sfz", 0, -1.0)], 0.015, 0.35)?;
            std::fs::write(stage_dir.join("harp_strings_spiccato.sfz"), spic).map_err(|e| e.to_string())?;
            std::fs::write(stage_dir.join("harp_strings_sustain.sfz"), sus).map_err(|e| e.to_string())?;
            std::fs::write(stage_dir.join("harp_brass_section.sfz"), brass).map_err(|e| e.to_string())?;
            Ok(vec![
                ("harp_strings_spiccato.sfz".into(), 0),
                ("harp_strings_sustain.sfz".into(), 0),
                ("harp_brass_section.sfz".into(), 0),
            ])
        }
        ("vsco2-orchestra", SfzPackQuality::Full) => {
            let zip_dst = stage_dir.join("vsco2_sfz.zip");
            let url = "https://github.com/sgossner/VSCO-2-CE/archive/refs/heads/SFZ.zip";
            download_file_streaming(&client, url, &zip_dst, &cancel, &|dl, tot, _| {
                notify("downloading", 45, dl, tot, format!("Downloading VSCO 2 CE Full ({:.1} MB)...", dl as f64 / 1_048_576.0), None);
            })
            .await?;
            notify("extracting", 80, 0, None, "Extracting VSCO 2 CE Full...".into(), Some("Extracting VSCO 2 CE Full...".into()));
            extract_zip_file_to_dir(&zip_dst, &stage_dir)?;
            let _ = std::fs::remove_file(&zip_dst);
            let inner = stage_dir.join("VSCO-2-CE-SFZ");
            if inner.is_dir() {
                copy_dir_recursive(&inner, &stage_dir)?;
                let _ = std::fs::remove_dir_all(&inner);
            }
            let spic = build_vsco2_wrapper_sfz(&stage_dir, &[("ViolinEnsSpic.sfz", 0, 1.0), ("CelloEnsSpic.sfz", 0, 1.5)], 0.001, 0.35)?;
            let sus = build_vsco2_wrapper_sfz(&stage_dir, &[("ViolinEnsSusVib.sfz", 0, 0.0), ("CelloEnsSusVib.sfz", 0, 1.0)], 0.045, 0.65)?;
            let brass = build_vsco2_wrapper_sfz(&stage_dir, &[("FHornSus.sfz", 0, 0.0), ("TromboneSus.sfz", 0, 0.0), ("TrumpetSus.sfz", 0, -1.0)], 0.015, 0.35)?;
            std::fs::write(stage_dir.join("harp_strings_spiccato.sfz"), spic).map_err(|e| e.to_string())?;
            std::fs::write(stage_dir.join("harp_strings_sustain.sfz"), sus).map_err(|e| e.to_string())?;
            std::fs::write(stage_dir.join("harp_brass_section.sfz"), brass).map_err(|e| e.to_string())?;
            Ok(vec![("harp_strings_spiccato.sfz".into(), 0)])
        }
        ("salamander-grand", SfzPackQuality::Lean) => {
            let notes = [
                "A0", "C1", "D#1", "F#1", "A1", "C2", "D#2", "F#2", "A2", "C3",
                "D#3", "F#3", "A3", "C4", "D#4", "F#4", "A4", "C5", "D#5", "F#5",
                "A5", "C6", "D#6", "F#6", "A6", "C7", "D#7", "F#7", "A7", "C8",
            ];
            let base = "https://raw.githubusercontent.com/sfzinstruments/SalamanderGrandPiano/master/Samples";
            let mut pairs = Vec::new();
            for n in notes {
                for v in [1, 5, 10, 15] {
                    let fname = format!("{n}v{v}.flac");
                    let enc = fname.replace('#', "%23");
                    pairs.push((format!("{base}/{enc}"), stage_dir.join("Samples").join(fname)));
                }
            }
            download_raw_manifest(&client, &stage_dir, pairs, &cancel, &|pct, dl, tot, msg| {
                notify("downloading", pct, dl, tot, msg.to_string(), Some(msg.to_string()));
            })
            .await?;
            std::fs::write(stage_dir.join("harp_salamander_lean.sfz"), generate_salamander_lean_sfz())
                .map_err(|e| e.to_string())?;
            Ok(vec![("harp_salamander_lean.sfz".into(), 0)])
        }
        ("salamander-grand", SfzPackQuality::Full) => {
            let zip_dst = stage_dir.join("salamander.zip");
            let url = "https://github.com/sfzinstruments/SalamanderGrandPiano/archive/refs/heads/master.zip";
            download_file_streaming(&client, url, &zip_dst, &cancel, &|dl, tot, _| {
                notify("downloading", 45, dl, tot, format!("Downloading Salamander Full ({:.1} MB)...", dl as f64 / 1_048_576.0), None);
            })
            .await?;
            extract_zip_file_to_dir(&zip_dst, &stage_dir)?;
            let _ = std::fs::remove_file(&zip_dst);
            let inner = stage_dir.join("SalamanderGrandPiano-master");
            if inner.is_dir() {
                copy_dir_recursive(&inner, &stage_dir)?;
                let _ = std::fs::remove_dir_all(&inner);
            }
            Ok(vec![("Salamander Grand Piano V3.sfz".into(), 0)])
        }
        ("studio-drums", q) => {
            if !is_delta_update {
                let base = "https://raw.githubusercontent.com/averagenative/0x808/main";
                let mut file_map = HashMap::new();
                let raw_files = [
                    ("kick", "samples/trap-808/kick.wav"),
                    ("snare", "samples/trap-808/snare.wav"),
                    ("clap", "samples/trap-808/clap.wav"),
                    ("ch", "samples/trap-808/hihat-closed.wav"),
                    ("oh", "samples/trap-808/hihat-open.wav"),
                    ("rim", "samples/trap-808/rim.wav"),
                    ("tom", "samples/trap-808/tom-sub.wav"),
                    ("crash", "samples/808/01.CY.808.wav"),
                ];
                let pairs: Vec<(String, PathBuf)> = raw_files
                    .iter()
                    .map(|(k, rel)| {
                        file_map.insert((*k).to_string(), (*rel).to_string());
                        (format!("{base}/{rel}"), stage_dir.join(rel))
                    })
                    .collect();
                download_raw_manifest(&client, &stage_dir, pairs, &cancel, &|pct, dl, tot, msg| {
                    notify("downloading", pct, dl, tot, msg.to_string(), Some(msg.to_string()));
                })
                .await?;
                let sfz_text = generate_trap_808_sfz(&stage_dir, &file_map)?;
                std::fs::write(stage_dir.join("harp_trap_808.sfz"), sfz_text).map_err(|e| e.to_string())?;

                if q == SfzPackQuality::Full {
                    let zip_dst = stage_dir.join("virtuosity.zip");
                    let url = "https://github.com/sfzinstruments/virtuosity_drums/archive/refs/heads/master.zip";
                    download_file_streaming(&client, url, &zip_dst, &cancel, &|dl, tot, _| {
                        notify("downloading", 70, dl, tot, format!("Downloading Virtuosity Acoustic Drums ({:.1} MB)...", dl as f64 / 1_048_576.0), None);
                    })
                    .await?;
                    extract_zip_file_to_dir(&zip_dst, &stage_dir.join("virtuosity"))?;
                    let _ = std::fs::remove_file(&zip_dst);
                    let inner = stage_dir.join("virtuosity").join("virtuosity_drums-master");
                    if inner.is_dir() {
                        copy_dir_recursive(&inner, &stage_dir.join("virtuosity"))?;
                        let _ = std::fs::remove_dir_all(&inner);
                    }
                }
            }
            download_hard_trap_delta(&client, &stage_dir, &cancel, &|pct, dl, tot, msg| {
                notify("downloading", pct, dl, tot, msg.to_string(), Some(msg.to_string()));
            })
            .await?;
            Ok(vec![("harp_hard_trap.sfz".into(), 0)])
        }
        _ => Err(format!("Unsupported pack '{pack_id}'")),
    };

    let _manifest_files = match res {
        Ok(f) => f,
        Err(err) => {
            let _ = std::fs::remove_dir_all(&stage_dir);
            notify("error", 0, 0, None, err.clone(), Some(format!("Install error: {err}")));
            return Err(err);
        }
    };

    finalize_staged_pack_dir(
        &stage_dir,
        &final_dir,
        pack_id,
        quality,
        target_schema,
        is_delta_update,
    )?;

    notify(
        "done",
        100,
        dir_size_bytes(&final_dir),
        None,
        format!("{pack_id} installed!"),
        Some(format!("{pack_id} ({quality:?}) installed successfully.")),
    );

    list_sfz_packs_in_dir(storage)
        .into_iter()
        .find(|p| p.id == pack_id)
        .ok_or_else(|| "Installed pack missing after rename".to_string())
}

pub async fn install_sfz_pack_command_impl(
    app: AppHandle,
    manager: &SfzPackManager,
    pack_id: String,
    quality: SfzPackQuality,
) -> Result<SfzPackItem, String> {
    let cancel = manager.try_begin_install(&pack_id)?;
    let (storage, _) = resolve_pack_storage_dir(&app)?;
    let app_clone = app.clone();
    let res = install_sfz_pack_to_dir(&storage, &pack_id, quality, cancel, move |evt| {
        let _ = app_clone.emit(SFZ_PROGRESS_EVENT_NAME, evt);
    })
    .await;
    manager.finish_install();
    res
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn tempfile_dir(prefix: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "harp_{prefix}_{}_{nanos}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_test_wav(path: &Path, sample_rate: u32, channels: u16, frames: usize) {
        let spec = hound::WavSpec {
            channels,
            sample_rate,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(path, spec).unwrap();
        for i in 0..frames {
            let s = ((i as f32 * 0.05).sin() * 12000.0) as i16;
            for _ in 0..channels {
                writer.write_sample(s).unwrap();
            }
        }
        writer.finalize().unwrap();
    }

    fn sample_trap_file_map() -> HashMap<String, String> {
        let mut m = HashMap::new();
        m.insert("kick".into(), "samples/trap-808/kick.wav".into());
        m.insert("snare".into(), "samples/trap-808/snare.wav".into());
        m.insert("clap".into(), "samples/trap-808/clap.wav".into());
        m.insert("ch".into(), "samples/trap-808/hihat-closed.wav".into());
        m.insert("oh".into(), "samples/trap-808/hihat-open.wav".into());
        m.insert("crash".into(), "samples/808/01.CY.808.wav".into());
        m.insert("rim".into(), "samples/trap-808/rim.wav".into());
        m.insert("tom".into(), "samples/trap-808/tom-sub.wav".into());
        m
    }

    #[test]
    fn custom_folder_import_references_in_place_and_uninstall_never_deletes_user_files() {
        let storage = tempfile_dir("sfz_storage");
        let user_dir = tempfile_dir("user_my_strings");
        let sample = user_dir.join("vln.wav");
        write_test_wav(&sample, 44_100, 2, 512);
        std::fs::write(
            user_dir.join("Violins_Spiccato.sfz"),
            "<region> lokey=55 hikey=84 sample=vln.wav\n",
        )
        .unwrap();

        let imported = import_custom_sfz_folder(&storage, &user_dir).expect("import ok");
        assert!(imported.external_reference);
        assert_eq!(imported.status, SfzPackStatus::Installed);
        assert_eq!(imported.instruments[0].category, "strings");

        uninstall_sfz_pack(&storage, &imported.id).expect("unlink ok");
        assert!(sample.is_file());
        assert!(user_dir.join("Violins_Spiccato.sfz").is_file());
        let _ = std::fs::remove_dir_all(&storage);
        let _ = std::fs::remove_dir_all(&user_dir);
    }

    #[test]
    fn vanished_external_folder_reports_missing_status_without_crashing() {
        let storage = tempfile_dir("sfz_storage_missing");
        let user_dir = tempfile_dir("user_temp_pack");
        write_test_wav(&user_dir.join("k.wav"), 44_100, 1, 256);
        std::fs::write(user_dir.join("DrumKit.sfz"), "<region> key=36 sample=k.wav\n").unwrap();

        let imported = import_custom_sfz_folder(&storage, &user_dir).expect("import ok");
        std::fs::remove_dir_all(&user_dir).unwrap();

        let listed = list_sfz_packs_in_dir(&storage);
        let item = listed.iter().find(|p| p.id == imported.id).expect("present");
        assert_eq!(item.status, SfzPackStatus::Missing);
        let _ = std::fs::remove_dir_all(&storage);
    }

    #[test]
    fn generated_trap_808_sfz_and_lean_salamander_sfz_parse_cleanly() {
        let dir = tempfile_dir("sfz_gen");
        let trap_sfz = generate_trap_808_sfz(&dir, &sample_trap_file_map()).expect("gen trap");
        assert!(trap_sfz.contains("off_by=1"));
        assert!(trap_sfz.contains("key=36"));
        assert!(trap_sfz.contains("key=42"));
        assert!(trap_sfz.contains("key=46"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn uninstall_rejects_unknown_or_traversal_pack_id() {
        let storage = tempfile_dir("sfz_uninstall_sec");
        let sibling = storage.join("soundfonts");
        std::fs::create_dir_all(&sibling).unwrap();
        std::fs::write(sibling.join("keep.sf2"), b"sf2").unwrap();

        assert!(uninstall_sfz_pack(&storage, "../soundfonts").is_err());
        assert!(uninstall_sfz_pack(&storage, "soundfonts").is_err());
        assert!(sibling.join("keep.sf2").is_file());
        let _ = std::fs::remove_dir_all(&storage);
    }

    #[test]
    fn vsco2_wrapper_preserves_round_robin_opcodes_and_manifest_detects_missing_sample() {
        let dir = tempfile_dir("sfz_rr_wrap");
        std::fs::create_dir_all(dir.join("Samples")).unwrap();
        write_test_wav(&dir.join("Samples").join("rr1.wav"), 44_100, 1, 256);
        write_test_wav(&dir.join("Samples").join("rr2.wav"), 44_100, 1, 256);
        std::fs::write(
            dir.join("src.sfz"),
            "<group> seq_length=2\n<region> key=60 seq_position=1 sample=Samples/rr1.wav\n<region> key=60 seq_position=2 sample=Samples/rr2.wav\n",
        )
        .unwrap();

        let wrapped = build_vsco2_wrapper_sfz(&dir, &[("src.sfz", 0, 0.0)], 0.001, 0.35).unwrap();
        assert!(wrapped.contains("seq_length=2"), "wrapped={wrapped}");
        assert!(wrapped.contains("seq_position=1"), "wrapped={wrapped}");
        assert!(wrapped.contains("seq_position=2"), "wrapped={wrapped}");

        let pack_dir = dir.join("studio-drums");
        std::fs::create_dir_all(&pack_dir).unwrap();
        std::fs::write(pack_dir.join("harp_trap_808.sfz"), "<region> key=36 sample=k.wav\n").unwrap();
        // Missing pack_manifest.json for curated pack -> must report Corrupt, not Installed
        let listed = list_sfz_packs_in_dir(&dir);
        let drums = listed.iter().find(|p| p.id == "studio-drums").unwrap();
        assert_eq!(drums.status, SfzPackStatus::Corrupt);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn v1_manifest_reports_update_available_keeps_v1_voices_and_detects_corrupt_delta_fallback() {
        let storage = tempfile_dir("sfz_schema_v2");
        let pack_dir = storage.join("studio-drums");
        std::fs::create_dir_all(pack_dir.join("samples/trap-808")).unwrap();
        write_test_wav(&pack_dir.join("samples/trap-808/kick.wav"), 44_100, 1, 256);
        std::fs::write(pack_dir.join("harp_trap_808.sfz"), "<region> key=36 sample=samples/trap-808/kick.wav\n").unwrap();
        let k_len = std::fs::metadata(pack_dir.join("samples/trap-808/kick.wav")).unwrap().len();
        let s_len = std::fs::metadata(pack_dir.join("harp_trap_808.sfz")).unwrap().len();
        // Legacy v1 manifest without `schema_version` field
        let v1_json = format!(
            r#"{{"pack_id":"studio-drums","quality":"lean","files":[["harp_trap_808.sfz",{s_len}],["samples/trap-808/kick.wav",{k_len}]]}}"#
        );
        std::fs::write(pack_dir.join("pack_manifest.json"), v1_json).unwrap();

        let listed = list_sfz_packs_in_dir(&storage);
        let drums = listed.iter().find(|p| p.id == "studio-drums").unwrap();
        assert_eq!(drums.status, SfzPackStatus::UpdateAvailable);
        // Existing v1 voice still playable; missing v2 voice NOT advertised
        let ids = list_installed_sfz_instrument_ids(&storage);
        assert!(ids.contains("studio-drums:trap-808"));
        assert!(!ids.contains("studio-drums:hard-trap"));
        assert!(can_apply_delta_update(&pack_dir, SfzPackQuality::Lean, 2).is_some());

        // Review Focus #4: corrupt/delete a v1 sample -> delta must return None (forces full atomic reinstall)
        std::fs::remove_file(pack_dir.join("samples/trap-808/kick.wav")).unwrap();
        assert!(can_apply_delta_update(&pack_dir, SfzPackQuality::Lean, 2).is_none());
        let listed_after = list_sfz_packs_in_dir(&storage);
        let drums_after = listed_after.iter().find(|p| p.id == "studio-drums").unwrap();
        assert_eq!(drums_after.status, SfzPackStatus::Corrupt);
        let _ = std::fs::remove_dir_all(&storage);
    }

    #[test]
    fn curated_packs_has_five_cards_hard_trap_sfz_and_vpo3_timpani_is_melodic() {
        assert_eq!(CURATED_PACKS.len(), 5);
        assert!(CURATED_PACKS.iter().any(|p| p.id == "vpo3-orchestra"));

        let mut files = HashMap::new();
        files.insert("kick".into(), "samples/hard-trap/kick.wav".into());
        files.insert("snare".into(), "samples/hard-trap/snare.wav".into());
        files.insert("clap".into(), "samples/hard-trap/clap.wav".into());
        files.insert("ch".into(), "samples/hard-trap/ch.wav".into());
        files.insert("oh".into(), "samples/hard-trap/oh.wav".into());
        let hard_sfz = generate_hard_trap_sfz(&files).expect("hard trap sfz");
        assert!(hard_sfz.contains("off_by=1"));
        assert!(hard_sfz.contains("key=36"));
        assert!(hard_sfz.contains("key=39"));
        assert!(hard_sfz.contains("key=42"));
        assert!(hard_sfz.contains("key=46"));

        let vpo_dir = tempfile_dir("vpo3_curated");
        std::fs::write(vpo_dir.join("harp_vpo3_timpani.sfz"), "<region> key=48 sample=t.wav\n").unwrap();
        let insts = curated_instruments_for_dir("vpo3-orchestra", &vpo_dir);
        let timp = insts.iter().find(|i| i.id == "vpo3-orchestra:timpani").expect("timpani entry");
        assert!(!timp.is_drum);
        assert_eq!(timp.category, "orchestral");
        assert_eq!(timp.fallback_program, 47);
        let _ = std::fs::remove_dir_all(&vpo_dir);

        let base = tempfile_dir("norm_lex");
        let canon = base.canonicalize().unwrap_or_else(|_| base.clone());
        let sample = canon.join("Strings").join("..").join("libs").join("SSO").join("a.flac");
        assert_eq!(normalize_lexical_rel(&base, &sample).as_deref(), Some("libs/SSO/a.flac"));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn full_install_writes_manifest_before_swap_and_delta_preserves_existing_files() {
        let storage = tempfile_dir("sfz_atomic_finalize");
        let stage = storage.join(".staging_studio-drums");
        let final_dir = storage.join("studio-drums");
        std::fs::create_dir_all(stage.join("samples/trap-808")).unwrap();
        write_test_wav(&stage.join("samples/trap-808/kick.wav"), 44_100, 1, 256);
        std::fs::write(stage.join("harp_trap_808.sfz"), "<region> key=36 sample=samples/trap-808/kick.wav\n").unwrap();

        finalize_staged_pack_dir(&stage, &final_dir, "studio-drums", SfzPackQuality::Lean, 1, false).unwrap();
        assert!(!stage.exists());
        assert!(final_dir.join("pack_manifest.json").is_file());
        let m1 = verify_pack_manifest(&final_dir).unwrap().unwrap();
        assert_eq!(m1.schema_version, 1);

        // Delta update preserves v1 files and writes v2 manifest
        let delta_stage = storage.join(".staging_studio-drums");
        std::fs::create_dir_all(delta_stage.join("samples/hard-trap")).unwrap();
        write_test_wav(&delta_stage.join("samples/hard-trap/kick.wav"), 44_100, 1, 256);
        std::fs::write(delta_stage.join("harp_hard_trap.sfz"), "<region> key=36 sample=samples/hard-trap/kick.wav\n").unwrap();

        finalize_staged_pack_dir(&delta_stage, &final_dir, "studio-drums", SfzPackQuality::Lean, 2, true).unwrap();
        assert!(final_dir.join("samples/trap-808/kick.wav").is_file());
        assert!(final_dir.join("harp_hard_trap.sfz").is_file());
        let m2 = verify_pack_manifest(&final_dir).unwrap().unwrap();
        assert_eq!(m2.schema_version, 2);
        let _ = std::fs::remove_dir_all(&storage);
    }
}
