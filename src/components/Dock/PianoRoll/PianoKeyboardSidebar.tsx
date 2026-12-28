import { useCallback, useEffect, useRef } from "react";
import type { PitchRow } from "../../../lib/pianoRoll";

interface PianoKeyboardSidebarProps {
  rows: PitchRow[];
  rowHeight: number;
  width: number;
  scaleHighlightActive: boolean;
  trackColor: string;
  activePreviewPitch: number | null;
  onKeyDownPitch: (pitch: number) => void;
  onKeyUpPitch: () => void;
}

export function PianoKeyboardSidebar({
  rows,
  rowHeight,
  width,
  scaleHighlightActive,
  trackColor,
  activePreviewPitch,
  onKeyDownPitch,
  onKeyUpPitch,
}: PianoKeyboardSidebarProps) {
  const containerRef = useRef<HTMLDivElement | null>(null);
  const draggingRef = useRef(false);
  const lastPitchRef = useRef<number | null>(null);

  const pitchFromClientY = (clientY: number): number | null => {
    const el = containerRef.current;
    if (!el || rows.length === 0) return null;
    const rect = el.getBoundingClientRect();
    const rowIdx = Math.floor((clientY - rect.top) / rowHeight);
    if (rowIdx < 0 || rowIdx >= rows.length) return null;
    return rows[rowIdx].pitch;
  };

  const handlePointerDown = (e: React.PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0) return;
    e.preventDefault();
    e.currentTarget.setPointerCapture(e.pointerId);
    draggingRef.current = true;
    const pitch = pitchFromClientY(e.clientY);
    if (pitch !== null) {
      lastPitchRef.current = pitch;
      onKeyDownPitch(pitch);
    }
  };

  const handlePointerMove = (e: React.PointerEvent<HTMLDivElement>) => {
    if (!draggingRef.current) return;
    const pitch = pitchFromClientY(e.clientY);
    if (pitch !== null && pitch !== lastPitchRef.current) {
      lastPitchRef.current = pitch;
      onKeyDownPitch(pitch);
    }
  };

  const finishDrag = useCallback(() => {
    if (!draggingRef.current) return;
    draggingRef.current = false;
    lastPitchRef.current = null;
    onKeyUpPitch();
  }, [onKeyUpPitch]);

  useEffect(() => {
    window.addEventListener("blur", finishDrag);
    return () => window.removeEventListener("blur", finishDrag);
  }, [finishDrag]);

  return (
    <div
      ref={containerRef}
      style={{ width, height: rows.length * rowHeight }}
      onPointerDown={handlePointerDown}
      onPointerMove={handlePointerMove}
      onPointerUp={finishDrag}
      onPointerCancel={finishDrag}
      onLostPointerCapture={finishDrag}
      className="sticky left-0 z-20 shrink-0 bg-[#171A21] border-r border-[#2E3442] select-none touch-none cursor-pointer"
      aria-label="Piano Roll keyboard"
    >
      {rows.map((row) => {
        const isActive = activePreviewPitch === row.pitch;
        const isC = !row.isDrum && ((row.pitch % 12) + 12) % 12 === 0;

        if (row.isDrum) {
          return (
            <div
              key={row.pitch}
              style={{
                height: rowHeight,
                backgroundColor: isActive ? `${trackColor}33` : undefined,
              }}
              className="px-2 flex items-center justify-between border-b border-[#252A36] text-[10px] font-medium text-[#D1D6E0] hover:bg-[#232834]"
            >
              <span className="truncate">{row.label}</span>
              <span
                className="w-1.5 h-1.5 rounded-full shrink-0"
                style={{
                  backgroundColor: isActive ? trackColor : "rgba(148,163,184,0.28)",
                }}
              />
            </div>
          );
        }

        const keyBg = isActive
          ? trackColor
          : row.isBlack
            ? "#1A1E27"
            : "#E5E9F0";
        const keyText = isActive
          ? "#0B0E14"
          : row.isBlack
            ? "#8E97A8"
            : "#2B313F";

        return (
          <div
            key={row.pitch}
            style={{ height: rowHeight }}
            className={`relative flex items-center justify-between border-b ${
              isC ? "border-b-[#52607A]" : "border-b-[#252A36]/70"
            }`}
          >
            {/* Full white key base */}
            <div
              className="w-full h-full flex items-center justify-end pr-1.5 transition-colors"
              style={{
                backgroundColor: row.isBlack && !isActive ? "#1D212B" : keyBg,
                color: keyText,
              }}
            >
              {/* Raised black key overlay on left 62% for visual piano familiarity */}
              {row.isBlack && (
                <div
                  className="absolute left-0 top-[1px] bottom-[1px] w-[62%] rounded-r-[2px] border-r border-y border-[#0E1117]"
                  style={{
                    backgroundColor: isActive ? trackColor : "#12151C",
                  }}
                />
              )}

              {/* Scale highlight indicator dot */}
              {scaleHighlightActive && row.isInScale && (
                <span
                  className="relative z-10 w-1.5 h-1.5 rounded-full mr-1 shrink-0"
                  style={{
                    backgroundColor: row.isRoot ? "#A78BFA" : "rgba(167, 139, 250, 0.45)",
                  }}
                />
              )}

              {(isC || isActive || rowHeight >= 22) && (
                <span className="relative z-10 text-[9px] font-mono font-semibold leading-none">
                  {row.label}
                </span>
              )}
            </div>
          </div>
        );
      })}
    </div>
  );
}
