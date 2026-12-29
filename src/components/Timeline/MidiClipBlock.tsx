import {
  memo,
  useEffect,
  useMemo,
  useRef,
  type RefObject,
} from "react";
import { Repeat, X } from "lucide-react";
import { clampFadePair } from "../../lib/arrangement";
import { SNAP_SUBDIVISION_BEATS } from "../../store/useDawStore";
import type { MidiClip } from "../../types/daw";

const MAX_MIDI_CANVAS_CSS_WIDTH = 4096;

interface MidiPreviewCanvasProps {
  clip: MidiClip;
  isDrum: boolean;
  widthPx: number;
  heightPx: number;
  color: string;
  zoom: number;
  headerWidth: number;
  scrollContainerRef: RefObject<HTMLDivElement | null>;
}

const MidiPreviewCanvas = memo(function MidiPreviewCanvas({
  clip,
  isDrum,
  widthPx,
  heightPx,
  color,
  zoom,
  headerWidth,
  scrollContainerRef,
}: MidiPreviewCanvasProps) {
  const containerRef = useRef<HTMLDivElement | null>(null);
  const canvasRef = useRef<HTMLCanvasElement | null>(null);

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const totalW = Math.max(8, Math.round(widthPx));
    const h = Math.max(16, Math.round(heightPx));
    const dpr = Math.min(window.devicePixelRatio || 1, 2);
    const scroller = scrollContainerRef.current;
    const shouldVirtualize = totalW > MAX_MIDI_CANVAS_CSS_WIDTH;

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
          if (paddedEnd <= paddedStart) return;
          sliceStartPx = paddedStart;
          drawW = Math.min(MAX_MIDI_CANVAS_CSS_WIDTH, paddedEnd - paddedStart);
        } else {
          drawW = Math.min(MAX_MIDI_CANVAS_CSS_WIDTH, totalW);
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

      if (clip.notes.length === 0) return;

      let minPitch = clip.notes[0].pitch;
      let maxPitch = clip.notes[0].pitch;
      for (const n of clip.notes) {
        if (n.pitch < minPitch) minPitch = n.pitch;
        if (n.pitch > maxPitch) maxPitch = n.pitch;
      }
      const span = Math.max(12, maxPitch - minPitch);
      const drumOrder = [36, 43, 45, 47, 48, 50, 38, 39, 37, 42, 46, 70, 51, 49];

      const loopLen = Math.max(0.25, clip.loopLengthBeats || clip.lengthBeats);
      const offset = Math.max(0, clip.offsetBeats ?? 0);
      const visStartBeat = offset + sliceStartPx / zoom;
      const visEndBeat = Math.min(
        offset + clip.lengthBeats,
        offset + (sliceStartPx + drawW) / zoom
      );

      const firstIter = Math.floor(visStartBeat / loopLen);
      const lastIter = Math.floor((visEndBeat - 1e-6) / loopLen);
      const noteH = isDrum ? 4.5 : Math.max(3, Math.min(6, (h - 6) / Math.min(18, span + 2)));

      ctx.fillStyle = color;
      for (let iter = firstIter; iter <= lastIter; iter++) {
        const iterBase = iter * loopLen;
        ctx.globalAlpha = iter === 0 ? 0.92 : 0.72;
        for (const n of clip.notes) {
          const srcStart = iterBase + n.startBeat;
          const srcEnd = srcStart + Math.max(0.0625, n.durationBeats);
          if (srcEnd <= visStartBeat || srcStart >= visEndBeat) continue;
          const clippedStart = Math.max(srcStart, offset);
          const clippedEnd = Math.min(srcEnd, offset + clip.lengthBeats);
          if (clippedEnd <= clippedStart) continue;

          const x = (clippedStart - offset) * zoom - sliceStartPx;
          const w = Math.max(2.5, (clippedEnd - clippedStart) * zoom - 1);

          let normY = 0.5;
          if (isDrum) {
            const idx = drumOrder.indexOf(n.pitch);
            normY = idx >= 0 ? 1 - idx / (drumOrder.length - 1) : 0.5;
          } else {
            normY = 1 - Math.max(0, Math.min(1, (n.pitch - minPitch) / span));
          }
          const y = 3 + normY * Math.max(2, h - 6 - noteH);
          ctx.fillRect(x, y, w, noteH);
        }
      }
      ctx.globalAlpha = 1;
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
  }, [clip, isDrum, widthPx, heightPx, color, zoom, headerWidth, scrollContainerRef]);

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

