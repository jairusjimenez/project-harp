import test from "node:test";
import assert from "node:assert/strict";
import path from "node:path";
import os from "node:os";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const outDir = path.join(os.tmpdir(), "harp-pr-tests");
const pr = require(path.join(outDir, "lib", "pianoRoll.js"));
const instruments = require(path.join(outDir, "lib", "instruments.js"));

const makeNote = (id, pitch, startBeat, durationBeats = 1, velocity = 100, label = "C4") => ({
  id,
  pitch,
  startBeat,
  durationBeats,
  velocity,
  label,
});

test("snapBeatToGrid and floorBeatToGrid cover standard, triplet, off, and Alt bypass", () => {
  assert.equal(pr.snapDivisionToBeats("1/4"), 1);
  assert.equal(pr.snapDivisionToBeats("1/8"), 0.5);
  assert.equal(pr.snapDivisionToBeats("1/16"), 0.25);
  assert.equal(pr.snapDivisionToBeats("1/32"), 0.125);
  assert.ok(Math.abs(pr.snapDivisionToBeats("1/8T") - 1 / 3) < 1e-9);
  assert.ok(Math.abs(pr.snapDivisionToBeats("1/16T") - 1 / 6) < 1e-9);
  assert.equal(pr.snapDivisionToBeats("off"), null);

  assert.equal(pr.snapBeatToGrid(0.37, "1/16"), 0.25);
  assert.equal(pr.snapBeatToGrid(0.38, "1/16"), 0.5);
  assert.equal(pr.floorBeatToGrid(0.49, "1/16"), 0.25);
  assert.equal(pr.floorBeatToGrid(0.5, "1/16"), 0.5);
  assert.equal(pr.snapBeatToGrid(-0.4, "1/16"), 0);
  assert.equal(pr.snapBeatToGrid(0.37, "1/16", true), 0.37);
  assert.equal(pr.snapBeatToGrid(0.37, "off"), 0.37);

  // Triplet grid precision
  const tripletSnapped = pr.snapBeatToGrid(0.67, "1/8T");
  assert.ok(Math.abs(tripletSnapped - 2 / 3) < 1e-6);
  const tripletFloored = pr.floorBeatToGrid(0.66, "1/8T");
  assert.ok(Math.abs(tripletFloored - 1 / 3) < 1e-6);
});

test("buildPitchRows supports chromatic, scale highlight, non-destructive Fold to Scale, and drum kits", () => {
  const cMajor = instruments.parseMusicalKey("C Major");
  const chromatic = pr.buildPitchRows({
    isDrum: false,
    trackNotes: [makeNote("n1", 60, 0), makeNote("n2", 61, 1)],
    parsedKey: cMajor,
    foldToScale: false,
  });
  // Default C1 (24) to C7 (96) descending -> 73 rows
  assert.equal(chromatic.rows.length, 73);
  assert.equal(chromatic.rows[0].pitch, 96);
  assert.equal(chromatic.rows[chromatic.rows.length - 1].pitch, 24);
  assert.equal(chromatic.hiddenOutOfScaleCount, 0);

  const c4Row = chromatic.rows.find((r) => r.pitch === 60);
  const cSharp4Row = chromatic.rows.find((r) => r.pitch === 61);
  assert.equal(c4Row.isInScale, true);
  assert.equal(c4Row.isRoot, true);
  assert.equal(cSharp4Row.isInScale, false);
  assert.equal(cSharp4Row.isRoot, false);

  // Fold to Scale hides non-scale rows and reports hidden notes
  const folded = pr.buildPitchRows({
    isDrum: false,
    trackNotes: [makeNote("n1", 60, 0), makeNote("n2", 61, 1), makeNote("n3", 66, 2)],
    parsedKey: cMajor,
    foldToScale: true,
  });
  assert.ok(folded.rows.every((r) => r.isInScale));
  assert.equal(folded.rows.some((r) => r.pitch === 61), false);
  assert.equal(folded.hiddenOutOfScaleCount, 2);

  // Expands range if a note is outside 24..96
  const expanded = pr.buildPitchRows({
    isDrum: false,
    trackNotes: [makeNote("low", 18, 0), makeNote("high", 104, 1)],
    parsedKey: null,
    foldToScale: false,
  });
  assert.ok(expanded.rows[0].pitch >= 104);
  assert.ok(expanded.rows[expanded.rows.length - 1].pitch <= 18);

  // Drum rows include DRUM_PADS + extra GM percussion note present in trackNotes
  const drumRows = pr.buildPitchRows({
    isDrum: true,
    trackNotes: [makeNote("d1", 54, 0, 0.25, 100, "Tamb")],
    parsedKey: cMajor,
    foldToScale: true, // Ignored for drums
  });
  assert.equal(drumRows.hiddenOutOfScaleCount, 0);
  assert.ok(drumRows.rows.some((r) => r.pitch === 36 && r.isDrum));
  assert.ok(drumRows.rows.some((r) => r.pitch === 54 && r.label === "Tamb"));
});

