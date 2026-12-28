import type { TrackNote } from "../types/daw";
import {
  DRUM_PADS,
  drumNoteToLabel,
  midiToNoteName,
  type ParsedMusicalKey,
} from "./instruments";

export type PianoRollTool = "smart" | "select" | "slice";
export type SnapDivision = "1/4" | "1/8" | "1/16" | "1/32" | "1/8T" | "1/16T" | "off";
export type QuantizeStrength = 0.5 | 1.0;

export const MIN_NOTE_DURATION_BEATS = 0.0625;

export const SNAP_OPTIONS: ReadonlyArray<{
  id: SnapDivision;
  label: string;
  beats: number | null;
}> = [
  { id: "1/4", label: "1/4", beats: 1 },
  { id: "1/8", label: "1/8", beats: 0.5 },
  { id: "1/16", label: "1/16", beats: 0.25 },
  { id: "1/32", label: "1/32", beats: 0.125 },
  { id: "1/8T", label: "1/8T", beats: 1 / 3 },
  { id: "1/16T", label: "1/16T", beats: 1 / 6 },
  { id: "off", label: "Off", beats: null },
];

export interface PitchRow {
  pitch: number;
  label: string;
  isBlack: boolean;
  isInScale: boolean;
  isRoot: boolean;
  isDrum: boolean;
}

export type NoteHitZone = "left" | "body" | "right";

export interface NoteHitResult {
  note: TrackNote;
  zone: NoteHitZone;
}

export interface PianoRollClipboard {
  notes: Array<{
    pitch: number;
    offsetBeat: number;
    durationBeats: number;
    velocity: number;
  }>;
}

const BLACK_PITCH_CLASSES = new Set([1, 3, 6, 8, 10]);
const EPSILON = 1e-6;
const DRUM_PAD_LABEL_BY_MIDI = new Map<number, string>(
  DRUM_PADS.map((pad) => [pad.midi, pad.label])
);

function roundBeat(value: number): number {
  return Math.round(value * 1_000_000) / 1_000_000;
}

export function pianoRollDrumLabel(pitch: number): string {
  return DRUM_PAD_LABEL_BY_MIDI.get(pitch) ?? drumNoteToLabel(pitch);
}

function labelForPitch(pitch: number, isDrum: boolean): string {
  return isDrum ? pianoRollDrumLabel(pitch) : midiToNoteName(pitch);
}

export function snapDivisionToBeats(division: SnapDivision): number | null {
  switch (division) {
    case "1/4":
      return 1;
    case "1/8":
      return 0.5;
    case "1/16":
      return 0.25;
    case "1/32":
      return 0.125;
    case "1/8T":
      return 1 / 3;
    case "1/16T":
      return 1 / 6;
    case "off":
      return null;
  }
}

export function snapBeatToGrid(
  beat: number,
  division: SnapDivision,
  bypassSnap = false
): number {
  const safe = Math.max(0, Number.isFinite(beat) ? beat : 0);
  if (bypassSnap) return roundBeat(safe);
  const step = snapDivisionToBeats(division);
  if (step === null) return roundBeat(safe);
  return Math.max(0, roundBeat(Math.round(safe / step) * step));
}

export function floorBeatToGrid(
  beat: number,
  division: SnapDivision,
  bypassSnap = false
): number {
  const safe = Math.max(0, Number.isFinite(beat) ? beat : 0);
  if (bypassSnap) return roundBeat(safe);
  const step = snapDivisionToBeats(division);
  if (step === null) return roundBeat(safe);
  return Math.max(0, roundBeat(Math.floor((safe + EPSILON) / step) * step));
}

