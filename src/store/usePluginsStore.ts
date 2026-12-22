import { open as openFileDialog } from "@tauri-apps/plugin-dialog";
import { create } from "zustand";
import { audioApi, isTauriRuntime } from "../lib/audioApi";
import type {
  AiMidiInstallProgressEvent,
  InstallLogEntry,
  PackStorageInfo,
  SfzInstrumentEntry,
  SfzPackItem,
  SfzPackProgressEvent,
  SfzPackQuality,
  SongImportToolsStatus,
  SoundPackItem,
  SoundPackProgressEvent,
} from "../types/daw";
import { useDawStore } from "./useDawStore";

function nowStamp(): string {
  return new Date().toLocaleTimeString([], {
    hour12: false,
    hour: "2-digit",
    minute: "2-digit",
    second: "2-digit",
  });
}

let logIdCounter = 1;
let listenersInitialized = false;

interface PluginsState {
  packs: SoundPackItem[];
  sfzPacks: SfzPackItem[];
  sfzInstruments: SfzInstrumentEntry[];
  packStorage: PackStorageInfo | null;
  loadingList: boolean;
  installingPackId: string | null;
  installingSfzPackId: string | null;
  packProgress: SoundPackProgressEvent | null;
  sfzProgress: SfzPackProgressEvent | null;
  importTools: SongImportToolsStatus | null;
  installingAi: boolean;
  aiProgress: AiMidiInstallProgressEvent | null;
  logs: InstallLogEntry[];

  init: () => void;
  appendLog: (text: string, level?: InstallLogEntry["level"]) => void;
  clearLogs: () => void;
  refreshPacks: () => Promise<void>;
  refreshSfzPacks: () => Promise<void>;
  refreshTools: () => Promise<void>;
  installPack: (pack: SoundPackItem) => Promise<void>;
  cancelPackInstall: () => Promise<void>;
  installSfzPack: (pack: SfzPackItem, quality: SfzPackQuality) => Promise<void>;
  cancelSfzPackInstall: () => Promise<void>;
  uninstallSfzPack: (pack: SfzPackItem) => Promise<void>;
  importSfzFolder: () => Promise<void>;
  importSfzZip: () => Promise<void>;
  relinkSfzFolder: (pack: SfzPackItem) => Promise<void>;
  changePackStorageDir: () => Promise<void>;
  activatePack: (pack: SoundPackItem) => Promise<void>;
  importLocalPack: () => Promise<void>;
  useBuiltinSynth: () => Promise<void>;
  uninstallPack: (pack: SoundPackItem) => Promise<void>;
  installAiEngine: () => Promise<void>;
  cancelAiInstall: () => Promise<void>;
}

