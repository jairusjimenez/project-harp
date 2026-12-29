import { memo, useCallback, useMemo, useRef, useState } from "react";
import { X } from "lucide-react";
import {
  AUTOMATION_FILTER_DEFAULT,
  AUTOMATION_VOLUME_DEFAULT,
  formatAutomationValue,
  moveAutomationPointFromBaseline,
  normalizedYToValue,
  valueToNormalizedY,
} from "../../lib/automation";
import { BEATS_PER_BAR, SNAP_SUBDIVISION_BEATS } from "../../store/useDawStore";
import type { AutomationPoint, AutomationTarget } from "../../types/daw";

const PAD_TOP = 10;
const PAD_BOTTOM = 10;
const DRAG_THRESHOLD_PX = 3;

interface AutomationLaneOverlayProps {
  trackId: string;
  target: AutomationTarget;
  points: AutomationPoint[];
  totalBeats: number;
  zoom: number;
  heightPx: number;
  headerWidth: number;
  snapEnabled: boolean;
  onPushHistory: () => void;
  onUpsertPoint: (
    trackId: string,
    target: AutomationTarget,
    beat: number,
    value: number,
    commitHistory?: boolean
  ) => number;
  onReplaceLane: (
    trackId: string,
    target: AutomationTarget,
    points: AutomationPoint[],
    commitHistory?: boolean
  ) => void;
  onRemovePoint: (
    trackId: string,
    target: AutomationTarget,
    index: number
  ) => void;
  onClearLane: (trackId: string, target: AutomationTarget) => void;
  onClose: (trackId: string) => void;
}

interface ActiveDragTooltip {
  x: number;
  y: number;
  beat: number;
  value: number;
}

interface DragGesture {
  baseline: AutomationPoint[];
  origIndex: number;
  startClientX: number;
  startClientY: number;
  pointerId: number;
  didMove: boolean;
  historyCommitted: boolean;
}

function formatBarBeat(beat: number): string {
  const safe = Math.max(0, beat);
  const bar = Math.floor(safe / BEATS_PER_BAR) + 1;
  const beatInBar = (safe % BEATS_PER_BAR) + 1;
  return `${bar}.${beatInBar.toFixed(2).replace(/\.00$/, "")}`;
}

