import {
  memo,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type RefObject,
} from "react";
import { createPortal } from "react-dom";
import { Link2, Music2, Repeat, RotateCcw, X } from "lucide-react";
import {
  clampFadePair,
  getAudioClipEffectiveDurationSecs,
  isAudioClipLoopOrPhaseActive,
} from "../../lib/arrangement";
import { liveRecordingBuffer } from "../../lib/liveRecordingBuffer";
import { SNAP_SUBDIVISION_BEATS } from "../../store/useDawStore";
import type { AudioClip, LiveRecordingClip } from "../../types/daw";
import {
  buildEqualPowerFadeSvgPaths,
  type AltCloneDragStartPayload,
} from "./MidiClipBlock";

const MAX_WAVEFORM_CANVAS_CSS_WIDTH = 4096;

interface WaveformCanvasProps {
  peaks: number[];
  widthPx: number;
  heightPx: number;
  color: string;
  startRatio?: number;
  endRatio?: number;
  loopUnitWidthPx?: number;
  loopPhaseRatio?: number;
  headerWidth?: number;
  scrollContainerRef?: RefObject<HTMLDivElement | null>;
}

const WaveformCanvas = memo(function WaveformCanvas({
  peaks,
  widthPx,
  heightPx,
  color,
  startRatio = 0,
  endRatio = 1,
  loopUnitWidthPx,
  loopPhaseRatio = 0,
  headerWidth = 0,
  scrollContainerRef,
}: WaveformCanvasProps) {
  const containerRef = useRef<HTMLDivElement | null>(null);
  const canvasRef = useRef<HTMLCanvasElement | null>(null);

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const totalW = Math.max(8, Math.round(widthPx));
    const h = Math.max(16, Math.round(heightPx));
    const dpr = Math.min(window.devicePixelRatio || 1, 2);
    const scroller = scrollContainerRef?.current ?? null;
    const shouldVirtualize = totalW > MAX_WAVEFORM_CANVAS_CSS_WIDTH;

    let rafId: number | null = null;

    const drawSlice = () => {
      rafId = null;

      let sliceStartPx = 0;
      let drawW = totalW;

      if (shouldVirtualize) {
        const container = containerRef.current;
        if (scroller && container) {
          const scrollRect = scroller.getBoundingClientRect();
          const containerRect = container.getBoundingClientRect();
          const visLeft = scrollRect.left + headerWidth - containerRect.left;
          const visRight = scrollRect.right - containerRect.left;
          const paddedStart = Math.max(0, Math.floor(visLeft) - 32);
          const paddedEnd = Math.min(totalW, Math.ceil(visRight) + 32);
          if (paddedEnd <= paddedStart) {
            return; // Completely off-screen
          }
          sliceStartPx = paddedStart;
          drawW = Math.min(MAX_WAVEFORM_CANVAS_CSS_WIDTH, paddedEnd - paddedStart);
        } else {
          drawW = Math.min(MAX_WAVEFORM_CANVAS_CSS_WIDTH, totalW);
        }
      }

      const targetW = Math.max(1, Math.round(drawW * dpr));
      const targetH = Math.max(1, Math.round(h * dpr));
      if (canvas.width !== targetW || canvas.height !== targetH) {
        canvas.width = targetW;
        canvas.height = targetH;
      }
      canvas.style.width = `${drawW}px`;
      canvas.style.height = `${h}px`;
      canvas.style.transform =
        sliceStartPx > 0 ? `translate3d(${sliceStartPx}px, 0, 0)` : "";

      const ctx = canvas.getContext("2d");
      if (!ctx) return;

      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
      ctx.clearRect(0, 0, drawW, h);

      const midY = h / 2;

      // Subtle center axis line
      ctx.strokeStyle = "rgba(255, 255, 255, 0.14)";
      ctx.lineWidth = 1;
      ctx.beginPath();
      ctx.moveTo(0, midY);
      ctx.lineTo(drawW, midY);
      ctx.stroke();

      if (peaks.length === 0) return;

      const startIdx = Math.max(
        0,
        Math.min(peaks.length - 1, Math.floor(startRatio * peaks.length))
      );
      const endIdx = Math.max(
        startIdx + 1,
        Math.min(peaks.length, Math.ceil(endRatio * peaks.length))
      );
      const sliceLen = endIdx - startIdx;
      if (sliceLen <= 0) return;

      const barPitch = 3;
      const totalBarCount = Math.max(1, Math.floor(totalW / barPitch));
      const firstBar = Math.max(0, Math.floor(sliceStartPx / barPitch));
      const lastBar = Math.min(
        totalBarCount - 1,
        Math.ceil((sliceStartPx + drawW) / barPitch)
      );
      const maxAmp = h * 0.43;
      const isTiledLoop =
        typeof loopUnitWidthPx === "number" &&
        loopUnitWidthPx > 2 &&
        (totalW > loopUnitWidthPx + 0.5 || Math.abs(loopPhaseRatio) > 1e-4);
      const phasePx = isTiledLoop ? loopPhaseRatio * loopUnitWidthPx! : 0;

      ctx.fillStyle = color;
      for (let b = firstBar; b <= lastBar; b++) {
        let t0: number;
        let t1: number;
        if (isTiledLoop) {
          const px = b * barPitch;
          const unitW = loopUnitWidthPx!;
          const wrapped = (((px + phasePx) % unitW) + unitW) % unitW;
          t0 = wrapped / unitW;
          t1 = Math.min(1, (wrapped + barPitch) / unitW);
        } else {
          t0 = b / totalBarCount;
          t1 = (b + 1) / totalBarCount;
        }
        const i0 = startIdx + Math.floor(t0 * sliceLen);
        const i1 = Math.max(i0 + 1, startIdx + Math.ceil(t1 * sliceLen));
        let peak = 0;
        for (let i = i0; i < Math.min(i1, peaks.length); i++) {
          if (peaks[i] > peak) peak = peaks[i];
        }
        const amp = Math.max(1.5, peak * maxAmp);
        const x = b * barPitch - sliceStartPx;
        ctx.fillRect(x, midY - amp, 2, amp * 2);
      }
    };

    const scheduleDraw = () => {
      if (rafId !== null) return;
      rafId = window.requestAnimationFrame(drawSlice);
    };

    drawSlice();

    if (shouldVirtualize && scroller) {
      scroller.addEventListener("scroll", scheduleDraw, { passive: true });
      const ro =
        typeof ResizeObserver !== "undefined"
          ? new ResizeObserver(scheduleDraw)
          : null;
      ro?.observe(scroller);
      return () => {
        if (rafId !== null) window.cancelAnimationFrame(rafId);
        scroller.removeEventListener("scroll", scheduleDraw);
        ro?.disconnect();
      };
    }

    return () => {
      if (rafId !== null) window.cancelAnimationFrame(rafId);
    };
  }, [
    peaks,
    widthPx,
    heightPx,
    color,
    startRatio,
    endRatio,
    loopUnitWidthPx,
    loopPhaseRatio,
    headerWidth,
    scrollContainerRef,
  ]);

  return (
    <div
      ref={containerRef}
      style={{
        width: `${Math.max(8, Math.round(widthPx))}px`,
        height: `${heightPx}px`,
      }}
      className="relative shrink-0 pointer-events-none"
    >
      <canvas
        ref={canvasRef}
        className="block pointer-events-none will-change-transform"
      />
    </div>
  );
});

