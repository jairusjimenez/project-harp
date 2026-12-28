import {
  MIN_NOTE_DURATION_BEATS,
  snapDivisionToBeats,
  type NoteHitZone,
  type PitchRow,
  type SnapDivision,
} from "../../../lib/pianoRoll";
import { BEATS_PER_BAR } from "../../../store/useDawStore";
import type { TrackNote } from "../../../types/daw";

const MAX_CANVAS_CSS_WIDTH = 4096;
const MAX_CANVAS_CSS_HEIGHT = 4096;

export interface GhostNoteRenderItem {
  pitch: number;
  startBeat: number;
  durationBeats: number;
  color: string;
}

export interface PianoRollRenderParams {
  canvas: HTMLCanvasElement;
  viewportWidth: number;
  viewportHeight: number;
  scrollLeft: number;
  scrollTop: number;
  zoomX: number;
  rowHeight: number;
  totalBars: number;
  snapDivision: SnapDivision;
  rows: PitchRow[];
  notes: TrackNote[];
  ghostNotes: GhostNoteRenderItem[];
  selectedIds: ReadonlySet<string>;
  trackColor: string;
  loopEnabled: boolean;
  loopStartBeat: number;
  loopEndBeat: number;
  scaleHighlightActive: boolean;
  marqueeRect: { x1: number; y1: number; x2: number; y2: number } | null;
  slicePreviewBeat: number | null;
  hoverNoteId: string | null;
  hoverZone: NoteHitZone | null;
  playheadBeat: number;
}

export interface VelocityLaneRenderParams {
  canvas: HTMLCanvasElement;
  viewportWidth: number;
  viewportHeight: number;
  scrollLeft: number;
  zoomX: number;
  totalBars: number;
  notes: TrackNote[];
  visiblePitches?: ReadonlySet<number>;
  selectedIds: ReadonlySet<string>;
  trackColor: string;
  hoverNoteId: string | null;
  activeVelocityLabel: { x: number; y: number; velocity: number } | null;
  playheadBeat: number;
}

function drawRoundedRect(
  ctx: CanvasRenderingContext2D,
  x: number,
  y: number,
  w: number,
  h: number,
  r: number
): void {
  const radius = Math.min(r, w * 0.5, h * 0.5);
  ctx.beginPath();
  ctx.moveTo(x + radius, y);
  ctx.lineTo(x + w - radius, y);
  ctx.quadraticCurveTo(x + w, y, x + w, y + radius);
  ctx.lineTo(x + w, y + h - radius);
  ctx.quadraticCurveTo(x + w, y + h, x + w - radius, y + h);
  ctx.lineTo(x + radius, y + h);
  ctx.quadraticCurveTo(x, y + h, x, y + h - radius);
  ctx.lineTo(x, y + radius);
  ctx.quadraticCurveTo(x, y, x + radius, y);
  ctx.closePath();
}

function prepareCanvas(
  canvas: HTMLCanvasElement,
  viewportWidth: number,
  viewportHeight: number
): { ctx: CanvasRenderingContext2D; width: number; height: number } | null {
  const width = Math.max(1, Math.min(MAX_CANVAS_CSS_WIDTH, Math.ceil(viewportWidth)));
  const height = Math.max(1, Math.min(MAX_CANVAS_CSS_HEIGHT, Math.ceil(viewportHeight)));
  const dpr = Math.min(window.devicePixelRatio || 1, 2);

  const targetW = Math.ceil(width * dpr);
  const targetH = Math.ceil(height * dpr);
  if (canvas.width !== targetW || canvas.height !== targetH) {
    canvas.width = targetW;
    canvas.height = targetH;
  }
  const styleW = `${width}px`;
  const styleH = `${height}px`;
  if (canvas.style.width !== styleW) canvas.style.width = styleW;
  if (canvas.style.height !== styleH) canvas.style.height = styleH;

  const ctx = canvas.getContext("2d");
  if (!ctx) return null;
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  return { ctx, width, height };
}

