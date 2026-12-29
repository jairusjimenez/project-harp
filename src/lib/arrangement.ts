import type {
  AudioClip,
  MidiClip,
  ScheduledMidiFadeRegion,
  SectionMarker,
  Track,
  TrackNote,
} from "../types/daw";
import { isTrackMidiActive } from "./smartHybrid";

export interface SectionMarkerPreset {
  name: string;
  color: string;
}

export const SECTION_MARKER_PRESETS: SectionMarkerPreset[] = [
  { name: "Intro", color: "#38BDF8" },
  { name: "Verse", color: "#34D399" },
  { name: "Pre-Chorus", color: "#A78BFA" },
  { name: "Chorus", color: "#F97316" },
  { name: "Bridge", color: "#F472B6" },
  { name: "Outro", color: "#94A3B8" },
];

const MIN_CLIP_BEATS = 0.25;
const MIN_NOTE_FRAGMENT_BEATS = 0.05;
const MIN_AUDIO_SECS = 0.05;

/** Snaps a marker beat to the nearest 4/4 bar boundary, clamped to >= 0. */
export function snapMarkerBeat(beat: number): number {
  if (!Number.isFinite(beat) || beat <= 0) return 0;
  return Math.max(0, Math.round(beat / 4) * 4);
}

/** True when an audio clip has active loop extension or split-loop phase offset metadata. */
export function isAudioClipLoopOrPhaseActive(clip: AudioClip): boolean {
  const hasLoopTotal =
    typeof clip.loopTotalSecs === "number" &&
    Number.isFinite(clip.loopTotalSecs) &&
    clip.loopTotalSecs > 0;
  const hasPhase =
    typeof clip.loopPhaseOffsetSecs === "number" &&
    Number.isFinite(clip.loopPhaseOffsetSecs) &&
    Math.abs(clip.loopPhaseOffsetSecs) > 1e-5;
  return hasLoopTotal || hasPhase;
}

/** Non-destructively trims the left edge of an audio clip (loop- & phase-aware). */
export function trimAudioClipLeft(
  clip: AudioClip,
  nextStartBeat: number,
  projectBpm: number
): AudioClip {
  const refBpm = getAudioClipRefBpm(clip, projectBpm);
  const beatsPerSec = refBpm / 60;
  const minDurSecs = 0.15;

  if (isAudioClipLoopOrPhaseActive(clip)) {
    const unitSecs = Math.max(MIN_AUDIO_SECS, clip.durationSecs);
    const effTotalSecs = getAudioClipEffectiveDurationSecs(clip);
    const rightEdgeBeat = clip.startBeat + effTotalSecs * beatsPerSec;
    const maxStartBeat = Math.max(0, rightEdgeBeat - minDurSecs * beatsPerSec);
    const clampedStart = Math.max(0, Math.min(maxStartBeat, nextStartBeat));
    const deltaSecs = (clampedStart - clip.startBeat) / beatsPerSec;
    const nextTotalSecs = Math.max(minDurSecs, effTotalSecs - deltaSecs);
    const prevPhase = Number.isFinite(clip.loopPhaseOffsetSecs ?? 0)
      ? (clip.loopPhaseOffsetSecs ?? 0)
      : 0;
    const nextPhase = (((prevPhase + deltaSecs) % unitSecs) + unitSecs) % unitSecs;
    const fades = clampFadePair(
      clip.fadeInSecs ?? 0,
      clip.fadeOutSecs ?? 0,
      nextTotalSecs,
      "in"
    );
    return {
      ...clip,
      startBeat: clampedStart,
      loopTotalSecs: nextTotalSecs,
      loopPhaseOffsetSecs: nextPhase,
      fadeInSecs: fades.fadeIn,
      fadeOutSecs: fades.fadeOut,
    };
  }

  const rawDeltaSecs = (nextStartBeat - clip.startBeat) / beatsPerSec;
  const minDeltaSecs = -clip.trimStartSecs;
  const maxDeltaSecs = Math.max(0, clip.durationSecs - minDurSecs);
  const clampedDeltaSecs = Math.max(minDeltaSecs, Math.min(maxDeltaSecs, rawDeltaSecs));
  const clampedStart = Math.max(0, clip.startBeat + clampedDeltaSecs * beatsPerSec);
  const actualDeltaSecs = (clampedStart - clip.startBeat) / beatsPerSec;
  const nextTrim = Math.max(0, clip.trimStartSecs + actualDeltaSecs);
  const nextDur = Math.max(
    minDurSecs,
    Math.min(clip.totalDurationSecs - nextTrim, clip.durationSecs - actualDeltaSecs)
  );
  const fades = clampFadePair(
    clip.fadeInSecs ?? 0,
    clip.fadeOutSecs ?? 0,
    nextDur,
    "in"
  );
  return {
    ...clip,
    startBeat: clampedStart,
    trimStartSecs: nextTrim,
    durationSecs: nextDur,
    loopTotalSecs: null,
    loopPhaseOffsetSecs: 0,
    fadeInSecs: fades.fadeIn,
    fadeOutSecs: fades.fadeOut,
  };
}

