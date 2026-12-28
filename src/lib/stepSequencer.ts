import type { TrackNote } from "../types/daw";
import { DRUM_PADS, drumNoteToLabel } from "./instruments";

export const STEP_BEATS = 0.25;
export const STEPS_PER_BAR = 16;
export const MAX_SWING_PERCENT = 60;
export const DEFAULT_STEP_VELOCITY = 104;
export const ACCENT_STEP_VELOCITY = 127;
export const GHOST_STEP_VELOCITY = 55;

export type PatternBars = 1 | 2;
export type QuickFillInterval = 2 | 4 | 8;
export type StarterDrumPatternId =
  | "boom-bap"
  | "trap"
  | "four-on-the-floor"
  | "rock-groove";

export interface StepSequencerRow {
  pitch: number;
  label: string;
  shortLabel: string;
  accent: string;
  isCore: boolean;
}

export interface DrumPitchMixState {
  mutedDrumPitches?: number[];
  soloDrumPitches?: number[];
}

export const CORE_DRUM_ROWS: readonly StepSequencerRow[] = [
  { pitch: 36, label: "Kick", shortLabel: "KICK", accent: "#F59E0B", isCore: true },
  { pitch: 38, label: "Snare", shortLabel: "SNR", accent: "#FB923C", isCore: true },
  { pitch: 39, label: "Clap", shortLabel: "CLAP", accent: "#F97316", isCore: true },
  { pitch: 42, label: "Closed Hat", shortLabel: "CHH", accent: "#FBBF24", isCore: true },
  { pitch: 46, label: "Open Hat", shortLabel: "OHH", accent: "#FCD34D", isCore: true },
  { pitch: 50, label: "High Tom", shortLabel: "HTOM", accent: "#EA580C", isCore: true },
  { pitch: 47, label: "Mid Tom", shortLabel: "MTOM", accent: "#D97706", isCore: true },
  { pitch: 45, label: "Low Tom", shortLabel: "LTOM", accent: "#B45309", isCore: true },
  { pitch: 49, label: "Crash", shortLabel: "CRSH", accent: "#FDE68A", isCore: true },
  { pitch: 51, label: "Ride", shortLabel: "RIDE", accent: "#38BDF8", isCore: true },
];

export const STARTER_DRUM_PATTERNS: ReadonlyArray<{
  id: StarterDrumPatternId;
  name: string;
  subtitle: string;
}> = [
  {
    id: "boom-bap",
    name: "Boom-Bap",
    subtitle: "Classic hip-hop groove with ghost snares",
  },
  {
    id: "trap",
    name: "Trap",
    subtitle: "Half-time clap/snare with rolling hi-hats",
  },
  {
    id: "four-on-the-floor",
    name: "Four-on-the-Floor",
    subtitle: "Driving house/pop kick & off-beat hats",
  },
  {
    id: "rock-groove",
    name: "Rock Groove",
    subtitle: "Punchy 8th-note beat with Bar 2 tom fill",
  },
];

const CORE_ROW_BY_PITCH = new Map<number, StepSequencerRow>(
  CORE_DRUM_ROWS.map((row) => [row.pitch, row])
);
const PAD_BY_PITCH = new Map(DRUM_PADS.map((pad) => [pad.midi, pad]));

function roundBeat(value: number): number {
  return Math.round(value * 1_000_000) / 1_000_000;
}

function clampSwing(swingPercent: number): number {
  if (!Number.isFinite(swingPercent)) return 0;
  return Math.max(0, Math.min(MAX_SWING_PERCENT, Math.round(swingPercent)));
}

function clampVelocity(velocity: number): number {
  if (!Number.isFinite(velocity)) return DEFAULT_STEP_VELOCITY;
  return Math.max(1, Math.min(127, Math.round(velocity)));
}

function sortNotes(notes: TrackNote[]): TrackNote[] {
  return [...notes].sort(
    (a, b) => a.startBeat - b.startBeat || a.pitch - b.pitch || a.id.localeCompare(b.id)
  );
}

export function drumStepLabel(pitch: number): string {
  const core = CORE_ROW_BY_PITCH.get(pitch);
  if (core) return core.label;
  const pad = PAD_BY_PITCH.get(pitch);
  if (pad) return pad.label;
  return drumNoteToLabel(pitch);
}

