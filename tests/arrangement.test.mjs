import test from "node:test";
import assert from "node:assert/strict";
import path from "node:path";
import os from "node:os";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const outDir = path.join(os.tmpdir(), "harp-arrangement-tests");
const arr = require(path.join(outDir, "lib", "arrangement.js"));

let idCounter = 0;
const makeId = (prefix = "id") => `${prefix}-${++idCounter}`;

function makeTrack(overrides = {}) {
  return {
    id: "t-1",
    name: "Piano",
    preset: "piano",
    instrumentId: "gm-piano-grand",
    midiChannel: 0,
    color: "#38BDF8",
    muted: false,
    solo: false,
    volume: 85,
    pan: 0,
    octave: 4,
    strumEnabled: false,
    oneKeyChords: false,
    chordMode: "auto",
    notes: [],
    midiClips: [],
    audioClips: [],
    fx: { bypassed: false },
    mic: { armed: false, monitor: false, countIn: true, gain: 100, inputDevice: null, latencyOffsetMs: 0 },
    ...overrides,
  };
}

test("SECTION_MARKER_PRESETS lists all 6 standard song sections and snapMarkerBeat snaps to bars", () => {
  assert.deepEqual(
    arr.SECTION_MARKER_PRESETS.map((p) => p.name),
    ["Intro", "Verse", "Pre-Chorus", "Chorus", "Bridge", "Outro"]
  );
  assert.equal(arr.snapMarkerBeat(-3), 0);
  assert.equal(arr.snapMarkerBeat(1.9), 0);
  assert.equal(arr.snapMarkerBeat(2.1), 4);
  assert.equal(arr.snapMarkerBeat(15.2), 16);
  assert.equal(arr.snapMarkerBeat(Number.NaN), 0);
});

test("hydrateTrackMidiClips wraps legacy note-only tracks into bar-aligned clips and preserves note IDs", () => {
  const empty = makeTrack({ notes: [] });
  assert.deepEqual(arr.hydrateTrackMidiClips(empty, () => makeId("mc")), []);

  const legacy = makeTrack({
    notes: [
      { id: "n1", pitch: 60, startBeat: 1.5, durationBeats: 1.0, velocity: 100, label: "C4" },
      { id: "n2", pitch: 64, startBeat: 4.0, durationBeats: 2.0, velocity: 96, label: "E4" },
    ],
  });
  const clips = arr.hydrateTrackMidiClips(legacy, () => makeId("mc"));
  assert.equal(clips.length, 1);
  assert.equal(clips[0].startBeat, 0);
  assert.equal(clips[0].lengthBeats, 8);
  assert.equal(clips[0].loopLengthBeats, 8);
  assert.deepEqual(
    clips[0].notes.map((n) => ({ id: n.id, startBeat: n.startBeat })),
    [
      { id: "n1", startBeat: 1.5 },
      { id: "n2", startBeat: 4.0 },
    ]
  );

  // Offset legacy track starting in bar 3 (beat 8.5) snaps clip startBeat to beat 8
  const offsetTrack = makeTrack({
    notes: [{ id: "n3", pitch: 67, startBeat: 9.0, durationBeats: 2.0, velocity: 100, label: "G4" }],
  });
  const offsetClips = arr.hydrateTrackMidiClips(offsetTrack, () => makeId("mc"));
  assert.equal(offsetClips[0].startBeat, 8);
  assert.equal(offsetClips[0].lengthBeats, 4);
  assert.equal(offsetClips[0].notes[0].startBeat, 1.0);
});