interface AudioClipBlockProps {
  clip: AudioClip;
  trackId: string;
  color: string;
  muted: boolean;
  selected: boolean;
  snapEnabled?: boolean;
  zoom: number;
  bpm: number;
  headerWidth: number;
  scrollContainerRef: RefObject<HTMLDivElement | null>;
  onSelect: (trackId: string, clipId: string, additive?: boolean) => void;
  onPushHistory: () => void;
  onMove: (
    trackId: string,
    clipId: string,
    nextStartBeat: number,
    bypassSnap?: boolean
  ) => void;
  onTrim: (
    trackId: string,
    clipId: string,
    nextStartBeat: number,
    nextTrimStartSecs: number,
    nextDurationSecs: number
  ) => void;
  onTrimEdge?: (
    trackId: string,
    clipId: string,
    edge: "left" | "right",
    nextValue: number
  ) => void;
  onLoopDrag?: (trackId: string, clipId: string, nextTotalSecs: number) => void;
  onSetFades?: (
    trackId: string,
    clipId: string,
    fadeInSecs: number,
    fadeOutSecs: number
  ) => void;
  onCommitDrag: () => void;
  onToggleSyncToBpm: (trackId: string, clipId: string) => void;
  onSetPitchSemitones: (
    trackId: string,
    clipId: string,
    semitones: number,
    recordHistory?: boolean
  ) => void;
  onDelete: (trackId: string, clipId: string) => void;
  onAltCloneStart?: (payload: AltCloneDragStartPayload) => void;
}

