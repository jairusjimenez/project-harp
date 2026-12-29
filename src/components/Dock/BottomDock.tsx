import { lazy, Suspense, useEffect, useRef, useState } from "react";
import {
  Grid2X2,
  Grid3X3,
  Keyboard,
  LayoutGrid,
  Library,
  Loader2,
  Music2,
  Package,
  Scissors,
  Sliders,
} from "lucide-react";
import { normalizeFxParams } from "../../lib/fxCatalog";
import { DRUM_PADS, getInstrumentById } from "../../lib/instruments";
import { drumActionId, formatKeycapShort } from "../../lib/keybinds";
import { canTrackRecordAudio } from "../../lib/recording";
import { resolveDrumDockSwitcherState } from "../../lib/stepSequencer";
import { isTrackMidiActive, useDawStore } from "../../store/useDawStore";
import { useKeybindStore } from "../../store/useKeybindStore";
import { usePluginsStore } from "../../store/usePluginsStore";
import { PresetIcon } from "../Timeline/AddTrackMenu";
import { InstrumentPicker } from "../Timeline/InstrumentPicker";
import { DrumPadsDock } from "./DrumPadsDock";
import { FxLibraryDock } from "./FxLibraryDock";
import { FxRackDock } from "./FxRackDock";
import { MelodicKeyboardDock } from "./MelodicKeyboardDock";
import { MicStripDock } from "./MicStripDock";

const ClipExtractorDock = lazy(() =>
  import("./ClipExtractorDock").then((m) => ({
    default: m.ClipExtractorDock,
  }))
);
const PluginsDock = lazy(() =>
  import("./PluginsDock").then((m) => ({ default: m.PluginsDock }))
);
const PianoRollDock = lazy(() =>
  import("./PianoRoll/PianoRollDock").then((m) => ({
    default: m.PianoRollDock,
  }))
);
const StepSequencerDock = lazy(() =>
  import("./StepSequencer/StepSequencerDock").then((m) => ({
    default: m.StepSequencerDock,
  }))
);

