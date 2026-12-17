import { useCallback, useEffect, useState } from "react";
import { open as openFileDialog } from "@tauri-apps/plugin-dialog";
import {
  Download,
  FolderPlus,
  Library,
  Loader2,
  Play,
  Plus,
  RefreshCw,
  Square,
  Trash2,
} from "lucide-react";
import { audioApi, isTauriRuntime } from "../../lib/audioApi";
import { useDawStore } from "../../store/useDawStore";
import type { FxLibraryItem } from "../../types/daw";

interface FxLibraryDockProps {
  refreshToken?: number;
}

function MiniWaveform({ peaks }: { peaks: number[] }) {
  const bars = peaks.slice(0, 36);
  return (
    <div className="h-6 flex items-center gap-[1.5px] flex-1 min-w-[60px]">
      {bars.map((p, idx) => (
        <span
          key={idx}
          className="flex-1 rounded-full bg-[#C084FC]/75"
          style={{ height: `${Math.max(16, Math.round(p * 100))}%` }}
        />
      ))}
    </div>
  );
}

export function FxLibraryDock({ refreshToken = 0 }: FxLibraryDockProps) {
  const dropFxClipOnTimeline = useDawStore((s) => s.dropFxClipOnTimeline);
  const showToast = useDawStore((s) => s.showToast);

  const [items, setItems] = useState<FxLibraryItem[]>([]);
  const [loading, setLoading] = useState(false);
  const [importing, setImporting] = useState(false);
  const [playingId, setPlayingId] = useState<string | null>(null);
  const [urlInput, setUrlInput] = useState("");
  const [error, setError] = useState<string | null>(null);

  const loadLibrary = useCallback(async () => {
    setLoading(true);
    try {
      const list = await audioApi.listFxLibrary();
      setItems(list);
    } catch (err) {
      setError(String(err));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void loadLibrary();
  }, [loadLibrary, refreshToken]);

  useEffect(() => {
    return () => {
      audioApi.previewStop();
    };
  }, []);

  const handleImportLocal = async () => {
    if (!isTauriRuntime()) {
      setError("Importing local samples requires the desktop app (pnpm tauri dev).");
      return;
    }
    setError(null);
    try {
      const selected = await openFileDialog({
        multiple: true,
        title: "Import .wav or .mp3 Samples into FX Library",
        filters: [{ name: "Audio Samples", extensions: ["wav", "mp3"] }],
      });
      const paths =
        typeof selected === "string"
          ? [selected]
          : Array.isArray(selected)
            ? selected
            : [];
      if (paths.length === 0) return;

      setImporting(true);
      const added = await audioApi.importLocalSamples(paths);
      showToast(`Imported ${added.length} sample${added.length === 1 ? "" : "s"} to FX Library`);
      await loadLibrary();
    } catch (err) {
      setError(String(err));
    } finally {
      setImporting(false);
    }
  };

  const handleImportUrl = async (e: React.FormEvent) => {
    e.preventDefault();
    const trimmed = urlInput.trim();
    if (!trimmed) return;
    setError(null);
    setImporting(true);
    try {
      const added = await audioApi.importUrlSample(trimmed);
      setUrlInput("");
      showToast(`Downloaded "${added.name}" into FX Library`);
      await loadLibrary();
    } catch (err) {
      setError(String(err));
    } finally {
      setImporting(false);
    }
  };

  const handlePreview = async (item: FxLibraryItem) => {
    if (playingId === item.id) {
      audioApi.previewStop();
      setPlayingId(null);
      return;
    }
    try {
      setPlayingId(item.id);
      await audioApi.previewPlay(item.filePath, 0, item.durationSecs);
      window.setTimeout(() => {
        setPlayingId((curr) => (curr === item.id ? null : curr));
      }, Math.max(150, Math.round(item.durationSecs * 1000) + 120));
    } catch (err) {
      setPlayingId(null);
      setError(String(err));
    }
  };

  const handleDelete = async (item: FxLibraryItem) => {
    if (playingId === item.id) {
      audioApi.previewStop();
      setPlayingId(null);
    }
    try {
      await audioApi.deleteFxLibraryItem(item.filePath);
      setItems((prev) => prev.filter((x) => x.id !== item.id));
    } catch (err) {
      setError(String(err));
    }
  };

  return (
    <div className="h-full w-full flex flex-col gap-2">
      {/* Import Toolbar */}
      <div className="flex items-center justify-between gap-2 shrink-0 flex-wrap">
        <div className="flex items-center gap-2">
          <button
            type="button"
            disabled={importing}
            onClick={() => void handleImportLocal()}
            className="h-7 px-3 rounded-lg bg-[#C084FC]/15 hover:bg-[#C084FC]/25 border border-[#C084FC]/50 text-[11px] font-semibold text-[#E9D5FF] flex items-center gap-1.5 cursor-pointer disabled:opacity-50"
          >
            {importing ? (
              <Loader2 className="w-3.5 h-3.5 animate-spin" />
            ) : (
              <FolderPlus className="w-3.5 h-3.5 text-[#C084FC]" />
            )}
            <span>Import Samples (.wav / .mp3)</span>
          </button>

          <button
            type="button"
            onClick={() => void loadLibrary()}
            title="Refresh FX Library"
            className="h-7 w-7 rounded-lg bg-[#121418] border border-[#2E3442] text-[#8F99AB] hover:text-[#F1F4F9] flex items-center justify-center cursor-pointer"
          >
            <RefreshCw className={`w-3.5 h-3.5 ${loading ? "animate-spin" : ""}`} />
          </button>
        </div>

        {/* Direct Audio URL Importer */}
        <form
          onSubmit={(e) => void handleImportUrl(e)}
          className="flex items-center gap-1.5 flex-1 max-w-md min-w-[220px]"
        >
          <input
            type="url"
            value={urlInput}
            onChange={(e) => setUrlInput(e.target.value)}
            placeholder="Paste direct .wav or .mp3 URL (e.g. open-source sample)..."
            className="h-7 flex-1 px-2.5 rounded-lg bg-[#121418] border border-[#2E3442] text-[11px] text-[#F1F4F9] placeholder:text-[#647086] focus:outline-none focus:border-[#38BDF8]"
          />
          <button
            type="submit"
            disabled={importing || !urlInput.trim()}
            className="h-7 px-2.5 rounded-lg bg-[#232732] hover:bg-[#2C3240] border border-[#3A4254] text-[11px] font-medium text-[#F1F4F9] flex items-center gap-1 cursor-pointer disabled:opacity-40"
          >
            <Download className="w-3 h-3 text-[#38BDF8]" />
            <span>Fetch</span>
          </button>
        </form>
      </div>

      {error && (
        <div className="text-[11px] text-[#FB7185] truncate shrink-0">{error}</div>
      )}

      {/* Library Grid */}
      <div className="flex-1 min-h-0 overflow-y-auto pr-1">
        {items.length === 0 ? (
          <div className="h-full rounded-xl border border-dashed border-[#2E3442] bg-[#14171D] flex flex-col items-center justify-center gap-1.5 text-center px-4">
            <Library className="w-5 h-5 text-[#647086]" />
            <div className="text-xs font-medium text-[#CBD5E1]">
              Your FX Library is empty
            </div>
            <div className="text-[11px] text-[#7E899E]">
              Click <strong>Import Samples</strong>, paste a direct audio URL, or trim a clip in the <strong>Clip Extractor</strong> tab.
            </div>
          </div>
        ) : (
          <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-2">
            {items.map((item) => {
              const isPlaying = playingId === item.id;
              return (
                <div
                  key={item.id}
                  className="rounded-xl bg-[#232732] border border-[#2E3442] px-2.5 py-2 flex items-center gap-2"
                >
                  <button
                    type="button"
                    onClick={() => void handlePreview(item)}
                    title={isPlaying ? "Stop preview" : "Preview sample"}
                    className={`w-7 h-7 rounded-lg flex items-center justify-center shrink-0 cursor-pointer transition-colors ${
                      isPlaying
                        ? "bg-[#FB7185]/20 text-[#FB7185]"
                        : "bg-[#121418] text-[#38BDF8] hover:bg-[#1B202C]"
                    }`}
                  >
                    {isPlaying ? (
                      <Square className="w-3 h-3 fill-current" />
                    ) : (
                      <Play className="w-3 h-3 fill-current" />
                    )}
                  </button>

                  <div className="min-w-0 flex-1 flex flex-col gap-0.5">
                    <div className="flex items-center justify-between gap-2">
                      <span className="text-xs font-medium text-[#F1F4F9] truncate">
                        {item.name}
                      </span>
                      <span className="text-[10px] text-[#8F99AB] tabular-nums shrink-0">
                        {item.durationSecs.toFixed(2)}s
                      </span>
                    </div>
                    <MiniWaveform peaks={item.peaks} />
                  </div>

                  <button
                    type="button"
                    onClick={() => dropFxClipOnTimeline(item)}
                    title="Drop on Timeline at playhead"
                    className="h-7 px-2 rounded-lg bg-[#38BDF8]/15 hover:bg-[#38BDF8]/25 border border-[#38BDF8]/40 text-[10px] font-semibold text-[#7DD3FC] flex items-center gap-1 shrink-0 cursor-pointer"
                  >
                    <Plus className="w-3 h-3" />
                    <span>Timeline</span>
                  </button>

                  <button
                    type="button"
                    onClick={() => void handleDelete(item)}
                    title="Delete from FX Library"
                    className="w-7 h-7 rounded-lg bg-[#121418] hover:bg-[#FB7185]/15 text-[#7E899E] hover:text-[#FB7185] flex items-center justify-center shrink-0 cursor-pointer"
                  >
                    <Trash2 className="w-3.5 h-3.5" />
                  </button>
                </div>
              );
            })}
          </div>
        )}
      </div>
    </div>
  );
}
