//! Typed Tauri v2 IPC command handlers connecting the React UI to the Rust AudioEngine
//! and the in-app SoundPack plugin installer.

use crate::audio::{
    analysis::TranscribedNote,
    automation::AutomationLane,
    clips::ScheduledAudioClipInput,
    export::{export_project_to_mp3, ExportResult, MixdownRequest},
    fx::FxParams,
    mic::{
        project_audio_dir, ActiveRecordingInfo, AudioInputDevice, MicEngine, MicMeterSnapshot,
        MicStatus, RecordedAudioClip,
    },
    mixer::MasterMeterSnapshot,
    sequencer::{ScheduledControlEvent, ScheduledMidiFadeRegion, ScheduledNote},
    soundfont::{SoundFontPresetInfo, SoundFontStatus},
    stretch_cache::{AudioCacheStats, ClearAudioCacheResult},
    AudioEngine, TransportSnapshot,
};
use crate::media::{
    delete_fx_library_item, extract_audio_file, import_local_samples, import_url_sample,
    list_fx_library, save_trimmed_clip, ExtractedAudioClip, FxLibraryItem,
};
use crate::midi_import::{
    export_midi_file, humanize_notes_for_track, parse_midi_file, HumanizeStyle,
    MidiExportRequest, MidiExportResult, MidiPostProcessOptions, ParsedMidiFile,
};
use crate::project::{
    load_project_folder, save_project_folder, ProjectFile, ProjectLoadResult, ProjectSaveResult,
};
use crate::sfz_packs::{
    get_pack_storage_info, import_custom_sfz_folder, import_custom_sfz_zip,
    install_sfz_pack_command_impl, list_installed_sfz_instruments_in_dir, list_sfz_packs_in_dir,
    relink_custom_sfz_folder, resolve_pack_storage_dir, resolve_sfz_instrument,
    set_pack_storage_dir, uninstall_sfz_pack, PackStorageInfo, SfzInstrumentEntry, SfzPackItem,
    SfzPackManager, SfzPackQuality,
};
use crate::soundpacks::{
    clear_active_filename, import_local_sf2, install_pack, list_packs_in_dir,
    resolve_pack_filename, soundfonts_dir, validate_sf2_file_full, write_active_filename,
    SoundPackItem, SoundPackManager,
};
use crate::stems::{
    check_song_import_tools, extract_single_stem_midi, install_ai_midi_engine, install_ytdlp,
    start_song_import, AiMidiInstallManager, ExtractStemMidiRequest, ExtractStemMidiResult,
    ImportedSongResult, SongImportManager, SongImportRequest, SongImportToolsStatus,
};
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Manager, State};

fn validate_extension(path: &Path, allowed: &[&str], label: &str) -> Result<(), String> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();
    if allowed.iter().any(|a| *a == ext) {
        Ok(())
    } else {
        Err(format!(
            "Invalid {label} file extension (expected {}).",
            allowed
                .iter()
                .map(|a| format!(".{a}"))
                .collect::<Vec<_>>()
                .join(" or ")
        ))
    }
}

#[tauri::command]
pub fn transport_play(engine: State<'_, AudioEngine>) -> TransportSnapshot {
    engine.play()
}

#[tauri::command]
pub fn transport_pause(engine: State<'_, AudioEngine>) -> TransportSnapshot {
    engine.pause()
}

#[tauri::command]
pub fn transport_stop(engine: State<'_, AudioEngine>) -> TransportSnapshot {
    engine.stop()
}

#[tauri::command]
pub fn transport_seek(beat: f64, engine: State<'_, AudioEngine>) -> TransportSnapshot {
    engine.seek(beat)
}

#[tauri::command]
pub fn transport_set_bpm(bpm: f32, engine: State<'_, AudioEngine>) -> TransportSnapshot {
    engine.set_bpm(bpm)
}

#[tauri::command]
pub fn transport_set_metronome(enabled: bool, engine: State<'_, AudioEngine>) -> TransportSnapshot {
    engine.set_metronome(enabled)
}

