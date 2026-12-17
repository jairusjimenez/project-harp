import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type {
  ActiveRecordingInfo,
  AudioCacheStats,
  AudioClip,
  AudioInputDevice,
  ClearAudioCacheResult,
  ExportProgressEvent,
  ExportResult,
  ExtractedAudioClip,
  FxLibraryItem,
  FxParams,
  ImportedSongResult,
  MasterMeterSnapshot,
  MicLivePeaksEvent,
  MicMeterSnapshot,
  MicStatus,
  MixdownRequest,
  ProjectFile,
  ProjectLoadResult,
  ProjectSaveResult,
  ScheduledAudioClipInput,
  ScheduledNote,
  SongAnalysisResult,
  SongImportProgressEvent,
  SongImportRequest,
  SongImportToolsStatus,
  SoundFontPresetInfo,
  SoundFontStatus,
  SoundPackItem,
  SoundPackProgressEvent,
  TransportSnapshot,
} from "../types/daw";

export function isTauriRuntime(): boolean {
  return (
    typeof window !== "undefined" &&
    "__TAURI_INTERNALS__" in window
  );
}

// Lightweight browser preview fallback (Web Audio + clock) when running Vite outside Tauri.
const browserClock = {
  isPlaying: false,
  beatPosition: 0,
  bpm: 120,
  metronomeEnabled: true,
  loopEnabled: false,
  loopStartBeat: 0,
  loopEndBeat: 16,
  lastTimestamp: performance.now(),
};

let webAudioCtx: AudioContext | null = null;
const activeWebVoices = new Map<
  string,
  { osc: OscillatorNode; gain: GainNode }
>();

function getWebAudioCtx(): AudioContext | null {
  if (typeof window === "undefined") return null;
  if (!webAudioCtx) {
    const Ctor =
      window.AudioContext ||
      (window as unknown as { webkitAudioContext?: typeof AudioContext })
        .webkitAudioContext;
    if (Ctor) {
      webAudioCtx = new Ctor();
    }
  }
  if (webAudioCtx && webAudioCtx.state === "suspended") {
    void webAudioCtx.resume();
  }
  return webAudioCtx;
}

function browserNoteOn(channel: number, note: number, velocity: number, isDrum: boolean) {
  const ctx = getWebAudioCtx();
  if (!ctx) return;
  const key = `${channel}:${note}`;
  const existing = activeWebVoices.get(key);
  if (existing) {
    try {
      existing.osc.stop();
    } catch {
      // ignore
    }
    activeWebVoices.delete(key);
  }

  const osc = ctx.createOscillator();
  const gain = ctx.createGain();
  const now = ctx.currentTime;
  const vol = Math.max(0.04, (velocity / 127) * 0.16);

  if (isDrum) {
    osc.type = note === 36 ? "sine" : "triangle";
    osc.frequency.setValueAtTime(note === 36 ? 140 : 260 + (note % 12) * 35, now);
    if (note === 36) {
      osc.frequency.exponentialRampToValueAtTime(48, now + 0.12);
    }
    gain.gain.setValueAtTime(vol * 1.4, now);
    gain.gain.exponentialRampToValueAtTime(0.001, now + 0.16);
    osc.connect(gain);
    gain.connect(ctx.destination);
    osc.start(now);
    osc.stop(now + 0.18);
    return;
  }

  const hz = 440 * Math.pow(2, (note - 69) / 12);
  osc.type = "triangle";
  osc.frequency.setValueAtTime(hz, now);
  gain.gain.setValueAtTime(0.001, now);
  gain.gain.linearRampToValueAtTime(vol, now + 0.01);
  osc.connect(gain);
  gain.connect(ctx.destination);
  osc.start(now);
  activeWebVoices.set(key, { osc, gain });
}