test("flattenMidiClipsToNotes expands looped clips accurately and respects offsetBeats and clip end", () => {
  const clip = {
    id: "mc-1",
    name: "Hook",
    startBeat: 4,
    lengthBeats: 16,
    loopLengthBeats: 4,
    offsetBeats: 0,
    fadeInBeats: 0,
    fadeOutBeats: 0,
    notes: [
      { id: "n1", pitch: 60, startBeat: 0, durationBeats: 1, velocity: 100, label: "C4" },
      { id: "n2", pitch: 64, startBeat: 2, durationBeats: 2.5, velocity: 90, label: "E4" },
    ],
  };

  const flat = arr.flattenMidiClipsToNotes([clip]);
  // 4 iterations x 2 notes = 8 notes
  assert.equal(flat.length, 8);
  const c4Starts = flat.filter((n) => n.pitch === 60).map((n) => n.startBeat);
  assert.deepEqual(c4Starts, [4, 8, 12, 16]);
  // Last E4 starts at beat 18 and clip ends at 20 -> trimmed to 2.0 beats (not 2.5)
  const lastE4 = flat.filter((n) => n.pitch === 64).at(-1);
  assert.equal(lastE4.startBeat, 18);
  assert.equal(lastE4.durationBeats, 2);

  // With offsetBeats = 1 on a 4-beat clip (trimmed left by 1 beat), beat 0 note is hidden
  const trimmedClip = {
    id: "mc-2",
    name: "Trimmed",
    startBeat: 1,
    lengthBeats: 3,
    loopLengthBeats: 4,
    offsetBeats: 1,
    notes: [
      { id: "a", pitch: 60, startBeat: 0, durationBeats: 0.5, velocity: 100, label: "C4" },
      { id: "b", pitch: 62, startBeat: 0.5, durationBeats: 1.5, velocity: 100, label: "D4" },
      { id: "c", pitch: 64, startBeat: 2.0, durationBeats: 1.0, velocity: 100, label: "E4" },
    ],
  };
  const flatTrim = arr.flattenMidiClipsToNotes([trimmedClip]);
  assert.equal(flatTrim.length, 2);
  // Note D4 spanned [0.5, 2.0] in source -> clipped at offset 1.0 -> starts at clip startBeat 1.0, dur 1.0
  assert.equal(flatTrim[0].pitch, 62);
  assert.equal(flatTrim[0].startBeat, 1.0);
  assert.equal(flatTrim[0].durationBeats, 1.0);
  assert.equal(flatTrim[1].pitch, 64);
  assert.equal(flatTrim[1].startBeat, 2.0);
});

test("reconcileGlobalNotesIntoClips propagates edits to loops, preserves hidden pre-offset notes, and creates new bar clips", () => {
  const clip = {
    id: "mc-1",
    name: "Piano",
    startBeat: 0,
    lengthBeats: 8, // 2 loops of 4 beats
    loopLengthBeats: 4,
    offsetBeats: 1,
    notes: [
      { id: "hidden", pitch: 55, startBeat: 0, durationBeats: 0.5, velocity: 80, label: "G3" },
      { id: "n1", pitch: 60, startBeat: 1, durationBeats: 1, velocity: 100, label: "C4" },
    ],
  };

  // Editable notes show n1 at beat 0 (because startBeat=0, offsetBeats=1 -> 1-1=0)
  const editable = arr.projectClipsToEditableNotes([clip]);
  assert.equal(editable.length, 1);
  assert.equal(editable[0].id, "n1");
  assert.equal(editable[0].startBeat, 0);

  // User edits n1 pitch to 62 and adds a new note in empty Bar 5 (beat 16)
  const editedGlobal = [
    { ...editable[0], pitch: 62, label: "D4" },
    { id: "new-bar5", pitch: 67, startBeat: 16, durationBeats: 2, velocity: 105, label: "G4" },
  ];

  const reconciled = arr.reconcileGlobalNotesIntoClips(
    [clip],
    editedGlobal,
    "Piano",
    () => makeId("mc")
  );
  assert.equal(reconciled.length, 2);
  // Original clip kept hidden pre-offset note + updated n1 pitch
  const firstClip = reconciled[0];
  assert.ok(firstClip.notes.some((n) => n.id === "hidden" && n.pitch === 55));
  assert.ok(firstClip.notes.some((n) => n.id === "n1" && n.pitch === 62));
  // Flattening propagates the D4 edit to both loop iterations!
  const flatFirst = arr.flattenMidiClipsToNotes([firstClip]);
  assert.equal(flatFirst.filter((n) => n.pitch === 62).length, 2);
  // New note in empty Bar 5 created a bar-aligned clip at beat 16
  assert.equal(reconciled[1].startBeat, 16);
  assert.equal(reconciled[1].lengthBeats, 4);
  assert.equal(reconciled[1].notes[0].startBeat, 0);
});