export function buildPitchRows(options: {
  isDrum: boolean;
  trackNotes: TrackNote[];
  parsedKey: ParsedMusicalKey | null;
  foldToScale: boolean;
  minPitch?: number;
  maxPitch?: number;
}): { rows: PitchRow[]; hiddenOutOfScaleCount: number } {
  const { isDrum, trackNotes, parsedKey, foldToScale } = options;

  if (isDrum) {
    const seen = new Set<number>();
    const rows: PitchRow[] = [];
    for (const pad of DRUM_PADS) {
      if (seen.has(pad.midi)) continue;
      seen.add(pad.midi);
      rows.push({
        pitch: pad.midi,
        label: pad.label,
        isBlack: false,
        isInScale: true,
        isRoot: false,
        isDrum: true,
      });
    }
    const extraPitches = new Set<number>();
    for (const note of trackNotes) {
      const p = Math.max(0, Math.min(127, Math.round(note.pitch)));
      if (!seen.has(p)) {
        extraPitches.add(p);
      }
    }
    const sortedExtra = Array.from(extraPitches).sort((a, b) => a - b);
    for (const pitch of sortedExtra) {
      rows.push({
        pitch,
        label: drumNoteToLabel(pitch),
        isBlack: false,
        isInScale: true,
        isRoot: false,
        isDrum: true,
      });
    }
    return { rows, hiddenOutOfScaleCount: 0 };
  }

  let lo = options.minPitch ?? 24; // C1
  let hi = options.maxPitch ?? 96; // C7
  for (const note of trackNotes) {
    const p = Math.max(0, Math.min(127, Math.round(note.pitch)));
    if (p < lo) lo = Math.max(0, p - 2);
    if (p > hi) hi = Math.min(127, p + 2);
  }
  lo = Math.max(0, Math.min(127, lo));
  hi = Math.max(lo, Math.min(127, hi));

  const rows: PitchRow[] = [];
  for (let pitch = hi; pitch >= lo; pitch--) {
    const pc = ((pitch % 12) + 12) % 12;
    const isInScale = parsedKey ? parsedKey.scalePitchClasses.has(pc) : true;
    const isRoot = parsedKey ? parsedKey.rootPitchClass === pc : false;
    if (foldToScale && parsedKey && !isInScale) {
      continue;
    }
    rows.push({
      pitch,
      label: midiToNoteName(pitch),
      isBlack: BLACK_PITCH_CLASSES.has(pc),
      isInScale,
      isRoot,
      isDrum: false,
    });
  }

  let hiddenOutOfScaleCount = 0;
  if (foldToScale && parsedKey) {
    for (const note of trackNotes) {
      const pc = ((Math.round(note.pitch) % 12) + 12) % 12;
      if (!parsedKey.scalePitchClasses.has(pc)) {
        hiddenOutOfScaleCount++;
      }
    }
  }

  return { rows, hiddenOutOfScaleCount };
}

export function hitTestNote(
  notes: TrackNote[],
  beat: number,
  rowIndex: number,
  rows: PitchRow[],
  zoomX: number
): NoteHitResult | null {
  const row = rows[rowIndex];
  if (!row || !Number.isFinite(beat) || zoomX <= 0) return null;

  for (let i = notes.length - 1; i >= 0; i--) {
    const note = notes[i];
    if (note.pitch !== row.pitch) continue;
    const dur = Math.max(MIN_NOTE_DURATION_BEATS, note.durationBeats);
    const endBeat = note.startBeat + dur;
    if (beat < note.startBeat || beat > endBeat) continue;

    const noteWidthPx = dur * zoomX;
    const edgePx = Math.min(8, Math.max(2, noteWidthPx * 0.25));
    const offsetFromLeftPx = (beat - note.startBeat) * zoomX;
    const offsetFromRightPx = (endBeat - beat) * zoomX;

    if (offsetFromRightPx <= edgePx) {
      return { note, zone: "right" };
    }
    if (offsetFromLeftPx <= edgePx) {
      return { note, zone: "left" };
    }
    return { note, zone: "body" };
  }
  return null;
}

export function findNotesInMarquee(
  notes: TrackNote[],
  beatA: number,
  beatB: number,
  rowA: number,
  rowB: number,
  rows: PitchRow[]
): string[] {
  if (rows.length === 0) return [];
  const minBeat = Math.min(beatA, beatB);
  const maxBeat = Math.max(beatA, beatB);
  const minRow = Math.max(0, Math.min(rowA, rowB));
  const maxRow = Math.min(rows.length - 1, Math.max(rowA, rowB));
  if (minRow > maxRow) return [];

  const pitchToRow = new Map<number, number>();
  for (let i = 0; i < rows.length; i++) {
    pitchToRow.set(rows[i].pitch, i);
  }

  const hits: string[] = [];
  for (const note of notes) {
    const rowIdx = pitchToRow.get(note.pitch);
    if (rowIdx === undefined || rowIdx < minRow || rowIdx > maxRow) continue;
    const endBeat = note.startBeat + Math.max(MIN_NOTE_DURATION_BEATS, note.durationBeats);
    if (endBeat >= minBeat && note.startBeat <= maxBeat) {
      hits.push(note.id);
    }
  }
  return hits;
}

