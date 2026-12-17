import type {
  ChordMode,
  InstrumentCategory,
  SoundFontPresetInfo,
} from "../types/daw";

export interface InstrumentDef {
  id: string;
  name: string;
  category: InstrumentCategory;
  categoryLabel: string;
  bank: number; // 0..127 for melodic, 128 for GM/GS percussion
  program: number; // General MIDI program 0..127
  isDrum: boolean;
  defaultOctave: number;
  defaultStrum: boolean;
  color: string;
}

export const INSTRUMENT_CATEGORIES: Array<{
  id: InstrumentCategory;
  label: string;
  color: string;
}> = [
  { id: "drums", label: "Drums", color: "#F59E0B" },
  { id: "piano", label: "Piano", color: "#38BDF8" },
  { id: "acoustic-guitar", label: "Acoustic Guitar", color: "#34D399" },
  { id: "electric-guitar", label: "Electric Guitar", color: "#2DD4BF" },
  { id: "bass", label: "Bass", color: "#F97316" },
  { id: "synth", label: "Synth", color: "#A78BFA" },
  { id: "strings", label: "Strings", color: "#F472B6" },
];

export const INSTRUMENT_CATALOG: InstrumentDef[] = [
  // Drums (Channel 9 GM Percussion)
  {
    id: "gm-drums-standard",
    name: "Standard Drum Kit",
    category: "drums",
    categoryLabel: "Drums",
    bank: 128,
    program: 0,
    isDrum: true,
    defaultOctave: 4,
    defaultStrum: false,
    color: "#F59E0B",
  },
  // Piano
  {
    id: "gm-piano-grand",
    name: "Grand Piano",
    category: "piano",
    categoryLabel: "Piano",
    bank: 0,
    program: 0,
    isDrum: false,
    defaultOctave: 4,
    defaultStrum: false,
    color: "#38BDF8",
  },
  {
    id: "gm-piano-electric",
    name: "Electric Piano",
    category: "piano",
    categoryLabel: "Piano",
    bank: 0,
    program: 4,
    isDrum: false,
    defaultOctave: 4,
    defaultStrum: false,
    color: "#38BDF8",
  },
  {
    id: "gm-piano-bright",
    name: "Bright Piano",
    category: "piano",
    categoryLabel: "Piano",
    bank: 0,
    program: 1,
    isDrum: false,
    defaultOctave: 4,
    defaultStrum: false,
    color: "#38BDF8",
  },
  // Acoustic Guitar
  {
    id: "gm-aguitar-nylon",
    name: "Nylon Acoustic",
    category: "acoustic-guitar",
    categoryLabel: "Acoustic Guitar",
    bank: 0,
    program: 24,
    isDrum: false,
    defaultOctave: 3,
    defaultStrum: true,
    color: "#34D399",
  },
  {
    id: "gm-aguitar-steel",
    name: "Steel Acoustic",
    category: "acoustic-guitar",
    categoryLabel: "Acoustic Guitar",
    bank: 0,
    program: 25,
    isDrum: false,
    defaultOctave: 3,
    defaultStrum: true,
    color: "#34D399",
  },
  // Electric Guitar
  {
    id: "gm-eguitar-clean",
    name: "Clean Electric",
    category: "electric-guitar",
    categoryLabel: "Electric Guitar",
    bank: 0,
    program: 27,
    isDrum: false,
    defaultOctave: 3,
    defaultStrum: true,
    color: "#2DD4BF",
  },
  {
    id: "gm-eguitar-muted",
    name: "Muted Electric",
    category: "electric-guitar",
    categoryLabel: "Electric Guitar",
    bank: 0,
    program: 28,
    isDrum: false,
    defaultOctave: 3,
    defaultStrum: false,
    color: "#2DD4BF",
  },
  {
    id: "gm-eguitar-overdrive",
    name: "Overdrive Guitar",
    category: "electric-guitar",
    categoryLabel: "Electric Guitar",
    bank: 0,
    program: 29,
    isDrum: false,
    defaultOctave: 3,
    defaultStrum: true,
    color: "#2DD4BF",
  },
  // Bass
  {
    id: "gm-bass-finger",
    name: "Finger Bass",
    category: "bass",
    categoryLabel: "Bass",
    bank: 0,
    program: 33,
    isDrum: false,
    defaultOctave: 2,
    defaultStrum: false,
    color: "#F97316",
  },
  {
    id: "gm-bass-picked",
    name: "Picked Bass",
    category: "bass",
    categoryLabel: "Bass",
    bank: 0,
    program: 34,
    isDrum: false,
    defaultOctave: 2,
    defaultStrum: false,
    color: "#F97316",
  },
  {
    id: "gm-bass-slap",
    name: "Slap Bass",
    category: "bass",
    categoryLabel: "Bass",
    bank: 0,
    program: 36,
    isDrum: false,
    defaultOctave: 2,
    defaultStrum: false,
    color: "#F97316",
  },
  {
    id: "gm-bass-synth",
    name: "Synth Bass",
    category: "bass",
    categoryLabel: "Bass",
    bank: 0,
    program: 38,
    isDrum: false,
    defaultOctave: 2,
    defaultStrum: false,
    color: "#F97316",
  },
  // Synth
  {
    id: "gm-synth-square",
    name: "Square Lead",
    category: "synth",
    categoryLabel: "Synth",
    bank: 0,
    program: 80,
    isDrum: false,
    defaultOctave: 4,
    defaultStrum: false,
    color: "#A78BFA",
  },
  {
    id: "gm-synth-saw",
    name: "Saw Lead",
    category: "synth",
    categoryLabel: "Synth",
    bank: 0,
    program: 81,
    isDrum: false,
    defaultOctave: 4,
    defaultStrum: false,
    color: "#A78BFA",
  },
  {
    id: "gm-synth-pad",
    name: "Warm Pad",
    category: "synth",
    categoryLabel: "Synth",
    bank: 0,
    program: 89,
    isDrum: false,
    defaultOctave: 4,
    defaultStrum: false,
    color: "#A78BFA",
  },
  // Strings
  {
    id: "gm-strings-ensemble",
    name: "String Ensemble",
    category: "strings",
    categoryLabel: "Strings",
    bank: 0,
    program: 48,
    isDrum: false,
    defaultOctave: 4,
    defaultStrum: false,
    color: "#F472B6",
  },
  {
    id: "gm-strings-pizzicato",
    name: "Pizzicato Strings",
    category: "strings",
    categoryLabel: "Strings",
    bank: 0,
    program: 45,
    isDrum: false,
    defaultOctave: 4,
    defaultStrum: false,
    color: "#F472B6",
  },
  {
    id: "gm-strings-violin",
    name: "Solo Violin",
    category: "strings",
    categoryLabel: "Strings",
    bank: 0,
    program: 40,
    isDrum: false,
    defaultOctave: 4,
    defaultStrum: false,
    color: "#F472B6",
  },
];

