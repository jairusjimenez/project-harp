import { ask, open } from "@tauri-apps/plugin-dialog";
import { create } from "zustand";
import {
  areTracksCompatibleForClip,
  buildScheduledMidiFadeRegionsForTracks,
  clampFadePair,
  cloneAudioClipAt,
  cloneMidiClipAt,
  duplicateAudioClips,
  duplicateMidiClips,
  flattenMidiClipsToNotes,
  getAudioClipEffectiveDurationBeats,
  getAudioClipEffectiveDurationSecs,
  hydrateTrackMidiClips,
  loopDragAudioClip as applyLoopDragAudioClip,
  loopDragMidiClip as applyLoopDragMidiClip,
  projectClipsToEditableNotes,
  reconcileGlobalNotesIntoClips,
  SECTION_MARKER_PRESETS,
  snapMarkerBeat,
  sortSectionMarkers,
  splitAudioClipAtBeat,
  splitMidiClipAtBeat,
  trimAudioClipLeft,
  trimAudioClipRight,
  trimMidiClipLeft,
  trimMidiClipRight,
} from "../lib/arrangement";
import { audioApi, isTauriRuntime } from "../lib/audioApi";
import {
  AUTOMATION_PRESETS,
  buildAutomationPreset,
  getTrackAutomationLane,
  moveAutomationPoint,
  removeAutomationPoint,
  sanitizeAutomationPoints,
  setTrackAutomationLanePoints,
  upsertAutomationPoint,
} from "../lib/automation";
import {
  buildFxParamsFromPreset,
  createFxSlot,
  FX_PRESETS,
  MAX_FX_SLOTS,
  normalizeFxParams,
} from "../lib/fxCatalog";
import {
  drumNoteToLabel,
  findInstrumentIdForGm,
  getInstrumentById,
  isSfzInstrumentId,
  midiToNoteName,
  setLoadedSoundFontPresets,
  syncLoadedSfzInstruments,
} from "../lib/instruments";
import { liveRecordingBuffer } from "../lib/liveRecordingBuffer";
import { playbackClock } from "../lib/playbackClock";
import { DEFAULT_FX, DEFAULT_MIC, TRACK_PRESETS } from "../lib/presets";
import {
  canTrackRecordAudio,
  clampInputLatencyOffsetMs,
  computeCountInBeatDurationMs,
  computeEffectiveLatencyShiftMs,
  DEFAULT_INPUT_LATENCY_OFFSET_MS,
  findArmedAudioTrack,
} from "../lib/recording";
import {
  clearTrackActiveContent,
  effectiveTrackSidechainDuck,
  formatHybridDisplayScore,
  isExportableMidiTrack,
  isTrackAudioActive,
  isTrackMidiActive,
} from "../lib/smartHybrid";
import {
  isDrumPitchAudible,
  isDrumTrackForPitchFilter,
  togglePitchInList,
} from "../lib/stepSequencer";
export { isTrackAudioActive, isTrackMidiActive } from "../lib/smartHybrid";
import {
  createBlankProject,
  getStarterTemplateById,
  type StarterTemplateId,
} from "../templates";
import type {
  AudioClip,
  AudioInputDevice,
  AutomationPresetId,
  AutomationTarget,
  AutomationViewMode,
  ChordMode,
  CountInState,
  FxEffectType,
  FxLibraryItem,
  FxParams,
  FxSlot,
  HumanizeStyle,
  HybridStemSnapshot,
  ImportedSongResult,
  LiveRecordingClip,
  MicLivePeaksEvent,
  MicSettings,
  MidiClip,
  MidiExportResult,
  MixdownRequest,
  ParsedMidiFile,
  ProjectFile,
  ScheduledAudioClipInput,
  ScheduledControlEvent,
  ScheduledMidiFadeRegion,
  ScheduledNote,
  SectionMarker,
  SelectedClipRef,
  SoundFontPresetInfo,
  SoundFontStatus,
  Track,
  TrackNote,
  TrackPreset,
} from "../types/daw";

const MAX_HISTORY = 50;
const MAX_AUDIO_BUSES = 32;
export const TOTAL_BARS = 32;
export const BEATS_PER_BAR = 4;
export const TOTAL_BEATS = TOTAL_BARS * BEATS_PER_BAR;
export const SNAP_SUBDIVISION_BEATS = 0.25; // 16th-note snap grid
export const DEFAULT_SMART_HYBRID_THRESHOLD = 82;
const SMART_HYBRID_THRESHOLD_KEY = "project-harp:smart-hybrid-threshold";

export function clampSmartHybridThreshold(value: number): number {
  if (!Number.isFinite(value)) return DEFAULT_SMART_HYBRID_THRESHOLD;
  return Math.round(Math.max(50, Math.min(99, value)));
}

function loadSmartHybridThreshold(): number {
  try {
    if (typeof window === "undefined") return DEFAULT_SMART_HYBRID_THRESHOLD;
    const raw = window.localStorage.getItem(SMART_HYBRID_THRESHOLD_KEY);
    if (!raw || !raw.trim()) return DEFAULT_SMART_HYBRID_THRESHOLD;
    const parsed = Number(raw);
    return clampSmartHybridThreshold(parsed);
  } catch {
    return DEFAULT_SMART_HYBRID_THRESHOLD;
  }
}

/** Computes an audio clip's beat duration, locking to originalBpm when syncToBpm is enabled. */
export function getAudioClipDurationBeats(
  clip: Pick<AudioClip, "durationSecs" | "loopTotalSecs" | "originalBpm" | "syncToBpm">,
  projectBpm: number
): number {
  return getAudioClipEffectiveDurationBeats(clip, projectBpm);
}

/** Computes dynamic bar count so full 3–5 min imported songs never clip at Bar 32. */
export function computeTimelineTotalBars(
  tracks: Track[],
  bpm: number,
  markers: SectionMarker[] = []
): number {
  let longestBeat = TOTAL_BEATS;
  for (const track of tracks) {
    for (const n of track.notes) {
      const end = n.startBeat + n.durationBeats;
      if (end > longestBeat) longestBeat = end;
    }
    if (track.midiClips) {
      for (const mc of track.midiClips) {
        const end = mc.startBeat + mc.lengthBeats;
        if (end > longestBeat) longestBeat = end;
      }
    }
    for (const clip of track.audioClips) {
      const end = clip.startBeat + getAudioClipEffectiveDurationBeats(clip, bpm);
      if (end > longestBeat) longestBeat = end;
    }
  }
  for (const marker of markers) {
    const end = marker.beat + BEATS_PER_BAR;
    if (end > longestBeat) longestBeat = end;
  }
  const neededBars = Math.ceil(longestBeat / BEATS_PER_BAR) + 4;
  return Math.max(TOTAL_BARS, Math.min(512, neededBars));
}

interface HistorySnapshot {
  tracks: Track[];
  markers: SectionMarker[];
  selectedTrackId: string | null;
  bpm: number;
}

export type DockTab =
  | "instrument"
  | "pianoRoll"
  | "fx"
  | "extractor"
  | "library"
  | "plugins";

export type DrumDockView = "sequencer" | "pads";

export interface PianoRollFocusRequest {
  trackId: string;
  beat?: number;
  pitch?: number;
  seq: number;
}

interface DawState {
  // Musical project state (participates in Undo/Redo)
  tracks: Track[];
  markers: SectionMarker[];
  selectedTrackId: string | null;
  selectedNoteId: string | null;
  selectedNoteIds: string[];
  selectedClipId: string | null;
  selectedClips: SelectedClipRef[];
  pianoRollFocusRequest: PianoRollFocusRequest | null;
  bpm: number;
  musicalKey: string | null;
  highlightScaleKeys: boolean;
  masterVolume: number; // 0..100
  projectName: string;
  projectDir: string | null;
  isDirty: boolean;

  // Transport & UI state (low-frequency flags only — playhead lives in playbackClock)
  isPlaying: boolean;
  isRecording: boolean;
  metronomeEnabled: boolean;
  loopEnabled: boolean;
  loopStartBeat: number;
  loopEndBeat: number;
  snapEnabled: boolean;
  zoom: number; // pixels per beat (24..128)
  audioBackend: string;
  soundfont: SoundFontStatus;
  soundfontPresets: SoundFontPresetInfo[];
  micDevices: AudioInputDevice[];
  activeInputDevice: string | null;
  countInEnabled: boolean;
  inputLatencyOffsetMs: number;
  countInState: CountInState | null;
  liveRecording: LiveRecordingClip | null;
  toastMessage: string | null;
  activeDockTab: DockTab;
  drumDockView: DrumDockView;
  trackAutomationView: Record<string, AutomationViewMode>;

  // Undo / Redo stacks
  past: HistorySnapshot[];
  future: HistorySnapshot[];

  // Actions
  initAudioSync: () => Promise<void>;
  togglePlay: () => Promise<void>;
  stopTransport: () => Promise<void>;
  toggleRecord: () => void;
  cancelCountIn: () => void;
  setCountInEnabled: (enabled: boolean) => void;
  setInputLatencyOffsetMs: (ms: number) => void;
  selectGlobalInputDevice: (deviceName: string | null) => Promise<void>;
  toggleArmTrack: (trackId: string) => void;
  toggleMetronome: () => Promise<void>;
  setLoopRegion: (
    enabled: boolean,
    startBeat?: number,
    endBeat?: number
  ) => Promise<void>;
  toggleLoop: () => Promise<void>;
  seekToBeat: (beat: number) => Promise<void>;
  setBpm: (bpm: number, recordHistory?: boolean) => Promise<void>;
  setMusicalKey: (key: string | null) => void;
  toggleHighlightScaleKeys: () => void;
  toggleSnap: () => void;
  setZoom: (zoom: number) => void;

  selectTrack: (trackId: string) => void;
  setActiveDockTab: (tab: DockTab) => void;
  setDrumDockView: (view: DrumDockView) => void;
  openPianoRoll: (
    trackId: string,
    focus?: { beat?: number; pitch?: number }
  ) => void;
  renameProject: (name: string) => void;
  selectNote: (noteId: string | null) => void;
  selectNotes: (noteIds: string[]) => void;
  selectClip: (clipId: string | null) => void;
  selectClips: (refs: SelectedClipRef[]) => void;
  toggleClipSelection: (ref: SelectedClipRef) => void;
  addSectionMarker: (beat: number, name?: string, color?: string) => void;
  updateSectionMarker: (
    id: string,
    patch: Partial<Omit<SectionMarker, "id">>,
    commitHistory?: boolean
  ) => void;
  moveSectionMarker: (
    id: string,
    nextBeat: number,
    commitHistory?: boolean
  ) => void;
  deleteSectionMarker: (id: string) => void;
  moveMidiClip: (
    trackId: string,
    clipId: string,
    nextStartBeat: number,
    commitHistory?: boolean,
    syncNow?: boolean,
    bypassSnap?: boolean
  ) => void;
  trimMidiClip: (
    trackId: string,
    clipId: string,
    edge: "left" | "right",
    nextValue: number,
    syncNow?: boolean
  ) => void;
  loopDragMidiClip: (
    trackId: string,
    clipId: string,
    nextLengthBeats: number,
    syncNow?: boolean
  ) => void;
  setMidiClipFades: (
    trackId: string,
    clipId: string,
    fadeInBeats: number,
    fadeOutBeats: number,
    syncNow?: boolean
  ) => void;
  deleteMidiClip: (trackId: string, clipId: string) => void;
  loopDragAudioClip: (
    trackId: string,
    clipId: string,
    nextTotalSecs: number,
    syncNow?: boolean
  ) => void;
  trimAudioClipEdge: (
    trackId: string,
    clipId: string,
    edge: "left" | "right",
    nextValue: number,
    syncNow?: boolean
  ) => void;
  setAudioClipFades: (
    trackId: string,
    clipId: string,
    fadeInSecs: number,
    fadeOutSecs: number,
    syncNow?: boolean
  ) => void;
  splitSelectedClipsAtPlayhead: (freeUnsnapped?: boolean) => void;
  duplicateSelectedClips: () => void;
  deleteSelectedClips: () => void;
  cloneClipToTrack: (
    sourceTrackId: string,
    clipId: string,
    kind: "audio" | "midi",
    targetTrackId: string,
    nextStartBeat: number
  ) => void;
  addTrack: (preset: TrackPreset) => void;
  removeTrack: (trackId: string) => void;
  renameTrack: (trackId: string, name: string) => void;
  setTrackInstrument: (trackId: string, instrumentId: string) => void;
  setTrackSidechainDuck: (trackId: string, amount: number) => void;
  syncAllBusSfz: () => Promise<void>;
  missingSfzPackIds: string[];
  dismissMissingSfzBanner: () => void;
  setTrackDockOptions: (
    trackId: string,
    patch: Partial<{
      octave: number;
      strumEnabled: boolean;
      oneKeyChords: boolean;
      chordMode: ChordMode;
    }>
  ) => void;
  toggleMute: (trackId: string) => void;
  toggleSolo: (trackId: string) => void;
  toggleDrumPitchMute: (trackId: string, pitch: number) => void;
  toggleDrumPitchSolo: (trackId: string, pitch: number) => void;
  setTrackVolume: (trackId: string, volume: number) => void;
  setTrackPan: (trackId: string, pan: number) => void;
  setMasterVolume: (volume: number) => void;
  updateTrackFx: (trackId: string, patch: Partial<FxParams>) => void;
  addTrackFxSlot: (trackId: string, effect: FxEffectType) => void;
  removeTrackFxSlot: (trackId: string, slotId: string) => void;
  updateTrackFxSlot: (
    trackId: string,
    slotId: string,
    patch: Partial<Omit<FxSlot, "id" | "effect">>
  ) => void;
  moveTrackFxSlot: (
    trackId: string,
    slotId: string,
    direction: -1 | 1
  ) => void;
  applyTrackFxPreset: (trackId: string, presetId: string) => void;
  clearTrackFx: (trackId: string) => void;
  setTrackAutomationView: (trackId: string, mode: AutomationViewMode) => void;
  upsertTrackAutomationPoint: (
    trackId: string,
    target: AutomationTarget,
    beat: number,
    value: number,
    commitHistory?: boolean
  ) => number;
  moveTrackAutomationPoint: (
    trackId: string,
    target: AutomationTarget,
    index: number,
    beat: number,
    value: number,
    commitHistory?: boolean
  ) => number;
  removeTrackAutomationPoint: (
    trackId: string,
    target: AutomationTarget,
    index: number
  ) => void;
  applyTrackAutomationPreset: (
    trackId: string,
    presetId: AutomationPresetId
  ) => void;
  clearTrackAutomationLane: (trackId: string, target: AutomationTarget) => void;
  updateTrackMic: (trackId: string, patch: Partial<MicSettings>) => void;
  buildMixdownRequest: (bitrateKbps?: number) => MixdownRequest;
  saveProject: (saveAs?: boolean) => Promise<void>;
  openProject: () => Promise<void>;
  loadTemplate: (templateId: StarterTemplateId) => Promise<boolean>;
  importSongStems: (
    result: ImportedSongResult,
    options?: { applyDetectedBpm?: boolean; includeMidiTracks?: boolean }
  ) => Promise<void>;
  extractingStemTrackIds: Record<string, boolean>;
  extractStemMidi: (trackId: string) => Promise<void>;
  toggleHybridTrackMode: (trackId: string) => Promise<void>;
  smartHybridThreshold: number;
  setSmartHybridThreshold: (threshold: number) => void;
  importMidiFile: (
    parsed: ParsedMidiFile,
    options?: { applyDetectedBpm?: boolean; autoApplyFx?: boolean }
  ) => Promise<void>;
  exportProjectMidi: (destPath: string) => Promise<MidiExportResult>;
  refreshMicDevices: () => Promise<void>;
  selectMicDevice: (trackId: string, deviceName: string | null) => Promise<void>;
  appendLiveRecordingPeaks: (ev: MicLivePeaksEvent) => void;

  // Live recording & note/clip editing
  recordNotes: (
    trackId: string,
    entries: Array<{
      pitch: number;
      startBeat: number;
      durationBeats: number;
      velocity?: number;
      label?: string;
    }>
  ) => void;
  addQuickNote: (trackId: string, rawBeat: number) => void;
  moveNote: (
    trackId: string,
    noteId: string,
    newStartBeat: number,
    commitHistory?: boolean,
    syncNow?: boolean
  ) => void;
  moveAudioClip: (
    trackId: string,
    clipId: string,
    newStartBeat: number,
    commitHistory?: boolean,
    syncNow?: boolean,
    bypassSnap?: boolean
  ) => void;
  trimAudioClip: (
    trackId: string,
    clipId: string,
    nextStartBeat: number,
    nextTrimStartSecs: number,
    nextDurationSecs: number,
    syncNow?: boolean
  ) => void;
  commitSequencerSync: () => void;
  deleteAudioClip: (trackId: string, clipId: string) => void;
  toggleClipSyncToBpm: (trackId: string, clipId: string) => void;
  setClipPitchSemitones: (
    trackId: string,
    clipId: string,
    semitones: number,
    recordHistory?: boolean
  ) => void;
  dropFxClipOnTimeline: (item: FxLibraryItem, targetTrackId?: string) => void;
  pushHistoryCheckpoint: () => void;
  deleteNote: (trackId: string, noteId: string) => void;
  deleteSelectedNotes: (trackId: string) => void;
  commitTrackNotes: (
    trackId: string,
    nextNotes: TrackNote[],
    options?: {
      selectedNoteIds?: string[];
      recordHistory?: boolean;
      toast?: string;
    }
  ) => void;
  previewTrackNotesSync: (trackId: string, draftNotes: TrackNote[]) => void;
  clearTrackNotes: (trackId: string) => void;
  humanizeTrack: (
    trackId: string,
    amount: number,
    style: HumanizeStyle
  ) => Promise<void>;

  undo: () => void;
  redo: () => void;
  setSoundFontStatus: (status: SoundFontStatus) => void;
  refreshSoundFontPresets: () => Promise<void>;
  showToast: (message: string) => void;
  clearToast: () => void;
}

let nextIdCounter = 100;
function makeId(prefix: string): string {
  nextIdCounter += 1;
  return `${prefix}-${nextIdCounter}`;
}

export function snapBeat(
  beat: number,
  snapEnabled: boolean,
  maxBeats: number = TOTAL_BEATS
): number {
  const upper = Math.max(TOTAL_BEATS, maxBeats) - 0.25;
  const safe = Math.max(0, Math.min(upper, beat));
  if (!snapEnabled) {
    return Math.round(safe * 100) / 100;
  }
  return Math.round(safe / SNAP_SUBDIVISION_BEATS) * SNAP_SUBDIVISION_BEATS;
}