test("hitTestNote distinguishes left edge, body, right edge, and clamps narrow notes", () => {
  const { rows } = pr.buildPitchRows({
    isDrum: false,
    trackNotes: [],
    parsedKey: null,
    foldToScale: false,
  });
  const c4Index = rows.findIndex((r) => r.pitch === 60);
  const notes = [makeNote("n1", 60, 2.0, 1.0), makeNote("narrow", 60, 4.0, 0.125)];
  const zoomX = 96; // 1 beat = 96px; narrow note = 12px wide

  assert.equal(pr.hitTestNote(notes, 2.02, c4Index, rows, zoomX)?.zone, "left");
  assert.equal(pr.hitTestNote(notes, 2.5, c4Index, rows, zoomX)?.zone, "body");
  assert.equal(pr.hitTestNote(notes, 2.98, c4Index, rows, zoomX)?.zone, "right");
  assert.equal(pr.hitTestNote(notes, 1.5, c4Index, rows, zoomX), null);

  // Narrow 12px note keeps a draggable body in its center
  assert.equal(pr.hitTestNote(notes, 4.0625, c4Index, rows, zoomX)?.zone, "body");
});

test("findNotesInMarquee returns ids overlapping normalized beat and row rectangle", () => {
  const { rows } = pr.buildPitchRows({
    isDrum: false,
    trackNotes: [],
    parsedKey: null,
    foldToScale: false,
  });
  const row60 = rows.findIndex((r) => r.pitch === 60);
  const row64 = rows.findIndex((r) => r.pitch === 64);
  const row67 = rows.findIndex((r) => r.pitch === 67);
  const notes = [
    makeNote("c", 60, 0.0, 1.0),
    makeNote("e", 64, 1.0, 1.0),
    makeNote("g", 67, 3.0, 1.0),
  ];

  // Reverse corner drag (beat 2.2 -> 0.5, row60 -> row64)
  const hit = pr.findNotesInMarquee(notes, 2.2, 0.5, row60, row64, rows);
  assert.deepEqual(hit.sort(), ["c", "e"]);
  assert.equal(hit.includes("g"), false);
  assert.notEqual(row67, row64);
});

test("moveSelectedNotes preserves chord geometry on boundary clamping and leaves hidden folded notes intact", () => {
  const cMajor = instruments.parseMusicalKey("C Major");
  const { rows } = pr.buildPitchRows({
    isDrum: false,
    trackNotes: [
      makeNote("c", 60, 0.5, 1.0),
      makeNote("e", 64, 1.0, 1.0),
      makeNote("hidden", 61, 0.75, 0.5),
    ],
    parsedKey: cMajor,
    foldToScale: true,
  });
  const notes = [
    makeNote("c", 60, 0.5, 1.0),
    makeNote("e", 64, 1.0, 1.0),
    makeNote("hidden", 61, 0.75, 0.5),
  ];

  // Attempt to drag chord left by -2.0 beats (past 0): group clamps to -0.5 beats so relative 0.5 beat spacing stays intact
  const movedLeft = pr.moveSelectedNotes(
    notes,
    new Set(["c", "e"]),
    -2.0,
    -1, // up 1 scale row (C4->D4, E4->F4)
    rows,
    "1/16",
    false,
    false
  );
  const cMoved = movedLeft.find((n) => n.id === "c");
  const eMoved = movedLeft.find((n) => n.id === "e");
  const hiddenAfter = movedLeft.find((n) => n.id === "hidden");

  assert.equal(cMoved.startBeat, 0);
  assert.equal(eMoved.startBeat, 0.5);
  assert.equal(cMoved.pitch, 62); // D4
  assert.equal(eMoved.pitch, 65); // F4
  // Hidden out-of-scale note stays untouched!
  assert.deepEqual(hiddenAfter, notes[2]);

  // Attempt to drag chord far above top row: group clamps uniformly so intervals never collapse
  const movedTop = pr.moveSelectedNotes(
    notes,
    new Set(["c", "e"]),
    0,
    -500,
    rows,
    "1/16",
    false,
    false
  );
  const cTop = movedTop.find((n) => n.id === "c");
  const eTop = movedTop.find((n) => n.id === "e");
  const idxC = rows.findIndex((r) => r.pitch === cTop.pitch);
  const idxE = rows.findIndex((r) => r.pitch === eTop.pitch);
  assert.equal(idxE, 0); // Topmost note hits row 0
  assert.equal(idxC - idxE, 2); // Original 2-scale-step interval preserved
});

