import { useEffect, useRef, useState } from "react";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { open as openFileDialog } from "@tauri-apps/plugin-dialog";
import {
  BookmarkPlus,
  Film,
  FolderOpen,
  Loader2,
  Play,
  PlusSquare,
  Square,
  Upload,
} from "lucide-react";
import { audioApi, isTauriRuntime } from "../../lib/audioApi";
import { useDawStore } from "../../store/useDawStore";
import type { ExtractedAudioClip } from "../../types/daw";

const SUPPORTED_EXTS = new Set(["mp4", "mov", "mkv", "wav", "mp3"]);

function formatSecs(secs: number): string {
  const s = Math.max(0, secs);
  const mins = Math.floor(s / 60);
  const rem = s - mins * 60;
  return mins > 0 ? `${mins}:${rem.toFixed(2).padStart(5, "0")}` : `${rem.toFixed(2)}s`;
}

interface ClipExtractorDockProps {
  onSavedToLibrary?: () => void;
}

export function ClipExtractorDock({ onSavedToLibrary }: ClipExtractorDockProps) {
  const dropFxClipOnTimeline = useDawStore((s) => s.dropFxClipOnTimeline);
  const showToast = useDawStore((s) => s.showToast);

  const [clip, setClip] = useState<ExtractedAudioClip | null>(null);
  const [clipName, setClipName] = useState("");
  const [trimStart, setTrimStart] = useState(0);
  const [trimEnd, setTrimEnd] = useState(0);
  const [isExtracting, setIsExtracting] = useState(false);
  const [isSaving, setIsSaving] = useState(false);
  const [isPreviewing, setIsPreviewing] = useState(false);
  const [isDragHover, setIsDragHover] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const waveContainerRef = useRef<HTMLDivElement | null>(null);
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const previewTimerRef = useRef<number | null>(null);

  const stopPreview = () => {
    audioApi.previewStop();
    setIsPreviewing(false);
    if (previewTimerRef.current !== null) {
      window.clearTimeout(previewTimerRef.current);
      previewTimerRef.current = null;
    }
  };

  useEffect(() => {
    return () => {
      stopPreview();
    };
  }, []);

  const extractFromPath = async (sourcePath: string) => {
    stopPreview();
    setError(null);
    setIsExtracting(true);
    try {
      const extracted = await audioApi.extractAudio(sourcePath);
      setClip(extracted);
      setClipName(extracted.name);
      setTrimStart(0);
      setTrimEnd(extracted.durationSecs);
    } catch (err) {
      setError(String(err));
    } finally {
      setIsExtracting(false);
    }
  };

  // Listen for native Tauri drag-and-drop file paths while this tab is open
  useEffect(() => {
    if (!isTauriRuntime()) return;
    let unlisten: (() => void) | null = null;
    let disposed = false;

    void getCurrentWebview()
      .onDragDropEvent((event) => {
        if (disposed) return;
        if (event.payload.type === "over" || event.payload.type === "enter") {
          setIsDragHover(true);
        } else if (event.payload.type === "leave") {
          setIsDragHover(false);
        } else if (event.payload.type === "drop") {
          setIsDragHover(false);
          const first = event.payload.paths.find((p) => {
            const ext = p.split(".").pop()?.toLowerCase() ?? "";
            return SUPPORTED_EXTS.has(ext);
          });
          if (first) {
            void extractFromPath(first);
          } else if (event.payload.paths.length > 0) {
            setError("Unsupported file type. Drop .mp4, .mov, .mkv, .wav, or .mp3.");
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
  }, []);

  // Draw waveform onto canvas whenever clip or trim changes
  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas || !clip) return;
    const ctx = canvas.getContext("2d");
    if (!ctx) return;

    const dpr = window.devicePixelRatio || 1;
    const width = canvas.clientWidth || 600;
    const height = canvas.clientHeight || 84;
    if (canvas.width !== Math.round(width * dpr) || canvas.height !== Math.round(height * dpr)) {
      canvas.width = Math.round(width * dpr);
      canvas.height = Math.round(height * dpr);
    }
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, width, height);

    const peaks = clip.peaks;
    if (peaks.length === 0) return;

    const dur = Math.max(0.001, clip.durationSecs);
    const startRatio = trimStart / dur;
    const endRatio = trimEnd / dur;
    const midY = height / 2;
    const barW = Math.max(1.5, width / peaks.length);

    for (let i = 0; i < peaks.length; i++) {
      const ratio = i / peaks.length;
      const inSelection = ratio >= startRatio && ratio <= endRatio;
      const amp = Math.max(0.04, peaks[i]);
      const barH = amp * (height - 12);
      const x = ratio * width;
      ctx.fillStyle = inSelection ? "#38BDF8" : "#3A4254";
      ctx.fillRect(x, midY - barH / 2, Math.max(1, barW - 0.8), barH);
    }
  }, [clip, trimStart, trimEnd]);

  const handleBrowse = async () => {
    if (!isTauriRuntime()) {
      setError("Browse File requires the Project Harp desktop app.");
      return;
    }
    try {
      const selected = await openFileDialog({
        multiple: false,
        title: "Choose Video or Audio File for FX Extraction",
        filters: [
          {
            name: "Video & Audio",
            extensions: ["mp4", "mov", "mkv", "wav", "mp3"],
          },
        ],
      });
      if (typeof selected === "string" && selected.length > 0) {
        await extractFromPath(selected);
      }
    } catch (err) {
      setError(String(err));
    }
  };

  const handleTogglePreview = async () => {
    if (!clip) return;
    if (isPreviewing) {
      stopPreview();
      return;
    }
    try {
      setIsPreviewing(true);
      await audioApi.previewPlay(clip.filePath, trimStart, trimEnd);
      const ms = Math.max(120, Math.round((trimEnd - trimStart) * 1000) + 120);
      previewTimerRef.current = window.setTimeout(() => {
        setIsPreviewing(false);
        previewTimerRef.current = null;
      }, ms);
    } catch (err) {
      setIsPreviewing(false);
      setError(String(err));
    }
  };

  const handleSave = async (toLibrary: boolean) => {
    if (!clip) return;
    stopPreview();
    setIsSaving(true);
    setError(null);
    try {
      const saved = await audioApi.saveTrimmedClip(
        clip.filePath,
        clipName.trim() || clip.name,
        trimStart,
        trimEnd,
        toLibrary
      );
      if (toLibrary) {
        showToast(`Saved "${saved.name}" to FX Library`);
        onSavedToLibrary?.();
      } else {
        dropFxClipOnTimeline(saved);
      }
    } catch (err) {
      setError(String(err));
    } finally {
      setIsSaving(false);
    }
  };

  const beginHandleDrag = (which: "start" | "end", e: React.PointerEvent) => {
    if (!clip || !waveContainerRef.current) return;
    e.preventDefault();
    e.stopPropagation();
    const rect = waveContainerRef.current.getBoundingClientRect();
    const dur = Math.max(0.05, clip.durationSecs);
    const minGap = Math.min(0.05, dur * 0.1);

    const onMove = (ev: PointerEvent) => {
      const ratio = Math.max(0, Math.min(1, (ev.clientX - rect.left) / rect.width));
      const secs = ratio * dur;
      if (which === "start") {
        setTrimStart(Math.min(secs, trimEnd - minGap));
      } else {
        setTrimEnd(Math.max(secs, trimStart + minGap));
      }
    };

    const onUp = () => {
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
    };

    window.addEventListener("pointermove", onMove);
    window.addEventListener("pointerup", onUp);
  };

  if (!clip) {
    return (
      <div className="h-full w-full flex flex-col items-center justify-center gap-2.5">
        <div
          className={`w-full max-w-2xl rounded-xl border-2 border-dashed px-6 py-5 flex flex-col items-center justify-center gap-2.5 transition-colors ${
            isDragHover
              ? "border-[#38BDF8] bg-[#38BDF8]/10"
              : "border-[#2E3442] bg-[#14171D]"
          }`}
        >
          {isExtracting ? (
            <>
              <Loader2 className="w-6 h-6 text-[#38BDF8] animate-spin" />
              <div className="text-xs font-medium text-[#F1F4F9]">
                Extracting audio from file...
              </div>
            </>
          ) : (
            <>
              <div className="flex items-center gap-2 text-[#9BA5B8]">
                <Film className="w-5 h-5 text-[#38BDF8]" />
                <Upload className="w-4 h-4 text-[#C084FC]" />
              </div>
              <div className="text-xs font-semibold text-[#F1F4F9] text-center">
                Drop any video or audio file here to extract sound effects
              </div>
              <div className="text-[11px] text-[#7E899E] text-center">
                Supports <span className="text-[#CBD5E1]">.mp4, .mov, .mkv, .wav, .mp3</span> • Trim &amp; drop straight onto your timeline
              </div>
              <button
                type="button"
                onClick={() => void handleBrowse()}
                className="mt-1 h-8 px-3.5 rounded-lg bg-[#232732] hover:bg-[#2C3240] border border-[#3A4254] text-xs font-medium text-[#F1F4F9] flex items-center gap-1.5 cursor-pointer transition-colors"
              >
                <FolderOpen className="w-3.5 h-3.5 text-[#38BDF8]" />
                <span>Browse File</span>
              </button>
            </>
          )}
        </div>
        {error && (
          <div className="text-[11px] text-[#FB7185] max-w-2xl truncate">
            {error}
          </div>
        )}
      </div>
    );
  }

  const dur = Math.max(0.001, clip.durationSecs);
  const startPct = (trimStart / dur) * 100;
  const endPct = (trimEnd / dur) * 100;

  return (
    <div className="h-full w-full flex flex-col gap-2">
      {/* Top Controls Row */}
      <div className="flex items-center justify-between gap-2 shrink-0 flex-wrap">
        <div className="flex items-center gap-2 min-w-0">
          <input
            type="text"
            value={clipName}
            onChange={(e) => setClipName(e.target.value)}
            aria-label="Extracted clip name"
            className="h-7 w-44 px-2.5 rounded-lg bg-[#121418] border border-[#2E3442] text-xs font-medium text-[#F1F4F9] focus:outline-none focus:border-[#38BDF8]"
          />
          <span className="text-[11px] text-[#9BA5B8] tabular-nums">
            {formatSecs(trimStart)} – {formatSecs(trimEnd)}{" "}
            <strong className="text-[#38BDF8]">
              ({formatSecs(trimEnd - trimStart)})
            </strong>
          </span>
        </div>

        <div className="flex items-center gap-1.5 shrink-0">
          <button
            type="button"
            onClick={() => void handleBrowse()}
            className="h-7 px-2.5 rounded-lg bg-[#121418] border border-[#2E3442] text-[11px] text-[#9BA5B8] hover:text-[#F1F4F9] flex items-center gap-1 cursor-pointer"
          >
            <FolderOpen className="w-3 h-3" />
            <span>Load Another</span>
          </button>

          <button
            type="button"
            onClick={() => void handleTogglePreview()}
            className={`h-7 px-2.5 rounded-lg border text-[11px] font-medium flex items-center gap-1.5 cursor-pointer transition-colors ${
              isPreviewing
                ? "bg-[#FB7185]/20 border-[#FB7185]/60 text-[#FDA4AF]"
                : "bg-[#232732] border-[#3A4254] text-[#F1F4F9] hover:border-[#38BDF8]"
            }`}
          >
            {isPreviewing ? (
              <>
                <Square className="w-3 h-3 fill-current" />
                <span>Stop</span>
              </>
            ) : (
              <>
                <Play className="w-3 h-3 fill-current text-[#38BDF8]" />
                <span>Preview</span>
              </>
            )}
          </button>

          <button
            type="button"
            disabled={isSaving}
            onClick={() => void handleSave(true)}
            className="h-7 px-2.5 rounded-lg bg-[#232732] hover:bg-[#2C3240] border border-[#C084FC]/50 text-[11px] font-medium text-[#E9D5FF] flex items-center gap-1.5 cursor-pointer disabled:opacity-50"
          >
            <BookmarkPlus className="w-3.5 h-3.5 text-[#C084FC]" />
            <span>Save to FX Library</span>
          </button>

          <button
            type="button"
            disabled={isSaving}
            onClick={() => void handleSave(false)}
            className="h-7 px-3 rounded-lg bg-[#38BDF8] hover:bg-[#0EA5E9] text-[#0B1220] text-[11px] font-semibold flex items-center gap-1.5 cursor-pointer disabled:opacity-50"
          >
            <PlusSquare className="w-3.5 h-3.5" />
            <span>Drop on Timeline</span>
          </button>
        </div>
      </div>

      {/* Interactive Waveform + Draggable Start / End Trim Handles */}
      <div
        ref={waveContainerRef}
        className="relative flex-1 min-h-[82px] rounded-xl bg-[#121418] border border-[#2E3442] overflow-hidden select-none touch-none"
      >
        <canvas ref={canvasRef} className="w-full h-full block" />

        {/* Dimmed regions outside trim selection */}
        <div
          className="absolute inset-y-0 left-0 bg-[#0B0D12]/65 pointer-events-none"
          style={{ width: `${startPct}%` }}
        />
        <div
          className="absolute inset-y-0 right-0 bg-[#0B0D12]/65 pointer-events-none"
          style={{ width: `${Math.max(0, 100 - endPct)}%` }}
        />

        {/* Selected region border */}
        <div
          className="absolute inset-y-0 border-y-2 border-[#38BDF8]/70 pointer-events-none"
          style={{ left: `${startPct}%`, width: `${Math.max(0, endPct - startPct)}%` }}
        />

        {/* Draggable Start Handle (flush-inside at 0% so full 32px hit target stays clickable) */}
        <div
          role="slider"
          aria-label="Trim start"
          aria-valuemin={0}
          aria-valuemax={clip.durationSecs}
          aria-valuenow={trimStart}
          onPointerDown={(e) => beginHandleDrag("start", e)}
          style={{ left: `${startPct}%` }}
          className="absolute inset-y-0 w-8 cursor-ew-resize group z-10"
        >
          <div className="absolute inset-y-0 left-0 w-1 bg-[#38BDF8] group-hover:bg-[#7DD3FC]" />
          <div className="absolute top-1 left-1 px-1.5 py-0.5 rounded bg-[#38BDF8] text-[#0B1220] text-[9px] font-bold shadow">
            IN
          </div>
        </div>

        {/* Draggable End Handle (flush-inside at 100% so full 32px hit target stays clickable) */}
        <div
          role="slider"
          aria-label="Trim end"
          aria-valuemin={0}
          aria-valuemax={clip.durationSecs}
          aria-valuenow={trimEnd}
          onPointerDown={(e) => beginHandleDrag("end", e)}
          style={{ right: `${Math.max(0, 100 - endPct)}%` }}
          className="absolute inset-y-0 w-8 cursor-ew-resize group z-10"
        >
          <div className="absolute inset-y-0 right-0 w-1 bg-[#C084FC] group-hover:bg-[#E9D5FF]" />
          <div className="absolute bottom-1 right-1 px-1.5 py-0.5 rounded bg-[#C084FC] text-[#0B1220] text-[9px] font-bold shadow">
            OUT
          </div>
        </div>
      </div>

      {error && (
        <div className="text-[11px] text-[#FB7185] truncate shrink-0">{error}</div>
      )}
    </div>
  );
}
