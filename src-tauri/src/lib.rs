//! Mobile-ready Tauri v2 library entry point (Windows desktop + Android/iOS v1.0).

pub mod audio;
mod commands;
pub mod keybinds;
pub mod media;
pub mod midi_import;
pub mod project;
pub mod sfz_packs;
pub mod soundpacks;
pub mod stems;

use audio::{mic::MicEngine, AudioEngine};
use sfz_packs::SfzPackManager;
use soundpacks::{read_active_filename, soundfonts_dir, SoundPackManager};
use stems::{AiMidiInstallManager, SongImportManager};
use std::path::PathBuf;
use tauri::Manager;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let audio_engine = AudioEngine::start();
    let mic_engine = MicEngine::start(audio_engine.take_monitor_producer());
    let pack_manager = SoundPackManager::new();
    let sfz_pack_manager = SfzPackManager::new();
    let song_import_manager = SongImportManager::new();
    let ai_midi_install_manager = AiMidiInstallManager::new();

    let builder = tauri::Builder::default();
    #[cfg(desktop)]
    let builder = builder.plugin(tauri_plugin_shell::init());

    builder
        .plugin(tauri_plugin_dialog::init())
        .manage(audio_engine)
        .manage(mic_engine)
        .manage(pack_manager)
        .manage(sfz_pack_manager)
        .manage(song_import_manager)
        .manage(ai_midi_install_manager)
        .setup(|app| {
            let engine = app.state::<AudioEngine>();
            app.state::<MicEngine>()
                .attach_app_handle(app.handle().clone());

            // 1. Check writable AppData/soundfonts for the user's active installed plugin pack first.
            let mut loaded_from_appdata = false;
            if let Ok(sf_dir) = soundfonts_dir(app.handle()) {
                if let Some(active_name) = read_active_filename(&sf_dir) {
                    let active_path = sf_dir.join(active_name);
                    if active_path.is_file() && engine.load_soundfont_path(&active_path).is_ok() {
                        loaded_from_appdata = true;
                    }
                }
            }

            // 2. Otherwise fall back to any bundled or local dev `.sf2` in resources/.
            if !loaded_from_appdata {
                let mut search_dirs: Vec<PathBuf> = Vec::new();
                if let Ok(sf_dir) = soundfonts_dir(app.handle()) {
                    search_dirs.push(sf_dir);
                }
                if let Ok(res_dir) = app.path().resource_dir() {
                    search_dirs.push(res_dir.join("resources"));
                    search_dirs.push(res_dir);
                }
                if let Ok(cwd) = std::env::current_dir() {
                    search_dirs.push(cwd.join("resources"));
                    search_dirs.push(cwd.join("src-tauri").join("resources"));
                }
                engine.load_default_soundfont(&search_dirs);
            }
            stems::spawn_startup_storage_sweep(app.handle().clone());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::transport_play,
            commands::transport_pause,
            commands::transport_stop,
            commands::transport_seek,
            commands::transport_set_bpm,
            commands::transport_set_metronome,
            commands::transport_set_loop,
            commands::transport_get_snapshot,
            commands::audio_note_on,
            commands::audio_note_off,
            commands::sequencer_sync_notes,
            commands::sequencer_sync_controls,
            commands::sequencer_sync_midi_fades,
            commands::audio_list_soundfont_presets,
            commands::soundpack_list,
            commands::soundpack_install,
            commands::soundpack_cancel,
            commands::soundpack_activate,
            commands::soundpack_import_local,
            commands::soundpack_use_builtin,
            commands::soundpack_uninstall,
            commands::sfz_pack_list,
            commands::sfz_pack_list_instruments,
            commands::sfz_pack_install,
            commands::sfz_pack_cancel,
            commands::sfz_pack_uninstall,
            commands::sfz_pack_import_folder,
            commands::sfz_pack_import_zip,
            commands::sfz_pack_relink_folder,
            commands::sfz_pack_get_storage_info,
            commands::sfz_pack_set_storage_dir,
            commands::list_input_devices,
            commands::audio_metronome_click,
            commands::mic_list_devices,
            commands::mic_select_device,
            commands::mic_set_settings,
            commands::mic_get_meter,
            commands::mic_start_recording,
            commands::mic_stop_recording,
            commands::audio_clips_sync,
            commands::audio_set_track_fx,
            commands::audio_sync_automation_lanes,
            commands::audio_preview_play,
            commands::audio_preview_stop,
            commands::media_extract_audio,
            commands::media_save_trimmed_clip,
            commands::fx_library_list,
            commands::fx_library_import_files,
            commands::fx_library_import_url,
            commands::fx_library_delete,
            commands::mixer_set_track,
            commands::audio_set_bus_sfz,
            commands::mixer_set_master_volume,
            commands::mixer_get_master_meter,
            commands::export_project_mp3,
            commands::project_save,
            commands::project_load,
            commands::audio_set_project_dir,
            commands::audio_cache_stats,
            commands::audio_cache_clear,
            commands::song_import_check_tools,
            commands::song_import_install_ytdlp,
            commands::song_import_start,
            commands::song_import_cancel,
            commands::song_import_extract_stem_midi,
            commands::song_import_install_ai_midi_engine,
            commands::song_import_cancel_ai_midi_install,
            commands::keybinds_load_config,
            commands::keybinds_save_config,
            commands::keybinds_export_file,
            commands::keybinds_import_file,
            commands::midi_import_file,
            commands::midi_export_file,
            commands::humanize_track_notes,
        ])
        .build(tauri::generate_context!())
        .expect("error while building Project Harp")
        .run(|app_handle, event| {
            if matches!(event, tauri::RunEvent::Exit) {
                app_handle.state::<SongImportManager>().cancel();
                app_handle.state::<AiMidiInstallManager>().cancel();
            }
        });
}