function browserNoteOff(channel: number, note: number) {
  const ctx = webAudioCtx;
  if (!ctx) return;
  const key = `${channel}:${note}`;
  const voice = activeWebVoices.get(key);
  if (!voice) return;
  activeWebVoices.delete(key);
  const now = ctx.currentTime;
  voice.gain.gain.cancelScheduledValues(now);
  voice.gain.gain.setValueAtTime(Math.max(0.001, voice.gain.gain.value), now);
  voice.gain.gain.exponentialRampToValueAtTime(0.0001, now + 0.09);
  try {
    voice.osc.stop(now + 0.1);
  } catch {
    // ignore
  }
}

function browserAllNotesOff() {
  for (const key of Array.from(activeWebVoices.keys())) {
    const [ch, n] = key.split(":").map(Number);
    browserNoteOff(ch, n);
  }
}

function advanceBrowserClock(): TransportSnapshot {
  const now = performance.now();
  if (browserClock.isPlaying) {
    const dtSec = (now - browserClock.lastTimestamp) / 1000;
    browserClock.beatPosition += dtSec * (browserClock.bpm / 60);
    if (
      browserClock.loopEnabled &&
      browserClock.loopEndBeat > browserClock.loopStartBeat &&
      browserClock.beatPosition >= browserClock.loopEndBeat
    ) {
      const len = browserClock.loopEndBeat - browserClock.loopStartBeat;
      browserClock.beatPosition =
        browserClock.loopStartBeat +
        ((browserClock.beatPosition - browserClock.loopStartBeat) % len);
    }
  }
  browserClock.lastTimestamp = now;
  return {
    isPlaying: browserClock.isPlaying,
    beatPosition: browserClock.beatPosition,
    bpm: browserClock.bpm,
    metronomeEnabled: browserClock.metronomeEnabled,
    loopEnabled: browserClock.loopEnabled,
    loopStartBeat: browserClock.loopStartBeat,
    loopEndBeat: browserClock.loopEndBeat,
    sampleRate: 48000,
    audioBackend: "browser-preview",
    soundfont: {
      loaded: false,
      name: null,
      path: null,
      label: "Browser Preview Synth",
    },
  };
}

