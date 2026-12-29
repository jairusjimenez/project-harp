import test from "node:test";
import assert from "node:assert/strict";
import path from "node:path";
import os from "node:os";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const outDir = path.join(os.tmpdir(), "harp-automation-tests");
const auto = require(path.join(outDir, "lib", "automation.js"));

test("filterNormToHz and hzToFilterNorm round-trip logarithmically across 120 Hz..20 kHz", () => {
  assert.ok(Math.abs(auto.filterNormToHz(0) - 120) < 0.01);
  assert.ok(Math.abs(auto.filterNormToHz(1) - 20000) < 0.5);
  const midHz = auto.filterNormToHz(0.5);
  assert.ok(Math.abs(midHz - Math.sqrt(120 * 20000)) < 1.0);

  for (const hz of [120, 440, 850, 2400, 10000, 20000]) {
    const norm = auto.hzToFilterNorm(hz);
    const back = auto.filterNormToHz(norm);
    assert.ok(Math.abs(back - hz) / hz < 1e-4, `round-trip failed for ${hz} Hz -> ${back}`);
  }
});

test("formatAutomationValue formats Volume in dB and Filter Cutoff in Hz/kHz", () => {
  assert.equal(auto.formatAutomationValue("volume", 0), "-∞ dB");
  assert.equal(auto.formatAutomationValue("volume", 0.5), "-6.0 dB");
  assert.equal(auto.formatAutomationValue("volume", 1.0), "0.0 dB");
  assert.equal(auto.formatAutomationValue("volume", 1.25), "+1.9 dB");

  assert.equal(auto.formatAutomationValue("filterCutoff", auto.hzToFilterNorm(850)), "850 Hz");
  assert.equal(auto.formatAutomationValue("filterCutoff", 1.0), "20.0 kHz (Open)");
  assert.equal(auto.formatAutomationValue("filterCutoff", 0.0), "120 Hz");
});

test("evaluateAutomationAtBeat, upsert, move (past neighbor), and remove preserve sorted invariants", () => {
  assert.equal(auto.evaluateAutomationAtBeat([], 4, "volume"), 1.0);
  assert.equal(auto.evaluateAutomationAtBeat([], 4, "filterCutoff"), 1.0);

  let res = auto.upsertAutomationPoint([], 0, 0.2, "volume");
  assert.equal(res.points.length, 1);
  assert.equal(res.index, 0);

  res = auto.upsertAutomationPoint(res.points, 4, 1.0, "volume");
  assert.equal(res.points.length, 2);
  assert.equal(res.index, 1);
  assert.ok(Math.abs(auto.evaluateAutomationAtBeat(res.points, 2, "volume") - 0.6) < 1e-6);
  assert.ok(Math.abs(auto.evaluateAutomationAtBeat(res.points, -1, "volume") - 0.2) < 1e-6);
  assert.ok(Math.abs(auto.evaluateAutomationAtBeat(res.points, 9, "volume") - 1.0) < 1e-6);

  // Move point 0 (at beat 0) past point 1 (at beat 4) to beat 6
  const moved = auto.moveAutomationPoint(res.points, 0, 6, 1.25, "volume");
  assert.equal(moved.index, 1);
  assert.equal(moved.points[0].beat, 4);
  assert.equal(moved.points[1].beat, 6);
  assert.equal(moved.points[1].value, 1.25);

  // Remove point 0
  const afterRemove = auto.removeAutomationPoint(moved.points, 0);
  assert.equal(afterRemove.length, 1);
  assert.equal(afterRemove[0].beat, 6);
});

test("buildAutomationPreset creates all 3 starter presets spanning 2 bars (8 beats)", () => {
  const fadeIn = auto.buildAutomationPreset("fade_in_2_bars", 4);
  assert.equal(fadeIn.target, "volume");
  assert.equal(fadeIn.points[0].beat, 4);
  assert.equal(fadeIn.points[0].value, 0);
  assert.equal(fadeIn.points[fadeIn.points.length - 1].beat, 12);
  assert.equal(fadeIn.points[fadeIn.points.length - 1].value, 1.0);

  const fadeOut = auto.buildAutomationPreset("fade_out_2_bars", 0, 16);
  assert.equal(fadeOut.target, "volume");
  assert.equal(fadeOut.points[0].beat, 8);
  assert.equal(fadeOut.points[0].value, 1.0);
  assert.equal(fadeOut.points[fadeOut.points.length - 1].beat, 16);
  assert.equal(fadeOut.points[fadeOut.points.length - 1].value, 0);

  const sweep = auto.buildAutomationPreset("filter_sweep_drop", 0);
  assert.equal(sweep.target, "filterCutoff");
  assert.equal(sweep.points[0].beat, 0);
  assert.ok(sweep.points[0].value < 0.25);
  assert.equal(sweep.points[sweep.points.length - 1].beat, 8);
  assert.equal(sweep.points[sweep.points.length - 1].value, 1.0);
});

test("moveAutomationPointFromBaseline sweeps past neighbor at exact snapped beat without deleting it", () => {
  const baseline = [
    { beat: 0, value: 0.2 },
    { beat: 2, value: 0.8 },
    { beat: 4, value: 1.0 },
  ];
  // Sweep point 0 directly onto beat 2 (exact neighbor beat), then continue to beat 3
  const atNeighbor = auto.moveAutomationPointFromBaseline(
    baseline,
    0,
    2,
    0.5,
    "volume"
  );
  assert.equal(atNeighbor.points.length, 3, "neighbor at beat 2 must not be deleted during sweep");
  const pastNeighbor = auto.moveAutomationPointFromBaseline(
    baseline,
    0,
    3,
    0.6,
    "volume"
  );
  assert.equal(pastNeighbor.points.length, 3);
  assert.deepEqual(
    pastNeighbor.points.map((p) => p.beat),
    [2, 3, 4]
  );
  assert.equal(pastNeighbor.points[0].value, 0.8);
  assert.equal(pastNeighbor.points[1].value, 0.6);
});

test("buildAutomationPreset fade_out_2_bars clamps short clips (< 8 beats) to 0..clipEndBeat", () => {
  const short4 = auto.buildAutomationPreset("fade_out_2_bars", 4, 4);
  assert.equal(short4.target, "volume");
  assert.deepEqual(short4.points, [
    { beat: 0, value: 1.0 },
    { beat: 2, value: 0.45 },
    { beat: 4, value: 0 },
  ]);

  const short6 = auto.buildAutomationPreset("fade_out_2_bars", 8, 6);
  assert.deepEqual(short6.points, [
    { beat: 0, value: 1.0 },
    { beat: 3, value: 0.45 },
    { beat: 6, value: 0 },
  ]);
});

test("getTrackAutomationIndicatorColor tints filter-only tracks sky-blue and volume tracks emerald", () => {
  assert.equal(
    auto.getTrackAutomationIndicatorColor({ automationLanes: [] }),
    null
  );
  assert.equal(
    auto.getTrackAutomationIndicatorColor({
      automationLanes: [
        { target: "filterCutoff", points: [{ beat: 0, value: 0.5 }] },
      ],
    }),
    "#38BDF8"
  );
  assert.equal(
    auto.getTrackAutomationIndicatorColor({
      automationLanes: [{ target: "volume", points: [{ beat: 0, value: 0.8 }] }],
    }),
    "#34D399"
  );
});