#[tauri::command]
pub fn transport_set_loop(
    enabled: bool,
    start_beat: f64,
    end_beat: f64,
    engine: State<'_, AudioEngine>,
) -> TransportSnapshot {
    engine.set_loop(enabled, start_beat, end_beat)
}

#[tauri::command]
pub fn transport_get_snapshot(engine: State<'_, AudioEngine>) -> TransportSnapshot {
    engine.snapshot()
}

#[tauri::command]
pub fn audio_note_on(
    channel: u8,
    note: u8,
    velocity: Option<u8>,
    bank: Option<u16>,
    program: u8,
    is_drum: bool,
    engine: State<'_, AudioEngine>,
) {
    let resolved_bank = bank.unwrap_or(if is_drum { 128 } else { 0 });
    engine.note_on(channel, note, velocity.unwrap_or(105), resolved_bank, program, is_drum);
}

#[tauri::command]
pub fn audio_note_off(channel: u8, note: u8, engine: State<'_, AudioEngine>) {
    engine.note_off(channel, note);
}

#[tauri::command]
pub fn sequencer_sync_notes(notes: Vec<ScheduledNote>, engine: State<'_, AudioEngine>) {
    engine.sync_sequencer_notes(notes);
}

#[tauri::command]
pub fn sequencer_sync_controls(
    controls: Vec<ScheduledControlEvent>,
    engine: State<'_, AudioEngine>,
) {
    engine.sync_sequencer_controls(controls);
}

#[tauri::command]
pub fn sequencer_sync_midi_fades(
    regions: Vec<ScheduledMidiFadeRegion>,
    engine: State<'_, AudioEngine>,
) {
    engine.sync_midi_fade_regions(regions);
}

#[tauri::command]
pub fn audio_list_soundfont_presets(engine: State<'_, AudioEngine>) -> Vec<SoundFontPresetInfo> {
    engine.soundfont_presets()
}

#[tauri::command]
pub fn soundpack_list(
    app: AppHandle,
    engine: State<'_, AudioEngine>,
) -> Result<Vec<SoundPackItem>, String> {
    let dir = soundfonts_dir(&app)?;
    Ok(list_packs_in_dir(&dir, &engine.soundfont_status()))
}

#[tauri::command]
pub async fn soundpack_install(
    pack_id: String,
    app: AppHandle,
    manager: State<'_, SoundPackManager>,
    engine: State<'_, AudioEngine>,
) -> Result<SoundFontStatus, String> {
    install_pack(app, pack_id, &manager, &engine).await
}

#[tauri::command]
pub fn soundpack_cancel(manager: State<'_, SoundPackManager>) {
    manager.request_cancel();
}

#[tauri::command]
pub fn soundpack_activate(
    pack_id: String,
    app: AppHandle,
    engine: State<'_, AudioEngine>,
) -> Result<SoundFontStatus, String> {
    let (display_name, filename) = resolve_pack_filename(&pack_id)?;
    let dir = soundfonts_dir(&app)?;
    let path = dir.join(&filename);
    if !path.is_file() {
        return Err(format!("{display_name} is not installed yet."));
    }
    let status = engine.load_soundfont_path(&path)?;
    write_active_filename(&dir, &filename);
    Ok(status)
}

#[tauri::command]
pub async fn soundpack_import_local(
    file_path: String,
    app: AppHandle,
) -> Result<SoundFontStatus, String> {
    let src_path = PathBuf::from(file_path);
    validate_extension(&src_path, &["sf2"], "SoundFont")?;
    let dir = soundfonts_dir(&app)?;

    tokio::task::spawn_blocking(move || {
        validate_sf2_file_full(&src_path)?;
        let (filename, saved_path, _) = import_local_sf2(&src_path, &dir)?;
        let engine = app.state::<AudioEngine>();
        let status = match engine.load_soundfont_path(&saved_path) {
            Ok(st) => st,
            Err(err) => {
                let _ = std::fs::remove_file(&saved_path);
                return Err(err);
            }
        };
        write_active_filename(&dir, &filename);
        Ok(status)
    })
    .await
    .map_err(|e| format!("Local SoundFont import worker failed: {e}"))?
}