export function buildStepSequencerRows(notes: TrackNote[]): StepSequencerRow[] {
  const rows: StepSequencerRow[] = [...CORE_DRUM_ROWS];
  const seen = new Set<number>(CORE_DRUM_ROWS.map((r) => r.pitch));
  const extraPitches: number[] = [];

  for (const note of notes) {
    const pitch = Math.max(0, Math.min(127, Math.round(note.pitch)));
    if (!seen.has(pitch)) {
      seen.add(pitch);
      extraPitches.push(pitch);
    }
  }

  extraPitches.sort((a, b) => a - b);
  for (const pitch of extraPitches) {
    const pad = PAD_BY_PITCH.get(pitch);
    const label = drumStepLabel(pitch);
    const shortLabel = pad
      ? pad.shortLabel
      : label
          .replace(/[^A-Za-z0-9]/g, "")
          .slice(0, 4)
          .toUpperCase() || `P${pitch}`;
    rows.push({
      pitch,
      label,
      shortLabel,
      accent: pad?.accent ?? "#94A3B8",
      isCore: false,
    });
  }

  return rows;
}

/**
 * Computes swing delay in beats for a 0-based 16th-note step index.
 * Odd 0-based steps (1-based steps 2, 4, 6, ..., 16) are delayed by
 * `(swingPercent / 100) * (1 / 6)` beats:
 *   - 0%  -> 0 beats (straight 16ths)
 *   - 50% -> +1/12 beat (exact triplet 16th shuffle)
 *   - 60% -> +0.10 beat (strictly < 0.125 half-step so `beatToStepIndex` roundtrips uniquely)
 */
export function swingOffsetBeats(stepIndex: number, swingPercent: number): number {
  const clamped = clampSwing(swingPercent);
  if (clamped === 0) return 0;
  return Math.abs(stepIndex) % 2 === 1 ? roundBeat((clamped / 100) * (1 / 6)) : 0;
}

export function stepToBeat(stepIndex: number, swingPercent: number): number {
  const safeStep = Math.max(0, Math.floor(stepIndex));
  return roundBeat(safeStep * STEP_BEATS + swingOffsetBeats(safeStep, swingPercent));
}

export function beatToStepIndex(beat: number): number {
  if (!Number.isFinite(beat) || beat <= 0) return 0;
  return Math.max(0, Math.round(beat / STEP_BEATS));
}

function isStepInPatternWindow(startBeat: number, patternBars: PatternBars): boolean {
  if (!Number.isFinite(startBeat) || startBeat < -1e-6) return false;
  const step = beatToStepIndex(startBeat);
  return step >= 0 && step < patternBars * STEPS_PER_BAR;
}

export function detectPatternSwingPercent(
  notes: TrackNote[],
  patternBars: PatternBars
): number {
  const offsets: number[] = [];
  for (const note of notes) {
    if (!isStepInPatternWindow(note.startBeat, patternBars)) continue;
    const step = beatToStepIndex(note.startBeat);
    if (step % 2 !== 1) continue;
    const straightBeat = step * STEP_BEATS;
    const delta = note.startBeat - straightBeat;
    if (delta > 0.002 && delta <= 0.115) {
      offsets.push(delta);
    }
  }
  if (offsets.length === 0) return 0;
  offsets.sort((a, b) => a - b);
  const medianDelta = offsets[Math.floor(offsets.length / 2)];
  return clampSwing(medianDelta * 600);
}

export function indexBarStepNotes(
  notes: TrackNote[],
  barIndex: 0 | 1
): Map<string, TrackNote> {
  const startStep = barIndex * STEPS_PER_BAR;
  const endStep = startStep + STEPS_PER_BAR;
  const map = new Map<string, TrackNote>();

  for (const note of notes) {
    if (!Number.isFinite(note.startBeat) || note.startBeat < -1e-6) continue;
    const globalStep = beatToStepIndex(note.startBeat);
    if (globalStep < startStep || globalStep >= endStep) continue;
    const stepInBar = globalStep - startStep;
    const key = `${note.pitch}:${stepInBar}`;
    const existing = map.get(key);
    if (!existing || note.velocity > existing.velocity) {
      map.set(key, note);
    }
  }

  return map;
}