/** Non-destructively trims or extends the right edge of an audio clip (loop- & phase-aware). */
export function trimAudioClipRight(
  clip: AudioClip,
  nextTotalSecs: number
): AudioClip {
  const minDurSecs = 0.15;
  if (isAudioClipLoopOrPhaseActive(clip)) {
    const safeTotal = Math.max(minDurSecs, nextTotalSecs);
    const fades = clampFadePair(
      clip.fadeInSecs ?? 0,
      clip.fadeOutSecs ?? 0,
      safeTotal,
      "out"
    );
    return {
      ...clip,
      loopTotalSecs: safeTotal,
      fadeInSecs: fades.fadeIn,
      fadeOutSecs: fades.fadeOut,
    };
  }

  const maxDur = Math.max(minDurSecs, clip.totalDurationSecs - clip.trimStartSecs);
  const clampedDur = Math.max(minDurSecs, Math.min(maxDur, nextTotalSecs));
  const fades = clampFadePair(
    clip.fadeInSecs ?? 0,
    clip.fadeOutSecs ?? 0,
    clampedDur,
    "out"
  );
  return {
    ...clip,
    durationSecs: clampedDur,
    loopTotalSecs: null,
    loopPhaseOffsetSecs: 0,
    fadeInSecs: fades.fadeIn,
    fadeOutSecs: fades.fadeOut,
  };
}

/** Returns total played source seconds for an audio clip (accounting for loop extension). */
export function getAudioClipEffectiveDurationSecs(clip: AudioClip): number {
  const base =
    Number.isFinite(clip.durationSecs) && clip.durationSecs > 0
      ? clip.durationSecs
      : MIN_AUDIO_SECS;
  if (
    typeof clip.loopTotalSecs === "number" &&
    Number.isFinite(clip.loopTotalSecs) &&
    clip.loopTotalSecs > 0
  ) {
    return Math.max(MIN_AUDIO_SECS, clip.loopTotalSecs);
  }
  return Math.max(MIN_AUDIO_SECS, base);
}

/** Returns the reference BPM used to convert an audio clip's source seconds to timeline beats. */
export function getAudioClipRefBpm(clip: AudioClip, projectBpm: number): number {
  if (
    clip.syncToBpm &&
    typeof clip.originalBpm === "number" &&
    Number.isFinite(clip.originalBpm) &&
    clip.originalBpm > 1
  ) {
    return clip.originalBpm;
  }
  return Number.isFinite(projectBpm) && projectBpm > 1 ? projectBpm : 120;
}

/** Returns an audio clip's total visual/musical duration in timeline beats. */
export function getAudioClipEffectiveDurationBeats(
  clip: AudioClip,
  projectBpm: number
): number {
  const secs = getAudioClipEffectiveDurationSecs(clip);
  const refBpm = getAudioClipRefBpm(clip, projectBpm);
  return secs * (refBpm / 60);
}

/** Clamps a (fadeIn, fadeOut) pair so both stay finite, >= 0, and fadeIn + fadeOut <= totalLength. */
export function clampFadePair(
  fadeIn: number,
  fadeOut: number,
  totalLength: number,
  changed: "in" | "out"
): { fadeIn: number; fadeOut: number } {
  const safeTotal =
    Number.isFinite(totalLength) && totalLength > 0 ? totalLength : 0;
  let fi = Number.isFinite(fadeIn) ? Math.max(0, Math.min(safeTotal, fadeIn)) : 0;
  let fo = Number.isFinite(fadeOut) ? Math.max(0, Math.min(safeTotal, fadeOut)) : 0;
  if (fi + fo > safeTotal) {
    if (changed === "in") {
      fo = Math.max(0, safeTotal - fi);
    } else {
      fi = Math.max(0, safeTotal - fo);
    }
  }
  return { fadeIn: fi, fadeOut: fo };
}

