import test from "node:test";
import assert from "node:assert/strict";
import path from "node:path";
import os from "node:os";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const outDir = path.join(os.tmpdir(), "harp-seq-tests");
const seq = require(path.join(outDir, "lib", "stepSequencer.js"));

const makeNote = (id, pitch, startBeat, durationBeats = 0.25, velocity = 104, label = "Kick") => ({
  id,
  pitch,
  startBeat,
  durationBeats,
  velocity,
  label,
});

test("CORE_DRUM_ROWS has all 10 required GM pieces and buildStepSequencerRows appends extra pitches without duplicates", () => {
  const corePitches = seq.CORE_DRUM_ROWS.map((r) => r.pitch);
  assert.deepEqual(corePitches, [36, 38, 39, 42, 46, 50, 47, 45, 49, 51]);

  const rows = seq.buildStepSequencerRows([
    makeNote("n1", 36, 0),
    makeNote("n2", 37, 0.5, 0.25, 96, "Rim"),
    makeNote("n3", 56, 1.0, 0.25, 100, "Cowbell"),
    makeNote("n4", 37, 1.5, 0.25, 90, "Rim"),
  ]);

  assert.equal(rows.length, 12);
  const rimRows = rows.filter((r) => r.pitch === 37);
  assert.equal(rimRows.length, 1);
  assert.equal(rimRows[0].isCore, false);
  const cowbell = rows.find((r) => r.pitch === 56);
  assert.ok(cowbell);
  assert.equal(cowbell.label, "Cowbell");
  assert.equal(cowbell.isCore, false);
});

test("swing math roundtrips cleanly across 0%..60%, nudged Piano Roll notes, and preserves Bar 3+ notes", () => {
  // Even 0-based steps (1, 3, 5... in 1-based) have zero swing delay
  assert.equal(seq.swingOffsetBeats(0, 50), 0);
  assert.equal(seq.swingOffsetBeats(2, 60), 0);
  assert.equal(seq.swingOffsetBeats(4, 60), 0);

  // Odd 0-based steps (2, 4, 6... in 1-based) delay by (swing/100) * (1/6) beats
  assert.ok(Math.abs(seq.swingOffsetBeats(1, 50) - 1 / 12) < 1e-6);
  assert.ok(Math.abs(seq.swingOffsetBeats(3, 60) - 0.1) < 1e-6);
  // Clamps above MAX_SWING_PERCENT (60) and below 0
  assert.equal(seq.swingOffsetBeats(1, 95), seq.swingOffsetBeats(1, 60));
  assert.equal(seq.swingOffsetBeats(1, -20), 0);

  // Unique step recovery for all 32 steps even at maximum 60% swing
  for (let s = 0; s < 32; s++) {
    assert.equal(seq.beatToStepIndex(seq.stepToBeat(s, 60)), s);
  }
  // Slightly off-grid Piano Roll note (0.28 beats) still maps to step 1 (0.25)
  assert.equal(seq.beatToStepIndex(0.28), 1);

  // Roundtrip 0% -> 50% -> 0% restores exact 0.25 beats without drift and preserves Bar 3+
  const initial = [
    makeNote("hat-0", 42, 0.0, 0.25, 100, "Closed Hat"),
    makeNote("hat-1", 42, 0.25, 0.25, 92, "Closed Hat"),
    makeNote("hat-15", 42, 3.75, 0.25, 88, "Closed Hat"),
    makeNote("bar3", 36, 8.25, 0.25, 110, "Kick"),
  ];
  const swung = seq.applyPatternSwing(initial, 2, 50);
  assert.equal(swung.find((n) => n.id === "hat-0").startBeat, 0);
  assert.ok(Math.abs(swung.find((n) => n.id === "hat-1").startBeat - (0.25 + 1 / 12)) < 1e-6);
  assert.ok(Math.abs(swung.find((n) => n.id === "hat-15").startBeat - (3.75 + 1 / 12)) < 1e-6);
  // Bar 3 note at 8.25 MUST remain untouched!
  assert.equal(swung.find((n) => n.id === "bar3").startBeat, 8.25);

  // Detect swing from swung pattern
  const detected = seq.detectPatternSwingPercent(swung, 2);
  assert.ok(detected >= 48 && detected <= 52, `Expected ~50, got ${detected}`);

  // Dial back to 0% -> exact 0.25 & 3.75 beats
  const unswung = seq.applyPatternSwing(swung, 2, 0);
  assert.equal(unswung.find((n) => n.id === "hat-1").startBeat, 0.25);
  assert.equal(unswung.find((n) => n.id === "hat-15").startBeat, 3.75);
  assert.equal(unswung.find((n) => n.id === "bar3").startBeat, 8.25);
});