test("resizeSelectedNotes clamps group duration and left beat 0 uniformly", () => {
  const notes = [makeNote("a", 60, 0.25, 1.0), makeNote("b", 64, 1.0, 0.5)];

  // Right edge shrink past min duration on b (0.5 -> min 0.0625 => max shrink -0.4375)
  const shrunk = pr.resizeSelectedNotes(
    notes,
    new Set(["a", "b"]),
    "right",
    -2.0,
    "off",
    true
  );
  assert.ok(shrunk.find((n) => n.id === "b").durationBeats >= pr.MIN_NOTE_DURATION_BEATS - 1e-9);
  assert.ok(Math.abs(shrunk.find((n) => n.id === "a").durationBeats - 0.5625) < 1e-6);

  // Left edge drag past beat 0 clamps uniformly to -0.25
  const leftExtended = pr.resizeSelectedNotes(
    notes,
    new Set(["a", "b"]),
    "left",
    -1.0,
    "1/16",
    false
  );
  assert.equal(leftExtended.find((n) => n.id === "a").startBeat, 0);
  assert.equal(leftExtended.find((n) => n.id === "a").durationBeats, 1.25);
  assert.equal(leftExtended.find((n) => n.id === "b").startBeat, 0.75);
  assert.equal(leftExtended.find((n) => n.id === "b").durationBeats, 0.75);
});

test("sliceNotesAtBeat splits cleanly on grid and triplet beats and ignores too-close endpoints", () => {
  let seq = 0;
  const makeId = () => `cut-${++seq}`;
  const notes = [makeNote("n1", 60, 0.0, 1.0, 95, "C4"), makeNote("n2", 64, 0.0, 1.0, 88, "E4")];

  // Cut at triplet 1/3 beat targeting only n1
  const cutBeat = 1 / 3;
  const res = pr.sliceNotesAtBeat(notes, cutBeat, new Set(["n1"]), makeId);
  assert.equal(res.slicedCount, 1);
  assert.equal(res.nextNotes.length, 3);
  const left = res.nextNotes.find((n) => n.id === "n1");
  const right = res.nextNotes.find((n) => n.id === "cut-1");
  assert.ok(Math.abs(left.durationBeats - 1 / 3) < 1e-6);
  assert.ok(Math.abs(right.startBeat - 1 / 3) < 1e-6);
  assert.ok(Math.abs(left.durationBeats + right.durationBeats - 1.0) < 1e-6);
  assert.equal(right.velocity, 95);

  // Endpoint too close (< MIN_NOTE_DURATION_BEATS) is a safe no-op
  const noopStart = pr.sliceNotesAtBeat(notes, 0.02, null, makeId);
  assert.equal(noopStart.slicedCount, 0);
  assert.equal(noopStart.nextNotes.length, 2);

  const noopEnd = pr.sliceNotesAtBeat(notes, 0.98, null, makeId);
  assert.equal(noopEnd.slicedCount, 0);
});

test("quantizeNotes supports 50% and 100% strength, selection targeting, and off->1/16 fallback", () => {
  const notes = [makeNote("a", 60, 0.1, 0.5), makeNote("b", 64, 0.6, 0.5)];

  // 100% exact on selected note only (1/16 = 0.25 -> 0.1 snaps to 0.0)
  const q100 = pr.quantizeNotes(notes, new Set(["a"]), "1/16", 1.0);
  assert.equal(q100[0].startBeat, 0.0);
  assert.equal(q100[1].startBeat, 0.6);

  // 50% tight on all notes (empty selection), with division "off" defaulting to 1/16 (0.25)
  // 0.1 -> halfway to 0.0 = 0.05; 0.6 -> nearest 0.25 is 0.5 -> halfway = 0.55
  const q50 = pr.quantizeNotes(notes, new Set(), "off", 0.5);
  assert.ok(Math.abs(q50[0].startBeat - 0.05) < 1e-6);
  assert.ok(Math.abs(q50[1].startBeat - 0.55) < 1e-6);
});

