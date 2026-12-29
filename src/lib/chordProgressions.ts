import {
  midiToNoteName,
  parseMusicalKey,
  type ParsedMusicalKey,
} from "./instruments";
import type { TrackNote } from "../types/daw";

export type ChordRhythmStyle = "sustained" | "pumping" | "strummed";

export type ChordQuality =
  | "major"
  | "minor"
  | "maj7"
  | "min7"
  | "dom7"
  | "power5";

export interface ChordStepSpec {
  roman: string;
  /** Semitone offset from the project key's tonic (0..11). */
  semitoneOffset: number;
  quality: ChordQuality;
  /** Prefer flat root spelling (e.g. Bb5, Ab, Eb) when borrowed in neutral/sharp keys. */
  preferFlatSpelling?: boolean;
}

export interface ChordProgressionDef {
  id: string;
  name: string;
  vibeTag: string;
  majorRomanLabel: string;
  minorRomanLabel: string;
  majorSteps: ChordStepSpec[];
  minorSteps: ChordStepSpec[];
}

export interface ResolvedChord {
  roman: string;
  symbol: string;
  rootPitchClass: number;
  quality: ChordQuality;
  pitches: number[];
  isBorrowed: boolean;
}

export interface ResolvedProgression {
  id: string;
  name: string;
  vibeTag: string;
  romanLabel: string;
  keyLabel: string;
  isDefaultKey: boolean;
  hasBorrowedChords: boolean;
  chords: ResolvedChord[];
}

export interface ChordPreviewEvent {
  timeMs: number;
  durationMs: number;
  pitch: number;
  velocity: number;
  chordIndex: number;
}

const MIN_VOICING_MIDI = 48; // C3
const MAX_VOICING_MIDI = 72; // C5
const MIN_POWER_MIDI = 45; // A2 — lets I5 -> bVII5 step down -2 in C#/D/Eb without a +10 octave leap
const MAX_POWER_MIDI = 74; // D5
const TARGET_CENTER_MIDI = 60; // C4
const BEATS_PER_BAR = 4;
const STRUM_OFFSET_SECS = 0.025; // 25ms per voice

const QUALITY_INTERVALS: Record<ChordQuality, readonly number[]> = {
  major: [0, 4, 7],
  minor: [0, 3, 7],
  maj7: [0, 4, 7, 11],
  min7: [0, 3, 7, 10],
  dom7: [0, 4, 7, 10],
  power5: [0, 7, 12],
};

const QUALITY_SUFFIX: Record<ChordQuality, string> = {
  major: "",
  minor: "m",
  maj7: "maj7",
  min7: "m7",
  dom7: "7",
  power5: "5",
};

const SHARP_ROOTS = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
const FLAT_ROOTS = ["C", "Db", "D", "Eb", "E", "F", "Gb", "G", "Ab", "A", "Bb", "B"];

export const CHORD_RHYTHM_OPTIONS: ReadonlyArray<{
  id: ChordRhythmStyle;
  label: string;
  shortLabel: string;
  description: string;
}> = [
  {
    id: "sustained",
    label: "Sustained",
    shortLabel: "Sustained",
    description: "1 whole-note chord per bar",
  },
  {
    id: "pumping",
    label: "Pumping",
    shortLabel: "Pumping",
    description: "4 quarter-note hits per bar",
  },
  {
    id: "strummed",
    label: "Strummed",
    shortLabel: "Strummed",
    description: "Natural 25ms staggered strum with rising velocity",
  },
];

