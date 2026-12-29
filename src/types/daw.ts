export type TrackPreset =
  | "drums"
  | "piano"
  | "guitar"
  | "bass"
  | "strings"
  | "brass"
  | "synth"
  | "mic"
  | "fx";

export type InstrumentCategory =
  | "drums"
  | "piano"
  | "acoustic-guitar"
  | "electric-guitar"
  | "bass"
  | "strings"
  | "brass"
  | "synth";

export type ChordMode = "auto" | "major" | "minor";

export type HumanizeStyle =
  | "trap_pocket"
  | "guitar_strum"
  | "piano_touch"
  | "expressive_orchestra"
  | "subtle_groove";

export interface TrackNote {
  id: string;
  pitch: number; // MIDI note number (GM percussion 35..81 for drums, 24..108 for melodic)
  startBeat: number;
  durationBeats: number;
  velocity: number; // 1..127
  label: string;
}

export type ControlEventKind =
  | { type: "cc"; controller: number; value: number }
  | { type: "pitchBend"; value: number };

export interface TrackControlEvent {
  beat: number;
  kind: ControlEventKind;
}

export interface ScheduledControlEvent {
  channel: number;
  beat: number;
  kind: ControlEventKind;
}

export interface SectionMarker {
  id: string;
  name: string;
  beat: number;
  color: string;
}

export interface MidiClip {
  id: string;
  name: string;
  startBeat: number;
  lengthBeats: number;
  loopLengthBeats: number;
  offsetBeats?: number;
  fadeInBeats?: number;
  fadeOutBeats?: number;
  notes: TrackNote[];
}

export interface SelectedClipRef {
  trackId: string;
  clipId: string;
  kind: "audio" | "midi";
}

export interface ScheduledMidiFadeRegion {
  bus: number;
  startBeat: number;
  endBeat: number;
  fadeInBeats: number;
  fadeOutBeats: number;
}

export interface ScheduledNote {
  channel: number;
  bank?: number;
  program: number;
  isDrum: boolean;
  note: number;
  velocity: number;
  startBeat: number;
  durationBeats: number;
}

export type FxEffectType =
  | "eq3"
  | "filter"
  | "saturator"
  | "guitarAmp"
  | "compressor"
  | "delay"
  | "reverb"
  | "bitcrusher"
  | "tapeWobble"
  | "chorus"
  | "phaser"
  | "pingPongDelay"
  | "pitchShifter"
  | "stereoWidener";

export interface FxSlot {
  id: string;
  effect: FxEffectType;
  enabled: boolean;
  mix: number; // Wet/Dry 0..100
  param1: number; // 0..100 (or 0..24 for pitchShifter semitones -12..+12)
  param2: number; // 0..100
  param3: number; // 0..100 (used by eq3 treble)
}

export interface FxParams {
  bypassed: boolean;
  slots?: FxSlot[];
  // Legacy Phase 4 fields (kept optional/defaulted for backward compatibility)
  eqEnabled: boolean;
  eqBass: number;
  eqMid: number;
  eqTreble: number;
  ampEnabled: boolean;
  ampDrive: number;
  ampTone: number;
  compEnabled: boolean;
  compPunch: number;
  delayEnabled: boolean;
  delayMix: number;
  delayTime: number;
  reverbEnabled: boolean;
  reverbSize: number;
  reverbWet: number;
}

export interface MicSettings {
  armed: boolean;
  monitor: boolean; // Always false by default to prevent speaker feedback
  countIn: boolean;
  gain: number; // 0..150 (%)
  inputDevice: string | null; // null = System Default
  latencyOffsetMs: number; // -200..+200 ms
}

export interface AudioInputDevice {
  id: string;
  name: string;
  isDefault: boolean;
}

export interface MicStatus {
  activeDevice: string | null;
  sampleRate: number;
  isOpen: boolean;
  error: string | null;
}

export interface MicMeterSnapshot {
  level: number; // 0..1 visual meter level
  peak: number; // 0..1 instantaneous peak
  clipping: boolean;
  activeDevice: string | null;
  sampleRate: number;
  isRecording: boolean;
  monitorEnabled: boolean;
  isOpen: boolean;
  error: string | null;
}

