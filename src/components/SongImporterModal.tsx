import { useEffect, useState } from "react";
import { createPortal } from "react-dom";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { open as openFileDialog } from "@tauri-apps/plugin-dialog";
import {
  AlertCircle,
  CheckCircle2,
  Cpu,
  Download,
  FileAudio,
  Layers,
  Link2,
  Loader2,
  Music2,
  Sparkles,
  Upload,
  Wand2,
  X,
} from "lucide-react";
import { audioApi, isTauriRuntime } from "../lib/audioApi";
import { useDawStore } from "../store/useDawStore";
import type {
  SongImportProgressEvent,
  SongImportToolsStatus,
  StemMode,
} from "../types/daw";

interface SongImporterModalProps {
  open: boolean;
  onClose: () => void;
}

type SourceTab = "file" | "url";

const SUPPORTED_SONG_EXTS = new Set(["mp3", "wav", "flac", "ogg", "m4a", "mid", "midi"]);
const MIDI_EXTS = new Set(["mid", "midi"]);

function isMidiPath(path: string): boolean {
  const ext = path.split(".").pop()?.toLowerCase() ?? "";
  return MIDI_EXTS.has(ext);
}

const STAGE_LABELS: Record<string, string> = {
  preparing: "Preparing",
  downloading: "Downloading",
  converting: "Converting Audio",
  separating: "Separating Stems",
  transcribing: "Transcribing MIDI",
  boosting_drums: "Boosting Drums",
  analyzing: "Analyzing BPM & Key",
  done: "Complete",
  cancelled: "Cancelled",
  error: "Error",
};