/** Builds SVG path data for an equal-power (quarter-sine) fade-in or fade-out curve. */
export function buildEqualPowerFadeSvgPaths(
  widthPx: number,
  heightPx: number,
  fadeInPx: number,
  fadeOutPx: number
): {
  fadeInFill: string | null;
  fadeInStroke: string | null;
  fadeOutFill: string | null;
  fadeOutStroke: string | null;
} {
  const steps = 12;
  let fadeInFill: string | null = null;
  let fadeInStroke: string | null = null;
  if (fadeInPx > 1.5) {
    const fw = Math.min(widthPx, fadeInPx);
    const pts: string[] = [];
    for (let i = 0; i <= steps; i++) {
      const t = i / steps;
      const x = t * fw;
      const y = (1 - Math.sin(t * Math.PI * 0.5)) * heightPx;
      pts.push(`${x.toFixed(1)},${y.toFixed(1)}`);
    }
    fadeInStroke = `M ${pts.join(" L ")}`;
    fadeInFill = `M 0,0 L ${fw.toFixed(1)},0 L ${[...pts].reverse().join(" L ")} Z`;
  }

  let fadeOutFill: string | null = null;
  let fadeOutStroke: string | null = null;
  if (fadeOutPx > 1.5) {
    const fw = Math.min(widthPx, fadeOutPx);
    const startX = widthPx - fw;
    const pts: string[] = [];
    for (let i = 0; i <= steps; i++) {
      const t = i / steps;
      const x = startX + t * fw;
      const y = (1 - Math.sin((1 - t) * Math.PI * 0.5)) * heightPx;
      pts.push(`${x.toFixed(1)},${y.toFixed(1)}`);
    }
    fadeOutStroke = `M ${pts.join(" L ")}`;
    fadeOutFill = `M ${startX.toFixed(1)},0 L ${widthPx.toFixed(1)},0 L ${widthPx.toFixed(1)},${heightPx.toFixed(1)} L ${[...pts].reverse().join(" L ")} Z`;
  }

  return { fadeInFill, fadeInStroke, fadeOutFill, fadeOutStroke };
}

export interface AltCloneDragStartPayload {
  sourceTrackId: string;
  clipId: string;
  kind: "audio" | "midi";
  origStartBeat: number;
  lengthBeats: number;
  name: string;
  color: string;
  startClientX: number;
  startClientY: number;
}

interface MidiClipBlockProps {
  clip: MidiClip;
  trackId: string;
  color: string;
  isDrum: boolean;
  muted: boolean;
  selected: boolean;
  snapEnabled: boolean;
  zoom: number;
  headerWidth: number;
  scrollContainerRef: RefObject<HTMLDivElement | null>;
  onSelect: (trackId: string, clipId: string, additive: boolean) => void;
  onOpenPianoRoll: (trackId: string, beat: number) => void;
  onPushHistory: () => void;
  onMove: (trackId: string, clipId: string, nextStartBeat: number) => void;
  onTrim: (
    trackId: string,
    clipId: string,
    edge: "left" | "right",
    nextValue: number
  ) => void;
  onLoopDrag: (trackId: string, clipId: string, nextLengthBeats: number) => void;
  onSetFades: (
    trackId: string,
    clipId: string,
    fadeInBeats: number,
    fadeOutBeats: number
  ) => void;
  onCommitDrag: () => void;
  onDelete: (trackId: string, clipId: string) => void;
  onAltCloneStart?: (payload: AltCloneDragStartPayload) => void;
}