export const CHORD_PROGRESSIONS: readonly ChordProgressionDef[] = [
  {
    id: "pop-anthem",
    name: "Pop Anthem",
    vibeTag: "Uplifting",
    majorRomanLabel: "I – V – vi – IV",
    minorRomanLabel: "III – VII – i – VI",
    majorSteps: [
      { roman: "I", semitoneOffset: 0, quality: "major" },
      { roman: "V", semitoneOffset: 7, quality: "major" },
      { roman: "vi", semitoneOffset: 9, quality: "minor" },
      { roman: "IV", semitoneOffset: 5, quality: "major" },
    ],
    minorSteps: [
      { roman: "III", semitoneOffset: 3, quality: "major" },
      { roman: "VII", semitoneOffset: 10, quality: "major" },
      { roman: "i", semitoneOffset: 0, quality: "minor" },
      { roman: "VI", semitoneOffset: 8, quality: "major" },
    ],
  },
  {
    id: "lofi-chill",
    name: "Lo-Fi Chill (7ths)",
    vibeTag: "Warm & Jazzy",
    majorRomanLabel: "ii7 – V7 – Imaj7 – vi7",
    minorRomanLabel: "iv7 – VII7 – IIImaj7 – i7",
    majorSteps: [
      { roman: "ii7", semitoneOffset: 2, quality: "min7" },
      { roman: "V7", semitoneOffset: 7, quality: "dom7" },
      { roman: "Imaj7", semitoneOffset: 0, quality: "maj7" },
      { roman: "vi7", semitoneOffset: 9, quality: "min7" },
    ],
    minorSteps: [
      { roman: "iv7", semitoneOffset: 5, quality: "min7" },
      { roman: "VII7", semitoneOffset: 10, quality: "dom7" },
      { roman: "IIImaj7", semitoneOffset: 3, quality: "maj7" },
      { roman: "i7", semitoneOffset: 0, quality: "min7" },
    ],
  },
  {
    id: "dark-trap",
    name: "Dark Trap / Hip-Hop",
    vibeTag: "Moody",
    majorRomanLabel: "i – VI – III – VII",
    minorRomanLabel: "i – VI – III – VII",
    majorSteps: [
      { roman: "i", semitoneOffset: 0, quality: "minor" },
      { roman: "VI", semitoneOffset: 8, quality: "major", preferFlatSpelling: true },
      { roman: "III", semitoneOffset: 3, quality: "major", preferFlatSpelling: true },
      { roman: "VII", semitoneOffset: 10, quality: "major", preferFlatSpelling: true },
    ],
    minorSteps: [
      { roman: "i", semitoneOffset: 0, quality: "minor" },
      { roman: "VI", semitoneOffset: 8, quality: "major" },
      { roman: "III", semitoneOffset: 3, quality: "major" },
      { roman: "VII", semitoneOffset: 10, quality: "major" },
    ],
  },
  {
    id: "sad-emotional",
    name: "Sad / Emotional",
    vibeTag: "Cinematic",
    majorRomanLabel: "vi – IV – I – V",
    minorRomanLabel: "i – VI – iv – v",
    majorSteps: [
      { roman: "vi", semitoneOffset: 9, quality: "minor" },
      { roman: "IV", semitoneOffset: 5, quality: "major" },
      { roman: "I", semitoneOffset: 0, quality: "major" },
      { roman: "V", semitoneOffset: 7, quality: "major" },
    ],
    minorSteps: [
      { roman: "i", semitoneOffset: 0, quality: "minor" },
      { roman: "VI", semitoneOffset: 8, quality: "major" },
      { roman: "iv", semitoneOffset: 5, quality: "minor" },
      { roman: "v", semitoneOffset: 7, quality: "minor" },
    ],
  },
  {
    id: "rock-power",
    name: "Rock Power Chords",
    vibeTag: "Driving",
    majorRomanLabel: "I5 – bVII5 – IV5 – I5",
    minorRomanLabel: "i5 – VII5 – iv5 – i5",
    majorSteps: [
      { roman: "I5", semitoneOffset: 0, quality: "power5" },
      { roman: "bVII5", semitoneOffset: 10, quality: "power5", preferFlatSpelling: true },
      { roman: "IV5", semitoneOffset: 5, quality: "power5" },
      { roman: "I5", semitoneOffset: 0, quality: "power5" },
    ],
    minorSteps: [
      { roman: "i5", semitoneOffset: 0, quality: "power5" },
      { roman: "VII5", semitoneOffset: 10, quality: "power5" },
      { roman: "iv5", semitoneOffset: 5, quality: "power5" },
      { roman: "i5", semitoneOffset: 0, quality: "power5" },
    ],
  },
  {
    id: "rnb-neosoul",
    name: "R&B / Neo-Soul",
    vibeTag: "Lush 7ths",
    majorRomanLabel: "IVmaj7 – iii7 – ii7 – Imaj7",
    minorRomanLabel: "VImaj7 – v7 – iv7 – i7",
    majorSteps: [
      { roman: "IVmaj7", semitoneOffset: 5, quality: "maj7" },
      { roman: "iii7", semitoneOffset: 4, quality: "min7" },
      { roman: "ii7", semitoneOffset: 2, quality: "min7" },
      { roman: "Imaj7", semitoneOffset: 0, quality: "maj7" },
    ],
    minorSteps: [
      { roman: "VImaj7", semitoneOffset: 8, quality: "maj7" },
      { roman: "v7", semitoneOffset: 7, quality: "min7" },
      { roman: "iv7", semitoneOffset: 5, quality: "min7" },
      { roman: "i7", semitoneOffset: 0, quality: "min7" },
    ],
  },
];