export const AudioClipBlock = memo(function AudioClipBlock({
  clip,
  trackId,
  color,
  muted,
  selected,
  snapEnabled = true,
  zoom,
  bpm,
  headerWidth,
  scrollContainerRef,
  onSelect,
  onPushHistory,
  onMove,
  onTrim,
  onTrimEdge,
  onLoopDrag,
  onSetFades,
  onCommitDrag,
  onToggleSyncToBpm,
  onSetPitchSemitones,
  onDelete,
  onAltCloneStart,
}: AudioClipBlockProps) {
  const [pitchOpen, setPitchOpen] = useState(false);
  const [popoverPos, setPopoverPos] = useState<{ top: number; left: number } | null>(null);
  const pitchBtnRef = useRef<HTMLButtonElement | null>(null);
  const popoverRef = useRef<HTMLDivElement | null>(null);

  const dragModeRef = useRef<{
    kind: "move" | "trim-left" | "trim-right" | "loop" | "fade-in" | "fade-out";
    startClientX: number;
    origStartBeat: number;
    origTrimStartSecs: number;
    origDurationSecs: number;
    origEffectiveTotalSecs: number;
    origFadeInSecs: number;
    origFadeOutSecs: number;
    didCommitHistory: boolean;
  } | null>(null);

  const isSynced = Boolean(clip.syncToBpm);
  const origBpm =
    clip.originalBpm && clip.originalBpm > 1 ? clip.originalBpm : bpm;
  // When Sync to BPM is enabled, the clip's visual beat length stays locked to its
  // original BPM so bars & waveforms stay aligned to the grid as project BPM changes.
  const effectiveBpm = isSynced ? origBpm : bpm;
  const beatsPerSec = effectiveBpm / 60;
  const unitSecs = Math.max(0.05, clip.durationSecs);
  const effectiveTotalSecs = getAudioClipEffectiveDurationSecs(clip);
  const durationBeats = effectiveTotalSecs * beatsPerSec;
  const unitWidthPx = Math.max(8, unitSecs * beatsPerSec * zoom);
  const widthPx = Math.max(28, durationBeats * zoom - 2);
  const leftPx = clip.startBeat * zoom + 1;
  const phaseOffsetSecs = clip.loopPhaseOffsetSecs ?? 0;
  const phaseRatio = unitSecs > 0 ? phaseOffsetSecs / unitSecs : 0;
  const isLooped =
    effectiveTotalSecs > unitSecs + 0.005 || Math.abs(phaseOffsetSecs) > 0.005;

  const fadeInSecs = clip.fadeInSecs ?? 0;
  const fadeOutSecs = clip.fadeOutSecs ?? 0;
  const fadeInPx = Math.min(widthPx, fadeInSecs * beatsPerSec * zoom);
  const fadeOutPx = Math.min(widthPx, fadeOutSecs * beatsPerSec * zoom);
  const bodyHeightPx = 50;

  const loopNotchPositionsPx = useMemo(() => {
    if (effectiveTotalSecs <= unitSecs + 0.005 && Math.abs(phaseOffsetSecs) <= 0.005) {
      return [];
    }
    const positions: number[] = [];
    const firstBoundarySecs =
      (Math.floor(phaseOffsetSecs / unitSecs) + 1) * unitSecs - phaseOffsetSecs;
    for (
      let relSecs = firstBoundarySecs;
      relSecs < effectiveTotalSecs - 0.005;
      relSecs += unitSecs
    ) {
      if (relSecs > 0.005) {
        positions.push(relSecs * beatsPerSec * zoom);
      }
      if (positions.length >= 256) break;
    }
    return positions;
  }, [effectiveTotalSecs, unitSecs, phaseOffsetSecs, beatsPerSec, zoom]);

  const fadePaths = useMemo(
    () => buildEqualPowerFadeSvgPaths(widthPx, bodyHeightPx, fadeInPx, fadeOutPx),
    [widthPx, fadeInPx, fadeOutPx]
  );

  const pitchSemitones = Math.round(clip.pitchSemitones ?? 0);
  const stretchPercent = isSynced ? Math.round((bpm / origBpm) * 100) : 100;

  useLayoutEffect(() => {
    if (!pitchOpen) {
      setPopoverPos(null);
      return;
    }
    const updatePosition = () => {
      const btn = pitchBtnRef.current;
      if (!btn) return;
      const rect = btn.getBoundingClientRect();
      const popWidth = 244;
      const popHeight = 168;
      const left = Math.max(
        10,
        Math.min(window.innerWidth - popWidth - 10, rect.left - 80)
      );
      const spaceBelow = window.innerHeight - rect.bottom;
      const top =
        spaceBelow >= popHeight + 12
          ? rect.bottom + 6
          : Math.max(10, rect.top - popHeight - 6);
      setPopoverPos({ top, left });
    };
    updatePosition();
    window.addEventListener("resize", updatePosition);
    window.addEventListener("scroll", updatePosition, true);
    return () => {
      window.removeEventListener("resize", updatePosition);
      window.removeEventListener("scroll", updatePosition, true);
    };
  }, [pitchOpen]);

  useEffect(() => {
    if (!pitchOpen) return;
    const onPointerDown = (e: PointerEvent) => {
      const target = e.target as Node;
      if (
        popoverRef.current?.contains(target) ||
        pitchBtnRef.current?.contains(target)
      ) {
        return;
      }
      setPitchOpen(false);
    };
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") setPitchOpen(false);
    };
    window.addEventListener("pointerdown", onPointerDown);
    window.addEventListener("keydown", onKeyDown);
    return () => {
      window.removeEventListener("pointerdown", onPointerDown);
      window.removeEventListener("keydown", onKeyDown);
    };
  }, [pitchOpen]);

  const totalDur = Math.max(0.05, clip.totalDurationSecs);
  const startRatio = clip.trimStartSecs / totalDur;
  const endRatio = Math.min(1, (clip.trimStartSecs + clip.durationSecs) / totalDur);

  const beginDrag = (
    e: React.PointerEvent<HTMLElement>,
    kind: "move" | "trim-left" | "trim-right" | "loop" | "fade-in" | "fade-out"
  ) => {
    if (e.button !== 0) return;

    e.stopPropagation();
    const additive = e.shiftKey || e.ctrlKey || e.metaKey;
    onSelect(trackId, clip.id, additive);

    if (kind === "move" && e.altKey && onAltCloneStart) {
      onAltCloneStart({
        sourceTrackId: trackId,
        clipId: clip.id,
        kind: "audio",
        origStartBeat: clip.startBeat,
        lengthBeats: durationBeats,
        name: clip.name,
        color,
        startClientX: e.clientX,
        startClientY: e.clientY,
      });
      return;
    }

    e.currentTarget.setPointerCapture(e.pointerId);

    dragModeRef.current = {
      kind,
      startClientX: e.clientX,
      origStartBeat: clip.startBeat,
      origTrimStartSecs: clip.trimStartSecs,
      origDurationSecs: clip.durationSecs,
      origEffectiveTotalSecs: effectiveTotalSecs,
      origFadeInSecs: fadeInSecs,
      origFadeOutSecs: fadeOutSecs,
      didCommitHistory: false,
    };
  };

  const handlePointerMove = (e: React.PointerEvent<HTMLElement>) => {
    const drag = dragModeRef.current;
    if (!drag) return;

    const dx = e.clientX - drag.startClientX;
    if (!drag.didCommitHistory && Math.abs(dx) < 3) return;

    if (!drag.didCommitHistory) {
      drag.didCommitHistory = true;
      onPushHistory();
    }

    const deltaBeats = dx / zoom;
    const deltaSecs = deltaBeats / beatsPerSec;

    if (drag.kind === "move") {
      onMove(trackId, clip.id, drag.origStartBeat + deltaBeats, e.altKey);
    } else if (drag.kind === "trim-left") {
      if (onTrimEdge && isAudioClipLoopOrPhaseActive(clip)) {
        const nextStartBeat = Math.max(0, drag.origStartBeat + deltaBeats);
        onTrimEdge(trackId, clip.id, "left", nextStartBeat);
      } else {
        // Shift start & trim together while keeping the right edge anchored
        const minDeltaSecs = -drag.origTrimStartSecs;
        const maxDeltaSecs = drag.origDurationSecs - 0.15;
        const clampedDeltaSecs = Math.max(
          minDeltaSecs,
          Math.min(maxDeltaSecs, deltaSecs)
        );
        const nextStartBeat = Math.max(
          0,
          drag.origStartBeat + clampedDeltaSecs * beatsPerSec
        );
        const actualDeltaSecs =
          (nextStartBeat - drag.origStartBeat) / beatsPerSec;
        onTrim(
          trackId,
          clip.id,
          nextStartBeat,
          drag.origTrimStartSecs + actualDeltaSecs,
          drag.origDurationSecs - actualDeltaSecs
        );
      }
    } else if (drag.kind === "trim-right") {
      if (onTrimEdge && isAudioClipLoopOrPhaseActive(clip)) {
        const nextTotalSecs = Math.max(
          0.15,
          drag.origEffectiveTotalSecs + deltaSecs
        );
        onTrimEdge(trackId, clip.id, "right", nextTotalSecs);
      } else {
        const maxDur = clip.totalDurationSecs - drag.origTrimStartSecs;
        const nextDur = Math.max(
          0.15,
          Math.min(maxDur, drag.origDurationSecs + deltaSecs)
        );
        onTrim(
          trackId,
          clip.id,
          drag.origStartBeat,
          drag.origTrimStartSecs,
          nextDur
        );
      }
    } else if (drag.kind === "loop" && onLoopDrag) {
      const freeDrag = e.altKey || !snapEnabled;
      const rawBeats = Math.max(
        0.25,
        drag.origEffectiveTotalSecs * beatsPerSec + deltaBeats
      );
      const targetBeats = freeDrag
        ? rawBeats
        : Math.max(
            SNAP_SUBDIVISION_BEATS,
            Math.round(rawBeats / SNAP_SUBDIVISION_BEATS) * SNAP_SUBDIVISION_BEATS
          );
      onLoopDrag(trackId, clip.id, targetBeats / beatsPerSec);
    } else if (drag.kind === "fade-in" && onSetFades) {
      const nextIn = Math.max(0, drag.origFadeInSecs + deltaSecs);
      const clamped = clampFadePair(
        nextIn,
        drag.origFadeOutSecs,
        drag.origEffectiveTotalSecs,
        "in"
      );
      onSetFades(trackId, clip.id, clamped.fadeIn, clamped.fadeOut);
    } else if (drag.kind === "fade-out" && onSetFades) {
      const nextOut = Math.max(0, drag.origFadeOutSecs - deltaSecs);
      const clamped = clampFadePair(
        drag.origFadeInSecs,
        nextOut,
        drag.origEffectiveTotalSecs,
        "out"
      );
      onSetFades(trackId, clip.id, clamped.fadeIn, clamped.fadeOut);
    }
  };

  const endDrag = (e: React.PointerEvent<HTMLElement>) => {
    const drag = dragModeRef.current;
    if (drag) {
      try {
        e.currentTarget.releasePointerCapture(e.pointerId);
      } catch {
        // ignore
      }
      dragModeRef.current = null;
      if (drag.didCommitHistory) {
        onCommitDrag();
      }
    }
  };

  return (
    <div
      role="button"
      tabIndex={0}
      aria-label={`Audio clip ${clip.name}`}
      title={`${clip.name} (${effectiveTotalSecs.toFixed(1)}s${isLooped ? " • Looped" : ""}) • Drag to move • Alt+Drag to clone • Upper-right corner to loop • Top corners to fade • Right-click or Delete to remove`}
      onClick={(e) => e.stopPropagation()}
      onPointerDown={(e) => beginDrag(e, "move")}
      onPointerMove={handlePointerMove}
      onPointerUp={endDrag}
      onPointerCancel={endDrag}
      onContextMenu={(e) => {
        e.preventDefault();
        e.stopPropagation();
        onDelete(trackId, clip.id);
      }}
      style={{
        left: `${leftPx}px`,
        width: `${widthPx}px`,
        borderColor: selected ? "#FFFFFF" : color,
        backgroundColor: selected ? `${color}36` : `${color}22`,
        touchAction: "none",
      }}
      className={`group/clip absolute top-[6px] bottom-[6px] rounded-md border overflow-hidden select-none cursor-grab active:cursor-grabbing flex flex-col ${
        muted ? "opacity-35" : "opacity-100"
      } ${selected ? "z-10 shadow-lg" : "z-[5]"}`}
    >
      {/* Top clip header bar */}
      <div
        style={{ backgroundColor: `${color}40` }}
        className="h-[20px] pl-3 pr-5 flex items-center justify-between gap-1 shrink-0"
      >
        <span className="text-[10px] font-semibold text-[#F8FAFC] truncate leading-none pointer-events-none">
          {clip.name}
        </span>
        <div className="flex items-center gap-0.5 shrink-0">
          {widthPx >= 72 && (
            <button
              type="button"
              onPointerDown={(e) => e.stopPropagation()}
              onClick={(e) => {
                e.stopPropagation();
                onToggleSyncToBpm(trackId, clip.id);
              }}
              title={
                isSynced
                  ? `Synced to BPM (${Math.round(origBpm)} → ${bpm} BPM, ${stretchPercent}%) • Click to unlock for one-shot FX`
                  : "Not synced to BPM • Click to lock to project tempo"
              }
              aria-label={isSynced ? "Disable Sync to BPM" : "Enable Sync to BPM"}
              aria-pressed={isSynced}
              className={`coarse-touch-chip h-[15px] px-1 rounded flex items-center gap-0.5 text-[9px] font-bold cursor-pointer transition-colors ${
                isSynced
                  ? "bg-[#38BDF8]/30 text-[#E0F2FE] hover:bg-[#38BDF8]/45"
                  : "text-[#CBD5E1]/65 hover:text-white hover:bg-black/35"
              }`}
            >
              <Link2 className="w-2.5 h-2.5" />
              {isSynced && widthPx >= 130 && (
                <span className="tabular-nums leading-none">
                  {stretchPercent !== 100 ? `${stretchPercent}%` : "BPM"}
                </span>
              )}
            </button>
          )}
          {widthPx >= 96 && (
            <button
              ref={pitchBtnRef}
              type="button"
              onPointerDown={(e) => e.stopPropagation()}
              onClick={(e) => {
                e.stopPropagation();
                onSelect(trackId, clip.id);
                setPitchOpen((prev) => !prev);
              }}
              title={`Clip Pitch & Tempo (${pitchSemitones > 0 ? `+${pitchSemitones}` : pitchSemitones} st) • Click to transpose`}
              aria-label={`Clip pitch shift (${pitchSemitones} semitones)`}
              aria-expanded={pitchOpen}
              className={`coarse-touch-chip h-[15px] px-1 rounded flex items-center gap-0.5 text-[9px] font-bold cursor-pointer transition-colors ${
                pitchSemitones !== 0 || pitchOpen
                  ? "bg-[#A78BFA]/35 text-[#F5F3FF] hover:bg-[#A78BFA]/50"
                  : "text-[#CBD5E1]/65 hover:text-white hover:bg-black/35"
              }`}
            >
              <Music2 className="w-2.5 h-2.5" />
              {pitchSemitones !== 0 && (
                <span className="tabular-nums leading-none">
                  {pitchSemitones > 0 ? `+${pitchSemitones}` : pitchSemitones}
                </span>
              )}
            </button>
          )}
          <button
            type="button"
            onPointerDown={(e) => e.stopPropagation()}
            onClick={(e) => {
              e.stopPropagation();
              onDelete(trackId, clip.id);
            }}
            title={`Delete ${clip.name}`}
            aria-label={`Delete ${clip.name}`}
            className={`touch-action-reveal shrink-0 rounded hover:bg-black/40 p-0.5 text-[#F1F4F9] cursor-pointer transition-opacity ${
              selected
                ? "opacity-100"
                : "opacity-0 group-hover/clip:opacity-100 focus:opacity-100"
            }`}
          >
            <X className="w-2.5 h-2.5" />
          </button>
        </div>
      </div>

      {/* Portaled Clip Time-Stretch & Pitch Shift Popover */}
      {pitchOpen &&
        popoverPos &&
        createPortal(
          <div
            ref={popoverRef}
            onPointerDown={(e) => e.stopPropagation()}
            style={{ top: `${popoverPos.top}px`, left: `${popoverPos.left}px` }}
            className="fixed z-[1000] w-[244px] rounded-xl bg-[#161922] border border-[#323949] shadow-2xl p-3 text-[#F1F4F9] select-none"
          >
            <div className="flex items-center justify-between gap-2 pb-2 mb-2 border-b border-[#262B38]">
              <span className="text-[11px] font-bold truncate">{clip.name}</span>
              <button
                type="button"
                onClick={() => setPitchOpen(false)}
                aria-label="Close clip controls"
                className="p-0.5 rounded hover:bg-[#262B38] text-[#9BA5B8] hover:text-white cursor-pointer"
              >
                <X className="w-3.5 h-3.5" />
              </button>
            </div>

            {/* Sync to BPM toggle row */}
            <div className="flex items-center justify-between gap-2 mb-3">
              <div>
                <div className="text-[11px] font-semibold text-[#E2E8F0]">
                  Sync to Project BPM
                </div>
                <div className="text-[10px] text-[#9BA5B8] tabular-nums">
                  {isSynced
                    ? `Original ${Math.round(origBpm)} BPM • Speed ${stretchPercent}%`
                    : "Plays at original speed (FX mode)"}
                </div>
              </div>
              <button
                type="button"
                onClick={() => onToggleSyncToBpm(trackId, clip.id)}
                className={`h-6 px-2 rounded-md text-[10px] font-bold border transition-colors cursor-pointer ${
                  isSynced
                    ? "bg-[#38BDF8]/20 border-[#38BDF8]/60 text-[#E0F2FE]"
                    : "bg-[#1F2430] border-[#323949] text-[#9BA5B8] hover:text-white"
                }`}
              >
                {isSynced ? "On" : "Off"}
              </button>
            </div>

            {/* Pitch Shift slider */}
            <div className="space-y-1.5">
              <div className="flex items-center justify-between text-[11px]">
                <span className="font-semibold text-[#E2E8F0]">
                  Pitch Shift
                </span>
                <span className="font-mono font-bold text-[#C4B5FD] tabular-nums">
                  {pitchSemitones > 0
                    ? `+${pitchSemitones} st`
                    : `${pitchSemitones} st`}
                </span>
              </div>
              <input
                type="range"
                min={-12}
                max={12}
                step={1}
                value={pitchSemitones}
                onPointerDown={() => onPushHistory()}
                onChange={(e) =>
                  onSetPitchSemitones(
                    trackId,
                    clip.id,
                    Number(e.target.value),
                    false
                  )
                }
                aria-label="Pitch Shift in Semitones"
                className="w-full accent-[#A78BFA] cursor-pointer"
              />
              <div className="flex items-center justify-between gap-1 pt-0.5">
                <button
                  type="button"
                  onClick={() =>
                    onSetPitchSemitones(
                      trackId,
                      clip.id,
                      Math.max(-12, pitchSemitones - 1),
                      true
                    )
                  }
                  className="flex-1 h-6 rounded bg-[#1F2430] hover:bg-[#2A3040] border border-[#323949] text-[10px] font-semibold text-[#CBD5E1] cursor-pointer"
                >
                  −1 st
                </button>
                <button
                  type="button"
                  onClick={() =>
                    onSetPitchSemitones(trackId, clip.id, 0, true)
                  }
                  disabled={pitchSemitones === 0}
                  className="flex-1 h-6 rounded bg-[#1F2430] hover:bg-[#2A3040] disabled:opacity-40 border border-[#323949] text-[10px] font-semibold text-[#CBD5E1] flex items-center justify-center gap-1 cursor-pointer"
                >
                  <RotateCcw className="w-2.5 h-2.5" />
                  <span>Reset</span>
                </button>
                <button
                  type="button"
                  onClick={() =>
                    onSetPitchSemitones(
                      trackId,
                      clip.id,
                      Math.min(12, pitchSemitones + 1),
                      true
                    )
                  }
                  className="flex-1 h-6 rounded bg-[#1F2430] hover:bg-[#2A3040] border border-[#323949] text-[10px] font-semibold text-[#CBD5E1] cursor-pointer"
                >
                  +1 st
                </button>
              </div>
            </div>
          </div>,
          document.body
        )}

      {/* Waveform body + Loop Notches + Equal-Power Fade Curves */}
      <div className="relative flex-1 flex items-center overflow-hidden px-0.5">
        <WaveformCanvas
          peaks={clip.peaks}
          widthPx={widthPx - 4}
          heightPx={bodyHeightPx}
          color={color}
          startRatio={startRatio}
          endRatio={endRatio}
          loopUnitWidthPx={isLooped ? unitWidthPx : undefined}
          loopPhaseRatio={phaseRatio}
          headerWidth={headerWidth}
          scrollContainerRef={scrollContainerRef}
        />

        {/* Loop Iteration Vertical Notch Lines */}
        {loopNotchPositionsPx.map((xPx, idx) => (
          <div
            key={idx}
            style={{ left: `${xPx}px` }}
            className="pointer-events-none absolute inset-y-0 w-0 border-l border-dashed border-white/40 z-[7]"
          >
            <div className="absolute -top-[1px] -left-[3px] w-0 h-0 border-l-[3px] border-r-[3px] border-t-[4px] border-l-transparent border-r-transparent border-t-white/75" />
          </div>
        ))}

        {/* Translucent Equal-Power Fade-In / Fade-Out SVG Overlay */}
        {(fadePaths.fadeInStroke || fadePaths.fadeOutStroke) && (
          <svg
            aria-hidden="true"
            width={widthPx}
            height={bodyHeightPx}
            viewBox={`0 0 ${widthPx} ${bodyHeightPx}`}
            preserveAspectRatio="none"
            className="pointer-events-none absolute inset-0 z-[8]"
          >
            {fadePaths.fadeInFill && (
              <path d={fadePaths.fadeInFill} fill="rgba(12, 15, 22, 0.56)" />
            )}
            {fadePaths.fadeInStroke && (
              <path
                d={fadePaths.fadeInStroke}
                fill="none"
                stroke="rgba(248, 250, 252, 0.88)"
                strokeWidth="1.5"
              />
            )}
            {fadePaths.fadeOutFill && (
              <path d={fadePaths.fadeOutFill} fill="rgba(12, 15, 22, 0.56)" />
            )}
            {fadePaths.fadeOutStroke && (
              <path
                d={fadePaths.fadeOutStroke}
                fill="none"
                stroke="rgba(248, 250, 252, 0.88)"
                strokeWidth="1.5"
              />
            )}
          </svg>
        )}
      </div>

      {/* Top-Left Fade-In Handle (aligned to top-left corner of waveform body / fade curve) */}
      {onSetFades && (
        <div
          onPointerDown={(e) => beginDrag(e, "fade-in")}
          onPointerMove={handlePointerMove}
          onPointerUp={endDrag}
          onPointerCancel={endDrag}
          style={{ left: `${Math.max(0, fadeInPx - 5)}px` }}
          title={`Fade-in (${fadeInSecs.toFixed(2)}s) • Drag right to create smooth fade-in`}
          className={`absolute top-[20px] z-20 w-[11px] h-[11px] rounded-br-sm bg-white/90 border border-[#0F1218] shadow cursor-ew-resize transition-opacity ${
            fadeInSecs > 0.005
              ? "opacity-95"
              : "opacity-0 group-hover/clip:opacity-90"
          }`}
        />
      )}

      {/* Top-Right Fade-Out Handle (aligned to top-right corner of waveform body / fade curve — zero overlap with header X or loop handle) */}
      {onSetFades && (
        <div
          onPointerDown={(e) => beginDrag(e, "fade-out")}
          onPointerMove={handlePointerMove}
          onPointerUp={endDrag}
          onPointerCancel={endDrag}
          style={{ right: `${Math.max(0, fadeOutPx - 5)}px` }}
          title={`Fade-out (${fadeOutSecs.toFixed(2)}s) • Drag left to create smooth fade-out`}
          className={`absolute top-[20px] z-20 w-[11px] h-[11px] rounded-bl-sm bg-white/90 border border-[#0F1218] shadow cursor-ew-resize transition-opacity ${
            fadeOutSecs > 0.005
              ? "opacity-95"
              : "opacity-0 group-hover/clip:opacity-90"
          }`}
        />
      )}

      {/* Upper-Right Loop-Drag Handle */}
      {onLoopDrag && (
        <div
          onPointerDown={(e) => beginDrag(e, "loop")}
          onPointerMove={handlePointerMove}
          onPointerUp={endDrag}
          onPointerCancel={endDrag}
          title="Loop-drag right to repeat audio clip seamlessly (hold Alt for unsnapped)"
          className={`absolute top-0 right-0 z-20 w-[19px] h-[20px] flex items-center justify-center rounded-bl bg-black/45 hover:bg-[#38BDF8]/80 text-white cursor-ew-resize transition-opacity ${
            isLooped || selected
              ? "opacity-95"
              : "opacity-0 group-hover/clip:opacity-95"
          }`}
        >
          <Repeat className="w-2.5 h-2.5 pointer-events-none" />
        </div>
      )}

      {/* Lower-Left Non-Destructive Trim Handle */}
      <div
        onPointerDown={(e) => beginDrag(e, "trim-left")}
        onPointerMove={handlePointerMove}
        onPointerUp={endDrag}
        onPointerCancel={endDrag}
        title="Drag to trim clip start"
        className="coarse-trim-handle absolute left-0 top-[32px] bottom-0 w-2 z-[15] cursor-ew-resize hover:bg-white/30 transition-colors"
      />

      {/* Lower-Right Non-Destructive Trim Handle */}
      <div
        onPointerDown={(e) => beginDrag(e, "trim-right")}
        onPointerMove={handlePointerMove}
        onPointerUp={endDrag}
        onPointerCancel={endDrag}
        title="Drag to trim clip end"
        className="coarse-trim-handle absolute right-0 top-[32px] bottom-0 w-2 z-[15] cursor-ew-resize hover:bg-white/30 transition-colors"
      />
    </div>
  );
});