export interface ActiveRecordingInfo {
  clipId: string;
  trackId: string;
  startBeat: number;
  filePath: string;
  fileName: string;
  sampleRate: number;
}

export interface AudioClip {
  id: string;
  trackId?: string;
  name: string;
  filePath: string;
  sampleRate: number;
  totalDurationSecs: number;
  startBeat: number;
  trimStartSecs: number;
  durationSecs: number;
  loopTotalSecs?: number | null;
  loopPhaseOffsetSecs?: number;
  fadeInSecs?: number;
  fadeOutSecs?: number;
  peaks: number[];
  originalBpm?: number | null;
  syncToBpm?: boolean;
  pitchSemitones?: number;
  stemKind?: string;
  firstDownbeatSec?: number;
}

export interface LiveRecordingClip {
  clipId: string;
  trackId: string;
  name: string;
  startBeat: number;
  durationSecs: number;
  peaks: number[];
}

export interface MicLivePeaksEvent {
  clipId: string;
  trackId: string;
  newPeaks: number[];
  durationSecs: number;
}

export interface MicStreamErrorEvent {
  message: string;
  wasRecording: boolean;
}

export interface CountInState {
  active: boolean;
  countdown: number; // 4, 3, 2, 1
  trackName: string;
}

export interface ScheduledAudioClipInput {
  clipId?: string;
  filePath: string;
  startBeat: number;
  trimStartSecs: number;
  durationSecs: number;
  loopTotalSecs?: number | null;
  loopPhaseOffsetSecs?: number;
  fadeInSecs?: number;
  fadeOutSecs?: number;
  gain: number;
  trackBus: number;
  originalBpm?: number | null;
  syncToBpm?: boolean;
  pitchSemitones?: number;
}

export interface ExtractedAudioClip {
  name: string;
  filePath: string;
  sampleRate: number;
  durationSecs: number;
  peaks: number[];
}

export interface FxLibraryItem {
  id: string;
  name: string;
  filePath: string;
  sampleRate: number;
  durationSecs: number;
  sizeBytes: number;
  peaks: number[];
}

export type AutomationTarget = "volume" | "filterCutoff";

export type AutomationViewMode = "off" | AutomationTarget;

export interface AutomationPoint {
  beat: number;
  value: number;
}

export interface AutomationLane {
  target: AutomationTarget;
  points: AutomationPoint[];
}

export type AutomationPresetId =
  | "fade_in_2_bars"
  | "fade_out_2_bars"
  | "filter_sweep_drop";

export interface TrackAutomationSyncInput {
  bus: number;
  lanes: AutomationLane[];
}

export type HybridSourceMode = "audio" | "midi";

export interface HybridStemSnapshot {
  volume: number;
  pan: number;
  hallSend: number;
  sidechainDuck?: number;
  fx: FxParams;
}

export interface Track {
  id: string;
  name: string;
  preset: TrackPreset;
  instrumentId: string;
  sfzInstrumentId?: string | null;
  sidechainDuck?: number; // 0..100
  hallSend?: number; // 0..100
  hybridSourceMode?: HybridSourceMode | null;
  hybridMatchScore?: number | null;
  hybridInactiveSnapshot?: HybridStemSnapshot | null;
  midiChannel: number; // 0..31 (9 preferred for primary drums)
  color: string;
  muted: boolean;
  solo: boolean;
  mutedDrumPitches?: number[];
  soloDrumPitches?: number[];
  volume: number; // 0..100
  pan: number; // -100 (L) .. 0 (C) .. +100 (R)
  octave: number; // 2..6 for melodic dock
  strumEnabled: boolean;
  oneKeyChords: boolean;
  chordMode: ChordMode;
  notes: TrackNote[];
  midiClips?: MidiClip[];
  controlEvents?: TrackControlEvent[];
  audioClips: AudioClip[];
  automationLanes?: AutomationLane[];
  fx: FxParams;
  mic: MicSettings;
}

export interface SoundFontPresetInfo {
  bank: number;
  program: number;
  name: string;
  isDrum: boolean;
}

export interface SoundFontStatus {
  loaded: boolean;
  name: string | null;
  path: string | null;
  label: string;
  presetCount?: number;
  drumKitCount?: number;
}

