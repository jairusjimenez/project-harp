import test from "node:test";
import assert from "node:assert/strict";
import path from "node:path";
import os from "node:os";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const outDir = path.join(os.tmpdir(), "harp-recording-tests");
const rec = require(path.join(outDir, "lib", "recording.js"));

function makeTrack(overrides = {}) {
  return {
    id: "t-1",
    name: "Vocals",
    preset: "mic",
    instrumentId: "gm-piano-grand",
    midiChannel: 0,
    color: "#FB7185",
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
    fx: { bypassed: false },
    mic: {
      armed: false,
      monitor: false,
      countIn: true,
      gain: 100,
      inputDevice: null,
      latencyOffsetMs: 0,
    },
    ...overrides,
  };
}

test("DEFAULT_INPUT_LATENCY_OFFSET_MS is 15 ms and shifts recorded clips earlier (negative shift)", () => {
  assert.equal(rec.DEFAULT_INPUT_LATENCY_OFFSET_MS, 15);
  assert.equal(rec.clampInputLatencyOffsetMs(-20), 0);
  assert.equal(rec.clampInputLatencyOffsetMs(500), 200);
  assert.equal(rec.clampInputLatencyOffsetMs(Number.NaN), 15);

  // Positive 15 ms input latency offset compensates by shifting earlier (-15 ms)
  assert.equal(rec.computeEffectiveLatencyShiftMs(15, 0), -15);
  assert.equal(rec.computeEffectiveLatencyShiftMs(15, 5), -10);
  assert.equal(rec.computeEffectiveLatencyShiftMs(0, -12), -12);
});

test("canTrackRecordAudio respects Smart Hybrid layer isolation via isTrackAudioActive", () => {
  assert.equal(rec.canTrackRecordAudio(makeTrack({ preset: "mic" })), true);
  assert.equal(rec.canTrackRecordAudio(makeTrack({ preset: "fx" })), true);
  assert.equal(
    rec.canTrackRecordAudio(
      makeTrack({ preset: "guitar", hybridSourceMode: "audio" })
    ),
    true
  );
  assert.equal(
    rec.canTrackRecordAudio(
      makeTrack({ preset: "guitar", hybridSourceMode: "midi" })
    ),
    false
  );
  assert.equal(rec.canTrackRecordAudio(makeTrack({ preset: "piano" })), false);
  assert.equal(rec.canTrackRecordAudio(makeTrack({ preset: "drums" })), false);
});

test("findArmedAudioTrack prefers selected armed audio track and ignores MIDI-mode tracks", () => {
  const midiHybrid = makeTrack({
    id: "t-midi",
    preset: "guitar",
    hybridSourceMode: "midi",
    mic: { armed: true, monitor: false, countIn: true, gain: 100, inputDevice: null, latencyOffsetMs: 0 },
  });
  const mic1 = makeTrack({
    id: "t-mic-1",
    preset: "mic",
    mic: { armed: true, monitor: false, countIn: true, gain: 100, inputDevice: null, latencyOffsetMs: 0 },
  });
  const fx2 = makeTrack({
    id: "t-fx-2",
    preset: "fx",
    mic: { armed: true, monitor: false, countIn: true, gain: 100, inputDevice: null, latencyOffsetMs: 0 },
  });

  assert.equal(rec.findArmedAudioTrack([midiHybrid], "t-midi"), null);
  assert.equal(rec.findArmedAudioTrack([midiHybrid, mic1, fx2], "t-fx-2")?.id, "t-fx-2");
  assert.equal(rec.findArmedAudioTrack([midiHybrid, mic1, fx2], "t-midi")?.id, "t-mic-1");
});

test("count-in beat duration and countdown labels 4..1 are exact", () => {
  assert.equal(rec.computeCountInBeatDurationMs(120), 500);
  assert.equal(rec.computeCountInBeatDurationMs(60), 1000);
  assert.equal(rec.computeCountInBeatDurationMs(20), 1500); // clamped to 40 BPM
  assert.equal(rec.resolveCountInStepLabel(0), "4");
  assert.equal(rec.resolveCountInStepLabel(1), "3");
  assert.equal(rec.resolveCountInStepLabel(2), "2");
  assert.equal(rec.resolveCountInStepLabel(3), "1");
});

test("isCountInSessionActive detects cancellation across async play and startMicRecording boundaries", () => {
  assert.equal(rec.isCountInSessionActive(5, 5, true), true);
  assert.equal(rec.isCountInSessionActive(6, 5, true), false);
  assert.equal(rec.isCountInSessionActive(5, 5, false), false);
});
