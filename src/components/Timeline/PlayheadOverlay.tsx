import { useEffect, useRef } from "react";
import { playbackClock } from "../../lib/playbackClock";

interface PlayheadOverlayProps {
  zoom: number;
  headerWidth: number;
}

/**
 * Renders the moving playhead across the ruler and track lanes.
 * Updates DOM transform directly via requestAnimationFrame (zero React re-renders).
 */
export function PlayheadOverlay({ zoom, headerWidth }: PlayheadOverlayProps) {
  const lineRef = useRef<HTMLDivElement | null>(null);
  const zoomRef = useRef(zoom);
  zoomRef.current = zoom;

  useEffect(() => {
    const updatePosition = (beat: number) => {
      if (!lineRef.current) return;
      const px = beat * zoomRef.current;
      lineRef.current.style.transform = `translate3d(${px}px, 0, 0)`;
    };

    return playbackClock.subscribe(updatePosition);
  }, []);

  // Re-apply immediately when zoom changes while paused
  useEffect(() => {
    if (!lineRef.current) return;
    const px = playbackClock.getBeat() * zoom;
    lineRef.current.style.transform = `translate3d(${px}px, 0, 0)`;
  }, [zoom]);

  return (
    <div
      ref={lineRef}
      aria-hidden="true"
      style={{ left: `${headerWidth}px`, willChange: "transform" }}
      className="pointer-events-none absolute top-0 bottom-0 z-[15] w-0"
    >
      {/* Top cap pinned right below the sticky h-8 ruler */}
      <div className="sticky top-8 -ml-[6px] w-3 h-3 bg-[#FF5A4E] rounded-b-sm shadow-[0_0_8px_rgba(255,90,78,0.65)]" />
      {/* Vertical beam */}
      <div className="absolute -left-[1px] top-8 bottom-0 w-[2px] bg-[#FF5A4E] shadow-[0_0_8px_rgba(255,90,78,0.45)]" />
    </div>
  );
}
