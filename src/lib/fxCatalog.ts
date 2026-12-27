import type { FxEffectType, FxParams, FxSlot } from "../types/daw";

export const MAX_FX_SLOTS = 8;

export type FxCategory = "Tone & Dynamics" | "Lo-Fi & Color" | "Modulation & Pitch" | "Space & Stereo";

export interface FxParamSpec {
  key: "param1" | "param2" | "param3";
  label: string;
  min: number;
  max: number;
  format: (value: number) => string;
}

export interface FxEffectMeta {
  type: FxEffectType;
  name: string;
  subtitle: string;
  category: FxCategory;
  accent: string;
  isNew?: boolean;
  defaultMix: number;
  defaultParam1: number;
  defaultParam2: number;
  defaultParam3: number;
  params: FxParamSpec[];
}

export interface FxPresetDefinition {
  id: string;
  name: string;
  tagline: string;
  slots: Array<{
    effect: FxEffectType;
    mix: number;
    param1: number;
    param2: number;
    param3?: number;
  }>;
}

function formatPct(v: number): string {
  return `${Math.round(v)}%`;
}

function formatEqDb(value: number): string {
  const db = Math.round((value - 50) * 0.24 * 10) / 10;
  if (Math.abs(db) < 0.05) return "0 dB";
  return `${db > 0 ? "+" : ""}${db.toFixed(1)} dB`;
}

function formatBitDepth(value: number): string {
  const bits = 16 - (value / 100) * 13.5;
  return `${bits.toFixed(1)} bit`;
}

function formatSampleRate(value: number): string {
  const norm = value / 100;
  const hold = Math.round(1 + norm * norm * 31);
  const khz = 48 / hold;
  return khz >= 10 ? `${khz.toFixed(0)} kHz` : `${khz.toFixed(1)} kHz`;
}

function formatChorusRate(value: number): string {
  const norm = value / 100;
  const hz = 0.15 + norm * norm * 3.85;
  return `${hz.toFixed(2)} Hz`;
}

function formatPhaserRate(value: number): string {
  const norm = value / 100;
  const hz = 0.12 + norm * norm * 3.2;
  return `${hz.toFixed(2)} Hz`;
}

export function formatPingPongDivision(value: number): string {
  if (value <= 16) return "1/16";
  if (value <= 33) return "1/8";
  if (value <= 50) return "1/8 Dotted";
  if (value <= 66) return "1/4";
  if (value <= 83) return "1/4 Dotted";
  return "1/2";
}

function formatSemitones(value: number): string {
  const st = Math.round(Math.min(24, Math.max(0, value))) - 12;
  if (st === 0) return "0 st";
  return `${st > 0 ? "+" : ""}${st} st`;
}

function formatDelayMs(value: number): string {
  return `${Math.round(60 + (value / 100) * 590)} ms`;
}

function formatFilterCutoff(value: number): string {
  const norm = Math.max(0, Math.min(1, value / 100));
  const hz = 80 * Math.pow(18000 / 80, norm);
  return hz >= 1000 ? `${(hz / 1000).toFixed(1)} kHz` : `${Math.round(hz)} Hz`;
}

export function formatFilterMode(value: number): "LPF" | "HPF" | "BPF" {
  if (value <= 33) return "LPF";
  if (value <= 66) return "HPF";
  return "BPF";
}

