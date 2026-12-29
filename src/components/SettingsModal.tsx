import { useEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { open as openDialog, save as saveDialog } from "@tauri-apps/plugin-dialog";
import {
  AlertTriangle,
  ArrowLeftRight,
  Download,
  Drum,
  HardDrive,
  Keyboard,
  Loader2,
  Music,
  RotateCcw,
  Settings,
  Sliders,
  Trash2,
  Upload,
  X,
} from "lucide-react";
import { useEscapeToClose } from "../hooks/useEscapeToClose";
import { audioApi, isTauriRuntime } from "../lib/audioApi";
import { formatBytes } from "../lib/format";
import {
  bindingsEqual,
  DEFAULT_KEYBINDS,
  findKeybindConflicts,
  formatKeybind,
  getActionsForCategory,
  isModifierOnlyCode,
  KEYBIND_ACTION_BY_ID,
  normalizeBinding,
  type KeybindActionId,
  type KeybindActionMeta,
  type KeybindCategory,
  type KeyBinding,
} from "../lib/keybinds";
import {
  DEFAULT_SMART_HYBRID_THRESHOLD,
  useDawStore,
} from "../store/useDawStore";
import { DEFAULT_INPUT_LATENCY_OFFSET_MS } from "../lib/recording";
import { useKeybindStore } from "../store/useKeybindStore";
import { usePluginsStore } from "../store/usePluginsStore";
import type { AudioCacheStats } from "../types/daw";

export type SettingsTab = "general" | "keybinds";

interface SettingsModalProps {
  open: boolean;
  initialTab?: SettingsTab;
  onClose: () => void;
}

interface PendingConflict {
  targetId: KeybindActionId;
  candidate: KeyBinding;
  conflicts: KeybindActionMeta[];
}

const CATEGORY_TABS: Array<{
  id: KeybindCategory;
  label: string;
  subtitle: string;
  icon: typeof Sliders;
}> = [
  {
    id: "transport",
    label: "Transport & Editing",
    subtitle: "Global playback, grid, and undo shortcuts",
    icon: Sliders,
  },
  {
    id: "drums",
    label: "Drum Pads",
    subtitle: "12 drum pads (can share keys with Piano)",
    icon: Drum,
  },
  {
    id: "melodic",
    label: "Piano / Melodic",
    subtitle: "1.5-octave keyboard, octaves & 1-Key Chords",
    icon: Music,
  },
];

export function SettingsModal({
  open,
  initialTab = "general",
  onClose,
}: SettingsModalProps) {
  const projectDir = useDawStore((s) => s.projectDir);
  const showToast = useDawStore((s) => s.showToast);
  const smartHybridThreshold = useDawStore((s) => s.smartHybridThreshold);
  const setSmartHybridThreshold = useDawStore((s) => s.setSmartHybridThreshold);
  const inputLatencyOffsetMs = useDawStore((s) => s.inputLatencyOffsetMs);
  const setInputLatencyOffsetMs = useDawStore((s) => s.setInputLatencyOffsetMs);
  const countInEnabled = useDawStore((s) => s.countInEnabled);
  const setCountInEnabled = useDawStore((s) => s.setCountInEnabled);
  const packStorage = usePluginsStore((s) => s.packStorage);
  const refreshSfzPacks = usePluginsStore((s) => s.refreshSfzPacks);
  const changePackStorageDir = usePluginsStore((s) => s.changePackStorageDir);

  const bindings = useKeybindStore((s) => s.bindings);
  const setRebinding = useKeybindStore((s) => s.setRebinding);
  const setKeybind = useKeybindStore((s) => s.setKeybind);
  const swapKeybind = useKeybindStore((s) => s.swapKeybind);
  const replaceKeybind = useKeybindStore((s) => s.replaceKeybind);
  const resetCategory = useKeybindStore((s) => s.resetCategory);
  const resetAll = useKeybindStore((s) => s.resetAll);
  const importFromJson = useKeybindStore((s) => s.importFromJson);
  const exportToJson = useKeybindStore((s) => s.exportToJson);

  const [activeTab, setActiveTab] = useState<SettingsTab>(initialTab);
  const [activeCategory, setActiveCategory] =
    useState<KeybindCategory>("transport");
  const [listeningId, setListeningId] = useState<KeybindActionId | null>(null);
  const [pendingConflict, setPendingConflict] =
    useState<PendingConflict | null>(null);
  const [cacheStats, setCacheStats] = useState<AudioCacheStats | null>(null);
  const [clearingCache, setClearingCache] = useState(false);

  const fileInputRef = useRef<HTMLInputElement | null>(null);

  // Sync initial tab whenever the modal opens
  useEffect(() => {
    if (open) {
      setActiveTab(initialTab);
      setListeningId(null);
      setPendingConflict(null);
    } else {
      setListeningId(null);
      setPendingConflict(null);
      setRebinding(false);
    }
  }, [open, initialTab, setRebinding]);

  // Keep global store informed so audio/transport never trigger while listening
  useEffect(() => {
    setRebinding(open && listeningId !== null);
    return () => {
      setRebinding(false);
    };
  }, [open, listeningId, setRebinding]);

  // Load audio stretch cache stats & pack storage info when General tab is open
  useEffect(() => {
    if (!open || activeTab !== "general") return;
    let alive = true;
    void refreshSfzPacks();
    void audioApi.getAudioCacheStats(projectDir).then((stats) => {
      if (alive) setCacheStats(stats);
    });
    return () => {
      alive = false;
    };
  }, [open, activeTab, projectDir, refreshSfzPacks]);

  // Close modal on Escape when NOT actively listening for a keybind
  useEscapeToClose(open && listeningId === null, onClose);

  // Capture physical key press when listening for a new keybind
  useEffect(() => {
    if (!open || !listeningId) return;

    const onKeyDown = (e: KeyboardEvent) => {
      e.preventDefault();
      e.stopPropagation();

      if (e.code === "Escape") {
        setListeningId(null);
        return;
      }

      if (isModifierOnlyCode(e.code)) {
        return;
      }

      const meta = KEYBIND_ACTION_BY_ID[listeningId];
      if (!meta) {
        setListeningId(null);
        return;
      }

      const candidate = normalizeBinding(
        {
          code: e.code,
          ctrl: e.ctrlKey || e.metaKey,
          shift: e.shiftKey,
          alt: e.altKey,
        },
        meta.allowModifiers
      );

      const currentBindings = useKeybindStore.getState().bindings;
      const conflicts = findKeybindConflicts(
        currentBindings,
        listeningId,
        candidate
      );

      setListeningId(null);

      if (conflicts.length > 0) {
        setPendingConflict({
          targetId: listeningId,
          candidate,
          conflicts,
        });
      } else {
        setPendingConflict(null);
        setKeybind(listeningId, candidate);
      }
    };

    window.addEventListener("keydown", onKeyDown, true);
    return () => window.removeEventListener("keydown", onKeyDown, true);
  }, [open, listeningId, setKeybind]);

  const groupedActions = useMemo(() => {
    const actions = getActionsForCategory(activeCategory);
    const groups: Array<{ title: string; items: KeybindActionMeta[] }> = [];
    const byTitle = new Map<string, KeybindActionMeta[]>();
    for (const action of actions) {
      const title = action.group ?? "Shortcuts";
      let list = byTitle.get(title);
      if (!list) {
        list = [];
        byTitle.set(title, list);
        groups.push({ title, items: list });
      }
      list.push(action);
    }
    return groups;
  }, [activeCategory]);

  const handleClearAudioCache = async () => {
    setClearingCache(true);
    try {
      const res = await audioApi.clearAudioCache(projectDir);
      const nextStats = await audioApi.getAudioCacheStats(projectDir);
      setCacheStats(nextStats);
      if (res.removedFiles > 0) {
        showToast(
          `Cleared ${res.removedFiles} cached audio file${res.removedFiles === 1 ? "" : "s"} (${formatBytes(res.freedBytes, 2)} freed).`
        );
      } else {
        showToast("Cleared RAM audio cache (no disk cache files to remove).");
      }
    } catch (err) {
      showToast(`Failed to clear audio cache: ${String(err)}`);
    } finally {
      setClearingCache(false);
    }
  };

  const handleExportJson = async () => {
    const json = exportToJson();
    try {
      if (isTauriRuntime()) {
        const dest = await saveDialog({
          title: "Export Keybinds",
          defaultPath: "project-harp-keybinds.json",
          filters: [{ name: "JSON Keybinds", extensions: ["json"] }],
        });
        if (!dest) return;
        await audioApi.exportKeybindsFile(dest, json);
        showToast("Exported keybinds to JSON file.");
      } else {
        const blob = new Blob([json], { type: "application/json" });
        const url = URL.createObjectURL(blob);
        const a = document.createElement("a");
        a.href = url;
        a.download = "project-harp-keybinds.json";
        a.click();
        URL.revokeObjectURL(url);
        showToast("Downloaded project-harp-keybinds.json.");
      }
    } catch (err) {
      showToast(`Export failed: ${String(err)}`);
    }
  };

  const handleImportJson = async () => {
    try {
      if (isTauriRuntime()) {
        const selected = await openDialog({
          title: "Import Keybinds",
          multiple: false,
          filters: [{ name: "JSON Keybinds", extensions: ["json"] }],
        });
        if (!selected || Array.isArray(selected)) return;
        const raw = await audioApi.importKeybindsFile(selected);
        importFromJson(raw);
        setPendingConflict(null);
        setListeningId(null);
        showToast("Imported custom keybinds.");
      } else {
        fileInputRef.current?.click();
      }
    } catch (err) {
      showToast(`Import failed: ${String(err)}`);
    }
  };

  const handleBrowserFileChange = (
    e: React.ChangeEvent<HTMLInputElement>
  ) => {
    const file = e.target.files?.[0];
    e.target.value = "";
    if (!file) return;
    const reader = new FileReader();
    reader.onload = () => {
      try {
        importFromJson(String(reader.result ?? ""));
        setPendingConflict(null);
        setListeningId(null);
        showToast(`Imported keybinds from ${file.name}.`);
      } catch (err) {
        showToast(`Import failed: ${String(err)}`);
      }
    };
    reader.readAsText(file);
  };

  const canSwapConflict = useMemo(() => {
    if (!pendingConflict) return false;
    const oldTarget = bindings[pendingConflict.targetId];
    if (!oldTarget) return false;
    const primaryConflict = pendingConflict.conflicts[0];
    const hasMods = Boolean(oldTarget.ctrl || oldTarget.shift || oldTarget.alt);
    return primaryConflict.allowModifiers || !hasMods;
  }, [pendingConflict, bindings]);

  if (!open) return null;

  return createPortal(
    <div
      className="fixed inset-0 z-[9990] bg-black/70 backdrop-blur-xs flex items-center justify-center p-3 sm:p-5"
      onPointerDown={(e) => {
        if (e.target === e.currentTarget && listeningId === null) {
          onClose();
        }
      }}
    >
      <div
        role="dialog"
        aria-modal="true"
        aria-label="Settings"
        className="w-full max-w-2xl max-h-[88vh] rounded-2xl bg-[#181B24] border border-[#343C4F] shadow-2xl flex flex-col overflow-hidden text-xs text-[#F1F4F9]"
      >
        {/* Modal Header + Primary Tabs */}
        <div className="px-5 py-3.5 border-b border-[#272D3C] bg-[#14171F] flex items-center justify-between gap-3 shrink-0">
          <div className="flex items-center gap-3 min-w-0">
            <div className="w-8 h-8 rounded-lg bg-[#232732] border border-[#343C4F] flex items-center justify-center shrink-0">
              <Settings className="w-4 h-4 text-[#38BDF8]" />
            </div>
            <div>
              <h2 className="text-sm font-semibold text-[#F1F4F9] leading-tight">
                Settings
              </h2>
              <p className="text-[11px] text-[#8F99AB]">
                Global preferences saved across all projects
              </p>
            </div>
          </div>

          <div className="flex items-center gap-2">
            <div
              role="tablist"
              aria-label="Settings sections"
              className="flex items-center bg-[#121418] border border-[#2E3442] rounded-lg p-0.5 gap-0.5"
            >
              <button
                type="button"
                role="tab"
                aria-selected={activeTab === "general"}
                onClick={() => {
                  setListeningId(null);
                  setPendingConflict(null);
                  setActiveTab("general");
                }}
                className={`h-8 px-3 rounded-md text-xs font-medium flex items-center gap-1.5 transition-colors cursor-pointer ${
                  activeTab === "general"
                    ? "bg-[#232732] text-[#F1F4F9] shadow-xs"
                    : "text-[#8F99AB] hover:text-[#F1F4F9]"
                }`}
              >
                <HardDrive className="w-3.5 h-3.5 text-[#38BDF8]" />
                <span>General</span>
              </button>
              <button
                type="button"
                role="tab"
                aria-selected={activeTab === "keybinds"}
                onClick={() => setActiveTab("keybinds")}
                className={`h-8 px-3 rounded-md text-xs font-medium flex items-center gap-1.5 transition-colors cursor-pointer ${
                  activeTab === "keybinds"
                    ? "bg-[#232732] text-[#F1F4F9] shadow-xs"
                    : "text-[#8F99AB] hover:text-[#F1F4F9]"
                }`}
              >
                <Keyboard className="w-3.5 h-3.5 text-[#F59E0B]" />
                <span>Keybinds</span>
              </button>
            </div>

            <button
              type="button"
              onClick={onClose}
              aria-label="Close settings"
              className="h-8 w-8 rounded-lg flex items-center justify-center text-[#8F99AB] hover:text-white hover:bg-[#232732] transition-colors cursor-pointer"
            >
              <X className="w-4 h-4" />
            </button>
          </div>
        </div>

        {/* Tab Content */}
        {activeTab === "general" ? (
          <div className="p-5 overflow-y-auto flex-1 space-y-4">
            {/* Live Mic & Direct Guitar Recording Settings */}
            <div className="rounded-xl bg-[#14171F] border border-[#2A3040] p-4 flex flex-col gap-3">
              <div className="flex items-center justify-between gap-2">
                <div>
                  <span className="text-xs font-semibold uppercase tracking-wider text-[#9BA5B8]">
                    Live Recording &amp; Input Latency Offset
                  </span>
                  <p className="text-[11px] text-[#8F99AB] mt-0.5">
                    Automatically shifts newly recorded mic &amp; guitar takes earlier by this
                    amount so performances land tightly on the beat grid.
                  </p>
                </div>
                <span className="text-xs font-bold tabular-nums text-[#FCA5A5] bg-[#EF4444]/15 border border-[#EF4444]/40 px-2 py-0.5 rounded-md shrink-0">
                  {inputLatencyOffsetMs} ms
                </span>
              </div>

              <div className="flex items-center gap-3">
                <input
                  type="range"
                  min={0}
                  max={200}
                  step={1}
                  value={inputLatencyOffsetMs}
                  aria-label="Global input latency offset in milliseconds"
                  onChange={(e) =>
                    setInputLatencyOffsetMs(Number(e.target.value))
                  }
                  className="studio-slider flex-1"
                />
                <button
                  type="button"
                  disabled={inputLatencyOffsetMs === DEFAULT_INPUT_LATENCY_OFFSET_MS}
                  onClick={() =>
                    setInputLatencyOffsetMs(DEFAULT_INPUT_LATENCY_OFFSET_MS)
                  }
                  className="h-8 px-2.5 rounded-lg bg-[#232732] hover:bg-[#2E3442] disabled:opacity-40 border border-[#3D4557] text-[11px] font-medium text-[#E2E8F0] flex items-center gap-1 transition-colors cursor-pointer"
                >
                  <RotateCcw className="w-3 h-3" />
                  <span>Reset ({DEFAULT_INPUT_LATENCY_OFFSET_MS} ms)</span>
                </button>
              </div>

              <label className="flex items-center justify-between gap-2 pt-1 border-t border-[#272D3C] cursor-pointer">
                <span className="text-[11px] text-[#C9D1DF]">
                  4-Beat Metronome Count-In before live audio recording
                </span>
                <input
                  type="checkbox"
                  checked={countInEnabled}
                  onChange={(e) => setCountInEnabled(e.target.checked)}
                  className="accent-[#FF5A4E] h-4 w-4 cursor-pointer"
                />
              </label>
            </div>

            <div className="rounded-xl bg-[#14171F] border border-[#2A3040] p-4 flex flex-col gap-3">
              <div className="flex items-center justify-between">
                <span className="text-xs font-semibold uppercase tracking-wider text-[#9BA5B8]">
                  Audio Stretch Cache
                </span>
                <span className="text-xs tabular-nums text-[#C9D1DF]">
                  {cacheStats
                    ? `${cacheStats.fileCount} file${cacheStats.fileCount === 1 ? "" : "s"} · ${formatBytes(cacheStats.totalBytes, 2)}`
                    : "Loading..."}
                </span>
              </div>

              <p className="text-xs text-[#8F99AB] leading-relaxed">
                Pre-rendered time-stretched stems are saved inside your project&apos;s{" "}
                <code className="px-1.5 py-0.5 rounded bg-[#121418] text-[#C9D1DF]">
                  .cache/
                </code>{" "}
                folder so reopening projects skips re-stretching. Orphaned files are
                cleaned up automatically when you save.
              </p>

              {cacheStats && (
                <div className="text-[11px] text-[#8F99AB] bg-[#121418] border border-[#272D3C] rounded-lg px-3 py-2 flex items-center justify-between">
                  <span>In-memory stretched stems</span>
                  <span className="tabular-nums font-semibold text-[#E2E8F0]">
                    {cacheStats.ramEntries}
                  </span>
                </div>
              )}

              <button
                type="button"
                disabled={clearingCache}
                onClick={() => void handleClearAudioCache()}
                className="h-9 px-3.5 self-start rounded-lg bg-[#2A1B1E] hover:bg-[#3A2226] border border-[#FF5A4E]/40 text-[#FCA5A5] hover:text-white text-xs font-medium flex items-center justify-center gap-1.5 transition-colors disabled:opacity-50 cursor-pointer"
              >
                {clearingCache ? (
                  <Loader2 className="w-3.5 h-3.5 animate-spin" />
                ) : (
                  <Trash2 className="w-3.5 h-3.5" />
                )}
                <span>Clear Audio Cache</span>
              </button>
            </div>

            <div className="rounded-xl bg-[#1D212C] border border-[#2C3344] p-4 flex flex-col gap-3">
              <div className="flex items-center justify-between gap-2">
                <div className="flex items-center gap-2">
                  <HardDrive className="w-4 h-4 text-[#A78BFA]" />
                  <span className="font-semibold text-sm text-[#F1F4F9]">
                    Studio Pack Storage Folder
                  </span>
                </div>
                {packStorage?.freeBytes != null && (
                  <span className="text-xs tabular-nums text-[#C9D1DF]">
                    {formatBytes(packStorage.freeBytes)} free
                  </span>
                )}
              </div>
              <p className="text-xs text-[#8F99AB] leading-relaxed">
                Choose where downloaded SFZ Studio Instrument Packs are stored (e.g. a secondary drive like D: to keep C: clear).
              </p>
              <div className="text-[11px] text-[#C9D1DF] bg-[#121418] border border-[#272D3C] rounded-lg px-3 py-2 truncate" title={packStorage?.path ?? ""}>
                {packStorage?.path || "Default AppData folder"}
              </div>
              <button
                type="button"
                onClick={() => void changePackStorageDir()}
                className="h-9 px-3.5 self-start rounded-lg bg-[#232732] hover:bg-[#2E3442] border border-[#3D4557] text-xs font-medium text-[#E2E8F0] cursor-pointer"
              >
                Change Pack Folder…
              </button>
            </div>

            <div className="rounded-xl bg-[#1D212C] border border-[#2C3344] p-4 flex flex-col gap-3">
              <div className="flex items-center justify-between gap-2">
                <div className="flex items-center gap-2">
                  <Sliders className="w-4 h-4 text-[#34D399]" />
                  <span className="font-semibold text-sm text-[#F1F4F9]">
                    Smart Hybrid Import
                  </span>
                </div>
                <div className="flex items-center gap-2">
                  <span className="px-2 py-0.5 rounded bg-[#34D399]/18 border border-[#34D399]/45 text-xs tabular-nums font-semibold text-[#A7F3D0]">
                    {smartHybridThreshold}%
                  </span>
                  {smartHybridThreshold !== DEFAULT_SMART_HYBRID_THRESHOLD && (
                    <button
                      type="button"
                      onClick={() =>
                        setSmartHybridThreshold(DEFAULT_SMART_HYBRID_THRESHOLD)
                      }
                      className="h-6 px-2 rounded bg-[#232732] hover:bg-[#2E3442] border border-[#3D4557] text-[10.5px] font-medium text-[#C9D1DF] flex items-center gap-1 cursor-pointer"
                    >
                      <RotateCcw className="w-2.5 h-2.5" />
                      <span>Reset ({DEFAULT_SMART_HYBRID_THRESHOLD}%)</span>
                    </button>
                  )}
                </div>
              </div>
              <p className="text-xs text-[#8F99AB] leading-relaxed">
                MIDI confidence gate threshold. Stems whose MIDI transcription
                matches their audio at or above{" "}
                <strong className="text-[#E2E8F0]">{smartHybridThreshold}%</strong>{" "}
                open as editable MIDI automatically; lower-scoring stems and
                Vocals stay as synced Audio Stems (toggleable anytime in 1 click).
              </p>
              <div className="flex items-center gap-3">
                <span className="text-[10.5px] tabular-nums text-[#8F99AB]">50%</span>
                <input
                  type="range"
                  min={50}
                  max={99}
                  step={1}
                  value={smartHybridThreshold}
                  aria-label="Smart Hybrid MIDI confidence threshold"
                  onChange={(e) => setSmartHybridThreshold(Number(e.target.value))}
                  className="studio-slider flex-1"
                />
                <span className="text-[10.5px] tabular-nums text-[#8F99AB]">99%</span>
              </div>
            </div>
          </div>
        ) : (
          <div className="flex-1 min-h-0 flex flex-col">
            {/* Keybind Category Sub-Tabs + Helper Tip */}
            <div className="px-5 pt-3.5 pb-3 border-b border-[#272D3C] bg-[#161922] space-y-2.5 shrink-0">
              <div className="grid grid-cols-3 gap-2">
                {CATEGORY_TABS.map((cat) => {
                  const Icon = cat.icon;
                  const active = activeCategory === cat.id;
                  return (
                    <button
                      key={cat.id}
                      type="button"
                      onClick={() => {
                        setListeningId(null);
                        setPendingConflict(null);
                        setActiveCategory(cat.id);
                      }}
                      className={`rounded-xl border px-3 py-2 text-left transition-colors cursor-pointer ${
                        active
                          ? "bg-[#232732] border-[#38BDF8]/60 text-[#F1F4F9]"
                          : "bg-[#121418] border-[#2A3040] text-[#8F99AB] hover:text-[#F1F4F9] hover:border-[#3A4256]"
                      }`}
                    >
                      <div className="flex items-center gap-1.5 font-semibold text-xs">
                        <Icon
                          className={`w-3.5 h-3.5 ${
                            active ? "text-[#38BDF8]" : "text-[#8F99AB]"
                          }`}
                        />
                        <span className="truncate">{cat.label}</span>
                      </div>
                      <div className="text-[10px] text-[#8F99AB] truncate mt-0.5">
                        {cat.subtitle}
                      </div>
                    </button>
                  );
                })}
              </div>

              {/* Listening banner or gentle tip */}
              {listeningId ? (
                <div className="rounded-lg bg-[#38BDF8]/15 border border-[#38BDF8]/60 px-3 py-2 flex items-center justify-between gap-2 text-[#BAE6FD]">
                  <div className="flex items-center gap-2 min-w-0">
                    <span className="w-2 h-2 rounded-full bg-[#38BDF8] animate-pulse shrink-0" />
                    <span className="truncate">
                      Listening for{" "}
                      <strong className="text-white">
                        {KEYBIND_ACTION_BY_ID[listeningId]?.label}
                      </strong>
                      : press any key
                      {KEYBIND_ACTION_BY_ID[listeningId]?.allowModifiers
                        ? " (or Ctrl/Shift/Alt + key)"
                        : ""}
                      ...{" "}
                      <span className="text-[#7DD3FC]">(Esc to cancel)</span>
                    </span>
                  </div>
                  <button
                    type="button"
                    onClick={() => setListeningId(null)}
                    className="px-2 py-0.5 rounded bg-[#121418]/70 hover:bg-[#121418] text-[11px] text-[#E2E8F0] cursor-pointer shrink-0"
                  >
                    Cancel
                  </button>
                </div>
              ) : (
                <div className="flex items-center justify-between gap-2 text-[11px] text-[#8F99AB]">
                  <span>
                    Click any key badge to rebind. Audio triggering is paused while
                    listening.
                  </span>
                  <span className="hidden sm:inline text-[#6F7B90]">
                    Drums &amp; Piano can share keys
                  </span>
                </div>
              )}

              {/* Smart Conflict Warning Banner */}
              {pendingConflict && (
                <div
                  role="alert"
                  className="rounded-xl bg-[#F59E0B]/12 border border-[#F59E0B]/55 px-3.5 py-2.5 flex flex-wrap items-center justify-between gap-2.5"
                >
                  <div className="flex items-start gap-2 min-w-0 flex-1">
                    <AlertTriangle className="w-4 h-4 text-[#FBBF24] shrink-0 mt-0.5" />
                    <div className="text-[11px] leading-relaxed text-[#FDE68A]">
                      <kbd className="px-1.5 py-0.5 rounded bg-[#121418] border border-[#F59E0B]/50 text-[#FEF3C7] font-mono text-[10px]">
                        {formatKeybind(pendingConflict.candidate)}
                      </kbd>{" "}
                      is already assigned to{" "}
                      <strong className="text-white">
                        {pendingConflict.conflicts
                          .map((c) => c.label)
                          .join(", ")}
                      </strong>
                      .
                    </div>
                  </div>
                  <div className="flex items-center gap-1.5 shrink-0">
                    {canSwapConflict && (
                      <button
                        type="button"
                        onClick={() => {
                          swapKeybind(
                            pendingConflict.targetId,
                            pendingConflict.conflicts.map((c) => c.id),
                            pendingConflict.candidate
                          );
                          setPendingConflict(null);
                        }}
                        className="h-7 px-2.5 rounded-md bg-[#F59E0B] hover:bg-[#FBBF24] text-[#0E1016] font-semibold text-[11px] flex items-center gap-1 cursor-pointer"
                      >
                        <ArrowLeftRight className="w-3 h-3" />
                        <span>Swap</span>
                      </button>
                    )}
                    <button
                      type="button"
                      onClick={() => {
                        replaceKeybind(
                          pendingConflict.targetId,
                          pendingConflict.conflicts.map((c) => c.id),
                          pendingConflict.candidate
                        );
                        setPendingConflict(null);
                      }}
                      className="h-7 px-2.5 rounded-md bg-[#232732] hover:bg-[#2E3442] border border-[#F59E0B]/50 text-[#FEF3C7] font-medium text-[11px] cursor-pointer"
                    >
                      Replace
                    </button>
                    <button
                      type="button"
                      onClick={() => setPendingConflict(null)}
                      className="h-7 px-2 rounded-md text-[#C9D1DF] hover:text-white hover:bg-[#232732] text-[11px] cursor-pointer"
                    >
                      Cancel
                    </button>
                  </div>
                </div>
              )}
            </div>

            {/* Scrollable Action List */}
            <div className="flex-1 min-h-0 overflow-y-auto px-5 py-3.5 space-y-4">
              {groupedActions.map((group) => (
                <div key={group.title} className="space-y-1.5">
                  <div className="text-[10px] font-semibold uppercase tracking-wider text-[#8F99AB] px-1">
                    {group.title}
                  </div>
                  <div className="rounded-xl bg-[#14171F] border border-[#272D3C] divide-y divide-[#222735]">
                    {group.items.map((action) => {
                      const current = bindings[action.id];
                      const def = DEFAULT_KEYBINDS[action.id];
                      const isListening = listeningId === action.id;
                      const isModified = !bindingsEqual(current, def);
                      const isUnbound = current === null;

                      return (
                        <div
                          key={action.id}
                          className={`px-3 py-2 flex items-center justify-between gap-3 transition-colors ${
                            isListening ? "bg-[#38BDF8]/10" : "hover:bg-[#1B1F2A]"
                          }`}
                        >
                          <div className="flex items-center gap-2.5 min-w-0">
                            {action.accent && (
                              <span
                                aria-hidden="true"
                                style={{ backgroundColor: action.accent }}
                                className="w-2.5 h-2.5 rounded-full shrink-0 border border-white/15"
                              />
                            )}
                            <div className="min-w-0">
                              <div className="flex items-center gap-1.5">
                                <span className="text-xs font-medium text-[#F1F4F9] truncate">
                                  {action.label}
                                </span>
                                {isModified && (
                                  <span
                                    title={`Customized (default: ${formatKeybind(def)})`}
                                    className="w-1.5 h-1.5 rounded-full bg-[#38BDF8] shrink-0"
                                  />
                                )}
                              </div>
                              <div className="text-[10px] text-[#8F99AB] truncate">
                                {action.description}
                              </div>
                            </div>
                          </div>

                          <div className="flex items-center gap-1.5 shrink-0">
                            <button
                              type="button"
                              onClick={() => {
                                setPendingConflict(null);
                                setListeningId(isListening ? null : action.id);
                              }}
                              className={`h-8 min-w-[116px] px-3 rounded-lg border font-mono text-[11px] font-semibold transition-all cursor-pointer ${
                                isListening
                                  ? "bg-[#38BDF8]/20 border-[#38BDF8] text-[#E0F2FE] ring-2 ring-[#38BDF8]/35 animate-pulse"
                                  : isUnbound
                                    ? "bg-[#121418] border-[#2E3442] text-[#6F7B90] hover:border-[#4B556B] hover:text-[#C9D1DF]"
                                    : "bg-[#121418] border-[#343C4F] text-[#F1F4F9] hover:border-[#38BDF8]/70 hover:bg-[#1D222E]"
                              }`}
                            >
                              {isListening
                                ? "Press any key..."
                                : formatKeybind(current)}
                            </button>

                            {!isUnbound && !isListening && (
                              <button
                                type="button"
                                onClick={() => {
                                  setPendingConflict(null);
                                  setKeybind(action.id, null);
                                }}
                                title={`Clear keybind for ${action.label}`}
                                aria-label={`Clear keybind for ${action.label}`}
                                className="h-8 w-8 rounded-lg flex items-center justify-center text-[#6F7B90] hover:text-[#FCA5A5] hover:bg-[#2A1B1E] transition-colors cursor-pointer"
                              >
                                <X className="w-3.5 h-3.5" />
                              </button>
                            )}
                          </div>
                        </div>
                      );
                    })}
                  </div>
                </div>
              ))}
            </div>

            {/* Keybinds Footer: Reset + Export / Import JSON */}
            <div className="px-5 py-3 border-t border-[#272D3C] bg-[#14171F] flex flex-wrap items-center justify-between gap-2 shrink-0">
              <div className="flex items-center gap-1.5">
                <button
                  type="button"
                  onClick={() => {
                    setListeningId(null);
                    setPendingConflict(null);
                    resetCategory(activeCategory);
                    showToast(
                      `Reset ${
                        CATEGORY_TABS.find((c) => c.id === activeCategory)?.label
                      } keybinds to defaults.`
                    );
                  }}
                  className="h-8 px-2.5 rounded-lg bg-[#1E222C] hover:bg-[#2A3040] border border-[#343C4F] text-[#C9D1DF] hover:text-white text-[11px] font-medium flex items-center gap-1.5 transition-colors cursor-pointer"
                >
                  <RotateCcw className="w-3 h-3" />
                  <span>Reset Category</span>
                </button>
                <button
                  type="button"
                  onClick={() => {
                    setListeningId(null);
                    setPendingConflict(null);
                    resetAll();
                    showToast("Reset all keybinds to defaults.");
                  }}
                  className="h-8 px-2.5 rounded-lg bg-[#2A1B1E] hover:bg-[#3A2226] border border-[#FF5A4E]/40 text-[#FCA5A5] hover:text-white text-[11px] font-medium flex items-center gap-1.5 transition-colors cursor-pointer"
                >
                  <RotateCcw className="w-3 h-3" />
                  <span>Reset All</span>
                </button>
              </div>

              <div className="flex items-center gap-1.5">
                <input
                  ref={fileInputRef}
                  type="file"
                  accept=".json,application/json"
                  onChange={handleBrowserFileChange}
                  className="hidden"
                />
                <button
                  type="button"
                  onClick={() => void handleImportJson()}
                  className="h-8 px-2.5 rounded-lg bg-[#1E222C] hover:bg-[#2A3040] border border-[#343C4F] text-[#C9D1DF] hover:text-white text-[11px] font-medium flex items-center gap-1.5 transition-colors cursor-pointer"
                >
                  <Upload className="w-3 h-3 text-[#38BDF8]" />
                  <span>Import .json</span>
                </button>
                <button
                  type="button"
                  onClick={() => void handleExportJson()}
                  className="h-8 px-2.5 rounded-lg bg-[#1E222C] hover:bg-[#2A3040] border border-[#343C4F] text-[#C9D1DF] hover:text-white text-[11px] font-medium flex items-center gap-1.5 transition-colors cursor-pointer"
                >
                  <Download className="w-3 h-3 text-[#34D399]" />
                  <span>Export .json</span>
                </button>
              </div>
            </div>
          </div>
        )}
      </div>
    </div>,
    document.body
  );
}