test("transposeSelectedNotes clamps chords at 0..127 and steps scale rows when folded", () => {
  const cMajor = instruments.parseMusicalKey("C Major");
  const { rows: foldedRows } = pr.buildPitchRows({
    isDrum: false,
    trackNotes: [],
    parsedKey: cMajor,
    foldToScale: true,
  });

  // Folded +1 step moves C4 (60) -> D4 (62) and E4 (64) -> F4 (65)
  const chord = [makeNote("c", 60, 0), makeNote("e", 64, 0)];
  const upScale = pr.transposeSelectedNotes(chord, new Set(["c", "e"]), 1, foldedRows, true, false);
  assert.equal(upScale[0].pitch, 62);
  assert.equal(upScale[1].pitch, 65);

  // Chromatic boundary clamp near 127 preserves 4-semitone interval
  const highChord = [makeNote("a", 120, 0), makeNote("b", 124, 0)];
  const clamped = pr.transposeSelectedNotes(highChord, new Set(["a", "b"]), 12, [], false, false);
  assert.equal(clamped[1].pitch, 127);
  assert.equal(clamped[0].pitch, 123);
});

test("copy, paste, and duplicate preserve offsets and place duplicates right after span", () => {
  let seq = 0;
  const makeId = () => `dup-${++seq}`;
  const notes = [makeNote("a", 60, 1.0, 0.5, 90), makeNote("b", 64, 2.0, 1.0, 110)];

  const clip = pr.copyNotesToClipboard(notes, new Set(["a", "b"]));
  assert.equal(clip.notes.length, 2);
  assert.equal(clip.notes[0].offsetBeat, 0);
  assert.equal(clip.notes[1].offsetBeat, 1.0);

  const pasted = pr.pasteNotesFromClipboard(clip, 4.0, false, makeId);
  assert.equal(pasted[0].startBeat, 4.0);
  assert.equal(pasted[1].startBeat, 5.0);
  assert.equal(pasted[1].velocity, 110);

  // Span is 1.0..3.0, so duplicate starts at 3.0
  const dup = pr.duplicateSelectedNotes(notes, new Set(["a", "b"]), false, makeId);
  assert.equal(dup.duplicatedIds.length, 2);
  assert.equal(dup.nextNotes.length, 4);
  const d0 = dup.nextNotes.find((n) => n.id === dup.duplicatedIds[0]);
  const d1 = dup.nextNotes.find((n) => n.id === dup.duplicatedIds[1]);
  assert.equal(d0.startBeat, 3.0);
  assert.equal(d1.startBeat, 4.0);
});

test("applyVelocitySweep updates swept onsets, clamps 1..127, and respects selection when applicable", () => {
  const notes = [
    makeNote("a", 60, 0.0, 0.5, 80),
    makeNote("b", 64, 0.5, 0.5, 80),
    makeNote("c", 67, 1.0, 0.5, 80),
  ];

  const swept = pr.applyVelocitySweep(notes, new Set(), 0.0, 0.6, 150, 0.05);
  assert.deepEqual(swept.changedIds.sort(), ["a", "b"]);
  assert.equal(swept.nextNotes[0].velocity, 127);
  assert.equal(swept.nextNotes[1].velocity, 127);
  assert.equal(swept.nextNotes[2].velocity, 80);

  // When selection is active and sweep hits selected notes, only selected notes change
  const selSwept = pr.applyVelocitySweep(notes, new Set(["b"]), 0.0, 1.0, 42, 0.05);
  assert.deepEqual(selSwept.changedIds, ["b"]);
  assert.equal(selSwept.nextNotes[0].velocity, 80);
  assert.equal(selSwept.nextNotes[1].velocity, 42);
  assert.equal(selSwept.nextNotes[2].velocity, 80);
});