export const FX_EFFECT_CATALOG: FxEffectMeta[] = [
  // Lo-Fi & Color
  {
    type: "bitcrusher",
    name: "Lo-Fi / Bitcrusher",
    subtitle: "Retro crunch & grit",
    category: "Lo-Fi & Color",
    accent: "#FB7185",
    isNew: true,
    defaultMix: 65,
    defaultParam1: 42,
    defaultParam2: 52,
    defaultParam3: 50,
    params: [
      { key: "param1", label: "Crunch", min: 0, max: 100, format: formatBitDepth },
      { key: "param2", label: "Sample Rate", min: 0, max: 100, format: formatSampleRate },
    ],
  },
  {
    type: "tapeWobble",
    name: "Tape Wobble",
    subtitle: "Cassette warmth & flutter",
    category: "Lo-Fi & Color",
    accent: "#F59E0B",
    isNew: true,
    defaultMix: 100,
    defaultParam1: 60,
    defaultParam2: 45,
    defaultParam3: 50,
    params: [
      { key: "param1", label: "Warmth", min: 0, max: 100, format: formatPct },
      { key: "param2", label: "Flutter", min: 0, max: 100, format: formatPct },
    ],
  },
  {
    type: "saturator",
    name: "Warm Saturator",
    subtitle: "Analog warmth, sub punch & air",
    category: "Lo-Fi & Color",
    accent: "#FB923C",
    isNew: true,
    defaultMix: 100,
    defaultParam1: 38,
    defaultParam2: 40,
    defaultParam3: 55,
    params: [
      { key: "param1", label: "Warmth", min: 0, max: 100, format: formatPct },
      { key: "param2", label: "Sub Punch", min: 0, max: 100, format: formatPct },
      { key: "param3", label: "Air", min: 0, max: 100, format: formatPct },
    ],
  },
  {
    type: "guitarAmp",
    name: "Guitar Amp",
    subtitle: "Warm overdrive",
    category: "Lo-Fi & Color",
    accent: "#F97316",
    defaultMix: 100,
    defaultParam1: 55,
    defaultParam2: 60,
    defaultParam3: 58,
    params: [
      { key: "param1", label: "Drive", min: 0, max: 100, format: formatPct },
      { key: "param2", label: "Tone", min: 0, max: 100, format: formatPct },
      { key: "param3", label: "Cabinet", min: 0, max: 100, format: formatPct },
    ],
  },

  // Modulation & Pitch
  {
    type: "chorus",
    name: "Chorus",
    subtitle: "Lush guitar & keys shimmer",
    category: "Modulation & Pitch",
    accent: "#2DD4BF",
    isNew: true,
    defaultMix: 50,
    defaultParam1: 60,
    defaultParam2: 35,
    defaultParam3: 50,
    params: [
      { key: "param1", label: "Depth", min: 0, max: 100, format: formatPct },
      { key: "param2", label: "Rate", min: 0, max: 100, format: formatChorusRate },
    ],
  },
  {
    type: "phaser",
    name: "Phaser / Flanger",
    subtitle: "Jet sweep & swirl",
    category: "Modulation & Pitch",
    accent: "#E879F9",
    isNew: true,
    defaultMix: 55,
    defaultParam1: 40,
    defaultParam2: 55,
    defaultParam3: 50,
    params: [
      { key: "param1", label: "Sweep", min: 0, max: 100, format: formatPhaserRate },
      { key: "param2", label: "Feedback", min: 0, max: 100, format: formatPct },
    ],
  },
  {
    type: "pitchShifter",
    name: "Pitch Shifter",
    subtitle: "Shift -12 to +12 semitones",
    category: "Modulation & Pitch",
    accent: "#818CF8",
    isNew: true,
    defaultMix: 100,
    defaultParam1: 12, // 0 semitones
    defaultParam2: 50,
    defaultParam3: 50,
    params: [
      { key: "param1", label: "Semitones", min: 0, max: 24, format: formatSemitones },
    ],
  },

  // Space & Stereo
  {
    type: "pingPongDelay",
    name: "Ping-Pong Delay",
    subtitle: "BPM-synced stereo bounce",
    category: "Space & Stereo",
    accent: "#38BDF8",
    isNew: true,
    defaultMix: 40,
    defaultParam1: 42, // 1/8 Dotted
    defaultParam2: 50,
    defaultParam3: 50,
    params: [
      { key: "param1", label: "Sync Time", min: 0, max: 100, format: formatPingPongDivision },
      { key: "param2", label: "Feedback", min: 0, max: 100, format: formatPct },
    ],
  },
  {
    type: "stereoWidener",
    name: "Stereo Widener",
    subtitle: "Mono to super-wide",
    category: "Space & Stereo",
    accent: "#22D3EE",
    isNew: true,
    defaultMix: 100,
    defaultParam1: 75,
    defaultParam2: 50,
    defaultParam3: 50,
    params: [
      { key: "param1", label: "Width", min: 0, max: 100, format: formatPct },
    ],
  },
  {
    type: "delay",
    name: "Delay",
    subtitle: "Classic echo",
    category: "Space & Stereo",
    accent: "#60A5FA",
    defaultMix: 35,
    defaultParam1: 40,
    defaultParam2: 45,
    defaultParam3: 50,
    params: [
      { key: "param1", label: "Time", min: 0, max: 100, format: formatDelayMs },
      { key: "param2", label: "Echo", min: 0, max: 100, format: formatPct },
    ],
  },
  {
    type: "reverb",
    name: "Reverb",
    subtitle: "Room & hall space",
    category: "Space & Stereo",
    accent: "#C084FC",
    defaultMix: 35,
    defaultParam1: 50,
    defaultParam2: 55,
    defaultParam3: 50,
    params: [
      { key: "param1", label: "Room Size", min: 0, max: 100, format: formatPct },
      { key: "param2", label: "Tone", min: 0, max: 100, format: formatPct },
    ],
  },

  // Tone & Dynamics
  {
    type: "filter",
    name: "Resonant Filter",
    subtitle: "LPF, HPF & Band-Pass sweep",
    category: "Tone & Dynamics",
    accent: "#06B6D4",
    isNew: true,
    defaultMix: 100,
    defaultParam1: 68,
    defaultParam2: 28,
    defaultParam3: 15,
    params: [
      { key: "param1", label: "Cutoff", min: 0, max: 100, format: formatFilterCutoff },
      { key: "param2", label: "Resonance", min: 0, max: 100, format: formatPct },
      { key: "param3", label: "Mode", min: 0, max: 100, format: formatFilterMode },
    ],
  },
  {
    type: "eq3",
    name: "3-Band EQ",
    subtitle: "Bass, Mid & Treble",
    category: "Tone & Dynamics",
    accent: "#38BDF8",
    defaultMix: 100,
    defaultParam1: 50,
    defaultParam2: 50,
    defaultParam3: 50,
    params: [
      { key: "param1", label: "Bass", min: 0, max: 100, format: formatEqDb },
      { key: "param2", label: "Mid", min: 0, max: 100, format: formatEqDb },
      { key: "param3", label: "Treble", min: 0, max: 100, format: formatEqDb },
    ],
  },
  {
    type: "compressor",
    name: "Compressor",
    subtitle: "Even out vocals & drums",
    category: "Tone & Dynamics",
    accent: "#34D399",
    defaultMix: 100,
    defaultParam1: 45,
    defaultParam2: 50,
    defaultParam3: 50,
    params: [
      { key: "param1", label: "Punch", min: 0, max: 100, format: formatPct },
      {
        key: "param2",
        label: "Low Thump",
        min: 50,
        max: 100,
        format: (v: number) => {
          const db = Math.max(0, ((v - 50) / 50) * 6.5);
          return db < 0.05 ? "0 dB" : `+${db.toFixed(1)} dB`;
        },
      },
    ],
  },
];