test("setStepActive, indexBarStepNotes, cycleStepVelocity, and setStepVelocity handle swung/nudged notes accurately", () => {
  let idCounter = 0;
  const makeId = () => `s-${++idCounter}`;

  // Add step 1 with 50% swing
  let notes = seq.setStepActive([], 38, 1, true, { swingPercent: 50, makeId });
  assert.equal(notes.length, 1);
  assert.equal(notes[0].pitch, 38);
  assert.equal(notes[0].durationBeats, 0.25);
  assert.equal(notes[0].velocity, seq.DEFAULT_STEP_VELOCITY);
  assert.ok(Math.abs(notes[0].startBeat - (0.25 + 1 / 12)) < 1e-6);

  // Add a swung step 15 (3.85 beats at 60% swing) and ensure indexBarStepNotes places it in Bar 1, NOT Bar 2
  notes = seq.setStepActive(notes, 42, 15, true, { swingPercent: 60, makeId });
  const bar0Map = seq.indexBarStepNotes(notes, 0);
  const bar1Map = seq.indexBarStepNotes(notes, 1);
  assert.ok(bar0Map.has("38:1"));
  assert.ok(bar0Map.has("42:15"));
  assert.equal(bar1Map.has("42:0"), false);

  // Toggling OFF a slightly nudged Piano Roll note (0.28 beats) removes it cleanly
  const nudged = [
    makeNote("nudged", 36, 0.28, 0.25, 100, "Kick"),
    makeNote("other", 38, 0.25, 0.25, 100, "Snare"),
    makeNote("bar2", 36, 4.25, 0.25, 100, "Kick"),
  ];
  const toggledOff = seq.setStepActive(nudged, 36, 1, false, { swingPercent: 0, makeId });
  assert.equal(toggledOff.length, 2);
  assert.equal(toggledOff.some((n) => n.id === "nudged"), false);
  assert.equal(toggledOff.some((n) => n.id === "other"), true);
  assert.equal(toggledOff.some((n) => n.id === "bar2"), true);

  // cycleStepVelocity: empty -> 127; normal(104) -> 127 -> 55 -> 100
  const fromEmpty = seq.cycleStepVelocity([], 36, 0, { swingPercent: 0, makeId });
  assert.equal(fromEmpty.velocity, seq.ACCENT_STEP_VELOCITY);
  assert.equal(fromEmpty.nextNotes.length, 1);

  const toGhost = seq.cycleStepVelocity(fromEmpty.nextNotes, 36, 0, { swingPercent: 0, makeId });
  assert.equal(toGhost.velocity, seq.GHOST_STEP_VELOCITY);

  const toNormal = seq.cycleStepVelocity(toGhost.nextNotes, 36, 0, { swingPercent: 0, makeId });
  assert.equal(toNormal.velocity, 100);

  const backToAccent = seq.cycleStepVelocity(toNormal.nextNotes, 36, 0, { swingPercent: 0, makeId });
  assert.equal(backToAccent.velocity, seq.ACCENT_STEP_VELOCITY);

  // setStepVelocity clamps 1..127 and ignores empty steps
  const clampedHigh = seq.setStepVelocity(fromEmpty.nextNotes, 36, 0, 200);
  assert.equal(clampedHigh[0].velocity, 127);
  const clampedLow = seq.setStepVelocity(fromEmpty.nextNotes, 36, 0, -5);
  assert.equal(clampedLow[0].velocity, 1);
  const unchangedEmpty = seq.setStepVelocity(fromEmpty.nextNotes, 38, 4, 80);
  assert.equal(unchangedEmpty.length, 1);
});