function cloneTracks(tracks: Track[]): Track[] {
  return tracks.map((t) => ({
    ...t,
    mutedDrumPitches: t.mutedDrumPitches ? [...t.mutedDrumPitches] : undefined,
    soloDrumPitches: t.soloDrumPitches ? [...t.soloDrumPitches] : undefined,
    notes: t.notes.map((n) => ({ ...n })),
    midiClips: t.midiClips
      ? t.midiClips.map((mc) => ({
          ...mc,
          notes: mc.notes.map((n) => ({ ...n })),
        }))
      : undefined,
    controlEvents: t.controlEvents
      ? t.controlEvents.map((c) => ({ beat: c.beat, kind: { ...c.kind } }))
      : undefined,
    audioClips: t.audioClips.map((c) => ({ ...c, peaks: [...c.peaks] })),
    automationLanes: t.automationLanes
      ? t.automationLanes.map((lane) => ({
          target: lane.target,
          points: lane.points.map((pt) => ({ ...pt })),
        }))
      : undefined,
    fx: {
      ...t.fx,
      slots: t.fx.slots ? t.fx.slots.map((s) => ({ ...s })) : undefined,
    },
    mic: { ...t.mic },
  }));
}

function cloneMarkers(markers: SectionMarker[]): SectionMarker[] {
  return markers.map((m) => ({ ...m }));
}

function makeSnapshot(
  state: Pick<DawState, "tracks" | "markers" | "selectedTrackId" | "bpm">
): HistorySnapshot {
  return {
    tracks: cloneTracks(state.tracks),
    markers: cloneMarkers(state.markers),
    selectedTrackId: state.selectedTrackId,
    bpm: state.bpm,
  };
}

function ensureTrackMidiClips(track: Track): Track {
  if (track.midiClips && track.midiClips.length > 0) {
    const editable = projectClipsToEditableNotes(track.midiClips);
    return { ...track, notes: editable };
  }
  if (track.notes.length > 0) {
    const midiClips = hydrateTrackMidiClips(track, () => makeId("mclip"));
    return {
      ...track,
      midiClips,
      notes: projectClipsToEditableNotes(midiClips),
    };
  }
  return { ...track, midiClips: track.midiClips ?? [] };
}

function withUpdatedMidiClips(track: Track, nextMidiClips: MidiClip[]): Track {
  return {
    ...track,
    midiClips: nextMidiClips,
    notes: projectClipsToEditableNotes(nextMidiClips),
  };
}

function withReconciledTrackNotes(track: Track, nextGlobalNotes: TrackNote[]): Track {
  const baseClips = hydrateTrackMidiClips(track, () => makeId("mclip"));
  const nextMidiClips = reconcileGlobalNotesIntoClips(
    baseClips,
    nextGlobalNotes,
    track.name,
    () => makeId("mclip")
  );
  return {
    ...track,
    midiClips: nextMidiClips,
    notes: projectClipsToEditableNotes(nextMidiClips),
  };
}

function getTrackPlayableNotes(track: Track): TrackNote[] {
  if (track.midiClips && track.midiClips.length > 0) {
    return flattenMidiClipsToNotes(track.midiClips);
  }
  return track.notes;
}

function pushPast(state: DawState): HistorySnapshot[] {
  const next = [...state.past, makeSnapshot(state)];
  return next.length > MAX_HISTORY ? next.slice(next.length - MAX_HISTORY) : next;
}

/** Compiles all instrument tracks into a flat sorted list for Rust's lock-free sequencer.
 * Volume, Pan, Mute, and Solo are applied in real time on each bus inside Rust's SharedMixer. */
function buildScheduledNotes(tracks: Track[]): ScheduledNote[] {
  const scheduled: ScheduledNote[] = [];

  for (const track of tracks) {
    if (!isTrackMidiActive(track)) continue;

    const inst = getInstrumentById(track.instrumentId);
    const isDrumTrack = isDrumTrackForPitchFilter(track.preset, inst.isDrum);
    const playableNotes = getTrackPlayableNotes(track);

    for (const note of playableNotes) {
      if (isDrumTrack && !isDrumPitchAudible(track, note.pitch)) continue;
      scheduled.push({
        channel: track.midiChannel,
        bank: inst.bank,
        program: inst.program,
        isDrum: inst.isDrum,
        note: note.pitch,
        velocity: Math.max(1, Math.min(127, Math.round(note.velocity))),
        startBeat: note.startBeat,
        durationBeats: note.durationBeats,
      });
    }
  }

  scheduled.sort((a, b) => a.startBeat - b.startBeat);
  return scheduled;
}

function buildScheduledMidiFades(tracks: Track[]): ScheduledMidiFadeRegion[] {
  return buildScheduledMidiFadeRegionsForTracks(tracks);
}

function buildScheduledControls(tracks: Track[]): ScheduledControlEvent[] {
  const scheduled: ScheduledControlEvent[] = [];

  for (const track of tracks) {
    if (!isTrackMidiActive(track)) continue;
    if (!track.controlEvents || track.controlEvents.length === 0) continue;

    for (const ev of track.controlEvents) {
      scheduled.push({
        channel: track.midiChannel,
        beat: ev.beat,
        kind: ev.kind,
      });
    }
  }

  scheduled.sort((a, b) => a.beat - b.beat);
  return scheduled;
}

function buildScheduledAudioClips(tracks: Track[]): ScheduledAudioClipInput[] {
  const scheduled: ScheduledAudioClipInput[] = [];

  for (const track of tracks) {
    if (!isTrackAudioActive(track) || track.audioClips.length === 0) continue;

    for (const clip of track.audioClips) {
      scheduled.push({
        clipId: clip.id,
        filePath: clip.filePath,
        startBeat: clip.startBeat,
        trimStartSecs: clip.trimStartSecs,
        durationSecs: clip.durationSecs,
        loopTotalSecs: clip.loopTotalSecs ?? null,
        loopPhaseOffsetSecs: clip.loopPhaseOffsetSecs ?? 0,
        fadeInSecs: clip.fadeInSecs ?? 0,
        fadeOutSecs: clip.fadeOutSecs ?? 0,
        gain: 1.0,
        trackBus: track.midiChannel,
        originalBpm: clip.originalBpm ?? null,
        syncToBpm: Boolean(clip.syncToBpm),
        pitchSemitones: clip.pitchSemitones ?? 0,
      });
    }
  }
  return scheduled;
}

function syncAllTrackFx(tracks: Track[]): void {
  for (const track of tracks) {
    audioApi.setTrackFx(track.midiChannel, track.fx);
  }
}

function syncAllTrackMix(tracks: Track[]): void {
  // Reset any unused bus slots so removed tracks don't leave stale solo flags.
  const activeBuses = new Set<number>();
  for (const track of tracks) {
    const bus = track.midiChannel;
    activeBuses.add(bus);
    audioApi.setTrackMix(
      bus,
      track.volume,
      track.pan,
      track.muted,
      track.solo,
      effectiveTrackSidechainDuck(track),
      track.hallSend ?? 0
    );
  }
  for (let bus = 0; bus < MAX_AUDIO_BUSES; bus++) {
    if (!activeBuses.has(bus)) {
      audioApi.setTrackMix(bus, 85, 0, false, false, 0, 0);
    }
  }
}

function syncAllTrackAutomation(tracks: Track[]): void {
  const payload = tracks.map((track) => ({
    bus: track.midiChannel,
    lanes: (track.automationLanes ?? []).filter((lane) => lane.points.length > 0),
  }));
  audioApi.syncAutomationLanes(payload);
}

function syncSequencer(tracks: Track[]): void {
  audioApi.syncSequencerNotes(buildScheduledNotes(tracks));
  audioApi.syncSequencerControls(buildScheduledControls(tracks));
  audioApi.syncMidiFadeRegions(buildScheduledMidiFades(tracks));
  audioApi.syncAudioClips(buildScheduledAudioClips(tracks));
  syncAllTrackFx(tracks);
  syncAllTrackAutomation(tracks);
  syncAllTrackMix(tracks);
}

function syncActiveMonitorRouting(
  tracks: Track[],
  selectedTrackId: string | null
): void {
  const armed = findArmedAudioTrack(tracks, selectedTrackId);
  const monitored =
    armed && armed.mic.monitor
      ? armed
      : tracks.find((t) => canTrackRecordAudio(t) && t.mic.monitor) ?? armed;
  if (monitored) {
    audioApi.setMicSettings(
      monitored.mic.gain,
      monitored.mic.monitor,
      monitored.mic.monitor ? monitored.midiChannel : null
    );
  } else {
    audioApi.setMicSettings(75, false, null);
  }
}

const COUNT_IN_STORAGE_KEY = "harp:countInEnabled";
const INPUT_LATENCY_STORAGE_KEY = "harp:inputLatencyOffsetMs";

function loadCountInEnabled(): boolean {
  try {
    if (typeof window === "undefined") return true;
    const raw = window.localStorage.getItem(COUNT_IN_STORAGE_KEY);
    if (raw === null) return true;
    return raw === "true";
  } catch {
    return true;
  }
}

function loadInputLatencyOffsetMs(): number {
  try {
    if (typeof window === "undefined") return DEFAULT_INPUT_LATENCY_OFFSET_MS;
    const raw = window.localStorage.getItem(INPUT_LATENCY_STORAGE_KEY);
    if (raw === null) return DEFAULT_INPUT_LATENCY_OFFSET_MS;
    return clampInputLatencyOffsetMs(Number(raw));
  } catch {
    return DEFAULT_INPUT_LATENCY_OFFSET_MS;
  }
}

let livePeaksListenerReady = false;
let countInGeneration = 0;
let countInTimerId: number | null = null;

function clearCountInTimer(): void {
  if (countInTimerId !== null) {
    window.clearTimeout(countInTimerId);
    countInTimerId = null;
  }
}

function waitCountInMs(ms: number, gen: number): Promise<boolean> {
  return new Promise((resolve) => {
    clearCountInTimer();
    countInTimerId = window.setTimeout(() => {
      countInTimerId = null;
      resolve(countInGeneration === gen);
    }, Math.max(50, ms));
  });
}

function pickNextChannel(tracks: Track[]): number {
  const used = new Set(tracks.map((t) => t.midiChannel));
  for (let ch = 0; ch < MAX_AUDIO_BUSES; ch++) {
    if (ch === 9) continue; // Bus 9 reserved for primary drums
    if (!used.has(ch)) return ch;
  }
  return 0;
}

function pickDrumChannel(tracks: Track[]): number {
  const used = new Set(tracks.map((t) => t.midiChannel));
  if (!used.has(9)) return 9;
  return pickNextChannel(tracks);
}

/** True when the workspace only holds the untouched default blank-project placeholder tracks. */
function isUntouchedBlankProject(tracks: Track[]): boolean {
  if (tracks.length === 0 || tracks.length > 2) return false;
  return tracks.every(
    (t) =>
      t.notes.length === 0 &&
      t.audioClips.length === 0 &&
      (t.preset === "drums" || t.preset === "piano") &&
      (!t.fx.slots || t.fx.slots.length === 0)
  );
}

async function applyHydratedProject(
  project: ProjectFile,
  folderPath: string | null,
  set: (partial: Partial<DawState>) => void,
  get: () => DawState
): Promise<number> {
  const hydratedTracks: Track[] = project.tracks.map((t) =>
    ensureTrackMidiClips({
      ...t,
      pan: typeof t.pan === "number" ? t.pan : 0,
      mutedDrumPitches: Array.isArray(t.mutedDrumPitches)
        ? [...t.mutedDrumPitches]
        : undefined,
      soloDrumPitches: Array.isArray(t.soloDrumPitches)
        ? [...t.soloDrumPitches]
        : undefined,
      controlEvents: Array.isArray(t.controlEvents) ? t.controlEvents : [],
      automationLanes: Array.isArray(t.automationLanes)
        ? t.automationLanes
            .filter(
              (l) =>
                l &&
                (l.target === "volume" || l.target === "filterCutoff") &&
                Array.isArray(l.points)
            )
            .map((l) => ({
              target: l.target,
              points: sanitizeAutomationPoints(l.target, l.points),
            }))
            .filter((l) => l.points.length > 0)
        : undefined,
      fx: normalizeFxParams(t.fx),
      mic: { ...DEFAULT_MIC, ...t.mic },
    })
  );

  const hydratedMarkers: SectionMarker[] = Array.isArray(project.markers)
    ? sortSectionMarkers(
        project.markers.map((m) => ({
          id: m.id || makeId("marker"),
          name: m.name || "Section",
          beat: Number.isFinite(m.beat) ? Math.max(0, m.beat) : 0,
          color: m.color || SECTION_MARKER_PRESETS[0].color,
        }))
      )
    : [];

  const nextBpm = Math.round(Math.min(240, Math.max(40, project.bpm || 120)));
  const nextMaster = Math.round(
    Math.min(100, Math.max(0, project.masterVolume ?? 88))
  );
  const nextLoopEnabled = Boolean(project.loopEnabled);
  const nextLoopStart =
    typeof project.loopStartBeat === "number"
      ? Math.max(0, project.loopStartBeat)
      : 0;
  const nextLoopEnd =
    typeof project.loopEndBeat === "number" &&
    project.loopEndBeat > nextLoopStart
      ? project.loopEndBeat
      : 16;

  audioApi.setProjectDir(folderPath);
  syncSequencer(hydratedTracks);
  audioApi.setMasterVolume(nextMaster);
  await audioApi.setBpm(nextBpm);
  const snap = await audioApi.setLoop(
    nextLoopEnabled,
    nextLoopStart,
    nextLoopEnd
  );
  playbackClock.applySnapshot(snap);

  const selectedTrackId =
    project.defaultSelectedTrackId &&
    hydratedTracks.some((t) => t.id === project.defaultSelectedTrackId)
      ? project.defaultSelectedTrackId
      : hydratedTracks[0]?.id ?? null;

  syncActiveMonitorRouting(hydratedTracks, selectedTrackId);

  set({
    tracks: hydratedTracks,
    markers: hydratedMarkers,
    selectedTrackId,
    selectedNoteId: null,
    selectedNoteIds: [],
    selectedClipId: null,
    selectedClips: [],
    bpm: nextBpm,
    musicalKey: project.musicalKey ?? null,
    masterVolume: nextMaster,
    loopEnabled: snap.loopEnabled,
    loopStartBeat: snap.loopStartBeat,
    loopEndBeat: snap.loopEndBeat,
    projectName: project.name || "Untitled Beat",
    projectDir: folderPath,
    isDirty: false,
    extractingStemTrackIds: {},
    trackAutomationView: {},
    past: [],
    future: [],
  });
  void get().syncAllBusSfz();
  return nextBpm;
}

const INITIAL_PROJECT = createBlankProject();
const INITIAL_TRACKS: Track[] = INITIAL_PROJECT.tracks.map(ensureTrackMidiClips);

let toastTimer: number | null = null;
let pianoRollFocusSeq = 0;