export const FX_CATEGORY_ORDER: FxCategory[] = [
  "Lo-Fi & Color",
  "Modulation & Pitch",
  "Space & Stereo",
  "Tone & Dynamics",
];

export function getFxEffectMeta(type: FxEffectType): FxEffectMeta {
  return FX_EFFECT_CATALOG.find((e) => e.type === type) ?? FX_EFFECT_CATALOG[0];
}

let fxSlotCounter = 1;
export function makeFxSlotId(): string {
  fxSlotCounter += 1;
  return `fx-${Date.now().toString(36)}-${fxSlotCounter}`;
}

export function createFxSlot(
  type: FxEffectType,
  overrides?: Partial<Omit<FxSlot, "id" | "effect">>
): FxSlot {
  const meta = getFxEffectMeta(type);
  return {
    id: makeFxSlotId(),
    effect: type,
    enabled: true,
    mix: meta.defaultMix,
    param1: meta.defaultParam1,
    param2: meta.defaultParam2,
    param3: meta.defaultParam3,
    ...overrides,
  };
}

/**
 * Ensures any legacy Phase 4 FxParams (without `slots`) is migrated cleanly
 * into the modular `slots` array while preserving exact audio behavior.
 */
export function normalizeFxParams(raw: Partial<FxParams> | undefined): FxParams {
  const base: FxParams = {
    bypassed: Boolean(raw?.bypassed),
    eqEnabled: Boolean(raw?.eqEnabled),
    eqBass: raw?.eqBass ?? 50,
    eqMid: raw?.eqMid ?? 50,
    eqTreble: raw?.eqTreble ?? 50,
    ampEnabled: Boolean(raw?.ampEnabled),
    ampDrive: raw?.ampDrive ?? 45,
    ampTone: raw?.ampTone ?? 60,
    compEnabled: Boolean(raw?.compEnabled),
    compPunch: raw?.compPunch ?? 35,
    delayEnabled: Boolean(raw?.delayEnabled),
    delayMix: raw?.delayMix ?? 25,
    delayTime: raw?.delayTime ?? 40,
    reverbEnabled: Boolean(raw?.reverbEnabled),
    reverbSize: raw?.reverbSize ?? 45,
    reverbWet: raw?.reverbWet ?? 25,
  };

  if (Array.isArray(raw?.slots)) {
    return {
      ...base,
      slots: raw.slots.slice(0, MAX_FX_SLOTS).map((s) => ({
        ...s,
        id: s.id || makeFxSlotId(),
      })),
    };
  }

  // Legacy migration (EQ -> Amp -> Compressor -> Delay -> Reverb)
  const slots: FxSlot[] = [];
  if (base.eqEnabled) {
    slots.push(
      createFxSlot("eq3", {
        mix: 100,
        param1: base.eqBass,
        param2: base.eqMid,
        param3: base.eqTreble,
      })
    );
  }
  if (base.ampEnabled) {
    slots.push(
      createFxSlot("guitarAmp", {
        mix: 100,
        param1: base.ampDrive,
        param2: base.ampTone,
      })
    );
  }
  if (base.compEnabled) {
    slots.push(
      createFxSlot("compressor", {
        mix: 100,
        param1: base.compPunch,
      })
    );
  }
  if (base.delayEnabled) {
    slots.push(
      createFxSlot("delay", {
        mix: base.delayMix,
        param1: base.delayTime,
        param2: base.delayMix,
      })
    );
  }
  if (base.reverbEnabled) {
    slots.push(
      createFxSlot("reverb", {
        mix: base.reverbWet,
        param1: base.reverbSize,
        param2: 50,
      })
    );
  }

  return {
    ...base,
    slots,
  };
}