/** Normalizes a MidiClip so its numeric fields are finite and safe. */
function normalizeMidiClip(clip: MidiClip): MidiClip {
  const startBeat = Number.isFinite(clip.startBeat) ? Math.max(0, clip.startBeat) : 0;
  const lengthBeats = Number.isFinite(clip.lengthBeats)
    ? Math.max(MIN_CLIP_BEATS, clip.lengthBeats)
    : 4;
  const loopLengthBeats = Number.isFinite(clip.loopLengthBeats)
    ? Math.max(MIN_CLIP_BEATS, clip.loopLengthBeats)
    : lengthBeats;
  const offsetBeats = Number.isFinite(clip.offsetBeats ?? 0)
    ? Math.max(0, clip.offsetBeats ?? 0)
    : 0;
  const fades = clampFadePair(
    clip.fadeInBeats ?? 0,
    clip.fadeOutBeats ?? 0,
    lengthBeats,
    "in"
  );
  return {
    ...clip,
    startBeat,
    lengthBeats,
    loopLengthBeats,
    offsetBeats,
    fadeInBeats: fades.fadeIn,
    fadeOutBeats: fades.fadeOut,
    notes: (clip.notes ?? []).map((n) => ({ ...n })),
  };
}

/**
 * Hydrates a track's `midiClips` from legacy flat `track.notes` when `midiClips` is empty/missing.
 * Wraps legacy notes into a single bar-aligned `MidiClip` while preserving exact note IDs and timing.
 */
export function hydrateTrackMidiClips(
  track: Track,
  makeClipId: () => string
): MidiClip[] {
  if (track.midiClips && track.midiClips.length > 0) {
    return track.midiClips.map(normalizeMidiClip);
  }
  if (!track.notes || track.notes.length === 0) {
    return [];
  }
  let minStart = Infinity;
  let maxEnd = 0;
  for (const n of track.notes) {
    const s = Number.isFinite(n.startBeat) ? Math.max(0, n.startBeat) : 0;
    const d = Number.isFinite(n.durationBeats) ? Math.max(0.0625, n.durationBeats) : 0.25;
    if (s < minStart) minStart = s;
    if (s + d > maxEnd) maxEnd = s + d;
  }
  if (!Number.isFinite(minStart)) minStart = 0;
  const startBeat = Math.max(0, Math.floor(minStart / 4) * 4);
  const endBeat = Math.max(startBeat + 4, Math.ceil(maxEnd / 4) * 4);
  const lengthBeats = endBeat - startBeat;

  return [
    {
      id: makeClipId(),
      name: track.name || "MIDI Clip",
      startBeat,
      lengthBeats,
      loopLengthBeats: lengthBeats,
      offsetBeats: 0,
      fadeInBeats: 0,
      fadeOutBeats: 0,
      notes: track.notes.map((n) => ({
        ...n,
        startBeat: Math.max(0, n.startBeat - startBeat),
      })),
    },
  ];
}

/**
 * Flattens all `MidiClip`s on a track into concrete timeline-global `TrackNote[]`,
 * expanding looped iterations, respecting `offsetBeats`, and trimming notes cleanly at clip ends.
 */
export function flattenMidiClipsToNotes(clips: MidiClip[]): TrackNote[] {
  const out: TrackNote[] = [];
  for (const raw of clips) {
    const clip = normalizeMidiClip(raw);
    const loopLen = Math.max(MIN_CLIP_BEATS, clip.loopLengthBeats);
    const offset = clip.offsetBeats ?? 0;
    const totalLen = clip.lengthBeats;
    const windowStart = offset;
    const windowEnd = offset + totalLen;

    const firstIter = Math.floor(windowStart / loopLen);
    const lastIter = Math.floor((windowEnd - 1e-9) / loopLen);

    for (let iter = firstIter; iter <= lastIter; iter++) {
      const iterOffset = iter * loopLen;
      for (const n of clip.notes) {
        const origDur =
          Number.isFinite(n.durationBeats) && n.durationBeats > 0
            ? n.durationBeats
            : 0.25;
        const srcStart = iterOffset + n.startBeat;
        const srcEnd = srcStart + origDur;
        const visStart = Math.max(srcStart, windowStart);
        const visEnd = Math.min(srcEnd, windowEnd);
        const visDur = visEnd - visStart;
        if (visDur <= 1e-6) continue;
        const wasClipped = visDur < origDur - 1e-6;
        if (wasClipped && visDur < MIN_NOTE_FRAGMENT_BEATS) continue;

        const globalStart = clip.startBeat + (visStart - windowStart);
        const id =
          iter === 0 && offset === 0 && Math.abs(visStart - srcStart) < 1e-6
            ? n.id
            : `${clip.id}::i${iter}::${n.id}`;

        out.push({
          ...n,
          id,
          startBeat: globalStart,
          durationBeats: wasClipped ? visDur : origDur,
        });
      }
    }
  }

  out.sort((a, b) => a.startBeat - b.startBeat || a.pitch - b.pitch);
  return out;
}

/**
 * Projects each `MidiClip`'s editable source notes into global timeline beats for Piano Roll & Step Sequencer.
 * Keeps original note IDs so edits map cleanly back to the owning clip and propagate across loops.
 */