test("splitMidiClipAtBeat trims crossing notes cleanly, handles looped clips, and clamps fades", () => {
  const clip = {
    id: "mc-split",
    name: "Lead",
    startBeat: 0,
    lengthBeats: 8,
    loopLengthBeats: 4,
    offsetBeats: 0,
    fadeInBeats: 2,
    fadeOutBeats: 2,
    notes: [
      { id: "n1", pitch: 60, startBeat: 0, durationBeats: 3, velocity: 100, label: "C4" }, // crosses cut at beat 2
      { id: "n2", pitch: 64, startBeat: 2.5, durationBeats: 1, velocity: 90, label: "E4" },
    ],
  };

  // Out of bounds returns null
  assert.equal(arr.splitMidiClipAtBeat(clip, 0, makeId), null);
  assert.equal(arr.splitMidiClipAtBeat(clip, 8, makeId), null);

  // Split at beat 5 (inside loop iteration 2)
  const res = arr.splitMidiClipAtBeat(clip, 5, makeId);
  assert.ok(res);
  const [left, right] = res;
  assert.equal(left.startBeat, 0);
  assert.equal(left.lengthBeats, 5);
  assert.equal(left.fadeInBeats, 2);
  assert.equal(left.fadeOutBeats, 0);

  assert.equal(right.startBeat, 5);
  assert.equal(right.lengthBeats, 3);
  assert.equal(right.fadeInBeats, 0);
  assert.equal(right.fadeOutBeats, 2);

  // Note at iter2 beat 4..7 crossed beat 5 -> left has [4, 5], right has [5, 7]
  const leftNotes = arr.flattenMidiClipsToNotes([left]);
  const rightNotes = arr.flattenMidiClipsToNotes([right]);
  const leftCrossing = leftNotes.find((n) => n.startBeat === 4);
  assert.ok(leftCrossing);
  assert.equal(leftCrossing.durationBeats, 1);
  const rightCrossing = rightNotes.find((n) => n.startBeat === 5);
  assert.ok(rightCrossing);
  assert.equal(rightCrossing.durationBeats, 2);
});

test("splitAudioClipAtBeat adjusts trimStartSecs for unlooped and loopPhaseOffsetSecs for looped BPM-synced clips", () => {
  // Unlooped 4s clip at 120 BPM (8 beats), split at beat 2 (1.0s into clip)
  const unlooped = {
    id: "ac-1",
    trackId: "t-1",
    name: "Vocal",
    filePath: "audio/vocal.flac",
    sampleRate: 48000,
    totalDurationSecs: 4.0,
    startBeat: 0,
    trimStartSecs: 0.5,
    durationSecs: 4.0,
    fadeInSecs: 0.4,
    fadeOutSecs: 0.6,
    peaks: [0.5, 0.5],
    syncToBpm: false,
  };
  const split1 = arr.splitAudioClipAtBeat(unlooped, 2, 120, () => makeId("ac"));
  assert.ok(split1);
  const [l1, r1] = split1;
  assert.equal(l1.filePath, unlooped.filePath);
  assert.equal(r1.filePath, unlooped.filePath);
  assert.ok(Math.abs(l1.durationSecs - 1.0) < 1e-6);
  assert.ok(Math.abs(l1.trimStartSecs - 0.5) < 1e-6);
  assert.ok(Math.abs(l1.fadeInSecs - 0.4) < 1e-6);
  assert.equal(l1.fadeOutSecs, 0);

  assert.equal(r1.startBeat, 2);
  assert.ok(Math.abs(r1.trimStartSecs - 1.5) < 1e-6);
  assert.ok(Math.abs(r1.durationSecs - 3.0) < 1e-6);
  assert.equal(r1.fadeInSecs, 0);
  assert.ok(Math.abs(r1.fadeOutSecs - 0.6) < 1e-6);

  // Looped BPM-synced clip: originalBpm=100 (2.4s = 4 beats), looped to 7.2s (12 beats)
  // Split at beat 6 (halfway through iteration 2 -> 3.6s source time -> phase offset = 1.2s)
  const looped = {
    id: "ac-2",
    trackId: "t-1",
    name: "DrumLoop",
    filePath: "audio/drums.flac",
    sampleRate: 48000,
    totalDurationSecs: 2.4,
    startBeat: 0,
    trimStartSecs: 0.0,
    durationSecs: 2.4,
    loopTotalSecs: 7.2,
    loopPhaseOffsetSecs: 0.0,
    fadeInSecs: 0.2,
    fadeOutSecs: 0.5,
    peaks: [0.5, 0.5],
    originalBpm: 100,
    syncToBpm: true,
  };
  const split2 = arr.splitAudioClipAtBeat(looped, 6, 140, () => makeId("ac"));
  assert.ok(split2);
  const [l2, r2] = split2;
  assert.ok(Math.abs(l2.loopTotalSecs - 3.6) < 1e-6);
  assert.equal(l2.loopPhaseOffsetSecs, 0);
  assert.equal(r2.startBeat, 6);
  assert.ok(Math.abs(r2.loopTotalSecs - 3.6) < 1e-6);
  assert.ok(Math.abs(r2.loopPhaseOffsetSecs - 1.2) < 1e-6);
  assert.ok(Math.abs(r2.durationSecs - 2.4) < 1e-6);
});