export const usePluginsStore = create<PluginsState>((set, get) => ({
  packs: [],
  sfzPacks: [],
  sfzInstruments: [],
  packStorage: null,
  loadingList: true,
  installingPackId: null,
  installingSfzPackId: null,
  packProgress: null,
  sfzProgress: null,
  importTools: null,
  installingAi: false,
  aiProgress: null,
  logs: [
    {
      id: 0,
      time: nowStamp(),
      text: "Plugin manager ready. Install MuseScore General (recommended), FluidR3 GM, GeneralUser GS, a local .sf2, or the AI MIDI Engine.",
      level: "info",
    },
  ],

  init: () => {
    if (!listenersInitialized) {
      listenersInitialized = true;

      void audioApi.onSoundPackProgress((ev) => {
        set({ packProgress: ev });
        if (ev.logLine) {
          const level: InstallLogEntry["level"] =
            ev.stage === "done"
              ? "success"
              : ev.stage === "error" || ev.stage === "cancelled"
                ? "error"
                : "info";
          get().appendLog(ev.logLine, level);
        }
        if (ev.stage === "done" || ev.stage === "error" || ev.stage === "cancelled") {
          set({ installingPackId: null });
        }
      });

      void audioApi.onAiMidiInstallProgress((ev) => {
        set({
          aiProgress: ev,
          installingAi:
            ev.stage !== "done" &&
            ev.stage !== "error" &&
            ev.stage !== "cancelled",
        });
        if (ev.logLine) {
          const level: InstallLogEntry["level"] =
            ev.stage === "done"
              ? "success"
              : ev.stage === "error" || ev.stage === "cancelled"
                ? "error"
                : "info";
          get().appendLog(ev.logLine, level);
        }
        if (ev.stage === "done") {
          void get().refreshTools();
        }
      });

      void audioApi.onSfzPackProgress((ev) => {
        set({ sfzProgress: ev });
        if (ev.logLine) {
          const level: InstallLogEntry["level"] =
            ev.stage === "done"
              ? "success"
              : ev.stage === "error" || ev.stage === "cancelled"
                ? "error"
                : "info";
          get().appendLog(ev.logLine, level);
        }
        if (ev.stage === "done" || ev.stage === "error" || ev.stage === "cancelled") {
          set({ installingSfzPackId: null });
        }
      });
    }

    void get().refreshPacks();
    void get().refreshSfzPacks();
    void get().refreshTools();
  },

  appendLog: (text, level = "info") => {
    logIdCounter += 1;
    set((state) => ({
      logs: [
        ...state.logs.slice(-100),
        { id: logIdCounter, time: nowStamp(), text, level },
      ],
    }));
  },

  clearLogs: () => set({ logs: [] }),

  refreshPacks: async () => {
    try {
      const list = await audioApi.listSoundPacks();
      set({ packs: list });
    } catch (err) {
      get().appendLog(
        `Failed to read installed sound packs: ${String(err)}`,
        "error"
      );
    } finally {
      set({ loadingList: false });
    }
  },

  refreshSfzPacks: async () => {
    try {
      const [sfzPacks, sfzInstruments, packStorage] = await Promise.all([
        audioApi.listSfzPacks(),
        audioApi.listSfzInstruments(),
        audioApi.getPackStorageInfo(),
      ]);
      set({ sfzPacks, sfzInstruments, packStorage });
    } catch {
      // ignore in browser preview
    }
  },

  installSfzPack: async (pack, quality) => {
    if (get().installingSfzPackId || get().installingPackId || get().installingAi) return;
    if (!isTauriRuntime()) {
      get().appendLog("Studio SFZ pack downloads require the desktop app.", "error");
      return;
    }
    set({
      installingSfzPackId: pack.id,
      sfzProgress: {
        packId: pack.id,
        stage: "downloading",
        percent: 2,
        downloadedBytes: 0,
        totalBytes: quality === "lean" ? pack.leanApproxBytes : pack.fullApproxBytes,
        message: `Starting ${pack.name} (${quality})...`,
        logLine: null,
      },
    });
    try {
      await audioApi.installSfzPack(pack.id, quality);
      await get().refreshSfzPacks();
      const daw = useDawStore.getState() as { syncAllBusSfz?: () => Promise<void>; showToast: (m: string) => void };
      await daw.syncAllBusSfz?.();
      daw.showToast(`${pack.name} (${quality === "lean" ? "Lean" : "Full"}) installed!`);
    } catch (err) {
      const msg = String(err);
      if (!msg.toLowerCase().includes("cancel")) {
        get().appendLog(`SFZ install error: ${msg}`, "error");
      }
    } finally {
      set({ installingSfzPackId: null });
    }
  },

  cancelSfzPackInstall: async () => {
    get().appendLog("Cancelling SFZ pack download...", "info");
    await audioApi.cancelSfzPackInstall();
  },

  uninstallSfzPack: async (pack) => {
    try {
      await audioApi.uninstallSfzPack(pack.id);
      await get().refreshSfzPacks();
      const daw = useDawStore.getState() as { syncAllBusSfz?: () => Promise<void> };
      await daw.syncAllBusSfz?.();
      get().appendLog(
        pack.externalReference
          ? `Unlinked ${pack.name} (kept local files).`
          : `Uninstalled ${pack.name}.`,
        "info"
      );
    } catch (err) {
      get().appendLog(`Failed removing ${pack.name}: ${String(err)}`, "error");
    }
  },

  importSfzFolder: async () => {
    if (!isTauriRuntime()) return;
    try {
      const picked = await openFileDialog({
        directory: true,
        multiple: false,
        title: "Link Local .sfz Instrument Folder",
      });
      if (!picked || Array.isArray(picked)) return;
      const item = await audioApi.importSfzFolder(picked);
      await get().refreshSfzPacks();
      const daw = useDawStore.getState() as { syncAllBusSfz?: () => Promise<void>; showToast: (m: string) => void };
      await daw.syncAllBusSfz?.();
      daw.showToast(`Linked ${item.name} (${item.instruments.length} SFZ instruments)`);
      get().appendLog(`Linked external .sfz folder: ${picked}`, "success");
    } catch (err) {
      get().appendLog(`Failed linking .sfz folder: ${String(err)}`, "error");
    }
  },

  importSfzZip: async () => {
    if (!isTauriRuntime()) return;
    try {
      const picked = await openFileDialog({
        multiple: false,
        title: "Import .sfz Pack (.zip)",
        filters: [{ name: "SFZ Zip Archive", extensions: ["zip"] }],
      });
      if (!picked || Array.isArray(picked)) return;
      const item = await audioApi.importSfzZip(picked);
      await get().refreshSfzPacks();
      const daw = useDawStore.getState() as { syncAllBusSfz?: () => Promise<void>; showToast: (m: string) => void };
      await daw.syncAllBusSfz?.();
      daw.showToast(`Imported ${item.name} (${item.instruments.length} SFZ instruments)`);
      get().appendLog(`Imported .sfz archive: ${picked}`, "success");
    } catch (err) {
      get().appendLog(`Failed importing .sfz ZIP: ${String(err)}`, "error");
    }
  },

  relinkSfzFolder: async (pack) => {
    if (!isTauriRuntime()) return;
    try {
      const picked = await openFileDialog({
        directory: true,
        multiple: false,
        title: `Locate Missing Folder for ${pack.name}`,
      });
      if (!picked || Array.isArray(picked)) return;
      await audioApi.relinkSfzFolder(pack.id, picked);
      await get().refreshSfzPacks();
      const daw = useDawStore.getState() as { syncAllBusSfz?: () => Promise<void> };
      await daw.syncAllBusSfz?.();
      get().appendLog(`Relinked ${pack.name} -> ${picked}`, "success");
    } catch (err) {
      get().appendLog(`Relink failed: ${String(err)}`, "error");
    }
  },

  changePackStorageDir: async () => {
    if (!isTauriRuntime()) return;
    try {
      const picked = await openFileDialog({
        directory: true,
        multiple: false,
        title: "Select Studio Pack Storage Folder",
      });
      if (!picked || Array.isArray(picked)) return;
      const info = await audioApi.setPackStorageDir(picked, true);
      set({ packStorage: info });
      await get().refreshSfzPacks();
      get().appendLog(`Pack Storage Folder updated -> ${info.path}`, "success");
      useDawStore.getState().showToast("Pack storage folder updated!");
    } catch (err) {
      get().appendLog(`Failed changing storage folder: ${String(err)}`, "error");
    }
  },

  refreshTools: async () => {
    try {
      const status = await audioApi.checkSongImportTools();
      set({ importTools: status });
    } catch {
      // ignore in browser preview
    }
  },

  installPack: async (pack) => {
    if (get().installingPackId || get().installingSfzPackId || get().installingAi) return;
    set({
      installingPackId: pack.id,
      packProgress: {
        packId: pack.id,
        stage: "connecting",
        downloadedBytes: 0,
        totalBytes: pack.approxBytes,
        percent: 0,
        logLine: null,
      },
    });

    if (!isTauriRuntime()) {
      get().appendLog(
        "Sound pack downloads are only available in the Project Harp desktop app.",
        "error"
      );
      set({ packProgress: null, installingPackId: null });
      return;
    }

    try {
      const status = await audioApi.installSoundPack(pack.id);
      useDawStore.getState().setSoundFontStatus(status);
      await useDawStore.getState().refreshSoundFontPresets();
      useDawStore.getState().showToast(`${pack.name} installed and activated!`);
      await get().refreshPacks();
    } catch (err) {
      const msg = String(err);
      if (!msg.toLowerCase().includes("cancel")) {
        get().appendLog(`Install error: ${msg}`, "error");
      }
    } finally {
      set({ installingPackId: null });
    }
  },

  cancelPackInstall: async () => {
    get().appendLog("Cancelling download...", "info");
    await audioApi.cancelSoundPackInstall();
  },

  activatePack: async (pack) => {
    try {
      get().appendLog(`Loading ${pack.name}...`, "info");
      const status = await audioApi.activateSoundPack(pack.id);
      useDawStore.getState().setSoundFontStatus(status);
      await useDawStore.getState().refreshSoundFontPresets();
      get().appendLog(`Activated ${pack.name} — ready to play.`, "success");
      await get().refreshPacks();
    } catch (err) {
      get().appendLog(`Failed to activate ${pack.name}: ${String(err)}`, "error");
    }
  },

  importLocalPack: async () => {
    if (get().installingPackId || get().installingSfzPackId || get().installingAi) return;
    if (!isTauriRuntime()) {
      get().appendLog(
        "Importing local .sf2 SoundFonts requires the Project Harp desktop app.",
        "error"
      );
      return;
    }
    try {
      const picked = await openFileDialog({
        multiple: false,
        title: "Import Local SoundFont (.sf2)",
        filters: [{ name: "SoundFont 2", extensions: ["sf2"] }],
      });
      if (!picked || Array.isArray(picked)) return;

      get().appendLog(`Importing local SoundFont: ${picked}...`, "info");
      const status = await audioApi.importLocalSoundPack(picked);
      useDawStore.getState().setSoundFontStatus(status);
      await useDawStore.getState().refreshSoundFontPresets();
      useDawStore
        .getState()
        .showToast(`Imported & activated ${status.name ?? "custom SoundFont"}!`);
      get().appendLog(
        `Imported & activated ${status.name ?? "custom SoundFont"} (${status.presetCount ?? 0} presets).`,
        "success"
      );
      await get().refreshPacks();
    } catch (err) {
      get().appendLog(`Local .sf2 import failed: ${String(err)}`, "error");
    }
  },

  useBuiltinSynth: async () => {
    const status = await audioApi.useBuiltinSynth();
    useDawStore.getState().setSoundFontStatus(status);
    get().appendLog("Switched back to Built-in Synth.", "info");
    await get().refreshPacks();
  },

  uninstallPack: async (pack) => {
    try {
      const status = await audioApi.uninstallSoundPack(pack.id);
      useDawStore.getState().setSoundFontStatus(status);
      get().appendLog(`Uninstalled ${pack.name}.`, "info");
      await get().refreshPacks();
    } catch (err) {
      get().appendLog(`Failed to remove ${pack.name}: ${String(err)}`, "error");
    }
  },

  installAiEngine: async () => {
    if (get().installingAi || get().installingPackId || get().installingSfzPackId) return;
    if (!isTauriRuntime()) {
      get().appendLog(
        "AI MIDI Engine installation runs inside the Project Harp desktop app.",
        "error"
      );
      return;
    }
    set({
      installingAi: true,
      aiProgress: {
        stage: "preparing",
        percent: 5,
        message: "Preparing YourMT3+ & ADTOF environment...",
        logLine: null,
      },
    });
    get().appendLog(
      "Starting AI MIDI Engine install (YourMT3+ & ADTOF)...",
      "info"
    );
    try {
      const updated = await audioApi.installAiMidiEngine();
      set({ importTools: updated });
      useDawStore.getState().showToast("AI MIDI Engine installed and verified!");
      get().appendLog(
        "AI MIDI Engine is ready for Full MIDI song conversion.",
        "success"
      );
    } catch (err) {
      const msg = String(err);
      if (!msg.toLowerCase().includes("cancel")) {
        get().appendLog(`AI MIDI Engine install error: ${msg}`, "error");
      }
    } finally {
      set({ installingAi: false });
    }
  },

  cancelAiInstall: async () => {
    get().appendLog("Cancelling AI MIDI Engine installation...", "info");
    await audioApi.cancelAiMidiInstall();
  },
}));