#[tauri::command]
pub fn soundpack_use_builtin(
    app: AppHandle,
    engine: State<'_, AudioEngine>,
) -> SoundFontStatus {
    if let Ok(dir) = soundfonts_dir(&app) {
        clear_active_filename(&dir);
    }
    engine.reset_to_fallback()
}

#[tauri::command]
pub fn soundpack_uninstall(
    pack_id: String,
    app: AppHandle,
    engine: State<'_, AudioEngine>,
) -> Result<SoundFontStatus, String> {
    let (_, filename) = resolve_pack_filename(&pack_id)?;
    let dir = soundfonts_dir(&app)?;
    let path = dir.join(&filename);
    if path.exists() {
        std::fs::remove_file(&path)
            .map_err(|e| format!("Failed to remove {filename}: {e}"))?;
    }
    let current = engine.soundfont_status();
    if current
        .name
        .as_deref()
        .map(|n| n.eq_ignore_ascii_case(&filename))
        .unwrap_or(false)
    {
        clear_active_filename(&dir);
        return Ok(engine.reset_to_fallback());
    }
    Ok(current)
}

#[tauri::command]
pub fn audio_metronome_click(beat_index: u64, engine: State<'_, AudioEngine>) {
    engine.trigger_metronome_click(beat_index);
}

#[tauri::command]
pub fn list_input_devices() -> Vec<AudioInputDevice> {
    crate::audio::mic::list_input_devices()
}

#[tauri::command]
pub fn mic_list_devices() -> Vec<AudioInputDevice> {
    crate::audio::mic::list_input_devices()
}

#[tauri::command]
pub fn mic_select_device(
    device_name: Option<String>,
    mic: State<'_, MicEngine>,
) -> Result<MicStatus, String> {
    mic.select_device(device_name)
}

pub(crate) fn resolve_monitor_routing(
    monitor_enabled: bool,
    monitor_bus: Option<u8>,
) -> (bool, Option<u8>) {
    if monitor_enabled {
        if let Some(bus) = monitor_bus {
            return (true, Some(bus));
        }
    }
    (false, None)
}

#[tauri::command]
pub fn mic_set_settings(
    gain: f32,
    monitor_enabled: bool,
    monitor_bus: Option<u8>,
    mic: State<'_, MicEngine>,
    engine: State<'_, AudioEngine>,
) {
    let (effective_monitor, effective_bus) =
        resolve_monitor_routing(monitor_enabled, monitor_bus);
    mic.set_settings(gain, effective_monitor);
    engine.set_monitor_bus(effective_bus);
}

#[tauri::command]
pub fn mic_get_meter(mic: State<'_, MicEngine>) -> MicMeterSnapshot {
    mic.meter_snapshot()
}

#[tauri::command]
pub fn mic_start_recording(
    track_id: String,
    start_beat: f64,
    project_dir: Option<String>,
    app: AppHandle,
    mic: State<'_, MicEngine>,
    engine: State<'_, AudioEngine>,
) -> Result<ActiveRecordingInfo, String> {
    let audio_dir = match project_dir {
        Some(ref dir) if !dir.trim().is_empty() => {
            let candidate = PathBuf::from(dir.trim());
            if candidate.is_dir() {
                candidate.join("audio")
            } else {
                project_audio_dir(&app)?
            }
        }
        _ => project_audio_dir(&app)?,
    };
    mic.start_recording(track_id, audio_dir, app, || {
        engine.resolve_recording_start_beat(start_beat)
    })
}

#[tauri::command]
pub fn mic_stop_recording(
    latency_offset_ms: f64,
    bpm: f32,
    mic: State<'_, MicEngine>,
    engine: State<'_, AudioEngine>,
) -> Result<Option<RecordedAudioClip>, String> {
    match mic.stop_recording(latency_offset_ms, bpm)? {
        Some((clip, samples)) => {
            engine.cache_clip_samples(clip.file_path.clone(), samples, clip.sample_rate);
            Ok(Some(clip))
        }
        None => Ok(None),
    }
}

