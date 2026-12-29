import type { Track } from "../types/daw";

/** True when a track should emit and edit MIDI notes (never true for Audio-active Smart Hybrid tracks). */
export function isTrackMidiActive(track: Track): boolean {
  if (track.hybridSourceMode === "audio") return false;
  if (track.hybridSourceMode === "midi") return true;
  return track.preset !== "mic" && track.preset !== "fx";
}

/** True when a track should emit and display its synced AudioClips (never true for MIDI-active Smart Hybrid tracks). */
export function isTrackAudioActive(track: Track): boolean {
  if (track.hybridSourceMode === "midi") return false;
  return true;
}

/** Returns the effective sidechain ducking amount (0 for Audio-active Smart Hybrid stems). */
export function effectiveTrackSidechainDuck(track: Track): number {
  if (!isTrackMidiActive(track)) return 0;
  return track.sidechainDuck ?? 0;
}

/** True when a track should be included in Standard MIDI File (.mid) export. */
export function isExportableMidiTrack(track: Track, anySolo: boolean): boolean {
  return (
    isTrackMidiActive(track) &&
    track.notes.length > 0 &&
    !track.muted &&
    (!anySolo || track.solo)
  );
}

/**
 * Clears only the active representation on Smart Hybrid tracks so clearing MIDI notes
 * preserves the linked synced Audio Stem (and vice versa).
 */
export function clearTrackActiveContent(track: Track): Track {
  if (track.hybridSourceMode === "midi") {
    return { ...track, notes: [], midiClips: [], controlEvents: [] };
  }
  if (track.hybridSourceMode === "audio") {
    if (track.notes.length > 0 || (track.midiClips && track.midiClips.length > 0)) {
      const snap = track.hybridInactiveSnapshot;
      return {
        ...track,
        audioClips: [],
        hybridSourceMode: null,
        hybridInactiveSnapshot: null,
        volume: snap?.volume ?? track.volume,
        pan: snap?.pan ?? track.pan,
        hallSend: snap?.hallSend ?? track.hallSend ?? 0,
        sidechainDuck: snap?.sidechainDuck ?? track.sidechainDuck ?? 0,
        fx: snap?.fx ?? track.fx,
      };
    }
    return {
      ...track,
      audioClips: [],
      hybridSourceMode: null,
      hybridInactiveSnapshot: null,
    };
  }
  return { ...track, notes: [], midiClips: [], controlEvents: [], audioClips: [] };
}

/** Formats an integer match badge percentage without ever rounding a sub-threshold score up to `threshold`. */
export function formatHybridDisplayScore(
  score: number | null | undefined,
  defaultToMidi: boolean,
  threshold: number
): number | null {
  if (typeof score !== "number" || !Number.isFinite(score)) return null;
  const clamped = Math.max(0, Math.min(100, score));
  if (defaultToMidi) return Math.round(clamped);
  const maxBelow = Math.max(0, Math.round(threshold) - 1);
  return Math.min(Math.floor(clamped), maxBelow);
}