export function projectClipsToEditableNotes(clips: MidiClip[]): TrackNote[] {
  const out: TrackNote[] = [];
  for (const raw of clips) {
    const clip = normalizeMidiClip(raw);
    const offset = clip.offsetBeats ?? 0;
    const editableSpan = Math.min(clip.lengthBeats, clip.loopLengthBeats);
    const winEnd = offset + editableSpan;

    for (const n of clip.notes) {
      const origDur =
        Number.isFinite(n.durationBeats) && n.durationBeats > 0
          ? n.durationBeats
          : 0.25;
      const nEnd = n.startBeat + origDur;
      if (nEnd <= offset + 1e-6 || n.startBeat >= winEnd - 1e-6) continue;
      const visStart = Math.max(n.startBeat, offset);
      const visEnd = Math.min(nEnd, winEnd);
      const visDur = visEnd - visStart;
      if (visDur <= 1e-6) continue;
      const wasClipped = visDur < origDur - 1e-6;
      if (wasClipped && visDur < MIN_NOTE_FRAGMENT_BEATS) continue;
      out.push({
        ...n,
        startBeat: clip.startBeat + (visStart - offset),
        durationBeats: wasClipped ? visDur : origDur,
      });
    }
  }
  out.sort((a, b) => a.startBeat - b.startBeat || a.pitch - b.pitch);
  return out;
}

/**
 * Reconciles edits from Piano Roll / Step Sequencer / Chord Palette (`nextGlobalNotes`)
 * back into `MidiClip[]`, preserving hidden pre-`offsetBeats` notes, propagating edits across loops,
 * and creating new bar-aligned clips for notes drawn in empty timeline space.
 */
export function reconcileGlobalNotesIntoClips(
  clips: MidiClip[],
  nextGlobalNotes: TrackNote[],
  trackName: string,
  makeClipId: () => string
): MidiClip[] {
  const normalized = clips.map(normalizeMidiClip);
  const idToClipIdx = new Map<string, number>();
  normalized.forEach((c, idx) => {
    for (const n of c.notes) {
      idToClipIdx.set(n.id, idx);
    }
  });

  const assigned: TrackNote[][] = normalized.map(() => []);
  const orphans: TrackNote[] = [];

  for (const note of nextGlobalNotes) {
    const safeStart = Number.isFinite(note.startBeat) ? Math.max(0, note.startBeat) : 0;
    const safeDur = Number.isFinite(note.durationBeats)
      ? Math.max(0.0625, note.durationBeats)
      : 0.25;
    const cleanNote: TrackNote = { ...note, startBeat: safeStart, durationBeats: safeDur };

    let targetIdx = -1;
    const prevIdx = idToClipIdx.get(note.id);
    if (prevIdx !== undefined) {
      const prevClip = normalized[prevIdx];
      if (
        safeStart >= prevClip.startBeat - 1e-4 &&
        safeStart < prevClip.startBeat + prevClip.lengthBeats + 1e-4
      ) {
        targetIdx = prevIdx;
      }
    }

    if (targetIdx === -1) {
      for (let i = 0; i < normalized.length; i++) {
        const c = normalized[i];
        if (safeStart >= c.startBeat - 1e-4 && safeStart < c.startBeat + c.lengthBeats - 1e-4) {
          targetIdx = i;
          break;
        }
      }
    }

    if (targetIdx !== -1) {
      assigned[targetIdx].push(cleanNote);
    } else {
      orphans.push(cleanNote);
    }
  }

  const nextClips: MidiClip[] = [];

  for (let i = 0; i < normalized.length; i++) {
    const clip = normalized[i];
    const offset = clip.offsetBeats ?? 0;
    const editableSpan = Math.min(clip.lengthBeats, clip.loopLengthBeats);
    const winEnd = offset + editableSpan;

    // Preserve notes hidden outside the editable window (e.g. trimmed via left edge).
    const preservedHidden = clip.notes.filter((n) => {
      const nEnd = n.startBeat + Math.max(0.0625, n.durationBeats);
      return nEnd <= offset + 1e-6 || n.startBeat >= winEnd - 1e-6;
    });

    const localEdited: TrackNote[] = assigned[i].map((g) => {
      let localStart = g.startBeat - clip.startBeat + offset;
      if (clip.lengthBeats > clip.loopLengthBeats + 1e-4 && localStart >= offset + clip.loopLengthBeats) {
        localStart =
          offset +
          (((localStart - offset) % clip.loopLengthBeats) + clip.loopLengthBeats) %
            clip.loopLengthBeats;
      }
      return {
        ...g,
        startBeat: Math.max(0, localStart),
      };
    });

    const combined = [...preservedHidden, ...localEdited].sort(
      (a, b) => a.startBeat - b.startBeat || a.pitch - b.pitch
    );

    if (combined.length > 0) {
      nextClips.push({
        ...clip,
        notes: combined,
      });
    }
  }

  // Group orphan notes (drawn in empty timeline regions) into contiguous bar-aligned clips.
  if (orphans.length > 0) {
    const sortedOrphans = [...orphans].sort((a, b) => a.startBeat - b.startBeat);
    let groupStartBar = Math.floor(sortedOrphans[0].startBeat / 4) * 4;
    let groupEndBar = Math.max(
      groupStartBar + 4,
      Math.ceil((sortedOrphans[0].startBeat + sortedOrphans[0].durationBeats) / 4) * 4
    );
    let groupNotes: TrackNote[] = [sortedOrphans[0]];

    const flushGroup = () => {
      const lengthBeats = Math.max(4, groupEndBar - groupStartBar);
      nextClips.push({
        id: makeClipId(),
        name: trackName || "MIDI Clip",
        startBeat: groupStartBar,
        lengthBeats,
        loopLengthBeats: lengthBeats,
        offsetBeats: 0,
        fadeInBeats: 0,
        fadeOutBeats: 0,
        notes: groupNotes.map((n) => ({
          ...n,
          startBeat: Math.max(0, n.startBeat - groupStartBar),
        })),
      });
    };

    for (let i = 1; i < sortedOrphans.length; i++) {
      const n = sortedOrphans[i];
      const nStartBar = Math.floor(n.startBeat / 4) * 4;
      const nEndBar = Math.max(
        nStartBar + 4,
        Math.ceil((n.startBeat + n.durationBeats) / 4) * 4
      );
      if (nStartBar <= groupEndBar) {
        groupEndBar = Math.max(groupEndBar, nEndBar);
        groupNotes.push(n);
      } else {
        flushGroup();
        groupStartBar = nStartBar;
        groupEndBar = nEndBar;
        groupNotes = [n];
      }
    }
    flushGroup();
  }

  nextClips.sort((a, b) => a.startBeat - b.startBeat);
  return nextClips;
}