test("Quick Fill (2/4/8), Clear Row, Clear Pattern, and Duplicate Bar 1 -> Bar 2 preserve Bar 3+ and other rows", () => {
  let idCounter = 0;
  const makeId = () => `qf-${++idCounter}`;

  const base = [
    makeNote("kick-0", 36, 0.0, 0.25, 110, "Kick"),
    makeNote("bar3-hat", 42, 8.0, 0.25, 95, "Closed Hat"),
    makeNote("bar3-kick", 36, 9.0, 0.25, 110, "Kick"),
  ];

  // Fill each 2 steps on Closed Hat (1 bar) -> 8 steps + existing kick + both Bar 3 notes
  const hat2 = seq.applyRowQuickFill(base, 42, 2, 1, 0, makeId);
  const bar1Hats = hat2.filter((n) => n.pitch === 42 && n.startBeat < 4);
  assert.deepEqual(
    bar1Hats.map((n) => seq.beatToStepIndex(n.startBeat)),
    [0, 2, 4, 6, 8, 10, 12, 14]
  );
  assert.ok(hat2.some((n) => n.id === "kick-0"));
  assert.ok(hat2.some((n) => n.id === "bar3-hat"));

  // Fill each 4 steps on Kick (2 bars) -> 8 steps across 0..28, preserves Bar 3 kick
  const kick4 = seq.applyRowQuickFill(base, 36, 4, 2, 0, makeId);
  const patternKicks = kick4.filter((n) => n.pitch === 36 && n.startBeat < 8);
  assert.deepEqual(
    patternKicks.map((n) => seq.beatToStepIndex(n.startBeat)),
    [0, 4, 8, 12, 16, 20, 24, 28]
  );
  assert.ok(kick4.some((n) => n.id === "bar3-kick"));

  // Fill each 8 steps on Crash (1 bar) -> steps 0, 8
  const crash8 = seq.applyRowQuickFill(base, 49, 8, 1, 0, makeId);
  const crashes = crash8.filter((n) => n.pitch === 49);
  assert.deepEqual(
    crashes.map((n) => seq.beatToStepIndex(n.startBeat)),
    [0, 8]
  );

  // Clear Row only clears that pitch inside patternBars
  const clearedHat = seq.clearRowInPattern(hat2, 42, 1);
  assert.equal(clearedHat.filter((n) => n.pitch === 42 && n.startBeat < 4).length, 0);
  assert.ok(clearedHat.some((n) => n.id === "bar3-hat"));
  assert.ok(clearedHat.some((n) => n.id === "kick-0"));

  // Clear Pattern removes everything in [0, 4) for 1 bar, preserves Bar 2+ and Bar 3+
  const clearedPat = seq.clearPatternNotes(kick4, 1);
  assert.equal(clearedPat.filter((n) => n.startBeat < 4).length, 0);
  assert.equal(clearedPat.filter((n) => n.startBeat >= 4 && n.startBeat < 8).length, 4);
  assert.ok(clearedPat.some((n) => n.id === "bar3-kick"));

  // Duplicate Bar 1 -> Bar 2 preserves swung offsets & velocities, replaces old Bar 2, preserves Bar 3
  const dupSource = [
    makeNote("b1-k", 36, 0.0, 0.25, 120, "Kick"),
    makeNote("b1-h", 42, 0.25 + 1 / 12, 0.25, 72, "Closed Hat"),
    makeNote("b1-end", 42, 3.75 + 0.1, 0.25, 80, "Closed Hat"), // swung step 15 -> still Bar 1!
    makeNote("old-b2", 38, 5.0, 0.25, 99, "Snare"),
    makeNote("keep-b3", 36, 8.0, 0.25, 115, "Kick"),
  ];
  const duped = seq.duplicateBarOneToBarTwo(dupSource, makeId);
  assert.equal(duped.some((n) => n.id === "old-b2"), false);
  assert.ok(duped.some((n) => n.id === "keep-b3"));
  const bar2Notes = duped.filter((n) => seq.beatToStepIndex(n.startBeat) >= 16 && seq.beatToStepIndex(n.startBeat) < 32);
  assert.equal(bar2Notes.length, 3);
  const copiedHat = bar2Notes.find((n) => n.pitch === 42 && n.velocity === 72);
  assert.ok(copiedHat);
  assert.ok(Math.abs(copiedHat.startBeat - (4.25 + 1 / 12)) < 1e-6);
  const copiedEndHat = bar2Notes.find((n) => n.pitch === 42 && n.velocity === 80);
  assert.ok(copiedEndHat);
  assert.ok(Math.abs(copiedEndHat.startBeat - (7.75 + 0.1)) < 1e-6);
});

test("All 4 starter patterns populate musical notes for 1 and 2 bars, honor swing, and preserve Bar 3+", () => {
  let idCounter = 0;
  const makeId = () => `st-${++idCounter}`;
  const existing = [
    makeNote("old-b1", 39, 1.0, 0.25, 90, "Clap"),
    makeNote("bar3-keep", 51, 8.5, 0.25, 100, "Ride"),
  ];

  assert.equal(seq.STARTER_DRUM_PATTERNS.length, 4);
  for (const pat of seq.STARTER_DRUM_PATTERNS) {
    const oneBar = seq.applyStarterDrumPattern(existing, pat.id, 1, 30, makeId);
    const twoBar = seq.applyStarterDrumPattern(existing, pat.id, 2, 30, makeId);

    const b1Notes = oneBar.filter((n) => seq.beatToStepIndex(n.startBeat) < 16);
    const b2Notes = twoBar.filter((n) => seq.beatToStepIndex(n.startBeat) >= 16 && seq.beatToStepIndex(n.startBeat) < 32);

    assert.ok(b1Notes.length >= 8, `${pat.id} 1-bar should have >= 8 notes`);
    assert.ok(b2Notes.length >= 8, `${pat.id} 2-bar should have >= 8 Bar 2 notes`);
    assert.ok(oneBar.some((n) => n.id === "bar3-keep"));
    assert.ok(twoBar.some((n) => n.id === "bar3-keep"));
    assert.equal(oneBar.some((n) => n.id === "old-b1"), false);

    // Every odd step in the generated pattern carries the 30% swing offset
    const oddNote = twoBar.find((n) => seq.beatToStepIndex(n.startBeat) % 2 === 1 && n.id !== "bar3-keep");
    if (oddNote) {
      const step = seq.beatToStepIndex(oddNote.startBeat);
      assert.ok(Math.abs(oddNote.startBeat - seq.stepToBeat(step, 30)) < 1e-6);
    }
  }
});