export function moveSelectedNotes(
  notes: TrackNote[],
  selectedIds: ReadonlySet<string>,
  deltaBeat: number,
  deltaRow: number,
  rows: PitchRow[],
  division: SnapDivision,
  bypassSnap: boolean,
  isDrum: boolean
): TrackNote[] {
  if (selectedIds.size === 0 || rows.length === 0) return notes;

  const pitchToRow = new Map<number, number>();
  for (let i = 0; i < rows.length; i++) {
    pitchToRow.set(rows[i].pitch, i);
  }

  let minStartBeat = Infinity;
  let minRowIdx = Infinity;
  let maxRowIdx = -Infinity;
  let visibleSelectedCount = 0;

  for (const note of notes) {
    if (!selectedIds.has(note.id)) continue;
    const rowIdx = pitchToRow.get(note.pitch);
    if (rowIdx === undefined) continue; // Hidden out-of-scale note stays untouched
    visibleSelectedCount++;
    if (note.startBeat < minStartBeat) minStartBeat = note.startBeat;
    if (rowIdx < minRowIdx) minRowIdx = rowIdx;
    if (rowIdx > maxRowIdx) maxRowIdx = rowIdx;
  }

  if (visibleSelectedCount === 0) return notes;

  const step = bypassSnap ? null : snapDivisionToBeats(division);
  const rawDeltaBeat =
    step !== null ? Math.round(deltaBeat / step) * step : deltaBeat;
  const clampedDeltaBeat = Math.max(-minStartBeat, rawDeltaBeat);
  const clampedDeltaRow = Math.max(
    -minRowIdx,
    Math.min(rows.length - 1 - maxRowIdx, Math.round(deltaRow))
  );

  if (Math.abs(clampedDeltaBeat) < EPSILON && clampedDeltaRow === 0) {
    return notes;
  }

  return notes.map((note) => {
    if (!selectedIds.has(note.id)) return note;
    const rowIdx = pitchToRow.get(note.pitch);
    if (rowIdx === undefined) return note;
    const nextPitch = rows[rowIdx + clampedDeltaRow].pitch;
    return {
      ...note,
      pitch: nextPitch,
      startBeat: Math.max(0, roundBeat(note.startBeat + clampedDeltaBeat)),
      label: labelForPitch(nextPitch, isDrum),
    };
  });
}

export function resizeSelectedNotes(
  notes: TrackNote[],
  selectedIds: ReadonlySet<string>,
  edge: "left" | "right",
  deltaBeat: number,
  division: SnapDivision,
  bypassSnap: boolean,
  visiblePitches?: ReadonlySet<number>
): TrackNote[] {
  if (selectedIds.size === 0) return notes;

  let minStartBeat = Infinity;
  let minDuration = Infinity;
  let count = 0;
  for (const note of notes) {
    if (!selectedIds.has(note.id)) continue;
    if (visiblePitches && !visiblePitches.has(note.pitch)) continue;
    count++;
    if (note.startBeat < minStartBeat) minStartBeat = note.startBeat;
    const dur = Math.max(MIN_NOTE_DURATION_BEATS, note.durationBeats);
    if (dur < minDuration) minDuration = dur;
  }
  if (count === 0) return notes;

  const step = bypassSnap ? null : snapDivisionToBeats(division);
  const rawDelta = step !== null ? Math.round(deltaBeat / step) * step : deltaBeat;

  if (edge === "right") {
    const clampedDelta = Math.max(MIN_NOTE_DURATION_BEATS - minDuration, rawDelta);
    if (Math.abs(clampedDelta) < EPSILON) return notes;
    return notes.map((note) => {
      if (!selectedIds.has(note.id)) return note;
      if (visiblePitches && !visiblePitches.has(note.pitch)) return note;
      const baseDur = Math.max(MIN_NOTE_DURATION_BEATS, note.durationBeats);
      return {
        ...note,
        durationBeats: Math.max(
          MIN_NOTE_DURATION_BEATS,
          roundBeat(baseDur + clampedDelta)
        ),
      };
    });
  }

  // Left-edge resize shifts startBeat by +delta and durationBeats by -delta
  const minDelta = -minStartBeat;
  const maxDelta = minDuration - MIN_NOTE_DURATION_BEATS;
  const clampedDelta = Math.max(minDelta, Math.min(maxDelta, rawDelta));
  if (Math.abs(clampedDelta) < EPSILON) return notes;

  return notes.map((note) => {
    if (!selectedIds.has(note.id)) return note;
    if (visiblePitches && !visiblePitches.has(note.pitch)) return note;
    const baseDur = Math.max(MIN_NOTE_DURATION_BEATS, note.durationBeats);
    return {
      ...note,
      startBeat: Math.max(0, roundBeat(note.startBeat + clampedDelta)),
      durationBeats: Math.max(
        MIN_NOTE_DURATION_BEATS,
        roundBeat(baseDur - clampedDelta)
      ),
    };
  });
}