export function setStepActive(
  notes: TrackNote[],
  pitch: number,
  globalStep: number,
  active: boolean,
  options: {
    swingPercent: number;
    velocity?: number;
    updateVelocityIfPresent?: boolean;
    makeId: () => string;
  }
): TrackNote[] {
  const safeStep = Math.max(0, Math.floor(globalStep));
  const matching = notes.filter(
    (n) => n.pitch === pitch && n.startBeat >= -1e-6 && beatToStepIndex(n.startBeat) === safeStep
  );

  if (!active) {
    if (matching.length === 0) return notes;
    return notes.filter(
      (n) =>
        !(n.pitch === pitch && n.startBeat >= -1e-6 && beatToStepIndex(n.startBeat) === safeStep)
    );
  }

  const nextVelocity = clampVelocity(options.velocity ?? DEFAULT_STEP_VELOCITY);
  if (matching.length > 0) {
    if (!options.updateVelocityIfPresent) return notes;
    return notes.map((n) =>
      n.pitch === pitch && n.startBeat >= -1e-6 && beatToStepIndex(n.startBeat) === safeStep
        ? { ...n, velocity: nextVelocity }
        : n
    );
  }

  const added: TrackNote = {
    id: options.makeId(),
    pitch,
    startBeat: stepToBeat(safeStep, options.swingPercent),
    durationBeats: STEP_BEATS,
    velocity: nextVelocity,
    label: drumStepLabel(pitch),
  };

  return sortNotes([...notes, added]);
}

export function cycleStepVelocity(
  notes: TrackNote[],
  pitch: number,
  globalStep: number,
  options: { swingPercent: number; makeId: () => string }
): { nextNotes: TrackNote[]; velocity: number } {
  const safeStep = Math.max(0, Math.floor(globalStep));
  const existing = notes.find(
    (n) => n.pitch === pitch && n.startBeat >= -1e-6 && beatToStepIndex(n.startBeat) === safeStep
  );

  if (!existing) {
    return {
      nextNotes: setStepActive(notes, pitch, safeStep, true, {
        swingPercent: options.swingPercent,
        velocity: ACCENT_STEP_VELOCITY,
        makeId: options.makeId,
      }),
      velocity: ACCENT_STEP_VELOCITY,
    };
  }

  let nextVelocity: number;
  if (existing.velocity >= 115) {
    nextVelocity = GHOST_STEP_VELOCITY;
  } else if (existing.velocity <= 70) {
    nextVelocity = 100;
  } else {
    nextVelocity = ACCENT_STEP_VELOCITY;
  }

  return {
    nextNotes: setStepVelocity(notes, pitch, safeStep, nextVelocity),
    velocity: nextVelocity,
  };
}

export function setStepVelocity(
  notes: TrackNote[],
  pitch: number,
  globalStep: number,
  velocity: number
): TrackNote[] {
  const safeStep = Math.max(0, Math.floor(globalStep));
  const clamped = clampVelocity(velocity);
  let changed = false;

  const next = notes.map((n) => {
    if (n.pitch === pitch && n.startBeat >= -1e-6 && beatToStepIndex(n.startBeat) === safeStep) {
      if (n.velocity !== clamped) {
        changed = true;
        return { ...n, velocity: clamped };
      }
    }
    return n;
  });

  return changed ? next : notes;
}

export function applyRowQuickFill(
  notes: TrackNote[],
  pitch: number,
  interval: QuickFillInterval,
  patternBars: PatternBars,
  swingPercent: number,
  makeId: () => string
): TrackNote[] {
  const preserved = notes.filter(
    (n) => !(n.pitch === pitch && isStepInPatternWindow(n.startBeat, patternBars))
  );
  const totalSteps = patternBars * STEPS_PER_BAR;
  const label = drumStepLabel(pitch);
  const added: TrackNote[] = [];

  for (let step = 0; step < totalSteps; step += interval) {
    // Subtle groove accenting: downbeats slightly stronger than off-beats
    const velocity = step % 4 === 0 ? 108 : 88;
    added.push({
      id: makeId(),
      pitch,
      startBeat: stepToBeat(step, swingPercent),
      durationBeats: STEP_BEATS,
      velocity,
      label,
    });
  }

  return sortNotes([...preserved, ...added]);
}

export function clearRowInPattern(
  notes: TrackNote[],
  pitch: number,
  patternBars: PatternBars
): TrackNote[] {
  return notes.filter(
    (n) => !(n.pitch === pitch && isStepInPatternWindow(n.startBeat, patternBars))
  );
}

export function clearPatternNotes(
  notes: TrackNote[],
  patternBars: PatternBars
): TrackNote[] {
  return notes.filter((n) => !isStepInPatternWindow(n.startBeat, patternBars));
}