#[tauri::command]
pub fn audio_clips_sync(clips: Vec<ScheduledAudioClipInput>, engine: State<'_, AudioEngine>) {
    engine.sync_audio_clips(clips);
}

#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackAutomationSyncInput {
    pub bus: u8,
    pub lanes: Vec<AutomationLane>,
}

#[tauri::command]
pub fn audio_set_track_fx(bus: u8, params: FxParams, engine: State<'_, AudioEngine>) {
    engine.set_track_fx(bus, params);
}

#[tauri::command]
pub fn audio_sync_automation_lanes(
    lanes: Vec<TrackAutomationSyncInput>,
    engine: State<'_, AudioEngine>,
) {
    let pairs = lanes.into_iter().map(|entry| (entry.bus, entry.lanes)).collect();
    engine.sync_automation_lanes(pairs);
}

#[tauri::command]
pub fn audio_preview_play(
    file_path: String,
    start_secs: f64,
    end_secs: Option<f64>,
    engine: State<'_, AudioEngine>,
) -> Result<(), String> {
    engine.preview_play(&file_path, start_secs, end_secs)
}

#[tauri::command]
pub fn audio_preview_stop(engine: State<'_, AudioEngine>) {
    engine.preview_stop();
}

#[tauri::command]
pub async fn media_extract_audio(
    source_path: String,
    app: AppHandle,
    engine: State<'_, AudioEngine>,
) -> Result<ExtractedAudioClip, String> {
    extract_audio_file(&app, &engine, &source_path).await
}

#[tauri::command]
pub fn media_save_trimmed_clip(
    source_wav: String,
    name: String,
    start_secs: f64,
    end_secs: f64,
    to_library: bool,
    app: AppHandle,
    engine: State<'_, AudioEngine>,
) -> Result<FxLibraryItem, String> {
    save_trimmed_clip(&app, &engine, &source_wav, &name, start_secs, end_secs, to_library)
}

#[tauri::command]
pub async fn fx_library_list(app: AppHandle) -> Result<Vec<FxLibraryItem>, String> {
    tokio::task::spawn_blocking(move || list_fx_library(&app))
        .await
        .map_err(|e| format!("FX library worker failed: {e}"))?
}

#[tauri::command]
pub async fn fx_library_import_files(
    paths: Vec<String>,
    app: AppHandle,
    engine: State<'_, AudioEngine>,
) -> Result<Vec<FxLibraryItem>, String> {
    import_local_samples(&app, &engine, paths).await
}

#[tauri::command]
pub async fn fx_library_import_url(
    url: String,
    custom_name: Option<String>,
    app: AppHandle,
    engine: State<'_, AudioEngine>,
) -> Result<FxLibraryItem, String> {
    import_url_sample(&app, &engine, &url, custom_name).await
}