export const FX_PRESETS: FxPresetDefinition[] = [
  {
    id: "lofi-cassette",
    name: "Lo-Fi Cassette",
    tagline: "Warm tape wobble + dusty crunch + cozy room",
    slots: [
      { effect: "tapeWobble", mix: 100, param1: 68, param2: 55 },
      { effect: "bitcrusher", mix: 45, param1: 35, param2: 60 },
      { effect: "reverb", mix: 28, param1: 42, param2: 35 },
    ],
  },
  {
    id: "dreamy-guitar",
    name: "Dreamy Guitar",
    tagline: "Lush chorus + BPM ping-pong + wide hall",
    slots: [
      { effect: "chorus", mix: 55, param1: 65, param2: 32 },
      { effect: "pingPongDelay", mix: 38, param1: 42, param2: 48 },
      { effect: "reverb", mix: 45, param1: 72, param2: 60 },
      { effect: "stereoWidener", mix: 100, param1: 78, param2: 50 },
    ],
  },
  {
    id: "telephone-vocal",
    name: "Telephone Vocal",
    tagline: "Mid-focused radio EQ + light grit + tight punch",
    slots: [
      { effect: "eq3", mix: 100, param1: 5, param2: 88, param3: 12 },
      { effect: "guitarAmp", mix: 55, param1: 28, param2: 42 },
      { effect: "compressor", mix: 100, param1: 65, param2: 50 },
    ],
  },
  {
    id: "punchy-drums",
    name: "Punchy Drums",
    tagline: "Tight drum punch + low-end thump + stereo glue",
    slots: [
      { effect: "compressor", mix: 100, param1: 72, param2: 50 },
      { effect: "eq3", mix: 100, param1: 64, param2: 46, param3: 62 },
      { effect: "stereoWidener", mix: 100, param1: 62, param2: 50 },
    ],
  },
  {
    id: "rock-shred-guitar",
    name: "Rock Shred Guitar",
    tagline: "High-gain amp + bite EQ + stage room",
    slots: [
      { effect: "guitarAmp", mix: 100, param1: 82, param2: 68 },
      { effect: "eq3", mix: 100, param1: 58, param2: 62, param3: 66 },
      { effect: "reverb", mix: 20, param1: 34, param2: 55 },
    ],
  },
  {
    id: "spacey-synth-pad",
    name: "Spacey Synth Pad",
    tagline: "Swirling phaser + 1/4 ping-pong + super wide",
    slots: [
      { effect: "phaser", mix: 55, param1: 35, param2: 58 },
      { effect: "pingPongDelay", mix: 42, param1: 58, param2: 55 },
      { effect: "stereoWidener", mix: 100, param1: 88, param2: 50 },
    ],
  },
  {
    id: "octave-sub-bass",
    name: "Octave Sub Bass",
    tagline: "Blended -12 st sub octave + tight compressor",
    slots: [
      { effect: "pitchShifter", mix: 50, param1: 0, param2: 50 },
      { effect: "compressor", mix: 100, param1: 55, param2: 50 },
    ],
  },
  {
    id: "cinematic-strings",
    name: "Cinematic Strings",
    tagline: "Lush orchestral hall + gentle chorus + wide stereo",
    slots: [
      { effect: "chorus", mix: 28, param1: 42, param2: 24 },
      { effect: "reverb", mix: 44, param1: 74, param2: 58 },
      { effect: "stereoWidener", mix: 100, param1: 72, param2: 50 },
    ],
  },
  {
    id: "epic-brass",
    name: "Epic Brass",
    tagline: "Warm analog punch + tight compression + concert hall",
    slots: [
      { effect: "saturator", mix: 80, param1: 35, param2: 32, param3: 58 },
      { effect: "compressor", mix: 100, param1: 50, param2: 50 },
      { effect: "reverb", mix: 36, param1: 68, param2: 52 },
    ],
  },
  {
    id: "nylon-oud-pluck",
    name: "Nylon / Oud Pluck",
    tagline: "Crisp Spanish guitar articulation + tight studio room",
    slots: [
      { effect: "eq3", mix: 100, param1: 44, param2: 54, param3: 60 },
      { effect: "pingPongDelay", mix: 8, param1: 38, param2: 24 },
      { effect: "reverb", mix: 20, param1: 40, param2: 62 },
    ],
  },
  {
    id: "rock-lead-amp",
    name: "Rock Lead Amp",
    tagline: "High-gain tube sustain + 4x12 cabinet + stereo delay & hall",
    slots: [
      { effect: "guitarAmp", mix: 100, param1: 68, param2: 58, param3: 52 },
      { effect: "eq3", mix: 100, param1: 50, param2: 56, param3: 48 },
      { effect: "pingPongDelay", mix: 28, param1: 42, param2: 40 },
      { effect: "reverb", mix: 30, param1: 74, param2: 52 },
    ],
  },
  {
    id: "electric-bass-punch",
    name: "Electric Bass Punch",
    tagline: "Tight low-end body + harmonic grit + studio compressor",
    slots: [
      { effect: "eq3", mix: 100, param1: 72, param2: 42, param3: 32 },
      { effect: "saturator", mix: 100, param1: 32, param2: 82, param3: 32 },
      { effect: "compressor", mix: 100, param1: 62, param2: 50 },
    ],
  },
  {
    id: "trap-808-drums",
    name: "Trap / 808 Drums",
    tagline: "Punchy saturation + tight glue compression + subtle room",
    slots: [
      { effect: "saturator", mix: 70, param1: 32, param2: 48, param3: 54 },
      { effect: "compressor", mix: 100, param1: 58, param2: 50 },
      { effect: "reverb", mix: 12, param1: 28, param2: 46 },
    ],
  },
  {
    id: "orchestral-staccato",
    name: "Orchestral Staccato",
    tagline: "Crisp rhythmic bite + concert hall depth + stereo width",
    slots: [
      { effect: "eq3", mix: 100, param1: 48, param2: 58, param3: 60 },
      { effect: "compressor", mix: 100, param1: 42, param2: 50 },
      { effect: "reverb", mix: 38, param1: 68, param2: 56 },
      { effect: "stereoWidener", mix: 100, param1: 74, param2: 50 },
    ],
  },
  {
    id: "sub-bass-glue",
    name: "Sub-Bass Glue",
    tagline: "Warm sub harmonics + smooth LPF + tight low-end lock",
    slots: [
      { effect: "saturator", mix: 100, param1: 44, param2: 62, param3: 36 },
      { effect: "filter", mix: 100, param1: 44, param2: 18, param3: 15 },
      { effect: "compressor", mix: 100, param1: 58, param2: 50 },
    ],
  },
  {
    id: "cinematic-drums",
    name: "Cinematic Drums",
    tagline: "Punchy drum bus compression + 75 Hz low-end impact + hall depth",
    slots: [
      { effect: "eq3", mix: 100, param1: 64, param2: 48, param3: 56 },
      { effect: "saturator", mix: 92, param1: 46, param2: 82, param3: 54 },
      { effect: "compressor", mix: 100, param1: 72, param2: 72 },
      { effect: "reverb", mix: 8, param1: 38, param2: 50 },
    ],
  },
  {
    id: "warm-piano-hall",
    name: "Warm Piano Hall",
    tagline: "Gentle studio hall reverb + warm tonal body",
    slots: [
      { effect: "eq3", mix: 100, param1: 54, param2: 50, param3: 46 },
      { effect: "reverb", mix: 32, param1: 48, param2: 38 },
    ],
  },
  {
    id: "lush-synth-space",
    name: "Lush Synth Space",
    tagline: "Subtle chorus shimmer + warm low-pass polish + hall space",
    slots: [
      { effect: "filter", mix: 100, param1: 78, param2: 12, param3: 15 },
      { effect: "chorus", mix: 30, param1: 45, param2: 28 },
      { effect: "reverb", mix: 36, param1: 58, param2: 44 },
    ],
  },
];

export function buildFxParamsFromPreset(presetId: string): FxParams | null {
  const preset = FX_PRESETS.find((p) => p.id === presetId);
  if (!preset) return null;
  const slots = preset.slots.slice(0, MAX_FX_SLOTS).map((s) =>
    createFxSlot(s.effect, {
      mix: s.mix,
      param1: s.param1,
      param2: s.param2,
      param3: s.param3 ?? 50,
    })
  );
  return normalizeFxParams({ bypassed: false, slots });
}
