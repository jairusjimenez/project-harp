import type { FxParams, MicSettings, TrackPreset } from "../types/daw";

export interface PresetMeta {
  preset: TrackPreset;
  label: string;
  subtitle: string;
  color: string;
  tint: string;
  defaultInstrumentId: string;
}

export const TRACK_PRESETS: Record<TrackPreset, PresetMeta> = {
  drums: {
    preset: "drums",
    label: "Drums",
    subtitle: "12 beat pads (A–K + Z–V)",
    color: "#F59E0B",
    tint: "rgba(245, 158, 11, 0.16)",
    defaultInstrumentId: "gm-drums-standard",
  },
  piano: {
    preset: "piano",
    label: "Piano",
    subtitle: "Keys, melodies & chords",
    color: "#38BDF8",
    tint: "rgba(56, 189, 248, 0.16)",
    defaultInstrumentId: "gm-piano-grand",
  },
  guitar: {
    preset: "guitar",
    label: "Guitar",
    subtitle: "Acoustic & electric + Strum",
    color: "#34D399",
    tint: "rgba(52, 211, 153, 0.16)",
    defaultInstrumentId: "gm-aguitar-steel",
  },
  bass: {
    preset: "bass",
    label: "Bass",
    subtitle: "Low-end grooves & 808s",
    color: "#F97316",
    tint: "rgba(249, 115, 22, 0.16)",
    defaultInstrumentId: "gm-bass-finger",
  },
  strings: {
    preset: "strings",
    label: "Strings & Harp",
    subtitle: "Orchestral strings, cello & harp",
    color: "#F472B6",
    tint: "rgba(244, 114, 182, 0.16)",
    defaultInstrumentId: "gm-strings-ensemble",
  },
  brass: {
    preset: "brass",
    label: "Brass & Winds",
    subtitle: "Horns, trumpets, choir & flute",
    color: "#FBBF24",
    tint: "rgba(251, 191, 36, 0.16)",
    defaultInstrumentId: "gm-brass-section",
  },
  synth: {
    preset: "synth",
    label: "Synth",
    subtitle: "Leads, pads & cinematic FX",
    color: "#A78BFA",
    tint: "rgba(167, 139, 250, 0.16)",
    defaultInstrumentId: "gm-synth-saw",
  },
  mic: {
    preset: "mic",
    label: "Mic",
    subtitle: "Vocals, mic & direct guitar",
    color: "#FB7185",
    tint: "rgba(251, 113, 133, 0.16)",
    defaultInstrumentId: "gm-piano-grand",
  },
  fx: {
    preset: "fx",
    label: "FX",
    subtitle: "Reverb, delay & tone",
    color: "#C084FC",
    tint: "rgba(192, 132, 252, 0.16)",
    defaultInstrumentId: "gm-synth-pad",
  },
};

export const PRESET_ORDER: TrackPreset[] = [
  "drums",
  "piano",
  "guitar",
  "bass",
  "strings",
  "brass",
  "synth",
  "mic",
  "fx",
];

export const DEFAULT_FX: FxParams = {
  bypassed: false,
  slots: [],
  eqEnabled: false,
  eqBass: 50,
  eqMid: 50,
  eqTreble: 50,
  ampEnabled: false,
  ampDrive: 45,
  ampTone: 60,
  compEnabled: false,
  compPunch: 35,
  delayEnabled: false,
  delayMix: 25,
  delayTime: 40,
  reverbEnabled: false,
  reverbSize: 45,
  reverbWet: 25,
};

export const DEFAULT_MIC: MicSettings = {
  armed: false,
  monitor: false,
  countIn: true,
  gain: 75,
  inputDevice: null,
  latencyOffsetMs: 0,
};
