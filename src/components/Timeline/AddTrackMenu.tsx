import { useEffect, useLayoutEffect, useRef, useState, type RefObject } from "react";
import { createPortal } from "react-dom";
import {
  Activity,
  Drum,
  Guitar,
  Mic,
  Music2,
  Piano,
  Sparkles,
  Waves,
  Wind,
} from "lucide-react";
import { PRESET_ORDER, TRACK_PRESETS } from "../../lib/presets";
import type { TrackPreset } from "../../types/daw";

interface AddTrackMenuProps {
  open: boolean;
  anchorRef: RefObject<HTMLButtonElement | null>;
  onClose: () => void;
  onSelect: (preset: TrackPreset) => void;
}

export function PresetIcon({
  preset,
  className = "w-4 h-4",
}: {
  preset: TrackPreset;
  className?: string;
}) {
  switch (preset) {
    case "drums":
      return <Drum className={className} />;
    case "piano":
      return <Piano className={className} />;
    case "guitar":
      return <Guitar className={className} />;
    case "bass":
      return <Activity className={className} />;
    case "strings":
      return <Music2 className={className} />;
    case "brass":
      return <Wind className={className} />;
    case "synth":
      return <Waves className={className} />;
    case "mic":
      return <Mic className={className} />;
    case "fx":
      return <Sparkles className={className} />;
  }
}

export function AddTrackMenu({
  open,
  anchorRef,
  onClose,
  onSelect,
}: AddTrackMenuProps) {
  const menuRef = useRef<HTMLDivElement | null>(null);
  const [pos, setPos] = useState<{ top: number; left: number }>({
    top: 100,
    left: 16,
  });

  useLayoutEffect(() => {
    if (!open || !anchorRef.current) return;

    const updatePosition = () => {
      const trigger = anchorRef.current;
      if (!trigger) return;
      const rect = trigger.getBoundingClientRect();
      const menuWidth = 264;
      const left = Math.max(
        12,
        Math.min(rect.left, window.innerWidth - menuWidth - 12)
      );
      const top = Math.min(rect.bottom + 6, window.innerHeight - 160);
      setPos({ top, left });
    };

    updatePosition();
    window.addEventListener("resize", updatePosition);
    return () => window.removeEventListener("resize", updatePosition);
  }, [open, anchorRef]);

  useEffect(() => {
    if (!open) return;
    const handlePointerDown = (e: PointerEvent) => {
      const target = e.target as Node;
      if (
        menuRef.current?.contains(target) ||
        anchorRef.current?.contains(target)
      ) {
        return;
      }
      onClose();
    };
    const handleKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("pointerdown", handlePointerDown);
    window.addEventListener("keydown", handleKey);
    return () => {
      window.removeEventListener("pointerdown", handlePointerDown);
      window.removeEventListener("keydown", handleKey);
    };
  }, [open, anchorRef, onClose]);

  if (!open) return null;

  return createPortal(
    <div
      ref={menuRef}
      role="menu"
      aria-label="Choose track preset"
      style={{ top: pos.top, left: pos.left }}
      className="fixed z-50 w-[264px] rounded-xl bg-[#1F242E] border border-[#3D4557] shadow-2xl p-1.5"
    >
      <div className="px-2.5 py-1.5 text-[11px] font-medium text-[#8F99AB]">
        Choose an instrument or track
      </div>
      <div className="flex flex-col gap-0.5 max-h-[min(360px,calc(100vh-140px))] overflow-y-auto">
        {PRESET_ORDER.map((preset) => {
          const meta = TRACK_PRESETS[preset];
          return (
            <button
              key={preset}
              type="button"
              role="menuitem"
              onClick={() => {
                onSelect(preset);
                onClose();
              }}
              className="w-full px-2.5 py-2 rounded-lg hover:bg-[#2A303D] flex items-center gap-3 text-left transition-colors cursor-pointer"
            >
              <span
                className="w-8 h-8 rounded-lg flex items-center justify-center shrink-0"
                style={{
                  backgroundColor: meta.tint,
                  color: meta.color,
                }}
              >
                <PresetIcon preset={preset} className="w-4 h-4" />
              </span>
              <span className="flex flex-col min-w-0">
                <span className="text-xs font-semibold text-[#F1F4F9]">
                  {meta.label}
                </span>
                <span className="text-[11px] text-[#8F99AB] truncate">
                  {meta.subtitle}
                </span>
              </span>
            </button>
          );
        })}
      </div>
    </div>,
    document.body
  );
}