const INSTRUMENT_BY_ID = new Map(INSTRUMENT_CATALOG.map((i) => [i.id, i]));

const GM_FAMILIES = [
  "Piano",
  "Chromatic Percussion",
  "Organ",
  "Guitar",
  "Bass",
  "Strings",
  "Ensemble",
  "Brass",
  "Reed",
  "Pipe",
  "Synth Lead",
  "Synth Pad",
  "Synth Effects",
  "Ethnic",
  "Percussive",
  "Sound Effects",
] as const;

export function gmFamilyForProgram(program: number): string {
  const idx = Math.max(0, Math.min(15, Math.floor(program / 8)));
  return GM_FAMILIES[idx];
}

export function makeSf2InstrumentId(bank: number, program: number): string {
  return `sf2:${bank}:${program}`;
}

export function parseSf2InstrumentId(
  id: string
): { bank: number; program: number } | null {
  if (!id.startsWith("sf2:")) return null;
  const parts = id.split(":");
  if (parts.length !== 3) return null;
  const bank = Number.parseInt(parts[1], 10);
  const program = Number.parseInt(parts[2], 10);
  if (!Number.isFinite(bank) || !Number.isFinite(program)) return null;
  return {
    bank: Math.max(0, Math.min(128, bank)),
    program: Math.max(0, Math.min(127, program)),
  };
}