test("isDrumPitchAudible and togglePitchInList enforce Mute and Solo precedence", () => {
  assert.equal(seq.isDrumPitchAudible({}, 36), true);
  assert.equal(seq.isDrumPitchAudible({ mutedDrumPitches: [42] }, 42), false);
  assert.equal(seq.isDrumPitchAudible({ mutedDrumPitches: [42] }, 36), true);

  // Solo overrides mute and isolates soloed pitches
  assert.equal(seq.isDrumPitchAudible({ mutedDrumPitches: [36], soloDrumPitches: [36] }, 36), true);
  assert.equal(seq.isDrumPitchAudible({ soloDrumPitches: [36] }, 38), false);

  assert.deepEqual(seq.togglePitchInList(undefined, 36), [36]);
  assert.deepEqual(seq.togglePitchInList([36, 42], 36), [42]);
  assert.deepEqual(seq.togglePitchInList([42], 36), [36, 42]);
});

test("resolvePlayheadStep maps stopped, Bar 1, and Bar 2 playback positions cleanly", () => {
  assert.deepEqual(seq.resolvePlayheadStep(1.75, false, 0, 1), {
    activeCol: null,
    activeBar: null,
  });
  assert.deepEqual(seq.resolvePlayheadStep(1.75, true, 0, 1), {
    activeCol: 7,
    activeBar: 0,
  });
  // Beat 5.25 in 2-bar mode is Bar 2, col 5
  assert.deepEqual(seq.resolvePlayheadStep(5.25, true, 0, 2), {
    activeCol: null,
    activeBar: 1,
  });
  assert.deepEqual(seq.resolvePlayheadStep(5.25, true, 1, 2), {
    activeCol: 5,
    activeBar: 1,
  });
  // Beat 9.0 wraps modulo 4 beats in 1-bar mode -> col 4 (beat 1.0)
  assert.deepEqual(seq.resolvePlayheadStep(5.0, true, 0, 1), {
    activeCol: 4,
    activeBar: 0,
  });
});

test("isDrumTrackForPitchFilter matches both drum instruments and drum preset fallbacks", () => {
  assert.equal(seq.isDrumTrackForPitchFilter("drums", true), true);
  assert.equal(seq.isDrumTrackForPitchFilter("drums", false), true);
  assert.equal(seq.isDrumTrackForPitchFilter("synth", true), true);
  assert.equal(seq.isDrumTrackForPitchFilter("piano", false), false);
});

test("resolveExternalSwingSync resyncs on external Undo/Redo while preserving local Swing choice on even-only grids", () => {
  const straightOdd = [makeNote("n1", 42, 0.25, 0.25, 90, "Closed Hat")];
  const swungOdd = [makeNote("n1", 42, 0.25 + 1 / 12, 0.25, 90, "Closed Hat")];
  const evenOnly = [makeNote("n1", 36, 0.0, 0.25, 110, "Kick")];

  // Local commit never overrides user's slider
  assert.equal(seq.resolveExternalSwingSync(straightOdd, 1, 45, false), 45);
  // External Undo back to straight odd steps resets slider to 0%
  assert.equal(seq.resolveExternalSwingSync(straightOdd, 1, 50, true), 0);
  // External Redo to 50%-swung odd steps restores slider to 50%
  const redone = seq.resolveExternalSwingSync(swungOdd, 1, 0, true);
  assert.ok(redone >= 48 && redone <= 52, `Expected ~50, got ${redone}`);
  // External edit with no odd steps preserves user's chosen swing
  assert.equal(seq.resolveExternalSwingSync(evenOnly, 1, 40, true), 40);
});

test("resolveDrumDockSwitcherState disables Drum Pads on Audio-active Smart Hybrid tracks", () => {
  const audioActive = seq.resolveDrumDockSwitcherState(false, "instrument", "pads");
  assert.equal(audioActive.padsDisabled, true);
  assert.equal(audioActive.padsPressed, false);
  assert.equal(audioActive.sequencerPressed, true);

  const midiActivePads = seq.resolveDrumDockSwitcherState(true, "instrument", "pads");
  assert.equal(midiActivePads.padsDisabled, false);
  assert.equal(midiActivePads.padsPressed, true);
  assert.equal(midiActivePads.sequencerPressed, false);
});