test("computeDefaultScrollRowIndex centers on median existing note pitch or falls back to default octave", () => {
  const { rows } = pr.buildPitchRows({
    isDrum: false,
    trackNotes: [],
    parsedKey: null,
    foldToScale: false,
  });
  const emptyIdx = pr.computeDefaultScrollRowIndex([], rows, 4);
  // Octave 4 -> C4 = 60 (or near C4/E4)
  assert.ok(Math.abs(rows[emptyIdx].pitch - 60) <= 6);

  const lowNotes = [makeNote("b1", 36, 0), makeNote("b2", 38, 1), makeNote("b3", 41, 2)];
  const lowIdx = pr.computeDefaultScrollRowIndex(lowNotes, rows, 4);
  assert.equal(rows[lowIdx].pitch, 38);
});

test("computeCanvasViewportSize clamps viewport to grid bounds to prevent phantom scrollbars", () => {
  // Drum track (288px tall) inside tall expanded scroller (540px tall)
  const drumVp = pr.computeCanvasViewportSize(1200, 540, 98, 2000, 288);
  assert.equal(drumVp.width, 1102);
  assert.equal(drumVp.height, 288);

  // Ultrawide scroller (1800px) with narrow 8-bar grid (1024px)
  const narrowVp = pr.computeCanvasViewportSize(1800, 400, 76, 1024, 900);
  assert.equal(narrowVp.width, 1024);
  assert.equal(narrowVp.height, 400);
});

test("Fold to Scale visiblePitches protects hidden out-of-scale notes across resize, quantize, octave transpose, copy, duplicate, and velocity sweep", () => {
  const cMajor = instruments.parseMusicalKey("C Major");
  const notes = [
    makeNote("c", 60, 0.1, 1.0, 80, "C4"),
    makeNote("hidden", 61, 0.1, 1.0, 80, "C#4"),
    makeNote("e", 64, 0.6, 1.0, 80, "E4"),
  ];
  const { rows } = pr.buildPitchRows({
    isDrum: false,
    trackNotes: notes,
    parsedKey: cMajor,
    foldToScale: true,
  });
  const visiblePitches = new Set(rows.map((r) => r.pitch));
  const allIds = new Set(["c", "hidden", "e"]);

  // filterVisibleNoteIds strips hidden note ids
  assert.deepEqual(pr.filterVisibleNoteIds(notes, ["c", "hidden", "e"], visiblePitches), ["c", "e"]);

  // Resize leaves hidden note duration untouched
  const resized = pr.resizeSelectedNotes(notes, allIds, "right", 0.5, "1/16", false, visiblePitches);
  assert.equal(resized.find((n) => n.id === "c").durationBeats, 1.5);
  assert.equal(resized.find((n) => n.id === "hidden").durationBeats, 1.0);

  // Quantize leaves hidden note startBeat untouched
  const quantized = pr.quantizeNotes(notes, new Set(), "1/16", 1.0, visiblePitches);
  assert.equal(quantized.find((n) => n.id === "c").startBeat, 0);
  assert.equal(quantized.find((n) => n.id === "hidden").startBeat, 0.1);

  // Shift+Up octave transpose (+12) leaves hidden note pitch untouched and does not let it clamp chord
  const transposed = pr.transposeSelectedNotes(notes, allIds, 12, rows, false, false, visiblePitches);
  assert.equal(transposed.find((n) => n.id === "c").pitch, 72);
  assert.equal(transposed.find((n) => n.id === "hidden").pitch, 61);
  assert.equal(transposed.find((n) => n.id === "e").pitch, 76);

  // Copy & duplicate exclude hidden notes
  const clip = pr.copyNotesToClipboard(notes, allIds, visiblePitches);
  assert.equal(clip.notes.length, 2);
  assert.equal(clip.notes.some((n) => n.pitch === 61), false);

  let seq = 0;
  const dup = pr.duplicateSelectedNotes(notes, allIds, false, () => `d-${++seq}`, visiblePitches);
  assert.equal(dup.duplicatedIds.length, 2);

  // Velocity sweep leaves hidden note velocity untouched
  const swept = pr.applyVelocitySweep(notes, new Set(), 0, 1.0, 115, 0.05, visiblePitches);
  assert.equal(swept.nextNotes.find((n) => n.id === "c").velocity, 115);
  assert.equal(swept.nextNotes.find((n) => n.id === "hidden").velocity, 80);
});