export function duplicateBarOneToBarTwo(
  notes: TrackNote[],
  makeId: () => string
): TrackNote[] {
  const bar1Notes: TrackNote[] = [];
  const keptNotes: TrackNote[] = [];

  for (const note of notes) {
    if (note.startBeat >= -1e-6) {
      const step = beatToStepIndex(note.startBeat);
      if (step >= 0 && step < STEPS_PER_BAR) {
        bar1Notes.push(note);
        keptNotes.push(note);
        continue;
      }
      if (step >= STEPS_PER_BAR && step < STEPS_PER_BAR * 2) {
        // Replaced by duplicated Bar 1 notes
        continue;
      }
    }
    keptNotes.push(note);
  }

  const duplicated: TrackNote[] = bar1Notes.map((note) => ({
    ...note,
    id: makeId(),
    startBeat: roundBeat(note.startBeat + 4),
  }));

  return sortNotes([...keptNotes, ...duplicated]);
}

export function applyPatternSwing(
  notes: TrackNote[],
  patternBars: PatternBars,
  swingPercent: number
): TrackNote[] {
  const clamped = clampSwing(swingPercent);
  let changed = false;

  const next = notes.map((note) => {
    if (!isStepInPatternWindow(note.startBeat, patternBars)) return note;
    const step = beatToStepIndex(note.startBeat);
    if (step % 2 !== 1) return note;
    const targetBeat = stepToBeat(step, clamped);
    if (Math.abs(note.startBeat - targetBeat) < 1e-6) return note;
    changed = true;
    return { ...note, startBeat: targetBeat };
  });

  return changed ? sortNotes(next) : notes;
}

interface PatternHitSpec {
  pitch: number;
  step: number;
  velocity: number;
}

