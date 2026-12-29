//! Portable folder-based Project Save & Load (`project.json` + `audio/`).
//! Copies referenced `.wav` clips (mic takes & FX samples) into `<project>/audio/`
//! and stores relative paths inside `project.json` so projects can be moved or shared freely.

use crate::audio::{
    automation::AutomationLane,
    clips::{
        compute_waveform_peaks, effective_tempo_rate, load_wav_mono, resolve_stretch_params,
    },
    fx::FxParams,
    sequencer::ControlEventKind,
    stretch_cache::{prune_disk_cache, StretchKey, CACHE_DIR_NAME},
    AudioEngine,
};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub const PROJECT_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectControlEvent {
    pub beat: f64,
    pub kind: ControlEventKind,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectTrackNote {
    pub id: String,
    pub pitch: u8,
    pub start_beat: f64,
    pub duration_beats: f64,
    pub velocity: u8,
    pub label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectSectionMarker {
    pub id: String,
    pub name: String,
    pub beat: f64,
    pub color: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectMidiClip {
    pub id: String,
    pub name: String,
    pub start_beat: f64,
    pub length_beats: f64,
    pub loop_length_beats: f64,
    #[serde(default)]
    pub offset_beats: f64,
    #[serde(default)]
    pub fade_in_beats: f64,
    #[serde(default)]
    pub fade_out_beats: f64,
    #[serde(default)]
    pub notes: Vec<ProjectTrackNote>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectAudioClip {
    pub id: String,
    #[serde(default)]
    pub track_id: Option<String>,
    pub name: String,
    pub file_path: String,
    pub sample_rate: u32,
    pub total_duration_secs: f64,
    pub start_beat: f64,
    pub trim_start_secs: f64,
    pub duration_secs: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loop_total_secs: Option<f64>,
    #[serde(default)]
    pub loop_phase_offset_secs: f64,
    #[serde(default)]
    pub fade_in_secs: f64,
    #[serde(default)]
    pub fade_out_secs: f64,
    #[serde(default)]
    pub peaks: Vec<f32>,
    #[serde(default)]
    pub original_bpm: Option<f32>,
    #[serde(default)]
    pub sync_to_bpm: bool,
    #[serde(default)]
    pub pitch_semitones: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stem_kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_downbeat_sec: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectMicSettings {
    #[serde(default)]
    pub armed: bool,
    #[serde(default)]
    pub monitor: bool,
    #[serde(default = "default_true")]
    pub count_in: bool,
    #[serde(default = "default_gain")]
    pub gain: f32,
    #[serde(default)]
    pub input_device: Option<String>,
    #[serde(default)]
    pub latency_offset_ms: f64,
}

fn default_true() -> bool {
    true
}
fn default_gain() -> f32 {
    100.0
}
fn default_master_volume() -> f32 {
    88.0
}
fn default_loop_end_beat() -> f64 {
    16.0
}
fn default_schema_version() -> u32 {
    PROJECT_SCHEMA_VERSION
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectHybridStemSnapshot {
    pub volume: f32,
    #[serde(default)]
    pub pan: f32,
    #[serde(default)]
    pub hall_send: f32,
    #[serde(default)]
    pub sidechain_duck: f32,
    #[serde(default)]
    pub fx: FxParams,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectTrack {
    pub id: String,
    pub name: String,
    pub preset: String,
    pub instrument_id: String,
    #[serde(default)]
    pub sfz_instrument_id: Option<String>,
    #[serde(default)]
    pub sidechain_duck: f32,
    #[serde(default)]
    pub hall_send: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hybrid_source_mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hybrid_match_score: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hybrid_inactive_snapshot: Option<ProjectHybridStemSnapshot>,
    pub midi_channel: u8,
    pub color: String,
    #[serde(default)]
    pub muted: bool,
    #[serde(default)]
    pub solo: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub muted_drum_pitches: Vec<u8>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub solo_drum_pitches: Vec<u8>,
    pub volume: f32,
    #[serde(default)]
    pub pan: f32,
    pub octave: i32,
    #[serde(default)]
    pub strum_enabled: bool,
    #[serde(default)]
    pub one_key_chords: bool,
    #[serde(default = "default_chord_mode")]
    pub chord_mode: String,
    #[serde(default)]
    pub notes: Vec<ProjectTrackNote>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub midi_clips: Vec<ProjectMidiClip>,
    #[serde(default)]
    pub control_events: Vec<ProjectControlEvent>,
    #[serde(default)]
    pub audio_clips: Vec<ProjectAudioClip>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub automation_lanes: Vec<AutomationLane>,
    #[serde(default)]
    pub fx: FxParams,
    pub mic: ProjectMicSettings,
}

fn default_chord_mode() -> String {
    "auto".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectFile {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    pub name: String,
    pub bpm: f32,
    #[serde(default)]
    pub musical_key: Option<String>,
    #[serde(default = "default_master_volume")]
    pub master_volume: f32,
    #[serde(default)]
    pub loop_enabled: bool,
    #[serde(default)]
    pub loop_start_beat: f64,
    #[serde(default = "default_loop_end_beat")]
    pub loop_end_beat: f64,
    #[serde(default)]
    pub default_selected_track_id: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub markers: Vec<ProjectSectionMarker>,
    pub tracks: Vec<ProjectTrack>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectSaveResult {
    pub folder_path: String,
    pub project_json_path: String,
    pub copied_audio_files: usize,
    pub pruned_cache_files: usize,
    pub project_name: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectLoadResult {
    pub folder_path: String,
    pub project: ProjectFile,
    pub missing_audio_files: Vec<String>,
    pub preloaded_cache_hits: usize,
}

fn safe_audio_filename(src: &Path, fallback_id: &str) -> (String, &'static str) {
    let ext = match src
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("flac") => "flac",
        Some("ogg") => "ogg",
        _ => "wav",
    };
    let stem = src
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(fallback_id);
    let cleaned: String = stem
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches('_');
    let base = if trimmed.is_empty() {
        fallback_id
    } else {
        trimmed
    };
    (format!("{base}.{ext}"), ext)
}

/// Collects deduplicated `(StretchKey, tempo_rate, pitch_semitones)` for every audio clip in
/// `project` that requires pitch-preserving time-stretching or pitch-shifting at `project.bpm`.
/// Keyed by canonical source path so split/cloned clips share one `.cache/*.wav` render.
fn collect_active_stretch_items(
    project: &ProjectFile,
    project_dir: &Path,
) -> Vec<(StretchKey, f64, f32)> {
    let mut items = Vec::new();
    let mut seen = HashSet::new();
    for track in &project.tracks {
        for clip in &track.audio_clips {
            let tempo_rate =
                effective_tempo_rate(clip.original_bpm, clip.sync_to_bpm, project.bpm);
            let (_, _, needs_dsp) = resolve_stretch_params(tempo_rate, clip.pitch_semitones);
            if needs_dsp {
                let raw_path = PathBuf::from(&clip.file_path);
                let resolved = if raw_path.is_absolute() {
                    raw_path
                } else {
                    project_dir.join(&raw_path)
                };
                let key = StretchKey::from_source_path(&resolved, tempo_rate, clip.pitch_semitones);
                if seen.insert(key.clone()) {
                    items.push((key, tempo_rate, clip.pitch_semitones));
                }
            }
        }
    }
    items
}

/// Saves a Project Harp folder (`<folder>/project.json` + `<folder>/audio/*.wav`),
/// binds/persists `StretchCache` to `<folder>/.cache/`, and prunes orphaned `.wav`/`.tmp` cache files.
pub fn save_project_folder(
    folder_path: &Path,
    mut project: ProjectFile,
    engine: Option<&AudioEngine>,
) -> Result<ProjectSaveResult, String> {
    let audio_dir = folder_path.join("audio");
    std::fs::create_dir_all(&audio_dir)
        .map_err(|e| format!("Failed to create project audio folder: {e}"))?;

    project.schema_version = PROJECT_SCHEMA_VERSION;
    if project.name.trim().is_empty() {
        project.name = folder_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("Untitled Beat")
            .to_string();
    }

    // Track already-copied source files so multiple clips referencing the same audio share one file.
    let mut copied_map: HashMap<PathBuf, String> = HashMap::new();
    let mut rel_to_src: HashMap<String, PathBuf> = HashMap::new();
    let mut used_names: HashMap<String, usize> = HashMap::new();
    let mut referenced_audio_names: HashSet<String> = HashSet::new();
    let mut copied_audio_files = 0usize;

    for track in &mut project.tracks {
        for clip in &mut track.audio_clips {
            let src_raw = PathBuf::from(&clip.file_path);
            let src = if src_raw.is_absolute() {
                src_raw
            } else {
                folder_path.join(&src_raw)
            };

            if !src.is_file() {
                continue;
            }

            let canon_src = std::fs::canonicalize(&src).unwrap_or_else(|_| src.clone());
            if let Some(rel_path) = copied_map.get(&canon_src) {
                clip.file_path = rel_path.clone();
                continue;
            }

            let (base_name, ext) = safe_audio_filename(&src, &clip.id);
            let count = used_names.entry(base_name.clone()).or_insert(0);
            let final_name = if *count == 0 {
                *count = 1;
                base_name
            } else {
                let suffix = format!(".{ext}");
                let stem = base_name.trim_end_matches(&suffix);
                let unique = format!("{stem}_{}.{ext}", *count);
                *count += 1;
                unique
            };

            let dest = audio_dir.join(&final_name);
            let same_file = std::fs::canonicalize(&dest)
                .map(|c| c == canon_src)
                .unwrap_or(false);

            if !same_file {
                std::fs::copy(&src, &dest)
                    .map_err(|e| format!("Failed copying audio clip {}: {e}", final_name))?;
                copied_audio_files += 1;
            }

            referenced_audio_names.insert(final_name.clone());
            let rel_path = format!("audio/{final_name}");
            copied_map.insert(canon_src.clone(), rel_path.clone());
            rel_to_src.insert(rel_path.clone(), canon_src);
            clip.file_path = rel_path;
        }
    }

    let json_path = folder_path.join("project.json");
    let tmp_path = folder_path.join("project.json.tmp");
    let json_bytes = serde_json::to_vec_pretty(&project)
        .map_err(|e| format!("Failed serializing project.json: {e}"))?;

    std::fs::write(&tmp_path, json_bytes)
        .map_err(|e| format!("Failed writing temporary project.json: {e}"))?;
    std::fs::rename(&tmp_path, &json_path)
        .map_err(|e| format!("Failed finalizing project.json: {e}"))?;

    // Prune orphaned audio files in `<project>/audio/` that are no longer referenced by any clip.
    if let Ok(entries) = std::fs::read_dir(&audio_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let lower = name.to_ascii_lowercase();
            let is_audio = lower.ends_with(".wav")
                || lower.ends_with(".flac")
                || lower.ends_with(".ogg")
                || lower.ends_with(".tmp");
            if is_audio && !referenced_audio_names.contains(name) {
                let _ = std::fs::remove_file(&path);
            }
        }
    }

    // Bind StretchCache to `<folder>/.cache/`, flush any active RAM-stretched stems to disk,
    // and prune orphaned `.wav` / `.tmp` files that no longer match active clips & BPM/pitch.
    let active_items = collect_active_stretch_items(&project, folder_path);
    let mut persist_pairs: Vec<(StretchKey, Option<StretchKey>)> = Vec::new();
    for track in &project.tracks {
        for clip in &track.audio_clips {
            let tempo_rate =
                effective_tempo_rate(clip.original_bpm, clip.sync_to_bpm, project.bpm);
            let (_, _, needs_dsp) = resolve_stretch_params(tempo_rate, clip.pitch_semitones);
            if !needs_dsp {
                continue;
            }
            let raw_path = PathBuf::from(&clip.file_path);
            let dest_path = if raw_path.is_absolute() {
                raw_path
            } else {
                folder_path.join(&raw_path)
            };
            let dest_key =
                StretchKey::from_source_path(&dest_path, tempo_rate, clip.pitch_semitones);
            let alias_key = rel_to_src
                .get(&clip.file_path)
                .map(|src_path| {
                    StretchKey::from_source_path(src_path, tempo_rate, clip.pitch_semitones)
                })
                .filter(|k| k != &dest_key);
            persist_pairs.push((dest_key, alias_key));
        }
    }
    let active_keys: Vec<StretchKey> = active_items.iter().map(|(k, _, _)| k.clone()).collect();
    if let Some(eng) = engine {
        eng.set_project_dir(Some(folder_path));
        eng.stretch_cache()
            .persist_ram_entries_with_aliases(&persist_pairs);
    }

    let active_filenames: HashSet<String> = active_keys
        .iter()
        .map(|k| k.cache_filename())
        .collect();
    let pruned_cache_files = prune_disk_cache(&folder_path.join(CACHE_DIR_NAME), &active_filenames);

    Ok(ProjectSaveResult {
        folder_path: folder_path.to_string_lossy().to_string(),
        project_json_path: json_path.to_string_lossy().to_string(),
        copied_audio_files,
        pruned_cache_files,
        project_name: project.name,
    })
}

/// Loads a Project Harp folder (`<folder>/project.json` + `<folder>/audio/*.wav`),
/// resolving all clip paths to absolute paths and warming `AudioEngine`'s clip cache
/// and `.cache/` stretched stems in parallel using `rayon`.
pub fn load_project_folder(
    folder_path: &Path,
    engine: Option<&AudioEngine>,
) -> Result<ProjectLoadResult, String> {
    let json_path = if folder_path.is_file()
        && folder_path
            .file_name()
            .and_then(|n| n.to_str())
            .map(|n| n.eq_ignore_ascii_case("project.json"))
            .unwrap_or(false)
    {
        folder_path.to_path_buf()
    } else {
        folder_path.join("project.json")
    };

    let base_dir = json_path
        .parent()
        .ok_or_else(|| "Invalid project folder path.".to_string())?
        .to_path_buf();

    if !json_path.is_file() {
        return Err(format!(
            "No project.json found in {}. Choose a Project Harp project folder.",
            base_dir.display()
        ));
    }

    let raw = std::fs::read_to_string(&json_path)
        .map_err(|e| format!("Failed reading project.json: {e}"))?;
    let mut project: ProjectFile =
        serde_json::from_str(&raw).map_err(|e| format!("Invalid project.json format: {e}"))?;

    let canon_base = std::fs::canonicalize(&base_dir).unwrap_or_else(|_| base_dir.clone());
    let mut missing_audio_files = Vec::new();
    let mut clip_load_targets: Vec<(usize, usize, PathBuf, String)> = Vec::new();

    for (ti, track) in project.tracks.iter_mut().enumerate() {
        for (ci, clip) in track.audio_clips.iter_mut().enumerate() {
            let p = PathBuf::from(&clip.file_path);
            let has_parent_traversal = p
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir));

            if p.is_absolute() || has_parent_traversal {
                missing_audio_files.push(clip.file_path.clone());
                continue;
            }

            let candidate = base_dir.join(&p);
            let safe_resolved = std::fs::canonicalize(&candidate)
                .ok()
                .filter(|canon| canon.starts_with(&canon_base) && canon.is_file());

            if let Some(resolved) = safe_resolved {
                let abs_str = resolved.to_string_lossy().to_string();
                clip.file_path = abs_str.clone();
                clip_load_targets.push((ti, ci, resolved, abs_str));
            } else {
                missing_audio_files.push(clip.file_path.clone());
            }
        }
    }

    // Load source audio WAVs in parallel with rayon
    type LoadedRawClip = (usize, usize, String, Arc<Vec<f32>>, u32);
    let loaded_raw: Vec<LoadedRawClip> = clip_load_targets
        .into_par_iter()
        .filter_map(|(ti, ci, resolved, abs_str)| {
            load_wav_mono(&resolved)
                .ok()
                .map(|(samples, sr)| (ti, ci, abs_str, Arc::new(samples), sr))
        })
        .collect();

    for (ti, ci, abs_str, samples, sr) in loaded_raw {
        let clip = &mut project.tracks[ti].audio_clips[ci];
        if clip.peaks.is_empty() {
            clip.peaks = compute_waveform_peaks(&samples, 96);
        }
        if let Some(eng) = engine {
            eng.cache_clip_samples(abs_str, samples, sr);
        }
    }

    // Prune stale `.tmp` and orphaned `.wav` cache entries on project load, then preload in parallel.
    let stretch_items = collect_active_stretch_items(&project, &base_dir);
    let active_cache_names: HashSet<String> = stretch_items
        .iter()
        .map(|(k, _, _)| k.cache_filename())
        .collect();
    let _ = prune_disk_cache(&base_dir.join(CACHE_DIR_NAME), &active_cache_names);

    let preloaded_cache_hits = if let Some(eng) = engine {
        eng.stretch_cache().clear_ram();
        eng.set_project_dir(Some(&base_dir));
        eng.stretch_cache().preload_from_disk_parallel(stretch_items)
    } else {
        0
    };

    Ok(ProjectLoadResult {
        folder_path: base_dir.to_string_lossy().to_string(),
        project,
        missing_audio_files,
        preloaded_cache_hits,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::write_wav_mono;

    #[test]
    fn save_and_load_project_folder_round_trips_audio_assets() {
        let root = std::env::temp_dir().join("project_harp_test_project_io");
        let _ = std::fs::remove_dir_all(&root);
        let src_dir = root.join("source");
        let proj_dir = root.join("MyFirstBeat");
        std::fs::create_dir_all(&src_dir).unwrap();

        let src_wav = src_dir.join("vocal_take.wav");
        let samples = vec![0.25f32; 4800];
        write_wav_mono(&src_wav, &samples, 48_000).unwrap();

        let project = ProjectFile {
            schema_version: 1,
            name: "MyFirstBeat".to_string(),
            bpm: 128.0,
            musical_key: Some("A Minor".to_string()),
            master_volume: 92.0,
            loop_enabled: true,
            loop_start_beat: 0.0,
            loop_end_beat: 16.0,
            default_selected_track_id: None,
            markers: vec![],
            tracks: vec![ProjectTrack {
                id: "track-mic-1".to_string(),
                name: "Vocals".to_string(),
                preset: "mic".to_string(),
                instrument_id: "gm-piano-grand".to_string(),
                sfz_instrument_id: None,
                sidechain_duck: 0.0,
                hall_send: 0.0,
                hybrid_source_mode: None,
                hybrid_match_score: None,
                hybrid_inactive_snapshot: None,
                midi_channel: 2,
                color: "#FB7185".to_string(),
                muted: false,
                solo: false,
                muted_drum_pitches: vec![],
                solo_drum_pitches: vec![],
                volume: 85.0,
                pan: -25.0,
                octave: 4,
                strum_enabled: false,
                one_key_chords: false,
                chord_mode: "auto".to_string(),
                notes: vec![],
                midi_clips: vec![],
                control_events: vec![],
                audio_clips: vec![ProjectAudioClip {
                    id: "clip-1".to_string(),
                    track_id: Some("track-mic-1".to_string()),
                    name: "vocal_take".to_string(),
                    file_path: src_wav.to_string_lossy().to_string(),
                    sample_rate: 48_000,
                    total_duration_secs: 0.1,
                    start_beat: 2.0,
                    trim_start_secs: 0.0,
                    duration_secs: 0.1,
                    loop_total_secs: None,
                    loop_phase_offset_secs: 0.0,
                    fade_in_secs: 0.0,
                    fade_out_secs: 0.0,
                    peaks: vec![],
                    original_bpm: Some(110.0),
                    sync_to_bpm: true,
                    pitch_semitones: 3.0,
                    stem_kind: None,
                    first_downbeat_sec: None,
                }],
                automation_lanes: vec![],
                fx: FxParams::default(),
                mic: ProjectMicSettings {
                    armed: false,
                    monitor: false,
                    count_in: true,
                    gain: 100.0,
                    input_device: None,
                    latency_offset_ms: 0.0,
                },
            }],
        };

        let saved = save_project_folder(&proj_dir, project, None).unwrap();
        assert_eq!(saved.copied_audio_files, 1);
        assert!(proj_dir.join("project.json").is_file());
        assert!(proj_dir.join("audio").join("vocal_take.wav").is_file());

        // Verify project.json stores a portable relative path
        let raw_json = std::fs::read_to_string(proj_dir.join("project.json")).unwrap();
        assert!(raw_json.contains("\"audio/vocal_take.wav\""));

        // Remove original source file to prove the saved project is 100% self-contained
        let _ = std::fs::remove_file(&src_wav);

        let loaded = load_project_folder(&proj_dir, None).unwrap();
        assert!(loaded.missing_audio_files.is_empty());
        assert_eq!(loaded.project.bpm, 128.0);
        assert_eq!(loaded.project.musical_key.as_deref(), Some("A Minor"));
        assert_eq!(loaded.project.master_volume, 92.0);
        assert_eq!(loaded.project.tracks[0].pan, -25.0);
        assert!(!loaded.project.tracks[0].audio_clips[0].peaks.is_empty());
        assert!(Path::new(&loaded.project.tracks[0].audio_clips[0].file_path).is_file());
        assert_eq!(loaded.project.tracks[0].audio_clips[0].original_bpm, Some(110.0));
        assert!(loaded.project.tracks[0].audio_clips[0].sync_to_bpm);
        assert_eq!(loaded.project.tracks[0].audio_clips[0].pitch_semitones, 3.0);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn bundled_starter_templates_match_project_schema() {
        let templates_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("src")
            .join("templates");

        let specs = [
            ("lofi-chill.project.json", 80.0f32, 3usize),
            ("hip-hop-beat.project.json", 92.0f32, 3usize),
            ("garage-rock.project.json", 124.0f32, 3usize),
        ];

        for (file_name, expected_bpm, expected_tracks) in specs {
            let path = templates_dir.join(file_name);
            let raw = std::fs::read_to_string(&path)
                .unwrap_or_else(|e| panic!("failed reading template {}: {e}", path.display()));
            let parsed: ProjectFile = serde_json::from_str(&raw)
                .unwrap_or_else(|e| panic!("template {} failed ProjectFile schema: {e}", file_name));

            assert_eq!(parsed.schema_version, PROJECT_SCHEMA_VERSION);
            assert_eq!(parsed.bpm, expected_bpm, "unexpected BPM in {file_name}");
            assert!(parsed.loop_enabled, "{file_name} should enable 4-bar loop");
            assert_eq!(parsed.loop_start_beat, 0.0);
            assert_eq!(parsed.loop_end_beat, 16.0);
            assert_eq!(parsed.tracks.len(), expected_tracks);
            assert!(
                parsed.default_selected_track_id.is_some(),
                "{file_name} should specify a default lead/melody track"
            );

            for track in &parsed.tracks {
                assert!(
                    !track.notes.is_empty(),
                    "track {} in {file_name} should have notes",
                    track.name
                );
                for n in &track.notes {
                    assert!(
                        n.start_beat >= 0.0 && n.start_beat < 16.0,
                        "note {} in {file_name} out of 4-bar bounds: {}",
                        n.id,
                        n.start_beat
                    );
                }
            }
        }

        // Spot-check required Phase 4 FX presets on each template
        let lofi: ProjectFile = serde_json::from_str(
            &std::fs::read_to_string(templates_dir.join("lofi-chill.project.json")).unwrap(),
        )
        .unwrap();
        let lofi_piano = lofi.tracks.iter().find(|t| t.preset == "piano").unwrap();
        assert!(lofi_piano.fx.reverb_enabled);
        assert!(lofi_piano.fx.eq_enabled);
        assert!(lofi_piano.fx.eq_treble < 50);

        let hiphop: ProjectFile = serde_json::from_str(
            &std::fs::read_to_string(templates_dir.join("hip-hop-beat.project.json")).unwrap(),
        )
        .unwrap();
        let hiphop_drums = hiphop.tracks.iter().find(|t| t.preset == "drums").unwrap();
        assert!(hiphop_drums.fx.comp_enabled);

        let rock: ProjectFile = serde_json::from_str(
            &std::fs::read_to_string(templates_dir.join("garage-rock.project.json")).unwrap(),
        )
        .unwrap();
        let rock_guitar = rock.tracks.iter().find(|t| t.preset == "guitar").unwrap();
        assert!(rock_guitar.fx.amp_enabled);
        assert!(rock_guitar.strum_enabled);
    }

    #[test]
    fn save_prunes_orphaned_cache_and_load_preloads_in_parallel() {
        use crate::audio::stretch_cache::{write_cached_wav_f32_atomic, StretchCache};

        let root = std::env::temp_dir().join("project_harp_test_project_cache_lifecycle");
        let _ = std::fs::remove_dir_all(&root);
        let proj_dir = root.join("CachedBeat");
        let cache_dir = proj_dir.join(CACHE_DIR_NAME);
        std::fs::create_dir_all(&cache_dir).unwrap();

        let src_wav = root.join("stem_drums.wav");
        write_wav_mono(&src_wav, &vec![0.3f32; 4800], 48_000).unwrap();

        // Pre-seed `<proj>/audio/stem_drums.wav` so its canonical path matches post-save.
        let saved_audio_wav = proj_dir.join("audio").join("stem_drums.wav");
        std::fs::create_dir_all(proj_dir.join("audio")).unwrap();
        std::fs::copy(&src_wav, &saved_audio_wav).unwrap();

        // Active split/cloned clips sharing one source file: original 100 BPM -> project 125 BPM (tempo_rate = 1.25, pitch = 0)
        let active_key = StretchKey::from_source_path(&saved_audio_wav, 1.25, 0.0);
        let active_cache_file = active_key.cache_filename();
        write_cached_wav_f32_atomic(&cache_dir, &active_cache_file, &[0.2, -0.2, 0.4], 48_000)
            .unwrap();
        // Orphaned cache files that must be pruned on save
        write_cached_wav_f32_atomic(&cache_dir, "stale_orphan.wav", &[0.1, 0.1], 48_000).unwrap();
        std::fs::write(cache_dir.join("aborted.wav.99-0.tmp"), b"incomplete").unwrap();

        let project = ProjectFile {
            schema_version: 1,
            name: "CachedBeat".to_string(),
            bpm: 125.0,
            musical_key: None,
            master_volume: 88.0,
            loop_enabled: false,
            loop_start_beat: 0.0,
            loop_end_beat: 16.0,
            default_selected_track_id: None,
            markers: vec![],
            tracks: vec![ProjectTrack {
                id: "track-1".to_string(),
                name: "Drums".to_string(),
                preset: "drums".to_string(),
                instrument_id: "gm-drums-standard".to_string(),
                sfz_instrument_id: None,
                sidechain_duck: 0.0,
                hall_send: 0.0,
                hybrid_source_mode: None,
                hybrid_match_score: None,
                hybrid_inactive_snapshot: None,
                midi_channel: 9,
                color: "#F97316".to_string(),
                muted: false,
                solo: false,
                muted_drum_pitches: vec![],
                solo_drum_pitches: vec![],
                volume: 85.0,
                pan: 0.0,
                octave: 4,
                strum_enabled: false,
                one_key_chords: false,
                chord_mode: "auto".to_string(),
                notes: vec![],
                midi_clips: vec![],
                control_events: vec![],
                audio_clips: vec![
                    ProjectAudioClip {
                        id: "clip-stem-1".to_string(),
                        track_id: Some("track-1".to_string()),
                        name: "Drums Stem".to_string(),
                        file_path: src_wav.to_string_lossy().to_string(),
                        sample_rate: 48_000,
                        total_duration_secs: 0.1,
                        start_beat: 0.0,
                        trim_start_secs: 0.0,
                        duration_secs: 0.05,
                        loop_total_secs: None,
                        loop_phase_offset_secs: 0.0,
                        fade_in_secs: 0.0,
                        fade_out_secs: 0.0,
                        peaks: vec![],
                        original_bpm: Some(100.0),
                        sync_to_bpm: true,
                        pitch_semitones: 0.0,
                        stem_kind: Some("drums".to_string()),
                        first_downbeat_sec: Some(0.05),
                    },
                    ProjectAudioClip {
                        id: "clip-stem-2-split".to_string(),
                        track_id: Some("track-1".to_string()),
                        name: "Drums Stem (Split)".to_string(),
                        file_path: src_wav.to_string_lossy().to_string(),
                        sample_rate: 48_000,
                        total_duration_secs: 0.1,
                        start_beat: 4.0,
                        trim_start_secs: 0.05,
                        duration_secs: 0.05,
                        loop_total_secs: None,
                        loop_phase_offset_secs: 0.0,
                        fade_in_secs: 0.0,
                        fade_out_secs: 0.0,
                        peaks: vec![],
                        original_bpm: Some(100.0),
                        sync_to_bpm: true,
                        pitch_semitones: 0.0,
                        stem_kind: Some("drums".to_string()),
                        first_downbeat_sec: Some(0.05),
                    },
                ],
                automation_lanes: vec![],
                fx: FxParams::default(),
                mic: ProjectMicSettings {
                    armed: false,
                    monitor: false,
                    count_in: true,
                    gain: 100.0,
                    input_device: None,
                    latency_offset_ms: 0.0,
                },
            }],
        };

        // Plant an orphaned audio file in <project>/audio/ and verify save prunes it.
        let orphan_audio = proj_dir.join("audio").join("deleted_stem.flac");
        std::fs::write(&orphan_audio, b"unused").unwrap();

        let saved = save_project_folder(&proj_dir, project, None).unwrap();
        assert_eq!(saved.pruned_cache_files, 2);
        assert!(cache_dir.join(&active_cache_file).is_file());
        assert!(!cache_dir.join("stale_orphan.wav").exists());
        assert!(!cache_dir.join("aborted.wav.99-0.tmp").exists());
        assert!(!orphan_audio.exists(), "unreferenced audio file in project/audio/ should be pruned");

        // Verify rayon parallel preload deduplicates both split clips into 1 cache hit from `<project>/.cache/`
        let loaded = load_project_folder(&proj_dir, None).unwrap();
        let cache = StretchCache::new();
        cache.set_project_dir(Some(&proj_dir));
        let items = collect_active_stretch_items(&loaded.project, &proj_dir);
        assert_eq!(items.len(), 1, "two split clips sharing one file must deduplicate to 1 StretchKey");
        assert_eq!(cache.preload_from_disk_parallel(items), 1);
        let hit = cache.get_ram(&active_key).expect("expected RAM cache hit after preload");
        let expected = [0.2f32, -0.2, 0.4];
        assert_eq!(hit.samples.len(), expected.len());
        for (&a, &b) in hit.samples.iter().zip(expected.iter()) {
            assert!((a - b).abs() <= 1e-4, "16-bit PCM tolerance exceeded: {a} vs {b}");
        }

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn load_project_rejects_path_traversal_and_absolute_clip_paths() {
        let root = std::env::temp_dir().join(format!(
            "project_harp_traversal_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let proj_dir = root.join("proj");
        std::fs::create_dir_all(&proj_dir).unwrap();

        let outside_wav = root.join("secret.wav");
        write_wav_mono(&outside_wav, &[0.1, -0.1, 0.2], 48_000).unwrap();

        let project = ProjectFile {
            schema_version: 1,
            name: "Traversal Test".to_string(),
            bpm: 120.0,
            master_volume: 100.0,
            loop_enabled: false,
            loop_start_beat: 0.0,
            loop_end_beat: 16.0,
            musical_key: None,
            default_selected_track_id: None,
            markers: vec![],
            tracks: vec![ProjectTrack {
                id: "track-1".to_string(),
                name: "Vocals".to_string(),
                preset: "mic".to_string(),
                color: "#F43F5E".to_string(),
                instrument_id: "gm-piano-grand".to_string(),
                sfz_instrument_id: None,
                sidechain_duck: 0.0,
                hall_send: 0.0,
                hybrid_source_mode: None,
                hybrid_match_score: None,
                hybrid_inactive_snapshot: None,
                midi_channel: 0,
                muted: false,
                solo: false,
                muted_drum_pitches: vec![],
                solo_drum_pitches: vec![],
                volume: 85.0,
                pan: 0.0,
                octave: 4,
                strum_enabled: false,
                one_key_chords: false,
                chord_mode: "auto".to_string(),
                notes: vec![],
                midi_clips: vec![],
                control_events: vec![],
                audio_clips: vec![
                    ProjectAudioClip {
                        id: "clip-dotdot".to_string(),
                        track_id: Some("track-1".to_string()),
                        name: "DotDot".to_string(),
                        file_path: "../secret.wav".to_string(),
                        sample_rate: 48_000,
                        total_duration_secs: 0.1,
                        start_beat: 0.0,
                        trim_start_secs: 0.0,
                        duration_secs: 0.1,
                        loop_total_secs: None,
                        loop_phase_offset_secs: 0.0,
                        fade_in_secs: 0.0,
                        fade_out_secs: 0.0,
                        peaks: vec![],
                        original_bpm: None,
                        sync_to_bpm: false,
                        pitch_semitones: 0.0,
                        stem_kind: None,
                        first_downbeat_sec: None,
                    },
                    ProjectAudioClip {
                        id: "clip-abs".to_string(),
                        track_id: Some("track-1".to_string()),
                        name: "Absolute".to_string(),
                        file_path: outside_wav.to_string_lossy().to_string(),
                        sample_rate: 48_000,
                        total_duration_secs: 0.1,
                        start_beat: 1.0,
                        trim_start_secs: 0.0,
                        duration_secs: 0.1,
                        loop_total_secs: None,
                        loop_phase_offset_secs: 0.0,
                        fade_in_secs: 0.0,
                        fade_out_secs: 0.0,
                        peaks: vec![],
                        original_bpm: None,
                        sync_to_bpm: false,
                        pitch_semitones: 0.0,
                        stem_kind: None,
                        first_downbeat_sec: None,
                    },
                ],
                automation_lanes: vec![],
                fx: FxParams::default(),
                mic: ProjectMicSettings {
                    armed: false,
                    monitor: false,
                    count_in: true,
                    gain: 100.0,
                    input_device: None,
                    latency_offset_ms: 0.0,
                },
            }],
        };

        let json = serde_json::to_string_pretty(&project).unwrap();
        std::fs::write(proj_dir.join("project.json"), json).unwrap();

        let loaded = load_project_folder(&proj_dir, None).unwrap();
        assert_eq!(loaded.missing_audio_files.len(), 2);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn legacy_project_json_without_control_events_deserializes_cleanly() {
        let json = r##"{
            "schemaVersion": 1,
            "name": "Legacy Beat",
            "bpm": 120.0,
            "masterVolume": 88.0,
            "tracks": [{
                "id": "track-1",
                "name": "Piano",
                "preset": "piano",
                "instrumentId": "gm-piano-grand",
                "midiChannel": 0,
                "color": "#38BDF8",
                "volume": 85.0,
                "octave": 4,
                "notes": [],
                "audioClips": [],
                "mic": {}
            }]
        }"##;
        let parsed: ProjectFile = serde_json::from_str(json).expect("legacy project.json should deserialize");
        assert_eq!(parsed.tracks.len(), 1);
        assert!(parsed.tracks[0].control_events.is_empty());
    }

    #[test]
    fn project_track_deserializes_legacy_json_without_sfz_or_sidechain_and_roundtrips_new_fields() {
        let legacy = r##"{"id":"t1","name":"Strings","preset":"strings","instrumentId":"gm-strings-ensemble","midiChannel":2,"color":"#F472B6","volume":85,"octave":4,"mic":{}}"##;
        let parsed: ProjectTrack = serde_json::from_str(legacy).expect("legacy ok");
        assert_eq!(parsed.sfz_instrument_id, None);
        assert_eq!(parsed.sidechain_duck, 0.0);

        let mut upgraded = parsed;
        upgraded.sfz_instrument_id = Some("vsco2-orchestra:strings-spiccato".into());
        upgraded.sidechain_duck = 28.0;
        let json = serde_json::to_string(&upgraded).unwrap();
        let rt: ProjectTrack = serde_json::from_str(&json).unwrap();
        assert_eq!(
            rt.sfz_instrument_id.as_deref(),
            Some("vsco2-orchestra:strings-spiccato")
        );
        assert!((rt.sidechain_duck - 28.0).abs() < 1e-4);
    }

    #[test]
    fn project_audio_clip_roundtrips_hybrid_stem_kind_and_first_downbeat_sec() {
        let json = r#"{
            "id": "clip-1",
            "name": "Song — Guitar",
            "filePath": "audio/guitar.wav",
            "sampleRate": 48000,
            "totalDurationSecs": 177.2,
            "startBeat": 4.0,
            "trimStartSecs": 2.5,
            "durationSecs": 174.7,
            "originalBpm": 130.0427,
            "syncToBpm": true,
            "stemKind": "guitar",
            "firstDownbeatSec": 0.0655
        }"#;
        let parsed: ProjectAudioClip = serde_json::from_str(json).expect("deserialize clip");
        assert_eq!(parsed.stem_kind.as_deref(), Some("guitar"));
        assert!((parsed.first_downbeat_sec.unwrap_or(0.0) - 0.0655).abs() < 1e-6);

        let serialized = serde_json::to_string(&parsed).expect("serialize clip");
        let rt: ProjectAudioClip = serde_json::from_str(&serialized).expect("roundtrip clip");
        assert_eq!(rt.stem_kind.as_deref(), Some("guitar"));
        assert!((rt.first_downbeat_sec.unwrap_or(0.0) - 0.0655).abs() < 1e-6);
    }

    #[test]
    fn smart_hybrid_project_track_roundtrips_mode_score_and_snapshot() {
        let legacy = r##"{"id":"t1","name":"Bass","preset":"bass","instrumentId":"gm-bass-finger","midiChannel":1,"color":"#F97316","volume":78,"octave":3,"mic":{}}"##;
        let parsed: ProjectTrack = serde_json::from_str(legacy).expect("legacy ok");
        assert_eq!(parsed.hybrid_source_mode, None);
        assert_eq!(parsed.hybrid_match_score, None);
        assert_eq!(parsed.hybrid_inactive_snapshot, None);
        assert_eq!(parsed.hall_send, 0.0);

        let mut hybrid = parsed;
        hybrid.hybrid_source_mode = Some("midi".to_string());
        hybrid.hybrid_match_score = Some(88.4);
        hybrid.hall_send = 22.0;
        hybrid.hybrid_inactive_snapshot = Some(ProjectHybridStemSnapshot {
            volume: 85.0,
            pan: 0.0,
            hall_send: 0.0,
            sidechain_duck: 26.0,
            fx: FxParams::default(),
        });
        let json = serde_json::to_string(&hybrid).expect("serialize smart hybrid track");
        let rt: ProjectTrack = serde_json::from_str(&json).expect("deserialize smart hybrid track");
        assert_eq!(rt.hybrid_source_mode.as_deref(), Some("midi"));
        assert!((rt.hybrid_match_score.unwrap_or(0.0) - 88.4).abs() < 1e-4);
        assert!((rt.hall_send - 22.0).abs() < 1e-4);
        let snap = rt.hybrid_inactive_snapshot.expect("snapshot preserved");
        assert!((snap.volume - 85.0).abs() < 1e-4);
        assert_eq!(snap.hall_send, 0.0);
        assert!((snap.sidechain_duck - 26.0).abs() < 1e-4);

        // Legacy snapshot without sidechainDuck defaults cleanly to 0.0
        let legacy_snap: ProjectHybridStemSnapshot =
            serde_json::from_str(r#"{"volume":85,"pan":0,"hallSend":0,"fx":{}}"#)
                .expect("legacy snapshot");
        assert_eq!(legacy_snap.sidechain_duck, 0.0);
    }

    #[test]
    fn project_track_roundtrips_drum_row_mute_solo_and_defaults_legacy() {
        let legacy = r##"{"id":"t-drums","name":"Drums","preset":"drums","instrumentId":"gm-drums-standard","midiChannel":9,"color":"#F59E0B","volume":85,"octave":4,"mic":{}}"##;
        let parsed: ProjectTrack = serde_json::from_str(legacy).expect("legacy drum track ok");
        assert!(parsed.muted_drum_pitches.is_empty());
        assert!(parsed.solo_drum_pitches.is_empty());

        let legacy_reserialized =
            serde_json::to_string(&parsed).expect("serialize empty drum mute/solo");
        assert!(!legacy_reserialized.contains("mutedDrumPitches"));
        assert!(!legacy_reserialized.contains("soloDrumPitches"));

        let mut upgraded = parsed;
        upgraded.muted_drum_pitches = vec![42, 46];
        upgraded.solo_drum_pitches = vec![36];
        let json = serde_json::to_string(&upgraded).expect("serialize drum mute/solo");
        let rt: ProjectTrack = serde_json::from_str(&json).expect("deserialize drum mute/solo");
        assert_eq!(rt.muted_drum_pitches, vec![42, 46]);
        assert_eq!(rt.solo_drum_pitches, vec![36]);
    }

    #[test]
    fn project_round_trips_markers_midi_clips_and_loads_legacy_json() {
        let root = std::env::temp_dir().join(format!("harp_arrangement_io_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let proj_dir = root.join("ArrangedSong");
        let src_wav = root.join("stem.wav");
        std::fs::create_dir_all(&root).unwrap();
        write_wav_mono(&src_wav, &vec![0.25f32; 4800], 48_000).unwrap();

        let project = ProjectFile {
            schema_version: PROJECT_SCHEMA_VERSION,
            name: "ArrangedSong".to_string(),
            bpm: 120.0,
            musical_key: Some("C Major".to_string()),
            master_volume: 88.0,
            loop_enabled: false,
            loop_start_beat: 0.0,
            loop_end_beat: 16.0,
            default_selected_track_id: None,
            markers: vec![
                ProjectSectionMarker {
                    id: "m-1".into(),
                    name: "Intro".into(),
                    beat: 0.0,
                    color: "#38BDF8".into(),
                },
                ProjectSectionMarker {
                    id: "m-2".into(),
                    name: "Chorus".into(),
                    beat: 16.0,
                    color: "#F97316".into(),
                },
            ],
            tracks: vec![ProjectTrack {
                id: "t-1".into(),
                name: "Synth".into(),
                preset: "piano".into(),
                instrument_id: "gm-piano-grand".into(),
                sfz_instrument_id: None,
                sidechain_duck: 0.0,
                hall_send: 0.0,
                hybrid_source_mode: None,
                hybrid_match_score: None,
                hybrid_inactive_snapshot: None,
                midi_channel: 0,
                color: "#38BDF8".into(),
                muted: false,
                solo: false,
                muted_drum_pitches: vec![],
                solo_drum_pitches: vec![],
                volume: 85.0,
                pan: 0.0,
                octave: 4,
                strum_enabled: false,
                one_key_chords: false,
                chord_mode: "auto".into(),
                notes: vec![],
                midi_clips: vec![ProjectMidiClip {
                    id: "mc-1".into(),
                    name: "Chorus Chords".into(),
                    start_beat: 16.0,
                    length_beats: 16.0,
                    loop_length_beats: 4.0,
                    offset_beats: 0.5,
                    fade_in_beats: 1.0,
                    fade_out_beats: 2.0,
                    notes: vec![ProjectTrackNote {
                        id: "n-1".into(),
                        pitch: 60,
                        start_beat: 0.0,
                        duration_beats: 2.0,
                        velocity: 100,
                        label: "C4".into(),
                    }],
                }],
                control_events: vec![],
                audio_clips: vec![ProjectAudioClip {
                    id: "ac-1".into(),
                    track_id: Some("t-1".into()),
                    name: "Loop".into(),
                    file_path: src_wav.to_string_lossy().to_string(),
                    sample_rate: 48_000,
                    total_duration_secs: 0.1,
                    start_beat: 0.0,
                    trim_start_secs: 0.0,
                    duration_secs: 0.1,
                    loop_total_secs: Some(0.4),
                    loop_phase_offset_secs: 0.02,
                    fade_in_secs: 0.05,
                    fade_out_secs: 0.08,
                    peaks: vec![],
                    original_bpm: None,
                    sync_to_bpm: false,
                    pitch_semitones: 0.0,
                    stem_kind: None,
                    first_downbeat_sec: None,
                }],
                automation_lanes: vec![],
                fx: FxParams::default(),
                mic: ProjectMicSettings {
                    armed: false,
                    monitor: false,
                    count_in: true,
                    gain: 100.0,
                    input_device: None,
                    latency_offset_ms: 0.0,
                },
            }],
        };

        save_project_folder(&proj_dir, project, None).unwrap();
        let loaded = load_project_folder(&proj_dir, None).unwrap();
        assert_eq!(loaded.project.markers.len(), 2);
        assert_eq!(loaded.project.markers[1].name, "Chorus");
        assert_eq!(loaded.project.tracks[0].midi_clips.len(), 1);
        let mc = &loaded.project.tracks[0].midi_clips[0];
        assert!((mc.loop_length_beats - 4.0).abs() < 1e-6);
        assert!((mc.fade_in_beats - 1.0).abs() < 1e-6);
        assert!((mc.fade_out_beats - 2.0).abs() < 1e-6);
        let ac = &loaded.project.tracks[0].audio_clips[0];
        assert_eq!(ac.loop_total_secs, Some(0.4));
        assert!((ac.loop_phase_offset_secs - 0.02).abs() < 1e-6);
        assert!((ac.fade_in_secs - 0.05).abs() < 1e-6);
        assert!((ac.fade_out_secs - 0.08).abs() < 1e-6);

        // Legacy JSON without markers, midiClips, or audio loop/fade fields still loads cleanly
        let legacy_json = r##"{
            "schemaVersion": 1,
            "name": "Legacy",
            "bpm": 120.0,
            "tracks": [{
                "id": "t1",
                "name": "Piano",
                "preset": "piano",
                "instrumentId": "gm-piano-grand",
                "midiChannel": 0,
                "color": "#38BDF8",
                "volume": 85.0,
                "octave": 4,
                "notes": [],
                "audioClips": [{
                    "id": "c1",
                    "name": "Take",
                    "filePath": "audio/take.wav",
                    "sampleRate": 48000,
                    "totalDurationSecs": 2.0,
                    "startBeat": 0.0,
                    "trimStartSecs": 0.0,
                    "durationSecs": 2.0
                }],
                "mic": {}
            }]
        }"##;
        let parsed: ProjectFile = serde_json::from_str(legacy_json).expect("legacy loads");
        assert!(parsed.markers.is_empty());
        assert!(parsed.tracks[0].midi_clips.is_empty());
        assert_eq!(parsed.tracks[0].audio_clips[0].loop_total_secs, None);
        assert_eq!(parsed.tracks[0].audio_clips[0].fade_in_secs, 0.0);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn legacy_project_json_without_automation_lanes_deserializes_empty() {
        use crate::audio::automation::{AutomationLane, AutomationPoint, AutomationTarget};

        let legacy_json = r##"{
            "schemaVersion": 1,
            "name": "LegacyAuto",
            "bpm": 120.0,
            "tracks": [{
                "id": "t1",
                "name": "Synth",
                "preset": "synth",
                "instrumentId": "gm-synth-lead",
                "midiChannel": 1,
                "color": "#A78BFA",
                "volume": 80.0,
                "octave": 4,
                "notes": [],
                "audioClips": [],
                "mic": {}
            }]
        }"##;

        let mut parsed: ProjectFile =
            serde_json::from_str(legacy_json).expect("legacy JSON without automationLanes loads");
        assert!(parsed.tracks[0].automation_lanes.is_empty());

        // Empty automationLanes must be skipped on serialization
        let serialized_empty = serde_json::to_string(&parsed).unwrap();
        assert!(!serialized_empty.contains("automationLanes"));

        // Round-trip non-empty Volume & FilterCutoff lanes
        parsed.tracks[0].automation_lanes = vec![
            AutomationLane {
                target: AutomationTarget::Volume,
                points: vec![
                    AutomationPoint {
                        beat: 0.0,
                        value: 0.0,
                    },
                    AutomationPoint {
                        beat: 8.0,
                        value: 1.0,
                    },
                ],
            },
            AutomationLane {
                target: AutomationTarget::FilterCutoff,
                points: vec![
                    AutomationPoint {
                        beat: 0.0,
                        value: 0.15,
                    },
                    AutomationPoint {
                        beat: 4.0,
                        value: 1.0,
                    },
                ],
            },
        ];
        let json = serde_json::to_string(&parsed).unwrap();
        assert!(json.contains("\"automationLanes\""));
        assert!(json.contains("\"filterCutoff\""));
        let reparsed: ProjectFile = serde_json::from_str(&json).unwrap();
        assert_eq!(reparsed.tracks[0].automation_lanes.len(), 2);
        assert_eq!(
            reparsed.tracks[0].automation_lanes[0].target,
            AutomationTarget::Volume
        );
        assert_eq!(
            reparsed.tracks[0].automation_lanes[1].target,
            AutomationTarget::FilterCutoff
        );
        assert!((reparsed.tracks[0].automation_lanes[1].points[0].value - 0.15).abs() < 1e-6);
    }
}