test("clampFadePair prevents overlap and buildTrackMidiFadeRegions gates by Smart Hybrid mode", () => {
  const clamped = arr.clampFadePair(3.5, 2.0, 4.0, "in");
  assert.equal(clamped.fadeIn, 3.5);
  assert.equal(clamped.fadeOut, 0.5);

  const clampedNaN = arr.clampFadePair(Number.NaN, -1, 4.0, "in");
  assert.deepEqual(clampedNaN, { fadeIn: 0, fadeOut: 0 });

  const fadedTrack = makeTrack({
    midiChannel: 2,
    midiClips: [
      { id: "c1", name: "A", startBeat: 0, lengthBeats: 4, loopLengthBeats: 4, fadeInBeats: 1, fadeOutBeats: 0, notes: [] },
      { id: "c2", name: "B", startBeat: 4, lengthBeats: 4, loopLengthBeats: 4, fadeInBeats: 0, fadeOutBeats: 0, notes: [] },
    ],
  });
  const regions = arr.buildTrackMidiFadeRegions(fadedTrack);
  assert.equal(regions.length, 2);
  assert.equal(regions[0].bus, 2);
  assert.equal(regions[0].fadeInBeats, 1);

  // Audio-active Smart Hybrid track emits zero MIDI fade regions
  const audioHybrid = makeTrack({
    hybridSourceMode: "audio",
    midiClips: fadedTrack.midiClips,
  });
  assert.deepEqual(arr.buildTrackMidiFadeRegions(audioHybrid), []);
});

test("duplicateMidiClips, duplicateAudioClips, and areTracksCompatibleForClip behave accurately", () => {
  const clips = [
    { id: "c1", name: "A", startBeat: 0, lengthBeats: 4, loopLengthBeats: 4, notes: [{ id: "n1", pitch: 60, startBeat: 0, durationBeats: 1, velocity: 100, label: "C4" }] },
    { id: "c2", name: "B", startBeat: 4, lengthBeats: 4, loopLengthBeats: 4, notes: [] },
  ];
  const dup = arr.duplicateMidiClips(clips, new Set(["c1", "c2"]), makeId);
  assert.equal(dup.nextClips.length, 4);
  assert.equal(dup.duplicatedIds.length, 2);
  assert.equal(dup.nextClips[2].startBeat, 8);
  assert.equal(dup.nextClips[3].startBeat, 12);
  assert.notEqual(dup.nextClips[2].notes[0].id, "n1");

  const audioClips = [
    { id: "a1", trackId: "t-1", name: "Loop", filePath: "x.flac", sampleRate: 48000, totalDurationSecs: 2, startBeat: 0, trimStartSecs: 0, durationSecs: 2, loopTotalSecs: 4, peaks: [] },
  ];
  // 4s at 120 BPM = 8 beats -> duplicate starts at beat 8
  const dupA = arr.duplicateAudioClips(audioClips, new Set(["a1"]), 120, () => makeId("a"));
  assert.equal(dupA.nextClips.length, 2);
  assert.equal(dupA.nextClips[1].startBeat, 8);

  const isDrum = (t) => t.preset === "drums";
  const piano = makeTrack({ id: "t-piano", preset: "piano" });
  const synth = makeTrack({ id: "t-synth", preset: "synth" });
  const drums = makeTrack({ id: "t-drums", preset: "drums" });
  const mic = makeTrack({ id: "t-mic", preset: "mic" });
  const hybridAudio = makeTrack({ id: "t-ha", preset: "guitar", hybridSourceMode: "audio" });
  const hybridMidi = makeTrack({ id: "t-hm", preset: "guitar", hybridSourceMode: "midi" });

  assert.equal(arr.areTracksCompatibleForClip(piano, synth, "midi", isDrum), true);
  assert.equal(arr.areTracksCompatibleForClip(piano, drums, "midi", isDrum), false);
  assert.equal(arr.areTracksCompatibleForClip(piano, mic, "midi", isDrum), false);
  assert.equal(arr.areTracksCompatibleForClip(piano, hybridAudio, "midi", isDrum), false);
  assert.equal(arr.areTracksCompatibleForClip(piano, hybridMidi, "midi", isDrum), true);
  assert.equal(arr.areTracksCompatibleForClip(mic, hybridAudio, "audio", isDrum), true);
  assert.equal(arr.areTracksCompatibleForClip(mic, hybridMidi, "audio", isDrum), false);
  // Regression (Important 1): audio clips must NOT clone onto pure MIDI instrument tracks
  assert.equal(arr.areTracksCompatibleForClip(mic, piano, "audio", isDrum), false);
  assert.equal(arr.areTracksCompatibleForClip(mic, drums, "audio", isDrum), false);
});