/**
 * Builds Rust `ScheduledMidiFadeRegion[]` for a MIDI-active track when any clip has a fade.
 * Emits all clips on that track so post-clip gap behavior stays exact.
 */
export function buildTrackMidiFadeRegions(track: Track): ScheduledMidiFadeRegion[] {
  if (!isTrackMidiActive(track)) return [];
  const clips = track.midiClips ?? [];
  if (clips.length === 0) return [];
  const hasAnyFade = clips.some(
    (c) => (c.fadeInBeats ?? 0) > 1e-4 || (c.fadeOutBeats ?? 0) > 1e-4
  );
  if (!hasAnyFade) return [];

  const bus = track.midiChannel % 16;
  return clips.map((raw) => {
    const c = normalizeMidiClip(raw);
    return {
      bus,
      startBeat: c.startBeat,
      endBeat: c.startBeat + c.lengthBeats,
      fadeInBeats: c.fadeInBeats ?? 0,
      fadeOutBeats: c.fadeOutBeats ?? 0,
    };
  });
}

/**
 * Builds Rust `ScheduledMidiFadeRegion[]` across all tracks. Whenever ANY MIDI-active track on a
 * given bus has a fade, emits regions for ALL MIDI-active tracks sharing that bus so an unfaded
 * sibling track is never silenced by another track's fade-out gap.
 */
export function buildScheduledMidiFadeRegionsForTracks(
  tracks: Track[]
): ScheduledMidiFadeRegion[] {
  const fadedBuses = new Set<number>();
  for (const track of tracks) {
    if (!isTrackMidiActive(track)) continue;
    const clips = track.midiClips ?? [];
    if (
      clips.some(
        (c) => (c.fadeInBeats ?? 0) > 1e-4 || (c.fadeOutBeats ?? 0) > 1e-4
      )
    ) {
      fadedBuses.add(track.midiChannel % 16);
    }
  }
  if (fadedBuses.size === 0) return [];

  const regions: ScheduledMidiFadeRegion[] = [];
  for (const track of tracks) {
    if (!isTrackMidiActive(track)) continue;
    const bus = track.midiChannel % 16;
    if (!fadedBuses.has(bus)) continue;
    for (const raw of track.midiClips ?? []) {
      const c = normalizeMidiClip(raw);
      regions.push({
        bus,
        startBeat: c.startBeat,
        endBeat: c.startBeat + c.lengthBeats,
        fadeInBeats: c.fadeInBeats ?? 0,
        fadeOutBeats: c.fadeOutBeats ?? 0,
      });
    }
  }
  return regions;
}

