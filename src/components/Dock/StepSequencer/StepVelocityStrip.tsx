import { useCallback, useEffect, useRef } from "react";
import { X } from "lucide-react";
import type { StepSequencerRow } from "../../../lib/stepSequencer";
import type { TrackNote } from "../../../types/daw";

export interface StepVelocityStripProps {
  row: StepSequencerRow;
  barIndex: 0 | 1;
  stepNotes: Map<string, TrackNote>;
  onVelocityDragStart: (stepInBar: number, velocity: number) => void;
  onVelocityDragMove: (stepInBar: number, velocity: number) => void;
  onVelocityDragEnd: () => void;
  onClose: () => void;
}

const BEAT_GROUPS = [
  [0, 1, 2, 3],
  [4, 5, 6, 7],
  [8, 9, 10, 11],
  [12, 13, 14, 15],
] as const;

function computeVelocityFromElement(el: HTMLElement, clientY: number): number {
  const rect = el.getBoundingClientRect();
  if (rect.height <= 0) return 100;
  const ratio = 1 - (clientY - rect.top) / rect.height;
  return Math.max(1, Math.min(127, Math.round(ratio * 126 + 1)));
}

export function StepVelocityStrip({
  row,
  barIndex,
  stepNotes,
  onVelocityDragStart,
  onVelocityDragMove,
  onVelocityDragEnd,
  onClose,
}: StepVelocityStripProps) {
  const draggingRef = useRef(false);
  const pointerIdRef = useRef<number | null>(null);
  const stripRef = useRef<HTMLDivElement | null>(null);

  const finishDrag = useCallback(() => {
    if (!draggingRef.current) return;
    draggingRef.current = false;
    pointerIdRef.current = null;
    onVelocityDragEnd();
  }, [onVelocityDragEnd]);

  useEffect(() => {
    const onWindowBlur = () => finishDrag();
    window.addEventListener("blur", onWindowBlur);
    return () => window.removeEventListener("blur", onWindowBlur);
  }, [finishDrag]);

  const resolveStepEl = (
    clientX: number,
    clientY: number
  ): { stepInBar: number; el: HTMLElement } | null => {
    const target = document.elementFromPoint(clientX, clientY);
    const stepEl =
      target instanceof HTMLElement
        ? (target.closest("[data-vel-step]") as HTMLElement | null)
        : null;
    if (!stepEl || !stripRef.current?.contains(stepEl)) return null;
    const raw = stepEl.dataset.velStep;
    if (raw === undefined) return null;
    const stepInBar = Number.parseInt(raw, 10);
    if (!Number.isInteger(stepInBar) || stepInBar < 0 || stepInBar > 15) {
      return null;
    }
    return { stepInBar, el: stepEl };
  };

  const handlePointerDown = (e: React.PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0) return;
    const hit = resolveStepEl(e.clientX, e.clientY);
    if (!hit) return;
    if (!stepNotes.has(`${row.pitch}:${hit.stepInBar}`)) return;

    e.preventDefault();
    try {
      e.currentTarget.setPointerCapture(e.pointerId);
    } catch {
      // Ignore synthetic pointer events
    }
    draggingRef.current = true;
    pointerIdRef.current = e.pointerId;
    const velocity = computeVelocityFromElement(hit.el, e.clientY);
    onVelocityDragStart(hit.stepInBar, velocity);
  };

  const handlePointerMove = (e: React.PointerEvent<HTMLDivElement>) => {
    if (!draggingRef.current) return;
    if (pointerIdRef.current !== null && e.pointerId !== pointerIdRef.current) {
      return;
    }
    const hit = resolveStepEl(e.clientX, e.clientY);
    if (!hit) return;
    if (!stepNotes.has(`${row.pitch}:${hit.stepInBar}`)) return;
    const velocity = computeVelocityFromElement(hit.el, e.clientY);
    onVelocityDragMove(hit.stepInBar, velocity);
  };

  return (
    <div
      className="sticky bottom-0 z-20 h-[68px] shrink-0 bg-[#14171F] border-t border-[#343B4B] flex items-center min-w-max"
      aria-label={`${row.label} velocity strip`}
    >
      {/* Sticky Left Label Cell (aligned with row headers) */}
      <div className="sticky left-0 z-10 w-[152px] sm:w-[196px] shrink-0 h-full px-2.5 bg-[#14171F] border-r border-[#2E3442] flex items-center justify-between gap-1.5">
        <div className="min-w-0 flex flex-col">
          <div className="flex items-center gap-1.5 min-w-0">
            <span
              className="w-2 h-2 rounded-full shrink-0"
              style={{ backgroundColor: row.accent }}
              aria-hidden="true"
            />
            <span className="text-[11px] font-semibold text-[#F1F4F9] truncate">
              {row.label} Velocity
            </span>
          </div>
          <span className="text-[10px] text-[#7D879A] truncate">
            Bar {barIndex + 1} • Drag bars
          </span>
        </div>
        <button
          type="button"
          onClick={onClose}
          title="Hide velocity strip"
          aria-label="Hide velocity strip"
          className="w-6 h-6 rounded hover:bg-[#232732] text-[#8F99AB] hover:text-[#F1F4F9] flex items-center justify-center shrink-0 cursor-pointer"
        >
          <X className="w-3.5 h-3.5" />
        </button>
      </div>

      {/* 16 Velocity Columns in 4 Beat Groups (1:1 aligned with step buttons) */}
      <div
        ref={stripRef}
        onPointerDown={handlePointerDown}
        onPointerMove={handlePointerMove}
        onPointerUp={finishDrag}
        onPointerCancel={finishDrag}
        onLostPointerCapture={finishDrag}
        className="flex-1 px-2.5 py-2 flex items-center gap-2 touch-none select-none"
      >
        {BEAT_GROUPS.map((group, groupIdx) => (
          <div
            key={groupIdx}
            className="flex items-center gap-1 sm:flex-1 shrink-0"
          >
            {group.map((stepInBar) => {
              const note = stepNotes.get(`${row.pitch}:${stepInBar}`);
              const pct = note
                ? Math.max(8, Math.round((note.velocity / 127) * 100))
                : 0;
              return (
                <div
                  key={stepInBar}
                  data-vel-step={stepInBar}
                  title={
                    note
                      ? `Step ${stepInBar + 1}: Velocity ${note.velocity}/127 (drag vertically)`
                      : `Step ${stepInBar + 1}: Empty`
                  }
                  className={`min-w-[38px] sm:min-w-[26px] sm:flex-1 h-11 rounded bg-[#101319] border flex items-end p-0.5 transition-colors ${
                    note
                      ? "border-[#2E3442] hover:border-[#38BDF8]/70 cursor-ns-resize"
                      : "border-[#1E222D] opacity-40"
                  }`}
                >
                  {note ? (
                    <div
                      className="w-full rounded-sm transition-[height] duration-75"
                      style={{
                        height: `${pct}%`,
                        backgroundColor: row.accent,
                        opacity: note.velocity <= 70 ? 0.65 : 0.95,
                      }}
                    />
                  ) : (
                    <div className="w-full h-1 rounded-sm bg-[#262B38]" />
                  )}
                </div>
              );
            })}
          </div>
        ))}
      </div>
    </div>
  );
}