function categoryForProgram(
  program: number,
  isDrum: boolean
): {
  category: InstrumentCategory;
  categoryLabel: string;
  color: string;
  defaultOctave: number;
  defaultStrum: boolean;
} {
  if (isDrum) {
    return {
      category: "drums",
      categoryLabel: "Drums",
      color: "#F59E0B",
      defaultOctave: 4,
      defaultStrum: false,
    };
  }
  if (program <= 7 || (program >= 16 && program <= 23)) {
    return {
      category: "piano",
      categoryLabel: gmFamilyForProgram(program),
      color: "#38BDF8",
      defaultOctave: 4,
      defaultStrum: false,
    };
  }
  if (program >= 24 && program <= 25) {
    return {
      category: "acoustic-guitar",
      categoryLabel: "Acoustic Guitar",
      color: "#34D399",
      defaultOctave: 3,
      defaultStrum: true,
    };
  }
  if (program >= 26 && program <= 31) {
    return {
      category: "electric-guitar",
      categoryLabel: "Electric Guitar",
      color: "#2DD4BF",
      defaultOctave: 3,
      defaultStrum: true,
    };
  }
  if (program >= 32 && program <= 39) {
    return {
      category: "bass",
      categoryLabel: "Bass",
      color: "#F97316",
      defaultOctave: 2,
      defaultStrum: false,
    };
  }
  if (program >= 40 && program <= 55) {
    return {
      category: "strings",
      categoryLabel: gmFamilyForProgram(program),
      color: "#F472B6",
      defaultOctave: 4,
      defaultStrum: false,
    };
  }
  return {
    category: "synth",
    categoryLabel: gmFamilyForProgram(program),
    color: "#A78BFA",
    defaultOctave: 4,
    defaultStrum: false,
  };
}

export function soundFontPresetToInstrumentDef(
  preset: SoundFontPresetInfo
): InstrumentDef {
  const meta = categoryForProgram(preset.program, preset.isDrum);
  return {
    id: makeSf2InstrumentId(preset.bank, preset.program),
    name: preset.name,
    category: meta.category,
    categoryLabel: meta.categoryLabel,
    bank: preset.bank,
    program: preset.program,
    isDrum: preset.isDrum,
    defaultOctave: meta.defaultOctave,
    defaultStrum: meta.defaultStrum,
    color: meta.color,
  };
}

let loadedSf2PresetMap = new Map<string, InstrumentDef>();

export function setLoadedSoundFontPresets(presets: SoundFontPresetInfo[]): void {
  const next = new Map<string, InstrumentDef>();
  for (const preset of presets) {
    const def = soundFontPresetToInstrumentDef(preset);
    next.set(def.id, def);
  }
  loadedSf2PresetMap = next;
}

export function getInstrumentById(id: string): InstrumentDef {
  const curated = INSTRUMENT_BY_ID.get(id);
  if (curated) return curated;

  const loaded = loadedSf2PresetMap.get(id);
  if (loaded) return loaded;

  const parsed = parseSf2InstrumentId(id);
  if (parsed) {
    const isDrum = parsed.bank === 128;
    const meta = categoryForProgram(parsed.program, isDrum);
    return {
      id,
      name: isDrum
        ? `Drum Kit #${parsed.program}`
        : `${gmFamilyForProgram(parsed.program)} #${parsed.program}`,
      category: meta.category,
      categoryLabel: meta.categoryLabel,
      bank: parsed.bank,
      program: parsed.program,
      isDrum,
      defaultOctave: meta.defaultOctave,
      defaultStrum: meta.defaultStrum,
      color: meta.color,
    };
  }

  return INSTRUMENT_CATALOG[1]; // Grand Piano fallback
}

export interface DrumPadDef {
  midi: number; // Standard General MIDI percussion note
  label: string;
  shortLabel: string;
  keyLabel: string;
  code: string;
  accent: string;
  isCore: boolean;
}