/** Splits a `MidiClip` cleanly at `cutBeat`, trimming crossing notes and clamping fades. */
export function splitMidiClipAtBeat(
  rawClip: MidiClip,
  cutBeat: number,
  makeId: (prefix: string) => string
): [MidiClip, MidiClip] | null {
  const clip = normalizeMidiClip(rawClip);
  const clipEnd = clip.startBeat + clip.lengthBeats;
  if (
    !Number.isFinite(cutBeat) ||
    cutBeat <= clip.startBeat + MIN_NOTE_FRAGMENT_BEATS ||
    cutBeat >= clipEnd - MIN_NOTE_FRAGMENT_BEATS
  ) {
    return null;
  }

  const leftLen = cutBeat - clip.startBeat;
  const rightLen = clipEnd - cutBeat;
  const flatNotes = flattenMidiClipsToNotes([clip]);

  const leftNotes: TrackNote[] = [];
  const rightNotes: TrackNote[] = [];

  for (const n of flatNotes) {
    const nEnd = n.startBeat + n.durationBeats;
    if (n.startBeat < cutBeat - 1e-6) {
      const clippedEnd = Math.min(nEnd, cutBeat);
      const dur = clippedEnd - n.startBeat;
      if (dur >= MIN_NOTE_FRAGMENT_BEATS) {
        leftNotes.push({
          ...n,
          id: makeId("note"),
          startBeat: Math.max(0, n.startBeat - clip.startBeat),
          durationBeats: dur,
        });
      }
    }
    if (nEnd > cutBeat + 1e-6) {
      const clippedStart = Math.max(n.startBeat, cutBeat);
      const dur = nEnd - clippedStart;
      if (dur >= MIN_NOTE_FRAGMENT_BEATS) {
        rightNotes.push({
          ...n,
          id: makeId("note"),
          startBeat: Math.max(0, clippedStart - cutBeat),
          durationBeats: dur,
        });
      }
    }
  }

  const leftClip: MidiClip = {
    ...clip,
    lengthBeats: leftLen,
    loopLengthBeats: leftLen,
    offsetBeats: 0,
    fadeInBeats: Math.min(clip.fadeInBeats ?? 0, leftLen),
    fadeOutBeats: 0,
    notes: leftNotes,
  };

  const rightClip: MidiClip = {
    ...clip,
    id: makeId("mclip"),
    startBeat: cutBeat,
    lengthBeats: rightLen,
    loopLengthBeats: rightLen,
    offsetBeats: 0,
    fadeInBeats: 0,
    fadeOutBeats: Math.min(clip.fadeOutBeats ?? 0, rightLen),
    notes: rightNotes,
  };

  return [leftClip, rightClip];
}

/** Splits an `AudioClip` non-destructively at `cutBeat` (zero files copied on disk). */
export function splitAudioClipAtBeat(
  clip: AudioClip,
  cutBeat: number,
  projectBpm: number,
  makeClipId: () => string
): [AudioClip, AudioClip] | null {
  const effectiveBeats = getAudioClipEffectiveDurationBeats(clip, projectBpm);
  const clipEnd = clip.startBeat + effectiveBeats;
  if (
    !Number.isFinite(cutBeat) ||
    cutBeat <= clip.startBeat + MIN_NOTE_FRAGMENT_BEATS ||
    cutBeat >= clipEnd - MIN_NOTE_FRAGMENT_BEATS
  ) {
    return null;
  }

  const refBpm = getAudioClipRefBpm(clip, projectBpm);
  const secsPerBeat = 60 / refBpm;
  const cutRelSecs = (cutBeat - clip.startBeat) * secsPerBeat;
  const effectiveTotalSecs = getAudioClipEffectiveDurationSecs(clip);
  const rightTotalSecs = effectiveTotalSecs - cutRelSecs;

  if (cutRelSecs < MIN_AUDIO_SECS || rightTotalSecs < MIN_AUDIO_SECS) {
    return null;
  }

  const unitSecs = Math.max(MIN_AUDIO_SECS, clip.durationSecs);
  const prevPhase = Number.isFinite(clip.loopPhaseOffsetSecs ?? 0)
    ? (clip.loopPhaseOffsetSecs ?? 0)
    : 0;
  const isLooped =
    (typeof clip.loopTotalSecs === "number" &&
      Number.isFinite(clip.loopTotalSecs) &&
      clip.loopTotalSecs > unitSecs + 1e-5) ||
    Math.abs(prevPhase) > 1e-5;

  if (!isLooped) {
    const leftClip: AudioClip = {
      ...clip,
      durationSecs: cutRelSecs,
      loopTotalSecs: null,
      loopPhaseOffsetSecs: 0,
      fadeInSecs: Math.min(clip.fadeInSecs ?? 0, cutRelSecs),
      fadeOutSecs: 0,
    };
    const rightClip: AudioClip = {
      ...clip,
      id: makeClipId(),
      startBeat: cutBeat,
      trimStartSecs: clip.trimStartSecs + cutRelSecs,
      durationSecs: rightTotalSecs,
      loopTotalSecs: null,
      loopPhaseOffsetSecs: 0,
      fadeInSecs: 0,
      fadeOutSecs: Math.min(clip.fadeOutSecs ?? 0, rightTotalSecs),
    };
    return [leftClip, rightClip];
  }

  const nextPhase = (((prevPhase + cutRelSecs) % unitSecs) + unitSecs) % unitSecs;
  const leftClip: AudioClip = {
    ...clip,
    loopTotalSecs: cutRelSecs,
    loopPhaseOffsetSecs: prevPhase,
    fadeInSecs: Math.min(clip.fadeInSecs ?? 0, cutRelSecs),
    fadeOutSecs: 0,
  };
  const rightClip: AudioClip = {
    ...clip,
    id: makeClipId(),
    startBeat: cutBeat,
    durationSecs: unitSecs,
    loopTotalSecs: rightTotalSecs,
    loopPhaseOffsetSecs: nextPhase,
    fadeInSecs: 0,
    fadeOutSecs: Math.min(clip.fadeOutSecs ?? 0, rightTotalSecs),
  };
  return [leftClip, rightClip];
}