export function drawPianoRollCanvas(params: PianoRollRenderParams): void {
  const {
    canvas,
    viewportWidth,
    viewportHeight,
    scrollLeft,
    scrollTop,
    zoomX,
    rowHeight,
    totalBars,
    snapDivision,
    rows,
    notes,
    ghostNotes,
    selectedIds,
    trackColor,
    loopEnabled,
    loopStartBeat,
    loopEndBeat,
    scaleHighlightActive,
    marqueeRect,
    slicePreviewBeat,
    hoverNoteId,
    hoverZone,
    playheadBeat,
  } = params;

  const prepared = prepareCanvas(canvas, viewportWidth, viewportHeight);
  if (!prepared) return;
  const { ctx, width, height } = prepared;

  // Base slate bed
  ctx.fillStyle = "#121418";
  ctx.fillRect(0, 0, width, height);

  if (rows.length === 0 || zoomX <= 0 || rowHeight <= 0) return;

  const totalBeats = Math.max(1, totalBars * BEATS_PER_BAR);
  const viewStartBeat = scrollLeft / zoomX;
  const viewEndBeat = (scrollLeft + width) / zoomX;

  // 1. Visible pitch rows
  const firstRow = Math.max(0, Math.floor(scrollTop / rowHeight));
  const lastRow = Math.min(rows.length - 1, Math.ceil((scrollTop + height) / rowHeight));

  for (let r = firstRow; r <= lastRow; r++) {
    const row = rows[r];
    const y = r * rowHeight - scrollTop;

    if (row.isDrum) {
      if (r % 2 === 1) {
        ctx.fillStyle = "rgba(255, 255, 255, 0.018)";
        ctx.fillRect(0, y, width, rowHeight);
      }
    } else {
      if (row.isBlack) {
        ctx.fillStyle = "rgba(0, 0, 0, 0.25)";
        ctx.fillRect(0, y, width, rowHeight);
      }
      if (scaleHighlightActive) {
        if (row.isRoot) {
          ctx.fillStyle = "rgba(167, 139, 250, 0.14)";
          ctx.fillRect(0, y, width, rowHeight);
        } else if (row.isInScale) {
          ctx.fillStyle = "rgba(167, 139, 250, 0.055)";
          ctx.fillRect(0, y, width, rowHeight);
        }
      }
    }
  }

  // 2. Horizontal row dividers + brighter octave C boundaries
  ctx.lineWidth = 1;
  ctx.strokeStyle = "rgba(46, 52, 66, 0.34)";
  ctx.beginPath();
  for (let r = firstRow; r <= lastRow + 1 && r <= rows.length; r++) {
    const y = Math.floor(r * rowHeight - scrollTop) + 0.5;
    ctx.moveTo(0, y);
    ctx.lineTo(width, y);
  }
  ctx.stroke();

  if (!rows[0].isDrum) {
    ctx.strokeStyle = "rgba(100, 116, 139, 0.52)";
    ctx.beginPath();
    for (let r = firstRow; r <= lastRow; r++) {
      if (((rows[r].pitch % 12) + 12) % 12 === 0) {
        const y = Math.floor((r + 1) * rowHeight - scrollTop) + 0.5;
        ctx.moveTo(0, y);
        ctx.lineTo(width, y);
      }
    }
    ctx.stroke();
  }

  // 3. Alternating 4-bar phrase tint & active loop region
  const barWidth = BEATS_PER_BAR * zoomX;
  const firstBar = Math.max(0, Math.floor(scrollLeft / barWidth));
  const lastBar = Math.min(totalBars - 1, Math.ceil((scrollLeft + width) / barWidth));

  ctx.fillStyle = "rgba(255, 255, 255, 0.014)";
  for (let bar = firstBar; bar <= lastBar; bar++) {
    if (Math.floor(bar / 4) % 2 === 1) {
      const x = bar * barWidth - scrollLeft;
      ctx.fillRect(x, 0, barWidth, height);
    }
  }

  if (loopEnabled && loopEndBeat > loopStartBeat) {
    const lx1 = loopStartBeat * zoomX - scrollLeft;
    const lx2 = loopEndBeat * zoomX - scrollLeft;
    if (lx2 >= 0 && lx1 <= width) {
      const clampedX1 = Math.max(0, lx1);
      const clampedX2 = Math.min(width, lx2);
      ctx.fillStyle = "rgba(245, 158, 11, 0.065)";
      ctx.fillRect(clampedX1, 0, clampedX2 - clampedX1, height);
    }
  }

  // 4. Vertical subdivision, beat, and bar lines
  const subStep = snapDivisionToBeats(snapDivision) ?? 0.25;
  const subStepPx = subStep * zoomX;
  if (subStepPx >= 6) {
    const firstSub = Math.max(1, Math.floor(viewStartBeat / subStep));
    const lastSub = Math.min(
      Math.ceil(totalBeats / subStep),
      Math.ceil(viewEndBeat / subStep)
    );
    ctx.strokeStyle = "rgba(46, 52, 66, 0.36)";
    ctx.lineWidth = 1;
    ctx.beginPath();
    for (let idx = firstSub; idx <= lastSub; idx++) {
      const beat = idx * subStep;
      // Skip exact beat lines so beat/bar strokes paint cleanly on top
      if (Math.abs(beat - Math.round(beat)) < 1e-4) continue;
      const x = Math.floor(beat * zoomX - scrollLeft) + 0.5;
      ctx.moveTo(x, 0);
      ctx.lineTo(x, height);
    }
    ctx.stroke();
  }

  const firstBeat = Math.max(1, Math.floor(viewStartBeat));
  const lastBeat = Math.min(totalBeats - 1, Math.ceil(viewEndBeat));
  ctx.strokeStyle = "rgba(46, 52, 66, 0.72)";
  ctx.lineWidth = 1;
  ctx.beginPath();
  for (let beat = firstBeat; beat <= lastBeat; beat++) {
    if (beat % BEATS_PER_BAR === 0) continue;
    const x = Math.floor(beat * zoomX - scrollLeft) + 0.5;
    ctx.moveTo(x, 0);
    ctx.lineTo(x, height);
  }
  ctx.stroke();

  const lastBarLine = Math.min(totalBars, Math.ceil((scrollLeft + width) / barWidth));
  ctx.strokeStyle = "rgba(96, 110, 138, 0.78)";
  ctx.lineWidth = 1;
  ctx.beginPath();
  for (let bar = firstBar; bar <= lastBarLine; bar++) {
    const x = Math.floor(bar * barWidth - scrollLeft) + 0.5;
    ctx.moveTo(x, 0);
    ctx.lineTo(x, height);
  }
  ctx.stroke();

  // Build pitch -> rowIndex lookup for visible rendering
  const pitchToRow = new Map<number, number>();
  for (let r = firstRow; r <= lastRow; r++) {
    pitchToRow.set(rows[r].pitch, r);
  }

  // 5. Ghost notes (other active MIDI tracks)
  if (ghostNotes.length > 0) {
    for (const ghost of ghostNotes) {
      const rowIdx = pitchToRow.get(ghost.pitch);
      if (rowIdx === undefined) continue;
      const dur = Math.max(MIN_NOTE_DURATION_BEATS, ghost.durationBeats);
      if (ghost.startBeat + dur < viewStartBeat || ghost.startBeat > viewEndBeat) {
        continue;
      }
      const x = ghost.startBeat * zoomX - scrollLeft;
      const w = Math.max(4, dur * zoomX - 1);
      const y = rowIdx * rowHeight - scrollTop + 2;
      const h = Math.max(4, rowHeight - 4);

      ctx.save();
      ctx.globalAlpha = 0.2;
      ctx.fillStyle = ghost.color;
      drawRoundedRect(ctx, x, y, w, h, 3);
      ctx.fill();
      ctx.globalAlpha = 0.34;
      ctx.strokeStyle = ghost.color;
      ctx.lineWidth = 1;
      ctx.stroke();
      ctx.restore();
    }
  }

  // 6. Active track notes
  const showLabels = rowHeight >= 14;
  ctx.font = "600 10px ui-sans-serif, system-ui, -apple-system, sans-serif";
  ctx.textBaseline = "middle";

  for (const note of notes) {
    const rowIdx = pitchToRow.get(note.pitch);
    if (rowIdx === undefined) continue;
    const dur = Math.max(MIN_NOTE_DURATION_BEATS, note.durationBeats);
    if (note.startBeat + dur < viewStartBeat || note.startBeat > viewEndBeat) {
      continue;
    }

    const x = note.startBeat * zoomX - scrollLeft;
    const w = Math.max(5, dur * zoomX - 1);
    const y = rowIdx * rowHeight - scrollTop + 1.5;
    const h = Math.max(5, rowHeight - 3);
    const isSelected = selectedIds.has(note.id);
    const isHovered = hoverNoteId === note.id;
    const velNorm = Math.max(0.12, Math.min(1, note.velocity / 127));

    ctx.save();
    drawRoundedRect(ctx, x, y, w, h, 3);
    ctx.globalAlpha = 0.42 + velNorm * 0.56;
    ctx.fillStyle = trackColor;
    ctx.fill();

    // Subtle top specular highlight for crisp hardware-piano-roll depth
    ctx.globalAlpha = isSelected ? 0.32 : 0.16;
    ctx.fillStyle = "#FFFFFF";
    ctx.fillRect(x + 1, y + 0.5, Math.max(0, w - 2), Math.min(2.5, h * 0.25));

    // Selection / hover stroke
    if (isSelected) {
      ctx.globalAlpha = 1;
      ctx.strokeStyle = "#FFFFFF";
      ctx.lineWidth = 1.5;
      drawRoundedRect(ctx, x + 0.5, y + 0.5, Math.max(1, w - 1), Math.max(1, h - 1), 3);
      ctx.stroke();
    } else if (isHovered) {
      ctx.globalAlpha = 0.85;
      ctx.strokeStyle = "rgba(255, 255, 255, 0.72)";
      ctx.lineWidth = 1;
      drawRoundedRect(ctx, x + 0.5, y + 0.5, Math.max(1, w - 1), Math.max(1, h - 1), 3);
      ctx.stroke();
    } else {
      ctx.globalAlpha = 0.4;
      ctx.strokeStyle = "#090B0F";
      ctx.lineWidth = 1;
      drawRoundedRect(ctx, x + 0.5, y + 0.5, Math.max(1, w - 1), Math.max(1, h - 1), 3);
      ctx.stroke();
    }

    // Active edge resize indicator
    if (isHovered && (hoverZone === "left" || hoverZone === "right")) {
      ctx.globalAlpha = 0.95;
      ctx.fillStyle = "#FFFFFF";
      const edgeX = hoverZone === "left" ? x + 1 : x + w - 3.5;
      ctx.fillRect(edgeX, y + 2, 2.5, Math.max(2, h - 4));
    }

    // Note label
    if (showLabels && w >= 26) {
      ctx.save();
      ctx.beginPath();
      ctx.rect(x + 3, y, w - 6, h);
      ctx.clip();
      ctx.globalAlpha = 0.92;
      ctx.fillStyle = velNorm < 0.45 ? "#F1F4F9" : "#0B0E14";
      ctx.fillText(note.label, x + 4.5, y + h * 0.5 + 0.5);
      ctx.restore();
    }

    ctx.restore();
  }

  // 7. Slice vertical guide
  if (slicePreviewBeat !== null) {
    const sx = Math.floor(slicePreviewBeat * zoomX - scrollLeft) + 0.5;
    if (sx >= 0 && sx <= width) {
      ctx.save();
      ctx.strokeStyle = "#F59E0B";
      ctx.lineWidth = 1.5;
      ctx.setLineDash([4, 3]);
      ctx.beginPath();
      ctx.moveTo(sx, 0);
      ctx.lineTo(sx, height);
      ctx.stroke();
      ctx.restore();
    }
  }

  // 8. Marquee box selection
  if (marqueeRect) {
    const rx = Math.min(marqueeRect.x1, marqueeRect.x2);
    const ry = Math.min(marqueeRect.y1, marqueeRect.y2);
    const rw = Math.abs(marqueeRect.x2 - marqueeRect.x1);
    const rh = Math.abs(marqueeRect.y2 - marqueeRect.y1);
    ctx.save();
    ctx.fillStyle = "rgba(56, 189, 248, 0.14)";
    ctx.strokeStyle = "#38BDF8";
    ctx.lineWidth = 1;
    ctx.fillRect(rx, ry, rw, rh);
    ctx.strokeRect(Math.floor(rx) + 0.5, Math.floor(ry) + 0.5, rw, rh);
    ctx.restore();
  }

  // 9. Playhead beam
  const playX = playheadBeat * zoomX - scrollLeft;
  if (playX >= -2 && playX <= width + 2) {
    ctx.fillStyle = "#FF5A4E";
    ctx.fillRect(Math.round(playX) - 1, 0, 2, height);
  }
}