const STARTER_PATTERN_SPECS: Record<StarterDrumPatternId, PatternHitSpec[]> = {
  "boom-bap": [
    // Bar 1
    { pitch: 36, step: 0, velocity: 122 },
    { pitch: 36, step: 7, velocity: 102 },
    { pitch: 36, step: 10, velocity: 116 },
    { pitch: 38, step: 4, velocity: 118 },
    { pitch: 38, step: 9, velocity: 56 },
    { pitch: 38, step: 12, velocity: 120 },
    { pitch: 38, step: 15, velocity: 52 },
    { pitch: 42, step: 0, velocity: 98 },
    { pitch: 42, step: 2, velocity: 78 },
    { pitch: 42, step: 4, velocity: 96 },
    { pitch: 42, step: 6, velocity: 76 },
    { pitch: 42, step: 8, velocity: 98 },
    { pitch: 42, step: 10, velocity: 78 },
    { pitch: 42, step: 12, velocity: 96 },
    { pitch: 46, step: 14, velocity: 84 },
    // Bar 2
    { pitch: 36, step: 16, velocity: 122 },
    { pitch: 36, step: 23, velocity: 104 },
    { pitch: 36, step: 26, velocity: 116 },
    { pitch: 36, step: 30, velocity: 96 },
    { pitch: 38, step: 20, velocity: 118 },
    { pitch: 38, step: 25, velocity: 56 },
    { pitch: 38, step: 28, velocity: 122 },
    { pitch: 42, step: 16, velocity: 98 },
    { pitch: 42, step: 18, velocity: 78 },
    { pitch: 42, step: 20, velocity: 96 },
    { pitch: 42, step: 22, velocity: 76 },
    { pitch: 42, step: 24, velocity: 98 },
    { pitch: 42, step: 26, velocity: 78 },
    { pitch: 42, step: 28, velocity: 96 },
    { pitch: 46, step: 30, velocity: 88 },
  ],
  trap: [
    // Bar 1 (half-time snare/clap on beat 3 = step 8)
    { pitch: 49, step: 0, velocity: 96 },
    { pitch: 36, step: 0, velocity: 124 },
    { pitch: 36, step: 6, velocity: 108 },
    { pitch: 36, step: 10, velocity: 118 },
    { pitch: 38, step: 8, velocity: 122 },
    { pitch: 39, step: 8, velocity: 112 },
    { pitch: 46, step: 6, velocity: 86 },
    { pitch: 42, step: 0, velocity: 98 },
    { pitch: 42, step: 2, velocity: 80 },
    { pitch: 42, step: 4, velocity: 96 },
    { pitch: 42, step: 7, velocity: 74 },
    { pitch: 42, step: 8, velocity: 96 },
    { pitch: 42, step: 10, velocity: 82 },
    { pitch: 42, step: 12, velocity: 92 },
    { pitch: 42, step: 13, velocity: 76 },
    { pitch: 42, step: 14, velocity: 90 },
    { pitch: 42, step: 15, velocity: 106 },
    // Bar 2
    { pitch: 36, step: 16, velocity: 124 },
    { pitch: 36, step: 22, velocity: 108 },
    { pitch: 36, step: 26, velocity: 118 },
    { pitch: 36, step: 29, velocity: 104 },
    { pitch: 38, step: 24, velocity: 122 },
    { pitch: 39, step: 24, velocity: 112 },
    { pitch: 46, step: 22, velocity: 86 },
    { pitch: 42, step: 16, velocity: 98 },
    { pitch: 42, step: 18, velocity: 80 },
    { pitch: 42, step: 20, velocity: 96 },
    { pitch: 42, step: 23, velocity: 74 },
    { pitch: 42, step: 24, velocity: 96 },
    { pitch: 42, step: 26, velocity: 84 },
    { pitch: 42, step: 28, velocity: 86 },
    { pitch: 42, step: 29, velocity: 94 },
    { pitch: 42, step: 30, velocity: 102 },
    { pitch: 42, step: 31, velocity: 114 },
  ],
  "four-on-the-floor": [
    // Bar 1
    { pitch: 49, step: 0, velocity: 92 },
    { pitch: 36, step: 0, velocity: 124 },
    { pitch: 36, step: 4, velocity: 120 },
    { pitch: 36, step: 8, velocity: 122 },
    { pitch: 36, step: 12, velocity: 120 },
    { pitch: 38, step: 4, velocity: 104 },
    { pitch: 39, step: 4, velocity: 116 },
    { pitch: 38, step: 12, velocity: 104 },
    { pitch: 39, step: 12, velocity: 116 },
    { pitch: 46, step: 2, velocity: 94 },
    { pitch: 46, step: 6, velocity: 94 },
    { pitch: 46, step: 10, velocity: 94 },
    { pitch: 46, step: 14, velocity: 94 },
    { pitch: 42, step: 0, velocity: 72 },
    { pitch: 42, step: 3, velocity: 64 },
    { pitch: 42, step: 4, velocity: 72 },
    { pitch: 42, step: 7, velocity: 64 },
    { pitch: 42, step: 8, velocity: 72 },
    { pitch: 42, step: 11, velocity: 64 },
    { pitch: 42, step: 12, velocity: 72 },
    { pitch: 42, step: 15, velocity: 68 },
    // Bar 2
    { pitch: 36, step: 16, velocity: 124 },
    { pitch: 36, step: 20, velocity: 120 },
    { pitch: 36, step: 24, velocity: 122 },
    { pitch: 36, step: 28, velocity: 120 },
    { pitch: 38, step: 20, velocity: 104 },
    { pitch: 39, step: 20, velocity: 116 },
    { pitch: 38, step: 28, velocity: 104 },
    { pitch: 39, step: 28, velocity: 116 },
    { pitch: 39, step: 30, velocity: 88 },
    { pitch: 46, step: 18, velocity: 94 },
    { pitch: 46, step: 22, velocity: 94 },
    { pitch: 46, step: 26, velocity: 94 },
    { pitch: 46, step: 30, velocity: 98 },
    { pitch: 42, step: 16, velocity: 72 },
    { pitch: 42, step: 19, velocity: 64 },
    { pitch: 42, step: 20, velocity: 72 },
    { pitch: 42, step: 23, velocity: 64 },
    { pitch: 42, step: 24, velocity: 72 },
    { pitch: 42, step: 27, velocity: 64 },
    { pitch: 42, step: 28, velocity: 72 },
    { pitch: 42, step: 31, velocity: 74 },
  ],
  "rock-groove": [
    // Bar 1
    { pitch: 49, step: 0, velocity: 108 },
    { pitch: 36, step: 0, velocity: 122 },
    { pitch: 36, step: 8, velocity: 118 },
    { pitch: 36, step: 10, velocity: 110 },
    { pitch: 38, step: 4, velocity: 122 },
    { pitch: 38, step: 12, velocity: 124 },
    { pitch: 42, step: 0, velocity: 96 },
    { pitch: 42, step: 2, velocity: 82 },
    { pitch: 42, step: 4, velocity: 96 },
    { pitch: 42, step: 6, velocity: 82 },
    { pitch: 42, step: 8, velocity: 96 },
    { pitch: 42, step: 10, velocity: 82 },
    { pitch: 42, step: 12, velocity: 96 },
    { pitch: 42, step: 14, velocity: 86 },
    // Bar 2 (with classic tom fill at end)
    { pitch: 36, step: 16, velocity: 122 },
    { pitch: 36, step: 24, velocity: 118 },
    { pitch: 36, step: 26, velocity: 110 },
    { pitch: 38, step: 20, velocity: 122 },
    { pitch: 38, step: 28, velocity: 124 },
    { pitch: 42, step: 16, velocity: 96 },
    { pitch: 42, step: 18, velocity: 82 },
    { pitch: 42, step: 20, velocity: 96 },
    { pitch: 42, step: 22, velocity: 82 },
    { pitch: 42, step: 24, velocity: 96 },
    { pitch: 42, step: 26, velocity: 82 },
    { pitch: 50, step: 29, velocity: 110 },
    { pitch: 47, step: 30, velocity: 114 },
    { pitch: 45, step: 31, velocity: 120 },
  ],
};