export function sliceNotesAtBeat(
  notes: TrackNote[],
  cutBeat: number,
  targetNoteIds: ReadonlySet<string> | null,
  makeId: () => string
): { nextNotes: TrackNote[]; slicedCount: number } {
  if (!Number.isFinite(cutBeat) || cutBeat < 0) {
    return { nextNotes: notes, slicedCount: 0 };
  }

  let slicedCount = 0;
  const nextNotes: TrackNote[] = [];

  for (const note of notes) {
    const targeted =
      targetNoteIds === null || targetNoteIds.size === 0 || targetNoteIds.has(note.id);
    if (!targeted) {
      nextNotes.push(note);
      continue;
    }

    const dur = Math.max(MIN_NOTE_DURATION_BEATS, note.durationBeats);
    const snappedCut = Math.max(0, roundBeat(cutBeat));
    const leftDur = roundBeat(snappedCut - note.startBeat);
    const rightDur = roundBeat(note.startBeat + dur - snappedCut);

    if (
      leftDur >= MIN_NOTE_DURATION_BEATS - EPSILON &&
      rightDur >= MIN_NOTE_DURATION_BEATS - EPSILON
    ) {
      nextNotes.push({
        ...note,
        durationBeats: Math.max(MIN_NOTE_DURATION_BEATS, leftDur),
      });
      nextNotes.push({
        ...note,
        id: makeId(),
        startBeat: snappedCut,
        durationBeats: Math.max(MIN_NOTE_DURATION_BEATS, rightDur),
      });
      slicedCount++;
    } else {
      nextNotes.push(note);
    }
  }

  return {
    nextNotes: slicedCount > 0 ? nextNotes : notes,
    slicedCount,
  };
}

export function quantizeNotes(
  notes: TrackNote[],
  selectedIds: ReadonlySet<string>,
  division: SnapDivision,
  strength: QuantizeStrength,
  visiblePitches?: ReadonlySet<number>
): TrackNote[] {
  if (notes.length === 0) return notes;
  const effectiveDivision: SnapDivision = division === "off" ? "1/16" : division;
  const hasSelection = selectedIds.size > 0;
  let changed = false;

  const next = notes.map((note) => {
    if (visiblePitches && !visiblePitches.has(note.pitch)) return note;
    if (hasSelection && !selectedIds.has(note.id)) return note;
    const targetBeat = snapBeatToGrid(note.startBeat, effectiveDivision, false);
    const nextStart = Math.max(
      0,
      roundBeat(note.startBeat + (targetBeat - note.startBeat) * strength)
    );
    if (Math.abs(nextStart - note.startBeat) < EPSILON) return note;
    changed = true;
    return { ...note, startBeat: nextStart };
  });

  return changed ? next : notes;
}

