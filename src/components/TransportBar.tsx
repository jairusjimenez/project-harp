import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { save } from "@tauri-apps/plugin-dialog";
import {
  Circle,
  Download,
  FolderOpen,
  HelpCircle,
  LayoutTemplate,
  Loader2,
  Mic,
  Minus,
  Music2,
  Pause,
  Pencil,
  Play,
  Plus,
  Redo2,
  Save,
  Settings,
  Sparkles,
  Square,
  Undo2,
  X,
} from "lucide-react";
import { audioApi, isTauriRuntime } from "../lib/audioApi";
import { MUSICAL_KEY_ROOTS } from "../lib/instruments";
import { formatKeybind, formatKeycapShort } from "../lib/keybinds";
import { formatBarBeat, playbackClock } from "../lib/playbackClock";
import { useDawStore } from "../store/useDawStore";
import { useKeybindStore } from "../store/useKeybindStore";
import type { SettingsTab } from "./SettingsModal";

interface TransportBarProps {
  onOpenTemplates: () => void;
  onOpenSongImporter: () => void;
  onOpenSettings: (tab?: SettingsTab) => void;
}

export function TransportBar({
  onOpenTemplates,
  onOpenSongImporter,
  onOpenSettings,
}: TransportBarProps) {
  const isPlaying = useDawStore((s) => s.isPlaying);
  const isRecording = useDawStore((s) => s.isRecording);
  const metronomeEnabled = useDawStore((s) => s.metronomeEnabled);
  const countInEnabled = useDawStore((s) => s.countInEnabled);
  const micDevices = useDawStore((s) => s.micDevices);
  const activeInputDevice = useDawStore((s) => s.activeInputDevice);
  const bpm = useDawStore((s) => s.bpm);
  const musicalKey = useDawStore((s) => s.musicalKey);
  const masterVolume = useDawStore((s) => s.masterVolume);
  const audioBackend = useDawStore((s) => s.audioBackend);
  const projectName = useDawStore((s) => s.projectName);
  const isDirty = useDawStore((s) => s.isDirty);
  const canUndo = useDawStore((s) => s.past.length > 0);
  const canRedo = useDawStore((s) => s.future.length > 0);
  const bindings = useKeybindStore((s) => s.bindings);

  const togglePlay = useDawStore((s) => s.togglePlay);
  const stopTransport = useDawStore((s) => s.stopTransport);
  const toggleRecord = useDawStore((s) => s.toggleRecord);
  const toggleMetronome = useDawStore((s) => s.toggleMetronome);
  const setCountInEnabled = useDawStore((s) => s.setCountInEnabled);
  const selectGlobalInputDevice = useDawStore((s) => s.selectGlobalInputDevice);
  const setBpm = useDawStore((s) => s.setBpm);
  const setMusicalKey = useDawStore((s) => s.setMusicalKey);
  const setMasterVolume = useDawStore((s) => s.setMasterVolume);
  const buildMixdownRequest = useDawStore((s) => s.buildMixdownRequest);
  const saveProject = useDawStore((s) => s.saveProject);
  const openProject = useDawStore((s) => s.openProject);
  const renameProject = useDawStore((s) => s.renameProject);
  const undo = useDawStore((s) => s.undo);
  const redo = useDawStore((s) => s.redo);
  const showToast = useDawStore((s) => s.showToast);

  const timecodeRef = useRef<HTMLSpanElement | null>(null);
  const meterLeftRef = useRef<HTMLDivElement | null>(null);
  const meterRightRef = useRef<HTMLDivElement | null>(null);
  const meterClipRef = useRef<HTMLSpanElement | null>(null);
  const inputMeterSegRefs = useRef<Array<HTMLDivElement | null>>([]);
  const helpBtnRef = useRef<HTMLButtonElement | null>(null);
  const helpPopoverRef = useRef<HTMLDivElement | null>(null);
  const keyBtnRef = useRef<HTMLButtonElement | null>(null);
  const keyPopoverRef = useRef<HTMLDivElement | null>(null);

  const [bpmDraft, setBpmDraft] = useState(String(bpm));
  const [editingBpm, setEditingBpm] = useState(false);
  const [editingProjectName, setEditingProjectName] = useState(false);
  const [projectNameDraft, setProjectNameDraft] = useState(projectName);
  const [shortcutsOpen, setShortcutsOpen] = useState(false);
  const [shortcutsPos, setShortcutsPos] = useState<{ top: number; right: number }>({
    top: 60,
    right: 16,
  });
  const [keyPickerOpen, setKeyPickerOpen] = useState(false);
  const [keyPickerPos, setKeyPickerPos] = useState<{ top: number; left: number }>({
    top: 60,
    left: 240,
  });
  const [exportState, setExportState] = useState<{
    active: boolean;
    percent: number;
    message: string;
  }>({ active: false, percent: 0, message: "" });

  // Sync project name draft when loading a project or template
  useEffect(() => {
    if (!editingProjectName) {
      setProjectNameDraft(projectName);
    }
  }, [projectName, editingProjectName]);

  // Position & dismiss keyboard shortcuts cheatsheet popover
  useLayoutEffect(() => {
    if (!shortcutsOpen || !helpBtnRef.current) return;
    const update = () => {
      if (!helpBtnRef.current) return;
      const rect = helpBtnRef.current.getBoundingClientRect();
      setShortcutsPos({
        top: rect.bottom + 8,
        right: Math.max(12, window.innerWidth - rect.right),
      });
    };
    update();
    window.addEventListener("resize", update);
    return () => window.removeEventListener("resize", update);
  }, [shortcutsOpen]);

  useEffect(() => {
    if (!shortcutsOpen) return;
    const onPointerDown = (e: PointerEvent) => {
      const target = e.target as Node;
      if (
        helpPopoverRef.current?.contains(target) ||
        helpBtnRef.current?.contains(target)
      ) {
        return;
      }
      setShortcutsOpen(false);
    };
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") setShortcutsOpen(false);
    };
    window.addEventListener("pointerdown", onPointerDown);
    window.addEventListener("keydown", onKeyDown);
    return () => {
      window.removeEventListener("pointerdown", onPointerDown);
      window.removeEventListener("keydown", onKeyDown);
    };
  }, [shortcutsOpen]);

  // Position & dismiss Musical Key picker popover
  useLayoutEffect(() => {
    if (!keyPickerOpen || !keyBtnRef.current) return;
    const update = () => {
      if (!keyBtnRef.current) return;
      const rect = keyBtnRef.current.getBoundingClientRect();
      const maxLeft = Math.max(12, window.innerWidth - 316);
      setKeyPickerPos({
        top: rect.bottom + 8,
        left: Math.min(rect.left, maxLeft),
      });
    };
    update();
    window.addEventListener("resize", update);
    return () => window.removeEventListener("resize", update);
  }, [keyPickerOpen]);

  useEffect(() => {
    if (!keyPickerOpen) return;
    const onPointerDown = (e: PointerEvent) => {
      const target = e.target as Node;
      if (
        keyPopoverRef.current?.contains(target) ||
        keyBtnRef.current?.contains(target)
      ) {
        return;
      }
      setKeyPickerOpen(false);
    };
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") setKeyPickerOpen(false);
    };
    window.addEventListener("pointerdown", onPointerDown);
    window.addEventListener("keydown", onKeyDown);
    return () => {
      window.removeEventListener("pointerdown", onPointerDown);
      window.removeEventListener("keydown", onKeyDown);
    };
  }, [keyPickerOpen]);

  // Sync BPM input display whenever store BPM changes (e.g., via Undo/Redo or Open Project)
  useEffect(() => {
    if (!editingBpm) {
      setBpmDraft(String(bpm));
    }
  }, [bpm, editingBpm]);

  // Subscribe to 60fps playback clock directly via DOM ref (0 React re-renders)
  useEffect(() => {
    return playbackClock.subscribe((beat) => {
      if (timecodeRef.current) {
        timecodeRef.current.textContent = formatBarBeat(beat);
      }
    });
  }, []);

  // Poll post-fader stereo master meter directly into DOM refs (0 React re-renders).
  // Uses an in-flight-guarded setTimeout loop and pauses while the window is hidden.
  useEffect(() => {
    let alive = true;
    let timer: number | null = null;
    let smoothL = 0;
    let smoothR = 0;

    const scheduleNext = (ms: number) => {
      if (!alive || document.hidden) return;
      if (timer !== null) window.clearTimeout(timer);
      timer = window.setTimeout(() => void poll(), ms);
    };

    const poll = async () => {
      if (!alive || document.hidden) return;
      try {
        const snap = await audioApi.getMasterMeter();
        if (!alive) return;
        smoothL = Math.max(snap.left, smoothL * 0.72);
        smoothR = Math.max(snap.right, smoothR * 0.72);

        if (meterLeftRef.current) {
          const pctL = Math.min(100, Math.round(smoothL * 100));
          meterLeftRef.current.style.width = `${pctL}%`;
          meterLeftRef.current.style.backgroundColor =
            pctL > 92 ? "#FF5A4E" : pctL > 72 ? "#F59E0B" : "#22C55E";
        }
        if (meterRightRef.current) {
          const pctR = Math.min(100, Math.round(smoothR * 100));
          meterRightRef.current.style.width = `${pctR}%`;
          meterRightRef.current.style.backgroundColor =
            pctR > 92 ? "#FF5A4E" : pctR > 72 ? "#F59E0B" : "#22C55E";
        }
        if (meterClipRef.current) {
          meterClipRef.current.style.opacity = snap.clipping ? "1" : "0.18";
        }
      } catch {
        // ignore transient errors
      }
      scheduleNext(55);
    };

    const onVisibilityChange = () => {
      if (document.hidden) {
        if (timer !== null) {
          window.clearTimeout(timer);
          timer = null;
        }
      } else if (alive) {
        void poll();
      }
    };

    document.addEventListener("visibilitychange", onVisibilityChange);
    if (!document.hidden) {
      void poll();
    }

    return () => {
      alive = false;
      document.removeEventListener("visibilitychange", onVisibilityChange);
      if (timer !== null) window.clearTimeout(timer);
    };
  }, []);

  // Subscribe to ~30fps live mic/guitar input meter events into DOM refs (0 React re-renders)
  useEffect(() => {
    const segCount = 8;
    const paint = (level: number) => {
      const lit = Math.round(Math.max(0, Math.min(1, level)) * segCount);
      for (let i = 0; i < segCount; i++) {
        const el = inputMeterSegRefs.current[i];
        if (!el) continue;
        const on = i < lit;
        if (i >= 7) {
          el.style.backgroundColor = on ? "#EF4444" : "#2A1F24";
        } else if (i >= 5) {
          el.style.backgroundColor = on ? "#F59E0B" : "#29261E";
        } else {
          el.style.backgroundColor = on ? "#22C55E" : "#1C2922";
        }
      }
    };

    let disposed = false;
    let unlisten: (() => void) | null = null;
    void audioApi
      .onMicMeter((snap) => {
        if (!disposed) paint(snap.level);
      })
      .then((fn) => {
        if (disposed) {
          fn();
        } else {
          unlisten = fn;
        }
      });

    return () => {
      disposed = true;
      if (unlisten) unlisten();
    };
  }, []);

  // Listen for Rust offline mixdown / FFmpeg MP3 export progress events
  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | null = null;
    void audioApi
      .onExportProgress((ev) => {
        if (disposed) return;
        if (ev.stage === "done" || ev.stage === "error") {
          setExportState({ active: false, percent: ev.percent, message: ev.message });
        } else {
          setExportState({ active: true, percent: ev.percent, message: ev.message });
        }
      })
      .then((fn) => {
        if (disposed) {
          fn();
        } else {
          unlisten = fn;
        }
      });
    return () => {
      disposed = true;
      if (unlisten) unlisten();
    };
  }, []);

  const commitBpm = () => {
    setEditingBpm(false);
    const parsed = Number.parseInt(bpmDraft, 10);
    if (Number.isFinite(parsed)) {
      void setBpm(parsed, true);
    } else {
      setBpmDraft(String(bpm));
    }
  };

  const handleExportMp3 = async () => {
    if (exportState.active) return;
    if (!isTauriRuntime()) {
      showToast("Export MP3 requires the Project Harp desktop app.");
      return;
    }

    const { tracks } = useDawStore.getState();
    const hasAudioContent = tracks.some(
      (t) => t.notes.length > 0 || t.audioClips.length > 0
    );
    if (!hasAudioContent) {
      showToast("Add some notes or audio clips before exporting to MP3.");
      return;
    }

    const safeDefault = `${projectName.replace(/[^a-zA-Z0-9 _-]/g, "").trim() || "ProjectHarp-Beat"}.mp3`;
    const destPath = await save({
      title: "Export Beat as MP3",
      defaultPath: safeDefault,
      filters: [{ name: "MP3 Audio", extensions: ["mp3"] }],
    });
    if (!destPath) return;

    setExportState({ active: true, percent: 2, message: "Preparing mixdown..." });
    try {
      const req = buildMixdownRequest(320);
      const res = await audioApi.exportProjectMp3(destPath, req);
      const kb = Math.max(1, Math.round(res.sizeBytes / 1024));
      showToast(
        `Exported ${res.format.toUpperCase()} (${res.durationSecs.toFixed(1)}s, ${kb} KB)`
      );
    } catch (err) {
      showToast(`Export failed: ${String(err)}`);
    } finally {
      setExportState({ active: false, percent: 0, message: "" });
    }
  };

  const commitProjectName = () => {
    setEditingProjectName(false);
    if (projectNameDraft.trim() && projectNameDraft.trim() !== projectName) {
      renameProject(projectNameDraft.trim());
    } else {
      setProjectNameDraft(projectName);
    }
  };

  return (
    <header className="safe-top console-panel h-14 shrink-0 bg-[#1A1D24] border-b border-[#2E3442] px-2.5 sm:px-4 flex items-center justify-between gap-2 overflow-x-auto">
      {/* Left: Brand + Project Save/Open + Core Transport Controls */}
      <div className="flex items-center gap-2 sm:gap-2.5 shrink-0">
        <div className="flex items-center gap-2 pr-2 border-r border-[#2E3442]">
          <div
            className="w-7 h-7 rounded-md bg-[#121418] border border-[#2E3442] flex items-center justify-center gap-[2px] px-1 shrink-0"
            aria-hidden="true"
          >
            <span className="w-[2.5px] h-2 rounded-full bg-[#F59E0B]" />
            <span className="w-[2.5px] h-3.5 rounded-full bg-[#38BDF8]" />
            <span className="w-[2.5px] h-4 rounded-full bg-[#FF5A4E]" />
            <span className="w-[2.5px] h-3 rounded-full bg-[#34D399]" />
            <span className="w-[2.5px] h-2 rounded-full bg-[#A78BFA]" />
          </div>
          <div className="hidden md:flex flex-col leading-tight max-w-[138px]">
            <span className="font-semibold text-xs tracking-tight text-[#F1F4F9] truncate">
              Project Harp
            </span>
            {editingProjectName ? (
              <input
                type="text"
                autoFocus
                value={projectNameDraft}
                aria-label="Project name"
                onChange={(e) => setProjectNameDraft(e.target.value)}
                onBlur={commitProjectName}
                onKeyDown={(e) => {
                  if (e.key === "Enter") {
                    e.currentTarget.blur();
                  } else if (e.key === "Escape") {
                    setProjectNameDraft(projectName);
                    setEditingProjectName(false);
                  }
                }}
                className="w-full bg-[#121418] text-[10px] text-[#F1F4F9] px-1 py-0 rounded border border-[#38BDF8] focus:outline-none"
              />
            ) : (
              <button
                type="button"
                onClick={() => {
                  setProjectNameDraft(projectName);
                  setEditingProjectName(true);
                }}
                className="group/pname text-[10px] text-[#8F99AB] hover:text-[#F1F4F9] truncate flex items-center gap-1 text-left cursor-pointer"
                title={
                  isDirty
                    ? `${projectName} (unsaved changes) — click to rename`
                    : `${projectName} — click to rename`
                }
              >
                <span className="truncate">{projectName}</span>
                {isDirty && (
                  <span
                    className="w-1.5 h-1.5 rounded-full bg-[#F59E0B] shrink-0"
                    aria-label="Unsaved changes"
                  />
                )}
                <Pencil className="w-2.5 h-2.5 opacity-0 group-hover/pname:opacity-75 shrink-0 transition-opacity" />
              </button>
            )}
          </div>
        </div>

        {/* Project Open / Save */}
        <div
          className="flex items-center gap-0.5 bg-[#121418] p-1 rounded-lg border border-[#2E3442]"
          role="group"
          aria-label="Project file controls"
        >
          <button
            type="button"
            onClick={() => void openProject()}
            title="Open Project folder (Ctrl+O)"
            aria-label="Open Project"
            className="h-9 min-w-[36px] px-2.5 rounded-md flex items-center justify-center gap-1 text-xs text-[#C9D1DF] hover:text-white hover:bg-[#232732] transition-colors cursor-pointer"
          >
            <FolderOpen className="w-3.5 h-3.5 text-[#38BDF8]" />
            <span className="hidden 2xl:inline">Open</span>
          </button>
          <button
            type="button"
            onClick={() => void saveProject(false)}
            title={
              isDirty
                ? "Save Project (Ctrl+S) — Unsaved changes"
                : "Save Project (Ctrl+S)"
            }
            aria-label="Save Project"
            className="relative h-9 min-w-[36px] px-2.5 rounded-md flex items-center justify-center gap-1 text-xs text-[#C9D1DF] hover:text-white hover:bg-[#232732] transition-colors cursor-pointer"
          >
            <Save className="w-3.5 h-3.5 text-[#34D399]" />
            <span className="hidden 2xl:inline">Save</span>
            {isDirty && (
              <span
                className="w-1.5 h-1.5 rounded-full bg-[#F59E0B] absolute top-1 right-1"
                aria-hidden="true"
              />
            )}
          </button>
          <button
            type="button"
            onClick={onOpenTemplates}
            title="Starter Beat Templates"
            aria-label="Templates"
            className="h-9 min-w-[36px] px-2.5 rounded-md flex items-center justify-center gap-1 text-xs text-[#C9D1DF] hover:text-white hover:bg-[#232732] transition-colors cursor-pointer"
          >
            <LayoutTemplate className="w-3.5 h-3.5 text-[#F59E0B]" />
            <span className="hidden lg:inline">Templates</span>
          </button>
          <button
            type="button"
            onClick={onOpenSongImporter}
            title="Import a song (.mp3/.wav or link) and split into tracks"
            aria-label="Import Song"
            className="h-9 min-w-[36px] px-2.5 rounded-md flex items-center justify-center gap-1 text-xs text-[#C9D1DF] hover:text-white hover:bg-[#232732] transition-colors cursor-pointer"
          >
            <Sparkles className="w-3.5 h-3.5 text-[#A78BFA]" />
            <span className="hidden xl:inline">Import Song</span>
          </button>
        </div>

        <div
          className="flex items-center gap-1 bg-[#121418] p-1 rounded-lg border border-[#2E3442]"
          role="group"
          aria-label="Playback transport"
        >
          <button
            type="button"
            onClick={() => void togglePlay()}
            title={`${isPlaying ? "Pause" : "Play"} (${formatKeybind(bindings.playPause)})`}
            aria-label={isPlaying ? "Pause" : "Play"}
            className={`h-9 min-w-[38px] px-2.5 sm:px-3 rounded-md flex items-center justify-center gap-1.5 text-xs font-medium transition-colors cursor-pointer ${
              isPlaying
                ? "bg-[#22C55E] text-[#0B140E] shadow-[0_0_12px_rgba(34,197,94,0.35)]"
                : "bg-[#232732] text-[#F1F4F9] hover:bg-[#2E3442]"
            }`}
          >
            {isPlaying ? (
              <Pause className="w-4 h-4 fill-current" />
            ) : (
              <Play className="w-4 h-4 fill-current" />
            )}
            <span className="hidden md:inline">
              {isPlaying ? "Pause" : "Play"}
            </span>
          </button>

          <button
            type="button"
            onClick={() => void stopTransport()}
            title={`Stop & return to bar 1 (${formatKeybind(bindings.stop)})`}
            aria-label="Stop"
            className="h-9 w-8 sm:w-9 rounded-md flex items-center justify-center text-[#C9D1DF] hover:text-white hover:bg-[#232732] transition-colors cursor-pointer"
          >
            <Square className="w-3.5 h-3.5 fill-current" />
          </button>

          <button
            type="button"
            onClick={toggleRecord}
            title={`${isRecording ? "Stop recording" : "Record"} (${formatKeybind(bindings.record)})`}
            aria-label="Record"
            className={`h-9 w-8 sm:w-9 rounded-md flex items-center justify-center transition-colors cursor-pointer ${
              isRecording
                ? "bg-[#FF5A4E]/20 text-[#FF5A4E] ring-1 ring-[#FF5A4E]/60"
                : "text-[#C9D1DF] hover:text-[#FF5A4E] hover:bg-[#232732]"
            }`}
          >
            <Circle
              className={`w-3.5 h-3.5 fill-current ${
                isRecording ? "animate-pulse" : ""
              }`}
            />
          </button>
        </div>

        {/* Live 60fps Bar:Beat.Step Readout */}
        <div
          className="lcd-well h-10 px-2.5 rounded-lg border border-[#2E3442] flex flex-col justify-center min-w-[76px]"
          title="Current position (Bar : Beat . Step)"
        >
          <span className="text-[9px] leading-none text-[#8F99AB]">Bar : Beat</span>
          <span
            ref={timecodeRef}
            className="text-sm font-semibold tabular-nums text-[#F1F4F9] leading-tight mt-0.5"
          >
            1:1.1
          </span>
        </div>

        {audioBackend === "offline" && (
          <span
            role="status"
            title="Audio output device unavailable — check your system speakers or headphones"
            className="h-7 px-2 rounded-md bg-[#F59E0B]/15 border border-[#F59E0B]/50 text-[10px] font-semibold text-[#FCD34D] flex items-center gap-1 shrink-0"
          >
            <span className="w-1.5 h-1.5 rounded-full bg-[#F59E0B]" />
            <span>Audio Offline</span>
          </span>
        )}
      </div>

      {/* Center: BPM + Metronome Click */}
      <div className="flex items-center gap-1.5 sm:gap-2 shrink-0">
        <div
          className="lcd-well h-10 flex items-center border border-[#2E3442] rounded-lg px-1 gap-0.5"
          aria-label="Tempo in beats per minute"
        >
          <button
            type="button"
            onClick={() => void setBpm(bpm - 1, true)}
            aria-label="Decrease BPM"
            title="Decrease tempo by 1 BPM"
            className="h-9 w-8 sm:w-9 rounded flex items-center justify-center text-[#8F99AB] hover:text-white hover:bg-[#232732] cursor-pointer"
          >
            <Minus className="w-3.5 h-3.5" />
          </button>

          <div className="flex items-baseline gap-1 px-0.5 sm:px-1">
            <input
              type="text"
              inputMode="numeric"
              aria-label="BPM"
              value={bpmDraft}
              onFocus={() => setEditingBpm(true)}
              onChange={(e) =>
                setBpmDraft(e.target.value.replace(/[^0-9]/g, ""))
              }
              onBlur={commitBpm}
              onKeyDown={(e) => {
                if (e.key === "Enter") {
                  e.currentTarget.blur();
                } else if (e.key === "Escape") {
                  setBpmDraft(String(bpm));
                  setEditingBpm(false);
                  e.currentTarget.blur();
                }
              }}
              className="w-9 sm:w-10 bg-transparent text-center text-sm font-semibold tabular-nums text-[#F1F4F9] focus:outline-none focus:bg-[#232732] rounded"
            />
            <span className="text-[10px] text-[#8F99AB] font-medium">BPM</span>
          </div>

          <button
            type="button"
            onClick={() => void setBpm(bpm + 1, true)}
            aria-label="Increase BPM"
            title="Increase tempo by 1 BPM"
            className="h-9 w-8 sm:w-9 rounded flex items-center justify-center text-[#8F99AB] hover:text-white hover:bg-[#232732] cursor-pointer"
          >
            <Plus className="w-3.5 h-3.5" />
          </button>

          <div
            className="flex flex-col border-l border-[#2E3442] pl-1 ml-0.5 gap-0.5"
            role="group"
            aria-label="Half-time or double-time BPM"
          >
            <button
              type="button"
              disabled={bpm >= 240}
              onClick={() => void setBpm(Math.min(240, Math.round(bpm * 2)), true)}
              title="Double-time (×2 BPM)"
              aria-label="Double BPM"
              className="coarse-touch-chip h-4 px-1.5 rounded text-[9px] font-bold leading-none text-[#8F99AB] hover:text-white hover:bg-[#232732] disabled:opacity-35 cursor-pointer"
            >
              ×2
            </button>
            <button
              type="button"
              disabled={bpm <= 40}
              onClick={() => void setBpm(Math.max(40, Math.round(bpm / 2)), true)}
              title="Half-time (÷2 BPM)"
              aria-label="Halve BPM"
              className="coarse-touch-chip h-4 px-1.5 rounded text-[9px] font-bold leading-none text-[#8F99AB] hover:text-white hover:bg-[#232732] disabled:opacity-35 cursor-pointer"
            >
              ÷2
            </button>
          </div>
        </div>

        {/* Detected / Project Musical Key Pill */}
        <button
          ref={keyBtnRef}
          type="button"
          onClick={() => setKeyPickerOpen((o) => !o)}
          aria-expanded={keyPickerOpen}
          title={
            musicalKey
              ? `Project Key: ${musicalKey} (click to change or clear)`
              : "Set or detect project Musical Key for scale highlighting"
          }
          className={`h-10 px-2.5 rounded-lg border text-xs font-medium flex items-center gap-1.5 transition-colors cursor-pointer ${
            musicalKey
              ? "bg-[#A78BFA]/15 border-[#A78BFA]/50 text-[#DDD6FE]"
              : "bg-[#121418] border-[#2E3442] text-[#8F99AB] hover:text-[#F1F4F9] hover:bg-[#232732]"
          }`}
        >
          <Music2 className="w-3.5 h-3.5 shrink-0" />
          <span className="whitespace-nowrap">
            Key: <strong className="font-semibold">{musicalKey ?? "—"}</strong>
          </span>
        </button>

        {keyPickerOpen &&
          createPortal(
            <div
              ref={keyPopoverRef}
              role="dialog"
              aria-label="Select Project Musical Key"
              style={{ top: keyPickerPos.top, left: keyPickerPos.left }}
              className="fixed z-[9999] w-[304px] rounded-xl bg-[#181B24] border border-[#343C4F] shadow-2xl p-3 space-y-2.5"
            >
              <div className="flex items-center justify-between">
                <span className="text-xs font-semibold text-[#F1F4F9]">
                  Project Musical Key
                </span>
                <div className="flex items-center gap-1.5">
                  {musicalKey && (
                    <button
                      type="button"
                      onClick={() => {
                        setMusicalKey(null);
                        setKeyPickerOpen(false);
                      }}
                      className="text-[11px] text-[#8F99AB] hover:text-white px-1.5 py-0.5 rounded hover:bg-[#232732] cursor-pointer"
                    >
                      Clear
                    </button>
                  )}
                  <button
                    type="button"
                    onClick={() => setKeyPickerOpen(false)}
                    aria-label="Close key picker"
                    className="h-6 w-6 rounded flex items-center justify-center text-[#8F99AB] hover:text-white hover:bg-[#232732] cursor-pointer"
                  >
                    <X className="w-3.5 h-3.5" />
                  </button>
                </div>
              </div>

              <div className="space-y-2">
                <div>
                  <div className="text-[10px] font-semibold uppercase tracking-wider text-[#8F99AB] mb-1">
                    Major Keys
                  </div>
                  <div className="grid grid-cols-6 gap-1">
                    {MUSICAL_KEY_ROOTS.map((root) => {
                      const label = `${root} Major`;
                      const active = musicalKey === label;
                      return (
                        <button
                          key={label}
                          type="button"
                          onClick={() => {
                            setMusicalKey(label);
                            setKeyPickerOpen(false);
                          }}
                          className={`h-7 rounded text-[11px] font-semibold transition-colors cursor-pointer ${
                            active
                              ? "bg-[#A78BFA] text-[#0E1016]"
                              : "bg-[#121418] text-[#C9D1DF] hover:bg-[#232732] border border-[#2E3442]"
                          }`}
                        >
                          {root}
                        </button>
                      );
                    })}
                  </div>
                </div>

                <div>
                  <div className="text-[10px] font-semibold uppercase tracking-wider text-[#8F99AB] mb-1">
                    Minor Keys
                  </div>
                  <div className="grid grid-cols-6 gap-1">
                    {MUSICAL_KEY_ROOTS.map((root) => {
                      const label = `${root} Minor`;
                      const active = musicalKey === label;
                      return (
                        <button
                          key={label}
                          type="button"
                          onClick={() => {
                            setMusicalKey(label);
                            setKeyPickerOpen(false);
                          }}
                          className={`h-7 rounded text-[11px] font-semibold transition-colors cursor-pointer ${
                            active
                              ? "bg-[#A78BFA] text-[#0E1016]"
                              : "bg-[#121418] text-[#C9D1DF] hover:bg-[#232732] border border-[#2E3442]"
                          }`}
                        >
                          {root}m
                        </button>
                      );
                    })}
                  </div>
                </div>
              </div>

              <p className="text-[10px] text-[#8F99AB] leading-relaxed">
                Tip: Importing a song detects the key automatically. Turn on{" "}
                <span className="text-[#DDD6FE]">Highlight Scale Keys</span> in
                the piano dock to jam in key.
              </p>
            </div>,
            document.body
          )}

        <button
          type="button"
          onClick={() => void toggleMetronome()}
          aria-pressed={metronomeEnabled}
          title={`Toggle metronome click track (${formatKeybind(bindings.toggleMetronome)})`}
          className={`h-10 px-2.5 rounded-lg border text-xs font-medium flex items-center gap-1.5 transition-colors cursor-pointer ${
            metronomeEnabled
              ? "bg-[#F59E0B]/15 border-[#F59E0B]/50 text-[#FCD34D]"
              : "bg-[#121418] border-[#2E3442] text-[#8F99AB] hover:text-[#F1F4F9] hover:bg-[#232732]"
          }`}
        >
          <svg
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            strokeWidth="2"
            strokeLinecap="round"
            strokeLinejoin="round"
            aria-hidden="true"
            className="w-4 h-4 shrink-0"
          >
            <path d="M5 20h14l-3.2-15a1 1 0 0 0-1-.8H9.2a1 1 0 0 0-1 .8L5 20Z" />
            <path d="M12 16 17 7" />
            <circle cx="15.2" cy="10.2" r="1.2" fill="currentColor" stroke="none" />
          </svg>
          <span className="hidden sm:inline">Metronome</span>
        </button>

        {/* 4-Beat Count-In Toggle */}
        <button
          type="button"
          onClick={() => setCountInEnabled(!countInEnabled)}
          aria-pressed={countInEnabled}
          title={
            countInEnabled
              ? "4-Beat Count-In ON: plays 4 metronome clicks before live recording starts"
              : "4-Beat Count-In OFF: live recording starts immediately"
          }
          className={`h-10 px-2 rounded-lg border text-[11px] font-semibold flex items-center gap-1 transition-colors cursor-pointer ${
            countInEnabled
              ? "bg-[#FF5A4E]/15 border-[#FF5A4E]/50 text-[#FCA5A5]"
              : "bg-[#121418] border-[#2E3442] text-[#8F99AB] hover:text-[#F1F4F9] hover:bg-[#232732]"
          }`}
        >
          <span className="tabular-nums">4-Beat</span>
        </button>

        {/* Quick Audio Input Device Selector + Live Input Level Meter */}
        <div
          className="hidden md:flex items-center gap-1.5 h-10 px-2 rounded-lg bg-[#121418] border border-[#2E3442]"
          title="Live audio input device (Mic or USB Audio Interface for Direct Guitar)"
        >
          <Mic className="w-3.5 h-3.5 text-[#FB7185] shrink-0" />
          <select
            value={activeInputDevice ?? ""}
            aria-label="Audio input device"
            onChange={(e) => {
              void selectGlobalInputDevice(
                e.target.value === "" ? null : e.target.value
              );
              e.currentTarget.blur();
            }}
            className="h-7 max-w-[96px] lg:max-w-[118px] bg-transparent text-[11px] text-[#E2E8F0] truncate focus:outline-none cursor-pointer"
          >
            <option value="" className="bg-[#181B24]">
              Default Input
            </option>
            {micDevices.map((dev) => (
              <option key={dev.id} value={dev.name} className="bg-[#181B24]">
                {dev.isDefault ? `★ ${dev.name}` : dev.name}
              </option>
            ))}
          </select>
          <div
            role="meter"
            aria-label="Live input level"
            className="flex items-center gap-[2px] h-3 px-1 rounded bg-[#0D1017] border border-[#262C38]"
          >
            {Array.from({ length: 8 }, (_, idx) => (
              <div
                key={idx}
                ref={(el) => {
                  inputMeterSegRefs.current[idx] = el;
                }}
                className="w-1 h-2 rounded-[1px] bg-[#1C2922]"
              />
            ))}
          </div>
        </div>
      </div>

      {/* Right: Master Volume + Stereo Meter + Undo/Redo + Export MP3 */}
      <div className="flex items-center gap-2 shrink-0">
        {/* Master Volume & Live Stereo Level Meter */}
        <div
          className="h-10 px-2.5 rounded-lg bg-[#121418] border border-[#2E3442] flex items-center gap-2"
          title={`Master Volume: ${masterVolume}%`}
        >
          <div className="flex flex-col gap-0.5">
            <div className="flex items-center justify-between gap-2">
              <span className="text-[9px] font-semibold uppercase tracking-wider text-[#8F99AB]">
                Master
              </span>
              <span className="text-[10px] font-medium tabular-nums text-[#C9D1DF]">
                {masterVolume}%
              </span>
            </div>
            <input
              type="range"
              min={0}
              max={100}
              value={masterVolume}
              aria-label="Master volume"
              onChange={(e) => setMasterVolume(Number(e.target.value))}
              className="studio-slider w-16 sm:w-20"
            />
          </div>

          {/* Stereo L/R Level Meter (DOM-ref driven, 0 React re-renders) */}
          <div
            className="flex flex-col gap-[3px] w-12 sm:w-14"
            aria-label="Master stereo level meter"
          >
            <div className="h-[5px] w-full rounded-full bg-[#1E222B] overflow-hidden">
              <div
                ref={meterLeftRef}
                style={{ width: "0%" }}
                className="h-full rounded-full bg-[#22C55E] transition-[width] duration-75"
              />
            </div>
            <div className="h-[5px] w-full rounded-full bg-[#1E222B] overflow-hidden">
              <div
                ref={meterRightRef}
                style={{ width: "0%" }}
                className="h-full rounded-full bg-[#22C55E] transition-[width] duration-75"
              />
            </div>
          </div>

          <span
            ref={meterClipRef}
            title="Master peak clip indicator"
            style={{ opacity: 0.18 }}
            className="w-1.5 h-3.5 rounded-full bg-[#FF5A4E] shrink-0"
          />
        </div>

        <div
          className="flex items-center gap-0.5 bg-[#121418] p-1 rounded-lg border border-[#2E3442]"
          role="group"
          aria-label="History controls"
        >
          <button
            type="button"
            onClick={undo}
            disabled={!canUndo}
            title={`Undo (${formatKeybind(bindings.undo)})`}
            aria-label="Undo"
            className="h-9 w-9 rounded-md flex items-center justify-center text-[#C9D1DF] hover:text-white hover:bg-[#232732] disabled:opacity-35 disabled:hover:bg-transparent disabled:cursor-not-allowed cursor-pointer"
          >
            <Undo2 className="w-4 h-4" />
          </button>
          <button
            type="button"
            onClick={redo}
            disabled={!canRedo}
            title={`Redo (${formatKeybind(bindings.redo)})`}
            aria-label="Redo"
            className="h-9 w-9 rounded-md flex items-center justify-center text-[#C9D1DF] hover:text-white hover:bg-[#232732] disabled:opacity-35 disabled:hover:bg-transparent disabled:cursor-not-allowed cursor-pointer"
          >
            <Redo2 className="w-4 h-4" />
          </button>
          <button
            ref={helpBtnRef}
            type="button"
            onClick={() => setShortcutsOpen((v) => !v)}
            aria-expanded={shortcutsOpen}
            title="Keyboard shortcuts"
            aria-label="Keyboard shortcuts"
            className={`h-9 w-9 rounded-md flex items-center justify-center transition-colors cursor-pointer ${
              shortcutsOpen
                ? "bg-[#232732] text-[#38BDF8]"
                : "text-[#8F99AB] hover:text-white hover:bg-[#232732]"
            }`}
          >
            <HelpCircle className="w-4 h-4" />
          </button>
          <button
            type="button"
            onClick={() => {
              setShortcutsOpen(false);
              onOpenSettings("general");
            }}
            title="Settings & Keybinds"
            aria-label="Settings"
            className="h-9 w-9 rounded-md flex items-center justify-center text-[#8F99AB] hover:text-white hover:bg-[#232732] transition-colors cursor-pointer"
          >
            <Settings className="w-4 h-4" />
          </button>
        </div>

        <button
          type="button"
          disabled={exportState.active}
          onClick={() => void handleExportMp3()}
          title={
            exportState.active
              ? exportState.message
              : "Render all active tracks + FX and export as 320 kbps MP3"
          }
          className={`relative overflow-hidden h-10 px-3 rounded-lg border text-xs font-medium flex items-center gap-1.5 transition-colors cursor-pointer ${
            exportState.active
              ? "bg-[#1A2433] border-[#38BDF8]/60 text-[#7DD3FC] cursor-wait"
              : "bg-[#232732] hover:bg-[#2E3442] border-[#3D4557] text-[#F1F4F9]"
          }`}
        >
          {exportState.active && (
            <span
              aria-hidden="true"
              style={{ width: `${exportState.percent}%` }}
              className="absolute inset-y-0 left-0 bg-[#38BDF8]/25 transition-[width] duration-150 pointer-events-none"
            />
          )}
          {exportState.active ? (
            <Loader2 className="relative w-3.5 h-3.5 text-[#38BDF8] animate-spin shrink-0" />
          ) : (
            <Download className="relative w-3.5 h-3.5 text-[#38BDF8] shrink-0" />
          )}
          <span className="relative tabular-nums truncate max-w-[170px]">
            {exportState.active
              ? `${exportState.message || "Exporting"} (${exportState.percent}%)`
              : "Export MP3"}
          </span>
        </button>
      </div>

      {shortcutsOpen &&
        createPortal(
          <div
            ref={helpPopoverRef}
            role="dialog"
            aria-label="Keyboard shortcuts"
            style={{ top: shortcutsPos.top, right: shortcutsPos.right }}
            className="fixed z-50 w-72 rounded-xl bg-[#181B24] border border-[#343C4F] shadow-2xl p-3 text-xs"
          >
            <div className="flex items-center justify-between pb-2 mb-2 border-b border-[#272D3C]">
              <span className="font-semibold text-[#F1F4F9]">
                Keyboard Shortcuts
              </span>
              <button
                type="button"
                onClick={() => setShortcutsOpen(false)}
                aria-label="Close shortcuts"
                className="text-[#8F99AB] hover:text-white cursor-pointer p-0.5"
              >
                <X className="w-3.5 h-3.5" />
              </button>
            </div>
            <div className="flex flex-col gap-1.5 text-[11px]">
              {[
                ["Play / Pause", formatKeybind(bindings.playPause)],
                ["Stop & Bar 1", formatKeybind(bindings.stop)],
                ["Record", formatKeybind(bindings.record)],
                ["Metronome", formatKeybind(bindings.toggleMetronome)],
                ["Snap to Grid", formatKeybind(bindings.toggleSnap)],
                ["Toggle Loop", formatKeybind(bindings.toggleLoop)],
                [
                  "Undo / Redo",
                  `${formatKeybind(bindings.undo)} / ${formatKeybind(bindings.redo)}`,
                ],
                ["Save / Open", "Ctrl + S / Ctrl + O"],
                ["Delete Selected", "Delete / Backspace"],
                [
                  "Shift Octave",
                  `${formatKeycapShort(bindings.octaveDown)} / ${formatKeycapShort(bindings.octaveUp)}`,
                ],
                ["1-Key Chords", formatKeybind(bindings.toggleOneKeyChords)],
              ].map(([label, keys]) => (
                <div
                  key={label}
                  className="flex items-center justify-between gap-2"
                >
                  <span className="text-[#9BA5B8]">{label}</span>
                  <kbd className="px-1.5 py-0.5 rounded bg-[#121418] border border-[#2E3442] text-[10px] font-mono text-[#E2E8F0]">
                    {keys}
                  </kbd>
                </div>
              ))}
            </div>
            <button
              type="button"
              onClick={() => {
                setShortcutsOpen(false);
                onOpenSettings("keybinds");
              }}
              className="mt-3 w-full h-8 rounded-lg bg-[#232732] hover:bg-[#2E3442] border border-[#343C4F] text-[#7DD3FC] hover:text-white text-[11px] font-medium transition-colors cursor-pointer"
            >
              Customize Keybinds...
            </button>
          </div>,
          document.body
        )}
    </header>
  );
}