export function applyStarterDrumPattern(
  notes: TrackNote[],
  patternId: StarterDrumPatternId,
  patternBars: PatternBars,
  swingPercent: number,
  makeId: () => string
): TrackNote[] {
  const preserved = clearPatternNotes(notes, patternBars);
  const maxStep = patternBars * STEPS_PER_BAR;
  const spec = STARTER_PATTERN_SPECS[patternId] ?? STARTER_PATTERN_SPECS["boom-bap"];

  const added: TrackNote[] = [];
  for (const hit of spec) {
    if (hit.step >= maxStep) continue;
    added.push({
      id: makeId(),
      pitch: hit.pitch,
      startBeat: stepToBeat(hit.step, swingPercent),
      durationBeats: STEP_BEATS,
      velocity: clampVelocity(hit.velocity),
      label: drumStepLabel(hit.pitch),
    });
  }

  return sortNotes([...preserved, ...added]);
}

export function isDrumPitchAudible(
  track: DrumPitchMixState,
  pitch: number
): boolean {
  const solos = track.soloDrumPitches;
  if (solos && solos.length > 0) {
    return solos.includes(pitch);
  }
  const mutes = track.mutedDrumPitches;
  if (mutes && mutes.length > 0) {
    return !mutes.includes(pitch);
  }
  return true;
}

export function togglePitchInList(
  list: number[] | undefined,
  pitch: number
): number[] {
  const current = list ?? [];
  if (current.includes(pitch)) {
    return current.filter((p) => p !== pitch);
  }
  return [...current, pitch].sort((a, b) => a - b);
}

export function isDrumTrackForPitchFilter(
  trackPreset: string,
  instrumentIsDrum: boolean
): boolean {
  return instrumentIsDrum || trackPreset === "drums";
}

export function resolveExternalSwingSync(
  notes: TrackNote[],
  patternBars: PatternBars,
  currentSwing: number,
  isExternalChange: boolean
): number {
  if (!isExternalChange) return currentSwing;
  const hasOddStep = notes.some((note) => {
    if (!isStepInPatternWindow(note.startBeat, patternBars)) return false;
    return beatToStepIndex(note.startBeat) % 2 === 1;
  });
  if (!hasOddStep) return currentSwing;
  return detectPatternSwingPercent(notes, patternBars);
}

export function resolveDrumDockSwitcherState(
  isInstrumentTrack: boolean,
  activeTab: string,
  drumDockView: "sequencer" | "pads"
): {
  sequencerPressed: boolean;
  padsPressed: boolean;
  padsDisabled: boolean;
} {
  if (!isInstrumentTrack) {
    return {
      sequencerPressed: activeTab === "instrument",
      padsPressed: false,
      padsDisabled: true,
    };
  }
  return {
    sequencerPressed: activeTab === "instrument" && drumDockView === "sequencer",
    padsPressed: activeTab === "instrument" && drumDockView === "pads",
    padsDisabled: false,
  };
}

export function resolvePlayheadStep(
  beat: number,
  isPlaying: boolean,
  barIndex: 0 | 1,
  patternBars: PatternBars
): { activeCol: number | null; activeBar: 0 | 1 | null } {
  if (!isPlaying || !Number.isFinite(beat) || beat < 0) {
    return { activeCol: null, activeBar: null };
  }
  const totalSteps = patternBars * STEPS_PER_BAR;
  const rawStep = Math.floor(beat / STEP_BEATS);
  const stepInPattern = ((rawStep % totalSteps) + totalSteps) % totalSteps;
  const activeBar: 0 | 1 = stepInPattern >= STEPS_PER_BAR ? 1 : 0;
  const colInBar = stepInPattern % STEPS_PER_BAR;

  return {
    activeCol: activeBar === barIndex ? colInBar : null,
    activeBar,
  };
}
