import { useEffect, useRef, useState, type RefObject } from "react";
import {
  ChevronDown,
  Copy,
  Repeat,
  SlidersHorizontal,
  Sparkles,
  Trash2,
} from "lucide-react";
import {
  MAX_SWING_PERCENT,
  STARTER_DRUM_PATTERNS,
  type PatternBars,
  type StarterDrumPatternId,
} from "../../../lib/stepSequencer";

export interface StepSequencerToolbarProps {
  patternBars: PatternBars;
  activeBar: 0 | 1;
  bar1DotRef: RefObject<HTMLSpanElement | null>;
  bar2DotRef: RefObject<HTMLSpanElement | null>;
  isLoopingPattern: boolean;
  swingPercent: number;
  velocityOpen: boolean;
  activeRowLabel: string;
  hasPatternNotes: boolean;
  onChangePatternBars: (bars: PatternBars) => void;
  onSelectBar: (bar: 0 | 1) => void;
  onDuplicateBar1To2: () => void;
  onToggleLoopPattern: () => void;
  onSwingChangeStart: () => void;
  onSwingChange: (percent: number) => void;
  onSwingChangeEnd: (percent: number) => void;
  onToggleVelocityOpen: () => void;
  onApplyStarterPattern: (id: StarterDrumPatternId) => void;
  onClearPattern: () => void;
}

