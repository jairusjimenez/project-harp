import { memo } from "react";
import { Mic, X } from "lucide-react";
import type { CountInState } from "../../types/daw";

interface CountInOverlayProps {
  countIn: CountInState;
  bpm: number;
  onCancel: () => void;
}

export const CountInOverlay = memo(function CountInOverlay({
  countIn,
  bpm,
  onCancel,
}: CountInOverlayProps) {
  if (!countIn.active) return null;

  return (
    <div
      role="status"
      aria-live="assertive"
      aria-label={`Recording count-in ${countIn.countdown}`}
      className="fixed inset-0 z-[9980] pointer-events-none flex items-center justify-center bg-[#0B0E14]/45 backdrop-blur-[2px]"
    >
      <div className="pointer-events-auto relative min-w-[240px] rounded-2xl bg-[#161922]/95 border border-[#FF5A4E]/55 shadow-[0_24px_70px_rgba(0,0,0,0.65)] px-8 py-6 flex flex-col items-center gap-2 text-center">
        <div className="flex items-center gap-1.5 text-[11px] font-semibold uppercase tracking-widest text-[#FCA5A5]">
          <Mic className="w-3.5 h-3.5 text-[#FF5A4E] animate-pulse" />
          <span>Count-In • {Math.round(bpm)} BPM</span>
        </div>

        <div
          key={countIn.countdown}
          className="text-7xl font-black tabular-nums leading-none text-white drop-shadow-[0_0_24px_rgba(255,90,78,0.65)] my-1"
        >
          {countIn.countdown}
        </div>

        <div className="text-xs font-medium text-[#CBD5E1] max-w-[210px] truncate">
          Recording onto <strong className="text-white">{countIn.trackName}</strong>
        </div>

        <button
          type="button"
          onClick={onCancel}
          className="mt-2 h-7 px-3 rounded-lg bg-[#232732] hover:bg-[#2E3442] border border-[#3D4557] text-[11px] font-medium text-[#C9D1DF] hover:text-white flex items-center gap-1 transition-colors cursor-pointer"
        >
          <X className="w-3 h-3" />
          <span>Cancel (Esc)</span>
        </button>
      </div>
    </div>
  );
});
