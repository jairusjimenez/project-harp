import { useEffect, useRef, useState } from "react";
import {
  AlertCircle,
  AlertTriangle,
  CheckCircle2,
  Cpu,
  Download,
  FolderOpen,
  HardDrive,
  Link2Off,
  Loader2,
  RefreshCw,
  Sparkles,
  Terminal,
  Trash2,
  Wand2,
  XCircle,
} from "lucide-react";
import { useDawStore } from "../../store/useDawStore";
import { usePluginsStore } from "../../store/usePluginsStore";
import type { SfzPackQuality } from "../../types/daw";

function formatMb(bytes: number): string {
  if (bytes >= 1024 * 1024 * 1024) {
    return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`;
  }
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

export function PluginsDock() {
  const soundfont = useDawStore((s) => s.soundfont);
  const packs = usePluginsStore((s) => s.packs);
  const sfzPacks = usePluginsStore((s) => s.sfzPacks);
  const packStorage = usePluginsStore((s) => s.packStorage);
  const loadingList = usePluginsStore((s) => s.loadingList);
  const installingPackId = usePluginsStore((s) => s.installingPackId);
  const installingSfzPackId = usePluginsStore((s) => s.installingSfzPackId);
  const progress = usePluginsStore((s) => s.packProgress);
  const sfzProgress = usePluginsStore((s) => s.sfzProgress);
  const importTools = usePluginsStore((s) => s.importTools);
  const installingAi = usePluginsStore((s) => s.installingAi);
  const aiProgress = usePluginsStore((s) => s.aiProgress);
  const logs = usePluginsStore((s) => s.logs);

  const [qualityChoice, setQualityChoice] = useState<Record<string, SfzPackQuality>>({});

  const init = usePluginsStore((s) => s.init);
  const clearLogs = usePluginsStore((s) => s.clearLogs);
  const handleInstall = usePluginsStore((s) => s.installPack);
  const handleCancel = usePluginsStore((s) => s.cancelPackInstall);
  const handleInstallSfz = usePluginsStore((s) => s.installSfzPack);
  const handleCancelSfz = usePluginsStore((s) => s.cancelSfzPackInstall);
  const handleUninstallSfz = usePluginsStore((s) => s.uninstallSfzPack);
  const handleImportSfzFolder = usePluginsStore((s) => s.importSfzFolder);
  const handleImportSfzZip = usePluginsStore((s) => s.importSfzZip);
  const handleRelinkSfzFolder = usePluginsStore((s) => s.relinkSfzFolder);
  const handleChangeStorage = usePluginsStore((s) => s.changePackStorageDir);
  const handleActivate = usePluginsStore((s) => s.activatePack);
  const handleImportLocal = usePluginsStore((s) => s.importLocalPack);
  const handleUseBuiltin = usePluginsStore((s) => s.useBuiltinSynth);
  const handleUninstall = usePluginsStore((s) => s.uninstallPack);
  const handleInstallAiEngine = usePluginsStore((s) => s.installAiEngine);
  const handleCancelAiInstall = usePluginsStore((s) => s.cancelAiInstall);

  const anyBusy = Boolean(installingPackId) || Boolean(installingSfzPackId) || installingAi;

  const logEndRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    init();
  }, [init]);

  useEffect(() => {
    logEndRef.current?.scrollIntoView({ behavior: "smooth" });
  }, [logs]);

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
            {/* Studio Instrument Packs (SFZ) */}
            <div className="flex items-center justify-between gap-2 px-0.5 flex-wrap">
              <span className="text-[11px] font-semibold uppercase tracking-wider text-[#A78BFA]">
                Studio Instrument Packs (.sfz)
              </span>
              <div className="flex items-center gap-1.5">
                <button
                  type="button"
                  disabled={anyBusy}
                  onClick={() => void handleImportSfzFolder()}
                  className="h-7 px-2 rounded-lg bg-[#232732] hover:bg-[#2E3442] disabled:opacity-45 border border-[#3D4557] text-[10px] font-medium text-[#E2E8F0] flex items-center gap-1 cursor-pointer disabled:cursor-not-allowed"
                >
                  <FolderOpen className="w-3 h-3 text-[#38BDF8]" />
                  <span>Link .sfz Folder</span>
                </button>
                <button
                  type="button"
                  disabled={anyBusy}
                  onClick={() => void handleImportSfzZip()}
                  className="h-7 px-2 rounded-lg bg-[#232732] hover:bg-[#2E3442] disabled:opacity-45 border border-[#3D4557] text-[10px] font-medium text-[#E2E8F0] flex items-center gap-1 cursor-pointer disabled:cursor-not-allowed"
                >
                  <Download className="w-3 h-3 text-[#38BDF8]" />
                  <span>Import .zip</span>
                </button>
              </div>
            </div>

            {packStorage && (
              <div className="rounded-lg bg-[#14171F] border border-[#272D3C] px-2.5 py-1.5 flex items-center justify-between gap-2 text-[10px] text-[#9BA5B8]">
                <div className="min-w-0 truncate flex items-center gap-1.5">
                  <HardDrive className="w-3 h-3 text-[#38BDF8] shrink-0" />
                  <span className="truncate" title={packStorage.path}>
                    Storage: {packStorage.path}
                  </span>
                  {packStorage.freeBytes !== null && (
                    <span className="text-[#8F99AB] shrink-0">
                      ({formatMb(packStorage.freeBytes)} free)
                    </span>
                  )}
                </div>
                <button
                  type="button"
                  disabled={anyBusy}
                  onClick={() => void handleChangeStorage()}
                  className="px-2 py-0.5 rounded bg-[#232732] hover:bg-[#2E3442] border border-[#343C4F] text-[#E2E8F0] shrink-0 cursor-pointer disabled:opacity-45"
                >
                  Change Folder
                </button>
              </div>
            )}

            {sfzPacks.map((pack) => {
              const selectedQ = qualityChoice[pack.id] ?? "lean";
              const isInst = installingSfzPackId === pack.id;
              const prog =
                sfzProgress && sfzProgress.packId === pack.id ? sfzProgress : null;
              const pct = prog ? Math.round(prog.percent) : 0;

              return (
                <div
                  key={pack.id}
                  className={`rounded-xl border p-3 flex flex-col gap-2 transition-colors ${
                    pack.status === "installed"
                      ? "bg-[#22C55E]/[0.07] border-[#22C55E]/40"
                      : pack.status === "updateAvailable" ||
                          pack.status === "corrupt" ||
                          pack.status === "missing"
                        ? "bg-[#F59E0B]/[0.07] border-[#F59E0B]/40"
                        : "bg-[#232732] border-[#2E3442]"
                  }`}
                >
                  <div className="flex items-start justify-between gap-2">
                    <div className="min-w-0">
                      <div className="flex items-center gap-1.5 flex-wrap">
                        <span className="text-xs sm:text-sm font-semibold text-[#F1F4F9]">
                          {pack.name}
                        </span>
                        <span className="text-[10px] px-1.5 py-0.5 rounded bg-[#121418] border border-[#2E3442] text-[#9BA5B8]">
                          {pack.license}
                        </span>
                        {pack.status === "installed" && (
                          <span className="text-[10px] px-1.5 py-0.5 rounded bg-[#22C55E]/20 text-[#86EFAC] font-semibold flex items-center gap-1">
                            <CheckCircle2 className="w-3 h-3" />
                            Installed ({pack.installedQuality === "full" ? "Full" : "Lean"})
                          </span>
                        )}
                        {pack.status === "updateAvailable" && (
                          <span className="text-[10px] px-1.5 py-0.5 rounded bg-[#F59E0B]/15 text-[#FCD34D] font-semibold flex items-center gap-1">
                            <AlertTriangle className="w-3 h-3" />
                            Update Available ({pack.installedQuality === "full" ? "Full" : "Lean"})
                          </span>
                        )}
                        {pack.status === "notInstalled" && (
                          <span className="text-[10px] px-1.5 py-0.5 rounded bg-[#F59E0B]/15 text-[#FCD34D] font-medium flex items-center gap-1">
                            <AlertTriangle className="w-3 h-3" />
                            Not Installed
                          </span>
                        )}
                        {pack.status === "corrupt" && (
                          <span className="text-[10px] px-1.5 py-0.5 rounded bg-[#FF5A4E]/15 text-[#FCA5A5] font-medium flex items-center gap-1">
                            <AlertCircle className="w-3 h-3" />
                            Corrupt — Reinstall
                          </span>
                        )}
                        {pack.status === "missing" && (
                          <span className="text-[10px] px-1.5 py-0.5 rounded bg-[#FF5A4E]/15 text-[#FCA5A5] font-medium flex items-center gap-1">
                            <AlertCircle className="w-3 h-3" />
                            Folder Missing
                          </span>
                        )}
                      </div>
                      <p className="text-[11px] text-[#9BA5B8] mt-1 leading-snug">
                        {pack.description}
                      </p>
                      <div className="text-[10px] text-[#8F99AB] mt-1 flex items-center gap-2 flex-wrap">
                        <span>{pack.author}</span>
                        {!pack.custom && (
                          <>
                            <span>•</span>
                            <div className="inline-flex rounded bg-[#14171F] border border-[#2E3442] p-0.5">
                              <button
                                type="button"
                                disabled={isInst}
                                onClick={() =>
                                  setQualityChoice((prev) => ({ ...prev, [pack.id]: "lean" }))
                                }
                                className={`px-1.5 py-0.5 rounded text-[10px] cursor-pointer ${
                                  selectedQ === "lean"
                                    ? "bg-[#38BDF8]/20 text-[#7DD3FC] font-semibold"
                                    : "text-[#8F99AB]"
                                }`}
                              >
                                Lean (~{formatMb(pack.leanApproxBytes)})
                              </button>
                              <button
                                type="button"
                                disabled={isInst}
                                onClick={() =>
                                  setQualityChoice((prev) => ({ ...prev, [pack.id]: "full" }))
                                }
                                className={`px-1.5 py-0.5 rounded text-[10px] cursor-pointer ${
                                  selectedQ === "full"
                                    ? "bg-[#A78BFA]/20 text-[#DDD6FE] font-semibold"
                                    : "text-[#8F99AB]"
                                }`}
                              >
                                Full (~{formatMb(pack.fullApproxBytes)})
                              </button>
                            </div>
                          </>
                        )}
                      </div>
                    </div>

                    <div className="flex items-center gap-1.5 shrink-0">
                      {isInst ? (
                        <button
                          type="button"
                          onClick={() => void handleCancelSfz()}
                          className="h-8 px-2.5 rounded-lg bg-[#FF5A4E]/15 hover:bg-[#FF5A4E]/25 border border-[#FF5A4E]/40 text-[#FCA5A5] text-xs font-medium flex items-center gap-1 cursor-pointer"
                        >
                          <XCircle className="w-3.5 h-3.5" />
                          <span>Cancel</span>
                        </button>
                      ) : pack.status === "missing" && pack.externalReference ? (
                        <>
                          <button
                            type="button"
                            onClick={() => void handleRelinkSfzFolder(pack)}
                            className="h-8 px-2.5 rounded-lg bg-[#38BDF8] hover:bg-[#0EA5E9] text-[#082F49] text-xs font-semibold cursor-pointer"
                          >
                            Locate Folder
                          </button>
                          <button
                            type="button"
                            onClick={() => void handleUninstallSfz(pack)}
                            className="h-8 px-2 rounded-lg bg-[#2A1B1E] border border-[#FF5A4E]/35 text-[#FCA5A5] text-[10px] cursor-pointer"
                          >
                            Unlink
                          </button>
                        </>
                      ) : pack.status === "updateAvailable" ? (
                        <>
                          <button
                            type="button"
                            disabled={anyBusy}
                            onClick={() =>
                              void handleInstallSfz(pack, pack.installedQuality ?? "lean")
                            }
                            className="h-8 px-3 rounded-lg bg-[#F59E0B] hover:bg-[#FBBF24] disabled:opacity-45 text-[#121418] text-xs font-semibold flex items-center gap-1.5 cursor-pointer disabled:cursor-not-allowed"
                          >
                            <RefreshCw className="w-3.5 h-3.5" />
                            <span>Update</span>
                          </button>
                          <button
                            type="button"
                            disabled={anyBusy}
                            onClick={() => void handleUninstallSfz(pack)}
                            title="Uninstall pack"
                            className="h-8 px-2 rounded-lg bg-[#1A1E29] hover:bg-[#FF5A4E]/15 border border-[#2E3442] hover:border-[#FF5A4E]/40 text-[#9BA5B8] hover:text-[#FCA5A5] flex items-center gap-1 text-[10px] cursor-pointer disabled:opacity-45"
                          >
                            <Trash2 className="w-3.5 h-3.5" />
                          </button>
                        </>
                      ) : pack.status === "installed" ? (
                        <>
                          {!pack.custom && pack.installedQuality === "lean" && (
                            <button
                              type="button"
                              disabled={anyBusy}
                              onClick={() => void handleInstallSfz(pack, "full")}
                              className="h-8 px-2.5 rounded-lg bg-[#A78BFA]/20 hover:bg-[#A78BFA]/30 border border-[#A78BFA]/45 text-[#DDD6FE] text-[11px] font-medium cursor-pointer disabled:opacity-45"
                            >
                              Upgrade to Full
                            </button>
                          )}
                          <button
                            type="button"
                            disabled={anyBusy}
                            onClick={() => void handleUninstallSfz(pack)}
                            title={pack.externalReference ? "Unlink (keeps files)" : "Uninstall pack"}
                            className="h-8 px-2 rounded-lg bg-[#1A1E29] hover:bg-[#FF5A4E]/15 border border-[#2E3442] hover:border-[#FF5A4E]/40 text-[#9BA5B8] hover:text-[#FCA5A5] flex items-center gap-1 text-[10px] cursor-pointer disabled:opacity-45"
                          >
                            {pack.externalReference ? (
                              <>
                                <Link2Off className="w-3.5 h-3.5" />
                                <span>Unlink (keeps files)</span>
                              </>
                            ) : (
                              <Trash2 className="w-3.5 h-3.5" />
                            )}
                          </button>
                        </>
                      ) : pack.custom ? (
                        <button
                          type="button"
                          disabled={anyBusy}
                          onClick={() => void handleUninstallSfz(pack)}
                          className="h-8 px-2.5 rounded-lg bg-[#2A1B1E] border border-[#FF5A4E]/35 text-[#FCA5A5] text-[11px] font-medium cursor-pointer disabled:opacity-45"
                        >
                          Remove
                        </button>
                      ) : (
                        <button
                          type="button"
                          disabled={anyBusy}
                          onClick={() => void handleInstallSfz(pack, selectedQ)}
                          className="h-8 px-3 rounded-lg bg-gradient-to-r from-[#7C3AED] to-[#38BDF8] hover:brightness-110 disabled:opacity-45 text-white text-xs font-semibold flex items-center gap-1.5 cursor-pointer disabled:cursor-not-allowed"
                        >
                          <Download className="w-3.5 h-3.5" />
                          <span>{pack.status === "corrupt" ? "Reinstall" : "Install"}</span>
                        </button>
                      )}
                    </div>
                  </div>

                  {isInst && prog && (
                    <div className="space-y-1">
                      <div className="flex items-center justify-between text-[10px] text-[#9BA5B8] tabular-nums">
                        <span className="truncate">{prog.message}</span>
                        <span>{pct}%</span>
                      </div>
                      <div className="h-1.5 rounded-full bg-[#121418] overflow-hidden">
                        <div
                          className="h-full bg-gradient-to-r from-[#7C3AED] to-[#38BDF8] transition-all duration-200"
                          style={{ width: `${Math.max(4, pct)}%` }}
                        />
                      </div>
                    </div>
                  )}
                </div>
              );
            })}

            {/* Sound Packs Header + Local .sf2 Import */}
            <div className="flex items-center justify-between gap-2 px-0.5 pt-2">
              <span className="text-[11px] font-semibold uppercase tracking-wider text-[#8F99AB]">
                Fallback SoundFonts (.sf2)
              </span>
              <button
                type="button"
                disabled={anyBusy}
                onClick={() => void handleImportLocal()}
                className="h-7 px-2.5 rounded-lg bg-[#232732] hover:bg-[#2E3442] disabled:opacity-45 border border-[#3D4557] text-[11px] font-medium text-[#E2E8F0] flex items-center gap-1.5 cursor-pointer disabled:cursor-not-allowed transition-colors"
              >
                <FolderOpen className="w-3.5 h-3.5 text-[#38BDF8]" />
                <span>Import .sf2</span>
              </button>
            </div>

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
                        {pack.recommended && (
                          <span className="text-[10px] px-1.5 py-0.5 rounded bg-[#A78BFA]/20 border border-[#A78BFA]/35 text-[#DDD6FE] font-semibold flex items-center gap-1">
                            <Sparkles className="w-2.5 h-2.5" />
                            Recommended
                          </span>
                        )}
                        {pack.custom && (
                          <span className="text-[10px] px-1.5 py-0.5 rounded bg-[#38BDF8]/15 border border-[#38BDF8]/30 text-[#7DD3FC] font-medium">
                            Custom
                          </span>
                        )}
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

            {/* AI MIDI Engine Card (YourMT3+ & ADTOF) */}
            <div
              className={`rounded-xl border p-3 flex flex-col gap-2.5 transition-colors ${
                importTools?.yourmt3Ready && importTools?.adtofReady
                  ? "bg-[#A78BFA]/[0.08] border-[#A78BFA]/45"
                  : "bg-[#232732] border-[#2E3442]"
              }`}
            >
              <div className="flex items-start justify-between gap-3">
                <div className="min-w-0">
                  <div className="flex items-center gap-2 flex-wrap">
                    <span className="text-xs sm:text-sm font-semibold text-[#F1F4F9] flex items-center gap-1.5">
                      <Wand2 className="w-3.5 h-3.5 text-[#C4B5FD]" />
                      AI MIDI Engine
                    </span>
                    <span className="text-[10px] px-1.5 py-0.5 rounded bg-[#121418] border border-[#2E3442] text-[#9BA5B8]">
                      YourMT3+, ADTOF &amp; Basic Pitch
                    </span>
                    {importTools?.cudaGpuName ? (
                      <span className="text-[10px] px-1.5 py-0.5 rounded bg-[#38BDF8]/15 text-[#7DD3FC] font-medium">
                        CUDA GPU: {importTools.cudaGpuName}
                      </span>
                    ) : (
                      <span className="text-[10px] px-1.5 py-0.5 rounded bg-[#121418] border border-[#2E3442] text-[#8F99AB]">
                        CPU Mode
                      </span>
                    )}
                    {importTools?.yourmt3Ready &&
                    importTools?.adtofReady &&
                    importTools?.basicPitchReady ? (
                      <span className="text-[10px] px-1.5 py-0.5 rounded bg-[#22C55E]/20 text-[#86EFAC] font-semibold flex items-center gap-1">
                        <CheckCircle2 className="w-3 h-3" />
                        Installed &amp; Ready
                      </span>
                    ) : importTools && !importTools.uvReady ? (
                      <span className="text-[10px] px-1.5 py-0.5 rounded bg-[#F59E0B]/15 text-[#FCD34D] font-semibold flex items-center gap-1">
                        <AlertCircle className="w-3 h-3" />
                        uv Missing
                      </span>
                    ) : importTools?.yourmt3Ready && importTools?.adtofReady ? (
                      <>
                        <span className="text-[10px] px-1.5 py-0.5 rounded bg-[#22C55E]/20 text-[#86EFAC] font-semibold flex items-center gap-1">
                          <CheckCircle2 className="w-3 h-3" />
                          YourMT3+ &amp; ADTOF Ready
                        </span>
                        <span className="text-[10px] px-1.5 py-0.5 rounded bg-[#F59E0B]/15 text-[#FCD34D] font-semibold flex items-center gap-1">
                          <AlertCircle className="w-3 h-3" />
                          Basic Pitch Missing (Optional)
                        </span>
                      </>
                    ) : (
                      <span className="text-[10px] px-1.5 py-0.5 rounded bg-[#F59E0B]/15 text-[#FCD34D] font-semibold flex items-center gap-1">
                        <AlertCircle className="w-3 h-3" />
                        {importTools?.yourmt3Ready
                          ? "ADTOF Missing"
                          : "Not Installed"}
                      </span>
                    )}
                  </div>
                  <p className="text-[11px] text-[#9BA5B8] mt-1 leading-snug">
                    Converts any .mp3/.wav song into full multi-track MIDI (Strings, Guitars, Piano, Brass, Bass &amp; Drums) locally on your PC.
                  </p>
                  <div className="text-[10px] text-[#8F99AB] mt-1 flex items-center gap-2">
                    <span>Open-Source Local AI</span>
                    <span>•</span>
                    <span className="flex items-center gap-1 tabular-nums">
                      <HardDrive className="w-3 h-3" />
                      ~536 MB model checkpoint
                    </span>
                  </div>
                </div>

                {/* AI Engine Action Controls */}
                <div className="flex items-center gap-1.5 shrink-0">
                  {installingAi ? (
                    <button
                      type="button"
                      onClick={() => void handleCancelAiInstall()}
                      className="h-8 px-3 rounded-lg bg-[#FF5A4E]/15 hover:bg-[#FF5A4E]/25 border border-[#FF5A4E]/50 text-[#FCA5A5] text-xs font-medium flex items-center gap-1.5 cursor-pointer"
                    >
                      <XCircle className="w-3.5 h-3.5" />
                      <span>Cancel</span>
                    </button>
                  ) : importTools?.yourmt3Ready &&
                    importTools?.adtofReady &&
                    importTools?.basicPitchReady ? (
                    <button
                      type="button"
                      onClick={() => void handleInstallAiEngine()}
                      title="Re-verify AI MIDI Engine models"
                      className="h-8 px-2.5 rounded-lg bg-[#121418] hover:bg-[#2E3442] border border-[#2E3442] text-[#C9D1DF] text-xs font-medium flex items-center gap-1.5 cursor-pointer"
                    >
                      <RefreshCw className="w-3.5 h-3.5" />
                      <span>Verify</span>
                    </button>
                  ) : importTools?.yourmt3Ready && importTools?.adtofReady ? (
                    <button
                      type="button"
                      disabled={Boolean(installingPackId)}
                      onClick={() => void handleInstallAiEngine()}
                      title="Install optional Basic Pitch ONNX guitar booster"
                      className="h-8 px-3 rounded-lg bg-[#F59E0B] hover:bg-[#FBBF24] disabled:opacity-45 text-[#121418] text-xs font-semibold flex items-center gap-1.5 cursor-pointer disabled:cursor-not-allowed transition-colors"
                    >
                      <Download className="w-3.5 h-3.5" />
                      <span>Update Engine</span>
                    </button>
                  ) : (
                    <button
                      type="button"
                      disabled={Boolean(installingPackId) || (importTools !== null && !importTools.uvReady)}
                      onClick={() => void handleInstallAiEngine()}
                      className="h-8 px-3 rounded-lg bg-[#A78BFA] hover:bg-[#C4B5FD] disabled:opacity-45 text-[#121418] text-xs font-semibold flex items-center gap-1.5 cursor-pointer disabled:cursor-not-allowed transition-colors"
                    >
                      <Download className="w-3.5 h-3.5" />
                      <span>Install</span>
                    </button>
                  )}
                </div>
              </div>

              {/* AI Engine Live Progress Bar */}
              {installingAi && aiProgress && (
                <div className="flex flex-col gap-1">
                  <div className="flex items-center justify-between text-[10px] tabular-nums text-[#C9D1DF]">
                    <span className="flex items-center gap-1.5 truncate">
                      <Loader2 className="w-3 h-3 animate-spin text-[#A78BFA] shrink-0" />
                      <span className="truncate">{aiProgress.message}</span>
                    </span>
                    <span className="shrink-0 pl-2">
                      {Math.round(aiProgress.percent)}%
                    </span>
                  </div>
                  <div className="h-2 w-full rounded-full bg-[#121418] border border-[#2E3442] overflow-hidden">
                    <div
                      style={{
                        width: `${Math.max(3, Math.min(100, aiProgress.percent))}%`,
                      }}
                      className="h-full bg-gradient-to-r from-[#A78BFA] to-[#38BDF8] transition-[width] duration-200"
                    />
                  </div>
                </div>
              )}
            </div>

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
            onClick={() => clearLogs()}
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
