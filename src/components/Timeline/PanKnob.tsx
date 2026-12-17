import { memo, useRef } from "react";

interface PanKnobProps {
  value: number; // -100 (L) .. 0 (C) .. +100 (R)
  color: string;
  label: string;
  onChange: (nextPan: number) => void;
}

export function formatPan(pan: number): string {
  if (Math.abs(pan) <= 3) return "C";
  return pan < 0 ? `L${Math.abs(pan)}` : `R${pan}`;
}

/**
 * Compact rotary stereo pan knob supporting vertical pointer drag (mouse & touch)
 * and double-click to reset to Center (`0`).
 */
export const PanKnob = memo(function PanKnob({
  value,
  color,
  label,
  onChange,
}: PanKnobProps) {
  const dragRef = useRef<{ startY: number; startVal: number } | null>(null);
  const angleDeg = (Math.max(-100, Math.min(100, value)) / 100) * 130;
  const isCentered = Math.abs(value) <= 3;

  const handlePointerDown = (e: React.PointerEvent<HTMLButtonElement>) => {
    e.stopPropagation();
    e.currentTarget.setPointerCapture(e.pointerId);
    dragRef.current = { startY: e.clientY, startVal: value };
  };

  const handlePointerMove = (e: React.PointerEvent<HTMLButtonElement>) => {
    const drag = dragRef.current;
    if (!drag) return;
    e.stopPropagation();
    const dy = drag.startY - e.clientY;
    const raw = Math.round(Math.max(-100, Math.min(100, drag.startVal + dy * 1.4)));
    // Gentle center detent so beginners can hit Center easily
    const snapped = Math.abs(raw) <= 5 ? 0 : raw;
    if (snapped !== value) {
      onChange(snapped);
    }
  };

  const handlePointerUp = (e: React.PointerEvent<HTMLButtonElement>) => {
    if (!dragRef.current) return;
    e.stopPropagation();
    try {
      e.currentTarget.releasePointerCapture(e.pointerId);
    } catch {
      // ignore
    }
    dragRef.current = null;
  };

  const handleKeyDown = (e: React.KeyboardEvent<HTMLButtonElement>) => {
    const step = e.shiftKey ? 15 : 5;
    if (e.key === "ArrowLeft" || e.key === "ArrowDown") {
      e.preventDefault();
      e.stopPropagation();
      const next = Math.max(-100, value - step);
      onChange(Math.abs(next) <= 3 ? 0 : next);
    } else if (e.key === "ArrowRight" || e.key === "ArrowUp") {
      e.preventDefault();
      e.stopPropagation();
      const next = Math.min(100, value + step);
      onChange(Math.abs(next) <= 3 ? 0 : next);
    } else if (e.key === "0" || e.key === "Home" || e.key === "Backspace") {
      e.preventDefault();
      e.stopPropagation();
      onChange(0);
    }
  };

  return (
    <button
      type="button"
      aria-label={`${label} pan (${formatPan(value)})`}
      title={`Pan: ${formatPan(value)} • Drag up/down or use Arrow keys • Double-click or press 0 to center`}
      onClick={(e) => e.stopPropagation()}
      onDoubleClick={(e) => {
        e.stopPropagation();
        onChange(0);
      }}
      onKeyDown={handleKeyDown}
      onPointerDown={handlePointerDown}
      onPointerMove={handlePointerMove}
      onPointerUp={handlePointerUp}
      onPointerCancel={handlePointerUp}
      style={{ touchAction: "none" }}
      className="relative h-7 w-7 pointer-coarse:h-9 pointer-coarse:w-9 shrink-0 rounded-full bg-[#121418] border border-[#3D4557] hover:border-[#64748B] flex items-center justify-center cursor-ns-resize select-none focus:outline-none focus:ring-1 focus:ring-[#38BDF8]"
    >
      {/* Rotating pointer line */}
      <span
        aria-hidden="true"
        style={{
          transform: `rotate(${angleDeg}deg)`,
        }}
        className="w-full h-full flex items-start justify-center pt-[3px] pointer-events-none"
      >
        <span
          className="w-[2px] h-2 rounded-full"
          style={{ backgroundColor: isCentered ? "#9BA5B8" : color }}
        />
      </span>
    </button>
  );
});