/** Clones a `MidiClip` at a new startBeat with fresh clip & note IDs. */
export function cloneMidiClipAt(
  clip: MidiClip,
  nextStartBeat: number,
  makeId: (prefix: string) => string
): MidiClip {
  const norm = normalizeMidiClip(clip);
  return {
    ...norm,
    id: makeId("mclip"),
    startBeat: Math.max(0, nextStartBeat),
    notes: norm.notes.map((n) => ({ ...n, id: makeId("note") })),
  };
}

/** Clones an `AudioClip` at a new startBeat & targetTrackId with a fresh clip ID (same source filePath). */
export function cloneAudioClipAt(
  clip: AudioClip,
  nextStartBeat: number,
  targetTrackId: string,
  makeClipId: () => string
): AudioClip {
  return {
    ...clip,
    id: makeClipId(),
    trackId: targetTrackId,
    startBeat: Math.max(0, nextStartBeat),
    peaks: [...clip.peaks],
  };
}

/** Duplicates selected MIDI clips immediately after the selection's rightmost end beat. */
export function duplicateMidiClips(
  clips: MidiClip[],
  selectedIds: Set<string>,
  makeId: (prefix: string) => string
): { nextClips: MidiClip[]; duplicatedIds: string[] } {
  const selected = clips.filter((c) => selectedIds.has(c.id));
  if (selected.length === 0) {
    return { nextClips: clips, duplicatedIds: [] };
  }
  const minStart = Math.min(...selected.map((c) => c.startBeat));
  const maxEnd = Math.max(...selected.map((c) => c.startBeat + c.lengthBeats));
  const span = Math.max(MIN_CLIP_BEATS, maxEnd - minStart);

  const duplicated = selected.map((c) =>
    cloneMidiClipAt(c, c.startBeat + span, makeId)
  );
  return {
    nextClips: [...clips, ...duplicated],
    duplicatedIds: duplicated.map((c) => c.id),
  };
}

/** Duplicates selected Audio clips immediately after the selection's rightmost end beat. */
export function duplicateAudioClips(
  clips: AudioClip[],
  selectedIds: Set<string>,
  projectBpm: number,
  makeClipId: () => string
): { nextClips: AudioClip[]; duplicatedIds: string[] } {
  const selected = clips.filter((c) => selectedIds.has(c.id));
  if (selected.length === 0) {
    return { nextClips: clips, duplicatedIds: [] };
  }
  const minStart = Math.min(...selected.map((c) => c.startBeat));
  const maxEnd = Math.max(
    ...selected.map(
      (c) => c.startBeat + getAudioClipEffectiveDurationBeats(c, projectBpm)
    )
  );
  const span = Math.max(MIN_CLIP_BEATS, maxEnd - minStart);

  const duplicated = selected.map((c) =>
    cloneAudioClipAt(c, c.startBeat + span, c.trackId ?? "", makeClipId)
  );
  return {
    nextClips: [...clips, ...duplicated],
    duplicatedIds: duplicated.map((c) => c.id),
  };
}

