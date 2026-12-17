import { DEFAULT_FX, DEFAULT_MIC, TRACK_PRESETS } from "../lib/presets";
import type { ProjectFile } from "../types/daw";
import garageRockJson from "./garage-rock.project.json";
import hipHopBeatJson from "./hip-hop-beat.project.json";
import lofiChillJson from "./lofi-chill.project.json";

export type StarterTemplateId =
  | "blank"
  | "lofi-chill"
  | "hip-hop-beat"
  | "garage-rock";

export interface StarterTemplateMeta {
  id: StarterTemplateId;
  name: string;
  bpm: number;
  bars: number | null;
  accent: string;
  description: string;
  instruments: Array<{ label: string; color: string }>;
  fxHighlight: string | null;
  buildProject: () => ProjectFile;
}

export function createBlankProject(): ProjectFile {
  return {
    schemaVersion: 1,
    name: "Untitled Beat",
    bpm: 120,
    masterVolume: 88,
    loopEnabled: false,
    loopStartBeat: 0,
    loopEndBeat: 16,
    defaultSelectedTrackId: "track-drums-1",
    tracks: [
      {
        id: "track-drums-1",
        name: "Drums",
        preset: "drums",
        instrumentId: "gm-drums-standard",
        midiChannel: 9,
        color: TRACK_PRESETS.drums.color,
        muted: false,
        solo: false,
        volume: 88,
        pan: 0,
        octave: 4,
        strumEnabled: false,
        oneKeyChords: false,
        chordMode: "auto",
        notes: [],
        audioClips: [],
        fx: { ...DEFAULT_FX },
        mic: { ...DEFAULT_MIC },
      },
      {
        id: "track-piano-1",
        name: "Piano",
        preset: "piano",
        instrumentId: "gm-piano-grand",
        midiChannel: 0,
        color: TRACK_PRESETS.piano.color,
        muted: false,
        solo: false,
        volume: 80,
        pan: 0,
        octave: 4,
        strumEnabled: false,
        oneKeyChords: false,
        chordMode: "auto",
        notes: [],
        audioClips: [],
        fx: { ...DEFAULT_FX },
        mic: { ...DEFAULT_MIC },
      },
    ],
  };
}

function cloneProject(raw: ProjectFile): ProjectFile {
  return {
    ...raw,
    tracks: raw.tracks.map((t) => ({
      ...t,
      notes: t.notes.map((n) => ({ ...n })),
      audioClips: t.audioClips.map((c) => ({ ...c, peaks: [...c.peaks] })),
      fx: { ...t.fx },
      mic: { ...t.mic },
    })),
  };
}

export const STARTER_TEMPLATES: StarterTemplateMeta[] = [
  {
    id: "blank",
    name: "Blank Project",
    bpm: 120,
    bars: null,
    accent: "#94A3B8",
    description:
      "Start from a clean canvas with empty Drums and Piano tracks ready for your own ideas.",
    instruments: [
      { label: "Drums", color: "#F59E0B" },
      { label: "Piano", color: "#38BDF8" },
    ],
    fxHighlight: null,
    buildProject: createBlankProject,
  },
  {
    id: "lofi-chill",
    name: "Lo-Fi Chill",
    bpm: 80,
    bars: 4,
    accent: "#38BDF8",
    description:
      "Laid-back swung drums, warm Rhodes 7th chords, and a deep fingered bassline for late-night beats.",
    instruments: [
      { label: "Drums", color: "#F59E0B" },
      { label: "Electric Piano", color: "#38BDF8" },
      { label: "Finger Bass", color: "#F97316" },
    ],
    fxHighlight: "Reverb + Warm EQ on Piano",
    buildProject: () => cloneProject(lofiChillJson as ProjectFile),
  },
  {
    id: "hip-hop-beat",
    name: "Hip-Hop Beat",
    bpm: 92,
    bars: 4,
    accent: "#F59E0B",
    description:
      "Punchy boom-bap drum groove paired with a moody minor piano progression and heavy bass.",
    instruments: [
      { label: "Boom-Bap Drums", color: "#F59E0B" },
      { label: "Acoustic Piano", color: "#38BDF8" },
      { label: "Sub Bass", color: "#F97316" },
    ],
    fxHighlight: 'Compressor "Punch" on Drums',
    buildProject: () => cloneProject(hipHopBeatJson as ProjectFile),
  },
  {
    id: "garage-rock",
    name: "Garage Rock",
    bpm: 124,
    bars: 4,
    accent: "#2DD4BF",
    description:
      "Driving rock drums, strummed power chords through overdrive, and a relentless picked bassline.",
    instruments: [
      { label: "Rock Drums", color: "#F59E0B" },
      { label: "Electric Guitar", color: "#2DD4BF" },
      { label: "Picked Bass", color: "#F97316" },
    ],
    fxHighlight: "Guitar Amp Overdrive + Strum",
    buildProject: () => cloneProject(garageRockJson as ProjectFile),
  },
];

export function getStarterTemplateById(
  id: StarterTemplateId
): StarterTemplateMeta | undefined {
  return STARTER_TEMPLATES.find((t) => t.id === id);
}