export function drawVelocityLaneCanvas(params: VelocityLaneRenderParams): void {
  const {
    canvas,
    viewportWidth,
    viewportHeight,
    scrollLeft,
    zoomX,
    totalBars,
    notes,
    visiblePitches,
    selectedIds,
    trackColor,
    hoverNoteId,
    activeVelocityLabel,
    playheadBeat,
  } = params;

  const prepared = prepareCanvas(canvas, viewportWidth, viewportHeight);
  if (!prepared) return;
  const { ctx, width, height } = prepared;

  ctx.fillStyle = "#14171E";
  ctx.fillRect(0, 0, width, height);

  if (zoomX <= 0) return;

  const topPad = 10;
  const bottomPad = 6;
  const usableH = Math.max(12, height - topPad - bottomPad);

  // Horizontal 25% / 50% / 75% guides
  ctx.strokeStyle = "rgba(46, 52, 66, 0.42)";
  ctx.lineWidth = 1;
  ctx.beginPath();
  for (const frac of [0.25, 0.5, 0.75]) {
    const y = Math.floor(topPad + (1 - frac) * usableH) + 0.5;
    ctx.moveTo(0, y);
    ctx.lineTo(width, y);
  }
  ctx.stroke();

  // Aligned beat & bar vertical lines
  const totalBeats = Math.max(1, totalBars * BEATS_PER_BAR);
  const viewStartBeat = scrollLeft / zoomX;
  const viewEndBeat = (scrollLeft + width) / zoomX;
  const firstBeat = Math.max(1, Math.floor(viewStartBeat));
  const lastBeat = Math.min(totalBeats, Math.ceil(viewEndBeat));

  ctx.strokeStyle = "rgba(46, 52, 66, 0.45)";
  ctx.beginPath();
  for (let beat = firstBeat; beat <= lastBeat; beat++) {
    if (beat % BEATS_PER_BAR === 0) continue;
    const x = Math.floor(beat * zoomX - scrollLeft) + 0.5;
    ctx.moveTo(x, 0);
    ctx.lineTo(x, height);
  }
  ctx.stroke();

  const barWidth = BEATS_PER_BAR * zoomX;
  const firstBar = Math.max(0, Math.floor(scrollLeft / barWidth));
  const lastBar = Math.min(totalBars, Math.ceil((scrollLeft + width) / barWidth));
  ctx.strokeStyle = "rgba(96, 110, 138, 0.6)";
  ctx.beginPath();
  for (let bar = firstBar; bar <= lastBar; bar++) {
    const x = Math.floor(bar * barWidth - scrollLeft) + 0.5;
    ctx.moveTo(x, 0);
    ctx.lineTo(x, height);
  }
  ctx.stroke();

  // Draw unselected notes first, then selected/hovered on top
  const drawLollipop = (note: TrackNote, isSelected: boolean, isHovered: boolean) => {
    const x = note.startBeat * zoomX - scrollLeft;
    if (x < -10 || x > width + 10) return;

    const velNorm = Math.max(1 / 127, Math.min(1, note.velocity / 127));
    const barTop = topPad + (1 - velNorm) * usableH;
    const barBottom = height - bottomPad;
    const stemX = Math.round(x) + 1.5;

    ctx.save();
    ctx.strokeStyle = isSelected ? "#FFFFFF" : trackColor;
    ctx.globalAlpha = isSelected ? 0.95 : isHovered ? 0.9 : 0.72;
    ctx.lineWidth = isSelected || isHovered ? 3 : 2.5;
    ctx.beginPath();
    ctx.moveTo(stemX, barBottom);
    ctx.lineTo(stemX, barTop);
    ctx.stroke();

    ctx.beginPath();
    ctx.arc(stemX, barTop, isSelected || isHovered ? 4.5 : 3.5, 0, Math.PI * 2);
    ctx.fillStyle = isSelected ? "#38BDF8" : trackColor;
    ctx.fill();
    if (isSelected || isHovered) {
      ctx.strokeStyle = "#FFFFFF";
      ctx.lineWidth = 1.25;
      ctx.stroke();
    }
    ctx.restore();
  };

  for (const note of notes) {
    if (visiblePitches && !visiblePitches.has(note.pitch)) continue;
    const sel = selectedIds.has(note.id);
    const hov = hoverNoteId === note.id;
    if (!sel && !hov) drawLollipop(note, false, false);
  }
  for (const note of notes) {
    if (visiblePitches && !visiblePitches.has(note.pitch)) continue;
    const sel = selectedIds.has(note.id);
    const hov = hoverNoteId === note.id;
    if (sel || hov) drawLollipop(note, sel, hov);
  }

  // Active velocity pill readout while dragging
  if (activeVelocityLabel) {
    const text = `Vel ${activeVelocityLabel.velocity}`;
    ctx.save();
    ctx.font = "600 10px ui-monospace, SFMono-Regular, Menlo, monospace";
    const textW = ctx.measureText(text).width;
    const pillW = textW + 12;
    const pillH = 18;
    const px = Math.max(6, Math.min(width - pillW - 6, activeVelocityLabel.x + 10));
    const py = Math.max(4, Math.min(height - pillH - 4, activeVelocityLabel.y - 22));
    ctx.fillStyle = "rgba(15, 18, 24, 0.92)";
    ctx.strokeStyle = "rgba(56, 189, 248, 0.65)";
    ctx.lineWidth = 1;
    drawRoundedRect(ctx, px, py, pillW, pillH, 4);
    ctx.fill();
    ctx.stroke();
    ctx.fillStyle = "#F1F4F9";
    ctx.textBaseline = "middle";
    ctx.fillText(text, px + 6, py + pillH * 0.5 + 0.5);
    ctx.restore();
  }

  // Synchronized playhead beam
  const playX = playheadBeat * zoomX - scrollLeft;
  if (playX >= -2 && playX <= width + 2) {
    ctx.fillStyle = "#FF5A4E";
    ctx.fillRect(Math.round(playX) - 1, 0, 2, height);
  }
}