const DEFAULT_PARSED_KEY: ParsedMusicalKey = parseMusicalKey("C Major")!;

export function resolveChordKey(
  musicalKey: string | null | undefined
): { parsed: ParsedMusicalKey; isDefault: boolean } {
  const parsed = parseMusicalKey(musicalKey);
  if (parsed) {
    return { parsed, isDefault: false };
  }
  return { parsed: DEFAULT_PARSED_KEY, isDefault: true };
}

function keyPrefersFlats(parsed: ParsedMusicalKey): boolean {
  if (parsed.rootName.includes("b")) return true;
  if (parsed.rootName.includes("#")) return false;
  if (parsed.mode === "major") {
    return parsed.rootPitchClass === 5; // F Major
  }
  // Natural minor flat keys: Dm (2), Gm (7), Cm (0), Fm (5)
  return (
    parsed.rootPitchClass === 0 ||
    parsed.rootPitchClass === 2 ||
    parsed.rootPitchClass === 5 ||
    parsed.rootPitchClass === 7
  );
}

export function formatChordSymbol(
  rootPitchClass: number,
  quality: ChordQuality,
  preferFlats: boolean
): string {
  const pc = ((rootPitchClass % 12) + 12) % 12;
  const root = preferFlats ? FLAT_ROOTS[pc] : SHARP_ROOTS[pc];
  return `${root}${QUALITY_SUFFIX[quality]}`;
}

function voicingCentroid(pitches: readonly number[]): number {
  return pitches.reduce((acc, p) => acc + p, 0) / pitches.length;
}

function generateCandidateVoicings(
  rootPitchClass: number,
  quality: ChordQuality
): number[][] {
  const pc = ((rootPitchClass % 12) + 12) % 12;
  const baseIntervals = QUALITY_INTERVALS[quality];
  const candidates: number[][] = [];
  const seen = new Set<string>();

  const pushIfInRange = (notes: number[], minMidi = MIN_VOICING_MIDI, maxMidi = MAX_VOICING_MIDI) => {
    const sorted = [...notes].sort((a, b) => a - b);
    if (sorted[0] < minMidi || sorted[sorted.length - 1] > maxMidi) {
      return;
    }
    const key = sorted.join(",");
    if (!seen.has(key)) {
      seen.add(key);
      candidates.push(sorted);
    }
  };

  if (quality === "power5") {
    for (let octave = 2; octave <= 5; octave += 1) {
      const rootMidi = octave * 12 + pc;
      pushIfInRange(
        baseIntervals.map((iv) => rootMidi + iv),
        MIN_POWER_MIDI,
        MAX_POWER_MIDI
      );
    }
    return candidates;
  }

  // Generate close-position inversions across octaves inside C3..C5 (48..72)
  const voiceCount = baseIntervals.length;
  for (let octave = 3; octave <= 5; octave += 1) {
    const rootMidi = octave * 12 + pc;
    const baseChord = baseIntervals.map((iv) => rootMidi + iv);
    for (let inv = 0; inv < voiceCount; inv += 1) {
      const rotated = baseChord.map((pitch, idx) =>
        idx < inv ? pitch + 12 : pitch
      );
      pushIfInRange(rotated);
      pushIfInRange(rotated.map((p) => p - 12));
    }
  }

  return candidates;
}

function voiceDistanceCost(prev: readonly number[], next: readonly number[]): number {
  let total = 0;
  if (prev.length === next.length) {
    for (let i = 0; i < prev.length; i += 1) {
      total += Math.abs(next[i] - prev[i]);
    }
  } else {
    for (const p of next) {
      let best = Infinity;
      for (const q of prev) {
        best = Math.min(best, Math.abs(p - q));
      }
      total += best;
    }
  }
  const centroidJump = Math.abs(voicingCentroid(next) - voicingCentroid(prev));
  return total + centroidJump * 0.6;
}