test("shouldApplyFocusScroll consumes each focus request seq once and ignores zoom/fold re-renders", () => {
  assert.equal(pr.shouldApplyFocusScroll(1, null, false), true);
  assert.equal(pr.shouldApplyFocusScroll(1, 1, false), false);
  assert.equal(pr.shouldApplyFocusScroll(2, 1, false), true);
  assert.equal(pr.shouldApplyFocusScroll(1, 1, true), true);
  assert.equal(pr.shouldApplyFocusScroll(null, null, true), true);
  assert.equal(pr.shouldApplyFocusScroll(null, null, false), false);
});

test("resolveSliceHit hit-tests the snapped cutBeat so pointerdown matches the visual cut guide", () => {
  const { rows } = pr.buildPitchRows({
    isDrum: false,
    trackNotes: [],
    parsedKey: null,
    foldToScale: false,
  });
  const row60 = rows.findIndex((r) => r.pitch === 60);
  // Note spans 1.0..2.0; click at rawBeat 1.21 snaps to 1.25 (inside note),
  // and click at rawBeat 0.96 snaps to 1.0 (at edge -> inside note bounds for hitTest)
  // Click at rawBeat 2.04 snaps to 2.0 (right edge), while note spanning 1.25..2.0 clicked at 1.20 snaps to 1.25
  const notes = [makeNote("n1", 60, 1.0, 1.0)];
  // Click slightly before 1.25? Better test: note spans 1.0..1.5, click at rawBeat 1.54 snaps to 1.5 (hit)
  // Even clearer: note spans 1.25..2.0, click at rawBeat 1.15 snaps to 1.25 (inside note), whereas rawBeat 1.15 misses!
  const offsetNotes = [makeNote("n2", 60, 1.25, 0.75)];
  const rawHit = pr.hitTestNote(offsetNotes, 1.15, row60, rows, 96);
  assert.equal(rawHit, null);
  const resolved = pr.resolveSliceHit(offsetNotes, 1.15, row60, rows, 96, "1/16", false);
  assert.equal(resolved.cutBeat, 1.25);
  assert.equal(resolved.hit?.note.id, "n2");
  assert.ok(notes.length === 1);
});

test("sliceNotesAtBeat computes left and right durations from rounded cutBeat without rounding drift", () => {
  let seq = 0;
  const notes = [makeNote("n1", 60, 0.2, 0.5, 100, "C4")];
  const res = pr.sliceNotesAtBeat(notes, 0.4000005, null, () => `c-${++seq}`);
  assert.equal(res.slicedCount, 1);
  const left = res.nextNotes.find((n) => n.id === "n1");
  const right = res.nextNotes.find((n) => n.id === "c-1");
  assert.equal(
    Math.round((left.startBeat + left.durationBeats) * 1_000_000) / 1_000_000,
    right.startBeat
  );
  assert.equal(
    Math.round((left.durationBeats + right.durationBeats) * 1_000_000) / 1_000_000,
    0.5
  );
});

test("transposeSelectedNotes steps drums in DRUM_PADS visual order with unified pad labels", () => {
  const { rows: drumRows } = pr.buildPitchRows({
    isDrum: true,
    trackNotes: [],
    parsedKey: null,
    foldToScale: false,
  });
  // DRUM_PADS order: 0=Kick(36), 1=Snare(38), 2=Closed Hat(42), ..., 6=Tom 1(48), 7=Tom 2(45), 8=Rimshot(37)
  const snare = [makeNote("s1", 38, 0, 0.25, 100, "Snare")];
  const upToKick = pr.transposeSelectedNotes(snare, new Set(["s1"]), 1, drumRows, false, true);
  assert.equal(upToKick[0].pitch, 36);
  assert.equal(upToKick[0].label, "Kick");

  const downToHat = pr.transposeSelectedNotes(snare, new Set(["s1"]), -1, drumRows, false, true);
  assert.equal(downToHat[0].pitch, 42);
  assert.equal(downToHat[0].label, "Closed Hat");

  // Tom 2 (row 7, pitch 45) -> down 1 row to Rimshot (row 8, pitch 37) uses unified "Rimshot" label
  const tom2 = [makeNote("t2", 45, 0, 0.25, 100, "Tom 2")];
  const downToRim = pr.transposeSelectedNotes(tom2, new Set(["t2"]), -1, drumRows, false, true);
  assert.equal(downToRim[0].pitch, 37);
  assert.equal(downToRim[0].label, "Rimshot");
});