export const useDawStore = create<DawState>((set, get) => ({
  tracks: INITIAL_TRACKS,
  markers: [],
  selectedTrackId: INITIAL_TRACKS[0].id,
  selectedNoteId: null,
  selectedNoteIds: [],
  selectedClipId: null,
  selectedClips: [],
  pianoRollFocusRequest: null,
  bpm: INITIAL_PROJECT.bpm,
  masterVolume: INITIAL_PROJECT.masterVolume,
  projectName: INITIAL_PROJECT.name,
  projectDir: null,
  isDirty: false,
  activeDockTab: "instrument",
  drumDockView: "sequencer",
  trackAutomationView: {},

  isPlaying: false,
  isRecording: false,
  metronomeEnabled: true,
  loopEnabled: false,
  loopStartBeat: 0,
  loopEndBeat: 16,
  snapEnabled: true,
  zoom: 64,
  audioBackend: "initializing",
  soundfont: {
    loaded: false,
    name: null,
    path: null,
    label: "Checking SoundFont...",
    presetCount: 0,
    drumKitCount: 0,
  },
  soundfontPresets: [],
  micDevices: [],
  activeInputDevice: null,
  countInEnabled: loadCountInEnabled(),
  inputLatencyOffsetMs: loadInputLatencyOffsetMs(),
  countInState: null,
  liveRecording: null,
  toastMessage: null,
  missingSfzPackIds: [],
  dismissMissingSfzBanner: () => set({ missingSfzPackIds: [] }),
  extractingStemTrackIds: {},
  smartHybridThreshold: loadSmartHybridThreshold(),
  setSmartHybridThreshold: (threshold: number) => {
    const clamped = clampSmartHybridThreshold(threshold);
    try {
      if (typeof window !== "undefined") {
        window.localStorage.setItem(SMART_HYBRID_THRESHOLD_KEY, String(clamped));
      }
    } catch {
      // Ignore storage quota / privacy mode errors
    }
    set({ smartHybridThreshold: clamped });
  },
  musicalKey: null,
  highlightScaleKeys: true,

  past: [],
  future: [],

  initAudioSync: async () => {
    try {
      const snap = await audioApi.getSnapshot();
      playbackClock.applySnapshot(snap);
      syncSequencer(get().tracks);
      audioApi.setMasterVolume(get().masterVolume);
      set({
        isPlaying: snap.isPlaying,
        bpm: Math.round(snap.bpm),
        metronomeEnabled: snap.metronomeEnabled,
        loopEnabled: snap.loopEnabled ?? false,
        loopStartBeat: snap.loopStartBeat ?? 0,
        loopEndBeat: snap.loopEndBeat ?? 16,
        audioBackend: snap.audioBackend,
        soundfont: snap.soundfont,
      });
      await get().refreshSoundFontPresets();
      await get().syncAllBusSfz();
    } catch {
      set({ audioBackend: "offline" });
    }

    await get().refreshMicDevices();

    if (!livePeaksListenerReady) {
      livePeaksListenerReady = true;
      void audioApi.onMicLivePeaks((ev) => {
        get().appendLiveRecordingPeaks(ev);
      });
      void audioApi.onMicStreamError((ev) => {
        liveRecordingBuffer.clear();
        if (ev.wasRecording) {
          countInGeneration += 1;
          clearCountInTimer();
          set({
            liveRecording: null,
            isRecording: false,
            countInState: null,
          });
        }
        get().showToast(ev.message);
        void get().refreshMicDevices();
      });
    }
  },

  cancelCountIn: () => {
    if (!get().countInState) return;
    countInGeneration += 1;
    clearCountInTimer();
    set({ countInState: null, isRecording: false });
  },

  setCountInEnabled: (enabled: boolean) => {
    try {
      if (typeof window !== "undefined") {
        window.localStorage.setItem(COUNT_IN_STORAGE_KEY, String(enabled));
      }
    } catch {
      // Ignore storage errors
    }
    set({ countInEnabled: enabled });
  },

  setInputLatencyOffsetMs: (ms: number) => {
    const clamped = clampInputLatencyOffsetMs(ms);
    try {
      if (typeof window !== "undefined") {
        window.localStorage.setItem(INPUT_LATENCY_STORAGE_KEY, String(clamped));
      }
    } catch {
      // Ignore storage errors
    }
    set({ inputLatencyOffsetMs: clamped });
  },

  selectGlobalInputDevice: async (deviceName: string | null) => {
    set({ activeInputDevice: deviceName });
    try {
      const status = await audioApi.selectMicDevice(deviceName);
      if (status.error) {
        get().showToast(status.error);
      } else if (status.activeDevice) {
        set((state) => ({
          activeInputDevice: deviceName,
          tracks: state.tracks.map((t) =>
            canTrackRecordAudio(t) && t.mic.armed
              ? { ...t, mic: { ...t.mic, inputDevice: deviceName } }
              : t
          ),
        }));
        get().showToast(`Input switched to ${status.activeDevice}`);
      }
    } catch (err) {
      get().showToast(`Failed to switch input: ${String(err)}`);
    }
  },

  toggleArmTrack: (trackId: string) => {
    const state = get();
    const target = state.tracks.find((t) => t.id === trackId);
    if (!target || !canTrackRecordAudio(target)) return;
    const nextArmed = !target.mic.armed;
    const nextTracks = state.tracks.map((t) => {
      if (t.id === trackId) {
        return {
          ...t,
          mic: {
            ...t.mic,
            armed: nextArmed,
            monitor: nextArmed ? t.mic.monitor : false,
          },
        };
      }
      if (nextArmed && t.mic.armed) {
        return {
          ...t,
          mic: { ...t.mic, armed: false, monitor: false },
        };
      }
      return t;
    });
    set({ tracks: nextTracks, selectedTrackId: trackId });
    syncActiveMonitorRouting(nextTracks, trackId);
  },

  togglePlay: async () => {
    if (get().countInState) {
      get().cancelCountIn();
      return;
    }
    const currentlyPlaying = get().isPlaying;
    if (currentlyPlaying && get().liveRecording) {
      const live = get().liveRecording!;
      const track = get().tracks.find((t) => t.id === live.trackId);
      const effectiveShiftMs = computeEffectiveLatencyShiftMs(
        get().inputLatencyOffsetMs,
        track?.mic.latencyOffsetMs ?? 0
      );
      const bpm = get().bpm;
      liveRecordingBuffer.clear();
      set({ liveRecording: null, isRecording: false });
      try {
        const finalized = await audioApi.stopMicRecording(effectiveShiftMs, bpm);
        if (finalized) {
          set((state) => {
            const nextTracks = state.tracks.map((t) =>
              t.id === live.trackId
                ? {
                    ...t,
                    audioClips: [
                      ...t.audioClips,
                      {
                        ...finalized,
                        originalBpm: bpm,
                        syncToBpm: false,
                        pitchSemitones: 0,
                      },
                    ],
                  }
                : t
            );
            syncSequencer(nextTracks);
            return {
              past: pushPast(state),
              future: [],
              tracks: nextTracks,
              selectedClipId: finalized.id,
              selectedClips: [
                { trackId: live.trackId, clipId: finalized.id, kind: "audio" },
              ],
              isDirty: true,
            };
          });
          get().showToast(`Saved ${finalized.name}.wav to audio/`);
        }
      } catch (err) {
        get().showToast(`Recording stop error: ${String(err)}`);
      }
    }

    const snap = currentlyPlaying
      ? await audioApi.pause()
      : await audioApi.play();
    playbackClock.applySnapshot(snap);
    set({
      isPlaying: snap.isPlaying,
      audioBackend: snap.audioBackend,
      soundfont: snap.soundfont,
    });
  },

  stopTransport: async () => {
    if (get().countInState) {
      get().cancelCountIn();
    }
    if (get().liveRecording) {
      const live = get().liveRecording!;
      const track = get().tracks.find((t) => t.id === live.trackId);
      const effectiveShiftMs = computeEffectiveLatencyShiftMs(
        get().inputLatencyOffsetMs,
        track?.mic.latencyOffsetMs ?? 0
      );
      const bpm = get().bpm;
      liveRecordingBuffer.clear();
      set({ liveRecording: null });
      try {
        const finalized = await audioApi.stopMicRecording(effectiveShiftMs, bpm);
        if (finalized) {
          set((state) => {
            const nextTracks = state.tracks.map((t) =>
              t.id === live.trackId
                ? {
                    ...t,
                    audioClips: [
                      ...t.audioClips,
                      {
                        ...finalized,
                        originalBpm: bpm,
                        syncToBpm: false,
                        pitchSemitones: 0,
                      },
                    ],
                  }
                : t
            );
            syncSequencer(nextTracks);
            return {
              past: pushPast(state),
              future: [],
              tracks: nextTracks,
              selectedClipId: finalized.id,
              selectedClips: [
                { trackId: live.trackId, clipId: finalized.id, kind: "audio" },
              ],
              isDirty: true,
            };
          });
          get().showToast(`Saved ${finalized.name}.wav to audio/`);
        }
      } catch (err) {
        get().showToast(`Recording stop error: ${String(err)}`);
      }
    }

    const snap = await audioApi.stop();
    playbackClock.applySnapshot(snap);
    set({
      isPlaying: false,
      isRecording: false,
      countInState: null,
      audioBackend: snap.audioBackend,
    });
  },

  toggleRecord: () => {
    if (get().countInState) {
      get().cancelCountIn();
      return;
    }

    const nextRecording = !get().isRecording;
    set({ isRecording: nextRecording });

    if (nextRecording) {
      const armedAudio = findArmedAudioTrack(
        get().tracks,
        get().selectedTrackId
      );
      const startRecordFlow = async () => {
        if (armedAudio && get().countInEnabled && !get().isPlaying) {
          countInGeneration += 1;
          const myGen = countInGeneration;
          for (let step = 0; step < 4; step++) {
            if (countInGeneration !== myGen) return;
            set({
              countInState: {
                active: true,
                countdown: 4 - step,
                trackName: armedAudio.name,
              },
            });
            audioApi.metronomeClick(step);
            const stillValid = await waitCountInMs(
              computeCountInBeatDurationMs(get().bpm),
              myGen
            );
            if (!stillValid) return;
          }
          if (countInGeneration !== myGen) return;
          set({ countInState: null });
        }

        if (!get().isPlaying) {
          const snap = await audioApi.play();
          playbackClock.applySnapshot(snap);
          set({
            isPlaying: snap.isPlaying,
            audioBackend: snap.audioBackend,
            soundfont: snap.soundfont,
          });
        }

        const currentArmed = findArmedAudioTrack(
          get().tracks,
          get().selectedTrackId
        );
        if (currentArmed && get().isRecording && !get().liveRecording) {
          audioApi.setMicSettings(
            currentArmed.mic.gain,
            currentArmed.mic.monitor,
            currentArmed.mic.monitor ? currentArmed.midiChannel : null
          );
          const startBeat = playbackClock.getBeat();
          try {
            const info = await audioApi.startMicRecording(
              currentArmed.id,
              startBeat,
              get().projectDir
            );
            liveRecordingBuffer.reset(info.clipId);
            set({
              liveRecording: {
                clipId: info.clipId,
                trackId: info.trackId,
                name: info.fileName.replace(/\.wav$/i, ""),
                startBeat: info.startBeat,
                durationSecs: 0,
                peaks: [],
              },
            });
          } catch (err) {
            set({ isRecording: false });
            get().showToast(`Microphone error: ${String(err)}`);
          }
        }
      };
      void startRecordFlow();
    } else if (get().liveRecording) {
      const live = get().liveRecording!;
      const track = get().tracks.find((t) => t.id === live.trackId);
      const effectiveShiftMs = computeEffectiveLatencyShiftMs(
        get().inputLatencyOffsetMs,
        track?.mic.latencyOffsetMs ?? 0
      );
      const bpm = get().bpm;
      liveRecordingBuffer.clear();
      set({ liveRecording: null });
      void audioApi
        .stopMicRecording(effectiveShiftMs, bpm)
        .then((finalized) => {
          if (!finalized) return;
          set((state) => {
            const nextTracks = state.tracks.map((t) =>
              t.id === live.trackId
                ? {
                    ...t,
                    audioClips: [
                      ...t.audioClips,
                      {
                        ...finalized,
                        originalBpm: bpm,
                        syncToBpm: false,
                        pitchSemitones: 0,
                      },
                    ],
                  }
                : t
            );
            syncSequencer(nextTracks);
            return {
              past: pushPast(state),
              future: [],
              tracks: nextTracks,
              selectedClipId: finalized.id,
              selectedClips: [
                { trackId: live.trackId, clipId: finalized.id, kind: "audio" },
              ],
              isDirty: true,
            };
          });
          get().showToast(`Saved ${finalized.name}.wav to audio/`);
        })
        .catch((err) => {
          get().showToast(`Recording stop error: ${String(err)}`);
        });
    }
  },

  toggleMetronome: async () => {
    const next = !get().metronomeEnabled;
    const snap = await audioApi.setMetronome(next);
    set({ metronomeEnabled: snap.metronomeEnabled });
  },

  setLoopRegion: async (enabled: boolean, startBeat?: number, endBeat?: number) => {
    const nextStart = startBeat ?? get().loopStartBeat;
    const nextEnd = endBeat ?? get().loopEndBeat;
    const snap = await audioApi.setLoop(enabled, nextStart, nextEnd);
    playbackClock.applySnapshot(snap);
    set({
      loopEnabled: snap.loopEnabled,
      loopStartBeat: snap.loopStartBeat,
      loopEndBeat: snap.loopEndBeat,
    });
  },

  toggleLoop: async () => {
    const { loopEnabled, loopStartBeat, loopEndBeat } = get();
    await get().setLoopRegion(!loopEnabled, loopStartBeat, loopEndBeat);
  },

  seekToBeat: async (beat: number) => {
    const { snapEnabled, tracks, bpm, markers } = get();
    const maxBeats = computeTimelineTotalBars(tracks, bpm, markers) * BEATS_PER_BAR;
    const target = snapEnabled ? Math.round(beat * 2) / 2 : beat;
    const clamped = Math.max(0, Math.min(maxBeats, target));
    playbackClock.setLocalBeat(clamped);
    const snap = await audioApi.seek(clamped);
    playbackClock.applySnapshot(snap);
  },

  setBpm: async (bpm: number, recordHistory = true) => {
    const clamped = Math.round(Math.min(240, Math.max(40, bpm)));
    const prev = get().bpm;
    if (clamped === prev) return;
    if (recordHistory) {
      set((state) => ({
        past: pushPast(state),
        future: [],
        bpm: clamped,
        isDirty: true,
      }));
    } else {
      set({ bpm: clamped, isDirty: true });
    }
    const snap = await audioApi.setBpm(clamped);
    playbackClock.applySnapshot(snap);
  },

  setMusicalKey: (key: string | null) =>
    set({ musicalKey: key, isDirty: true }),

  toggleHighlightScaleKeys: () =>
    set((state) => ({ highlightScaleKeys: !state.highlightScaleKeys })),

  toggleSnap: () => set((state) => ({ snapEnabled: !state.snapEnabled })),

  setZoom: (zoom: number) =>
    set({ zoom: Math.round(Math.min(128, Math.max(24, zoom))) }),

  selectTrack: (trackId: string) =>
    set({
      selectedTrackId: trackId,
      selectedNoteId: null,
      selectedNoteIds: [],
      selectedClipId: null,
      selectedClips: [],
    }),

  setActiveDockTab: (tab: DockTab) => set({ activeDockTab: tab }),

  setDrumDockView: (view: DrumDockView) => set({ drumDockView: view }),

  openPianoRoll: (
    trackId: string,
    focus?: { beat?: number; pitch?: number }
  ) => {
    pianoRollFocusSeq += 1;
    set((state) => {
      const switchedTrack = state.selectedTrackId !== trackId;
      return {
        selectedTrackId: trackId,
        selectedClipId: null,
        selectedClips: [],
        ...(switchedTrack ? { selectedNoteId: null, selectedNoteIds: [] } : {}),
        activeDockTab: "pianoRoll",
        pianoRollFocusRequest: {
          trackId,
          beat: focus?.beat,
          pitch: focus?.pitch,
          seq: pianoRollFocusSeq,
        },
      };
    });
  },

  renameProject: (name: string) => {
    const trimmed = name.trim();
    if (!trimmed) return;
    set((state) =>
      state.projectName === trimmed
        ? state
        : { projectName: trimmed, isDirty: true }
    );
  },

  selectNote: (noteId: string | null) =>
    set({
      selectedNoteId: noteId,
      selectedNoteIds: noteId ? [noteId] : [],
      selectedClipId: null,
      selectedClips: [],
    }),

  selectNotes: (noteIds: string[]) => {
    const seen = new Set<string>();
    const deduped: string[] = [];
    for (const id of noteIds) {
      if (id && !seen.has(id)) {
        seen.add(id);
        deduped.push(id);
      }
    }
    set({
      selectedNoteIds: deduped,
      selectedNoteId: deduped[0] ?? null,
      selectedClipId: null,
      selectedClips: [],
    });
  },

  selectClip: (clipId: string | null) => {
    if (!clipId) {
      set({
        selectedClipId: null,
        selectedClips: [],
        selectedNoteId: null,
        selectedNoteIds: [],
      });
      return;
    }
    const tracks = get().tracks;
    let found: SelectedClipRef | null = null;
    for (const t of tracks) {
      if (t.audioClips.some((c) => c.id === clipId)) {
        found = { trackId: t.id, clipId, kind: "audio" };
        break;
      }
      if (t.midiClips?.some((c) => c.id === clipId)) {
        found = { trackId: t.id, clipId, kind: "midi" };
        break;
      }
    }
    set({
      selectedClipId: clipId,
      selectedClips: found ? [found] : [],
      selectedNoteId: null,
      selectedNoteIds: [],
    });
  },

  selectClips: (refs: SelectedClipRef[]) => {
    const seen = new Set<string>();
    const deduped: SelectedClipRef[] = [];
    for (const r of refs) {
      const k = `${r.trackId}:${r.kind}:${r.clipId}`;
      if (!seen.has(k)) {
        seen.add(k);
        deduped.push(r);
      }
    }
    set({
      selectedClips: deduped,
      selectedClipId: deduped[0]?.clipId ?? null,
      selectedNoteId: null,
      selectedNoteIds: [],
    });
  },

  toggleClipSelection: (ref: SelectedClipRef) => {
    set((state) => {
      const exists = state.selectedClips.some(
        (c) =>
          c.trackId === ref.trackId &&
          c.clipId === ref.clipId &&
          c.kind === ref.kind
      );
      const next = exists
        ? state.selectedClips.filter(
            (c) =>
              !(
                c.trackId === ref.trackId &&
                c.clipId === ref.clipId &&
                c.kind === ref.kind
              )
          )
        : [...state.selectedClips, ref];
      return {
        selectedClips: next,
        selectedClipId: next[0]?.clipId ?? null,
        selectedNoteId: null,
        selectedNoteIds: [],
      };
    });
  },

  addSectionMarker: (beat, name, color) => {
    const snapped = snapMarkerBeat(beat);
    set((state) => {
      const preset =
        SECTION_MARKER_PRESETS[state.markers.length % SECTION_MARKER_PRESETS.length];
      const nextMarker: SectionMarker = {
        id: makeId("marker"),
        name: (name?.trim() || preset.name).slice(0, 32),
        beat: snapped,
        color: color || preset.color,
      };
      return {
        past: pushPast(state),
        future: [],
        markers: sortSectionMarkers([...state.markers, nextMarker]),
        isDirty: true,
      };
    });
  },

  updateSectionMarker: (id, patch, commitHistory = true) => {
    set((state) => {
      if (!state.markers.some((m) => m.id === id)) return state;
      const nextMarkers = sortSectionMarkers(
        state.markers.map((m) => {
          if (m.id !== id) return m;
          const nextName =
            patch.name !== undefined
              ? patch.name.trim().slice(0, 32) || m.name
              : m.name;
          const nextBeat =
            patch.beat !== undefined ? snapMarkerBeat(patch.beat) : m.beat;
          return {
            ...m,
            ...patch,
            name: nextName,
            beat: nextBeat,
          };
        })
      );
      return commitHistory
        ? {
            past: pushPast(state),
            future: [],
            markers: nextMarkers,
            isDirty: true,
          }
        : { markers: nextMarkers, isDirty: true };
    });
  },

  moveSectionMarker: (id, nextBeat, commitHistory = false) => {
    const snapped = snapMarkerBeat(nextBeat);
    set((state) => {
      const nextMarkers = sortSectionMarkers(
        state.markers.map((m) => (m.id === id ? { ...m, beat: snapped } : m))
      );
      return commitHistory
        ? {
            past: pushPast(state),
            future: [],
            markers: nextMarkers,
            isDirty: true,
          }
        : { markers: nextMarkers, isDirty: true };
    });
  },

  deleteSectionMarker: (id) => {
    set((state) => {
      if (!state.markers.some((m) => m.id === id)) return state;
      return {
        past: pushPast(state),
        future: [],
        markers: state.markers.filter((m) => m.id !== id),
        isDirty: true,
      };
    });
  },

  moveMidiClip: (
    trackId,
    clipId,
    nextStartBeat,
    commitHistory = false,
    syncNow = false,
    bypassSnap = false
  ) => {
    set((state) => {
      const maxBeats =
        computeTimelineTotalBars(state.tracks, state.bpm, state.markers) *
        BEATS_PER_BAR;
      const snapped = snapBeat(
        nextStartBeat,
        state.snapEnabled && !bypassSnap,
        maxBeats
      );
      const nextTracks = state.tracks.map((t) => {
        if (t.id !== trackId || !isTrackMidiActive(t)) return t;
        const clips = (t.midiClips ?? []).map((mc) =>
          mc.id === clipId ? { ...mc, startBeat: snapped } : mc
        );
        return withUpdatedMidiClips(t, clips);
      });
      if (syncNow || commitHistory) {
        syncSequencer(nextTracks);
      }
      return commitHistory
        ? {
            past: pushPast(state),
            future: [],
            tracks: nextTracks,
            isDirty: true,
          }
        : { tracks: nextTracks, isDirty: true };
    });
  },

  trimMidiClip: (trackId, clipId, edge, nextValue, syncNow = false) => {
    set((state) => {
      const nextTracks = state.tracks.map((t) => {
        if (t.id !== trackId || !isTrackMidiActive(t)) return t;
        const clips = (t.midiClips ?? []).map((mc) => {
          if (mc.id !== clipId) return mc;
          return edge === "left"
            ? trimMidiClipLeft(mc, nextValue)
            : trimMidiClipRight(mc, nextValue);
        });
        return withUpdatedMidiClips(t, clips);
      });
      if (syncNow) {
        syncSequencer(nextTracks);
      }
      return { tracks: nextTracks, isDirty: true };
    });
  },

  loopDragMidiClip: (trackId, clipId, nextLengthBeats, syncNow = false) => {
    set((state) => {
      const nextTracks = state.tracks.map((t) => {
        if (t.id !== trackId || !isTrackMidiActive(t)) return t;
        const clips = (t.midiClips ?? []).map((mc) =>
          mc.id === clipId ? applyLoopDragMidiClip(mc, nextLengthBeats) : mc
        );
        return withUpdatedMidiClips(t, clips);
      });
      if (syncNow) {
        syncSequencer(nextTracks);
      }
      return { tracks: nextTracks, isDirty: true };
    });
  },

  setMidiClipFades: (
    trackId,
    clipId,
    fadeInBeats,
    fadeOutBeats,
    syncNow = false
  ) => {
    set((state) => {
      const nextTracks = state.tracks.map((t) => {
        if (t.id !== trackId || !isTrackMidiActive(t)) return t;
        const clips = (t.midiClips ?? []).map((mc) => {
          if (mc.id !== clipId) return mc;
          const prevIn = mc.fadeInBeats ?? 0;
          const changed: "in" | "out" =
            Math.abs(fadeInBeats - prevIn) >= 1e-5 ? "in" : "out";
          const clamped = clampFadePair(
            fadeInBeats,
            fadeOutBeats,
            mc.lengthBeats,
            changed
          );
          return {
            ...mc,
            fadeInBeats: clamped.fadeIn,
            fadeOutBeats: clamped.fadeOut,
          };
        });
        return { ...t, midiClips: clips };
      });
      if (syncNow) {
        audioApi.syncMidiFadeRegions(buildScheduledMidiFades(nextTracks));
      }
      return { tracks: nextTracks, isDirty: true };
    });
  },

  deleteMidiClip: (trackId, clipId) => {
    set((state) => {
      const nextTracks = state.tracks.map((t) => {
        if (t.id !== trackId || !isTrackMidiActive(t)) return t;
        const remaining = (t.midiClips ?? []).filter((mc) => mc.id !== clipId);
        return withUpdatedMidiClips(t, remaining);
      });
      const nextSel = state.selectedClips.filter(
        (c) => !(c.trackId === trackId && c.clipId === clipId && c.kind === "midi")
      );
      syncSequencer(nextTracks);
      return {
        past: pushPast(state),
        future: [],
        tracks: nextTracks,
        selectedClips: nextSel,
        selectedClipId: nextSel[0]?.clipId ?? null,
        isDirty: true,
      };
    });
  },

  loopDragAudioClip: (trackId, clipId, nextTotalSecs, syncNow = false) => {
    set((state) => {
      const nextTracks = state.tracks.map((t) => {
        if (t.id !== trackId || !isTrackAudioActive(t)) return t;
        return {
          ...t,
          audioClips: t.audioClips.map((c) =>
            c.id === clipId ? applyLoopDragAudioClip(c, nextTotalSecs) : c
          ),
        };
      });
      if (syncNow) {
        syncSequencer(nextTracks);
      }
      return { tracks: nextTracks, isDirty: true };
    });
  },

  trimAudioClipEdge: (trackId, clipId, edge, nextValue, syncNow = false) => {
    set((state) => {
      const nextTracks = state.tracks.map((t) => {
        if (t.id !== trackId || !isTrackAudioActive(t)) return t;
        return {
          ...t,
          audioClips: t.audioClips.map((c) => {
            if (c.id !== clipId) return c;
            return edge === "left"
              ? trimAudioClipLeft(c, nextValue, state.bpm)
              : trimAudioClipRight(c, nextValue);
          }),
        };
      });
      if (syncNow) {
        syncSequencer(nextTracks);
      }
      return { tracks: nextTracks, isDirty: true };
    });
  },

  setAudioClipFades: (
    trackId,
    clipId,
    fadeInSecs,
    fadeOutSecs,
    syncNow = false
  ) => {
    set((state) => {
      const nextTracks = state.tracks.map((t) => {
        if (t.id !== trackId || !isTrackAudioActive(t)) return t;
        return {
          ...t,
          audioClips: t.audioClips.map((c) => {
            if (c.id !== clipId) return c;
            const total = getAudioClipEffectiveDurationSecs(c);
            const prevIn = c.fadeInSecs ?? 0;
            const changed: "in" | "out" =
              Math.abs(fadeInSecs - prevIn) >= 1e-5 ? "in" : "out";
            const clamped = clampFadePair(fadeInSecs, fadeOutSecs, total, changed);
            return {
              ...c,
              fadeInSecs: clamped.fadeIn,
              fadeOutSecs: clamped.fadeOut,
            };
          }),
        };
      });
      if (syncNow) {
        audioApi.syncAudioClips(buildScheduledAudioClips(nextTracks));
      }
      return { tracks: nextTracks, isDirty: true };
    });
  },

  splitSelectedClipsAtPlayhead: (freeUnsnapped = false) => {
    const state = get();
    if (state.selectedClips.length === 0) return;

    const rawBeat = playbackClock.getBeat();
    const cutBeat =
      state.snapEnabled && !freeUnsnapped
        ? Math.round(rawBeat / SNAP_SUBDIVISION_BEATS) * SNAP_SUBDIVISION_BEATS
        : rawBeat;

    let splitCount = 0;
    const nextSelected: SelectedClipRef[] = [];

    const nextTracks = state.tracks.map((track) => {
      const selMidiIds = new Set(
        state.selectedClips
          .filter((r) => r.trackId === track.id && r.kind === "midi")
          .map((r) => r.clipId)
      );
      const selAudioIds = new Set(
        state.selectedClips
          .filter((r) => r.trackId === track.id && r.kind === "audio")
          .map((r) => r.clipId)
      );

      let updatedTrack = track;

      if (selMidiIds.size > 0 && isTrackMidiActive(track)) {
        const nextMidiClips: MidiClip[] = [];
        let changed = false;
        for (const mc of track.midiClips ?? []) {
          if (!selMidiIds.has(mc.id)) {
            nextMidiClips.push(mc);
            continue;
          }
          const res = splitMidiClipAtBeat(mc, cutBeat, makeId);
          if (res) {
            nextMidiClips.push(res[0], res[1]);
            nextSelected.push({
              trackId: track.id,
              clipId: res[1].id,
              kind: "midi",
            });
            splitCount += 1;
            changed = true;
          } else {
            nextMidiClips.push(mc);
          }
        }
        if (changed) {
          updatedTrack = withUpdatedMidiClips(updatedTrack, nextMidiClips);
        }
      }

      if (selAudioIds.size > 0 && isTrackAudioActive(track)) {
        const nextAudioClips: AudioClip[] = [];
        let changed = false;
        for (const ac of track.audioClips) {
          if (!selAudioIds.has(ac.id)) {
            nextAudioClips.push(ac);
            continue;
          }
          const res = splitAudioClipAtBeat(ac, cutBeat, state.bpm, () =>
            makeId("clip")
          );
          if (res) {
            nextAudioClips.push(res[0], res[1]);
            nextSelected.push({
              trackId: track.id,
              clipId: res[1].id,
              kind: "audio",
            });
            splitCount += 1;
            changed = true;
          } else {
            nextAudioClips.push(ac);
          }
        }
        if (changed) {
          updatedTrack = { ...updatedTrack, audioClips: nextAudioClips };
        }
      }

      return updatedTrack;
    });

    if (splitCount === 0) {
      get().showToast("Move the playhead inside a selected clip to split (S).");
      return;
    }

    syncSequencer(nextTracks);
    set({
      past: pushPast(state),
      future: [],
      tracks: nextTracks,
      selectedClips: nextSelected,
      selectedClipId: nextSelected[0]?.clipId ?? null,
      isDirty: true,
    });
    const bar = Math.floor(cutBeat / BEATS_PER_BAR) + 1;
    const beatInBar = (cutBeat % BEATS_PER_BAR) + 1;
    get().showToast(
      `Split ${splitCount} clip${splitCount === 1 ? "" : "s"} at Bar ${bar}.${beatInBar.toFixed(1)}`
    );
  },

  duplicateSelectedClips: () => {
    const state = get();
    if (state.selectedClips.length === 0) return;

    let dupCount = 0;
    const nextSelected: SelectedClipRef[] = [];

    const nextTracks = state.tracks.map((track) => {
      const selMidiIds = new Set(
        state.selectedClips
          .filter((r) => r.trackId === track.id && r.kind === "midi")
          .map((r) => r.clipId)
      );
      const selAudioIds = new Set(
        state.selectedClips
          .filter((r) => r.trackId === track.id && r.kind === "audio")
          .map((r) => r.clipId)
      );

      let updated = track;

      if (selMidiIds.size > 0 && isTrackMidiActive(track)) {
        const res = duplicateMidiClips(
          track.midiClips ?? [],
          selMidiIds,
          makeId
        );
        if (res.duplicatedIds.length > 0) {
          updated = withUpdatedMidiClips(updated, res.nextClips);
          dupCount += res.duplicatedIds.length;
          for (const id of res.duplicatedIds) {
            nextSelected.push({ trackId: track.id, clipId: id, kind: "midi" });
          }
        }
      }

      if (selAudioIds.size > 0 && isTrackAudioActive(track)) {
        const res = duplicateAudioClips(
          track.audioClips,
          selAudioIds,
          state.bpm,
          () => makeId("clip")
        );
        if (res.duplicatedIds.length > 0) {
          updated = { ...updated, audioClips: res.nextClips };
          dupCount += res.duplicatedIds.length;
          for (const id of res.duplicatedIds) {
            nextSelected.push({ trackId: track.id, clipId: id, kind: "audio" });
          }
        }
      }

      return updated;
    });

    if (dupCount === 0) return;
    syncSequencer(nextTracks);
    set({
      past: pushPast(state),
      future: [],
      tracks: nextTracks,
      selectedClips: nextSelected,
      selectedClipId: nextSelected[0]?.clipId ?? null,
      isDirty: true,
    });
    get().showToast(
      `Duplicated ${dupCount} clip${dupCount === 1 ? "" : "s"}`
    );
  },

  deleteSelectedClips: () => {
    const state = get();
    if (state.selectedClips.length === 0) return;

    let removed = 0;
    const nextTracks = state.tracks.map((track) => {
      const selMidiIds = new Set(
        state.selectedClips
          .filter((r) => r.trackId === track.id && r.kind === "midi")
          .map((r) => r.clipId)
      );
      const selAudioIds = new Set(
        state.selectedClips
          .filter((r) => r.trackId === track.id && r.kind === "audio")
          .map((r) => r.clipId)
      );

      let updated = track;
      if (selMidiIds.size > 0 && isTrackMidiActive(track)) {
        const before = (track.midiClips ?? []).length;
        const remaining = (track.midiClips ?? []).filter(
          (c) => !selMidiIds.has(c.id)
        );
        if (remaining.length !== before) {
          removed += before - remaining.length;
          updated = withUpdatedMidiClips(updated, remaining);
        }
      }
      if (selAudioIds.size > 0 && isTrackAudioActive(track)) {
        const before = track.audioClips.length;
        const remaining = track.audioClips.filter((c) => !selAudioIds.has(c.id));
        if (remaining.length !== before) {
          removed += before - remaining.length;
          updated = { ...updated, audioClips: remaining };
        }
      }
      return updated;
    });

    if (removed === 0) return;
    syncSequencer(nextTracks);
    set({
      past: pushPast(state),
      future: [],
      tracks: nextTracks,
      selectedClips: [],
      selectedClipId: null,
      isDirty: true,
    });
  },

  cloneClipToTrack: (sourceTrackId, clipId, kind, targetTrackId, nextStartBeat) => {
    const state = get();
    const sourceTrack = state.tracks.find((t) => t.id === sourceTrackId);
    const targetTrack = state.tracks.find((t) => t.id === targetTrackId);
    if (!sourceTrack || !targetTrack) return;

    const isDrumFn = (t: Track) => {
      const inst = getInstrumentById(t.instrumentId);
      return isDrumTrackForPitchFilter(t.preset, inst.isDrum);
    };
    if (!areTracksCompatibleForClip(sourceTrack, targetTrack, kind, isDrumFn)) {
      get().showToast(`Cannot clone ${kind.toUpperCase()} clip onto "${targetTrack.name}".`);
      return;
    }

    const maxBeats =
      computeTimelineTotalBars(state.tracks, state.bpm, state.markers) *
      BEATS_PER_BAR;
    const clampedStart = Math.max(0, Math.min(maxBeats, nextStartBeat));

    let clonedId: string | null = null;
    const nextTracks = state.tracks.map((t) => {
      if (t.id !== targetTrackId) return t;
      if (kind === "midi") {
        const srcClip = (sourceTrack.midiClips ?? []).find(
          (c) => c.id === clipId
        );
        if (!srcClip) return t;
        const cloned = cloneMidiClipAt(srcClip, clampedStart, makeId);
        clonedId = cloned.id;
        return withUpdatedMidiClips(t, [...(t.midiClips ?? []), cloned]);
      } else {
        const srcClip = sourceTrack.audioClips.find((c) => c.id === clipId);
        if (!srcClip) return t;
        const cloned = cloneAudioClipAt(
          srcClip,
          clampedStart,
          targetTrackId,
          () => makeId("clip")
        );
        clonedId = cloned.id;
        return { ...t, audioClips: [...t.audioClips, cloned] };
      }
    });

    if (!clonedId) return;
    syncSequencer(nextTracks);
    const nextRef: SelectedClipRef = {
      trackId: targetTrackId,
      clipId: clonedId,
      kind,
    };
    set({
      past: pushPast(state),
      future: [],
      tracks: nextTracks,
      selectedTrackId: targetTrackId,
      selectedClips: [nextRef],
      selectedClipId: clonedId,
      isDirty: true,
    });
    get().showToast(`Cloned clip onto "${targetTrack.name}"`);
  },

  addTrack: (preset: TrackPreset) => {
    const meta = TRACK_PRESETS[preset];
    const inst = getInstrumentById(meta.defaultInstrumentId);
    set((state) => {
      const sameCount = state.tracks.filter((t) => t.preset === preset).length;
      const newTrack: Track = {
        id: makeId(`track-${preset}`),
        name: sameCount === 0 ? meta.label : `${meta.label} ${sameCount + 1}`,
        preset,
        instrumentId: inst.id,
        midiChannel: inst.isDrum ? 9 : pickNextChannel(state.tracks),
        color: meta.color,
        muted: false,
        solo: false,
        volume: 84,
        pan: 0,
        octave: inst.defaultOctave,
        strumEnabled: inst.defaultStrum,
        oneKeyChords: false,
        chordMode: "auto",
        notes: [],
        audioClips: [],
        fx: { ...DEFAULT_FX },
        mic: {
          ...DEFAULT_MIC,
          armed: preset === "mic",
          inputDevice: state.activeInputDevice,
        },
      };
      const existingTracks =
        preset === "mic"
          ? state.tracks.map((t) =>
              t.mic.armed
                ? { ...t, mic: { ...t.mic, armed: false, monitor: false } }
                : t
            )
          : state.tracks;
      const nextTracks = [...existingTracks, newTrack];
      syncSequencer(nextTracks);
      if (preset === "mic") {
        syncActiveMonitorRouting(nextTracks, newTrack.id);
      }
      return {
        past: pushPast(state),
        future: [],
        tracks: nextTracks,
        selectedTrackId: newTrack.id,
        selectedNoteId: null,
        selectedNoteIds: [],
        isDirty: true,
      };
    });
  },

  removeTrack: (trackId: string) => {
    set((state) => {
      const remaining = state.tracks.filter((t) => t.id !== trackId);
      const nextSelected =
        state.selectedTrackId === trackId
          ? remaining[0]?.id ?? null
          : state.selectedTrackId;
      syncSequencer(remaining);
      syncActiveMonitorRouting(remaining, nextSelected);
      const nextSelectedClips = state.selectedClips.filter(
        (c) => c.trackId !== trackId
      );
      const { [trackId]: _removedAutoView, ...nextAutoView } =
        state.trackAutomationView;
      return {
        past: pushPast(state),
        future: [],
        tracks: remaining,
        trackAutomationView: nextAutoView,
        selectedTrackId: nextSelected,
        selectedNoteId: null,
        selectedNoteIds: [],
        selectedClips: nextSelectedClips,
        selectedClipId: nextSelectedClips[0]?.clipId ?? null,
        isDirty: true,
      };
    });
    void get().syncAllBusSfz();
  },

  renameTrack: (trackId: string, name: string) => {
    const trimmed = name.trim();
    if (!trimmed) return;
    set((state) => ({
      past: pushPast(state),
      future: [],
      tracks: state.tracks.map((t) =>
        t.id === trackId ? { ...t, name: trimmed } : t
      ),
      isDirty: true,
    }));
  },

  setTrackInstrument: (trackId: string, instrumentId: string) => {
    const inst = getInstrumentById(instrumentId);
    const sfzId = isSfzInstrumentId(instrumentId) ? instrumentId : null;
    set((state) => {
      const nextTracks = state.tracks.map((t) => {
        if (t.id !== trackId) return t;
        void audioApi.setBusSfz(t.midiChannel, sfzId);
        return {
          ...t,
          instrumentId: inst.id,
          sfzInstrumentId: sfzId,
          color: inst.color,
          octave: inst.defaultOctave,
          strumEnabled: inst.defaultStrum,
        };
      });
      syncSequencer(nextTracks);
      return {
        past: pushPast(state),
        future: [],
        tracks: nextTracks,
        isDirty: true,
      };
    });
  },

  setTrackSidechainDuck: (trackId: string, amount: number) => {
    const clamped = Math.max(0, Math.min(100, amount));
    set((state) => {
      const nextTracks = state.tracks.map((t) => {
        if (t.id !== trackId) return t;
        audioApi.setTrackMix(
          t.midiChannel,
          t.volume,
          t.pan,
          t.muted,
          t.solo,
          clamped
        );
        return { ...t, sidechainDuck: clamped };
      });
      return {
        tracks: nextTracks,
        isDirty: true,
      };
    });
  },

  syncAllBusSfz: async () => {
    try {
      const installed = await audioApi.listSfzInstruments();
      syncLoadedSfzInstruments(installed);
      const installedSet = new Set(installed.map((i) => i.id));
      const missingPacks = new Set<string>();
      for (const t of get().tracks) {
        const sfzId = t.sfzInstrumentId ?? null;
        if (sfzId && !installedSet.has(sfzId)) {
          const packId = sfzId.split(":")[0];
          if (packId) missingPacks.add(packId);
        }
        await audioApi.setBusSfz(t.midiChannel, sfzId);
      }
      set({ missingSfzPackIds: Array.from(missingPacks) });
    } catch {
      // ignore in browser preview
    }
  },

  setTrackDockOptions: (trackId, patch) => {
    set((state) => ({
      tracks: state.tracks.map((t) => {
        if (t.id !== trackId) return t;
        const nextOctave =
          patch.octave !== undefined
            ? Math.max(2, Math.min(6, patch.octave))
            : t.octave;
        return { ...t, ...patch, octave: nextOctave };
      }),
    }));
  },

  toggleMute: (trackId: string) => {
    set((state) => {
      const nextTracks = state.tracks.map((t) =>
        t.id === trackId ? { ...t, muted: !t.muted } : t
      );
      syncAllTrackMix(nextTracks);
      return {
        past: pushPast(state),
        future: [],
        tracks: nextTracks,
        isDirty: true,
      };
    });
  },

  toggleSolo: (trackId: string) => {
    set((state) => {
      const nextTracks = state.tracks.map((t) =>
        t.id === trackId ? { ...t, solo: !t.solo } : t
      );
      syncAllTrackMix(nextTracks);
      return {
        past: pushPast(state),
        future: [],
        tracks: nextTracks,
        isDirty: true,
      };
    });
  },

  toggleDrumPitchMute: (trackId: string, pitch: number) => {
    set((state) => {
      const target = state.tracks.find((t) => t.id === trackId);
      if (!target || !isTrackMidiActive(target)) return state;
      const nextList = togglePitchInList(target.mutedDrumPitches, pitch);
      const nextTracks = state.tracks.map((t) =>
        t.id === trackId
          ? {
              ...t,
              mutedDrumPitches: nextList.length > 0 ? nextList : undefined,
            }
          : t
      );
      syncSequencer(nextTracks);
      return {
        past: pushPast(state),
        future: [],
        tracks: nextTracks,
        isDirty: true,
      };
    });
  },

  toggleDrumPitchSolo: (trackId: string, pitch: number) => {
    set((state) => {
      const target = state.tracks.find((t) => t.id === trackId);
      if (!target || !isTrackMidiActive(target)) return state;
      const nextList = togglePitchInList(target.soloDrumPitches, pitch);
      const nextTracks = state.tracks.map((t) =>
        t.id === trackId
          ? {
              ...t,
              soloDrumPitches: nextList.length > 0 ? nextList : undefined,
            }
          : t
      );
      syncSequencer(nextTracks);
      return {
        past: pushPast(state),
        future: [],
        tracks: nextTracks,
        isDirty: true,
      };
    });
  },

  setTrackVolume: (trackId: string, volume: number) => {
    const clamped = Math.round(Math.min(100, Math.max(0, volume)));
    set((state) => {
      const nextTracks = state.tracks.map((t) =>
        t.id === trackId ? { ...t, volume: clamped } : t
      );
      syncAllTrackMix(nextTracks);
      return { tracks: nextTracks, isDirty: true };
    });
  },

  setTrackPan: (trackId: string, pan: number) => {
    const clamped = Math.round(Math.min(100, Math.max(-100, pan)));
    set((state) => {
      const nextTracks = state.tracks.map((t) =>
        t.id === trackId ? { ...t, pan: clamped } : t
      );
      syncAllTrackMix(nextTracks);
      return { tracks: nextTracks, isDirty: true };
    });
  },

  setMasterVolume: (volume: number) => {
    const clamped = Math.round(Math.min(100, Math.max(0, volume)));
    audioApi.setMasterVolume(clamped);
    set({ masterVolume: clamped, isDirty: true });
  },

  updateTrackFx: (trackId: string, patch: Partial<FxParams>) => {
    set((state) => {
      const target = state.tracks.find((t) => t.id === trackId);
      if (!target) return state;
      const nextFx: FxParams = { ...target.fx, ...patch };
      audioApi.setTrackFx(target.midiChannel, nextFx);
      return {
        tracks: state.tracks.map((t) => (t.id === trackId ? { ...t, fx: nextFx } : t)),
        isDirty: true,
      };
    });
  },

  addTrackFxSlot: (trackId: string, effect: FxEffectType) => {
    let full = false;
    set((state) => {
      const target = state.tracks.find((t) => t.id === trackId);
      if (!target) return state;
      const normalized = normalizeFxParams(target.fx);
      const existing = normalized.slots ?? [];
      if (existing.length >= MAX_FX_SLOTS) {
        full = true;
        return state;
      }
      const nextFx: FxParams = {
        ...normalized,
        bypassed: false,
        slots: [...existing, createFxSlot(effect)],
      };
      audioApi.setTrackFx(target.midiChannel, nextFx);
      return {
        past: pushPast(state),
        future: [],
        tracks: state.tracks.map((t) => (t.id === trackId ? { ...t, fx: nextFx } : t)),
        isDirty: true,
      };
    });
    if (full) {
      get().showToast(`FX Chain full (max ${MAX_FX_SLOTS} effects per track).`);
    }
  },

  removeTrackFxSlot: (trackId: string, slotId: string) => {
    set((state) => {
      const target = state.tracks.find((t) => t.id === trackId);
      if (!target) return state;
      const normalized = normalizeFxParams(target.fx);
      const nextFx: FxParams = {
        ...normalized,
        slots: (normalized.slots ?? []).filter((s) => s.id !== slotId),
      };
      audioApi.setTrackFx(target.midiChannel, nextFx);
      return {
        past: pushPast(state),
        future: [],
        tracks: state.tracks.map((t) => (t.id === trackId ? { ...t, fx: nextFx } : t)),
        isDirty: true,
      };
    });
  },

  updateTrackFxSlot: (trackId, slotId, patch) => {
    set((state) => {
      const target = state.tracks.find((t) => t.id === trackId);
      if (!target) return state;
      const normalized = normalizeFxParams(target.fx);
      const nextFx: FxParams = {
        ...normalized,
        slots: (normalized.slots ?? []).map((s) => (s.id === slotId ? { ...s, ...patch } : s)),
      };
      audioApi.setTrackFx(target.midiChannel, nextFx);
      return {
        tracks: state.tracks.map((t) => (t.id === trackId ? { ...t, fx: nextFx } : t)),
        isDirty: true,
      };
    });
  },

  moveTrackFxSlot: (trackId, slotId, direction) => {
    set((state) => {
      const target = state.tracks.find((t) => t.id === trackId);
      if (!target) return state;
      const normalized = normalizeFxParams(target.fx);
      const slots = [...(normalized.slots ?? [])];
      const idx = slots.findIndex((s) => s.id === slotId);
      const nextIdx = idx + direction;
      if (idx < 0 || nextIdx < 0 || nextIdx >= slots.length) return state;
      const [item] = slots.splice(idx, 1);
      slots.splice(nextIdx, 0, item);
      const nextFx: FxParams = { ...normalized, slots };
      audioApi.setTrackFx(target.midiChannel, nextFx);
      return {
        past: pushPast(state),
        future: [],
        tracks: state.tracks.map((t) => (t.id === trackId ? { ...t, fx: nextFx } : t)),
        isDirty: true,
      };
    });
  },

  applyTrackFxPreset: (trackId: string, presetId: string) => {
    const nextFx = buildFxParamsFromPreset(presetId);
    const presetMeta = FX_PRESETS.find((p) => p.id === presetId);
    if (!nextFx || !presetMeta) return;
    let appliedTargetName: string | null = null;
    set((state) => {
      const target = state.tracks.find((t) => t.id === trackId);
      if (!target) return state;
      appliedTargetName = target.name;
      audioApi.setTrackFx(target.midiChannel, nextFx);
      return {
        past: pushPast(state),
        future: [],
        tracks: state.tracks.map((t) => (t.id === trackId ? { ...t, fx: nextFx } : t)),
        isDirty: true,
      };
    });
    if (appliedTargetName) {
      get().showToast(`Applied "${presetMeta.name}" FX preset to ${appliedTargetName}`);
    }
  },

  clearTrackFx: (trackId: string) => {
    set((state) => {
      const target = state.tracks.find((t) => t.id === trackId);
      if (!target) return state;
      const nextFx: FxParams = { ...DEFAULT_FX, slots: [] };
      audioApi.setTrackFx(target.midiChannel, nextFx);
      return {
        past: pushPast(state),
        future: [],
        tracks: state.tracks.map((t) => (t.id === trackId ? { ...t, fx: nextFx } : t)),
        isDirty: true,
      };
    });
  },

  setTrackAutomationView: (trackId, mode) => {
    set((state) => ({
      trackAutomationView: {
        ...state.trackAutomationView,
        [trackId]: mode,
      },
    }));
  },

  upsertTrackAutomationPoint: (trackId, target, beat, value, commitHistory = true) => {
    let insertedIndex = 0;
    set((state) => {
      const tr = state.tracks.find((t) => t.id === trackId);
      if (!tr) return state;
      const existing = getTrackAutomationLane(tr, target);
      const res = upsertAutomationPoint(existing, beat, value, target);
      insertedIndex = res.index;
      const nextLanes = setTrackAutomationLanePoints(tr.automationLanes, target, res.points);
      const nextTracks = state.tracks.map((t) =>
        t.id === trackId ? { ...t, automationLanes: nextLanes } : t
      );
      syncAllTrackAutomation(nextTracks);
      return {
        ...(commitHistory ? { past: pushPast(state), future: [] } : {}),
        tracks: nextTracks,
        isDirty: true,
      };
    });
    return insertedIndex;
  },

  moveTrackAutomationPoint: (trackId, target, index, beat, value, commitHistory = false) => {
    let nextIndex = index;
    set((state) => {
      const tr = state.tracks.find((t) => t.id === trackId);
      if (!tr) return state;
      const existing = getTrackAutomationLane(tr, target);
      const res = moveAutomationPoint(existing, index, beat, value, target);
      nextIndex = res.index;
      const nextLanes = setTrackAutomationLanePoints(tr.automationLanes, target, res.points);
      const nextTracks = state.tracks.map((t) =>
        t.id === trackId ? { ...t, automationLanes: nextLanes } : t
      );
      syncAllTrackAutomation(nextTracks);
      return {
        ...(commitHistory ? { past: pushPast(state), future: [] } : {}),
        tracks: nextTracks,
        isDirty: true,
      };
    });
    return nextIndex;
  },

  removeTrackAutomationPoint: (trackId, target, index) => {
    set((state) => {
      const tr = state.tracks.find((t) => t.id === trackId);
      if (!tr) return state;
      const existing = getTrackAutomationLane(tr, target);
      const nextPts = removeAutomationPoint(existing, index);
      const nextLanes = setTrackAutomationLanePoints(tr.automationLanes, target, nextPts);
      const nextTracks = state.tracks.map((t) =>
        t.id === trackId ? { ...t, automationLanes: nextLanes } : t
      );
      syncAllTrackAutomation(nextTracks);
      return {
        past: pushPast(state),
        future: [],
        tracks: nextTracks,
        isDirty: true,
      };
    });
  },

  applyTrackAutomationPreset: (trackId, presetId) => {
    const presetMeta = AUTOMATION_PRESETS.find((p) => p.id === presetId);
    if (!presetMeta) return;
    let appliedTrackName: string | null = null;
    set((state) => {
      const tr = state.tracks.find((t) => t.id === trackId);
      if (!tr) return state;
      appliedTrackName = tr.name;
      // Compute track's content end beat for Fade Out placement
      let endBeat = 0;
      for (const n of getTrackPlayableNotes(tr)) {
        endBeat = Math.max(endBeat, n.startBeat + n.durationBeats);
      }
      for (const c of tr.audioClips) {
        endBeat = Math.max(endBeat, c.startBeat + getAudioClipEffectiveDurationBeats(c, state.bpm));
      }
      const anchor = Math.max(0, playbackClock.getBeat());
      const built = buildAutomationPreset(presetId, anchor, endBeat > 0 ? endBeat : undefined);
      const nextLanes = setTrackAutomationLanePoints(tr.automationLanes, built.target, built.points);
      const nextTracks = state.tracks.map((t) =>
        t.id === trackId ? { ...t, automationLanes: nextLanes } : t
      );
      syncAllTrackAutomation(nextTracks);
      return {
        past: pushPast(state),
        future: [],
        tracks: nextTracks,
        trackAutomationView: {
          ...state.trackAutomationView,
          [trackId]: built.target,
        },
        isDirty: true,
      };
    });
    if (appliedTrackName) {
      get().showToast(`Applied "${presetMeta.label}" automation to ${appliedTrackName}`);
    }
  },

  clearTrackAutomationLane: (trackId, target) => {
    set((state) => {
      const tr = state.tracks.find((t) => t.id === trackId);
      if (!tr) return state;
      const nextLanes = setTrackAutomationLanePoints(tr.automationLanes, target, []);
      const nextTracks = state.tracks.map((t) =>
        t.id === trackId ? { ...t, automationLanes: nextLanes } : t
      );
      syncAllTrackAutomation(nextTracks);
      return {
        past: pushPast(state),
        future: [],
        tracks: nextTracks,
        isDirty: true,
      };
    });
  },

  buildMixdownRequest: (bitrateKbps = 320): MixdownRequest => {
    const { bpm, masterVolume, tracks } = get();
    const allFadeRegions = buildScheduledMidiFadeRegionsForTracks(tracks);
    const assignedFadeBuses = new Set<number>();
    return {
      bpm,
      masterVolume,
      bitrateKbps,
      tracks: tracks.map((track) => {
        const inst = getInstrumentById(track.instrumentId);
        const midiActive = isTrackMidiActive(track);
        const audioActive = isTrackAudioActive(track);
        const bus = track.midiChannel;
        const busIdx = bus % 16;
        const trackMidiFadeRegions =
          midiActive && !assignedFadeBuses.has(busIdx)
            ? (() => {
                const matching = allFadeRegions.filter((r) => r.bus === busIdx);
                if (matching.length > 0) assignedFadeBuses.add(busIdx);
                return matching;
              })()
            : [];
        return {
          bus,
          volume: track.volume,
          pan: track.pan,
          muted: track.muted,
          solo: track.solo,
          fx: track.fx,
          sfzInstrumentId: midiActive ? (track.sfzInstrumentId ?? null) : null,
          sidechainDuck: effectiveTrackSidechainDuck(track) / 100,
          hallSend: (track.hallSend ?? 0) / 100,
          notes: midiActive
            ? getTrackPlayableNotes(track)
                .filter(
                  (n) =>
                    !isDrumTrackForPitchFilter(track.preset, inst.isDrum) ||
                    isDrumPitchAudible(track, n.pitch)
                )
                .map((n) => ({
                  channel: bus,
                  bank: inst.bank,
                  program: inst.program,
                  isDrum: inst.isDrum,
                  note: n.pitch,
                  velocity: Math.max(1, Math.min(127, Math.round(n.velocity))),
                  startBeat: n.startBeat,
                  durationBeats: n.durationBeats,
                }))
            : [],
          controlEvents:
            midiActive && track.controlEvents && track.controlEvents.length > 0
              ? track.controlEvents.map((ev) => ({
                  channel: bus,
                  beat: ev.beat,
                  kind: ev.kind,
                }))
              : [],
          midiFadeRegions: trackMidiFadeRegions,
          automationLanes: (track.automationLanes ?? []).filter(
            (lane) => lane.points.length > 0
          ),
          audioClips: audioActive
            ? track.audioClips.map((c) => ({
                clipId: c.id,
                filePath: c.filePath,
                startBeat: c.startBeat,
                trimStartSecs: c.trimStartSecs,
                durationSecs: c.durationSecs,
                loopTotalSecs: c.loopTotalSecs ?? null,
                loopPhaseOffsetSecs: c.loopPhaseOffsetSecs ?? 0,
                fadeInSecs: c.fadeInSecs ?? 0,
                fadeOutSecs: c.fadeOutSecs ?? 0,
                gain: 1.0,
                trackBus: bus,
                originalBpm: c.originalBpm ?? null,
                syncToBpm: Boolean(c.syncToBpm),
                pitchSemitones: c.pitchSemitones ?? 0,
              }))
            : [],
        };
      }),
    };
  },

  saveProject: async (saveAs = false) => {
    if (!isTauriRuntime()) {
      get().showToast("Project Save requires the desktop app (`pnpm tauri dev`).");
      return;
    }

    let folder = saveAs ? null : get().projectDir;
    if (!folder) {
      const picked = await open({
        directory: true,
        multiple: false,
        title: "Choose a folder to save your Project Harp beat",
      });
      if (!picked || Array.isArray(picked)) return;
      folder = picked;
    }

    const folderName =
      folder.replace(/[\\/]+$/, "").split(/[\\/]/).pop() || get().projectName;
    const currentName = get().projectName.trim();
    const resolvedProjectName =
      currentName && currentName !== "Untitled Beat" ? currentName : folderName;

    const payload: ProjectFile = {
      schemaVersion: 1,
      name: resolvedProjectName,
      bpm: get().bpm,
      musicalKey: get().musicalKey,
      masterVolume: get().masterVolume,
      loopEnabled: get().loopEnabled,
      loopStartBeat: get().loopStartBeat,
      loopEndBeat: get().loopEndBeat,
      defaultSelectedTrackId: get().selectedTrackId,
      markers: cloneMarkers(get().markers),
      tracks: cloneTracks(get().tracks),
    };

    try {
      const res = await audioApi.saveProject(folder, payload);
      audioApi.setProjectDir(res.folderPath);
      set({
        projectDir: res.folderPath,
        projectName: res.projectName,
        isDirty: false,
      });
      const audioNote =
        res.copiedAudioFiles > 0
          ? ` (+ ${res.copiedAudioFiles} audio file${res.copiedAudioFiles === 1 ? "" : "s"})`
          : "";
      get().showToast(`Saved "${res.projectName}"${audioNote}`);
    } catch (err) {
      get().showToast(`Save failed: ${String(err)}`);
    }
  },

  openProject: async () => {
    if (!isTauriRuntime()) {
      get().showToast("Project Open requires the desktop app (`pnpm tauri dev`).");
      return;
    }

    if (get().isDirty) {
      const proceed = await ask(
        "You have unsaved changes in your current beat. Open another project anyway?",
        {
          title: "Unsaved Changes",
          kind: "warning",
          okLabel: "Open Project",
          cancelLabel: "Cancel",
        }
      );
      if (!proceed) return;
    }

    const picked = await open({
      directory: true,
      multiple: false,
      title: "Select a Project Harp folder (containing project.json)",
    });
    if (!picked || Array.isArray(picked)) return;

    try {
      if (get().isPlaying) {
        await get().stopTransport();
      }
      const res = await audioApi.loadProject(picked);
      await applyHydratedProject(res.project, res.folderPath, set, get);

      if (res.missingAudioFiles.length > 0) {
        get().showToast(
          `Opened "${res.project.name}" (${res.missingAudioFiles.length} audio clip(s) missing).`
        );
      } else if (res.preloadedCacheHits && res.preloadedCacheHits > 0) {
        get().showToast(
          `Opened "${res.project.name}" (${res.preloadedCacheHits} stretched stem${res.preloadedCacheHits === 1 ? "" : "s"} loaded from cache)`
        );
      } else {
        get().showToast(`Opened "${res.project.name}"`);
      }
    } catch (err) {
      get().showToast(`Open failed: ${String(err)}`);
    }
  },

  loadTemplate: async (templateId: StarterTemplateId): Promise<boolean> => {
    const meta = getStarterTemplateById(templateId);
    if (!meta) return false;

    if (get().isDirty) {
      let proceed = false;
      if (isTauriRuntime()) {
        proceed = await ask(
          `You have unsaved changes in "${get().projectName}". Load "${meta.name}" anyway?`,
          {
            title: "Unsaved Changes",
            kind: "warning",
            okLabel: "Load Template",
            cancelLabel: "Cancel",
          }
        );
      } else {
        proceed = window.confirm(
          `You have unsaved changes in "${get().projectName}". Load "${meta.name}" anyway?`
        );
      }
      if (!proceed) return false;
    }

    if (get().isPlaying || get().liveRecording) {
      await get().stopTransport();
    } else {
      await audioApi.stop();
    }

    const project = meta.buildProject();
    const nextBpm = await applyHydratedProject(project, null, set, get);

    if (templateId === "blank") {
      get().showToast("Started a Blank Project (120 BPM).");
    } else {
      get().showToast(
        `Loaded ${meta.name} (${nextBpm} BPM, 4-bar loop) — press Space to play & jam!`
      );
    }
    return true;
  },

  importSongStems: async (
    result: ImportedSongResult,
    options?: { applyDetectedBpm?: boolean; includeMidiTracks?: boolean }
  ) => {
    const applyBpm = options?.applyDetectedBpm ?? true;
    const includeMidi = options?.includeMidiTracks ?? true;

    const stemStyle: Record<
      string,
      { label: string; color: string; midiPreset?: TrackPreset; midiInstId?: string }
    > = {
      full: { label: result.songName || "Full Song", color: "#38BDF8" },
      drums: { label: "Drums", color: "#F59E0B" },
      bass: {
        label: "Bass",
        color: "#F97316",
        midiPreset: "bass",
        midiInstId: "gm-bass-finger",
      },
      vocals: { label: "Vocals", color: "#EC4899" },
      guitar: {
        label: "Guitar",
        color: "#2DD4BF",
        midiPreset: "guitar",
        midiInstId: "gm-eguitar-clean",
      },
      piano: {
        label: "Piano",
        color: "#38BDF8",
        midiPreset: "piano",
        midiInstId: "gm-piano-grand",
      },
      other: {
        label: "Other",
        color: "#A78BFA",
        midiPreset: "synth",
        midiInstId: "gm-synth-saw",
      },
    };

    const nextBpm =
      applyBpm && result.detectedBpm && result.detectedBpm > 0
        ? Math.round(Math.min(240, Math.max(40, result.detectedBpm)))
        : get().bpm;
    const exactSourceBpm =
      result.detectedBpm && result.detectedBpm > 0
        ? Math.min(240, Math.max(40, result.detectedBpm))
        : nextBpm;

    const firstDownbeat = Math.max(0, result.firstDownbeatSec ?? 0);
    const nextKey = result.detectedKey ?? get().musicalKey;

    set((state) => {
      const replacingBlank = isUntouchedBlankProject(state.tracks);
      const nextTracks: Track[] = replacingBlank ? [] : [...state.tracks];
      let firstAddedId: string | null = null;

      const isSmartHybridResult = result.stems.some(
        (s) =>
          s.midiTrack != null ||
          typeof s.midiMatchScore === "number" ||
          s.defaultToMidi === true
      );
      const autoApplyFxForHybrid = result.autoApplyFx ?? true;

      for (const stem of result.stems) {
        const meta = stemStyle[stem.stemKind] ?? stemStyle.other;
        const trimStartSecs =
          firstDownbeat > 0.005 && firstDownbeat < stem.durationSecs - 0.25
            ? firstDownbeat
            : 0;
        const durationSecs = Math.max(0.1, stem.durationSecs - trimStartSecs);

        const clip: AudioClip = {
          id: makeId(`clip-${stem.stemKind}`),
          name: stem.name,
          filePath: stem.filePath,
          sampleRate: stem.sampleRate,
          totalDurationSecs: stem.durationSecs,
          startBeat: 0,
          trimStartSecs,
          durationSecs,
          peaks: stem.peaks,
          originalBpm: exactSourceBpm,
          syncToBpm: true,
          pitchSemitones: 0,
          stemKind: stem.stemKind,
          firstDownbeatSec: firstDownbeat,
        };

        if (isSmartHybridResult) {
          const parsedMidi = stem.midiTrack ?? null;
          const hasMidiNotes = Boolean(parsedMidi && parsedMidi.notes.length > 0);
          const startInMidi = Boolean(stem.defaultToMidi && hasMidiNotes);
          const resolvedPreset: TrackPreset =
            parsedMidi && parsedMidi.preset in TRACK_PRESETS
              ? (parsedMidi.preset as TrackPreset)
              : parsedMidi?.isDrum
                ? "drums"
                : (meta.midiPreset ?? "fx");
          const sfzId = parsedMidi?.sfzInstrumentId ?? null;
          const instId = parsedMidi
            ? (sfzId ??
              findInstrumentIdForGm(
                parsedMidi.isDrum,
                parsedMidi.bank,
                parsedMidi.program
              ))
            : (meta.midiInstId ?? "fx-audio");
          const inst = getInstrumentById(instId);
          const channel = parsedMidi?.isDrum
            ? pickDrumChannel(nextTracks)
            : pickNextChannel(nextTracks);

          const cleanAudioSnapshot: HybridStemSnapshot = {
            volume: 85,
            pan: 0,
            hallSend: 0,
            sidechainDuck: 0,
            fx: { ...DEFAULT_FX, slots: [] },
          };
          const midiFx =
            parsedMidi && autoApplyFxForHybrid
              ? (parsedMidi.suggestedFxParams ??
                (parsedMidi.suggestedFxPreset
                  ? buildFxParamsFromPreset(parsedMidi.suggestedFxPreset)
                  : null) ?? { ...DEFAULT_FX, slots: [] })
              : { ...DEFAULT_FX, slots: [] };
          const midiSnapshot: HybridStemSnapshot = {
            volume:
              typeof parsedMidi?.defaultVolume === "number"
                ? Math.max(0, Math.min(100, parsedMidi.defaultVolume))
                : parsedMidi?.isDrum
                  ? 86
                  : 80,
            pan:
              typeof parsedMidi?.defaultPan === "number"
                ? Math.max(-100, Math.min(100, parsedMidi.defaultPan))
                : 0,
            hallSend: parsedMidi?.defaultHallSend ?? 0,
            sidechainDuck: parsedMidi?.defaultSidechainDuck ?? 0,
            fx: midiFx,
          };

          const activeSnap = startInMidi ? midiSnapshot : cleanAudioSnapshot;
          const inactiveSnap = startInMidi
            ? cleanAudioSnapshot
            : hasMidiNotes
              ? midiSnapshot
              : null;

          const hybridTrack: Track = {
            id: makeId(`track-hybrid-${stem.stemKind}`),
            name: startInMidi && parsedMidi ? parsedMidi.name : meta.label,
            preset: resolvedPreset,
            instrumentId: inst.id,
            sfzInstrumentId: sfzId,
            sidechainDuck: activeSnap.sidechainDuck ?? 0,
            hallSend: activeSnap.hallSend,
            hybridSourceMode: startInMidi ? "midi" : "audio",
            hybridMatchScore: formatHybridDisplayScore(
              stem.midiMatchScore,
              startInMidi,
              state.smartHybridThreshold
            ),
            hybridInactiveSnapshot: inactiveSnap,
            midiChannel: channel,
            color: meta.color,
            muted: false,
            solo: false,
            volume: activeSnap.volume,
            pan: activeSnap.pan,
            octave: inst.defaultOctave,
            strumEnabled: inst.defaultStrum,
            oneKeyChords: false,
            chordMode: "auto",
            notes: (parsedMidi?.notes ?? []).map((n) => ({
              id: makeId("note"),
              pitch: n.pitch,
              startBeat: n.startBeat,
              durationBeats: n.durationBeats,
              velocity: n.velocity,
              label: n.label,
            })),
            controlEvents: parsedMidi?.controlEvents ?? [],
            audioClips: [clip],
            fx: activeSnap.fx,
            mic: { ...DEFAULT_MIC },
          };

          nextTracks.push(hybridTrack);
          if (!firstAddedId) firstAddedId = hybridTrack.id;
          continue;
        }

        const channel = pickNextChannel(nextTracks);
        const audioTrack: Track = {
          id: makeId(`track-stem-${stem.stemKind}`),
          name: meta.label,
          preset: "fx",
          instrumentId: "fx-audio",
          midiChannel: channel,
          color: meta.color,
          muted: false,
          solo: false,
          volume: 85,
          pan: 0,
          octave: 4,
          strumEnabled: false,
          oneKeyChords: false,
          chordMode: "auto",
          notes: [],
          audioClips: [clip],
          fx: { ...DEFAULT_FX },
          mic: { ...DEFAULT_MIC },
        };

        nextTracks.push(audioTrack);
        if (!firstAddedId) firstAddedId = audioTrack.id;

        if (
          includeMidi &&
          stem.midiNotes.length > 0 &&
          meta.midiPreset &&
          meta.midiInstId
        ) {
          const inst = getInstrumentById(meta.midiInstId);
          const midiChannel = pickNextChannel(nextTracks);
          const midiTrack: Track = {
            id: makeId(`track-midi-${stem.stemKind}`),
            name: `${meta.label} (MIDI)`,
            preset: meta.midiPreset,
            instrumentId: inst.id,
            midiChannel,
            color: meta.color,
            // Muted by default so it doesn't double up with the audio stem until soloed/unmuted
            muted: true,
            solo: false,
            volume: 80,
            pan: 0,
            octave: inst.defaultOctave,
            strumEnabled: inst.defaultStrum,
            oneKeyChords: false,
            chordMode: "auto",
            notes: stem.midiNotes.map((n) => ({
              id: makeId("note"),
              pitch: n.pitch,
              startBeat: n.startBeat,
              durationBeats: n.durationBeats,
              velocity: n.velocity,
              label: n.label,
            })),
            audioClips: [],
            fx: { ...DEFAULT_FX },
            mic: { ...DEFAULT_MIC },
          };
          nextTracks.push(midiTrack);
        }
      }

      const aiMidiTracks = result.midiTracks ?? [];
      const hasAudioStems = result.stems.length > 0;
      const autoApplyFx = result.autoApplyFx ?? true;

      for (const parsedTrack of aiMidiTracks) {
        if (parsedTrack.notes.length === 0) continue;
        const resolvedPreset: TrackPreset =
          parsedTrack.preset in TRACK_PRESETS
            ? (parsedTrack.preset as TrackPreset)
            : parsedTrack.isDrum
              ? "drums"
              : "synth";
        const sfzId = parsedTrack.sfzInstrumentId ?? null;
        const instId =
          sfzId ??
          findInstrumentIdForGm(
            parsedTrack.isDrum,
            parsedTrack.bank,
            parsedTrack.program
          );
        const inst = getInstrumentById(instId);
        const presetMeta = TRACK_PRESETS[resolvedPreset];
        const midiChannel = parsedTrack.isDrum
          ? pickDrumChannel(nextTracks)
          : pickNextChannel(nextTracks);
        const fx = autoApplyFx
          ? (parsedTrack.suggestedFxParams ??
            (parsedTrack.suggestedFxPreset
              ? buildFxParamsFromPreset(parsedTrack.suggestedFxPreset)
              : null) ?? { ...DEFAULT_FX })
          : { ...DEFAULT_FX };

        const midiTrack: Track = {
          id: makeId(`track-aimidi-${resolvedPreset}`),
          name: parsedTrack.name,
          preset: resolvedPreset,
          instrumentId: inst.id,
          sfzInstrumentId: sfzId,
          sidechainDuck: parsedTrack.defaultSidechainDuck ?? 0,
          hallSend: parsedTrack.defaultHallSend ?? 0,
          midiChannel,
          color: presetMeta.color,
          // Unmuted when importing Full MIDI; muted when audio stems are also present so they don't double up
          muted: hasAudioStems,
          solo: false,
          volume:
            typeof parsedTrack.defaultVolume === "number"
              ? Math.max(0, Math.min(100, parsedTrack.defaultVolume))
              : parsedTrack.isDrum
                ? 84
                : 80,
          pan:
            typeof parsedTrack.defaultPan === "number"
              ? Math.max(-100, Math.min(100, parsedTrack.defaultPan))
              : 0,
          octave: inst.defaultOctave,
          strumEnabled: inst.defaultStrum,
          oneKeyChords: false,
          chordMode: "auto",
          notes: parsedTrack.notes.map((n) => ({
            id: makeId("note"),
            pitch: n.pitch,
            startBeat: n.startBeat,
            durationBeats: n.durationBeats,
            velocity: n.velocity,
            label: n.label,
          })),
          controlEvents: parsedTrack.controlEvents ?? [],
          audioClips: [],
          fx,
          mic: { ...DEFAULT_MIC },
        };
        nextTracks.push(midiTrack);
        if (!firstAddedId) firstAddedId = midiTrack.id;
      }

      const hydratedNextTracks = nextTracks.map(ensureTrackMidiClips);
      syncSequencer(hydratedNextTracks);

      return {
        past: pushPast(state),
        future: [],
        tracks: hydratedNextTracks,
        selectedTrackId: firstAddedId ?? state.selectedTrackId,
        selectedNoteId: null,
        selectedClipId: null,
        selectedClips: [],
        bpm: nextBpm,
        musicalKey: nextKey,
        projectName:
          (state.tracks.length === 0 || replacingBlank) && result.songName
            ? result.songName
            : state.projectName,
        isDirty: true,
      };
    });

    if (applyBpm && result.detectedBpm && result.detectedBpm > 0) {
      const snap = await audioApi.setBpm(nextBpm);
      playbackClock.applySnapshot(snap);
    }
    void get().syncAllBusSfz();

    const parts: string[] = [];
    const aiMidiCount = (result.midiTracks ?? []).filter(
      (t) => t.notes.length > 0
    ).length;
    const totalMidiNotes = (result.midiTracks ?? []).reduce(
      (acc, t) => acc + t.notes.length,
      0
    );
    const smartHybridStems = result.stems.filter(
      (s) =>
        s.midiTrack != null ||
        typeof s.midiMatchScore === "number" ||
        s.defaultToMidi === true
    );
    if (smartHybridStems.length > 0) {
      const midiActiveCount = result.stems.filter(
        (s) => s.defaultToMidi && (s.midiTrack?.notes.length ?? 0) > 0
      ).length;
      const audioActiveCount = result.stems.length - midiActiveCount;
      parts.push(`${midiActiveCount} MIDI + ${audioActiveCount} Audio Stems`);
    } else if (result.stems.length === 1 && result.stems[0].stemKind === "full") {
      parts.push("Full Track");
    } else if (result.stems.length > 0) {
      parts.push(`${result.stems.length} stems`);
    }
    if (aiMidiCount > 0) {
      parts.push(`${aiMidiCount} MIDI tracks (${totalMidiNotes.toLocaleString()} notes)`);
    }
    if (applyBpm && result.detectedBpm && result.detectedBpm > 0) {
      parts.push(`${nextBpm} BPM`);
    }
    if (result.detectedKey) {
      parts.push(result.detectedKey);
    }
    if (firstDownbeat > 0.005) {
      parts.push("aligned to Bar 1");
    }
    get().showToast(`Imported "${result.songName}" (${parts.join(" • ")})!`);
  },

  extractStemMidi: async (trackId: string) => {
    const current = get();
    if (current.extractingStemTrackIds[trackId]) return;
    const sourceTrack = current.tracks.find((t) => t.id === trackId);
    const clip = sourceTrack?.audioClips[0];
    if (!sourceTrack || !clip) {
      current.showToast("No audio stem clip found on this track.");
      return;
    }

    const clipStartBeat = Math.max(0, clip.startBeat ?? 0);
    const extractBpm =
      clip.originalBpm && clip.originalBpm > 1 ? clip.originalBpm : current.bpm;
    const firstDownbeatSec =
      typeof clip.firstDownbeatSec === "number"
        ? Math.max(0, clip.firstDownbeatSec)
        : Math.max(0, clip.trimStartSecs ?? 0);

    set((state) => ({
      extractingStemTrackIds: { ...state.extractingStemTrackIds, [trackId]: true },
    }));
    get().showToast(`Extracting editable MIDI from "${sourceTrack.name}"...`);

    try {
      const res = await audioApi.extractStemMidi({
        filePath: clip.filePath,
        stemKind: clip.stemKind ?? null,
        bpm: extractBpm,
        detectedKey: get().musicalKey,
        firstDownbeatSec,
        autoApplyFx: true,
      });

      const validTracks = res.tracks.filter((t) => t.notes.length > 0);
      if (validTracks.length === 0) {
        get().showToast(`No playable MIDI notes detected in "${sourceTrack.name}".`);
        return;
      }

      let totalNotes = 0;
      let firstCreatedName = validTracks[0].name;

      set((state) => {
        const nextTracks = [...state.tracks];
        const sourceIdx = nextTracks.findIndex((t) => t.id === trackId);
        if (sourceIdx >= 0) {
          nextTracks[sourceIdx] = { ...nextTracks[sourceIdx], muted: true };
        }

        const insertedTracks: Track[] = [];
        for (const parsedTrack of validTracks) {
          const resolvedPreset: TrackPreset =
            parsedTrack.preset in TRACK_PRESETS
              ? (parsedTrack.preset as TrackPreset)
              : parsedTrack.isDrum
                ? "drums"
                : "synth";
          const sfzId = parsedTrack.sfzInstrumentId ?? null;
          const instId =
            sfzId ??
            findInstrumentIdForGm(
              parsedTrack.isDrum,
              parsedTrack.bank,
              parsedTrack.program
            );
          const inst = getInstrumentById(instId);
          const presetMeta = TRACK_PRESETS[resolvedPreset];
          const combined = [...nextTracks, ...insertedTracks];
          const midiChannel = parsedTrack.isDrum
            ? pickDrumChannel(combined)
            : pickNextChannel(combined);
          const fx =
            parsedTrack.suggestedFxParams ??
            (parsedTrack.suggestedFxPreset
              ? buildFxParamsFromPreset(parsedTrack.suggestedFxPreset)
              : null) ?? { ...DEFAULT_FX };

          totalNotes += parsedTrack.notes.length;
          insertedTracks.push({
            id: makeId(`track-extract-${resolvedPreset}`),
            name: parsedTrack.name,
            preset: resolvedPreset,
            instrumentId: inst.id,
            sfzInstrumentId: sfzId,
            sidechainDuck: parsedTrack.defaultSidechainDuck ?? 0,
            hallSend: parsedTrack.defaultHallSend ?? 0,
            midiChannel,
            color: presetMeta.color,
            muted: false,
            solo: false,
            volume:
              typeof parsedTrack.defaultVolume === "number"
                ? Math.max(0, Math.min(100, parsedTrack.defaultVolume))
                : parsedTrack.isDrum
                  ? 86
                  : 80,
            pan:
              typeof parsedTrack.defaultPan === "number"
                ? Math.max(-100, Math.min(100, parsedTrack.defaultPan))
                : 0,
            octave: inst.defaultOctave,
            strumEnabled: inst.defaultStrum,
            oneKeyChords: false,
            chordMode: "auto",
            notes: parsedTrack.notes.map((n) => ({
              id: makeId("note"),
              pitch: n.pitch,
              startBeat: n.startBeat + clipStartBeat,
              durationBeats: n.durationBeats,
              velocity: n.velocity,
              label: n.label,
            })),
            controlEvents: (parsedTrack.controlEvents ?? []).map((ev) => ({
              ...ev,
              beat: ev.beat + clipStartBeat,
            })),
            audioClips: [],
            fx,
            mic: { ...DEFAULT_MIC },
          });
        }

        if (insertedTracks.length > 0) {
          firstCreatedName = insertedTracks[0].name;
        }
        const insertAt = sourceIdx >= 0 ? sourceIdx + 1 : nextTracks.length;
        nextTracks.splice(insertAt, 0, ...insertedTracks.map(ensureTrackMidiClips));
        syncSequencer(nextTracks);

        return {
          past: pushPast(state),
          future: [],
          tracks: nextTracks,
          selectedTrackId: insertedTracks[0]?.id ?? state.selectedTrackId,
          selectedNoteId: null,
          selectedClipId: null,
          selectedClips: [],
          isDirty: true,
        };
      });

      void get().syncAllBusSfz();
      get().showToast(
        `Extracted ${validTracks.length === 1 ? `"${firstCreatedName}"` : `${validTracks.length} MIDI tracks`} (${totalNotes.toLocaleString()} notes) — muted original stem.`
      );
    } catch (err) {
      get().showToast(String(err));
    } finally {
      set((state) => {
        const next = { ...state.extractingStemTrackIds };
        delete next[trackId];
        return { extractingStemTrackIds: next };
      });
    }
  },

  toggleHybridTrackMode: async (trackId: string) => {
    const current = get();
    if (current.extractingStemTrackIds[trackId]) return;
    const track = current.tracks.find((t) => t.id === trackId);
    if (!track) return;

    const currentMode = track.hybridSourceMode ?? (track.audioClips.length > 0 && track.notes.length === 0 ? "audio" : null);
    if (!currentMode) return;

    // Switching MIDI -> Audio Stem: swap mix/FX cleanly without losing user MIDI edits
    if (currentMode === "midi") {
      if (track.audioClips.length === 0) {
        current.showToast(`"${track.name}" has no linked audio stem to switch back to.`);
        return;
      }
      set((state) => {
        const nextTracks = state.tracks.map((t) => {
          if (t.id !== trackId) return t;
          const prevMidiSnap: HybridStemSnapshot = {
            volume: t.volume,
            pan: t.pan,
            hallSend: t.hallSend ?? 0,
            sidechainDuck: t.sidechainDuck ?? 0,
            fx: t.fx,
          };
          const audioSnap: HybridStemSnapshot = t.hybridInactiveSnapshot ?? {
            volume: 85,
            pan: 0,
            hallSend: 0,
            sidechainDuck: 0,
            fx: { ...DEFAULT_FX, slots: [] },
          };
          return {
            ...t,
            hybridSourceMode: "audio" as const,
            hybridInactiveSnapshot: prevMidiSnap,
            volume: audioSnap.volume,
            pan: audioSnap.pan,
            hallSend: audioSnap.hallSend,
            sidechainDuck: audioSnap.sidechainDuck ?? 0,
            fx: audioSnap.fx,
          };
        });
        syncSequencer(nextTracks);
        return {
          past: pushPast(state),
          future: [],
          tracks: nextTracks,
          selectedNoteId: null,
          isDirty: true,
        };
      });
      get().showToast(`Switched "${track.name}" to synced Audio Stem.`);
      return;
    }

    // Switching Audio Stem -> MIDI when editable notes already exist
    if (track.notes.length > 0) {
      set((state) => {
        const nextTracks = state.tracks.map((t) => {
          if (t.id !== trackId) return t;
          const prevAudioSnap: HybridStemSnapshot = {
            volume: t.volume,
            pan: t.pan,
            hallSend: t.hallSend ?? 0,
            sidechainDuck: t.sidechainDuck ?? 0,
            fx: t.fx,
          };
          const midiSnap: HybridStemSnapshot = t.hybridInactiveSnapshot ?? {
            volume: 80,
            pan: 0,
            hallSend: 0,
            sidechainDuck: 0,
            fx: { ...DEFAULT_FX, slots: [] },
          };
          return ensureTrackMidiClips({
            ...t,
            hybridSourceMode: "midi" as const,
            hybridInactiveSnapshot: prevAudioSnap,
            volume: midiSnap.volume,
            pan: midiSnap.pan,
            hallSend: midiSnap.hallSend,
            sidechainDuck: midiSnap.sidechainDuck ?? 0,
            fx: midiSnap.fx,
          });
        });
        syncSequencer(nextTracks);
        return {
          past: pushPast(state),
          future: [],
          tracks: nextTracks,
          selectedClipId: null,
          selectedClips: [],
          isDirty: true,
        };
      });
      void get().syncAllBusSfz();
      get().showToast(`Switched "${track.name}" to editable MIDI.`);
      return;
    }

    // Switching Audio Stem -> MIDI for an untranscribed stem (e.g. Vocals): extract in-place
    const clip = track.audioClips[0];
    if (!clip) return;
    const clipStartBeat = Math.max(0, clip.startBeat ?? 0);
    const extractBpm =
      clip.originalBpm && clip.originalBpm > 1 ? clip.originalBpm : current.bpm;
    const firstDownbeatSec =
      typeof clip.firstDownbeatSec === "number"
        ? Math.max(0, clip.firstDownbeatSec)
        : Math.max(0, clip.trimStartSecs ?? 0);

    set((state) => ({
      extractingStemTrackIds: { ...state.extractingStemTrackIds, [trackId]: true },
    }));
    get().showToast(`Extracting editable MIDI for "${track.name}"...`);

    try {
      const res = await audioApi.extractStemMidi({
        filePath: clip.filePath,
        stemKind: clip.stemKind ?? null,
        bpm: extractBpm,
        detectedKey: get().musicalKey,
        firstDownbeatSec,
        autoApplyFx: true,
      });
      const validTracks = res.tracks.filter((t) => t.notes.length > 0);
      if (validTracks.length === 0) {
        get().showToast(`No playable MIDI notes detected in "${track.name}".`);
        return;
      }
      const primary = validTracks.reduce((best, item) =>
        item.notes.length > best.notes.length ? item : best
      );
      const resolvedPreset: TrackPreset =
        primary.preset in TRACK_PRESETS
          ? (primary.preset as TrackPreset)
          : primary.isDrum
            ? "drums"
            : "synth";
      const sfzId = primary.sfzInstrumentId ?? null;
      const instId =
        sfzId ??
        findInstrumentIdForGm(primary.isDrum, primary.bank, primary.program);
      const inst = getInstrumentById(instId);
      const midiFx =
        primary.suggestedFxParams ??
        (primary.suggestedFxPreset
          ? buildFxParamsFromPreset(primary.suggestedFxPreset)
          : null) ?? { ...DEFAULT_FX };
      const midiVol =
        typeof primary.defaultVolume === "number"
          ? Math.max(0, Math.min(100, primary.defaultVolume))
          : primary.isDrum
            ? 86
            : 80;
      const midiPan =
        typeof primary.defaultPan === "number"
          ? Math.max(-100, Math.min(100, primary.defaultPan))
          : 0;

      // Abort silently if track was deleted or user opened another project/template mid-extraction
      if (!get().tracks.some((t) => t.id === trackId)) {
        return;
      }

      set((state) => {
        const nextTracks = state.tracks.map((t) => {
          if (t.id !== trackId) return t;
          const prevAudioSnap: HybridStemSnapshot = {
            volume: t.volume,
            pan: t.pan,
            hallSend: t.hallSend ?? 0,
            sidechainDuck: t.sidechainDuck ?? 0,
            fx: t.fx,
          };
          return ensureTrackMidiClips({
            ...t,
            preset: resolvedPreset,
            instrumentId: inst.id,
            sfzInstrumentId: sfzId,
            sidechainDuck: primary.defaultSidechainDuck ?? 0,
            hallSend: primary.defaultHallSend ?? 0,
            hybridSourceMode: "midi" as const,
            hybridMatchScore: null,
            hybridInactiveSnapshot: prevAudioSnap,
            volume: midiVol,
            pan: midiPan,
            octave: inst.defaultOctave,
            strumEnabled: inst.defaultStrum,
            notes: primary.notes.map((n) => ({
              id: makeId("note"),
              pitch: n.pitch,
              startBeat: n.startBeat + clipStartBeat,
              durationBeats: n.durationBeats,
              velocity: n.velocity,
              label: n.label,
            })),
            controlEvents: (primary.controlEvents ?? []).map((ev) => ({
              ...ev,
              beat: ev.beat + clipStartBeat,
            })),
            fx: midiFx,
          });
        });
        syncSequencer(nextTracks);
        return {
          past: pushPast(state),
          future: [],
          tracks: nextTracks,
          selectedClipId: null,
          selectedClips: [],
          isDirty: true,
        };
      });
      void get().syncAllBusSfz();
      get().showToast(
        `Switched "${track.name}" to editable MIDI (${primary.notes.length.toLocaleString()} notes).`
      );
    } catch (err) {
      get().showToast(String(err));
    } finally {
      set((state) => {
        const next = { ...state.extractingStemTrackIds };
        delete next[trackId];
        return { extractingStemTrackIds: next };
      });
    }
  },

  importMidiFile: async (
    parsed: ParsedMidiFile,
    options?: { applyDetectedBpm?: boolean; autoApplyFx?: boolean }
  ) => {
    const applyBpm = options?.applyDetectedBpm ?? true;
    const autoApplyFx = options?.autoApplyFx ?? true;
    const nextBpm =
      applyBpm && parsed.detectedBpm > 0
        ? Math.round(Math.min(240, Math.max(40, parsed.detectedBpm)))
        : get().bpm;

    set((state) => {
      const replacingBlank = isUntouchedBlankProject(state.tracks);
      const nextTracks: Track[] = replacingBlank ? [] : [...state.tracks];
      let firstAddedId: string | null = null;

      for (const parsedTrack of parsed.tracks) {
        if (parsedTrack.notes.length === 0) continue;
        const resolvedPreset: TrackPreset =
          parsedTrack.preset in TRACK_PRESETS
            ? (parsedTrack.preset as TrackPreset)
            : parsedTrack.isDrum
              ? "drums"
              : "synth";
        const sfzId = parsedTrack.sfzInstrumentId ?? null;
        const instId =
          sfzId ??
          findInstrumentIdForGm(
            parsedTrack.isDrum,
            parsedTrack.bank,
            parsedTrack.program
          );
        const inst = getInstrumentById(instId);
        const presetMeta = TRACK_PRESETS[resolvedPreset];
        const midiChannel = parsedTrack.isDrum
          ? pickDrumChannel(nextTracks)
          : pickNextChannel(nextTracks);
        const fx = autoApplyFx
          ? (parsedTrack.suggestedFxParams ??
            (parsedTrack.suggestedFxPreset
              ? buildFxParamsFromPreset(parsedTrack.suggestedFxPreset)
              : null) ?? { ...DEFAULT_FX })
          : { ...DEFAULT_FX };

        const track: Track = {
          id: makeId(`track-mid-${resolvedPreset}`),
          name: parsedTrack.name,
          preset: resolvedPreset,
          instrumentId: inst.id,
          sfzInstrumentId: sfzId,
          sidechainDuck: parsedTrack.defaultSidechainDuck ?? 0,
          hallSend: parsedTrack.defaultHallSend ?? 0,
          midiChannel,
          color: presetMeta.color,
          muted: false,
          solo: false,
          volume:
            typeof parsedTrack.defaultVolume === "number"
              ? Math.max(0, Math.min(100, parsedTrack.defaultVolume))
              : parsedTrack.isDrum
                ? 84
                : 80,
          pan:
            typeof parsedTrack.defaultPan === "number"
              ? Math.max(-100, Math.min(100, parsedTrack.defaultPan))
              : 0,
          octave: inst.defaultOctave,
          strumEnabled: inst.defaultStrum,
          oneKeyChords: false,
          chordMode: "auto",
          notes: parsedTrack.notes.map((n) => ({
            id: makeId("note"),
            pitch: n.pitch,
            startBeat: n.startBeat,
            durationBeats: n.durationBeats,
            velocity: n.velocity,
            label: n.label,
          })),
          controlEvents: parsedTrack.controlEvents ?? [],
          audioClips: [],
          fx,
          mic: { ...DEFAULT_MIC },
        };
        nextTracks.push(track);
        if (!firstAddedId) firstAddedId = track.id;
      }

      const hydratedNextTracks = nextTracks.map(ensureTrackMidiClips);
      syncSequencer(hydratedNextTracks);

      return {
        past: pushPast(state),
        future: [],
        tracks: hydratedNextTracks,
        selectedTrackId: firstAddedId ?? state.selectedTrackId,
        selectedNoteId: null,
        selectedClipId: null,
        selectedClips: [],
        bpm: nextBpm,
        projectName:
          (state.tracks.length === 0 || replacingBlank) && parsed.name
            ? parsed.name
            : state.projectName,
        isDirty: true,
      };
    });

    if (applyBpm && parsed.detectedBpm > 0) {
      const snap = await audioApi.setBpm(nextBpm);
      playbackClock.applySnapshot(snap);
    }
    void get().syncAllBusSfz();

    get().showToast(
      `Imported MIDI "${parsed.name}" (${parsed.tracks.length} tracks • ${parsed.totalNotes.toLocaleString()} notes • ${nextBpm} BPM)`
    );
  },

  exportProjectMidi: async (destPath: string) => {
    const state = get();
    const anySolo = state.tracks.some((t) => t.solo);
    const midiTracks = state.tracks
      .filter((t) => isExportableMidiTrack(t, anySolo))
      .map((t) => {
        const inst = getInstrumentById(t.instrumentId);
        const isDrum = isDrumTrackForPitchFilter(t.preset, inst.isDrum);
        return {
          name: t.name,
          isDrum,
          program: inst.program,
          notes: getTrackPlayableNotes(t)
            .filter((n) => !isDrum || isDrumPitchAudible(t, n.pitch))
            .map((n) => ({
              pitch: Math.max(0, Math.min(127, Math.round(n.pitch))),
              startBeat: Math.max(0, n.startBeat),
              durationBeats: Math.max(0.05, n.durationBeats),
              velocity: Math.max(1, Math.min(127, Math.round(n.velocity))),
            })),
        };
      })
      .filter((t) => t.notes.length > 0);

    if (midiTracks.length === 0) {
      throw new Error("No active MIDI tracks with notes to export.");
    }

    const res = await audioApi.exportMidiFile(destPath, {
      bpm: state.bpm,
      tracks: midiTracks,
    });
    get().showToast(
      `Exported MIDI (${res.trackCount} tracks, ${res.noteCount.toLocaleString()} notes)`
    );
    return res;
  },

  dropFxClipOnTimeline: (item: FxLibraryItem, targetTrackId?: string) => {
    set((state) => {
      let tracks = state.tracks;
      let target =
        (targetTrackId ? tracks.find((t) => t.id === targetTrackId) : null) ??
        tracks.find(
          (t) =>
            t.id === state.selectedTrackId &&
            (t.preset === "fx" || t.preset === "mic")
        ) ??
        tracks.find((t) => t.preset === "fx") ??
        null;

      if (!target) {
        const meta = TRACK_PRESETS.fx;
        const count = tracks.filter((t) => t.preset === "fx").length + 1;
        const newTrack: Track = {
          id: makeId("track"),
          name: count === 1 ? "FX" : `FX ${count}`,
          preset: "fx",
          instrumentId: meta.defaultInstrumentId,
          midiChannel: pickNextChannel(tracks),
          color: meta.color,
          muted: false,
          solo: false,
          volume: 85,
          pan: 0,
          octave: 4,
          strumEnabled: false,
          oneKeyChords: false,
          chordMode: "auto",
          notes: [],
          audioClips: [],
          fx: { ...DEFAULT_FX },
          mic: { ...DEFAULT_MIC },
        };
        tracks = [...tracks, newTrack];
        target = newTrack;
      }

      const maxBeats =
        computeTimelineTotalBars(tracks, state.bpm, state.markers) *
        BEATS_PER_BAR;
      const startBeat = snapBeat(
        playbackClock.getBeat(),
        state.snapEnabled,
        maxBeats
      );
      const newClip: AudioClip = {
        id: makeId("clip"),
        trackId: target.id,
        name: item.name,
        filePath: item.filePath,
        sampleRate: item.sampleRate,
        totalDurationSecs: item.durationSecs,
        startBeat,
        trimStartSecs: 0,
        durationSecs: item.durationSecs,
        peaks: item.peaks,
        originalBpm: state.bpm,
        syncToBpm: false,
        pitchSemitones: 0,
      };

      const nextTracks = tracks.map((t) =>
        t.id === target!.id
          ? { ...t, audioClips: [...t.audioClips, newClip] }
          : t
      );
      syncSequencer(nextTracks);

      return {
        past: pushPast(state),
        future: [],
        tracks: nextTracks,
        selectedTrackId: target.id,
        selectedClipId: newClip.id,
        selectedClips: [{ trackId: target.id, clipId: newClip.id, kind: "audio" }],
        isDirty: true,
      };
    });
    const st = get();
    const targetTrack = st.tracks.find((t) => t.id === st.selectedTrackId);
    const placedClip = targetTrack?.audioClips.find(
      (c) => c.id === st.selectedClipId
    );
    if (targetTrack && placedClip) {
      get().showToast(
        `Dropped "${item.name}" on ${targetTrack.name} at beat ${(placedClip.startBeat + 1).toFixed(1)}`
      );
    }
  },

  updateTrackMic: (trackId: string, patch: Partial<MicSettings>) => {
    set((state) => ({
      tracks: state.tracks.map((t) => {
        if (t.id === trackId) {
          return { ...t, mic: { ...t.mic, ...patch } };
        }
        // Single-arm & single-monitor safety when arming or enabling monitor on another track
        if (patch.armed === true && t.mic.armed) {
          return { ...t, mic: { ...t.mic, armed: false, monitor: false } };
        }
        if (patch.monitor === true && t.mic.monitor) {
          return { ...t, mic: { ...t.mic, monitor: false } };
        }
        return t;
      }),
    }));
    const st = get();
    if (
      patch.gain !== undefined ||
      patch.monitor !== undefined ||
      patch.armed !== undefined
    ) {
      syncActiveMonitorRouting(st.tracks, st.selectedTrackId);
    }
  },

  refreshMicDevices: async () => {
    try {
      const devices = await audioApi.listMicDevices();
      set({ micDevices: devices });
    } catch {
      set({ micDevices: [] });
    }
  },

  selectMicDevice: async (trackId: string, deviceName: string | null) => {
    set((state) => ({
      tracks: state.tracks.map((t) =>
        t.id === trackId
          ? { ...t, mic: { ...t.mic, inputDevice: deviceName } }
          : t
      ),
    }));
    try {
      const status = await audioApi.selectMicDevice(deviceName);
      if (status.error) {
        get().showToast(`Mic warning: ${status.error}`);
      } else if (status.activeDevice) {
        get().showToast(`Mic switched to ${status.activeDevice}`);
      }
    } catch (err) {
      get().showToast(`Failed to switch mic: ${String(err)}`);
    }
  },

  appendLiveRecordingPeaks: (ev: MicLivePeaksEvent) => {
    liveRecordingBuffer.append(ev.clipId, ev.durationSecs, ev.newPeaks);
  },

  recordNotes: (trackId, entries) => {
    if (entries.length === 0) return;
    set((state) => {
      const track = state.tracks.find((t) => t.id === trackId);
      if (!track || !isTrackMidiActive(track)) return state;
      const inst = getInstrumentById(track.instrumentId);

      const maxBeats =
        computeTimelineTotalBars(state.tracks, state.bpm, state.markers) *
        BEATS_PER_BAR;
      const newNotes: TrackNote[] = entries.map((e) => {
        const snappedStart = snapBeat(e.startBeat, state.snapEnabled, maxBeats);
        const dur = inst.isDrum
          ? 0.25
          : state.snapEnabled
            ? Math.max(
                SNAP_SUBDIVISION_BEATS,
                Math.round(e.durationBeats / SNAP_SUBDIVISION_BEATS) *
                  SNAP_SUBDIVISION_BEATS
              )
            : Math.max(0.15, Math.round(e.durationBeats * 100) / 100);
        return {
          id: makeId("note"),
          pitch: e.pitch,
          startBeat: snappedStart,
          durationBeats: dur,
          velocity: e.velocity ?? 105,
          label:
            e.label ??
            (inst.isDrum ? drumNoteToLabel(e.pitch) : midiToNoteName(e.pitch)),
        };
      });

      const nextTracks = state.tracks.map((t) =>
        t.id === trackId
          ? withReconciledTrackNotes(t, [...t.notes, ...newNotes])
          : t
      );
      syncSequencer(nextTracks);
      return {
        past: pushPast(state),
        future: [],
        tracks: nextTracks,
        isDirty: true,
      };
    });
  },

  addQuickNote: (trackId, rawBeat) => {
    const state = get();
    const track = state.tracks.find((t) => t.id === trackId);
    if (!track || !isTrackMidiActive(track)) return;
    const inst = getInstrumentById(track.instrumentId);
    const pitch = inst.isDrum ? 36 : (track.octave + 1) * 12;
    const dur = inst.isDrum ? 0.25 : 1.0;

    state.recordNotes(trackId, [
      {
        pitch,
        startBeat: rawBeat,
        durationBeats: dur,
        velocity: 102,
      },
    ]);
    audioApi.noteOn(
      track.midiChannel,
      pitch,
      102,
      inst.program,
      inst.isDrum,
      inst.bank
    );
    if (!inst.isDrum) {
      window.setTimeout(() => audioApi.noteOff(track.midiChannel, pitch), 220);
    }
  },

  pushHistoryCheckpoint: () => {
    set((state) => ({
      past: pushPast(state),
      future: [],
    }));
  },

  commitSequencerSync: () => {
    syncSequencer(get().tracks);
  },

  humanizeTrack: async (trackId, amount, style) => {
    const track = get().tracks.find((t) => t.id === trackId);
    if (!track || track.notes.length === 0) return;
    const humanized = await audioApi.humanizeTrackNotes(
      track.notes,
      get().bpm,
      amount,
      style
    );
    get().pushHistoryCheckpoint();
    set((state) => ({
      tracks: state.tracks.map((t) =>
        t.id === trackId ? withReconciledTrackNotes(t, humanized) : t
      ),
      isDirty: true,
    }));
    get().commitSequencerSync();
    get().showToast(`Humanized "${track.name}"`);
  },

  moveNote: (
    trackId,
    noteId,
    newStartBeat,
    commitHistory = false,
    syncNow = false
  ) => {
    set((state) => {
      const maxBeats =
        computeTimelineTotalBars(state.tracks, state.bpm, state.markers) *
        BEATS_PER_BAR;
      const snapped = snapBeat(newStartBeat, state.snapEnabled, maxBeats);
      const nextTracks = state.tracks.map((t) => {
        if (t.id !== trackId) return t;
        return withReconciledTrackNotes(
          t,
          t.notes.map((n) =>
            n.id === noteId ? { ...n, startBeat: snapped } : n
          )
        );
      });
      if (syncNow || commitHistory) {
        syncSequencer(nextTracks);
      }
      return commitHistory
        ? {
            past: pushPast(state),
            future: [],
            tracks: nextTracks,
            isDirty: true,
          }
        : { tracks: nextTracks, isDirty: true };
    });
  },

  moveAudioClip: (
    trackId,
    clipId,
    newStartBeat,
    commitHistory = false,
    syncNow = false,
    bypassSnap = false
  ) => {
    set((state) => {
      const maxBeats =
        computeTimelineTotalBars(state.tracks, state.bpm, state.markers) *
        BEATS_PER_BAR;
      const snapped = snapBeat(
        newStartBeat,
        state.snapEnabled && !bypassSnap,
        maxBeats
      );
      const nextTracks = state.tracks.map((t) => {
        if (t.id !== trackId) return t;
        return {
          ...t,
          audioClips: t.audioClips.map((c) =>
            c.id === clipId ? { ...c, startBeat: snapped } : c
          ),
        };
      });
      if (syncNow || commitHistory) {
        syncSequencer(nextTracks);
      }
      return commitHistory
        ? {
            past: pushPast(state),
            future: [],
            tracks: nextTracks,
            isDirty: true,
          }
        : { tracks: nextTracks, isDirty: true };
    });
  },

  trimAudioClip: (
    trackId,
    clipId,
    nextStartBeat,
    nextTrimStartSecs,
    nextDurationSecs,
    syncNow = false
  ) => {
    set((state) => {
      const nextTracks = state.tracks.map((t) => {
        if (t.id !== trackId) return t;
        return {
          ...t,
          audioClips: t.audioClips.map((c) => {
            if (c.id !== clipId) return c;
            const maxTrim = Math.max(0, c.totalDurationSecs - 0.1);
            const clampedTrim = Math.max(0, Math.min(maxTrim, nextTrimStartSecs));
            const maxDur = Math.max(0.1, c.totalDurationSecs - clampedTrim);
            const clampedDur = Math.max(0.1, Math.min(maxDur, nextDurationSecs));
            const isLooped =
              typeof c.loopTotalSecs === "number" &&
              Number.isFinite(c.loopTotalSecs) &&
              c.loopTotalSecs > c.durationSecs + 1e-5;
            const nextTotal = isLooped ? c.loopTotalSecs! : clampedDur;
            const fades = clampFadePair(
              c.fadeInSecs ?? 0,
              c.fadeOutSecs ?? 0,
              nextTotal,
              "out"
            );
            return {
              ...c,
              startBeat: Math.max(0, nextStartBeat),
              trimStartSecs: clampedTrim,
              durationSecs: clampedDur,
              loopTotalSecs: isLooped ? nextTotal : null,
              fadeInSecs: fades.fadeIn,
              fadeOutSecs: fades.fadeOut,
            };
          }),
        };
      });
      if (syncNow) {
        syncSequencer(nextTracks);
      }
      return { tracks: nextTracks, isDirty: true };
    });
  },

  deleteAudioClip: (trackId, clipId) => {
    set((state) => {
      const nextTracks = state.tracks.map((t) =>
        t.id === trackId
          ? { ...t, audioClips: t.audioClips.filter((c) => c.id !== clipId) }
          : t
      );
      const nextSel = state.selectedClips.filter(
        (c) => !(c.trackId === trackId && c.clipId === clipId && c.kind === "audio")
      );
      syncSequencer(nextTracks);
      return {
        past: pushPast(state),
        future: [],
        tracks: nextTracks,
        selectedClips: nextSel,
        selectedClipId: nextSel[0]?.clipId ?? null,
        isDirty: true,
      };
    });
  },

  toggleClipSyncToBpm: (trackId, clipId) => {
    set((state) => {
      const nextTracks = state.tracks.map((t) => {
        if (t.id !== trackId) return t;
        return {
          ...t,
          audioClips: t.audioClips.map((c) => {
            if (c.id !== clipId) return c;
            const nextSync = !Boolean(c.syncToBpm);
            const originalBpm =
              c.originalBpm && c.originalBpm > 1 ? c.originalBpm : state.bpm;
            return {
              ...c,
              syncToBpm: nextSync,
              originalBpm,
            };
          }),
        };
      });
      syncSequencer(nextTracks);
      return {
        past: pushPast(state),
        future: [],
        tracks: nextTracks,
        isDirty: true,
      };
    });
  },

  setClipPitchSemitones: (trackId, clipId, semitones, recordHistory = false) => {
    const clamped = Math.round(Math.max(-12, Math.min(12, semitones)));
    set((state) => {
      const nextTracks = state.tracks.map((t) => {
        if (t.id !== trackId) return t;
        return {
          ...t,
          audioClips: t.audioClips.map((c) =>
            c.id === clipId ? { ...c, pitchSemitones: clamped } : c
          ),
        };
      });
      syncSequencer(nextTracks);
      return recordHistory
        ? {
            past: pushPast(state),
            future: [],
            tracks: nextTracks,
            isDirty: true,
          }
        : { tracks: nextTracks, isDirty: true };
    });
  },

  deleteNote: (trackId, noteId) => {
    set((state) => {
      const target = state.tracks.find((t) => t.id === trackId);
      if (!target || !isTrackMidiActive(target)) return state;
      const nextTracks = state.tracks.map((t) =>
        t.id === trackId
          ? withReconciledTrackNotes(
              t,
              t.notes.filter((n) => n.id !== noteId)
            )
          : t
      );
      const nextSelectedIds = state.selectedNoteIds.filter((id) => id !== noteId);
      syncSequencer(nextTracks);
      return {
        past: pushPast(state),
        future: [],
        tracks: nextTracks,
        selectedNoteIds: nextSelectedIds,
        selectedNoteId: nextSelectedIds[0] ?? null,
        isDirty: true,
      };
    });
  },

  deleteSelectedNotes: (trackId) => {
    set((state) => {
      const target = state.tracks.find((t) => t.id === trackId);
      if (!target || !isTrackMidiActive(target)) return state;
      const toDelete = new Set<string>(
        state.selectedNoteIds.length > 0
          ? state.selectedNoteIds
          : state.selectedNoteId
            ? [state.selectedNoteId]
            : []
      );
      if (toDelete.size === 0) return state;
      const filteredNotes = target.notes.filter((n) => !toDelete.has(n.id));
      if (filteredNotes.length === target.notes.length) return state;
      const nextTracks = state.tracks.map((t) =>
        t.id === trackId ? withReconciledTrackNotes(t, filteredNotes) : t
      );
      syncSequencer(nextTracks);
      return {
        past: pushPast(state),
        future: [],
        tracks: nextTracks,
        selectedNoteId: null,
        selectedNoteIds: [],
        isDirty: true,
      };
    });
  },

  commitTrackNotes: (trackId, nextNotes, options) => {
    let committed = false;
    set((state) => {
      const target = state.tracks.find((t) => t.id === trackId);
      if (!target || !isTrackMidiActive(target)) return state;
      committed = true;
      const nextTracks = state.tracks.map((t) =>
        t.id === trackId ? withReconciledTrackNotes(t, nextNotes) : t
      );
      syncSequencer(nextTracks);
      const selectionPatch = options?.selectedNoteIds
        ? (() => {
            const seen = new Set<string>();
            const deduped: string[] = [];
            for (const id of options.selectedNoteIds) {
              if (id && !seen.has(id)) {
                seen.add(id);
                deduped.push(id);
              }
            }
            return {
              selectedNoteIds: deduped,
              selectedNoteId: deduped[0] ?? null,
              selectedClipId: null,
              selectedClips: [],
            };
          })()
        : {};
      return {
        ...(options?.recordHistory === false
          ? {}
          : { past: pushPast(state), future: [] }),
        tracks: nextTracks,
        ...selectionPatch,
        isDirty: true,
      };
    });
    if (committed && options?.toast) {
      get().showToast(options.toast);
    }
  },

  previewTrackNotesSync: (trackId, draftNotes) => {
    const tracks = get().tracks;
    const target = tracks.find((t) => t.id === trackId);
    if (!target || !isTrackMidiActive(target)) return;
    const previewTracks = tracks.map((t) =>
      t.id === trackId ? withReconciledTrackNotes(t, draftNotes) : t
    );
    audioApi.syncSequencerNotes(buildScheduledNotes(previewTracks));
  },

  clearTrackNotes: (trackId) => {
    set((state) => {
      const nextTracks = state.tracks.map((t) =>
        t.id === trackId ? clearTrackActiveContent(t) : t
      );
      syncSequencer(nextTracks);
      return {
        past: pushPast(state),
        future: [],
        tracks: nextTracks,
        selectedNoteId: null,
        selectedNoteIds: [],
        selectedClipId: null,
        selectedClips: [],
        isDirty: true,
      };
    });
  },

  undo: () => {
    const state = get();
    if (state.past.length === 0) return;
    const previous = state.past[state.past.length - 1];
    const remainingPast = state.past.slice(0, -1);
    const currentSnap = makeSnapshot(state);
    syncSequencer(previous.tracks);
    set({
      tracks: previous.tracks,
      markers: previous.markers,
      selectedTrackId: previous.selectedTrackId,
      selectedNoteId: null,
      selectedNoteIds: [],
      selectedClipId: null,
      selectedClips: [],
      bpm: previous.bpm,
      past: remainingPast,
      future: [currentSnap, ...state.future].slice(0, MAX_HISTORY),
      isDirty: true,
    });
    void get().syncAllBusSfz();
    if (previous.bpm !== state.bpm) {
      void audioApi
        .setBpm(previous.bpm)
        .then((snap) => playbackClock.applySnapshot(snap));
    }
  },

  redo: () => {
    const state = get();
    if (state.future.length === 0) return;
    const [next, ...remainingFuture] = state.future;
    const currentSnap = makeSnapshot(state);
    syncSequencer(next.tracks);
    set({
      tracks: next.tracks,
      markers: next.markers,
      selectedTrackId: next.selectedTrackId,
      selectedNoteId: null,
      selectedNoteIds: [],
      selectedClipId: null,
      selectedClips: [],
      bpm: next.bpm,
      past: [...state.past, currentSnap].slice(-MAX_HISTORY),
      future: remainingFuture,
      isDirty: true,
    });
    void get().syncAllBusSfz();
    if (next.bpm !== state.bpm) {
      void audioApi
        .setBpm(next.bpm)
        .then((snap) => playbackClock.applySnapshot(snap));
    }
  },

  setSoundFontStatus: (status) => {
    set({ soundfont: status });
    void get().refreshSoundFontPresets();
  },

  refreshSoundFontPresets: async () => {
    try {
      const presets = await audioApi.listSoundFontPresets();
      setLoadedSoundFontPresets(presets);
      set({ soundfontPresets: presets });
    } catch {
      setLoadedSoundFontPresets([]);
      set({ soundfontPresets: [] });
    }
  },

  showToast: (message: string) => {
    if (toastTimer !== null) {
      window.clearTimeout(toastTimer);
    }
    set({ toastMessage: message });
    toastTimer = window.setTimeout(() => {
      set({ toastMessage: null });
      toastTimer = null;
    }, 3200);
  },

  clearToast: () => {
    if (toastTimer !== null) {
      window.clearTimeout(toastTimer);
      toastTimer = null;
    }
    set({ toastMessage: null });
  },
}));