export function voiceLeadProgression(
  steps: ReadonlyArray<{ rootPitchClass: number; quality: ChordQuality }>
): number[][] {
  if (steps.length === 0) return [];

  const candidateSets = steps.map((step) =>
    generateCandidateVoicings(step.rootPitchClass, step.quality)
  );

  // Evaluate each valid starting voicing for Chord 1 and pick the smoothest overall path.
  const firstCandidates = candidateSets[0];
  let bestPath: number[][] = [];
  let bestScore = Infinity;

  for (const startVoicing of firstCandidates) {
    const path: number[][] = [startVoicing];
    // Slight preference for root-position start near C4 (60)
    const startIsRootPos = startVoicing[0] % 12 === ((steps[0].rootPitchClass % 12) + 12) % 12;
    let totalScore =
      Math.abs(voicingCentroid(startVoicing) - TARGET_CENTER_MIDI) * 0.35 +
      (startIsRootPos ? 0 : 1.5);

    for (let i = 1; i < candidateSets.length; i += 1) {
      const prev = path[i - 1];
      let chosen = candidateSets[i][0];
      let chosenCost = Infinity;
      for (const cand of candidateSets[i]) {
        const moveCost = voiceDistanceCost(prev, cand);
        const centerPenalty =
          Math.abs(voicingCentroid(cand) - TARGET_CENTER_MIDI) * 0.25;
        const cost = moveCost + centerPenalty;
        if (cost < chosenCost) {
          chosenCost = cost;
          chosen = cand;
        }
      }
      path.push(chosen);
      totalScore += chosenCost;
    }

    // Small loop-wrap bonus so Bar 4 flows back smoothly into Bar 1
    if (path.length > 1) {
      totalScore += voiceDistanceCost(path[path.length - 1], path[0]) * 0.25;
    }

    if (totalScore < bestScore) {
      bestScore = totalScore;
      bestPath = path;
    }
  }

  return bestPath;
}

export function resolveProgressionForKey(
  progression: ChordProgressionDef,
  musicalKey: string | null | undefined
): ResolvedProgression {
  const { parsed, isDefault } = resolveChordKey(musicalKey);
  const isMinor = parsed.mode === "minor";
  const steps = isMinor ? progression.minorSteps : progression.majorSteps;
  const romanLabel = isMinor
    ? progression.minorRomanLabel
    : progression.majorRomanLabel;
  const basePreferFlats = keyPrefersFlats(parsed);

  const chordInputs = steps.map((step) => ({
    rootPitchClass: (parsed.rootPitchClass + step.semitoneOffset) % 12,
    quality: step.quality,
  }));
  const voicings = voiceLeadProgression(chordInputs);

  let hasBorrowedChords = false;
  const chords: ResolvedChord[] = steps.map((step, idx) => {
    const rootPitchClass = chordInputs[idx].rootPitchClass;
    const pitches = voicings[idx] ?? [];
    const isBorrowed = pitches.some((p) => !parsed.scalePitchClasses.has(p % 12));
    if (isBorrowed) hasBorrowedChords = true;
    const preferFlats = Boolean(
      basePreferFlats || (step.preferFlatSpelling && !parsed.rootName.includes("#"))
    );
    return {
      roman: step.roman,
      symbol: formatChordSymbol(rootPitchClass, step.quality, preferFlats),
      rootPitchClass,
      quality: step.quality,
      pitches,
      isBorrowed,
    };
  });

  return {
    id: progression.id,
    name: progression.name,
    vibeTag: progression.vibeTag,
    romanLabel,
    keyLabel: parsed.label,
    isDefaultKey: isDefault,
    hasBorrowedChords,
    chords,
  };
}

export function resolveAllProgressionsForKey(
  musicalKey: string | null | undefined
): ResolvedProgression[] {
  return CHORD_PROGRESSIONS.map((prog) =>
    resolveProgressionForKey(prog, musicalKey)
  );
}

export function resolveChordInsertStartBeat(
  existingNoteCount: number,
  playheadBeat: number
): number {
  if (existingNoteCount <= 0) return 0;
  const safeBeat = Number.isFinite(playheadBeat) ? Math.max(0, playheadBeat) : 0;
  return Math.floor(safeBeat / BEATS_PER_BAR) * BEATS_PER_BAR;
}

function clampVelocity(value: number): number {
  return Math.max(1, Math.min(127, Math.round(value)));
}