// Exact QWERTY mapping: A=Kick, S=Snare, D=Closed Hat, F=Open Hat, G=Clap, H=Crash, J=Tom 1, K=Tom 2
// Plus 4 extra percussion pads (Z, X, C, V) for a rich 12-pad kit.
export const DRUM_PADS: DrumPadDef[] = [
  { midi: 36, label: "Kick", shortLabel: "KICK", keyLabel: "A", code: "KeyA", accent: "#F59E0B", isCore: true },
  { midi: 38, label: "Snare", shortLabel: "SNR", keyLabel: "S", code: "KeyS", accent: "#FB923C", isCore: true },
  { midi: 42, label: "Closed Hat", shortLabel: "CHH", keyLabel: "D", code: "KeyD", accent: "#FBBF24", isCore: true },
  { midi: 46, label: "Open Hat", shortLabel: "OHH", keyLabel: "F", code: "KeyF", accent: "#FCD34D", isCore: true },
  { midi: 39, label: "Clap", shortLabel: "CLAP", keyLabel: "G", code: "KeyG", accent: "#F97316", isCore: true },
  { midi: 49, label: "Crash", shortLabel: "CRSH", keyLabel: "H", code: "KeyH", accent: "#FDE68A", isCore: true },
  { midi: 48, label: "Tom 1", shortLabel: "TOM1", keyLabel: "J", code: "KeyJ", accent: "#EA580C", isCore: true },
  { midi: 45, label: "Tom 2", shortLabel: "TOM2", keyLabel: "K", code: "KeyK", accent: "#D97706", isCore: true },
  { midi: 37, label: "Rimshot", shortLabel: "RIM", keyLabel: "Z", code: "KeyZ", accent: "#F59E0B", isCore: false },
  { midi: 51, label: "Ride", shortLabel: "RIDE", keyLabel: "X", code: "KeyX", accent: "#FBBF24", isCore: false },
  { midi: 43, label: "Floor Tom", shortLabel: "FTOM", keyLabel: "C", code: "KeyC", accent: "#EA580C", isCore: false },
  { midi: 70, label: "Shaker", shortLabel: "SHKR", keyLabel: "V", code: "KeyV", accent: "#FDE68A", isCore: false },
];

const DRUM_LABEL_BY_MIDI = new Map(DRUM_PADS.map((p) => [p.midi, p.label]));

export function drumNoteToLabel(midi: number): string {
  return DRUM_LABEL_BY_MIDI.get(midi) ?? `Drum ${midi}`;
}

export interface MelodicKeyDef {
  semitoneOffset: number; // 0..17 (1.5 octaves: C..F+1)
  noteName: string; // e.g. "C", "C#"
  isBlack: boolean;
  keyLabel: string; // Printed on keycap
  codes: string[]; // KeyboardEvent.code bindings
}

// Two-row beginner QWERTY mapping:
// Lower octave: Z X C V B N M (white), S D G H J (black)
// Upper half-octave: Q W E R (or , . /) (white), 2 3 (black)
export const MELODIC_KEYS: MelodicKeyDef[] = [
  { semitoneOffset: 0, noteName: "C", isBlack: false, keyLabel: "Z", codes: ["KeyZ"] },
  { semitoneOffset: 1, noteName: "C#", isBlack: true, keyLabel: "S", codes: ["KeyS"] },
  { semitoneOffset: 2, noteName: "D", isBlack: false, keyLabel: "X", codes: ["KeyX"] },
  { semitoneOffset: 3, noteName: "D#", isBlack: true, keyLabel: "D", codes: ["KeyD"] },
  { semitoneOffset: 4, noteName: "E", isBlack: false, keyLabel: "C", codes: ["KeyC"] },
  { semitoneOffset: 5, noteName: "F", isBlack: false, keyLabel: "V", codes: ["KeyV"] },
  { semitoneOffset: 6, noteName: "F#", isBlack: true, keyLabel: "G", codes: ["KeyG"] },
  { semitoneOffset: 7, noteName: "G", isBlack: false, keyLabel: "B", codes: ["KeyB"] },
  { semitoneOffset: 8, noteName: "G#", isBlack: true, keyLabel: "H", codes: ["KeyH"] },
  { semitoneOffset: 9, noteName: "A", isBlack: false, keyLabel: "N", codes: ["KeyN"] },
  { semitoneOffset: 10, noteName: "A#", isBlack: true, keyLabel: "J", codes: ["KeyJ"] },
  { semitoneOffset: 11, noteName: "B", isBlack: false, keyLabel: "M", codes: ["KeyM"] },
  { semitoneOffset: 12, noteName: "C", isBlack: false, keyLabel: "Q", codes: ["KeyQ", "Comma"] },
  { semitoneOffset: 13, noteName: "C#", isBlack: true, keyLabel: "2", codes: ["Digit2"] },
  { semitoneOffset: 14, noteName: "D", isBlack: false, keyLabel: "W", codes: ["KeyW", "Period"] },
  { semitoneOffset: 15, noteName: "D#", isBlack: true, keyLabel: "3", codes: ["Digit3"] },
  { semitoneOffset: 16, noteName: "E", isBlack: false, keyLabel: "E", codes: ["KeyE", "Slash"] },
  { semitoneOffset: 17, noteName: "F", isBlack: false, keyLabel: "R", codes: ["KeyR"] },
];