interface LiveRecordingClipBlockProps {
  live: LiveRecordingClip;
  color: string;
  zoom: number;
  bpm: number;
}

export const LiveRecordingClipBlock = memo(function LiveRecordingClipBlock({
  live,
  color,
  zoom,
  bpm,
}: LiveRecordingClipBlockProps) {
  const boxRef = useRef<HTMLDivElement | null>(null);
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const elapsedRef = useRef<HTMLSpanElement | null>(null);
  const leftPx = live.startBeat * zoom + 1;

  useEffect(() => {
    let rafId = 0;
    let lastVersion = -1;
    let lastWidth = -1;

    const renderFrame = () => {
      const box = boxRef.current;
      const canvas = canvasRef.current;
      if (box && canvas) {
        const durSecs =
          liveRecordingBuffer.clipId === live.clipId
            ? liveRecordingBuffer.durationSecs
            : live.durationSecs;
        const durationBeats = Math.max(0.25, durSecs * (bpm / 60));
        const widthPx = Math.max(36, Math.round(durationBeats * zoom));

        if (
          liveRecordingBuffer.version !== lastVersion ||
          widthPx !== lastWidth
        ) {
          lastVersion = liveRecordingBuffer.version;
          lastWidth = widthPx;
          box.style.width = `${widthPx}px`;
          if (elapsedRef.current) {
            elapsedRef.current.textContent = `${durSecs.toFixed(1)}s`;
          }

          const drawW = Math.min(
            MAX_WAVEFORM_CANVAS_CSS_WIDTH,
            Math.max(8, widthPx - 4)
          );
          const h = 50;
          const dpr = Math.min(window.devicePixelRatio || 1, 2);
          const targetW = Math.round(drawW * dpr);
          const targetH = Math.round(h * dpr);
          if (canvas.width !== targetW || canvas.height !== targetH) {
            canvas.width = targetW;
            canvas.height = targetH;
          }
          canvas.style.width = `${drawW}px`;
          canvas.style.height = `${h}px`;

          const ctx = canvas.getContext("2d");
          if (ctx) {
            ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
            ctx.clearRect(0, 0, drawW, h);
            const midY = h / 2;
            ctx.strokeStyle = "rgba(255, 255, 255, 0.14)";
            ctx.lineWidth = 1;
            ctx.beginPath();
            ctx.moveTo(0, midY);
            ctx.lineTo(drawW, midY);
            ctx.stroke();

            const peaks =
              liveRecordingBuffer.clipId === live.clipId
                ? liveRecordingBuffer.peaks
                : live.peaks;
            if (peaks.length > 0) {
              const barPitch = 3;
              const barCount = Math.max(1, Math.floor(drawW / barPitch));
              const maxAmp = h * 0.43;
              ctx.fillStyle = "#FCA5A5";
              for (let b = 0; b < barCount; b++) {
                const i0 = Math.floor((b / barCount) * peaks.length);
                const i1 = Math.max(
                  i0 + 1,
                  Math.ceil(((b + 1) / barCount) * peaks.length)
                );
                let peak = 0;
                for (let i = i0; i < Math.min(i1, peaks.length); i++) {
                  if (peaks[i] > peak) peak = peaks[i];
                }
                const amp = Math.max(1.5, peak * maxAmp);
                ctx.fillRect(b * barPitch, midY - amp, 2, amp * 2);
              }
            }
          }
        }
      }
      rafId = window.requestAnimationFrame(renderFrame);
    };

    rafId = window.requestAnimationFrame(renderFrame);
    return () => window.cancelAnimationFrame(rafId);
  }, [live.clipId, live.durationSecs, live.peaks, color, zoom, bpm]);

  return (
    <div
      ref={boxRef}
      style={{
        left: `${leftPx}px`,
        width: "44px",
        borderColor: "#FF5A4E",
        backgroundColor: "rgba(239, 68, 68, 0.24)",
      }}
      className="absolute top-[6px] bottom-[6px] z-10 rounded-md border border-dashed overflow-hidden pointer-events-none flex flex-col shadow-[0_0_16px_rgba(239,68,68,0.28)]"
    >
      <div className="h-[18px] px-1.5 bg-[#EF4444]/45 flex items-center justify-between gap-1 shrink-0">
        <span className="text-[10px] font-bold text-[#FFE4E6] truncate leading-none flex items-center gap-1">
          <span className="w-1.5 h-1.5 rounded-full bg-[#FF5A4E] animate-pulse shrink-0" />
          REC {live.name}
        </span>
        <span
          ref={elapsedRef}
          className="text-[9px] font-semibold tabular-nums text-[#FECACA] shrink-0"
        >
          0.0s
        </span>
      </div>
      <div className="flex-1 flex items-center overflow-hidden px-0.5">
        <canvas ref={canvasRef} className="block pointer-events-none" />
      </div>
    </div>
  );
});