test("trimAudioClipLeft and trimAudioClipRight preserve loop unit, right edge, and phase offset on looped/split clips", () => {
  // 1. Left-trimming a looped clip keeps right edge anchored, keeps durationSecs (loop unit) constant, and shifts phase
  const looped = {
    id: "ac-loop",
    trackId: "t-1",
    name: "Loop",
    filePath: "audio/loop.flac",
    sampleRate: 48000,
    totalDurationSecs: 2.0,
    startBeat: 0,
    trimStartSecs: 0,
    durationSecs: 2.0, // 4 beats at 120 BPM
    loopTotalSecs: 6.0, // 12 beats total (ends at beat 12)
    loopPhaseOffsetSecs: 0,
    fadeInSecs: 0.5,
    fadeOutSecs: 0.5,
    peaks: [0.5, 0.5],
    syncToBpm: false,
  };
  const leftTrimmed = arr.trimAudioClipLeft(looped, 2, 120); // move start to beat 2 (+1.0s)
  assert.equal(leftTrimmed.startBeat, 2);
  assert.ok(Math.abs(leftTrimmed.durationSecs - 2.0) < 1e-6, "loop unit durationSecs must stay 2.0s");
  assert.ok(Math.abs(leftTrimmed.loopTotalSecs - 5.0) < 1e-6, "right edge anchored at beat 12 -> 5.0s left");
  assert.ok(Math.abs(leftTrimmed.loopPhaseOffsetSecs - 1.0) < 1e-6, "phase offset advances by 1.0s");

  // 2. Right-trimming a shortened left split half (loopTotalSecs < durationSecs) extends smoothly from loopTotalSecs
  const shortenedHalf = {
    ...looped,
    loopTotalSecs: 1.2,
    loopPhaseOffsetSecs: 0,
  };
  const rightExtended = arr.trimAudioClipRight(shortenedHalf, 1.8);
  assert.ok(Math.abs(rightExtended.loopTotalSecs - 1.8) < 1e-6);
  assert.ok(Math.abs(rightExtended.durationSecs - 2.0) < 1e-6);

  // 3. Left-trimming a phase-shifted right split half (loopTotalSecs < durationSecs, phase > 0) keeps phase coherent
  const shiftedHalf = {
    ...looped,
    startBeat: 6,
    loopTotalSecs: 1.5,
    loopPhaseOffsetSecs: 1.2,
  };
  const trimmedShifted = arr.trimAudioClipLeft(shiftedHalf, 7, 120); // +0.5s
  assert.equal(trimmedShifted.startBeat, 7);
  assert.ok(Math.abs(trimmedShifted.loopTotalSecs - 1.0) < 1e-6);
  assert.ok(Math.abs(trimmedShifted.loopPhaseOffsetSecs - 1.7) < 1e-6);
});