export function SongImporterModal({ open, onClose }: SongImporterModalProps) {
  const importSongStems = useDawStore((s) => s.importSongStems);
  const importMidiFile = useDawStore((s) => s.importMidiFile);
  const setActiveDockTab = useDawStore((s) => s.setActiveDockTab);
  const showToast = useDawStore((s) => s.showToast);
  const soundfont = useDawStore((s) => s.soundfont);

  const [sourceTab, setSourceTab] = useState<SourceTab>("file");
  const [selectedFilePath, setSelectedFilePath] = useState<string>("");
  const [urlInput, setUrlInput] = useState<string>("");
  const [stemMode, setStemMode] = useState<StemMode>("full_midi");
  const [detectBpmAndMidi, setDetectBpmAndMidi] = useState<boolean>(false);
  const [drumAndBassBoost, setDrumAndBassBoost] = useState<boolean>(true);
  const [autoApplyFx, setAutoApplyFx] = useState<boolean>(true);
  const [isDragging, setIsDragging] = useState<boolean>(false);

  const [tools, setTools] = useState<SongImportToolsStatus | null>(null);
  const [installingYtDlp, setInstallingYtDlp] = useState<boolean>(false);

  const [running, setRunning] = useState<boolean>(false);
  const [progress, setProgress] = useState<SongImportProgressEvent | null>(
    null
  );
  const [errorMessage, setErrorMessage] = useState<string | null>(null);

  // Refresh tool availability whenever the modal opens
  useEffect(() => {
    if (!open) return;
    setErrorMessage(null);
    void audioApi.checkSongImportTools().then(setTools);
  }, [open]);

  // Listen to live backend progress events while modal is open
  useEffect(() => {
    if (!open) return;
    let unlisten: (() => void) | null = null;
    let disposed = false;
    void audioApi
      .onSongImportProgress((ev) => {
        if (!disposed) setProgress(ev);
      })
      .then((fn) => {
        if (disposed) fn();
        else unlisten = fn;
      });
    return () => {
      disposed = true;
      if (unlisten) unlisten();
    };
  }, [open]);

  // Listen for native Tauri v2 drag-and-drop file paths while modal is open
  useEffect(() => {
    if (!open || !isTauriRuntime()) return;
    let unlisten: (() => void) | null = null;
    let disposed = false;

    void getCurrentWebview()
      .onDragDropEvent((event) => {
        if (disposed) return;
        if (event.payload.type === "over" || event.payload.type === "enter") {
          setIsDragging(true);
        } else if (event.payload.type === "leave") {
          setIsDragging(false);
        } else if (event.payload.type === "drop") {
          setIsDragging(false);
          if (running || installingYtDlp) return;
          const first = event.payload.paths.find((p) => {
            const ext = p.split(".").pop()?.toLowerCase() ?? "";
            return SUPPORTED_SONG_EXTS.has(ext);
          });
          if (first) {
            setSelectedFilePath(first);
            setSourceTab("file");
            setErrorMessage(null);
          } else if (event.payload.paths.length > 0) {
            setErrorMessage(
              "Unsupported file type. Drop an .mp3, .wav, .flac, .ogg, .m4a, or .mid file."
            );
          }
        }
      })
      .then((fn) => {
        if (disposed) fn();
        else unlisten = fn;
      });

    return () => {
      disposed = true;
      if (unlisten) unlisten();
    };
  }, [open, running, installingYtDlp]);

  // Escape closes modal when idle
  useEffect(() => {
    if (!open) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !running && !installingYtDlp) {
        e.preventDefault();
        onClose();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [open, running, installingYtDlp, onClose]);

  if (!open) return null;

  const handleBrowseFile = async () => {
    if (!isTauriRuntime()) {
      showToast("Song Import runs inside the desktop app.");
      return;
    }
    const picked = await openFileDialog({
      title: "Choose a Song (.mp3, .wav) or MIDI (.mid)",
      multiple: false,
      filters: [
        {
          name: "Audio & MIDI Files",
          extensions: ["mp3", "wav", "flac", "ogg", "m4a", "mid", "midi"],
        },
      ],
    });
    if (typeof picked === "string" && picked.length > 0) {
      setSelectedFilePath(picked);
      setSourceTab("file");
      setErrorMessage(null);
    }
  };

  const handleInstallYtDlp = async () => {
    if (installingYtDlp || running) return;
    setInstallingYtDlp(true);
    setErrorMessage(null);
    try {
      const updated = await audioApi.installYtDlp();
      setTools(updated);
      showToast("yt-dlp installed — you can now import media links!");
    } catch (err) {
      setErrorMessage(String(err));
    } finally {
      setInstallingYtDlp(false);
    }
  };

  const selectedIsMidi =
    sourceTab === "file" &&
    selectedFilePath.trim().length > 0 &&
    isMidiPath(selectedFilePath.trim());

  const usesAiMidi = stemMode === "full_midi" || stemMode === "stems_and_midi";

  const handleStartImport = async () => {
    if (running || installingYtDlp) return;
    setErrorMessage(null);

    if (sourceTab === "file" && !selectedFilePath.trim()) {
      setErrorMessage("Please choose an .mp3, .wav, or .mid file first.");
      return;
    }
    if (sourceTab === "url" && !urlInput.trim()) {
      setErrorMessage("Please paste a media URL first.");
      return;
    }

    // Fast pure-Rust Standard MIDI File (.mid) import
    if (selectedIsMidi) {
      setRunning(true);
      setProgress({
        stage: "preparing",
        percent: 35,
        message: "Parsing MIDI tracks...",
        logLine: null,
      });
      try {
        const parsed = await audioApi.importMidiFile(
          selectedFilePath.trim(),
          null,
          false
        );
        await importMidiFile(parsed, {
          applyDetectedBpm: true,
          autoApplyFx,
        });
        setRunning(false);
        setProgress(null);
        onClose();
      } catch (err) {
        setRunning(false);
        setProgress(null);
        setErrorMessage(String(err));
      }
      return;
    }

    const request =
      sourceTab === "file"
        ? {
            source: { kind: "localFile" as const, path: selectedFilePath.trim() },
            stemMode,
            detectBpmAndMidi,
            drumAndBassBoost,
            autoApplyFx,
          }
        : {
            source: { kind: "url" as const, url: urlInput.trim() },
            stemMode,
            detectBpmAndMidi,
            drumAndBassBoost,
            autoApplyFx,
          };

    setRunning(true);
    setProgress({
      stage: "preparing",
      percent: 2,
      message: usesAiMidi
        ? "Starting AI multi-track MIDI transcription..."
        : "Starting song import...",
      logLine: null,
    });

    try {
      const result = await audioApi.startSongImport(request);
      await importSongStems(result, {
        applyDetectedBpm: true,
        includeMidiTracks: stemMode !== "full" && detectBpmAndMidi,
      });
      setRunning(false);
      setProgress(null);
      onClose();
    } catch (err) {
      const msg = String(err);
      setRunning(false);
      if (!msg.toLowerCase().includes("cancel")) {
        setErrorMessage(msg);
      } else {
        showToast("Song import cancelled.");
        setProgress(null);
      }
    }
  };

  const handleCancel = async () => {
    await audioApi.cancelSongImport();
  };

  const fileDisplayName = selectedFilePath
    ? selectedFilePath.split(/[\\/]/).pop() || selectedFilePath
    : "";

  const canStart =
    !running &&
    !installingYtDlp &&
    (sourceTab === "file"
      ? selectedFilePath.trim().length > 0
      : urlInput.trim().length > 0);

  return createPortal(
    <div
      role="dialog"
      aria-modal="true"
      aria-label="Import Song and Auto-Generate Tracks"
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 backdrop-blur-[2px] p-4"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget && !running && !installingYtDlp) {
          onClose();
        }
      }}
    >
      <div className="w-full max-w-xl rounded-2xl bg-[#181B24] border border-[#343C4F] shadow-2xl overflow-hidden flex flex-col max-h-[90vh]">
        {/* Header */}
        <div className="px-5 py-4 border-b border-[#272D3C] flex items-center justify-between gap-3 bg-[#141720]">
          <div className="flex items-center gap-2.5 min-w-0">
            <div className="w-9 h-9 rounded-xl bg-[#A78BFA]/15 border border-[#A78BFA]/40 flex items-center justify-center shrink-0">
              <Sparkles className="w-4.5 h-4.5 text-[#A78BFA]" />
            </div>
            <div className="min-w-0">
              <h2 className="text-sm font-semibold text-[#F1F4F9] truncate">
                Import Song &amp; Auto-Generate Tracks
              </h2>
              <p className="text-[11px] text-[#8F99AB] truncate">
                Split any song into synced Drums, Bass, Vocals, and Instrument tracks
              </p>
            </div>
          </div>
          <button
            type="button"
            disabled={running || installingYtDlp}
            onClick={onClose}
            aria-label="Close Song Importer"
            className="h-8 w-8 rounded-lg flex items-center justify-center text-[#8F99AB] hover:text-white hover:bg-[#232732] disabled:opacity-35 cursor-pointer"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        {/* Body */}
        <div className="p-5 space-y-4 overflow-y-auto">
          {/* Source Switcher */}
          <div className="grid grid-cols-2 gap-1.5 p-1 rounded-xl bg-[#121418] border border-[#2E3442]">
            <button
              type="button"
              disabled={running}
              onClick={() => setSourceTab("file")}
              className={`h-9 rounded-lg text-xs font-medium flex items-center justify-center gap-1.5 transition-colors cursor-pointer ${
                sourceTab === "file"
                  ? "bg-[#232732] text-[#F1F4F9] border border-[#3D4557]"
                  : "text-[#8F99AB] hover:text-[#F1F4F9]"
              }`}
            >
              <FileAudio className="w-3.5 h-3.5 text-[#38BDF8]" />
              <span>Local File (.mp3 / .wav / .mid)</span>
            </button>
            <button
              type="button"
              disabled={running}
              onClick={() => setSourceTab("url")}
              className={`h-9 rounded-lg text-xs font-medium flex items-center justify-center gap-1.5 transition-colors cursor-pointer ${
                sourceTab === "url"
                  ? "bg-[#232732] text-[#F1F4F9] border border-[#3D4557]"
                  : "text-[#8F99AB] hover:text-[#F1F4F9]"
              }`}
            >
              <Link2 className="w-3.5 h-3.5 text-[#A78BFA]" />
              <span>Paste Media Link</span>
            </button>
          </div>

          {/* Source Input Area */}
          {sourceTab === "file" ? (
            <div
              onDragOver={(e) => {
                e.preventDefault();
                setIsDragging(true);
              }}
              onDragLeave={() => setIsDragging(false)}
              onDrop={(e) => {
                e.preventDefault();
                setIsDragging(false);
                if (!isTauriRuntime()) {
                  void handleBrowseFile();
                }
              }}
              className={`rounded-xl border-2 border-dashed p-5 text-center transition-colors ${
                isDragging
                  ? "border-[#38BDF8] bg-[#38BDF8]/10"
                  : selectedFilePath
                    ? "border-[#34D399]/50 bg-[#121418]"
                    : "border-[#2E3442] bg-[#121418] hover:border-[#3D4557]"
              }`}
            >
              {selectedFilePath ? (
                <div className="flex flex-col items-center gap-2">
                  <div className="w-10 h-10 rounded-full bg-[#34D399]/15 border border-[#34D399]/40 flex items-center justify-center">
                    <Music2 className="w-5 h-5 text-[#34D399]" />
                  </div>
                  <div className="text-xs font-semibold text-[#F1F4F9] truncate max-w-full">
                    {fileDisplayName}
                  </div>
                  <div className="text-[11px] text-[#8F99AB] truncate max-w-full">
                    {selectedFilePath}
                  </div>
                  <button
                    type="button"
                    disabled={running}
                    onClick={() => void handleBrowseFile()}
                    className="mt-1 h-8 px-3 rounded-lg bg-[#232732] hover:bg-[#2E3442] border border-[#3D4557] text-xs font-medium text-[#F1F4F9] cursor-pointer"
                  >
                    Choose Different File
                  </button>
                </div>
              ) : (
                <div className="flex flex-col items-center gap-2">
                  <Upload className="w-6 h-6 text-[#38BDF8]" />
                  <p className="text-xs font-medium text-[#F1F4F9]">
                    Drop an .mp3, .wav, or .mid file here
                  </p>
                  <p className="text-[11px] text-[#8F99AB]">
                    Or browse from your computer
                  </p>
                  <button
                    type="button"
                    disabled={running}
                    onClick={() => void handleBrowseFile()}
                    className="mt-1 h-8 px-3.5 rounded-lg bg-[#232732] hover:bg-[#2E3442] border border-[#3D4557] text-xs font-medium text-[#F1F4F9] cursor-pointer"
                  >
                    Browse Audio / MIDI
                  </button>
                </div>
              )}
            </div>
          ) : (
            <div className="space-y-2.5 rounded-xl bg-[#121418] border border-[#2E3442] p-4">
              <label
                htmlFor="song-import-url"
                className="block text-xs font-medium text-[#C9D1DF]"
              >
                Media URL (YouTube, SoundCloud, or direct .mp3 / .wav link)
              </label>
              <input
                id="song-import-url"
                type="url"
                disabled={running}
                value={urlInput}
                onChange={(e) => {
                  setUrlInput(e.target.value);
                  setErrorMessage(null);
                }}
                placeholder="https://www.youtube.com/watch?v=... or https://.../track.mp3"
                className="w-full h-10 px-3 rounded-lg bg-[#181B24] border border-[#343C4F] text-xs text-[#F1F4F9] placeholder-[#6B768A] focus:outline-none focus:border-[#A78BFA]"
              />
              {tools && !tools.ytdlpReady && (
                <div className="flex items-center justify-between gap-2 rounded-lg bg-[#F59E0B]/10 border border-[#F59E0B]/35 px-3 py-2">
                  <span className="text-[11px] text-[#FCD34D]">
                    yt-dlp is needed for YouTube/SoundCloud links (direct .mp3/.wav links already work).
                  </span>
                  <button
                    type="button"
                    disabled={installingYtDlp || running}
                    onClick={() => void handleInstallYtDlp()}
                    className="h-7 px-2.5 rounded-md bg-[#F59E0B] hover:bg-[#FBBF24] text-[#121418] text-[11px] font-semibold flex items-center gap-1 shrink-0 cursor-pointer disabled:opacity-50"
                  >
                    {installingYtDlp ? (
                      <Loader2 className="w-3 h-3 animate-spin" />
                    ) : (
                      <Download className="w-3 h-3" />
                    )}
                    <span>{installingYtDlp ? "Installing..." : "Install yt-dlp"}</span>
                  </button>
                </div>
              )}
            </div>
          )}

          {/* Import / Stem Separation Mode Selector (hidden for direct .mid files) */}
          {!selectedIsMidi ? (
            <div className="space-y-2">
              <div className="flex items-center justify-between gap-2 text-xs font-medium text-[#C9D1DF]">
                <span className="flex items-center gap-1.5">
                  <Layers className="w-3.5 h-3.5 text-[#38BDF8]" />
                  <span>Import Mode</span>
                </span>
                <span className="text-[10px] font-normal text-[#8F99AB]">
                  Auto-detects BPM, Musical Key &amp; aligns Bar 1
                </span>
              </div>

              {/* Featured AI MIDI Modes */}
              <div className="grid grid-cols-2 gap-2">
                <button
                  type="button"
                  disabled={running}
                  onClick={() => setStemMode("full_midi")}
                  className={`p-3 rounded-xl border text-left transition-all cursor-pointer ${
                    stemMode === "full_midi"
                      ? "bg-[#A78BFA]/14 border-[#A78BFA] shadow-[0_0_0_1px_rgba(167,139,250,0.28)]"
                      : "bg-[#121418] border-[#2E3442] hover:border-[#3D4557]"
                  }`}
                >
                  <div className="flex items-center justify-between gap-1">
                    <span className="text-xs font-semibold text-[#F1F4F9] flex items-center gap-1.5">
                      <Wand2 className="w-3.5 h-3.5 text-[#C4B5FD]" />
                      <span>Full MIDI (AI Studio)</span>
                    </span>
                    <span className="text-[10px] px-1.5 py-0.5 rounded bg-[#A78BFA]/20 text-[#DDD6FE] font-semibold">
                      Best
                    </span>
                  </div>
                  <p className="mt-1 text-[11px] text-[#8F99AB]">
                    Turns song into editable multi-instrument MIDI + Drums
                  </p>
                </button>

                <button
                  type="button"
                  disabled={running}
                  onClick={() => setStemMode("stems_and_midi")}
                  className={`p-3 rounded-xl border text-left transition-all cursor-pointer ${
                    stemMode === "stems_and_midi"
                      ? "bg-[#38BDF8]/14 border-[#38BDF8] shadow-[0_0_0_1px_rgba(56,189,248,0.28)]"
                      : "bg-[#121418] border-[#2E3442] hover:border-[#3D4557]"
                  }`}
                >
                  <div className="flex items-center justify-between gap-1">
                    <span className="text-xs font-semibold text-[#F1F4F9]">
                      Stems + Full MIDI
                    </span>
                    <span className="text-[10px] px-1.5 py-0.5 rounded bg-[#38BDF8]/18 text-[#7DD3FC] font-medium">
                      Pro Remix
                    </span>
                  </div>
                  <p className="mt-1 text-[11px] text-[#8F99AB]">
                    4 audio stems + full editable AI MIDI tracks
                  </p>
                </button>
              </div>

              {/* Classic Audio Modes */}
              <div className="grid grid-cols-3 gap-2">
                <button
                  type="button"
                  disabled={running}
                  onClick={() => setStemMode("full")}
                  className={`p-2.5 rounded-xl border text-left transition-all cursor-pointer ${
                    stemMode === "full"
                      ? "bg-[#34D399]/12 border-[#34D399] shadow-[0_0_0_1px_rgba(52,211,153,0.25)]"
                      : "bg-[#121418] border-[#2E3442] hover:border-[#3D4557]"
                  }`}
                >
                  <div className="flex items-center justify-between gap-1">
                    <span className="text-xs font-semibold text-[#F1F4F9]">
                      Full Song
                    </span>
                    <span className="text-[10px] px-1.5 py-0.5 rounded bg-[#34D399]/15 text-[#34D399] font-medium">
                      Instant
                    </span>
                  </div>
                  <p className="mt-1 text-[10.5px] text-[#8F99AB]">
                    Single track, grid-aligned
                  </p>
                </button>

                <button
                  type="button"
                  disabled={running}
                  onClick={() => setStemMode("four")}
                  className={`p-2.5 rounded-xl border text-left transition-all cursor-pointer ${
                    stemMode === "four"
                      ? "bg-[#38BDF8]/12 border-[#38BDF8] shadow-[0_0_0_1px_rgba(56,189,248,0.25)]"
                      : "bg-[#121418] border-[#2E3442] hover:border-[#3D4557]"
                  }`}
                >
                  <div className="flex items-center justify-between gap-1">
                    <span className="text-xs font-semibold text-[#F1F4F9]">
                      4 Stems
                    </span>
                    <span className="text-[10px] px-1.5 py-0.5 rounded bg-[#38BDF8]/15 text-[#7DD3FC] font-medium">
                      Cleanest
                    </span>
                  </div>
                  <p className="mt-1 text-[10.5px] text-[#8F99AB]">
                    Drums, Bass, Vocals, Other
                  </p>
                </button>

                <button
                  type="button"
                  disabled={running}
                  onClick={() => setStemMode("six")}
                  className={`p-2.5 rounded-xl border text-left transition-all cursor-pointer ${
                    stemMode === "six"
                      ? "bg-[#A78BFA]/12 border-[#A78BFA] shadow-[0_0_0_1px_rgba(167,139,250,0.25)]"
                      : "bg-[#121418] border-[#2E3442] hover:border-[#3D4557]"
                  }`}
                >
                  <div className="flex items-center justify-between gap-1">
                    <span className="text-xs font-semibold text-[#F1F4F9]">
                      6 Stems
                    </span>
                    <span className="text-[10px] px-1.5 py-0.5 rounded bg-[#A78BFA]/15 text-[#C4B5FD] font-medium">
                      Full Band
                    </span>
                  </div>
                  <p className="mt-1 text-[10.5px] text-[#8F99AB]">
                    Adds Guitar &amp; Piano
                  </p>
                </button>
              </div>
            </div>
          ) : (
            <div className="rounded-xl bg-[#34D399]/10 border border-[#34D399]/35 px-3.5 py-2.5 text-xs text-[#A7F3D0] flex items-center justify-between gap-2">
              <span>
                Standard MIDI file detected — imports all instrument &amp; drum tracks instantly in Rust.
              </span>
            </div>
          )}

          {/* AI MIDI Options */}
          {!selectedIsMidi && usesAiMidi && (
            <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
              <label className="flex items-start gap-2.5 p-2.5 rounded-xl bg-[#121418] border border-[#2E3442] cursor-pointer hover:border-[#3D4557]">
                <input
                  type="checkbox"
                  disabled={running}
                  checked={drumAndBassBoost}
                  onChange={(e) => setDrumAndBassBoost(e.target.checked)}
                  className="mt-0.5 h-4 w-4 rounded accent-[#A78BFA] cursor-pointer"
                />
                <div className="min-w-0">
                  <div className="text-xs font-medium text-[#F1F4F9]">
                    Pro Drum &amp; Bass Boost
                  </div>
                  <div className="text-[10.5px] text-[#8F99AB] mt-0.5">
                    ADTOF drum fusion + smart sub-bass split
                  </div>
                </div>
              </label>

              <label className="flex items-start gap-2.5 p-2.5 rounded-xl bg-[#121418] border border-[#2E3442] cursor-pointer hover:border-[#3D4557]">
                <input
                  type="checkbox"
                  disabled={running}
                  checked={autoApplyFx}
                  onChange={(e) => setAutoApplyFx(e.target.checked)}
                  className="mt-0.5 h-4 w-4 rounded accent-[#38BDF8] cursor-pointer"
                />
                <div className="min-w-0">
                  <div className="text-xs font-medium text-[#F1F4F9]">
                    Auto-enhance dynamics, sustain &amp; studio mix
                  </div>
                  <div className="text-[10.5px] text-[#8F99AB] mt-0.5">
                    Audio-guided swells, smooth sustain, clean drums &amp; FX (uncheck for raw AI notes)
                  </div>
                </div>
              </label>
            </div>
          )}

          {/* Non-blocking Studio Sound Pack tip when using lightweight starter pack */}
          {!selectedIsMidi &&
            usesAiMidi &&
            !soundfont.name?.toLowerCase().includes("musescore") &&
            !soundfont.name?.toLowerCase().includes("fluidr3") && (
              <div className="flex items-center justify-between gap-2.5 rounded-xl bg-[#A78BFA]/8 border border-[#A78BFA]/25 px-3 py-2">
                <span className="text-[11px] text-[#D8CCF7]">
                  Tip: For richer orchestral &amp; band realism, install{" "}
                  <strong className="font-semibold text-[#F1F4F9]">
                    MuseScore General
                  </strong>{" "}
                  in the Plugins tab.
                </span>
                <button
                  type="button"
                  disabled={running}
                  onClick={() => {
                    setActiveDockTab("plugins");
                    onClose();
                  }}
                  className="h-7 px-2.5 rounded-md bg-[#232732] hover:bg-[#2E3442] border border-[#A78BFA]/40 text-[11px] font-medium text-[#E9D5FF] shrink-0 cursor-pointer disabled:opacity-50"
                >
                  Open Plugins
                </button>
              </div>
            )}

          {/* Optional Legacy MIDI Conversion Checkbox (for classic 4/6 stem modes) */}
          {!selectedIsMidi && (stemMode === "four" || stemMode === "six") && (
            <label className="flex items-start gap-2.5 p-3 rounded-xl bg-[#121418] border border-[#2E3442] cursor-pointer hover:border-[#3D4557]">
              <input
                type="checkbox"
                disabled={running}
                checked={detectBpmAndMidi}
                onChange={(e) => setDetectBpmAndMidi(e.target.checked)}
                className="mt-0.5 h-4 w-4 rounded accent-[#38BDF8] cursor-pointer"
              />
              <div className="min-w-0">
                <div className="text-xs font-medium text-[#F1F4F9]">
                  Also convert melodic stems to basic MIDI notes
                </div>
                <div className="text-[11px] text-[#8F99AB] mt-0.5">
                  Tip: For full polyphonic chords &amp; drums, choose &ldquo;Full MIDI (AI Studio)&rdquo; above.
                </div>
              </div>
            </label>
          )}

          {/* Local Engine Readiness Strip */}
          {tools && (
            <div className="space-y-2">
              <div className="flex flex-wrap items-center gap-1.5 text-[11px]">
                <span
                  className={`inline-flex items-center gap-1 px-2 py-0.5 rounded-md border ${
                    tools.ffmpegReady
                      ? "bg-[#34D399]/10 border-[#34D399]/30 text-[#6EE7B7]"
                      : "bg-[#F59E0B]/10 border-[#F59E0B]/30 text-[#FCD34D]"
                  }`}
                >
                  {tools.ffmpegReady ? (
                    <CheckCircle2 className="w-3 h-3" />
                  ) : (
                    <AlertCircle className="w-3 h-3" />
                  )}
                  {tools.ffmpegReady ? "FFmpeg Ready" : "FFmpeg Missing"}
                </span>

                <span
                  className={`inline-flex items-center gap-1 px-2 py-0.5 rounded-md border ${
                    tools.yourmt3Ready
                      ? "bg-[#34D399]/10 border-[#34D399]/30 text-[#6EE7B7]"
                      : "bg-[#F59E0B]/10 border-[#F59E0B]/30 text-[#FCD34D]"
                  }`}
                  title={
                    tools.yourmt3Ready
                      ? `YourMT3+ model installed in ${tools.mt3ModelsDir}`
                      : "Install the AI MIDI Engine in the Plugins tab (or click Convert to download automatically on first run)."
                  }
                >
                  {tools.yourmt3Ready ? (
                    <CheckCircle2 className="w-3 h-3" />
                  ) : (
                    <AlertCircle className="w-3 h-3" />
                  )}
                  {tools.yourmt3Ready ? "AI MIDI Ready" : "AI MIDI Not Installed"}
                </span>

                {usesAiMidi && tools.basicPitchReady && (
                  <span
                    className="inline-flex items-center gap-1 px-2 py-0.5 rounded-md border bg-[#34D399]/10 border-[#34D399]/30 text-[#6EE7B7]"
                    title="Spotify Basic Pitch ONNX guitar riff boost is installed and ready."
                  >
                    <CheckCircle2 className="w-3 h-3" />
                    Basic Pitch Ready
                  </span>
                )}

                {usesAiMidi && !tools.basicPitchReady && tools.yourmt3Ready && (
                  <span
                    className="inline-flex items-center gap-1 px-2 py-0.5 rounded-md border bg-[#F59E0B]/10 border-[#F59E0B]/30 text-[#FCD34D]"
                    title="Guitar riff boost is optional — install via Plugins -> Update Engine."
                  >
                    <AlertCircle className="w-3 h-3" />
                    Basic Pitch Missing (Optional)
                  </span>
                )}

                {tools.cudaGpuName && (
                  <span
                    className="inline-flex items-center gap-1 px-2 py-0.5 rounded-md border bg-[#38BDF8]/10 border-[#38BDF8]/30 text-[#7DD3FC]"
                    title={`CUDA GPU acceleration enabled: ${tools.cudaGpuName}`}
                  >
                    <Cpu className="w-3 h-3" />
                    GPU Accelerated
                  </span>
                )}

                <span
                  className={`inline-flex items-center gap-1 px-2 py-0.5 rounded-md border ${
                    tools.demucsReady
                      ? "bg-[#34D399]/10 border-[#34D399]/30 text-[#6EE7B7]"
                      : "bg-[#F59E0B]/10 border-[#F59E0B]/30 text-[#FCD34D]"
                  }`}
                  title={
                    tools.demucsReady
                      ? `Stem engine: ${tools.demucsSource}`
                      : "Install Python Demucs (`pip install demucs`) or `uv` (`uvx demucs`) to enable local stem separation."
                  }
                >
                  {tools.demucsReady ? (
                    <CheckCircle2 className="w-3 h-3" />
                  ) : (
                    <AlertCircle className="w-3 h-3" />
                  )}
                  {tools.demucsReady
                    ? `Demucs (${tools.demucsSource})`
                    : "Demucs Missing"}
                </span>

                <span
                  className={`inline-flex items-center gap-1 px-2 py-0.5 rounded-md border ${
                    tools.ytdlpReady
                      ? "bg-[#34D399]/10 border-[#34D399]/30 text-[#6EE7B7]"
                      : "bg-[#F59E0B]/10 border-[#F59E0B]/30 text-[#FCD34D]"
                  }`}
                >
                  {tools.ytdlpReady ? (
                    <CheckCircle2 className="w-3 h-3" />
                  ) : (
                    <AlertCircle className="w-3 h-3" />
                  )}
                  {tools.ytdlpReady ? "yt-dlp Ready" : "yt-dlp Missing"}
                </span>
              </div>

              {usesAiMidi && !tools.yourmt3Ready && (
                <div className="flex items-center justify-between gap-2 rounded-lg bg-[#F59E0B]/10 border border-[#F59E0B]/30 px-3 py-2 text-[11px] text-[#FCD34D]">
                  <span>
                    {tools.uvReady
                      ? "AI MIDI model (~536 MB) isn't downloaded yet — it will download automatically on first run, or pre-install in Plugins."
                      : "uv is not installed. Install uv (astral.sh/uv) to run local AI MIDI transcription."}
                  </span>
                  {tools.uvReady && (
                    <button
                      type="button"
                      disabled={running}
                      onClick={() => {
                        setActiveDockTab("plugins");
                        onClose();
                      }}
                      className="h-7 px-2.5 rounded-md bg-[#F59E0B] hover:bg-[#FBBF24] text-[#121418] text-[11px] font-semibold shrink-0 cursor-pointer"
                    >
                      Open Plugins
                    </button>
                  )}
                </div>
              )}
            </div>
          )}

          {/* Live Progress Panel */}
          {(running || installingYtDlp) && progress && (
            <div className="rounded-xl bg-[#121418] border border-[#38BDF8]/40 p-3.5 space-y-2">
              <div className="flex items-center justify-between gap-2 text-xs">
                <div className="flex items-center gap-2 min-w-0">
                  <Loader2 className="w-3.5 h-3.5 text-[#38BDF8] animate-spin shrink-0" />
                  <span className="font-semibold text-[#7DD3FC] shrink-0">
                    {STAGE_LABELS[progress.stage] ?? progress.stage}
                  </span>
                  <span className="text-[#C9D1DF] truncate">
                    {progress.message}
                  </span>
                </div>
                <span className="tabular-nums font-semibold text-[#F1F4F9] shrink-0">
                  {Math.round(progress.percent)}%
                </span>
              </div>
              <div className="h-2 rounded-full bg-[#1E2330] overflow-hidden">
                <div
                  style={{ width: `${Math.max(3, Math.min(100, progress.percent))}%` }}
                  className="h-full bg-gradient-to-r from-[#38BDF8] to-[#A78BFA] transition-[width] duration-200"
                />
              </div>
              {progress.logLine && (
                <div className="text-[10px] font-mono text-[#8F99AB] truncate">
                  {progress.logLine}
                </div>
              )}
            </div>
          )}

          {/* Error Banner */}
          {errorMessage && (
            <div className="rounded-xl bg-[#FF5A4E]/10 border border-[#FF5A4E]/40 p-3 flex items-start gap-2 text-xs text-[#FCA5A5]">
              <AlertCircle className="w-4 h-4 text-[#FF5A4E] shrink-0 mt-0.5" />
              <span className="leading-relaxed break-words">{errorMessage}</span>
            </div>
          )}
        </div>

        {/* Footer Actions */}
        <div className="px-5 py-3.5 border-t border-[#272D3C] bg-[#141720] flex items-center justify-end gap-2">
          {running ? (
            <button
              type="button"
              onClick={() => void handleCancel()}
              className="h-9 px-4 rounded-lg bg-[#FF5A4E]/15 hover:bg-[#FF5A4E]/25 border border-[#FF5A4E]/50 text-xs font-semibold text-[#FCA5A5] cursor-pointer"
            >
              Cancel Import
            </button>
          ) : (
            <>
              <button
                type="button"
                disabled={installingYtDlp}
                onClick={onClose}
                className="h-9 px-3.5 rounded-lg bg-[#232732] hover:bg-[#2E3442] border border-[#3D4557] text-xs font-medium text-[#C9D1DF] cursor-pointer disabled:opacity-40"
              >
                Close
              </button>
              <button
                type="button"
                disabled={!canStart}
                onClick={() => void handleStartImport()}
                className="h-9 px-4 rounded-lg bg-[#A78BFA] hover:bg-[#C4B5FD] text-[#121418] text-xs font-semibold flex items-center gap-1.5 transition-colors cursor-pointer disabled:opacity-40 disabled:cursor-not-allowed"
              >
                <Sparkles className="w-3.5 h-3.5" />
                <span>
                  {selectedIsMidi
                    ? "Import MIDI Tracks"
                    : stemMode === "full_midi"
                      ? "Convert to Full MIDI"
                      : stemMode === "stems_and_midi"
                        ? "Generate Stems + MIDI"
                        : stemMode === "full"
                          ? "Import Song"
                          : "Split into Tracks"}
                </span>
              </button>
            </>
          )}
        </div>
      </div>
    </div>,
    document.body
  );
}