export interface SoundPackItem {
  id: string;
  name: string;
  author: string;
  version: string;
  description: string;
  filename: string;
  approxBytes: number;
  homepageUrl: string;
  installed: boolean;
  active: boolean;
  installedBytes: number | null;
  installedPath: string | null;
  recommended?: boolean;
  custom?: boolean;
}

export interface SoundPackProgressEvent {
  packId: string;
  stage:
    | "connecting"
    | "downloading"
    | "verifying"
    | "loading"
    | "done"
    | "error"
    | "cancelled";
  downloadedBytes: number;
  totalBytes: number | null;
  percent: number;
  logLine: string | null;
}

export interface InstallLogEntry {
  id: number;
  time: string;
  text: string;
  level: "info" | "success" | "error";
}

export interface TransportSnapshot {
  isPlaying: boolean;
  beatPosition: number;
  bpm: number;
  metronomeEnabled: boolean;
  loopEnabled: boolean;
  loopStartBeat: number;
  loopEndBeat: number;
  sampleRate: number;
  audioBackend: string;
  soundfont: SoundFontStatus;
}

export interface MasterMeterSnapshot {
  left: number; // 0..1
  right: number; // 0..1
  clipping: boolean;
}

export interface MixdownTrack {
  bus: number;
  volume: number;
  pan: number;
  muted: boolean;
  solo: boolean;
  fx: FxParams;
  sfzInstrumentId?: string | null;
  sidechainDuck?: number; // 0..1
  hallSend?: number; // 0..1
  notes: ScheduledNote[];
  controlEvents?: ScheduledControlEvent[];
  midiFadeRegions?: ScheduledMidiFadeRegion[];
  automationLanes?: AutomationLane[];
  audioClips: ScheduledAudioClipInput[];
}

export interface MixdownRequest {
  bpm: number;
  masterVolume: number;
  bitrateKbps?: number;
  tracks: MixdownTrack[];
}

export interface ExportProgressEvent {
  stage: "rendering" | "encoding" | "done" | "error";
  percent: number;
  message: string;
}

export interface ExportResult {
  outputPath: string;
  durationSecs: number;
  sizeBytes: number;
  format: string;
}

export interface ProjectFile {
  schemaVersion: number;
  name: string;
  bpm: number;
  musicalKey?: string | null;
  masterVolume: number;
  loopEnabled?: boolean;
  loopStartBeat?: number;
  loopEndBeat?: number;
  defaultSelectedTrackId?: string | null;
  markers?: SectionMarker[];
  tracks: Track[];
}

export interface ProjectSaveResult {
  folderPath: string;
  projectJsonPath: string;
  copiedAudioFiles: number;
  prunedCacheFiles?: number;
  projectName: string;
}

export interface ProjectLoadResult {
  folderPath: string;
  project: ProjectFile;
  missingAudioFiles: string[];
  preloadedCacheHits?: number;
}

export interface AudioCacheStats {
  fileCount: number;
  totalBytes: number;
  ramEntries: number;
  cacheDir: string | null;
}

export interface ClearAudioCacheResult {
  removedFiles: number;
  freedBytes: number;
}

export type StemMode =
  | "hybrid"
  | "full"
  | "four"
  | "six"
  | "full_midi"
  | "stems_and_midi";

export interface ExtractStemMidiRequest {
  filePath: string;
  stemKind?: string | null;
  bpm: number;
  detectedKey?: string | null;
  firstDownbeatSec: number;
  autoApplyFx?: boolean;
}

export interface ExtractStemMidiResult {
  stemKind: string;
  tracks: ParsedMidiTrack[];
  aiEngineUsed: string;
}

export type SongImportSource =
  | { kind: "localFile"; path: string }
  | { kind: "url"; url: string };

export interface SongImportRequest {
  source: SongImportSource;
  stemMode: StemMode;
  detectBpmAndMidi: boolean;
  drumAndBassBoost?: boolean;
  autoApplyFx?: boolean;
  smartHybridThreshold?: number;
}