export function transposeSelectedNotes(
  notes: TrackNote[],
  selectedIds: ReadonlySet<string>,
  steps: number,
  rows: PitchRow[],
  foldToScale: boolean,
  isDrum: boolean,
  visiblePitches?: ReadonlySet<number>
): TrackNote[] {
  if (steps === 0 || selectedIds.size === 0) return notes;

  if ((isDrum || foldToScale) && rows.length > 0) {
    // Rows are top-to-bottom (index 0 = top row), so +steps moves up to a lower row index
    const pitchToRow = new Map<number, number>();
    for (let i = 0; i < rows.length; i++) {
      pitchToRow.set(rows[i].pitch, i);
    }
    let minRowIdx = Infinity;
    let maxRowIdx = -Infinity;
    let visibleCount = 0;
    for (const note of notes) {
      if (!selectedIds.has(note.id)) continue;
      const idx = pitchToRow.get(note.pitch);
      if (idx === undefined) continue;
      visibleCount++;
      if (idx < minRowIdx) minRowIdx = idx;
      if (idx > maxRowIdx) maxRowIdx = idx;
    }
    if (visibleCount === 0) return notes;
    const deltaRow = Math.max(
      -minRowIdx,
      Math.min(rows.length - 1 - maxRowIdx, -Math.round(steps))
    );
    if (deltaRow === 0) return notes;

    return notes.map((note) => {
      if (!selectedIds.has(note.id)) return note;
      const idx = pitchToRow.get(note.pitch);
      if (idx === undefined) return note;
      const nextPitch = rows[idx + deltaRow].pitch;
      return {
        ...note,
        pitch: nextPitch,
        label: labelForPitch(nextPitch, isDrum),
      };
    });
  }

  let minPitch = Infinity;
  let maxPitch = -Infinity;
  let count = 0;
  for (const note of notes) {
    if (!selectedIds.has(note.id)) continue;
    if (visiblePitches && !visiblePitches.has(note.pitch)) continue;
    count++;
    if (note.pitch < minPitch) minPitch = note.pitch;
    if (note.pitch > maxPitch) maxPitch = note.pitch;
  }
  if (count === 0) return notes;

  const deltaPitch = Math.max(
    -minPitch,
    Math.min(127 - maxPitch, Math.round(steps))
  );
  if (deltaPitch === 0) return notes;

  return notes.map((note) => {
    if (!selectedIds.has(note.id)) return note;
    if (visiblePitches && !visiblePitches.has(note.pitch)) return note;
    const nextPitch = note.pitch + deltaPitch;
    return {
      ...note,
      pitch: nextPitch,
      label: labelForPitch(nextPitch, isDrum),
    };
  });
}

export function copyNotesToClipboard(
  notes: TrackNote[],
  selectedIds: ReadonlySet<string>,
  visiblePitches?: ReadonlySet<number>
): PianoRollClipboard | null {
  if (selectedIds.size === 0) return null;
  const selected = notes.filter(
    (n) => selectedIds.has(n.id) && (!visiblePitches || visiblePitches.has(n.pitch))
  );
  if (selected.length === 0) return null;

  let minStart = Infinity;
  for (const n of selected) {
    if (n.startBeat < minStart) minStart = n.startBeat;
  }

  return {
    notes: selected.map((n) => ({
      pitch: n.pitch,
      offsetBeat: roundBeat(n.startBeat - minStart),
      durationBeats: Math.max(MIN_NOTE_DURATION_BEATS, n.durationBeats),
      velocity: n.velocity,
    })),
  };
}

export function pasteNotesFromClipboard(
  clipboard: PianoRollClipboard,
  pasteBeat: number,
  isDrum: boolean,
  makeId: () => string
): TrackNote[] {
  const baseBeat = Math.max(0, Number.isFinite(pasteBeat) ? pasteBeat : 0);
  return clipboard.notes.map((item) => ({
    id: makeId(),
    pitch: Math.max(0, Math.min(127, Math.round(item.pitch))),
    startBeat: Math.max(0, roundBeat(baseBeat + item.offsetBeat)),
    durationBeats: Math.max(MIN_NOTE_DURATION_BEATS, roundBeat(item.durationBeats)),
    velocity: Math.max(1, Math.min(127, Math.round(item.velocity))),
    label: labelForPitch(item.pitch, isDrum),
  }));
}

export function duplicateSelectedNotes(
  notes: TrackNote[],
  selectedIds: ReadonlySet<string>,
  isDrum: boolean,
  makeId: () => string,
  visiblePitches?: ReadonlySet<number>
): { nextNotes: TrackNote[]; duplicatedIds: string[] } {
  const clipboard = copyNotesToClipboard(notes, selectedIds, visiblePitches);
  if (!clipboard) return { nextNotes: notes, duplicatedIds: [] };

  let maxEnd = 0;
  for (const note of notes) {
    if (!selectedIds.has(note.id)) continue;
    if (visiblePitches && !visiblePitches.has(note.pitch)) continue;
    const end = note.startBeat + Math.max(MIN_NOTE_DURATION_BEATS, note.durationBeats);
    if (end > maxEnd) maxEnd = end;
  }

  const pasted = pasteNotesFromClipboard(clipboard, maxEnd, isDrum, makeId);
  return {
    nextNotes: [...notes, ...pasted],
    duplicatedIds: pasted.map((n) => n.id),
  };
}