export function buildChordProgressionNotes(options: {
  progression: ResolvedProgression;
  rhythmStyle: ChordRhythmStyle;
  startBeat: number;
  bpm: number;
  createId: () => string;
}): TrackNote[] {
  const { progression, rhythmStyle, startBeat, bpm, createId } = options;
  const safeStart = Math.max(0, Number.isFinite(startBeat) ? startBeat : 0);
  const safeBpm = Math.max(40, Math.min(240, Number.isFinite(bpm) ? bpm : 120));
  const notes: TrackNote[] = [];

  progression.chords.forEach((chord, barIndex) => {
    const barStart = safeStart + barIndex * BEATS_PER_BAR;

    if (rhythmStyle === "sustained") {
      chord.pitches.forEach((pitch, voiceIdx) => {
        notes.push({
          id: createId(),
          pitch,
          startBeat: barStart,
          durationBeats: BEATS_PER_BAR,
          velocity: clampVelocity(86 + voiceIdx * 2),
          label: midiToNoteName(pitch),
        });
      });
      return;
    }

    if (rhythmStyle === "pumping") {
      const beatVelocities = [96, 82, 90, 82];
      for (let beatOffset = 0; beatOffset < BEATS_PER_BAR; beatOffset += 1) {
        const hitVel = beatVelocities[beatOffset];
        for (const pitch of chord.pitches) {
          notes.push({
            id: createId(),
            pitch,
            startBeat: barStart + beatOffset,
            durationBeats: 0.75,
            velocity: clampVelocity(hitVel),
            label: midiToNoteName(pitch),
          });
        }
      }
      return;
    }

    // Strummed: ~25ms per voice stagger with gently rising velocities
    const rawStrumStepBeats = (STRUM_OFFSET_SECS * safeBpm) / 60;
    const maxStepForVoices =
      chord.pitches.length > 1
        ? 0.9 / (chord.pitches.length - 1)
        : rawStrumStepBeats;
    const strumStepBeats = Math.min(rawStrumStepBeats, maxStepForVoices, 0.12);

    chord.pitches.forEach((pitch, voiceIdx) => {
      const offset = Number((voiceIdx * strumStepBeats).toFixed(4));
      const noteStart = Number((barStart + offset).toFixed(4));
      const durationBeats = Number(
        Math.max(0.5, BEATS_PER_BAR - offset).toFixed(4)
      );
      notes.push({
        id: createId(),
        pitch,
        startBeat: noteStart,
        durationBeats,
        velocity: clampVelocity(74 + voiceIdx * 7),
        label: midiToNoteName(pitch),
      });
    });
  });

  return notes;
}

export function buildChordPreviewEvents(
  chords: readonly ResolvedChord[],
  rhythmStyle: ChordRhythmStyle,
  bpm: number
): {
  events: ChordPreviewEvent[];
  chordSlotMs: number;
  totalDurationMs: number;
} {
  const safeBpm = Math.max(40, Math.min(240, Number.isFinite(bpm) ? bpm : 120));
  // 2 beats per chord clamped into a crisp 700..1200ms preview slot
  const chordSlotMs = Math.max(
    700,
    Math.min(1200, Math.round((2 * 60_000) / safeBpm))
  );
  const events: ChordPreviewEvent[] = [];

  chords.forEach((chord, chordIndex) => {
    const slotStartMs = chordIndex * chordSlotMs;

    if (rhythmStyle === "sustained") {
      const holdMs = Math.round(chordSlotMs * 0.9);
      chord.pitches.forEach((pitch, voiceIdx) => {
        events.push({
          timeMs: slotStartMs,
          durationMs: holdMs,
          pitch,
          velocity: clampVelocity(86 + voiceIdx * 2),
          chordIndex,
        });
      });
      return;
    }

    if (rhythmStyle === "pumping") {
      const halfSlot = Math.round(chordSlotMs / 2);
      const pulseDur = Math.round(halfSlot * 0.72);
      const pulseVels = [96, 84];
      for (let pulse = 0; pulse < 2; pulse += 1) {
        const pulseStart = slotStartMs + pulse * halfSlot;
        for (const pitch of chord.pitches) {
          events.push({
            timeMs: pulseStart,
            durationMs: pulseDur,
            pitch,
            velocity: pulseVels[pulse],
            chordIndex,
          });
        }
      }
      return;
    }

    // Strummed: 25ms per voice stagger with gently rising velocity
    const strumStepMs = 25;
    const slotReleaseMs = slotStartMs + Math.round(chordSlotMs * 0.92);
    chord.pitches.forEach((pitch, voiceIdx) => {
      const startMs = slotStartMs + voiceIdx * strumStepMs;
      const durationMs = Math.max(120, slotReleaseMs - startMs);
      events.push({
        timeMs: startMs,
        durationMs,
        pitch,
        velocity: clampVelocity(74 + voiceIdx * 7),
        chordIndex,
      });
    });
  });

  const totalDurationMs = chords.length * chordSlotMs;
  return { events, chordSlotMs, totalDurationMs };
}