#[tauri::command]
pub fn fx_library_delete(file_path: String, app: AppHandle) -> Result<(), String> {
    delete_fx_library_item(&app, &file_path)
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub fn mixer_set_track(
    bus: u8,
    volume: f32,
    pan: f32,
    muted: bool,
    solo: bool,
    sidechain_duck: Option<f32>,
    hall_send: Option<f32>,
    engine: State<'_, AudioEngine>,
) {
    engine.set_track_mix(bus, volume, pan, muted, solo);
    if let Some(duck) = sidechain_duck {
        engine.set_track_sidechain_duck(bus, duck);
    }
    if let Some(send) = hall_send {
        engine.set_track_hall_send(bus, send);
    }
}

#[tauri::command]
pub async fn audio_set_bus_sfz(
    bus: u8,
    sfz_instrument_id: Option<String>,
    app: AppHandle,
    engine: State<'_, AudioEngine>,
) -> Result<bool, String> {
    let Some(id) = sfz_instrument_id.filter(|s| !s.trim().is_empty()) else {
        engine.set_bus_sfz(bus, None);
        return Ok(false);
    };
    let registry = engine.sfz_registry();
    if let Some(inst) = registry.get_cached(&id) {
        engine.set_bus_sfz(bus, Some(inst));
        return Ok(true);
    }
    let storage = match resolve_pack_storage_dir(&app) {
        Ok((s, _)) => s,
        Err(_) => {
            engine.set_bus_sfz(bus, None);
            return Ok(false);
        }
    };
    let loaded = tokio::task::spawn_blocking(move || {
        let Some(entry) = resolve_sfz_instrument(&storage, &id) else {
            return Ok(None);
        };
        registry
            .get_or_load(&entry.id, &entry.name, &entry.sfz_path, &entry.pack_root)
            .map(Some)
    })
    .await
    .map_err(|e| format!("SFZ load worker failed: {e}"))??;

    if let Some(inst) = loaded {
        engine.set_bus_sfz(bus, Some(inst));
        Ok(true)
    } else {
        engine.set_bus_sfz(bus, None);
        Ok(false)
    }
}

#[tauri::command]
pub fn sfz_pack_list(app: AppHandle) -> Result<Vec<SfzPackItem>, String> {
    let (storage, _) = resolve_pack_storage_dir(&app)?;
    Ok(list_sfz_packs_in_dir(&storage))
}

#[tauri::command]
pub fn sfz_pack_list_instruments(app: AppHandle) -> Result<Vec<SfzInstrumentEntry>, String> {
    let (storage, _) = resolve_pack_storage_dir(&app)?;
    Ok(list_installed_sfz_instruments_in_dir(&storage))
}

#[tauri::command]
pub async fn sfz_pack_install(
    pack_id: String,
    quality: SfzPackQuality,
    app: AppHandle,
    manager: State<'_, SfzPackManager>,
    engine: State<'_, AudioEngine>,
) -> Result<SfzPackItem, String> {
    let res = install_sfz_pack_command_impl(app, &manager, pack_id.clone(), quality).await;
    if res.is_ok() {
        engine.sfz_registry().invalidate_pack(&pack_id);
    }
    res
}

#[tauri::command]
pub fn sfz_pack_cancel(manager: State<'_, SfzPackManager>) -> bool {
    manager.cancel_install()
}

#[tauri::command]
pub async fn sfz_pack_uninstall(
    pack_id: String,
    app: AppHandle,
    engine: State<'_, AudioEngine>,
) -> Result<(), String> {
    let (storage, _) = resolve_pack_storage_dir(&app)?;
    let registry = engine.sfz_registry();
    let id_clone = pack_id.clone();
    tokio::task::spawn_blocking(move || {
        uninstall_sfz_pack(&storage, &id_clone)?;
        let packs = list_sfz_packs_in_dir(&storage);
        let keep: std::collections::HashSet<String> = packs
            .into_iter()
            .filter(|p| p.id != id_clone)
            .flat_map(|p| p.instruments.into_iter().map(|i| i.id))
            .collect();
        registry.evict_unused(&keep);
        Ok::<(), String>(())
    })
    .await
    .map_err(|e| format!("Uninstall worker failed: {e}"))??;

    for bus in 0..(crate::audio::fx::MAX_FX_BUSES as u8) {
        engine.set_bus_sfz(bus, None);
    }
    Ok(())
}

#[tauri::command]
pub async fn sfz_pack_import_folder(
    folder_path: String,
    app: AppHandle,
) -> Result<SfzPackItem, String> {
    let (storage, _) = resolve_pack_storage_dir(&app)?;
    tokio::task::spawn_blocking(move || import_custom_sfz_folder(&storage, Path::new(&folder_path)))
        .await
        .map_err(|e| format!("Import folder worker failed: {e}"))?
}

#[tauri::command]
pub async fn sfz_pack_import_zip(zip_path: String, app: AppHandle) -> Result<SfzPackItem, String> {
    let (storage, _) = resolve_pack_storage_dir(&app)?;
    tokio::task::spawn_blocking(move || import_custom_sfz_zip(&storage, Path::new(&zip_path)))
        .await
        .map_err(|e| format!("Import ZIP worker failed: {e}"))?
}

#[tauri::command]
pub async fn sfz_pack_relink_folder(
    pack_id: String,
    new_folder_path: String,
    app: AppHandle,
) -> Result<SfzPackItem, String> {
    let (storage, _) = resolve_pack_storage_dir(&app)?;
    tokio::task::spawn_blocking(move || {
        relink_custom_sfz_folder(&storage, &pack_id, Path::new(&new_folder_path))
    })
    .await
    .map_err(|e| format!("Relink folder worker failed: {e}"))?
}

#[tauri::command]
pub fn sfz_pack_get_storage_info(app: AppHandle) -> Result<PackStorageInfo, String> {
    get_pack_storage_info(&app)
}

#[tauri::command]
pub async fn sfz_pack_set_storage_dir(
    new_dir: String,
    move_existing: bool,
    app: AppHandle,
) -> Result<PackStorageInfo, String> {
    tokio::task::spawn_blocking(move || set_pack_storage_dir(&app, Path::new(&new_dir), move_existing))
        .await
        .map_err(|e| format!("Storage move worker failed: {e}"))?
}

#[tauri::command]
pub fn mixer_set_master_volume(volume: f32, engine: State<'_, AudioEngine>) {
    engine.set_master_volume(volume);
}

#[tauri::command]
pub fn mixer_get_master_meter(engine: State<'_, AudioEngine>) -> MasterMeterSnapshot {
    engine.master_meter_snapshot()
}

#[tauri::command]
pub async fn export_project_mp3(
    dest_path: String,
    request: MixdownRequest,
    app: AppHandle,
    engine: State<'_, AudioEngine>,
) -> Result<ExportResult, String> {
    validate_extension(&PathBuf::from(&dest_path), &["mp3"], "MP3 export")?;
    export_project_to_mp3(app, &engine, dest_path, request).await
}

#[tauri::command]
pub async fn project_save(
    folder_path: String,
    project: ProjectFile,
    app: AppHandle,
) -> Result<ProjectSaveResult, String> {
    if folder_path.trim().is_empty() {
        return Err("Project folder path cannot be empty.".to_string());
    }
    tokio::task::spawn_blocking(move || {
        let engine = app.state::<AudioEngine>();
        save_project_folder(&PathBuf::from(folder_path), project, Some(&engine))
    })
    .await
    .map_err(|e| format!("Project save worker failed: {e}"))?
}

#[tauri::command]
pub async fn project_load(
    folder_path: String,
    app: AppHandle,
) -> Result<ProjectLoadResult, String> {
    if folder_path.trim().is_empty() {
        return Err("Project folder path cannot be empty.".to_string());
    }
    tokio::task::spawn_blocking(move || {
        let engine = app.state::<AudioEngine>();
        load_project_folder(&PathBuf::from(folder_path), Some(&engine))
    })
    .await
    .map_err(|e| format!("Project load worker failed: {e}"))?
}

#[tauri::command]
pub fn audio_set_project_dir(
    project_dir: Option<String>,
    engine: State<'_, AudioEngine>,
) {
    let dir_buf = project_dir.map(PathBuf::from);
    engine.set_project_dir(dir_buf.as_deref());
}

#[tauri::command]
pub fn audio_cache_stats(
    project_dir: Option<String>,
    engine: State<'_, AudioEngine>,
) -> AudioCacheStats {
    let dir_buf = project_dir.map(PathBuf::from);
    engine.audio_cache_stats(dir_buf.as_deref())
}

#[tauri::command]
pub fn audio_cache_clear(
    project_dir: Option<String>,
    engine: State<'_, AudioEngine>,
) -> ClearAudioCacheResult {
    let dir_buf = project_dir.map(PathBuf::from);
    engine.clear_audio_cache(dir_buf.as_deref())
}

#[tauri::command]
pub async fn song_import_check_tools(app: AppHandle) -> SongImportToolsStatus {
    check_song_import_tools(app).await
}

#[tauri::command]
pub async fn song_import_install_ytdlp(app: AppHandle) -> Result<SongImportToolsStatus, String> {
    install_ytdlp(app).await
}

#[tauri::command]
pub async fn song_import_start(
    request: SongImportRequest,
    app: AppHandle,
    engine: State<'_, AudioEngine>,
    manager: State<'_, SongImportManager>,
) -> Result<ImportedSongResult, String> {
    start_song_import(app, &engine, &manager, request).await
}

#[tauri::command]
pub async fn song_import_cancel(manager: State<'_, SongImportManager>) -> Result<(), String> {
    manager.cancel_async().await;
    Ok(())
}

#[tauri::command]
pub async fn song_import_extract_stem_midi(
    request: ExtractStemMidiRequest,
    app: AppHandle,
    manager: State<'_, SongImportManager>,
) -> Result<ExtractStemMidiResult, String> {
    extract_single_stem_midi(app, &manager, request).await
}

#[tauri::command]
pub async fn song_import_install_ai_midi_engine(
    app: AppHandle,
    manager: State<'_, AiMidiInstallManager>,
) -> Result<SongImportToolsStatus, String> {
    install_ai_midi_engine(app, &manager).await
}

#[tauri::command]
pub async fn song_import_cancel_ai_midi_install(
    manager: State<'_, AiMidiInstallManager>,
) -> Result<(), String> {
    manager.cancel_async().await;
    Ok(())
}

#[tauri::command]
pub fn keybinds_load_config(app: AppHandle) -> Result<Option<String>, String> {
    let path = crate::keybinds::keybinds_config_path(&app)?;
    crate::keybinds::load_keybinds_json_from_path(&path)
}

#[tauri::command]
pub fn keybinds_save_config(app: AppHandle, json: String) -> Result<(), String> {
    let path = crate::keybinds::keybinds_config_path(&app)?;
    crate::keybinds::save_keybinds_json_to_path(&path, &json)
}

#[tauri::command]
pub fn keybinds_export_file(path: String, json: String) -> Result<(), String> {
    let target = PathBuf::from(path);
    validate_extension(&target, &["json"], "keybinds")?;
    crate::keybinds::save_keybinds_json_to_path(&target, &json)
}

#[tauri::command]
pub fn keybinds_import_file(path: String) -> Result<String, String> {
    let target = PathBuf::from(&path);
    validate_extension(&target, &["json"], "keybinds")?;
    crate::keybinds::load_keybinds_json_from_path(&target)?
        .ok_or_else(|| format!("Keybinds file not found: {path}"))
}

#[tauri::command]
pub async fn midi_import_file(
    path: String,
    target_bpm: Option<f32>,
    smart_bass_split: Option<bool>,
) -> Result<ParsedMidiFile, String> {
    let target = PathBuf::from(&path);
    validate_extension(&target, &["mid", "midi"], "MIDI")?;
    tokio::task::spawn_blocking(move || {
        let opts = MidiPostProcessOptions {
            target_bpm,
            min_track_notes: 1,
            smart_bass_split: smart_bass_split.unwrap_or(false),
            ..MidiPostProcessOptions::default()
        };
        parse_midi_file(&target, &opts)
    })
    .await
    .map_err(|e| format!("MIDI import worker failed: {e}"))?
}

#[tauri::command]
pub async fn midi_export_file(
    dest_path: String,
    request: MidiExportRequest,
) -> Result<MidiExportResult, String> {
    let target = PathBuf::from(&dest_path);
    validate_extension(&target, &["mid", "midi"], "MIDI export")?;
    tokio::task::spawn_blocking(move || export_midi_file(&target, &request))
        .await
        .map_err(|e| format!("MIDI export worker failed: {e}"))?
}

#[tauri::command]
pub fn humanize_track_notes(
    notes: Vec<TranscribedNote>,
    bpm: f32,
    amount: f32,
    style: HumanizeStyle,
) -> Result<Vec<TranscribedNote>, String> {
    Ok(humanize_notes_for_track(&notes, bpm, amount, style))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_monitor_routing_disables_mic_push_when_bus_is_none() {
        assert_eq!(resolve_monitor_routing(true, None), (false, None));
        assert_eq!(resolve_monitor_routing(false, Some(3)), (false, None));
        assert_eq!(resolve_monitor_routing(true, Some(3)), (true, Some(3)));
    }
}
