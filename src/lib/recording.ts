import { isTrackAudioActive, isTrackMidiActive } from "./smartHybrid";
import type { Track } from "../types/daw";

export const DEFAULT_INPUT_LATENCY_OFFSET_MS = 15;
export const MIN_INPUT_LATENCY_OFFSET_MS = 0;
export const MAX_INPUT_LATENCY_OFFSET_MS = 200;

export function clampInputLatencyOffsetMs(ms: number): number {
  if (!Number.isFinite(ms)) return DEFAULT_INPUT_LATENCY_OFFSET_MS;
  return Math.max(
    MIN_INPUT_LATENCY_OFFSET_MS,
    Math.min(MAX_INPUT_LATENCY_OFFSET_MS, Math.round(ms))
  );
}

/**
 * Converts the user-facing positive Input Latency Offset (`0..200 ms`, default `15 ms`)
 * plus optional per-track fine trim (`-200..+200 ms`) into the signed shift expected by
 * Rust's `clips::apply_latency_offset` (negative = shift earlier onto the grid).
 */
export function computeEffectiveLatencyShiftMs(
  globalLatencyOffsetMs: number,
  trackFineOffsetMs = 0
): number {
  const globalClamped = clampInputLatencyOffsetMs(globalLatencyOffsetMs);
  const fine = Number.isFinite(trackFineOffsetMs)
    ? Math.max(-200, Math.min(200, trackFineOffsetMs))
    : 0;
  return Math.max(-250, Math.min(250, -globalClamped + fine));
}

/** Smart-Hybrid-safe check for whether a track is an Audio track that can be armed for mic/guitar capture. */
export function canTrackRecordAudio(
  track: Pick<Track, "preset" | "hybridSourceMode">
): boolean {
  const asTrack = track as Track;
  return !isTrackMidiActive(asTrack) && isTrackAudioActive(asTrack);
}

/** Finds the armed audio-recordable track, preferring the currently selected track if armed. */
export function findArmedAudioTrack(
  tracks: Track[],
  selectedTrackId: string | null
): Track | null {
  const selected = tracks.find((t) => t.id === selectedTrackId);
  if (selected && canTrackRecordAudio(selected) && selected.mic.armed) {
    return selected;
  }
  return tracks.find((t) => canTrackRecordAudio(t) && t.mic.armed) ?? null;
}

export function computeCountInBeatDurationMs(bpm: number): number {
  const clampedBpm = Number.isFinite(bpm)
    ? Math.max(40, Math.min(240, bpm))
    : 120;
  return 60000 / clampedBpm;
}

export function resolveCountInStepLabel(
  stepIndex: number
): "4" | "3" | "2" | "1" {
  const labels = ["4", "3", "2", "1"] as const;
  const clamped = Math.max(0, Math.min(3, Math.floor(stepIndex)));
  return labels[clamped];
}

/** Guards async `play()` and `startMicRecording()` continuations against mid-flight cancellation. */
export function isCountInSessionActive(
  currentGeneration: number,
  expectedGeneration: number,
  isRecording: boolean
): boolean {
  return currentGeneration === expectedGeneration && isRecording;
}