export interface ChordPreviewState {
  progressionId: string;
  chordIndex: number;
}

export interface ChordPreviewController {
  start: (options: {
    progression: ResolvedProgression;
    rhythmStyle: ChordRhythmStyle;
    bpm: number;
    channel: number;
    program: number;
    bank: number;
  }) => void;
  stop: () => void;
  isActive: () => boolean;
  getState: () => ChordPreviewState | null;
}

export function createChordPreviewController(sink: {
  noteOn: (
    channel: number,
    pitch: number,
    velocity: number,
    program: number,
    isDrum: boolean,
    bank: number
  ) => void;
  noteOff: (channel: number, pitch: number) => void;
  onStateChange?: (state: ChordPreviewState | null) => void;
  setTimeout?: (fn: () => void, delayMs: number) => number;
  clearTimeout?: (id: number) => void;
}): ChordPreviewController {
  const scheduleTimer =
    sink.setTimeout ?? ((fn: () => void, ms: number) => window.setTimeout(fn, ms));
  const cancelTimer =
    sink.clearTimeout ?? ((id: number) => window.clearTimeout(id));

  let timers: number[] = [];
  const activeVoices = new Map<
    string,
    { channel: number; pitch: number; token: number }
  >();
  let generation = 0;
  let voiceToken = 0;
  let currentState: ChordPreviewState | null = null;

  const setState = (next: ChordPreviewState | null) => {
    currentState = next;
    sink.onStateChange?.(next);
  };

  const stop = () => {
    generation += 1;
    for (const id of timers) {
      cancelTimer(id);
    }
    timers = [];
    for (const voice of activeVoices.values()) {
      sink.noteOff(voice.channel, voice.pitch);
    }
    activeVoices.clear();
    if (currentState !== null) {
      setState(null);
    }
  };

  const start: ChordPreviewController["start"] = ({
    progression,
    rhythmStyle,
    bpm,
    channel,
    program,
    bank,
  }) => {
    stop();
    const activeGen = generation;
    const schedule = buildChordPreviewEvents(
      progression.chords,
      rhythmStyle,
      bpm
    );
    if (schedule.events.length === 0) return;

    setState({ progressionId: progression.id, chordIndex: 0 });

    for (let idx = 1; idx < progression.chords.length; idx += 1) {
      const highlightTimer = scheduleTimer(() => {
        if (generation !== activeGen) return;
        setState({ progressionId: progression.id, chordIndex: idx });
      }, idx * schedule.chordSlotMs);
      timers.push(highlightTimer);
    }

    for (const ev of schedule.events) {
      const onTimer = scheduleTimer(() => {
        if (generation !== activeGen) return;
        const voiceKey = `${channel}:${ev.pitch}`;
        const existing = activeVoices.get(voiceKey);
        if (existing) {
          sink.noteOff(existing.channel, existing.pitch);
        }
        voiceToken += 1;
        const token = voiceToken;
        activeVoices.set(voiceKey, { channel, pitch: ev.pitch, token });
        sink.noteOn(channel, ev.pitch, ev.velocity, program, false, bank);

        const offTimer = scheduleTimer(() => {
          if (generation !== activeGen) return;
          const current = activeVoices.get(voiceKey);
          if (current && current.token === token) {
            activeVoices.delete(voiceKey);
            sink.noteOff(channel, ev.pitch);
          }
        }, ev.durationMs);
        timers.push(offTimer);
      }, ev.timeMs);
      timers.push(onTimer);
    }

    const endTimer = scheduleTimer(() => {
      if (generation !== activeGen) return;
      stop();
    }, schedule.totalDurationMs + 40);
    timers.push(endTimer);
  };

  return {
    start,
    stop,
    isActive: () => currentState !== null || activeVoices.size > 0,
    getState: () => currentState,
  };
}