export const audioApi = {
  async play(): Promise<TransportSnapshot> {
    if (isTauriRuntime()) {
      return invoke<TransportSnapshot>("transport_play");
    }
    advanceBrowserClock();
    browserClock.isPlaying = true;
    return advanceBrowserClock();
  },

  async pause(): Promise<TransportSnapshot> {
    if (isTauriRuntime()) {
      return invoke<TransportSnapshot>("transport_pause");
    }
    advanceBrowserClock();
    browserClock.isPlaying = false;
    browserAllNotesOff();
    return advanceBrowserClock();
  },

  async stop(): Promise<TransportSnapshot> {
    if (isTauriRuntime()) {
      return invoke<TransportSnapshot>("transport_stop");
    }
    browserClock.isPlaying = false;
    browserClock.beatPosition = 0;
    browserClock.lastTimestamp = performance.now();
    browserAllNotesOff();
    return advanceBrowserClock();
  },

  async seek(beat: number): Promise<TransportSnapshot> {
    const clamped = Math.max(0, beat);
    if (isTauriRuntime()) {
      return invoke<TransportSnapshot>("transport_seek", { beat: clamped });
    }
    browserClock.beatPosition = clamped;
    browserClock.lastTimestamp = performance.now();
    return advanceBrowserClock();
  },

  async setBpm(bpm: number): Promise<TransportSnapshot> {
    const clamped = Math.min(240, Math.max(40, bpm));
    if (isTauriRuntime()) {
      return invoke<TransportSnapshot>("transport_set_bpm", { bpm: clamped });
    }
    advanceBrowserClock();
    browserClock.bpm = clamped;
    return advanceBrowserClock();
  },

  async setMetronome(enabled: boolean): Promise<TransportSnapshot> {
    if (isTauriRuntime()) {
      return invoke<TransportSnapshot>("transport_set_metronome", { enabled });
    }
    browserClock.metronomeEnabled = enabled;
    return advanceBrowserClock();
  },

  async setLoop(
    enabled: boolean,
    startBeat: number,
    endBeat: number
  ): Promise<TransportSnapshot> {
    if (isTauriRuntime()) {
      return invoke<TransportSnapshot>("transport_set_loop", {
        enabled,
        startBeat,
        endBeat,
      });
    }
    advanceBrowserClock();
    browserClock.loopEnabled = enabled;
    browserClock.loopStartBeat = Math.max(0, startBeat);
    browserClock.loopEndBeat = Math.max(browserClock.loopStartBeat + 1, endBeat);
    return advanceBrowserClock();
  },

  async getSnapshot(): Promise<TransportSnapshot> {
    if (isTauriRuntime()) {
      return invoke<TransportSnapshot>("transport_get_snapshot");
    }
    return advanceBrowserClock();
  },

  noteOn(
    channel: number,
    note: number,
    velocity: number,
    program: number,
    isDrum: boolean,
    bank?: number
  ): void {
    if (isTauriRuntime()) {
      void invoke("audio_note_on", {
        channel,
        note,
        velocity,
        bank: bank ?? (isDrum ? 128 : 0),
        program,
        isDrum,
      });
    } else {
      browserNoteOn(channel, note, velocity, isDrum);
    }
  },

  noteOff(channel: number, note: number): void {
    if (isTauriRuntime()) {
      void invoke("audio_note_off", { channel, note });
    } else {
      browserNoteOff(channel, note);
    }
  },

  allNotesOff(): void {
    if (isTauriRuntime()) {
      void invoke("audio_all_notes_off");
    } else {
      browserAllNotesOff();
    }
  },

  syncSequencerNotes(notes: ScheduledNote[]): void {
    if (isTauriRuntime()) {
      void invoke("sequencer_sync_notes", { notes });
    }
  },

  async getSoundFontStatus(): Promise<SoundFontStatus> {
    if (isTauriRuntime()) {
      return invoke<SoundFontStatus>("audio_get_soundfont_status");
    }
    return {
      loaded: false,
      name: null,
      path: null,
      label: "Browser Preview Synth",
      presetCount: 0,
      drumKitCount: 0,
    };
  },

  async listSoundFontPresets(): Promise<SoundFontPresetInfo[]> {
    if (isTauriRuntime()) {
      return invoke<SoundFontPresetInfo[]>("audio_list_soundfont_presets");
    }
    return [];
  },

  async listSoundPacks(): Promise<SoundPackItem[]> {
    if (isTauriRuntime()) {
      return invoke<SoundPackItem[]>("soundpack_list");
    }
    return [
      {
        id: "generaluser-gs",
        name: "GeneralUser GS",
        author: "S. Christian Collins",
        version: "v2.0 (GM/GS)",
        description:
          "261 General MIDI instruments & 13 drum kits — pianos, acoustic & electric guitars, basses, synths, strings, and studio drums.",
        filename: "GeneralUser-GS.sf2",
        approxBytes: 32_800_000,
        homepageUrl: "https://github.com/mrbumpy409/GeneralUser-GS",
        installed: false,
        active: false,
        installedBytes: null,
        installedPath: null,
      },
    ];
  },

  async installSoundPack(packId: string): Promise<SoundFontStatus> {
    if (isTauriRuntime()) {
      return invoke<SoundFontStatus>("soundpack_install", { packId });
    }
    throw new Error(
      "SoundFont installation runs inside the Windows desktop app (`pnpm tauri dev`)."
    );
  },

  async cancelSoundPackInstall(): Promise<void> {
    if (isTauriRuntime()) {
      await invoke("soundpack_cancel");
    }
  },

  async activateSoundPack(packId: string): Promise<SoundFontStatus> {
    if (isTauriRuntime()) {
      return invoke<SoundFontStatus>("soundpack_activate", { packId });
    }
    return this.getSoundFontStatus();
  },

  async useBuiltinSynth(): Promise<SoundFontStatus> {
    if (isTauriRuntime()) {
      return invoke<SoundFontStatus>("soundpack_use_builtin");
    }
    return this.getSoundFontStatus();
  },

  async uninstallSoundPack(packId: string): Promise<SoundFontStatus> {
    if (isTauriRuntime()) {
      return invoke<SoundFontStatus>("soundpack_uninstall", { packId });
    }
    return this.getSoundFontStatus();
  },

  async onSoundPackProgress(
    handler: (ev: SoundPackProgressEvent) => void
  ): Promise<UnlistenFn> {
    if (isTauriRuntime()) {
      return listen<SoundPackProgressEvent>("soundpack-progress", (e) => {
        handler(e.payload);
      });
    }
    return () => {};
  },

  async listMicDevices(): Promise<AudioInputDevice[]> {
    if (isTauriRuntime()) {
      return invoke<AudioInputDevice[]>("mic_list_devices");
    }
    return [
      {
        id: "Default Microphone (Browser Preview)",
        name: "Default Microphone (Browser Preview)",
        isDefault: true,
      },
      {
        id: "USB Studio Mic (Preview)",
        name: "USB Studio Mic (Preview)",
        isDefault: false,
      },
    ];
  },

  async selectMicDevice(deviceName: string | null): Promise<MicStatus> {
    if (isTauriRuntime()) {
      return invoke<MicStatus>("mic_select_device", { deviceName });
    }
    return {
      activeDevice: deviceName ?? "Default Microphone (Browser Preview)",
      sampleRate: 48000,
      isOpen: true,
      error: null,
    };
  },

  setMicSettings(gain: number, monitorEnabled: boolean): void {
    if (isTauriRuntime()) {
      void invoke("mic_set_settings", { gain, monitorEnabled });
    }
  },

  async getMicMeter(): Promise<MicMeterSnapshot> {
    if (isTauriRuntime()) {
      return invoke<MicMeterSnapshot>("mic_get_meter");
    }
    return {
      level: 0.12,
      peak: 0.16,
      clipping: false,
      activeDevice: "Default Microphone (Browser Preview)",
      sampleRate: 48000,
      isRecording: false,
      monitorEnabled: false,
      isOpen: true,
      error: null,
    };
  },

  async startMicRecording(
    trackId: string,
    startBeat: number
  ): Promise<ActiveRecordingInfo> {
    if (isTauriRuntime()) {
      return invoke<ActiveRecordingInfo>("mic_start_recording", {
        trackId,
        startBeat,
      });
    }
    return {
      clipId: `clip-preview-${Date.now()}`,
      trackId,
      startBeat,
      filePath: "audio/preview-take.wav",
      fileName: "preview-take.wav",
      sampleRate: 48000,
    };
  },

  async stopMicRecording(
    latencyOffsetMs: number,
    bpm: number
  ): Promise<AudioClip | null> {
    if (isTauriRuntime()) {
      return invoke<AudioClip | null>("mic_stop_recording", {
        latencyOffsetMs,
        bpm,
      });
    }
    return null;
  },

  syncAudioClips(clips: ScheduledAudioClipInput[]): void {
    if (isTauriRuntime()) {
      void invoke("audio_clips_sync", { clips });
    }
  },

  async onMicLivePeaks(
    handler: (ev: MicLivePeaksEvent) => void
  ): Promise<UnlistenFn> {
    if (isTauriRuntime()) {
      return listen<MicLivePeaksEvent>("mic-live-peaks", (e) => {
        handler(e.payload);
      });
    }
    return () => {};
  },

  setTrackFx(bus: number, params: FxParams): void {
    if (isTauriRuntime()) {
      void invoke("audio_set_track_fx", { bus, params });
    }
  },

  async previewPlay(
    filePath: string,
    startSecs = 0,
    endSecs?: number
  ): Promise<void> {
    if (isTauriRuntime()) {
      await invoke("audio_preview_play", {
        filePath,
        startSecs,
        endSecs: endSecs ?? null,
      });
    }
  },

  previewStop(): void {
    if (isTauriRuntime()) {
      void invoke("audio_preview_stop");
    }
  },

  async extractAudio(sourcePath: string): Promise<ExtractedAudioClip> {
    if (isTauriRuntime()) {
      return invoke<ExtractedAudioClip>("media_extract_audio", { sourcePath });
    }
    throw new Error(
      "FFmpeg Clip Extractor requires the desktop app (run via pnpm tauri dev)."
    );
  },

  async saveTrimmedClip(
    sourceWav: string,
    name: string,
    startSecs: number,
    endSecs: number,
    toLibrary: boolean
  ): Promise<FxLibraryItem> {
    if (isTauriRuntime()) {
      return invoke<FxLibraryItem>("media_save_trimmed_clip", {
        sourceWav,
        name,
        startSecs,
        endSecs,
        toLibrary,
      });
    }
    throw new Error("Saving trimmed clips requires the desktop app.");
  },

  async listFxLibrary(): Promise<FxLibraryItem[]> {
    if (isTauriRuntime()) {
      return invoke<FxLibraryItem[]>("fx_library_list");
    }
    return [];
  },

  async importLocalSamples(paths: string[]): Promise<FxLibraryItem[]> {
    if (isTauriRuntime()) {
      return invoke<FxLibraryItem[]>("fx_library_import_files", { paths });
    }
    throw new Error("Sample import requires the desktop app.");
  },

  async importUrlSample(
    url: string,
    customName?: string
  ): Promise<FxLibraryItem> {
    if (isTauriRuntime()) {
      return invoke<FxLibraryItem>("fx_library_import_url", {
        url,
        customName: customName?.trim() || null,
      });
    }
    throw new Error("URL sample import requires the desktop app.");
  },

  async deleteFxLibraryItem(filePath: string): Promise<void> {
    if (isTauriRuntime()) {
      await invoke("fx_library_delete", { filePath });
    }
  },

  setTrackMix(
    bus: number,
    volume: number,
    pan: number,
    muted: boolean,
    solo: boolean
  ): void {
    if (isTauriRuntime()) {
      void invoke("mixer_set_track", {
        bus,
        volume: Math.max(0, Math.min(1.25, volume / 100)),
        pan: Math.max(-1, Math.min(1, pan / 100)),
        muted,
        solo,
      });
    }
  },

  setMasterVolume(volume: number): void {
    if (isTauriRuntime()) {
      void invoke("mixer_set_master_volume", {
        volume: Math.max(0, Math.min(1.25, volume / 100)),
      });
    }
  },

  async getMasterMeter(): Promise<MasterMeterSnapshot> {
    if (isTauriRuntime()) {
      return invoke<MasterMeterSnapshot>("mixer_get_master_meter");
    }
    return { left: 0, right: 0, clipping: false };
  },

  async exportProjectMp3(
    destPath: string,
    request: MixdownRequest
  ): Promise<ExportResult> {
    if (isTauriRuntime()) {
      return invoke<ExportResult>("export_project_mp3", { destPath, request });
    }
    throw new Error(
      "MP3 Export runs inside the desktop app (run via `pnpm tauri dev`)."
    );
  },

  async onExportProgress(
    handler: (ev: ExportProgressEvent) => void
  ): Promise<UnlistenFn> {
    if (isTauriRuntime()) {
      return listen<ExportProgressEvent>("export-mp3-progress", (e) => {
        handler(e.payload);
      });
    }
    return () => {};
  },

  async saveProject(
    folderPath: string,
    project: ProjectFile
  ): Promise<ProjectSaveResult> {
    if (isTauriRuntime()) {
      return invoke<ProjectSaveResult>("project_save", { folderPath, project });
    }
    throw new Error(
      "Project Save runs inside the desktop app (run via `pnpm tauri dev`)."
    );
  },

  async loadProject(folderPath: string): Promise<ProjectLoadResult> {
    if (isTauriRuntime()) {
      return invoke<ProjectLoadResult>("project_load", { folderPath });
    }
    throw new Error(
      "Project Load runs inside the desktop app (run via `pnpm tauri dev`)."
    );
  },

  setProjectDir(projectDir: string | null): void {
    if (isTauriRuntime()) {
      void invoke("audio_set_project_dir", { projectDir });
    }
  },

  async getAudioCacheStats(
    projectDir: string | null
  ): Promise<AudioCacheStats> {
    if (isTauriRuntime()) {
      return invoke<AudioCacheStats>("audio_cache_stats", { projectDir });
    }
    return {
      fileCount: 0,
      totalBytes: 0,
      ramEntries: 0,
      cacheDir: null,
    };
  },

  async clearAudioCache(
    projectDir: string | null
  ): Promise<ClearAudioCacheResult> {
    if (isTauriRuntime()) {
      return invoke<ClearAudioCacheResult>("audio_cache_clear", { projectDir });
    }
    return { removedFiles: 0, freedBytes: 0 };
  },

  async checkSongImportTools(): Promise<SongImportToolsStatus> {
    if (isTauriRuntime()) {
      return invoke<SongImportToolsStatus>("song_import_check_tools");
    }
    return {
      ffmpegReady: false,
      ytdlpReady: false,
      ytdlpSource: null,
      demucsReady: false,
      demucsSource: null,
      basicPitchReady: false,
    };
  },

  async installYtDlp(): Promise<SongImportToolsStatus> {
    if (isTauriRuntime()) {
      return invoke<SongImportToolsStatus>("song_import_install_ytdlp");
    }
    throw new Error(
      "yt-dlp installation runs inside the desktop app (run via `pnpm tauri dev`)."
    );
  },

  async startSongImport(
    request: SongImportRequest
  ): Promise<ImportedSongResult> {
    if (isTauriRuntime()) {
      return invoke<ImportedSongResult>("song_import_start", { request });
    }
    throw new Error(
      "Song Import & Stem Separation runs inside the desktop app (run via `pnpm tauri dev`)."
    );
  },

  async cancelSongImport(): Promise<void> {
    if (isTauriRuntime()) {
      await invoke("song_import_cancel");
    }
  },

  async onSongImportProgress(
    handler: (ev: SongImportProgressEvent) => void
  ): Promise<UnlistenFn> {
    if (isTauriRuntime()) {
      return listen<SongImportProgressEvent>("song-import-progress", (e) => {
        handler(e.payload);
      });
    }
    return () => {};
  },

  async analyzeSongTrack(path: string): Promise<SongAnalysisResult> {
    if (isTauriRuntime()) {
      return invoke<SongAnalysisResult>("analyze_song_track", { path });
    }
    return {
      bpm: 120,
      bpmConfidence: 0,
      key: null,
      firstDownbeatSec: 0,
      downbeats: [],
    };
  },

  async loadKeybindsConfig(): Promise<string | null> {
    if (isTauriRuntime()) {
      return invoke<string | null>("keybinds_load_config");
    }
    return null;
  },

  async saveKeybindsConfig(json: string): Promise<void> {
    if (isTauriRuntime()) {
      await invoke("keybinds_save_config", { json });
    }
  },

  async exportKeybindsFile(path: string, json: string): Promise<void> {
    if (isTauriRuntime()) {
      await invoke("keybinds_export_file", { path, json });
      return;
    }
    throw new Error("Native file export requires the desktop app.");
  },

  async importKeybindsFile(path: string): Promise<string> {
    if (isTauriRuntime()) {
      return invoke<string>("keybinds_import_file", { path });
    }
    throw new Error("Native file import requires the desktop app.");
  },
};