export const MidiClipBlock = memo(function MidiClipBlock({
  clip,
  trackId,
  color,
  isDrum,
  muted,
  selected,
  snapEnabled,
  zoom,
  headerWidth,
  scrollContainerRef,
  onSelect,
  onOpenPianoRoll,
  onPushHistory,
  onMove,
  onTrim,
  onLoopDrag,
  onSetFades,
  onCommitDrag,
  onDelete,
  onAltCloneStart,
}: MidiClipBlockProps) {
  const dragModeRef = useRef<{
    kind: "move" | "trim-left" | "trim-right" | "loop" | "fade-in" | "fade-out";
    startClientX: number;
    origStartBeat: number;
    origLengthBeats: number;
    origFadeInBeats: number;
    origFadeOutBeats: number;
    didCommitHistory: boolean;
  } | null>(null);

  const widthPx = Math.max(28, clip.lengthBeats * zoom - 2);
  const leftPx = clip.startBeat * zoom + 1;
  const bodyHeightPx = 50;

  const fadeInBeats = clip.fadeInBeats ?? 0;
  const fadeOutBeats = clip.fadeOutBeats ?? 0;
  const fadeInPx = Math.min(widthPx, fadeInBeats * zoom);
  const fadeOutPx = Math.min(widthPx, fadeOutBeats * zoom);

  const loopUnitBeats = Math.max(0.25, clip.loopLengthBeats || clip.lengthBeats);
  const offsetBeats = Math.max(0, clip.offsetBeats ?? 0);
  const isLooped = clip.lengthBeats > loopUnitBeats + 0.01;

  // Vertical notch positions where each loop iteration restarts inside the clip.
  const loopNotchPositionsPx = useMemo(() => {
    if (!isLooped) return [];
    const positions: number[] = [];
    const firstBoundarySource =
      (Math.floor(offsetBeats / loopUnitBeats) + 1) * loopUnitBeats;
    for (
      let srcBeat = firstBoundarySource;
      srcBeat < offsetBeats + clip.lengthBeats - 0.01;
      srcBeat += loopUnitBeats
    ) {
      const relBeats = srcBeat - offsetBeats;
      positions.push(relBeats * zoom);
      if (positions.length >= 256) break;
    }
    return positions;
  }, [isLooped, offsetBeats, loopUnitBeats, clip.lengthBeats, zoom]);

  const fadePaths = useMemo(
    () => buildEqualPowerFadeSvgPaths(widthPx, bodyHeightPx, fadeInPx, fadeOutPx),
    [widthPx, fadeInPx, fadeOutPx]
  );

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
        kind: "midi",
        origStartBeat: clip.startBeat,
        lengthBeats: clip.lengthBeats,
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
      origLengthBeats: clip.lengthBeats,
      origFadeInBeats: fadeInBeats,
      origFadeOutBeats: fadeOutBeats,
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
    const freeDrag = e.altKey || !snapEnabled;
    const snapVal = (v: number) =>
      freeDrag
        ? Math.round(v * 100) / 100
        : Math.round(v / SNAP_SUBDIVISION_BEATS) * SNAP_SUBDIVISION_BEATS;

    if (drag.kind === "move") {
      onMove(trackId, clip.id, Math.max(0, drag.origStartBeat + deltaBeats));
    } else if (drag.kind === "trim-left") {
      const nextStart = Math.max(0, snapVal(drag.origStartBeat + deltaBeats));
      onTrim(trackId, clip.id, "left", nextStart);
    } else if (drag.kind === "trim-right") {
      const nextLen = Math.max(0.25, snapVal(drag.origLengthBeats + deltaBeats));
      onTrim(trackId, clip.id, "right", nextLen);
    } else if (drag.kind === "loop") {
      const nextLen = Math.max(0.25, snapVal(drag.origLengthBeats + deltaBeats));
      onLoopDrag(trackId, clip.id, nextLen);
    } else if (drag.kind === "fade-in") {
      const nextIn = Math.max(0, drag.origFadeInBeats + deltaBeats);
      const clamped = clampFadePair(
        nextIn,
        drag.origFadeOutBeats,
        drag.origLengthBeats,
        "in"
      );
      onSetFades(trackId, clip.id, clamped.fadeIn, clamped.fadeOut);
    } else if (drag.kind === "fade-out") {
      const nextOut = Math.max(0, drag.origFadeOutBeats - deltaBeats);
      const clamped = clampFadePair(
        drag.origFadeInBeats,
        nextOut,
        drag.origLengthBeats,
        "out"
      );
      onSetFades(trackId, clip.id, clamped.fadeIn, clamped.fadeOut);
    }
  };

  const endDrag = (e: React.PointerEvent<HTMLElement>) => {
    const drag = dragModeRef.current;
    if (!drag) return;
    try {
      e.currentTarget.releasePointerCapture(e.pointerId);
    } catch {
      // ignore
    }
    dragModeRef.current = null;
    if (drag.didCommitHistory) {
      onCommitDrag();
    }
  };

  const fadeOutHandleRightPx = Math.max(0, fadeOutPx - 5);

  return (
    <div
      role="button"
      tabIndex={0}
      aria-label={`MIDI clip ${clip.name}`}
      title={`${clip.name} (${clip.lengthBeats.toFixed(1)} beats${isLooped ? " • Looped" : ""}) • Drag to move • Alt+Drag to clone • Upper-right corner to loop • Top corners to fade • Double-click for Piano Roll`}
      onClick={(e) => e.stopPropagation()}
      onDoubleClick={(e) => {
        e.stopPropagation();
        const rect = e.currentTarget.getBoundingClientRect();
        const localBeat = Math.max(0, (e.clientX - rect.left) / zoom);
        onOpenPianoRoll(trackId, clip.startBeat + localBeat);
      }}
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
        backgroundColor: selected ? `${color}34` : `${color}20`,
        touchAction: "none",
      }}
      className={`group/clip absolute top-[6px] bottom-[6px] rounded-md border overflow-hidden select-none cursor-grab active:cursor-grabbing flex flex-col ${
        muted ? "opacity-35" : "opacity-100"
      } ${selected ? "z-10 shadow-lg ring-1 ring-white/40" : "z-[5]"}`}
    >
      {/* Top Clip Header Bar */}
      <div
        style={{ backgroundColor: `${color}42` }}
        className="h-[20px] pl-3 pr-5 flex items-center justify-between gap-1 shrink-0"
      >
        <span className="text-[10px] font-semibold text-[#F8FAFC] truncate leading-none pointer-events-none flex items-center gap-1">
          <span className="truncate">{clip.name}</span>
          {isLooped && (
            <span className="px-1 py-[1px] rounded bg-black/30 text-[8px] font-bold uppercase tracking-wider text-white/90">
              Loop
            </span>
          )}
        </span>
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

      {/* MIDI Mini-Note Canvas + Loop Notches + Equal-Power Fade Curves */}
      <div className="relative flex-1 flex items-center overflow-hidden">
        <MidiPreviewCanvas
          clip={clip}
          isDrum={isDrum}
          widthPx={widthPx}
          heightPx={bodyHeightPx}
          color={color}
          zoom={zoom}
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

      {/* Top-Left Fade-In Handle (aligned to top-left corner of clip body / fade curve) */}
      <div
        onPointerDown={(e) => beginDrag(e, "fade-in")}
        onPointerMove={handlePointerMove}
        onPointerUp={endDrag}
        onPointerCancel={endDrag}
        style={{ left: `${Math.max(0, fadeInPx - 5)}px` }}
        title={`Fade-in (${fadeInBeats.toFixed(2)} beats) • Drag right to create smooth fade-in`}
        className={`absolute top-[20px] z-20 w-[11px] h-[11px] rounded-br-sm bg-white/90 border border-[#0F1218] shadow cursor-ew-resize transition-opacity ${
          fadeInBeats > 0.01
            ? "opacity-95"
            : "opacity-0 group-hover/clip:opacity-90"
        }`}
      />

      {/* Top-Right Fade-Out Handle (aligned to top-right corner of clip body / fade curve — zero overlap with header X or loop handle) */}
      <div
        onPointerDown={(e) => beginDrag(e, "fade-out")}
        onPointerMove={handlePointerMove}
        onPointerUp={endDrag}
        onPointerCancel={endDrag}
        style={{ right: `${fadeOutHandleRightPx}px` }}
        title={`Fade-out (${fadeOutBeats.toFixed(2)} beats) • Drag left to create smooth fade-out`}
        className={`absolute top-[20px] z-20 w-[11px] h-[11px] rounded-bl-sm bg-white/90 border border-[#0F1218] shadow cursor-ew-resize transition-opacity ${
          fadeOutBeats > 0.01
            ? "opacity-95"
            : "opacity-0 group-hover/clip:opacity-90"
        }`}
      />

      {/* Upper-Right Loop-Drag Handle */}
      <div
        onPointerDown={(e) => beginDrag(e, "loop")}
        onPointerMove={handlePointerMove}
        onPointerUp={endDrag}
        onPointerCancel={endDrag}
        title="Loop-drag right to repeat clip seamlessly (hold Alt for unsnapped)"
        className={`absolute top-0 right-0 z-20 w-[19px] h-[20px] flex items-center justify-center rounded-bl bg-black/45 hover:bg-[#38BDF8]/80 text-white cursor-ew-resize transition-opacity ${
          isLooped || selected
            ? "opacity-95"
            : "opacity-0 group-hover/clip:opacity-95"
        }`}
      >
        <Repeat className="w-2.5 h-2.5 pointer-events-none" />
      </div>

      {/* Lower-Left Non-Destructive Trim Handle */}
      <div
        onPointerDown={(e) => beginDrag(e, "trim-left")}
        onPointerMove={handlePointerMove}
        onPointerUp={endDrag}
        onPointerCancel={endDrag}
        title="Drag to trim clip start non-destructively"
        className="coarse-trim-handle absolute left-0 top-[32px] bottom-0 w-2 z-[15] cursor-ew-resize hover:bg-white/30 transition-colors"
      />

      {/* Lower-Right Non-Destructive Trim Handle */}
      <div
        onPointerDown={(e) => beginDrag(e, "trim-right")}
        onPointerMove={handlePointerMove}
        onPointerUp={endDrag}
        onPointerCancel={endDrag}
        title="Drag to trim or extend clip length"
        className="coarse-trim-handle absolute right-0 top-[32px] bottom-0 w-2 z-[15] cursor-ew-resize hover:bg-white/30 transition-colors"
      />
    </div>
  );
});