export function BottomDock() {
  const selectedTrack = useDawStore(
    (s) => s.tracks.find((t) => t.id === s.selectedTrackId) ?? s.tracks[0] ?? null
  );
  const setTrackInstrument = useDawStore((s) => s.setTrackInstrument);
  const soundfont = useDawStore((s) => s.soundfont);
  const activeTab = useDawStore((s) => s.activeDockTab);
  const setActiveTab = useDawStore((s) => s.setActiveDockTab);
  const drumDockView = useDawStore((s) => s.drumDockView);
  const setDrumDockView = useDawStore((s) => s.setDrumDockView);
  const bindings = useKeybindStore((s) => s.bindings);
  const pluginInstalling = usePluginsStore(
    (s) => s.installingAi || s.installingPackId !== null
  );

  const [libraryRefresh, setLibraryRefresh] = useState(0);
  const [manualHeight, setManualHeight] = useState<number | null>(null);
  const [pianoRollExpanded, setPianoRollExpanded] = useState(false);
  const [viewportHeight, setViewportHeight] = useState<number>(() =>
    typeof window !== "undefined" ? window.innerHeight : 900
  );
  const resizeDragRef = useRef<{ startY: number; startHeight: number } | null>(
    null
  );
  const sectionRef = useRef<HTMLElement | null>(null);

  useEffect(() => {
    const onResize = () => setViewportHeight(window.innerHeight);
    window.addEventListener("resize", onResize);
    return () => window.removeEventListener("resize", onResize);
  }, []);

  const instrument = selectedTrack
    ? getInstrumentById(selectedTrack.instrumentId)
    : null;

  const isInstrumentTrack =
    selectedTrack !== null && isTrackMidiActive(selectedTrack);

  const isDrumTrack =
    selectedTrack !== null &&
    selectedTrack.preset !== "mic" &&
    selectedTrack.preset !== "fx" &&
    (selectedTrack.preset === "drums" || Boolean(instrument?.isDrum));

  const isDrumInstrumentTrack = isInstrumentTrack && Boolean(instrument?.isDrum);

  const isStepSequencerVisible =
    activeTab === "instrument" &&
    isDrumTrack &&
    (drumDockView === "sequencer" || !isInstrumentTrack);

  const drumSwitcher = resolveDrumDockSwitcherState(
    isInstrumentTrack,
    activeTab,
    drumDockView
  );

  const hasActiveFx =
    selectedTrack !== null &&
    !selectedTrack.fx.bypassed &&
    (normalizeFxParams(selectedTrack.fx).slots?.some((s) => s.enabled) ??
      false);

  const computedHeight = (() => {
    if (manualHeight !== null) return manualHeight;
    if (activeTab === "pianoRoll") {
      return pianoRollExpanded
        ? Math.max(380, Math.round(viewportHeight * 0.72))
        : Math.min(460, Math.max(340, Math.round(viewportHeight * 0.52)));
    }
    if (isStepSequencerVisible) {
      return Math.min(430, Math.max(320, Math.round(viewportHeight * 0.45)));
    }
    return undefined;
  })();

  const handleResizePointerDown = (e: React.PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0) return;
    e.preventDefault();
    e.currentTarget.setPointerCapture(e.pointerId);
    const currentH =
      sectionRef.current?.getBoundingClientRect().height ??
      computedHeight ??
      280;
    resizeDragRef.current = { startY: e.clientY, startHeight: currentH };
  };

  const handleResizePointerMove = (e: React.PointerEvent<HTMLDivElement>) => {
    const drag = resizeDragRef.current;
    if (!drag) return;
    const maxH = Math.max(340, Math.round(viewportHeight * 0.78));
    const nextH = Math.round(
      Math.max(220, Math.min(maxH, drag.startHeight + (drag.startY - e.clientY)))
    );
    setManualHeight(nextH);
  };

  const handleResizePointerUp = () => {
    resizeDragRef.current = null;
  };

  const handleTogglePianoRollExpand = () => {
    setManualHeight(null);
    setPianoRollExpanded((v) => !v);
  };

  return (
    <section
      ref={sectionRef}
      aria-label="Instrument and FX dock"
      style={computedHeight ? { height: `${computedHeight}px` } : undefined}
      className={`safe-bottom console-panel relative ${
        computedHeight ? "" : "h-[232px] sm:h-[280px]"
      } shrink-0 bg-[#1A1D24] border-t border-[#2E3442] flex flex-col`}
    >
      {/* Top-edge drag handle for resizing Bottom Dock height */}
      <div
        role="separator"
        aria-orientation="horizontal"
        aria-label="Resize bottom dock height"
        title="Drag to resize dock height (double-click to reset)"
        onPointerDown={handleResizePointerDown}
        onPointerMove={handleResizePointerMove}
        onPointerUp={handleResizePointerUp}
        onPointerCancel={handleResizePointerUp}
        onLostPointerCapture={handleResizePointerUp}
        onDoubleClick={() => {
          setManualHeight(null);
          setPianoRollExpanded(false);
        }}
        className="absolute -top-1 left-0 right-0 h-2.5 z-30 cursor-ns-resize group flex items-center justify-center touch-none"
      >
        <span className="w-10 h-1 rounded-full bg-[#3D4557]/0 group-hover:bg-[#38BDF8]/70 transition-colors" />
      </div>

      {/* Dock Context Header + 6-Tab Switcher */}
      <div className="h-12 shrink-0 px-2.5 sm:px-4 border-b border-[#2E3442] flex items-center justify-between gap-2 overflow-x-auto">
        <div className="flex items-center gap-2.5 min-w-0">
          {/* Tab Switcher */}
          <div
            role="tablist"
            aria-label="Bottom dock mode"
            className="h-9 flex items-center bg-[#121418] border border-[#2E3442] rounded-lg p-0.5 gap-0.5 shrink-0"
          >
            <button
              type="button"
              role="tab"
              aria-selected={activeTab === "instrument"}
              onClick={() => setActiveTab("instrument")}
              className={`h-8 px-3 rounded-md text-xs font-medium flex items-center gap-1.5 transition-colors cursor-pointer ${
                activeTab === "instrument"
                  ? "bg-[#232732] text-[#F1F4F9]"
                  : "text-[#8F99AB] hover:text-[#F1F4F9]"
              }`}
            >
              <Music2 className="w-3.5 h-3.5" />
              <span>Instrument</span>
            </button>

            <button
              type="button"
              role="tab"
              aria-selected={activeTab === "pianoRoll"}
              onClick={() => setActiveTab("pianoRoll")}
              className={`h-8 px-3 rounded-md text-xs font-medium flex items-center gap-1.5 transition-colors cursor-pointer ${
                activeTab === "pianoRoll"
                  ? "bg-[#232732] text-[#F1F4F9]"
                  : "text-[#8F99AB] hover:text-[#F1F4F9]"
              }`}
            >
              <Grid3X3 className="w-3.5 h-3.5 text-[#38BDF8]" />
              <span>Piano Roll</span>
            </button>

            <button
              type="button"
              role="tab"
              aria-selected={activeTab === "fx"}
              onClick={() => setActiveTab("fx")}
              className={`h-8 px-3 rounded-md text-xs font-medium flex items-center gap-1.5 transition-colors cursor-pointer ${
                activeTab === "fx"
                  ? "bg-[#232732] text-[#F1F4F9]"
                  : "text-[#8F99AB] hover:text-[#F1F4F9]"
              }`}
            >
              <Sliders className="w-3.5 h-3.5 text-[#C084FC]" />
              <span>FX Rack</span>
              {hasActiveFx && (
                <span
                  className="w-1.5 h-1.5 rounded-full bg-[#C084FC]"
                  aria-hidden="true"
                />
              )}
            </button>

            <button
              type="button"
              role="tab"
              aria-selected={activeTab === "extractor"}
              onClick={() => setActiveTab("extractor")}
              className={`h-8 px-3 rounded-md text-xs font-medium flex items-center gap-1.5 transition-colors cursor-pointer ${
                activeTab === "extractor"
                  ? "bg-[#232732] text-[#F1F4F9]"
                  : "text-[#8F99AB] hover:text-[#F1F4F9]"
              }`}
            >
              <Scissors className="w-3.5 h-3.5 text-[#38BDF8]" />
              <span>Clip Extractor</span>
            </button>

            <button
              type="button"
              role="tab"
              aria-selected={activeTab === "library"}
              onClick={() => setActiveTab("library")}
              className={`h-8 px-3 rounded-md text-xs font-medium flex items-center gap-1.5 transition-colors cursor-pointer ${
                activeTab === "library"
                  ? "bg-[#232732] text-[#F1F4F9]"
                  : "text-[#8F99AB] hover:text-[#F1F4F9]"
              }`}
            >
              <Library className="w-3.5 h-3.5 text-[#F59E0B]" />
              <span>FX Library</span>
            </button>

            <button
              type="button"
              role="tab"
              aria-selected={activeTab === "plugins"}
              onClick={() => setActiveTab("plugins")}
              className={`h-8 px-3 rounded-md text-xs font-medium flex items-center gap-1.5 transition-colors cursor-pointer ${
                activeTab === "plugins"
                  ? "bg-[#232732] text-[#F1F4F9]"
                  : "text-[#8F99AB] hover:text-[#F1F4F9]"
              }`}
            >
              <Package className="w-3.5 h-3.5 text-[#38BDF8]" />
              <span>Plugins</span>
              {pluginInstalling ? (
                <Loader2
                  className="w-3 h-3 animate-spin text-[#A78BFA]"
                  aria-label="Installing plugin"
                />
              ) : (
                soundfont.loaded && (
                  <span
                    className="w-1.5 h-1.5 rounded-full bg-[#22C55E]"
                    aria-hidden="true"
                  />
                )
              )}
            </button>
          </div>

          {activeTab === "instrument" && selectedTrack && (
            <div className="flex items-center gap-2 min-w-0">
              <span
                className="w-6 h-6 rounded-md flex items-center justify-center shrink-0"
                style={{
                  backgroundColor: `${selectedTrack.color}26`,
                  color: selectedTrack.color,
                }}
              >
                <PresetIcon
                  preset={selectedTrack.preset}
                  className="w-3.5 h-3.5"
                />
              </span>
              <span className="text-xs font-semibold text-[#F1F4F9] truncate hidden xl:inline">
                {selectedTrack.name}
              </span>

              {isInstrumentTrack && (
                <InstrumentPicker
                  value={selectedTrack.instrumentId}
                  trackPreset={selectedTrack.preset}
                  ariaLabel="Selected track instrument"
                  onChange={(instId) =>
                    setTrackInstrument(selectedTrack.id, instId)
                  }
                />
              )}
            </div>
          )}

          {isDrumTrack &&
            (activeTab === "instrument" || activeTab === "pianoRoll") && (
              <div
                role="group"
                aria-label="Drum editor view"
                className="h-8 flex items-center bg-[#121418] border border-[#2E3442] rounded-lg p-0.5 gap-0.5 shrink-0"
              >
                <button
                  type="button"
                  onClick={() => {
                    if (isInstrumentTrack) {
                      setDrumDockView("sequencer");
                    }
                    setActiveTab("instrument");
                  }}
                  aria-pressed={drumSwitcher.sequencerPressed}
                  className={`h-7 px-2.5 rounded-md text-[11px] font-medium flex items-center gap-1.5 transition-colors cursor-pointer ${
                    drumSwitcher.sequencerPressed
                      ? "bg-[#F59E0B]/20 text-[#FDE68A] border border-[#F59E0B]/40"
                      : "text-[#8F99AB] hover:text-[#F1F4F9]"
                  }`}
                >
                  <LayoutGrid className="w-3 h-3" />
                  <span>Step Sequencer</span>
                </button>
                <button
                  type="button"
                  disabled={drumSwitcher.padsDisabled}
                  title={
                    drumSwitcher.padsDisabled
                      ? "Switch to MIDI Mode to play Drum Pads"
                      : "Play live Drum Pads"
                  }
                  onClick={() => {
                    if (drumSwitcher.padsDisabled) return;
                    setDrumDockView("pads");
                    setActiveTab("instrument");
                  }}
                  aria-pressed={drumSwitcher.padsPressed}
                  className={`h-7 px-2.5 rounded-md text-[11px] font-medium flex items-center gap-1.5 transition-colors ${
                    drumSwitcher.padsDisabled
                      ? "text-[#5A6478] opacity-55 cursor-not-allowed"
                      : drumSwitcher.padsPressed
                        ? "bg-[#F59E0B]/20 text-[#FDE68A] border border-[#F59E0B]/40 cursor-pointer"
                        : "text-[#8F99AB] hover:text-[#F1F4F9] cursor-pointer"
                  }`}
                >
                  <Grid2X2 className="w-3 h-3" />
                  <span>Drum Pads</span>
                </button>
                <button
                  type="button"
                  onClick={() => setActiveTab("pianoRoll")}
                  aria-pressed={activeTab === "pianoRoll"}
                  className={`h-7 px-2.5 rounded-md text-[11px] font-medium flex items-center gap-1.5 transition-colors cursor-pointer ${
                    activeTab === "pianoRoll"
                      ? "bg-[#38BDF8]/20 text-[#BAE6FD] border border-[#38BDF8]/40"
                      : "text-[#8F99AB] hover:text-[#F1F4F9]"
                  }`}
                >
                  <Grid3X3 className="w-3 h-3" />
                  <span>Piano Roll</span>
                </button>
              </div>
            )}
        </div>

        <div className="flex items-center gap-2 shrink-0">
          {activeTab === "instrument" &&
            isDrumInstrumentTrack &&
            drumDockView === "pads" && (
              <span className="text-[11px] text-[#8F99AB] hidden 2xl:flex items-center gap-1.5 mr-1">
                <Keyboard className="w-3.5 h-3.5" />
                <span>
                  Pads:{" "}
                  {DRUM_PADS.slice(0, 8)
                    .map((p) => formatKeycapShort(bindings[drumActionId(p.midi)]))
                    .join(" ")}{" "}
                  +{" "}
                  {DRUM_PADS.slice(8, 12)
                    .map((p) => formatKeycapShort(bindings[drumActionId(p.midi)]))
                    .join(" ")}
                </span>
              </span>
            )}

          <button
            type="button"
            onClick={() =>
              setActiveTab(activeTab === "plugins" ? "instrument" : "plugins")
            }
            title={
              soundfont.loaded
                ? `Active Sound Pack: ${soundfont.name} (click to manage)`
                : "Click to open Plugins and install 260+ studio instrument sounds"
            }
            className={`h-8 px-2.5 rounded-lg border text-[11px] font-medium truncate max-w-[185px] cursor-pointer transition-colors ${
              soundfont.loaded
                ? "bg-[#22C55E]/15 border-[#22C55E]/40 text-[#86EFAC] hover:bg-[#22C55E]/25"
                : "bg-[#121418] border-[#2E3442] text-[#9BA5B8] hover:border-[#38BDF8] hover:text-[#F1F4F9]"
            }`}
          >
            {soundfont.loaded ? soundfont.label : "Built-in Synth • Get Sounds"}
          </button>
        </div>
      </div>

      {/* Context-Aware Body */}
      <div
        className={
          activeTab === "pianoRoll" || isStepSequencerVisible
            ? "flex-1 min-h-0 overflow-hidden"
            : "flex-1 min-h-0 p-3 sm:px-4 sm:py-2.5 overflow-x-auto"
        }
      >
        {activeTab === "pianoRoll" ? (
          <Suspense
            fallback={
              <div className="h-full flex items-center justify-center text-xs text-[#8F99AB] gap-2">
                <Loader2 className="w-4 h-4 animate-spin" />
                <span>Loading Piano Roll...</span>
              </div>
            }
          >
            <PianoRollDock
              expanded={pianoRollExpanded}
              onToggleExpand={handleTogglePianoRollExpand}
            />
          </Suspense>
        ) : activeTab === "plugins" ? (
          <Suspense
            fallback={
              <div className="h-full flex items-center justify-center text-xs text-[#8F99AB] gap-2">
                <Loader2 className="w-4 h-4 animate-spin" />
                <span>Loading Plugins...</span>
              </div>
            }
          >
            <PluginsDock />
          </Suspense>
        ) : activeTab === "extractor" ? (
          <Suspense
            fallback={
              <div className="h-full flex items-center justify-center text-xs text-[#8F99AB] gap-2">
                <Loader2 className="w-4 h-4 animate-spin" />
                <span>Loading Clip Extractor...</span>
              </div>
            }
          >
            <ClipExtractorDock
              onSavedToLibrary={() => setLibraryRefresh((n) => n + 1)}
            />
          </Suspense>
        ) : activeTab === "library" ? (
          <FxLibraryDock refreshToken={libraryRefresh} />
        ) : activeTab === "fx" ? (
          selectedTrack ? (
            <FxRackDock track={selectedTrack} />
          ) : (
            <div className="h-full flex items-center justify-center text-xs text-[#8F99AB]">
              Select or add a track to shape its sound with the FX Rack.
            </div>
          )
        ) : !selectedTrack ? (
          <div className="h-full flex items-center justify-center text-xs text-[#8F99AB]">
            Click <strong className="mx-1 text-[#F1F4F9]">+ Add Track</strong>{" "}
            above to create a Drums, Piano, Guitar, Bass, Synth, Mic, or FX track.
          </div>
        ) : selectedTrack.preset === "mic" ||
          (canTrackRecordAudio(selectedTrack) && selectedTrack.mic.armed) ? (
          <MicStripDock track={selectedTrack} />
        ) : isDrumTrack ? (
          drumDockView === "sequencer" || !isInstrumentTrack ? (
            <Suspense
              fallback={
                <div className="h-full flex items-center justify-center text-xs text-[#8F99AB] gap-2">
                  <Loader2 className="w-4 h-4 animate-spin" />
                  <span>Loading Step Sequencer...</span>
                </div>
              }
            >
              <StepSequencerDock track={selectedTrack} />
            </Suspense>
          ) : (
            <DrumPadsDock track={selectedTrack} />
          )
        ) : !isInstrumentTrack ? (
          <FxRackDock track={selectedTrack} />
        ) : (
          <MelodicKeyboardDock track={selectedTrack} />
        )}
      </div>
    </section>
  );
}