export function applyVelocitySweep(
  notes: TrackNote[],
  selectedIds: ReadonlySet<string>,
  prevBeat: number,
  currBeat: number,
  velocity: number,
  hitWindowBeats: number,
  visiblePitches?: ReadonlySet<number>
): { nextNotes: TrackNote[]; changedIds: string[] } {
  if (notes.length === 0) return { nextNotes: notes, changedIds: [] };

  const clampedVel = Math.max(1, Math.min(127, Math.round(velocity)));
  const minBeat = Math.min(prevBeat, currBeat) - Math.max(0, hitWindowBeats);
  const maxBeat = Math.max(prevBeat, currBeat) + Math.max(0, hitWindowBeats);

  const inRangeIds = new Set<string>();
  let hitsSelected = false;
  for (const note of notes) {
    if (visiblePitches && !visiblePitches.has(note.pitch)) continue;
    if (note.startBeat >= minBeat && note.startBeat <= maxBeat) {
      inRangeIds.add(note.id);
      if (selectedIds.has(note.id)) {
        hitsSelected = true;
      }
    }
  }

  if (inRangeIds.size === 0) {
    return { nextNotes: notes, changedIds: [] };
  }

  const restrictToSelection = selectedIds.size > 0 && hitsSelected;
  const changedIds: string[] = [];
  const nextNotes = notes.map((note) => {
    if (!inRangeIds.has(note.id)) return note;
    if (restrictToSelection && !selectedIds.has(note.id)) return note;
    if (note.velocity === clampedVel) return note;
    changedIds.push(note.id);
    return { ...note, velocity: clampedVel };
  });

  return {
    nextNotes: changedIds.length > 0 ? nextNotes : notes,
    changedIds,
  };
}

export function filterVisibleNoteIds(
  notes: TrackNote[],
  ids: ReadonlyArray<string>,
  visiblePitches?: ReadonlySet<number>
): string[] {
  if (!visiblePitches) return [...ids];
  const idSet = new Set(ids);
  const visible: string[] = [];
  for (const note of notes) {
    if (idSet.has(note.id) && visiblePitches.has(note.pitch)) {
      visible.push(note.id);
    }
  }
  return visible;
}

export function computeCanvasViewportSize(
  scrollerWidth: number,
  scrollerHeight: number,
  sidebarWidth: number,
  totalGridWidth: number,
  totalRowsHeight: number
): { width: number; height: number } {
  const availW = Math.max(1, scrollerWidth - sidebarWidth);
  const availH = Math.max(1, scrollerHeight);
  return {
    width: Math.max(1, Math.min(totalGridWidth, availW)),
    height: Math.max(1, Math.min(totalRowsHeight, availH)),
  };
}

export function shouldApplyFocusScroll(
  requestSeq: number | null,
  lastHandledSeq: number | null,
  trackChanged: boolean
): boolean {
  if (trackChanged) return true;
  return requestSeq !== null && requestSeq !== lastHandledSeq;
}

export function resolveSliceHit(
  notes: TrackNote[],
  rawBeat: number,
  rowIndex: number,
  rows: PitchRow[],
  zoomX: number,
  division: SnapDivision,
  bypassSnap: boolean
): { cutBeat: number; hit: NoteHitResult | null } {
  const cutBeat = snapBeatToGrid(rawBeat, division, bypassSnap);
  const hit = hitTestNote(notes, cutBeat, rowIndex, rows, zoomX);
  return { cutBeat, hit };
}

export function computeDefaultScrollRowIndex(
  notes: TrackNote[],
  rows: PitchRow[],
  defaultOctave: number
): number {
  if (rows.length === 0) return 0;

  let targetPitch: number;
  if (notes.length > 0) {
    const sorted = notes.map((n) => n.pitch).sort((a, b) => a - b);
    targetPitch = sorted[Math.floor(sorted.length / 2)];
  } else {
    targetPitch = Math.max(0, Math.min(127, (defaultOctave + 1) * 12));
  }

  let bestIdx = 0;
  let bestDist = Infinity;
  for (let i = 0; i < rows.length; i++) {
    const dist = Math.abs(rows[i].pitch - targetPitch);
    if (dist < bestDist) {
      bestDist = dist;
      bestIdx = i;
    }
  }
  return bestIdx;
}
