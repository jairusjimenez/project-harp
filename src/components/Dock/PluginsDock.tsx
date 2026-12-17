import { useEffect, useRef, useState } from "react";
import {
  CheckCircle2,
  Cpu,
  Download,
  HardDrive,
  Loader2,
  Terminal,
  Trash2,
  XCircle,
} from "lucide-react";
import { audioApi, isTauriRuntime } from "../../lib/audioApi";
import { useDawStore } from "../../store/useDawStore";
import type {
  InstallLogEntry,
  SoundPackItem,
  SoundPackProgressEvent,
} from "../../types/daw";

function formatMb(bytes: number): string {
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

function nowStamp(): string {
  return new Date().toLocaleTimeString([], {
    hour12: false,
    hour: "2-digit",
    minute: "2-digit",
    second: "2-digit",
  });
}

let logIdCounter = 1;

export function PluginsDock() {
  const soundfont = useDawStore((s) => s.soundfont);
  const setSoundFontStatus = useDawStore((s) => s.setSoundFontStatus);
  const showToast = useDawStore((s) => s.showToast);

  const [packs, setPacks] = useState<SoundPackItem[]>([]);
  const [loadingList, setLoadingList] = useState(true);
  const [installingPackId, setInstallingPackId] = useState<string | null>(null);
  const [progress, setProgress] = useState<SoundPackProgressEvent | null>(null);
  const [logs, setLogs] = useState<InstallLogEntry[]>([
    {
      id: 0,
      time: nowStamp(),
      text: "Plugin manager ready. Install GeneralUser GS to unlock 261 General MIDI instruments.",
      level: "info",
    },
  ]);

  const logEndRef = useRef<HTMLDivElement | null>(null);

  const appendLog = (text: string, level: InstallLogEntry["level"] = "info") => {
    logIdCounter += 1;
    setLogs((prev) => [
      ...prev.slice(-80),
      { id: logIdCounter, time: nowStamp(), text, level },
    ]);
  };

  const refreshPacks = async () => {
    try {
      const list = await audioApi.listSoundPacks();
      setPacks(list);
    } catch (err) {
      appendLog(`Failed to read installed sound packs: ${String(err)}`, "error");
    } finally {
      setLoadingList(false);
    }
  };

  useEffect(() => {
    void refreshPacks();
  }, []);

  useEffect(() => {
    logEndRef.current?.scrollIntoView({ behavior: "smooth" });
  }, [logs]);

  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | null = null;
    void audioApi
      .onSoundPackProgress((ev) => {
        if (disposed) return;
        setProgress(ev);
        if (ev.logLine) {
          const level =
            ev.stage === "done"
              ? "success"
              : ev.stage === "error" || ev.stage === "cancelled"
                ? "error"
                : "info";
          appendLog(ev.logLine, level);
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

  const handleInstall = async (pack: SoundPackItem) => {
    if (installingPackId) return;
    setInstallingPackId(pack.id);
    setProgress({
      packId: pack.id,
      stage: "connecting",
      downloadedBytes: 0,
      totalBytes: pack.approxBytes,
      percent: 0,
      logLine: null,
    });

    if (!isTauriRuntime()) {
      appendLog(
        "Sound pack downloads are only available in the Project Harp desktop app.",
        "error"
      );
      setProgress(null);
      setInstallingPackId(null);
      return;
    }

    try {
      const status = await audioApi.installSoundPack(pack.id);
      setSoundFontStatus(status);
      showToast(`${pack.name} installed and activated!`);
      await refreshPacks();
    } catch (err) {
      const msg = String(err);
      if (!msg.toLowerCase().includes("cancel")) {
        appendLog(`Install error: ${msg}`, "error");
      }
    } finally {
      setInstallingPackId(null);
    }
  };

  const handleCancel = async () => {
    appendLog("Cancelling download...", "info");
    await audioApi.cancelSoundPackInstall();
  };

  const handleActivate = async (pack: SoundPackItem) => {
    try {
      appendLog(`Loading ${pack.name}...`, "info");
      const status = await audioApi.activateSoundPack(pack.id);
      setSoundFontStatus(status);
      appendLog(`Activated ${pack.name} — ready to play.`, "success");
      await refreshPacks();
    } catch (err) {
      appendLog(`Failed to activate ${pack.name}: ${String(err)}`, "error");
    }
  };

  const handleUseBuiltin = async () => {
    const status = await audioApi.useBuiltinSynth();
    setSoundFontStatus(status);
    appendLog("Switched back to Built-in Synth.", "info");
    await refreshPacks();
  };

  const handleUninstall = async (pack: SoundPackItem) => {
    try {
      const status = await audioApi.uninstallSoundPack(pack.id);
      setSoundFontStatus(status);
      appendLog(`Uninstalled ${pack.name}.`, "info");
      await refreshPacks();
    } catch (err) {
      appendLog(`Failed to remove ${pack.name}: ${String(err)}`, "error");
    }
  };

  return (
    <div className="h-full w-full max-w-5xl mx-auto grid grid-cols-1 md:grid-cols-12 gap-3 min-h-0">
      {/* Left: Available SoundFont Packs */}
      <div className="md:col-span-7 flex flex-col gap-2 overflow-y-auto pr-1">
        {loadingList ? (
          <div className="h-full flex items-center justify-center text-xs text-[#8F99AB] gap-2">
            <Loader2 className="w-4 h-4 animate-spin" />
            <span>Checking installed sound packs...</span>
          </div>
        ) : (
          <>
            {packs.map((pack) => {
              const isInstalling = installingPackId === pack.id;
              const packProg =
                progress && progress.packId === pack.id ? progress : null;
              const pct = packProg ? Math.round(packProg.percent) : 0;

              return (
                <div
                  key={pack.id}
                  className={`rounded-xl border p-3 flex flex-col gap-2.5 transition-colors ${
                    pack.active
                      ? "bg-[#22C55E]/[0.08] border-[#22C55E]/45"
                      : "bg-[#232732] border-[#2E3442]"
                  }`}
                >
                  <div className="flex items-start justify-between gap-3">
                    <div className="min-w-0">
                      <div className="flex items-center gap-2 flex-wrap">
                        <span className="text-xs sm:text-sm font-semibold text-[#F1F4F9]">
                          {pack.name}
                        </span>
                        <span className="text-[10px] px-1.5 py-0.5 rounded bg-[#121418] border border-[#2E3442] text-[#9BA5B8]">
                          {pack.version}
                        </span>
                        {pack.active && (
                          <span className="text-[10px] px-1.5 py-0.5 rounded bg-[#22C55E]/20 text-[#86EFAC] font-semibold flex items-center gap-1">
                            <CheckCircle2 className="w-3 h-3" />
                            Active
                          </span>
                        )}
                        {!pack.active && pack.installed && (
                          <span className="text-[10px] px-1.5 py-0.5 rounded bg-[#38BDF8]/15 text-[#7DD3FC] font-medium">
                            Installed
                          </span>
                        )}
                      </div>
                      <p className="text-[11px] text-[#9BA5B8] mt-1 leading-snug">
                        {pack.description}
                      </p>
                      <div className="text-[10px] text-[#8F99AB] mt-1 flex items-center gap-2">
                        <span>By {pack.author}</span>
                        <span>•</span>
                        <span className="flex items-center gap-1 tabular-nums">
                          <HardDrive className="w-3 h-3" />
                          {pack.installedBytes
                            ? formatMb(pack.installedBytes)
                            : `~${formatMb(pack.approxBytes)}`}
                        </span>
                      </div>
                    </div>

                    {/* Action Controls */}
                    <div className="flex items-center gap-1.5 shrink-0">
                      {isInstalling ? (
                        <button
                          type="button"
                          onClick={() => void handleCancel()}
                          className="h-8 px-3 rounded-lg bg-[#FF5A4E]/15 hover:bg-[#FF5A4E]/25 border border-[#FF5A4E]/50 text-[#FCA5A5] text-xs font-medium flex items-center gap-1.5 cursor-pointer"
                        >
                          <XCircle className="w-3.5 h-3.5" />
                          <span>Cancel</span>
                        </button>
                      ) : !pack.installed ? (
                        <button
                          type="button"
                          onClick={() => void handleInstall(pack)}
                          className="h-8 px-3 rounded-lg bg-[#38BDF8] hover:bg-[#7DD3FC] text-[#071520] text-xs font-semibold flex items-center gap-1.5 cursor-pointer transition-colors"
                        >
                          <Download className="w-3.5 h-3.5" />
                          <span>Install</span>
                        </button>
                      ) : (
                        <>
                          {!pack.active && (
                            <button
                              type="button"
                              onClick={() => void handleActivate(pack)}
                              className="h-8 px-3 rounded-lg bg-[#22C55E] hover:bg-[#4ADE80] text-[#07140D] text-xs font-semibold cursor-pointer transition-colors"
                            >
                              Use Pack
                            </button>
                          )}
                          <button
                            type="button"
                            onClick={() => void handleUninstall(pack)}
                            title="Uninstall SoundFont pack"
                            aria-label={`Uninstall ${pack.name}`}
                            className="h-8 w-8 rounded-lg bg-[#121418] hover:bg-[#2E3442] border border-[#2E3442] text-[#8F99AB] hover:text-[#FF5A4E] flex items-center justify-center cursor-pointer"
                          >
                            <Trash2 className="w-3.5 h-3.5" />
                          </button>
                        </>
                      )}
                    </div>
                  </div>

                  {/* Live Progress Bar */}
                  {(isInstalling ||
                    (packProg &&
                      (packProg.stage === "downloading" ||
                        packProg.stage === "verifying" ||
                        packProg.stage === "loading"))) && (
                    <div className="flex flex-col gap-1">
                      <div className="flex items-center justify-between text-[10px] tabular-nums text-[#C9D1DF]">
                        <span className="capitalize flex items-center gap-1.5">
                          <Loader2 className="w-3 h-3 animate-spin text-[#38BDF8]" />
                          {packProg?.stage ?? "connecting"}...
                        </span>
                        <span>
                          {packProg
                            ? `${formatMb(packProg.downloadedBytes)} / ${formatMb(
                                packProg.totalBytes ?? pack.approxBytes
                              )} (${pct}%)`
                            : "0%"}
                        </span>
                      </div>
                      <div className="h-2 w-full rounded-full bg-[#121418] border border-[#2E3442] overflow-hidden">
                        <div
                          style={{ width: `${Math.max(2, pct)}%` }}
                          className="h-full bg-gradient-to-r from-[#38BDF8] to-[#22C55E] transition-[width] duration-150"
                        />
                      </div>
                    </div>
                  )}
                </div>
              );
            })}

            {/* Built-in Fallback Synth Option */}
            <div className="rounded-xl border border-[#2E3442] bg-[#171A21] px-3 py-2 flex items-center justify-between gap-2">
              <div className="flex items-center gap-2 min-w-0">
                <Cpu className="w-4 h-4 text-[#8F99AB] shrink-0" />
                <div className="min-w-0">
                  <div className="text-xs font-semibold text-[#F1F4F9]">
                    Built-in Synth
                  </div>
                  <div className="text-[10px] text-[#8F99AB] truncate">
                    Lightweight built-in sounds (always works offline, no download needed)
                  </div>
                </div>
              </div>
              {soundfont.loaded ? (
                <button
                  type="button"
                  onClick={() => void handleUseBuiltin()}
                  className="h-7 px-2.5 rounded-md bg-[#232732] hover:bg-[#2E3442] border border-[#3D4557] text-[11px] font-medium text-[#F1F4F9] shrink-0 cursor-pointer"
                >
                  Switch to Built-in
                </button>
              ) : (
                <span className="text-[10px] px-2 py-0.5 rounded bg-[#232732] text-[#C9D1DF] font-medium shrink-0">
                  Active
                </span>
              )}
            </div>
          </>
        )}
      </div>

      {/* Right: Live Install Log Console */}
      <div className="md:col-span-5 rounded-xl bg-[#121418] border border-[#2E3442] flex flex-col min-h-[120px] overflow-hidden">
        <div className="h-8 shrink-0 px-3 border-b border-[#2E3442] flex items-center justify-between">
          <span className="text-[11px] font-semibold text-[#C9D1DF] flex items-center gap-1.5">
            <Terminal className="w-3.5 h-3.5 text-[#38BDF8]" />
            Install Log
          </span>
          <button
            type="button"
            onClick={() => setLogs([])}
            className="text-[10px] text-[#8F99AB] hover:text-[#F1F4F9] cursor-pointer"
          >
            Clear
          </button>
        </div>

        <div
          role="log"
          aria-live="polite"
          className="flex-1 min-h-0 overflow-y-auto p-2.5 font-mono text-[10.5px] leading-relaxed space-y-1"
        >
          {logs.length === 0 ? (
            <div className="text-[#667085]">No log entries yet.</div>
          ) : (
            logs.map((entry) => (
              <div key={entry.id} className="flex gap-2 break-words">
                <span className="text-[#667085] shrink-0 tabular-nums">
                  [{entry.time}]
                </span>
                <span
                  className={
                    entry.level === "success"
                      ? "text-[#86EFAC]"
                      : entry.level === "error"
                        ? "text-[#FCA5A5]"
                        : "text-[#C9D1DF]"
                  }
                >
                  {entry.text}
                </span>
              </div>
            ))
          )}
          <div ref={logEndRef} />
        </div>
      </div>
    </div>
  );
}
