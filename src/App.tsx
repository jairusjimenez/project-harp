import { lazy, Suspense, useEffect, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { ask } from "@tauri-apps/plugin-dialog";
import { X } from "lucide-react";
import { BottomDock } from "./components/Dock/BottomDock";
import type { SettingsTab } from "./components/SettingsModal";
import { TimelineZone } from "./components/Timeline/TimelineZone";
import { TransportBar } from "./components/TransportBar";
import { isTauriRuntime } from "./lib/audioApi";
import { matchesKeybind } from "./lib/keybinds";
import { shouldIgnoreStudioShortcut } from "./lib/keyboardGuards";
import { useDawStore } from "./store/useDawStore";
import { useKeybindStore } from "./store/useKeybindStore";
import type { StarterTemplateId } from "./templates";

const SettingsModal = lazy(() =>
  import("./components/SettingsModal").then((m) => ({
    default: m.SettingsModal,
  }))
);
const SongImporterModal = lazy(() =>
  import("./components/SongImporterModal").then((m) => ({
    default: m.SongImporterModal,
  }))
);
const TemplatesModal = lazy(() =>
  import("./components/TemplatesModal").then((m) => ({
    default: m.TemplatesModal,
  }))
);

export function App() {
  const initAudioSync = useDawStore((s) => s.initAudioSync);
  const togglePlay = useDawStore((s) => s.togglePlay);
  const stopTransport = useDawStore((s) => s.stopTransport);
  const toggleRecord = useDawStore((s) => s.toggleRecord);
  const toggleMetronome = useDawStore((s) => s.toggleMetronome);
  const toggleSnap = useDawStore((s) => s.toggleSnap);
  const toggleLoop = useDawStore((s) => s.toggleLoop);
  const undo = useDawStore((s) => s.undo);
  const redo = useDawStore((s) => s.redo);
  const deleteSelectedNotes = useDawStore((s) => s.deleteSelectedNotes);
  const deleteSelectedClips = useDawStore((s) => s.deleteSelectedClips);
  const splitSelectedClipsAtPlayhead = useDawStore(
    (s) => s.splitSelectedClipsAtPlayhead
  );
  const duplicateSelectedClips = useDawStore((s) => s.duplicateSelectedClips);
  const saveProject = useDawStore((s) => s.saveProject);
  const openProject = useDawStore((s) => s.openProject);
  const loadTemplate = useDawStore((s) => s.loadTemplate);
  const toastMessage = useDawStore((s) => s.toastMessage);
  const clearToast = useDawStore((s) => s.clearToast);
  const missingSfzPackIds = useDawStore((s) => s.missingSfzPackIds);
  const dismissMissingSfzBanner = useDawStore((s) => s.dismissMissingSfzBanner);
  const setActiveDockTab = useDawStore((s) => s.setActiveDockTab);
  const hydrateKeybinds = useKeybindStore((s) => s.hydrateFromDisk);

  // Show Quick Start modal automatically when launching with an empty project
  const [templatesModal, setTemplatesModal] = useState<{
    open: boolean;
    isQuickStart: boolean;
  }>(() => {
    const { tracks } = useDawStore.getState();
    const isEmpty = tracks.every(
      (t) => t.notes.length === 0 && t.audioClips.length === 0
    );
    return { open: isEmpty, isQuickStart: isEmpty };
  });

  const [songImporterOpen, setSongImporterOpen] = useState(false);
  const [settingsModal, setSettingsModal] = useState<{
    open: boolean;
    initialTab: SettingsTab;
  }>({ open: false, initialTab: "general" });

  const handleSelectTemplate = async (templateId: StarterTemplateId) => {
    const loaded = await loadTemplate(templateId);
    if (loaded) {
      setTemplatesModal({ open: false, isQuickStart: false });
    }
  };

  // Sync initial transport, SoundFont status, starter notes, and global keybinds on mount
  useEffect(() => {
    void initAudioSync();
    void hydrateKeybinds();
  }, [initAudioSync, hydrateKeybinds]);

  // Prompt before closing the app window if there are unsaved changes
  useEffect(() => {
    const onBeforeUnload = (e: BeforeUnloadEvent) => {
      if (!useDawStore.getState().isDirty) return;
      e.preventDefault();
      e.returnValue = "";
    };
    window.addEventListener("beforeunload", onBeforeUnload);

    let disposed = false;
    let unlisten: (() => void) | null = null;
    let confirmedClose = false;
    let prompting = false;

    if (isTauriRuntime()) {
      const appWindow = getCurrentWindow();
      void appWindow
        .onCloseRequested(async (event) => {
          if (confirmedClose || !useDawStore.getState().isDirty) return;
          event.preventDefault();
          if (prompting) return;
          prompting = true;
          try {
            const proceed = await ask(
              "You have unsaved changes in your current beat. Close Project Harp without saving?",
              {
                title: "Unsaved Changes",
                kind: "warning",
                okLabel: "Close Without Saving",
                cancelLabel: "Keep Editing",
              }
            );
            if (proceed) {
              confirmedClose = true;
              await appWindow.close();
            }
          } finally {
            prompting = false;
          }
        })
        .then((fn) => {
          if (disposed) {
            fn();
          } else {
            unlisten = fn;
          }
        })
        .catch(() => {
          // Ignore in non-Tauri preview environments
        });
    }

    return () => {
      disposed = true;
      window.removeEventListener("beforeunload", onBeforeUnload);
      unlisten?.();
    };
  }, []);

  // Global studio keyboard shortcuts (driven dynamically by useKeybindStore)
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.defaultPrevented) return;
      if (e.key === "Escape" && useDawStore.getState().countInState?.active) {
        e.preventDefault();
        useDawStore.getState().cancelCountIn();
        return;
      }
      if (shouldIgnoreStudioShortcut(e.target)) return;

      const { bindings } = useKeybindStore.getState();

      if (matchesKeybind(e, bindings.undo)) {
        e.preventDefault();
        undo();
        return;
      }

      if (
        matchesKeybind(e, bindings.redo) ||
        ((e.ctrlKey || e.metaKey) && e.shiftKey && e.code === "KeyZ")
      ) {
        e.preventDefault();
        redo();
        return;
      }

      // Guard remaining transport/editing/file shortcuts against OS key-repeat spam
      if (e.repeat) return;

      if (
        matchesKeybind(e, bindings.playPause) &&
        !(e.code === "Space" && e.target instanceof HTMLButtonElement)
      ) {
        e.preventDefault();
        void togglePlay();
        return;
      }

      if (
        matchesKeybind(e, bindings.stop) &&
        !(e.code === "Enter" && e.target instanceof HTMLButtonElement)
      ) {
        e.preventDefault();
        void stopTransport();
        return;
      }

      if (matchesKeybind(e, bindings.record)) {
        e.preventDefault();
        toggleRecord();
        return;
      }

      if (matchesKeybind(e, bindings.toggleMetronome)) {
        e.preventDefault();
        void toggleMetronome();
        return;
      }

      if (matchesKeybind(e, bindings.toggleSnap)) {
        e.preventDefault();
        toggleSnap();
        return;
      }

      if (matchesKeybind(e, bindings.toggleLoop)) {
        e.preventDefault();
        void toggleLoop();
        return;
      }

      if (e.key === "Delete" || e.key === "Backspace") {
        const {
          selectedTrackId,
          selectedNoteId,
          selectedNoteIds,
          selectedClips,
        } = useDawStore.getState();
        if (selectedTrackId && (selectedNoteIds.length > 0 || selectedNoteId)) {
          e.preventDefault();
          deleteSelectedNotes(selectedTrackId);
          return;
        }
        if (selectedClips.length > 0) {
          e.preventDefault();
          deleteSelectedClips();
          return;
        }
      }

      // One-Key Split (`S` or `Alt+S` for unsnapped): only intercept when timeline clips are
      // selected and not actively recording, so live Snare (`S`) and Piano `C#` (`S`) keep working.
      if (
        e.code === "KeyS" &&
        !e.ctrlKey &&
        !e.metaKey &&
        !e.shiftKey
      ) {
        const { selectedClips, isRecording } = useDawStore.getState();
        if (selectedClips.length > 0 && !isRecording) {
          e.preventDefault();
          splitSelectedClipsAtPlayhead(e.altKey);
          return;
        }
      }

      if (e.ctrlKey || e.metaKey) {
        const lower = e.key.toLowerCase();
        if (lower === "s") {
          e.preventDefault();
          void saveProject(e.shiftKey);
        } else if (lower === "o") {
          e.preventDefault();
          void openProject();
        } else if (lower === "d") {
          const { selectedClips, selectedNoteIds, selectedNoteId } =
            useDawStore.getState();
          if (
            selectedClips.length > 0 &&
            selectedNoteIds.length === 0 &&
            !selectedNoteId
          ) {
            e.preventDefault();
            duplicateSelectedClips();
          }
        }
      }
    };

    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [
    togglePlay,
    stopTransport,
    toggleRecord,
    toggleMetronome,
    toggleSnap,
    toggleLoop,
    undo,
    redo,
    deleteSelectedNotes,
    deleteSelectedClips,
    splitSelectedClipsAtPlayhead,
    duplicateSelectedClips,
    saveProject,
    openProject,
  ]);

  return (
    <main className="h-screen w-screen flex flex-col bg-[#121418] text-[#F1F4F9] overflow-hidden">
      <TransportBar
        onOpenTemplates={() =>
          setTemplatesModal({ open: true, isQuickStart: false })
        }
        onOpenSongImporter={() => setSongImporterOpen(true)}
        onOpenSettings={(tab = "general") =>
          setSettingsModal({ open: true, initialTab: tab })
        }
      />
      {missingSfzPackIds.length > 0 && (
        <div className="px-4 py-1.5 bg-[#F59E0B]/15 border-b border-[#F59E0B]/35 text-[11px] text-[#FDE68A] flex items-center justify-between gap-3 shrink-0">
          <span className="truncate">
            This project uses Studio Pack ({missingSfzPackIds.join(", ")}) which is not installed — playing via fallback SoundFont.
          </span>
          <div className="flex items-center gap-2 shrink-0">
            <button
              type="button"
              onClick={() => setActiveDockTab("plugins")}
              className="px-2.5 py-0.5 rounded bg-[#F59E0B] text-[#121418] font-semibold hover:brightness-110 cursor-pointer"
            >
              Install Studio Pack
            </button>
            <button
              type="button"
              onClick={dismissMissingSfzBanner}
              aria-label="Dismiss missing pack banner"
              className="text-[#FDE68A]/75 hover:text-white cursor-pointer"
            >
              <X className="w-3.5 h-3.5" />
            </button>
          </div>
        </div>
      )}
      <TimelineZone
        onOpenTemplates={() =>
          setTemplatesModal({ open: true, isQuickStart: false })
        }
      />
      <BottomDock />

      <Suspense fallback={null}>
        {templatesModal.open && (
          <TemplatesModal
            open={templatesModal.open}
            isQuickStart={templatesModal.isQuickStart}
            onClose={() =>
              setTemplatesModal({ open: false, isQuickStart: false })
            }
            onSelectTemplate={(id) => void handleSelectTemplate(id)}
          />
        )}

        {songImporterOpen && (
          <SongImporterModal
            open={songImporterOpen}
            onClose={() => setSongImporterOpen(false)}
          />
        )}

        {settingsModal.open && (
          <SettingsModal
            open={settingsModal.open}
            initialTab={settingsModal.initialTab}
            onClose={() => setSettingsModal((s) => ({ ...s, open: false }))}
          />
        )}
      </Suspense>

      {toastMessage && (
        <div
          role="status"
          aria-live="polite"
          className="fixed bottom-5 right-5 z-50 max-w-sm rounded-xl bg-[#232732] border border-[#3D4557] shadow-2xl px-4 py-3 flex items-center gap-3 text-xs text-[#F1F4F9]"
        >
          <span className="flex-1">{toastMessage}</span>
          <button
            type="button"
            onClick={clearToast}
            aria-label="Dismiss notification"
            className="text-[#8F99AB] hover:text-white cursor-pointer"
          >
            <X className="w-3.5 h-3.5" />
          </button>
        </div>
      )}
    </main>
  );
}

export default App;