export interface SongImportProgressEvent {
  stage:
    | "preparing"
    | "downloading"
    | "converting"
    | "separating"
    | "transcribing"
    | "boosting_drums"
    | "analyzing"
    | "done"
    | "cancelled"
    | "error"
    | string;
  percent: number;
  message: string;
  logLine?: string | null;
}

export interface AiMidiInstallProgressEvent {
  stage:
    | "preparing"
    | "installing"
    | "downloading"
    | "verifying"
    | "done"
    | "cancelled"
    | "error"
    | string;
  percent: number;
  message: string;
  logLine?: string | null;
}

export interface TranscribedNote {
  pitch: number;
  startBeat: number;
  durationBeats: number;
  velocity: number;
  label: string;
}

export interface ParsedMidiTrack {
  name: string;
  preset: TrackPreset | string;
  isDrum: boolean;
  bank: number;
  program: number;
  suggestedFxPreset: string | null;
  suggestedFxParams?: FxParams | null;
  sfzInstrumentId?: string | null;
  defaultSidechainDuck?: number;
  defaultHallSend?: number;
  notes: TranscribedNote[];
  controlEvents?: TrackControlEvent[];
  defaultVolume?: number;
  defaultPan?: number;
}

export interface ParsedMidiFile {
  name: string;
  detectedBpm: number;
  tracks: ParsedMidiTrack[];
  totalNotes: number;
  prunedTracks: number;
}

export interface MidiExportNote {
  pitch: number;
  startBeat: number;
  durationBeats: number;
  velocity: number;
}

export interface MidiExportTrack {
  name: string;
  isDrum: boolean;
  program: number;
  notes: MidiExportNote[];
}

export interface MidiExportRequest {
  bpm: number;
  tracks: MidiExportTrack[];
}

export interface MidiExportResult {
  outputPath: string;
  trackCount: number;
  noteCount: number;
  sizeBytes: number;
}

export interface ImportedStemClip {
  stemKind: "drums" | "bass" | "vocals" | "guitar" | "piano" | "other" | string;
  name: string;
  filePath: string;
  sampleRate: number;
  durationSecs: number;
  peaks: number[];
  midiNotes: TranscribedNote[];
  midiMatchScore?: number | null;
  defaultToMidi?: boolean;
  midiTrack?: ParsedMidiTrack | null;
}

export interface ImportedSongResult {
  songName: string;
  detectedBpm: number | null;
  bpmConfidence?: number | null;
  detectedKey?: string | null;
  firstDownbeatSec: number;
  downbeats?: number[];
  stems: ImportedStemClip[];
  midiTracks?: ParsedMidiTrack[];
  autoApplyFx?: boolean;
  aiEngineUsed?: string | null;
}

export interface SongImportToolsStatus {
  ffmpegReady: boolean;
  ytdlpReady: boolean;
  ytdlpSource: string | null;
  demucsReady: boolean;
  demucsSource: string | null;
  basicPitchReady: boolean;
  uvReady: boolean;
  cudaGpuName: string | null;
  yourmt3Ready: boolean;
  adtofReady: boolean;
  mt3ModelsDir: string;
}

export type SfzPackQuality = "lean" | "full";
export type SfzPackStatus = "notInstalled" | "installed" | "updateAvailable" | "corrupt" | "missing";

export interface SfzInstrumentEntry {
  id: string;
  packId: string;
  name: string;
  category: string;
  sfzPath: string;
  packRoot: string;
  fallbackBank: number;
  fallbackProgram: number;
  isDrum: boolean;
}

export interface SfzPackItem {
  id: string;
  name: string;
  author: string;
  license: string;
  description: string;
  homepageUrl: string;
  leanApproxBytes: number;
  fullApproxBytes: number;
  status: SfzPackStatus;
  installedQuality: SfzPackQuality | null;
  installedBytes: number | null;
  installedPath: string | null;
  custom: boolean;
  externalReference: boolean;
  instruments: SfzInstrumentEntry[];
}

export interface PackStorageInfo {
  path: string;
  freeBytes: number | null;
  isDefault: boolean;
}

export interface SfzPackProgressEvent {
  packId: string;
  stage: string;
  percent: number;
  downloadedBytes: number;
  totalBytes: number | null;
  message: string;
  logLine: string | null;
}