/** Checks whether a clip of `kind` from `source` track can be Alt+Drag cloned onto `target` track. */
export function areTracksCompatibleForClip(
  source: Track,
  target: Track,
  kind: "audio" | "midi",
  isDrumFn: (t: Track) => boolean
): boolean {
  if (kind === "audio") {
    return (
      target.hybridSourceMode === "audio" ||
      target.preset === "mic" ||
      target.preset === "fx"
    );
  }
  if (!isTrackMidiActive(target)) return false;
  return isDrumFn(source) === isDrumFn(target);
}

/** Non-destructively trims the left edge of a `MidiClip` (shifting `startBeat` and `offsetBeats`). */
export function trimMidiClipLeft(
  rawClip: MidiClip,
  nextStartBeat: number,
  minLengthBeats = MIN_CLIP_BEATS
): MidiClip {
  const clip = normalizeMidiClip(rawClip);
  const rightEdge = clip.startBeat + clip.lengthBeats;
  const currentOffset = clip.offsetBeats ?? 0;
  const earliestStart = Math.max(0, clip.startBeat - currentOffset);
  const latestStart = rightEdge - minLengthBeats;
  const clampedStart = Math.max(earliestStart, Math.min(latestStart, nextStartBeat));
  const delta = clampedStart - clip.startBeat;
  const nextLen = Math.max(minLengthBeats, rightEdge - clampedStart);
  const nextOffset = Math.max(0, currentOffset + delta);
  const fades = clampFadePair(
    clip.fadeInBeats ?? 0,
    clip.fadeOutBeats ?? 0,
    nextLen,
    "in"
  );
  return {
    ...clip,
    startBeat: clampedStart,
    lengthBeats: nextLen,
    offsetBeats: nextOffset,
    fadeInBeats: fades.fadeIn,
    fadeOutBeats: fades.fadeOut,
  };
}

/** Non-destructively trims/extends the right edge of a `MidiClip`. */
export function trimMidiClipRight(
  rawClip: MidiClip,
  nextLengthBeats: number,
  minLengthBeats = MIN_CLIP_BEATS
): MidiClip {
  const clip = normalizeMidiClip(rawClip);
  const clampedLen = Math.max(minLengthBeats, nextLengthBeats);
  const wasUnlooped = Math.abs(clip.lengthBeats - clip.loopLengthBeats) < 1e-4;
  const nextLoopLen = wasUnlooped ? clampedLen : clip.loopLengthBeats;
  const fades = clampFadePair(
    clip.fadeInBeats ?? 0,
    clip.fadeOutBeats ?? 0,
    clampedLen,
    "out"
  );
  return {
    ...clip,
    lengthBeats: clampedLen,
    loopLengthBeats: Math.max(MIN_CLIP_BEATS, nextLoopLen),
    fadeInBeats: fades.fadeIn,
    fadeOutBeats: fades.fadeOut,
  };
}

/** Loop-drags a `MidiClip`'s visible `lengthBeats` while keeping `loopLengthBeats` fixed. */
export function loopDragMidiClip(
  rawClip: MidiClip,
  nextLengthBeats: number
): MidiClip {
  const clip = normalizeMidiClip(rawClip);
  const clampedLen = Math.max(MIN_CLIP_BEATS, nextLengthBeats);
  const fades = clampFadePair(
    clip.fadeInBeats ?? 0,
    clip.fadeOutBeats ?? 0,
    clampedLen,
    "out"
  );
  return {
    ...clip,
    lengthBeats: clampedLen,
    fadeInBeats: fades.fadeIn,
    fadeOutBeats: fades.fadeOut,
  };
}

/** Loop-drags an `AudioClip`'s total played duration (`loopTotalSecs`) while preserving its source `durationSecs`. */
export function loopDragAudioClip(
  clip: AudioClip,
  nextTotalSecs: number
): AudioClip {
  const unit = Math.max(MIN_AUDIO_SECS, clip.durationSecs);
  const safeTotal = Math.max(MIN_AUDIO_SECS, nextTotalSecs);
  const isBackToBase =
    Math.abs(safeTotal - unit) < 1e-4 &&
    Math.abs(clip.loopPhaseOffsetSecs ?? 0) < 1e-5;
  const fades = clampFadePair(
    clip.fadeInSecs ?? 0,
    clip.fadeOutSecs ?? 0,
    safeTotal,
    "out"
  );
  return {
    ...clip,
    loopTotalSecs: isBackToBase ? null : safeTotal,
    fadeInSecs: fades.fadeIn,
    fadeOutSecs: fades.fadeOut,
  };
}

/** Ensures markers stay sorted ascending by beat. */
export function sortSectionMarkers(markers: SectionMarker[]): SectionMarker[] {
  return [...markers].sort((a, b) => a.beat - b.beat);
}