const NOTE_NAMES = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];

export function midiToNoteName(midi: number): string {
  const safe = Math.max(0, Math.min(127, Math.round(midi)));
  const name = NOTE_NAMES[safe % 12];
  const octave = Math.floor(safe / 12) - 1;
  return `${name}${octave}`;
}

export function buildChordNotes(rootMidi: number, mode: ChordMode): number[] {
  const pitchClass = ((rootMidi % 12) + 12) % 12;
  let intervals: number[];

  if (mode === "major") {
    intervals = [0, 4, 7];
  } else if (mode === "minor") {
    intervals = [0, 3, 7];
  } else {
    // Beginner-friendly diatonic C-major / A-minor triad mapping
    switch (pitchClass) {
      case 2: // D -> Dm
      case 4: // E -> Em
      case 9: // A -> Am
        intervals = [0, 3, 7];
        break;
      case 11: // B -> Bdim
        intervals = [0, 3, 6];
        break;
      default: // C, F, G (and accidentals) -> Major
        intervals = [0, 4, 7];
        break;
    }
  }

  return intervals
    .map((iv) => rootMidi + iv)
    .filter((n) => n >= 12 && n <= 120);
}

export const MUSICAL_KEY_ROOTS = [
  "C",
  "C#",
  "D",
  "D#",
  "E",
  "F",
  "F#",
  "G",
  "G#",
  "A",
  "A#",
  "B",
] as const;

const PITCH_CLASS_LOOKUP: Record<string, number> = {
  C: 0,
  "C#": 1,
  DB: 1,
  D: 2,
  "D#": 3,
  EB: 3,
  E: 4,
  F: 5,
  "F#": 6,
  GB: 6,
  G: 7,
  "G#": 8,
  AB: 8,
  A: 9,
  "A#": 10,
  BB: 10,
  B: 11,
};

const MAJOR_SCALE_INTERVALS = [0, 2, 4, 5, 7, 9, 11];
const MINOR_SCALE_INTERVALS = [0, 2, 3, 5, 7, 8, 10];

export interface ParsedMusicalKey {
  label: string;
  rootName: string;
  rootPitchClass: number;
  mode: "major" | "minor";
  scalePitchClasses: Set<number>;
}

/**
 * Parses a musical key label like `"A Minor"`, `"C Major"`, `"F#m"`, or `"Bb"`
 * into its root pitch class (0..11) and 7-note scale pitch class set.
 */
export function parseMusicalKey(keyStr: string | null | undefined): ParsedMusicalKey | null {
  if (!keyStr) return null;
  const trimmed = keyStr.trim();
  if (!trimmed) return null;

  const match = /^([A-Ga-g])([#b]?)\s*(major|maj|minor|min|m)?$/i.exec(trimmed);
  if (!match) return null;

  const letter = match[1].toUpperCase();
  const accidental = match[2] || "";
  const modeToken = (match[3] || "major").toLowerCase();
  const pc = PITCH_CLASS_LOOKUP[`${letter}${accidental.toUpperCase()}`];
  if (pc === undefined) return null;

  const isMinor = modeToken === "minor" || modeToken === "min" || modeToken === "m";
  const intervals = isMinor ? MINOR_SCALE_INTERVALS : MAJOR_SCALE_INTERVALS;
  const scalePitchClasses = new Set<number>(intervals.map((iv) => (pc + iv) % 12));
  const rootName = `${letter}${accidental}`;
  const mode = isMinor ? "minor" : "major";

  return {
    label: `${rootName} ${isMinor ? "Minor" : "Major"}`,
    rootName,
    rootPitchClass: pc,
    mode,
    scalePitchClasses,
  };
}
