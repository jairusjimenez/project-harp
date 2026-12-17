import { useEffect, useRef, type RefObject } from "react";
import { BEATS_PER_BAR, TOTAL_BARS } from "../../store/useDawStore";

interface TimelineGridCanvasProps {
  zoom: number;
  height: number;
  totalBars?: number;
  headerWidth: number;
  scrollContainerRef: RefObject<HTMLDivElement | null>;
}

const MAX_CANVAS_CSS_WIDTH = 4096;

/**
 * Viewport-virtualized high-DPI canvas drawing crisp bar & beat grid lines.
 * Only allocates a viewport-sized backing store (<= 4096px wide) and redraws
 * on horizontal scroll via rAF so long imported songs never hit the 32,767px
 * Chromium/WebView2 canvas dimension limit.
 */
export function TimelineGridCanvas({
  zoom,
  height,
  totalBars = TOTAL_BARS,
  headerWidth,
  scrollContainerRef,
}: TimelineGridCanvasProps) {
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const totalBeats = totalBars * BEATS_PER_BAR;
  const totalWidth = totalBeats * zoom;

  useEffect(() => {
    const canvas = canvasRef.current;
    const scroller = scrollContainerRef.current;
    if (!canvas) return;

    let rafId: number | null = null;

    const draw = () => {
      rafId = null;
      const dpr = Math.min(window.devicePixelRatio || 1, 2);
      const safeHeight = Math.max(120, Math.ceil(height));

      const scrollLeft = scroller ? Math.max(0, scroller.scrollLeft) : 0;
      const visibleLaneWidth = scroller
        ? Math.max(320, scroller.clientWidth - headerWidth + 32)
        : Math.min(totalWidth, 1600);

      const drawWidth = Math.max(
        1,
        Math.min(
          MAX_CANVAS_CSS_WIDTH,
          Math.ceil(Math.min(totalWidth - scrollLeft, visibleLaneWidth))
        )
      );

      const targetW = Math.ceil(drawWidth * dpr);
      const targetH = Math.ceil(safeHeight * dpr);
      if (canvas.width !== targetW || canvas.height !== targetH) {
        canvas.width = targetW;
        canvas.height = targetH;
      }
      canvas.style.width = `${drawWidth}px`;
      canvas.style.height = `${safeHeight}px`;
      canvas.style.transform = `translate3d(${scrollLeft}px, 0, 0)`;

      const ctx = canvas.getContext("2d");
      if (!ctx) return;
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
      ctx.clearRect(0, 0, drawWidth, safeHeight);

      const viewStart = scrollLeft;
      const viewEnd = scrollLeft + drawWidth;
      const barWidth = BEATS_PER_BAR * zoom;

      // Subtle alternating 4-bar phrase tint so beginners can see song structure
      const firstBar = Math.max(0, Math.floor(viewStart / barWidth));
      const lastBar = Math.min(totalBars - 1, Math.ceil(viewEnd / barWidth));
      ctx.fillStyle = "rgba(255, 255, 255, 0.015)";
      for (let bar = firstBar; bar <= lastBar; bar++) {
        if (Math.floor(bar / 4) % 2 === 1) {
          const x = bar * barWidth - viewStart;
          ctx.fillRect(x, 0, barWidth, safeHeight);
        }
      }

      // Half-beat subdivision lines when zoomed in enough
      if (zoom >= 64) {
        const halfStep = zoom * 0.5;
        const firstHalf = Math.max(1, Math.floor(viewStart / halfStep));
        const lastHalf = Math.min(totalBeats * 2 - 1, Math.ceil(viewEnd / halfStep));
        ctx.strokeStyle = "rgba(46, 52, 66, 0.35)";
        ctx.lineWidth = 1;
        ctx.beginPath();
        for (let half = firstHalf; half <= lastHalf; half++) {
          if (half % 2 === 0) continue;
          const x = Math.floor(half * halfStep - viewStart) + 0.5;
          ctx.moveTo(x, 0);
          ctx.lineTo(x, safeHeight);
        }
        ctx.stroke();
      }

      // Beat lines
      const firstBeat = Math.max(1, Math.floor(viewStart / zoom));
      const lastBeat = Math.min(totalBeats - 1, Math.ceil(viewEnd / zoom));
      ctx.strokeStyle = "rgba(46, 52, 66, 0.65)";
      ctx.lineWidth = 1;
      ctx.beginPath();
      for (let beat = firstBeat; beat <= lastBeat; beat++) {
        if (beat % BEATS_PER_BAR === 0) continue;
        const x = Math.floor(beat * zoom - viewStart) + 0.5;
        ctx.moveTo(x, 0);
        ctx.lineTo(x, safeHeight);
      }
      ctx.stroke();

      // Bar lines (crisp, brighter)
      const lastBarLine = Math.min(totalBars, Math.ceil(viewEnd / barWidth));
      ctx.strokeStyle = "rgba(86, 98, 122, 0.75)";
      ctx.lineWidth = 1;
      ctx.beginPath();
      for (let bar = firstBar; bar <= lastBarLine; bar++) {
        const x = Math.floor(bar * barWidth - viewStart) + 0.5;
        ctx.moveTo(x, 0);
        ctx.lineTo(x, safeHeight);
      }
      ctx.stroke();
    };

    const scheduleDraw = () => {
      if (rafId !== null) return;
      rafId = window.requestAnimationFrame(draw);
    };

    draw();

    if (scroller) {
      scroller.addEventListener("scroll", scheduleDraw, { passive: true });
    }
    const ro =
      scroller && typeof ResizeObserver !== "undefined"
        ? new ResizeObserver(scheduleDraw)
        : null;
    if (ro && scroller) {
      ro.observe(scroller);
    }

    return () => {
      if (rafId !== null) window.cancelAnimationFrame(rafId);
      if (scroller) scroller.removeEventListener("scroll", scheduleDraw);
      ro?.disconnect();
    };
  }, [zoom, height, totalBars, totalBeats, totalWidth, headerWidth, scrollContainerRef]);

  return (
    <canvas
      ref={canvasRef}
      aria-hidden="true"
      className="pointer-events-none absolute top-0 left-0 will-change-transform"
    />
  );
}
