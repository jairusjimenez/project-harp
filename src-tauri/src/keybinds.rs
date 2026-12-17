//! Global user keybinds persistence (`keybinds.json` in Tauri's app config directory)
//! plus JSON file export/import helpers.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use tauri::{AppHandle, Manager};

const KEYBINDS_FILENAME: &str = "keybinds.json";
static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Resolves `<app_config_dir>/keybinds.json` across desktop & mobile platforms.
pub fn keybinds_config_path(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app
        .path()
        .app_config_dir()
        .map_err(|e| format!("Failed to resolve app config directory: {e}"))?;
    Ok(dir.join(KEYBINDS_FILENAME))
}

/// Reads a JSON keybinds file if it exists, returning `Ok(None)` when absent.
pub fn load_keybinds_json_from_path(path: &Path) -> Result<Option<String>, String> {
    if !path.is_file() {
        return Ok(None);
    }
    let contents = fs::read_to_string(path)
        .map_err(|e| format!("Failed to read keybinds file {:?}: {e}", path))?;
    // Validate JSON so corrupt files never break frontend hydration
    let _: serde_json::Value = serde_json::from_str(&contents)
        .map_err(|e| format!("Invalid JSON in keybinds file {:?}: {e}", path))?;
    Ok(Some(contents))
}

/// Atomically writes validated JSON to `path` using a temporary sibling file.
pub fn save_keybinds_json_to_path(path: &Path, json: &str) -> Result<(), String> {
    let _: serde_json::Value =
        serde_json::from_str(json).map_err(|e| format!("Invalid keybinds JSON: {e}"))?;

    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create directory {:?}: {e}", parent))?;
    }

    let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp_name = format!(
        ".{}.{}-{}.tmp",
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("keybinds.json"),
        std::process::id(),
        seq
    );
    let tmp_path = path.with_file_name(tmp_name);

    fs::write(&tmp_path, json.as_bytes())
        .map_err(|e| format!("Failed to write temporary keybinds file {:?}: {e}", tmp_path))?;

    // On Windows, fs::rename fails if the destination already exists.
    if let Err(first_err) = fs::rename(&tmp_path, path) {
        if path.exists() {
            let _ = fs::remove_file(path);
            if let Err(second_err) = fs::rename(&tmp_path, path) {
                let _ = fs::remove_file(&tmp_path);
                return Err(format!(
                    "Failed to replace keybinds file {:?}: {second_err}",
                    path
                ));
            }
        } else {
            let _ = fs::remove_file(&tmp_path);
            return Err(format!(
                "Failed to rename keybinds file {:?}: {first_err}",
                path
            ));
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_test_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "project_harp_keybinds_{}_{}_{}",
            tag,
            std::process::id(),
            nanos
        ))
    }

    #[test]
    fn load_returns_none_when_missing() {
        let dir = unique_test_dir("missing");
        let path = dir.join("keybinds.json");
        let loaded = load_keybinds_json_from_path(&path).expect("missing file should be Ok(None)");
        assert!(loaded.is_none());
    }

    #[test]
    fn save_and_overwrite_round_trip_atomically() {
        let dir = unique_test_dir("roundtrip");
        let path = dir.join("nested").join("keybinds.json");

        let v1 = r#"{"version":1,"bindings":{"playPause":{"code":"Space"}}}"#;
        save_keybinds_json_to_path(&path, v1).expect("initial save should succeed");
        let read1 = load_keybinds_json_from_path(&path)
            .expect("read1 should succeed")
            .expect("file should exist");
        assert_eq!(read1, v1);

        let v2 = r#"{"version":1,"bindings":{"playPause":{"code":"KeyP"}}}"#;
        save_keybinds_json_to_path(&path, v2).expect("overwrite save should succeed");
        let read2 = load_keybinds_json_from_path(&path)
            .expect("read2 should succeed")
            .expect("file should exist");
        assert_eq!(read2, v2);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_invalid_json_on_save_and_load() {
        let dir = unique_test_dir("invalid");
        let path = dir.join("keybinds.json");

        let save_err = save_keybinds_json_to_path(&path, "{not valid json");
        assert!(save_err.is_err());

        fs::create_dir_all(&dir).unwrap();
        fs::write(&path, b"{broken").unwrap();
        let load_err = load_keybinds_json_from_path(&path);
        assert!(load_err.is_err());

        let _ = fs::remove_dir_all(&dir);
    }
}