test("short unclipped grace/flam notes (< 0.05 beats) are preserved while clipped split slivers are still dropped", () => {
  const clip = {
    id: "mc-flam",
    name: "Drums",
    startBeat: 0,
    lengthBeats: 4,
    loopLengthBeats: 4,
    offsetBeats: 0,
    notes: [
      { id: "flam", pitch: 38, startBeat: 1.0, durationBeats: 0.03, velocity: 75, label: "Snare" },
      { id: "main", pitch: 38, startBeat: 1.04, durationBeats: 0.25, velocity: 115, label: "Snare" },
    ],
  };

  const editable = arr.projectClipsToEditableNotes([clip]);
  assert.equal(editable.length, 2, "unclipped 0.03-beat flam must stay editable");
  assert.equal(editable[0].durationBeats, 0.03, "unclipped flam duration must not be stretched");
  const flat = arr.flattenMidiClipsToNotes([clip]);
  assert.equal(flat.length, 2, "unclipped 0.03-beat flam must stay playable");
  assert.equal(flat[0].durationBeats, 0.03, "unclipped flam playable duration must be preserved");

  // Clipped sliver (< 0.05 beats created by cutting a 1.0-beat note 0.02 beats before its end) is dropped
  const longClip = {
    id: "mc-long",
    name: "Lead",
    startBeat: 0,
    lengthBeats: 4,
    loopLengthBeats: 4,
    notes: [{ id: "n1", pitch: 60, startBeat: 0, durationBeats: 1.02, velocity: 100, label: "C4" }],
  };
  const split = arr.splitMidiClipAtBeat(longClip, 1.0, makeId);
  assert.ok(split);
  assert.equal(split[1].notes.length, 0, "0.02-beat clipped right sliver should be dropped");
});

test("buildScheduledMidiFadeRegionsForTracks includes unfaded sibling tracks sharing the same midiChannel", () => {
  const fadedTrack = makeTrack({
    id: "t-a",
    midiChannel: 0,
    midiClips: [
      { id: "ca", name: "A", startBeat: 0, lengthBeats: 4, loopLengthBeats: 4, fadeInBeats: 0, fadeOutBeats: 1, notes: [] },
    ],
  });
  const siblingTrack = makeTrack({
    id: "t-b",
    midiChannel: 0,
    midiClips: [
      { id: "cb", name: "B", startBeat: 4, lengthBeats: 8, loopLengthBeats: 8, fadeInBeats: 0, fadeOutBeats: 0, notes: [] },
    ],
  });
  const regions = arr.buildScheduledMidiFadeRegionsForTracks([fadedTrack, siblingTrack]);
  assert.equal(regions.length, 2, "both tracks on bus 0 must emit regions so sibling isn't silenced after beat 4");
  assert.ok(regions.some((r) => r.startBeat === 4 && r.endBeat === 12 && r.fadeOutBeats === 0));
});