export function StepSequencerToolbar({
  patternBars,
  activeBar,
  bar1DotRef,
  bar2DotRef,
  isLoopingPattern,
  swingPercent,
  velocityOpen,
  activeRowLabel,
  hasPatternNotes,
  onChangePatternBars,
  onSelectBar,
  onDuplicateBar1To2,
  onToggleLoopPattern,
  onSwingChangeStart,
  onSwingChange,
  onSwingChangeEnd,
  onToggleVelocityOpen,
  onApplyStarterPattern,
  onClearPattern,
}: StepSequencerToolbarProps) {
  const [patternsOpen, setPatternsOpen] = useState(false);
  const [menuPos, setMenuPos] = useState<{ top: number; left: number } | null>(
    null
  );
  const patternBtnRef = useRef<HTMLButtonElement | null>(null);
  const patternMenuRef = useRef<HTMLDivElement | null>(null);
  const swingDraggingRef = useRef(false);
  const latestSwingRef = useRef(swingPercent);
  latestSwingRef.current = swingPercent;
  const onSwingChangeEndRef = useRef(onSwingChangeEnd);
  onSwingChangeEndRef.current = onSwingChangeEnd;

  useEffect(() => {
    const finishOnBlur = () => {
      if (swingDraggingRef.current) {
        swingDraggingRef.current = false;
        onSwingChangeEndRef.current(latestSwingRef.current);
      }
    };
    window.addEventListener("blur", finishOnBlur);
    return () => {
      window.removeEventListener("blur", finishOnBlur);
      if (swingDraggingRef.current) {
        swingDraggingRef.current = false;
        onSwingChangeEndRef.current(latestSwingRef.current);
      }
    };
  }, []);

  useEffect(() => {
    if (!patternsOpen) return;
    const firstItem = patternMenuRef.current?.querySelector<HTMLElement>(
      '[role="menuitem"]'
    );
    firstItem?.focus();

    const onPointerDown = (e: PointerEvent) => {
      const target = e.target as Node | null;
      if (
        patternMenuRef.current?.contains(target) ||
        patternBtnRef.current?.contains(target)
      ) {
        return;
      }
      setPatternsOpen(false);
    };
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        setPatternsOpen(false);
        patternBtnRef.current?.focus();
      }
    };
    const onScrollOrResize = () => setPatternsOpen(false);

    window.addEventListener("pointerdown", onPointerDown);
    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("resize", onScrollOrResize);
    return () => {
      window.removeEventListener("pointerdown", onPointerDown);
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("resize", onScrollOrResize);
    };
  }, [patternsOpen]);

  const handleTogglePatternsMenu = () => {
    if (patternsOpen) {
      setPatternsOpen(false);
      return;
    }
    const rect = patternBtnRef.current?.getBoundingClientRect();
    if (rect) {
      const menuWidth = 248;
      const left = Math.max(
        8,
        Math.min(window.innerWidth - menuWidth - 8, rect.right - menuWidth)
      );
      const top = Math.min(window.innerHeight - 230, rect.bottom + 6);
      setMenuPos({ top: Math.max(8, top), left });
    }
    setPatternsOpen(true);
  };

  const beginSwing = () => {
    if (!swingDraggingRef.current) {
      swingDraggingRef.current = true;
      onSwingChangeStart();
    }
  };

  const endSwing = (value: number) => {
    if (swingDraggingRef.current) {
      swingDraggingRef.current = false;
      onSwingChangeEnd(value);
    }
  };

  return (
    <div className="h-10 shrink-0 px-2.5 sm:px-3 bg-[#151820] border-b border-[#2E3442] flex items-center justify-between gap-2 overflow-x-auto">
      {/* Left: Pattern Length + Bar Page Switcher + Duplicate + Loop */}
      <div className="flex items-center gap-1.5 shrink-0">
        <div
          role="group"
          aria-label="Pattern length"
          className="h-7 flex items-center bg-[#121418] border border-[#2E3442] rounded-md p-0.5 gap-0.5"
        >
          <button
            type="button"
            onClick={() => onChangePatternBars(1)}
            aria-pressed={patternBars === 1}
            className={`h-6 px-2 rounded text-[11px] font-medium transition-colors cursor-pointer ${
              patternBars === 1
                ? "bg-[#262C3A] text-[#F1F4F9]"
                : "text-[#8F99AB] hover:text-[#F1F4F9]"
            }`}
          >
            1 Bar
          </button>
          <button
            type="button"
            onClick={() => onChangePatternBars(2)}
            aria-pressed={patternBars === 2}
            className={`h-6 px-2 rounded text-[11px] font-medium transition-colors cursor-pointer ${
              patternBars === 2
                ? "bg-[#262C3A] text-[#F1F4F9]"
                : "text-[#8F99AB] hover:text-[#F1F4F9]"
            }`}
          >
            2 Bars
          </button>
        </div>

        {patternBars === 2 && (
          <div
            role="group"
            aria-label="Active bar page"
            className="h-7 flex items-center bg-[#121418] border border-[#2E3442] rounded-md p-0.5 gap-0.5"
          >
            <button
              type="button"
              onClick={() => onSelectBar(0)}
              aria-pressed={activeBar === 0}
              className={`h-6 px-2 rounded text-[11px] font-medium flex items-center gap-1.5 transition-colors cursor-pointer ${
                activeBar === 0
                  ? "bg-[#F59E0B]/20 text-[#FDE68A] border border-[#F59E0B]/40"
                  : "text-[#8F99AB] hover:text-[#F1F4F9]"
              }`}
            >
              <span
                ref={bar1DotRef}
                data-active="false"
                className="w-1.5 h-1.5 rounded-full bg-[#F59E0B] opacity-0 data-[active=true]:opacity-100 transition-opacity"
                aria-hidden="true"
              />
              <span>Bar 1</span>
            </button>
            <button
              type="button"
              onClick={() => onSelectBar(1)}
              aria-pressed={activeBar === 1}
              className={`h-6 px-2 rounded text-[11px] font-medium flex items-center gap-1.5 transition-colors cursor-pointer ${
                activeBar === 1
                  ? "bg-[#F59E0B]/20 text-[#FDE68A] border border-[#F59E0B]/40"
                  : "text-[#8F99AB] hover:text-[#F1F4F9]"
              }`}
            >
              <span
                ref={bar2DotRef}
                data-active="false"
                className="w-1.5 h-1.5 rounded-full bg-[#F59E0B] opacity-0 data-[active=true]:opacity-100 transition-opacity"
                aria-hidden="true"
              />
              <span>Bar 2</span>
            </button>
          </div>
        )}

        <button
          type="button"
          onClick={onDuplicateBar1To2}
          title="Duplicate Bar 1 → Bar 2"
          className="h-7 px-2 rounded-md bg-[#121418] border border-[#2E3442] hover:border-[#38BDF8]/60 text-[11px] font-medium text-[#CBD5E1] hover:text-[#F1F4F9] flex items-center gap-1 transition-colors cursor-pointer"
        >
          <Copy className="w-3 h-3 text-[#38BDF8]" />
          <span>Dup 1→2</span>
        </button>

        <button
          type="button"
          onClick={onToggleLoopPattern}
          aria-pressed={isLoopingPattern}
          title={`Loop ${patternBars} ${patternBars === 1 ? "Bar" : "Bars"} on the timeline`}
          className={`h-7 px-2 rounded-md border text-[11px] font-medium flex items-center gap-1 transition-colors cursor-pointer ${
            isLoopingPattern
              ? "bg-[#F59E0B]/20 border-[#F59E0B]/50 text-[#FDE68A]"
              : "bg-[#121418] border-[#2E3442] text-[#9BA5B8] hover:text-[#F1F4F9] hover:border-[#3D4557]"
          }`}
        >
          <Repeat className="w-3 h-3" />
          <span>Loop {patternBars}B</span>
        </button>
      </div>

      {/* Right: Swing + Velocity + Starter Patterns + Clear */}
      <div className="flex items-center gap-2 shrink-0">
        <label
          className="h-7 px-2 rounded-md bg-[#121418] border border-[#2E3442] flex items-center gap-2 text-[11px] text-[#9BA5B8]"
          title="Delay even-numbered 1/16th steps for a laid-back hip-hop or lo-fi groove"
        >
          <span className="font-medium text-[#CBD5E1]">Swing</span>
          <input
            type="range"
            aria-label="Step sequencer swing percentage"
            min={0}
            max={MAX_SWING_PERCENT}
            step={1}
            value={swingPercent}
            onPointerDown={beginSwing}
            onKeyDown={(e) => {
              if (
                e.key === "ArrowLeft" ||
                e.key === "ArrowRight" ||
                e.key === "ArrowUp" ||
                e.key === "ArrowDown" ||
                e.key === "Home" ||
                e.key === "End"
              ) {
                beginSwing();
              }
            }}
            onChange={(e) => {
              const val = Number(e.target.value);
              latestSwingRef.current = val;
              if (!swingDraggingRef.current) {
                beginSwing();
              }
              onSwingChange(val);
            }}
            onPointerUp={(e) => endSwing(Number(e.currentTarget.value))}
            onPointerCancel={(e) => endSwing(Number(e.currentTarget.value))}
            onBlur={(e) => endSwing(Number(e.currentTarget.value))}
            onKeyUp={(e) => endSwing(Number(e.currentTarget.value))}
            className="w-16 sm:w-20 accent-[#F59E0B] cursor-pointer"
          />
          <span className="w-8 text-right font-mono tabular-nums text-[#FDE68A]">
            {swingPercent}%
          </span>
        </label>

        <button
          type="button"
          onClick={onToggleVelocityOpen}
          aria-pressed={velocityOpen}
          title={`Toggle per-step velocity strip for ${activeRowLabel}`}
          className={`h-7 px-2 rounded-md border text-[11px] font-medium flex items-center gap-1.5 transition-colors cursor-pointer ${
            velocityOpen
              ? "bg-[#38BDF8]/20 border-[#38BDF8]/50 text-[#BAE6FD]"
              : "bg-[#121418] border-[#2E3442] text-[#9BA5B8] hover:text-[#F1F4F9] hover:border-[#3D4557]"
          }`}
        >
          <SlidersHorizontal className="w-3 h-3" />
          <span>Velocity</span>
        </button>

        <button
          ref={patternBtnRef}
          type="button"
          onClick={handleTogglePatternsMenu}
          aria-haspopup="menu"
          aria-expanded={patternsOpen}
          title="Load an instant starter drum groove"
          className={`h-7 px-2.5 rounded-md border text-[11px] font-medium flex items-center gap-1 transition-colors cursor-pointer ${
            patternsOpen
              ? "bg-[#F59E0B]/20 border-[#F59E0B]/50 text-[#FDE68A]"
              : "bg-[#121418] border-[#2E3442] text-[#CBD5E1] hover:text-[#F1F4F9] hover:border-[#F59E0B]/50"
          }`}
        >
          <Sparkles className="w-3 h-3 text-[#F59E0B]" />
          <span>Patterns</span>
          <ChevronDown className="w-3 h-3 opacity-70" />
        </button>

        <button
          type="button"
          onClick={onClearPattern}
          disabled={!hasPatternNotes}
          title={`Clear all drum hits in ${patternBars === 1 ? "Bar 1" : "Bars 1–2"}`}
          className="h-7 px-2 rounded-md bg-[#121418] border border-[#2E3442] text-[11px] font-medium text-[#9BA5B8] hover:text-[#FCA5A5] hover:border-[#EF4444]/50 disabled:opacity-40 disabled:pointer-events-none flex items-center gap-1 transition-colors cursor-pointer"
        >
          <Trash2 className="w-3 h-3" />
          <span className="hidden md:inline">Clear</span>
        </button>
      </div>

      {patternsOpen && menuPos && (
        <div
          ref={patternMenuRef}
          role="menu"
          aria-label="Starter drum patterns"
          style={{ top: `${menuPos.top}px`, left: `${menuPos.left}px` }}
          className="fixed z-50 w-[248px] rounded-lg bg-[#1A1D24] border border-[#343B4B] shadow-2xl p-1.5 flex flex-col gap-0.5"
        >
          <div className="px-2 py-1 text-[10px] font-semibold uppercase tracking-wider text-[#8F99AB]">
            Starter Patterns ({patternBars} {patternBars === 1 ? "Bar" : "Bars"})
          </div>
          {STARTER_DRUM_PATTERNS.map((pattern) => (
            <button
              key={pattern.id}
              type="button"
              role="menuitem"
              onClick={() => {
                setPatternsOpen(false);
                onApplyStarterPattern(pattern.id);
              }}
              className="w-full text-left px-2.5 py-2 rounded-md hover:bg-[#262C3A] transition-colors cursor-pointer flex flex-col gap-0.5"
            >
              <span className="text-xs font-semibold text-[#F1F4F9]">
                {pattern.name}
              </span>
              <span className="text-[11px] text-[#8F99AB] leading-snug">
                {pattern.subtitle}
              </span>
            </button>
          ))}
        </div>
      )}
    </div>
  );
}