export const AutomationLaneOverlay = memo(function AutomationLaneOverlay({
  trackId,
  target,
  points,
  totalBeats,
  zoom,
  heightPx,
  headerWidth,
  snapEnabled,
  onPushHistory,
  onUpsertPoint,
  onReplaceLane,
  onRemovePoint,
  onClearLane,
  onClose,
}: AutomationLaneOverlayProps) {
  const containerRef = useRef<HTMLDivElement | null>(null);
  const dragRef = useRef<DragGesture | null>(null);
  const [activeIndex, setActiveIndex] = useState<number | null>(null);
  const [tooltip, setTooltip] = useState<ActiveDragTooltip | null>(null);

  const widthPx = Math.max(1, totalBeats * zoom);
  const usableHeight = Math.max(1, heightPx - PAD_TOP - PAD_BOTTOM);
  const isVolume = target === "volume";
  const strokeColor = isVolume ? "#34D399" : "#38BDF8";
  const fillId = `auto-grad-${trackId}-${target}`;

  const valueToY = useCallback(
    (value: number) => {
      const yNorm = valueToNormalizedY(target, value);
      return PAD_TOP + (1 - yNorm) * usableHeight;
    },
    [target, usableHeight]
  );

  const pointerToBeatAndValue = useCallback(
    (clientX: number, clientY: number, altKey: boolean) => {
      const rect = containerRef.current?.getBoundingClientRect();
      if (!rect) {
        return {
          beat: 0,
          value: isVolume
            ? AUTOMATION_VOLUME_DEFAULT
            : AUTOMATION_FILTER_DEFAULT,
          x: 0,
          y: PAD_TOP,
        };
      }
      const relX = Math.max(0, Math.min(rect.width, clientX - rect.left));
      const relY = Math.max(
        PAD_TOP,
        Math.min(heightPx - PAD_BOTTOM, clientY - rect.top)
      );
      let beat = Math.max(0, Math.min(totalBeats, relX / zoom));
      if (snapEnabled && !altKey) {
        beat =
          Math.round(beat / SNAP_SUBDIVISION_BEATS) * SNAP_SUBDIVISION_BEATS;
      }
      const yNorm = 1 - (relY - PAD_TOP) / usableHeight;
      const value = normalizedYToValue(target, yNorm);
      return {
        beat,
        value,
        x: beat * zoom,
        y: valueToY(value),
      };
    },
    [heightPx, isVolume, snapEnabled, target, totalBeats, usableHeight, valueToY, zoom]
  );

  const { linePath, areaPath, unityY } = useMemo(() => {
    const defaultVal = isVolume
      ? AUTOMATION_VOLUME_DEFAULT
      : AUTOMATION_FILTER_DEFAULT;
    const defaultY = valueToY(defaultVal);
    const uY = valueToY(1.0);

    if (points.length === 0) {
      const line = `M 0 ${defaultY.toFixed(1)} L ${widthPx.toFixed(1)} ${defaultY.toFixed(1)}`;
      const area = `${line} L ${widthPx.toFixed(1)} ${heightPx} L 0 ${heightPx} Z`;
      return { linePath: line, areaPath: area, unityY: uY };
    }

    const coords: Array<{ x: number; y: number }> = [];
    const first = points[0];
    const firstY = valueToY(first.value);
    if (first.beat > 0) {
      coords.push({ x: 0, y: firstY });
    }
    for (const pt of points) {
      coords.push({ x: pt.beat * zoom, y: valueToY(pt.value) });
    }
    const last = points[points.length - 1];
    const lastX = last.beat * zoom;
    const lastY = valueToY(last.value);
    if (lastX < widthPx) {
      coords.push({ x: widthPx, y: lastY });
    }

    const line = coords
      .map(
        (c, i) => `${i === 0 ? "M" : "L"} ${c.x.toFixed(1)} ${c.y.toFixed(1)}`
      )
      .join(" ");
    const area = `${line} L ${coords[coords.length - 1].x.toFixed(1)} ${heightPx} L ${coords[0].x.toFixed(1)} ${heightPx} Z`;
    return { linePath: line, areaPath: area, unityY: uY };
  }, [heightPx, isVolume, points, valueToY, widthPx, zoom]);

  const handleSurfacePointerDown = (e: React.PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0) return;
    e.stopPropagation();
    const { beat, value, x, y } = pointerToBeatAndValue(
      e.clientX,
      e.clientY,
      e.altKey
    );
    onPushHistory();
    const idx = onUpsertPoint(trackId, target, beat, value, false);
    // Construct post-upsert baseline so subsequent drag preserves all existing points
    const nextBaseline = [...points];
    const existingIdx = nextBaseline.findIndex(
      (p) => Math.abs(p.beat - beat) <= 1e-4
    );
    if (existingIdx >= 0) {
      nextBaseline[existingIdx] = { beat, value };
    } else {
      nextBaseline.push({ beat, value });
      nextBaseline.sort((a, b) => a.beat - b.beat);
    }
    dragRef.current = {
      baseline: nextBaseline,
      origIndex: idx,
      startClientX: e.clientX,
      startClientY: e.clientY,
      pointerId: e.pointerId,
      didMove: true,
      historyCommitted: true,
    };
    setActiveIndex(idx);
    setTooltip({ x, y, beat, value });
    e.currentTarget.setPointerCapture(e.pointerId);
  };

  const handlePointPointerDown = (
    e: React.PointerEvent<SVGCircleElement>,
    idx: number
  ) => {
    if (e.button !== 0) return;
    e.stopPropagation();
    // Double-click deletes the point cleanly with a single Undo entry (no pointer-capture swallow)
    if (e.detail >= 2) {
      dragRef.current = null;
      setActiveIndex(null);
      setTooltip(null);
      onRemovePoint(trackId, target, idx);
      return;
    }

    // Defer history checkpoint & pointer capture until actual drag movement >= 3px
    dragRef.current = {
      baseline: points.map((p) => ({ ...p })),
      origIndex: idx,
      startClientX: e.clientX,
      startClientY: e.clientY,
      pointerId: e.pointerId,
      didMove: false,
      historyCommitted: false,
    };
    setActiveIndex(idx);
    const pt = points[idx];
    if (pt) {
      setTooltip({
        x: pt.beat * zoom,
        y: valueToY(pt.value),
        beat: pt.beat,
        value: pt.value,
      });
    }
  };

  const handlePointerMove = (e: React.PointerEvent<HTMLDivElement>) => {
    const drag = dragRef.current;
    if (!drag) return;
    e.stopPropagation();

    if (!drag.didMove) {
      const dist = Math.hypot(
        e.clientX - drag.startClientX,
        e.clientY - drag.startClientY
      );
      if (dist < DRAG_THRESHOLD_PX) return;
      drag.didMove = true;
      if (!drag.historyCommitted) {
        onPushHistory();
        drag.historyCommitted = true;
      }
      try {
        containerRef.current?.setPointerCapture(drag.pointerId);
      } catch {
        // ignore if pointer already released
      }
    }

    const { beat, value, x, y } = pointerToBeatAndValue(
      e.clientX,
      e.clientY,
      e.altKey
    );
    const moved = moveAutomationPointFromBaseline(
      drag.baseline,
      drag.origIndex,
      beat,
      value,
      target
    );
    onReplaceLane(trackId, target, moved.points, false);
    setActiveIndex(moved.index);
    setTooltip({ x, y, beat, value });
  };

  const finishDrag = (e: React.PointerEvent<HTMLDivElement>) => {
    const drag = dragRef.current;
    if (!drag) return;
    e.stopPropagation();
    dragRef.current = null;
    setActiveIndex(null);
    setTooltip(null);
    if (e.currentTarget.hasPointerCapture(e.pointerId)) {
      e.currentTarget.releasePointerCapture(e.pointerId);
    }
  };

  return (
    <div
      ref={containerRef}
      onClick={(e) => e.stopPropagation()}
      onDoubleClick={(e) => e.stopPropagation()}
      onContextMenu={(e) => e.preventDefault()}
      onPointerDown={handleSurfacePointerDown}
      onPointerMove={handlePointerMove}
      onPointerUp={finishDrag}
      onPointerCancel={finishDrag}
      className="absolute inset-0 z-20 bg-[#0D1017]/50 backdrop-blur-[0.5px] cursor-crosshair select-none"
      aria-label={`${isVolume ? "Volume" : "Filter Cutoff"} automation lane`}
    >
      <svg
        width={widthPx}
        height={heightPx}
        className="block overflow-visible"
      >
        <defs>
          <linearGradient id={fillId} x1="0" y1="0" x2="0" y2="1">
            <stop offset="0%" stopColor={strokeColor} stopOpacity="0.28" />
            <stop offset="100%" stopColor={strokeColor} stopOpacity="0.03" />
          </linearGradient>
        </defs>

        {/* Unity / Open reference guide */}
        <line
          x1={0}
          y1={unityY}
          x2={widthPx}
          y2={unityY}
          stroke={strokeColor}
          strokeOpacity={0.32}
          strokeDasharray="4 4"
          strokeWidth={1}
        />

        {/* Soft translucent fill */}
        <path d={areaPath} fill={`url(#${fillId})`} />

        {/* High-contrast automation curve */}
        <path
          d={linePath}
          fill="none"
          stroke={strokeColor}
          strokeWidth={2.25}
          strokeLinejoin="round"
          strokeLinecap="round"
        />

        {/* Interactive control points */}
        {points.map((pt, idx) => {
          const cx = pt.beat * zoom;
          const cy = valueToY(pt.value);
          const isActive = activeIndex === idx;
          return (
            <g key={idx}>
              {/* Generous invisible hit area for effortless clicking/touching */}
              <circle
                cx={cx}
                cy={cy}
                r={10}
                fill="transparent"
                className="cursor-grab active:cursor-grabbing"
                onPointerDown={(e) => handlePointPointerDown(e, idx)}
                onContextMenu={(e) => {
                  e.preventDefault();
                  e.stopPropagation();
                  onRemovePoint(trackId, target, idx);
                }}
              />
              <circle
                cx={cx}
                cy={cy}
                r={isActive ? 5.5 : 4.25}
                fill={isActive ? "#FFFFFF" : "#121418"}
                stroke={strokeColor}
                strokeWidth={2.25}
                className="pointer-events-none"
              />
            </g>
          );
        })}
      </svg>

      {/* Live drag value readout tooltip */}
      {tooltip && (
        <div
          style={{
            left: `${Math.max(8, Math.min(widthPx - 128, tooltip.x + 12))}px`,
            top: `${Math.max(4, Math.min(heightPx - 28, tooltip.y - 26))}px`,
          }}
          className="pointer-events-none absolute z-30 px-2 py-0.5 rounded-md bg-[#121418]/95 border border-[#3D4557] shadow-lg text-[10px] font-semibold tabular-nums text-[#F1F4F9] whitespace-nowrap flex items-center gap-1.5"
        >
          <span style={{ color: strokeColor }}>
            {formatAutomationValue(target, tooltip.value)}
          </span>
          <span className="text-[#8F99AB]">
            Bar {formatBarBeat(tooltip.beat)}
          </span>
        </div>
      )}

      {/* Compact sticky HUD badge offset past TrackHeader so it never overlaps headers on scroll */}
      <div className="pointer-events-none absolute inset-x-0 top-1.5 z-30">
        <div
          style={{ left: `${headerWidth + 8}px` }}
          onPointerDown={(e) => e.stopPropagation()}
          onClick={(e) => e.stopPropagation()}
          className="pointer-events-auto sticky inline-flex items-center gap-1.5 px-2 py-0.5 rounded-md bg-[#121418]/90 border border-[#3D4557]/80 text-[10px] font-semibold shadow"
        >
          <span
            className="w-1.5 h-1.5 rounded-full"
            style={{ backgroundColor: strokeColor }}
          />
          <span className="text-[#E2E8F0]">
            {isVolume ? "Volume (0–125%)" : "Filter Cutoff (120 Hz–20 kHz)"}
          </span>
          <span className="text-[#7E899E] hidden sm:inline">
            • Click to add · Drag · Right-click or double-click to delete
          </span>
          {points.length > 0 && (
            <button
              type="button"
              onClick={() => onClearLane(trackId, target)}
              className="ml-1 px-1.5 py-0.5 rounded bg-[#232732] hover:bg-[#3A2529] text-[#FDA4AF] transition-colors cursor-pointer"
            >
              Clear
            </button>
          )}
          <button
            type="button"
            onClick={() => onClose(trackId)}
            title="Hide automation overlay"
            className="ml-0.5 p-0.5 rounded text-[#8F99AB] hover:text-white hover:bg-[#232732] transition-colors cursor-pointer"
          >
            <X className="w-3 h-3" />
          </button>
        </div>
      </div>
    </div>
  );
});