test("reconcileGlobalNotesIntoClips preserves clip metadata when moving sole note outside bounds and auto-extends overhanging notes", () => {
  // 1. Moving the sole note of an unlooped clip outside its bounds relocates the clip and preserves metadata
  const clip = {
    id: "mc-solo",
    name: "Lead Motif",
    startBeat: 0,
    lengthBeats: 4,
    loopLengthBeats: 4,
    offsetBeats: 0,
    fadeInBeats: 0.5,
    fadeOutBeats: 0.75,
    notes: [
      { id: "n-solo", pitch: 64, startBeat: 0.5, durationBeats: 1.0, velocity: 100, label: "E4" },
    ],
  };

  const relocated = arr.reconcileGlobalNotesIntoClips(
    [clip],
    [{ id: "n-solo", pitch: 64, startBeat: 9.0, durationBeats: 1.0, velocity: 100, label: "E4" }],
    "Piano",
    () => makeId("mc")
  );
  assert.equal(relocated.length, 1);
  assert.equal(relocated[0].id, "mc-solo", "clip ID should be preserved");
  assert.equal(relocated[0].name, "Lead Motif", "clip name should be preserved");
  assert.equal(relocated[0].fadeInBeats, 0.5, "fadeInBeats should be preserved");
  assert.equal(relocated[0].fadeOutBeats, 0.75, "fadeOutBeats should be preserved");
  assert.equal(relocated[0].startBeat, 8, "relocated clip should snap to bar 3 (beat 8)");
  assert.equal(relocated[0].notes[0].startBeat, 1.0);

  // 2. Drawing an overhanging note past an unlooped clip's right edge auto-extends the clip length
  const unlooped = {
    id: "mc-ext",
    name: "Chords",
    startBeat: 0,
    lengthBeats: 4,
    loopLengthBeats: 4,
    offsetBeats: 0,
    fadeInBeats: 0,
    fadeOutBeats: 0,
    notes: [
      { id: "n1", pitch: 60, startBeat: 0, durationBeats: 1, velocity: 100, label: "C4" },
    ],
  };
  const extended = arr.reconcileGlobalNotesIntoClips(
    [unlooped],
    [
      { id: "n1", pitch: 60, startBeat: 0, durationBeats: 1, velocity: 100, label: "C4" },
      { id: "n-over", pitch: 67, startBeat: 3.5, durationBeats: 2.0, velocity: 100, label: "G4" },
    ],
    "Piano",
    () => makeId("mc")
  );
  assert.equal(extended.length, 1);
  assert.ok(extended[0].lengthBeats >= 5.5, `clip should extend to cover overhanging note, got ${extended[0].lengthBeats}`);
  assert.equal(extended[0].loopLengthBeats, extended[0].lengthBeats);
  const flatExtended = arr.flattenMidiClipsToNotes(extended);
  const overNote = flatExtended.find((n) => n.id === "n-over");
  assert.ok(overNote);
  assert.equal(overNote.durationBeats, 2.0, "overhanging note must not be truncated");
});

test("reconcileGlobalNotesIntoClips expands loopLengthBeats instead of modulo-folding Bar 2 onto Bar 1", () => {
  // Looped 1-bar clip repeated across 2 bars (0..8)
  const loopedClip = {
    id: "mc-loop1",
    name: "Drums",
    startBeat: 0,
    lengthBeats: 8,
    loopLengthBeats: 4,
    offsetBeats: 0,
    fadeInBeats: 0,
    fadeOutBeats: 0,
    notes: [
      { id: "k1", pitch: 36, startBeat: 0, durationBeats: 0.25, velocity: 110, label: "Kick" },
    ],
  };

  // User inserts a Bar 2 step/chord at beat 4.5 (e.g. Step Sequencer 2-bar view or Chord Palette)
  const reconciled = arr.reconcileGlobalNotesIntoClips(
    [loopedClip],
    [
      { id: "k1", pitch: 36, startBeat: 0, durationBeats: 0.25, velocity: 110, label: "Kick" },
      { id: "s-bar2", pitch: 38, startBeat: 4.5, durationBeats: 0.25, velocity: 105, label: "Snare" },
    ],
    "Drums",
    () => makeId("mc")
  );

  assert.equal(reconciled.length, 1);
  assert.equal(reconciled[0].loopLengthBeats, 8, "loopLengthBeats should expand to 8 beats (2 bars)");
  const snare = reconciled[0].notes.find((n) => n.id === "s-bar2");
  assert.ok(snare);
  assert.equal(snare.startBeat, 4.5, "Bar 2 note must stay at beat 4.5 and NOT fold to 0.5");
});

test("buildEqualPowerFadeSvgPaths proportionally normalizes fadeInPx + fadeOutPx > widthPx", () => {
  const paths = arr.buildEqualPowerFadeSvgPaths(100, 50, 80, 120);
  assert.ok(paths.fadeInFill && paths.fadeInStroke);
  assert.ok(paths.fadeOutFill && paths.fadeOutStroke);
  // 80 / (80 + 120) * 100 = 40.0px for fade-in, 60.0px for fade-out (startX = 40.0px)
  assert.ok(paths.fadeInFill.includes("L 40.0,0"), `expected normalized fadeIn width 40.0, got ${paths.fadeInFill}`);
  assert.ok(paths.fadeOutFill.startsWith("M 40.0,0"), `expected normalized fadeOut startX 40.0, got ${paths.fadeOutFill}`);
});
