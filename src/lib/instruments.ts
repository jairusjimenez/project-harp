import type {
  ChordMode,
  InstrumentCategory,
  SfzInstrumentEntry,
  SoundFontPresetInfo,
} from "../types/daw";

export const HARP_SFZ_BANK = 130;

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
  { id: "acoustic-guitar", label: "Acoustic & Plucked", color: "#34D399" },
  { id: "electric-guitar", label: "Electric Guitar", color: "#2DD4BF" },
  { id: "bass", label: "Bass", color: "#F97316" },
  { id: "strings", label: "Strings & Harp", color: "#F472B6" },
  { id: "brass", label: "Brass & Winds", color: "#FBBF24" },
  { id: "synth", label: "Synth", color: "#A78BFA" },
];

export const INSTRUMENT_CATALOG: InstrumentDef[] = [
  // Drums (Channel 9 GM/GS Percussion)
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
  {
    id: "gm-drums-power",
    name: "Power / Rock Kit",
    category: "drums",
    categoryLabel: "Drums",
    bank: 128,
    program: 16,
    isDrum: true,
    defaultOctave: 4,
    defaultStrum: false,
    color: "#F59E0B",
  },
  {
    id: "gm-drums-808",
    name: "TR-808 / Electronic Kit",
    category: "drums",
    categoryLabel: "Drums",
    bank: 128,
    program: 25,
    isDrum: true,
    defaultOctave: 4,
    defaultStrum: false,
    color: "#F59E0B",
  },
  {
    id: "harp-drums-trap-808",
    name: "Trap / 808 Studio Kit",
    category: "drums",
    categoryLabel: "Drums",
    bank: 129,
    program: 25,
    isDrum: true,
    defaultOctave: 4,
    defaultStrum: false,
    color: "#F59E0B",
  },
  {
    id: "harp-bass-808-sub",
    name: "808 Sub Bass (Studio)",
    category: "bass",
    categoryLabel: "Bass",
    bank: 129,
    program: 38,
    isDrum: false,
    defaultOctave: 2,
    defaultStrum: false,
    color: "#F97316",
  },
  {
    id: "gm-drums-orchestra",
    name: "Orchestra Kit",
    category: "drums",
    categoryLabel: "Drums",
    bank: 128,
    program: 48,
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
  {
    id: "gm-piano-celesta",
    name: "Celesta",
    category: "piano",
    categoryLabel: "Piano",
    bank: 0,
    program: 8,
    isDrum: false,
    defaultOctave: 5,
    defaultStrum: false,
    color: "#38BDF8",
  },
  {
    id: "gm-piano-musicbox",
    name: "Music Box",
    category: "piano",
    categoryLabel: "Piano",
    bank: 0,
    program: 10,
    isDrum: false,
    defaultOctave: 5,
    defaultStrum: false,
    color: "#38BDF8",
  },
  // Acoustic Guitar & Plucked
  {
    id: "gm-aguitar-nylon",
    name: "Nylon Acoustic",
    category: "acoustic-guitar",
    categoryLabel: "Acoustic & Plucked",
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
    categoryLabel: "Acoustic & Plucked",
    bank: 0,
    program: 25,
    isDrum: false,
    defaultOctave: 3,
    defaultStrum: true,
    color: "#34D399",
  },
  {
    id: "gm-aguitar-sitar",
    name: "Sitar / Oud",
    category: "acoustic-guitar",
    categoryLabel: "Acoustic & Plucked",
    bank: 0,
    program: 104,
    isDrum: false,
    defaultOctave: 3,
    defaultStrum: true,
    color: "#34D399",
  },
  {
    id: "gm-aguitar-koto",
    name: "Koto / Plucked",
    category: "acoustic-guitar",
    categoryLabel: "Acoustic & Plucked",
    bank: 0,
    program: 107,
    isDrum: false,
    defaultOctave: 4,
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
  {
    id: "gm-synth-taiko",
    name: "Taiko Drum",
    category: "synth",
    categoryLabel: "Synth",
    bank: 0,
    program: 116,
    isDrum: false,
    defaultOctave: 3,
    defaultStrum: false,
    color: "#A78BFA",
  },
  // Strings & Harp
  {
    id: "harp-strings-spiccato",
    name: "Spiccato Strings (Studio)",
    category: "strings",
    categoryLabel: "Strings & Harp",
    bank: 129,
    program: 48,
    isDrum: false,
    defaultOctave: 3,
    defaultStrum: false,
    color: "#F472B6",
  },
  {
    id: "gm-strings-ensemble",
    name: "String Ensemble 1",
    category: "strings",
    categoryLabel: "Strings & Harp",
    bank: 0,
    program: 48,
    isDrum: false,
    defaultOctave: 4,
    defaultStrum: false,
    color: "#F472B6",
  },
  {
    id: "gm-strings-slow",
    name: "Slow Strings",
    category: "strings",
    categoryLabel: "Strings & Harp",
    bank: 0,
    program: 49,
    isDrum: false,
    defaultOctave: 4,
    defaultStrum: false,
    color: "#F472B6",
  },
  {
    id: "gm-strings-violin",
    name: "Solo Violin",
    category: "strings",
    categoryLabel: "Strings & Harp",
    bank: 0,
    program: 40,
    isDrum: false,
    defaultOctave: 4,
    defaultStrum: false,
    color: "#F472B6",
  },
  {
    id: "gm-strings-cello",
    name: "Cello",
    category: "strings",
    categoryLabel: "Strings & Harp",
    bank: 0,
    program: 42,
    isDrum: false,
    defaultOctave: 3,
    defaultStrum: false,
    color: "#F472B6",
  },
  {
    id: "gm-strings-pizzicato",
    name: "Pizzicato Strings",
    category: "strings",
    categoryLabel: "Strings & Harp",
    bank: 0,
    program: 45,
    isDrum: false,
    defaultOctave: 4,
    defaultStrum: false,
    color: "#F472B6",
  },
  {
    id: "gm-strings-tremolo",
    name: "Tremolo Strings",
    category: "strings",
    categoryLabel: "Strings & Harp",
    bank: 0,
    program: 44,
    isDrum: false,
    defaultOctave: 4,
    defaultStrum: false,
    color: "#F472B6",
  },
  {
    id: "gm-strings-harp",
    name: "Orchestral Harp",
    category: "strings",
    categoryLabel: "Strings & Harp",
    bank: 0,
    program: 46,
    isDrum: false,
    defaultOctave: 4,
    defaultStrum: true,
    color: "#F472B6",
  },
  {
    id: "gm-strings-timpani",
    name: "Timpani",
    category: "strings",
    categoryLabel: "Strings & Harp",
    bank: 0,
    program: 47,
    isDrum: false,
    defaultOctave: 3,
    defaultStrum: false,
    color: "#F472B6",
  },
  // Brass & Winds
  {
    id: "gm-brass-section",
    name: "Brass Section",
    category: "brass",
    categoryLabel: "Brass & Winds",
    bank: 0,
    program: 61,
    isDrum: false,
    defaultOctave: 4,
    defaultStrum: false,
    color: "#FBBF24",
  },
  {
    id: "gm-brass-horn",
    name: "French Horn",
    category: "brass",
    categoryLabel: "Brass & Winds",
    bank: 0,
    program: 60,
    isDrum: false,
    defaultOctave: 3,
    defaultStrum: false,
    color: "#FBBF24",
  },
  {
    id: "gm-brass-trumpet",
    name: "Trumpet",
    category: "brass",
    categoryLabel: "Brass & Winds",
    bank: 0,
    program: 56,
    isDrum: false,
    defaultOctave: 4,
    defaultStrum: false,
    color: "#FBBF24",
  },
  {
    id: "gm-brass-trombone",
    name: "Trombone",
    category: "brass",
    categoryLabel: "Brass & Winds",
    bank: 0,
    program: 57,
    isDrum: false,
    defaultOctave: 3,
    defaultStrum: false,
    color: "#FBBF24",
  },
  {
    id: "gm-brass-choir",
    name: "Choir Aahs",
    category: "brass",
    categoryLabel: "Brass & Winds",
    bank: 0,
    program: 52,
    isDrum: false,
    defaultOctave: 4,
    defaultStrum: false,
    color: "#FBBF24",
  },
  {
    id: "gm-brass-flute",
    name: "Flute",
    category: "brass",
    categoryLabel: "Brass & Winds",
    bank: 0,
    program: 73,
    isDrum: false,
    defaultOctave: 5,
    defaultStrum: false,
    color: "#FBBF24",
  },
  {
    id: "gm-brass-sax",
    name: "Alto Sax",
    category: "brass",
    categoryLabel: "Brass & Winds",
    bank: 0,
    program: 65,
    isDrum: false,
    defaultOctave: 4,
    defaultStrum: false,
    color: "#FBBF24",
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
  if (program >= 40 && program <= 51) {
    return {
      category: "strings",
      categoryLabel: gmFamilyForProgram(program),
      color: "#F472B6",
      defaultOctave: 4,
      defaultStrum: program === 46,
    };
  }
  if (program >= 52 && program <= 79) {
    return {
      category: "brass",
      categoryLabel: gmFamilyForProgram(program),
      color: "#FBBF24",
      defaultOctave: 4,
      defaultStrum: false,
    };
  }
  if (program >= 104 && program <= 111) {
    return {
      category: "acoustic-guitar",
      categoryLabel: "Acoustic & Plucked",
      color: "#34D399",
      defaultOctave: 3,
      defaultStrum: true,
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
let loadedSfzInstrumentMap = new Map<string, InstrumentDef>();

export function isSfzInstrumentId(id: string): boolean {
  return id.includes(":") && !id.startsWith("sf2:");
}

export function sfzEntryToInstrumentDef(entry: SfzInstrumentEntry): InstrumentDef {
  const catMap: Record<string, InstrumentCategory> = {
    drums: "drums",
    piano: "piano",
    guitar: "acoustic-guitar",
    "acoustic-guitar": "acoustic-guitar",
    "electric-guitar": "electric-guitar",
    bass: "bass",
    strings: "strings",
    choir: "strings",
    orchestral: "strings",
    brass: "brass",
    synth: "synth",
  };
  const category = catMap[entry.category] ?? (entry.isDrum ? "drums" : "synth");
  const meta = INSTRUMENT_CATEGORIES.find((c) => c.id === category);
  return {
    id: entry.id,
    name: entry.name,
    category,
    categoryLabel: meta?.label ?? "Studio SFZ",
    bank: HARP_SFZ_BANK,
    program: entry.fallbackProgram,
    isDrum: entry.isDrum,
    defaultOctave: entry.isDrum ? 4 : category === "bass" ? 2 : 4,
    defaultStrum: category === "acoustic-guitar",
    color: meta?.color ?? "#A78BFA",
  };
}

export function syncLoadedSfzInstruments(entries: SfzInstrumentEntry[]): void {
  const next = new Map<string, InstrumentDef>();
  for (const entry of entries) {
    next.set(entry.id, sfzEntryToInstrumentDef(entry));
  }
  loadedSfzInstrumentMap = next;
}

export function setLoadedSoundFontPresets(presets: SoundFontPresetInfo[]): void {
  const next = new Map<string, InstrumentDef>();
  for (const preset of presets) {
    const def = soundFontPresetToInstrumentDef(preset);
    next.set(def.id, def);
  }
  loadedSf2PresetMap = next;
}

export function getInstrumentById(
  id: string,
  sfzInstruments?: SfzInstrumentEntry[]
): InstrumentDef {
  const curated = INSTRUMENT_BY_ID.get(id);
  if (curated) return curated;

  if (sfzInstruments) {
    const match = sfzInstruments.find((e) => e.id === id);
    if (match) return sfzEntryToInstrumentDef(match);
  }

  const loadedSfz = loadedSfzInstrumentMap.get(id);
  if (loadedSfz) return loadedSfz;

  const loaded = loadedSf2PresetMap.get(id);
  if (loaded) return loaded;

  if (isSfzInstrumentId(id)) {
    const lower = id.toLowerCase();
    const isDrum = lower.includes("drum") || lower.includes("808") || lower.includes("kit");
    const fbProg = lower.includes("spiccato")
      ? 45
      : lower.includes("string")
        ? 48
        : lower.includes("brass")
          ? 61
          : lower.includes("nylon")
            ? 24
            : lower.includes("steel")
              ? 25
              : lower.includes("piano")
                ? 0
                : 0;
    const meta = categoryForProgram(fbProg, isDrum);
    return {
      id,
      name: id.split(":")[1]?.replace(/-/g, " ") || id,
      category: meta.category,
      categoryLabel: meta.categoryLabel,
      bank: HARP_SFZ_BANK,
      program: fbProg,
      isDrum,
      defaultOctave: meta.defaultOctave,
      defaultStrum: meta.defaultStrum,
      color: meta.color,
    };
  }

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

  return INSTRUMENT_CATALOG[4]; // Grand Piano fallback
}

/**
 * Resolves a `(isDrum, bank, program)` tuple to the matching curated catalog ID
 * when available, or falls back to `sf2:<bank>:<program>` so any GM/GS preset works.
 */
export function findInstrumentIdForGm(
  isDrum: boolean,
  bank: number,
  program: number
): string {
  const effectiveBank = isDrum ? (bank === 129 ? 129 : 128) : bank;
  const curated = INSTRUMENT_CATALOG.find(
    (item) =>
      item.isDrum === isDrum &&
      item.bank === effectiveBank &&
      item.program === program
  );
  if (curated) return curated.id;
  if (isDrum && program === 0) return "gm-drums-standard";
  return makeSf2InstrumentId(effectiveBank, program);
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

const GM_DRUM_LABELS: Record<number, string> = {
  35: "Kick 2",
  36: "Kick",
  37: "Rim",
  38: "Snare",
  39: "Clap",
  40: "E-Snare",
  41: "Low Floor",
  42: "Closed Hat",
  43: "Floor Tom",
  44: "Pedal Hat",
  45: "Low Tom",
  46: "Open Hat",
  47: "Mid Tom",
  48: "Hi-Mid Tom",
  49: "Crash",
  50: "Hi Tom",
  51: "Ride",
  52: "China",
  53: "Ride Bell",
  54: "Tamb",
  55: "Splash",
  56: "Cowbell",
  57: "Crash 2",
  58: "Vibraslap",
  59: "Ride 2",
  60: "Hi Bongo",
  61: "Lo Bongo",
  62: "Mute Conga",
  63: "Open Conga",
  64: "Lo Conga",
  65: "Hi Timbale",
  66: "Lo Timbale",
  67: "Hi Agogo",
  68: "Lo Agogo",
  69: "Cabasa",
  70: "Shaker",
  71: "Short Whistle",
  72: "Long Whistle",
  73: "Short Guiro",
  74: "Long Guiro",
  75: "Claves",
  76: "Hi Woodblock",
  77: "Lo Woodblock",
  78: "Mute Cuica",
  79: "Open Cuica",
  80: "Mute Triangle",
  81: "Triangle",
  82: "Shaker",
};

export function drumNoteToLabel(midi: number): string {
  return GM_DRUM_LABELS[midi] ?? `Drum ${midi}`;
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
