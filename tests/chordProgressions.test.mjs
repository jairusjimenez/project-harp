import test from "node:test";
import assert from "node:assert/strict";
import path from "node:path";
import os from "node:os";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const outDir = path.join(os.tmpdir(), "harp-chords-tests");
const chords = require(path.join(outDir, "lib", "chordProgressions.js"));
const instruments = require(path.join(outDir, "lib", "instruments.js"));

const QUALITY_INTERVALS = {
  major: [0, 4, 7],
  minor: [0, 3, 7],
  maj7: [0, 4, 7, 11],
  min7: [0, 3, 7, 10],
  dom7: [0, 4, 7, 10],
  power5: [0, 7],
};

test("resolves all 6 starter progressions accurately in C Major, A Minor, F# Minor, and null fallback", () => {
  assert.equal(chords.CHORD_PROGRESSIONS.length, 6);

  // C Major
  const cMaj = chords.resolveAllProgressionsForKey("C Major");
  const byId = (list, id) => list.find((p) => p.id === id);

  assert.equal(byId(cMaj, "pop-anthem").romanLabel, "I – V – vi – IV");
  assert.deepEqual(
    byId(cMaj, "pop-anthem").chords.map((c) => c.symbol),
    ["C", "G", "Am", "F"]
  );
  assert.equal(byId(cMaj, "pop-anthem").hasBorrowedChords, false);

  assert.equal(byId(cMaj, "lofi-chill").romanLabel, "ii7 – V7 – Imaj7 – vi7");
  assert.deepEqual(
    byId(cMaj, "lofi-chill").chords.map((c) => c.symbol),
    ["Dm7", "G7", "Cmaj7", "Am7"]
  );
  assert.equal(byId(cMaj, "lofi-chill").hasBorrowedChords, false);

  assert.equal(byId(cMaj, "dark-trap").romanLabel, "i – VI – III – VII");
  assert.deepEqual(
    byId(cMaj, "dark-trap").chords.map((c) => c.symbol),
    ["Cm", "Ab", "Eb", "Bb"]
  );
  assert.equal(byId(cMaj, "dark-trap").hasBorrowedChords, true);

  assert.equal(byId(cMaj, "sad-emotional").romanLabel, "vi – IV – I – V");
  assert.deepEqual(
    byId(cMaj, "sad-emotional").chords.map((c) => c.symbol),
    ["Am", "F", "C", "G"]
  );
  assert.equal(byId(cMaj, "sad-emotional").hasBorrowedChords, false);

  assert.equal(byId(cMaj, "rock-power").romanLabel, "I5 – bVII5 – IV5 – I5");
  assert.deepEqual(
    byId(cMaj, "rock-power").chords.map((c) => c.symbol),
    ["C5", "Bb5", "F5", "C5"]
  );
  assert.equal(byId(cMaj, "rock-power").hasBorrowedChords, true);

  assert.equal(byId(cMaj, "rnb-neosoul").romanLabel, "IVmaj7 – iii7 – ii7 – Imaj7");
  assert.deepEqual(
    byId(cMaj, "rnb-neosoul").chords.map((c) => c.symbol),
    ["Fmaj7", "Em7", "Dm7", "Cmaj7"]
  );
  assert.equal(byId(cMaj, "rnb-neosoul").hasBorrowedChords, false);

  // A Minor: 100% diatonic across all 6 progressions, zero duplicates
  const aMin = chords.resolveAllProgressionsForKey("A Minor");
  const aMinScale = instruments.parseMusicalKey("A Minor").scalePitchClasses;
  assert.deepEqual(
    byId(aMin, "dark-trap").chords.map((c) => c.symbol),
    ["Am", "F", "C", "G"]
  );
  assert.deepEqual(
    byId(aMin, "rock-power").chords.map((c) => c.symbol),
    ["A5", "G5", "D5", "A5"]
  );
  assert.deepEqual(
    byId(aMin, "sad-emotional").chords.map((c) => c.symbol),
    ["Am", "F", "Dm", "Em"]
  );
  assert.deepEqual(
    byId(aMin, "rnb-neosoul").chords.map((c) => c.symbol),
    ["Fmaj7", "Em7", "Dm7", "Am7"]
  );
  const aMinSignatures = new Set();
  for (const prog of aMin) {
    assert.equal(prog.hasBorrowedChords, false, `${prog.id} should be diatonic in A Minor`);
    aMinSignatures.add(prog.chords.map((c) => c.symbol).join("-"));
    for (const chord of prog.chords) {
      for (const pitch of chord.pitches) {
        assert.ok(aMinScale.has(pitch % 12), `${prog.id} pitch ${pitch} must stay in A Minor`);
      }
    }
  }
  assert.equal(aMinSignatures.size, 6, "all 6 progressions in A Minor must be distinct");

  // F# Minor (and shorthand "F#m")
  const fsMin = chords.resolveAllProgressionsForKey("F# Minor");
  const fsMinShort = chords.resolveAllProgressionsForKey("F#m");
  const fsScale = instruments.parseMusicalKey("F# Minor").scalePitchClasses;
  assert.deepEqual(
    byId(fsMin, "dark-trap").chords.map((c) => c.symbol),
    ["F#m", "D", "A", "E"]
  );
  assert.deepEqual(
    byId(fsMin, "rock-power").chords.map((c) => c.symbol),
    ["F#5", "E5", "B5", "F#5"]
  );
  assert.deepEqual(
    byId(fsMin, "lofi-chill").chords.map((c) => c.symbol),
    ["Bm7", "E7", "Amaj7", "F#m7"]
  );
  assert.deepEqual(
    byId(fsMinShort, "dark-trap").chords.map((c) => c.symbol),
    ["F#m", "D", "A", "E"]
  );
  for (const prog of fsMin) {
    assert.equal(prog.hasBorrowedChords, false, `${prog.id} should be diatonic in F# Minor`);
    for (const chord of prog.chords) {
      for (const pitch of chord.pitches) {
        assert.ok(fsScale.has(pitch % 12), `${prog.id} pitch ${pitch} must stay in F# Minor`);
      }
    }
  }

  // Null / empty / invalid fallback defaults cleanly to C Major
  for (const input of [null, undefined, "", "NotAKey"]) {
    const fallback = chords.resolveAllProgressionsForKey(input);
    assert.equal(fallback[0].keyLabel, "C Major");
    assert.equal(fallback[0].isDefaultKey, true);
    assert.deepEqual(
      byId(fallback, "pop-anthem").chords.map((c) => c.symbol),
      ["C", "G", "Am", "F"]
    );
  }
});

test("voice-leading keeps all chords across all 24 keys inside C3..C5 (48..72) with smooth transitions", () => {
  const roots = instruments.MUSICAL_KEY_ROOTS;
  for (const root of roots) {
    for (const mode of ["Major", "Minor"]) {
      const resolved = chords.resolveAllProgressionsForKey(`${root} ${mode}`);
      for (const prog of resolved) {
        let centroidDeltaSum = 0;
        let prevCentroid = null;
        for (const chord of prog.chords) {
          assert.ok(chord.pitches.length >= 3, `${prog.id} chord must have >= 3 voices`);
          const minPitch = chord.quality === "power5" ? 45 : 48;
          const maxPitch = chord.quality === "power5" ? 74 : 72;
          for (let i = 0; i < chord.pitches.length; i += 1) {
            const p = chord.pitches[i];
            assert.ok(
              p >= minPitch && p <= maxPitch,
              `${root} ${mode} ${prog.id} ${chord.symbol} pitch ${p} out of expected register (${minPitch}..${maxPitch})`
            );
            if (i > 0) {
              assert.ok(p > chord.pitches[i - 1], "chord pitches must be strictly ascending");
            }
          }

          // Pitch classes match the chord root + quality
          const expectedPCs = new Set(
            QUALITY_INTERVALS[chord.quality].map((iv) => (chord.rootPitchClass + iv) % 12)
          );
          const actualPCs = new Set(chord.pitches.map((p) => p % 12));
          assert.deepEqual(actualPCs, expectedPCs);

          // Power chords preserve root-5th-octave spacing (no awkward inverted 4ths)
          if (chord.quality === "power5") {
            assert.equal(chord.pitches.length, 3);
            assert.equal(chord.pitches[1] - chord.pitches[0], 7);
            assert.equal(chord.pitches[2] - chord.pitches[0], 12);
          }

          const centroid =
            chord.pitches.reduce((acc, p) => acc + p, 0) / chord.pitches.length;
          if (prevCentroid !== null) {
            centroidDeltaSum += Math.abs(centroid - prevCentroid);
          }
          prevCentroid = centroid;
        }

        const avgJump = centroidDeltaSum / 3;
        assert.ok(
          avgJump <= 5.5,
          `${root} ${mode} ${prog.id} average centroid jump ${avgJump.toFixed(2)} too large`
        );
      }
    }
  }
});

test("buildChordProgressionNotes supports sustained, pumping, and strummed styles across extreme BPMs", () => {
  const cMaj = chords.resolveAllProgressionsForKey("C Major");
  const lofi = cMaj.find((p) => p.id === "lofi-chill");
  let seq = 0;
  const createId = () => `n-${++seq}`;

  // Sustained: 1 whole-note chord per bar (4 chords × 4 notes = 16 notes)
  const sustained = chords.buildChordProgressionNotes({
    progression: lofi,
    rhythmStyle: "sustained",
    startBeat: 4,
    bpm: 120,
    createId,
  });
  assert.equal(sustained.length, 16);
  const barStarts = [...new Set(sustained.map((n) => n.startBeat))];
  assert.deepEqual(barStarts, [4, 8, 12, 16]);
  assert.ok(sustained.every((n) => n.durationBeats === 4));

  // Pumping: 4 quarter-note hits per bar (4 chords × 4 hits × 4 notes = 64 notes)
  const pumping = chords.buildChordProgressionNotes({
    progression: lofi,
    rhythmStyle: "pumping",
    startBeat: 0,
    bpm: 120,
    createId,
  });
  assert.equal(pumping.length, 64);
  assert.ok(pumping.every((n) => n.durationBeats === 0.75));
  const beat0Note = pumping.find((n) => n.startBeat === 0);
  const beat1Note = pumping.find((n) => n.startBeat === 1);
  assert.ok(beat0Note.velocity > beat1Note.velocity, "beat 1 should be accented over beat 2");

  // Strummed at 120 BPM: 25ms per voice = 0.05 beats, rising velocity, aligned bar end
  const strummed = chords.buildChordProgressionNotes({
    progression: lofi,
    rhythmStyle: "strummed",
    startBeat: 0,
    bpm: 120,
    createId,
  });
  assert.equal(strummed.length, 16);
  const bar0Voices = strummed.slice(0, 4);
  for (let i = 0; i < 4; i += 1) {
    assert.ok(Math.abs(bar0Voices[i].startBeat - i * 0.05) < 1e-6);
    assert.ok(
      Math.abs(bar0Voices[i].startBeat + bar0Voices[i].durationBeats - 4) < 1e-6
    );
    if (i > 0) {
      assert.ok(bar0Voices[i].velocity > bar0Voices[i - 1].velocity);
    }
  }

  // Extreme BPM clamping (40 BPM and 240 BPM)
  for (const bpm of [40, 240]) {
    const extreme = chords.buildChordProgressionNotes({
      progression: lofi,
      rhythmStyle: "strummed",
      startBeat: 8,
      bpm,
      createId,
    });
    assert.equal(extreme.length, 16);
    for (let bar = 0; bar < 4; bar += 1) {
      const group = extreme.slice(bar * 4, bar * 4 + 4);
      const barStart = 8 + bar * 4;
      for (const note of group) {
        assert.ok(note.startBeat >= barStart && note.startBeat < barStart + 1);
        assert.ok(note.durationBeats >= 0.5);
        assert.ok(Math.abs(note.startBeat + note.durationBeats - (barStart + 4)) < 1e-6);
      }
    }
  }
});

test("resolveChordInsertStartBeat uses Bar 1 when empty and bar-aligned playhead when populated", () => {
  assert.equal(chords.resolveChordInsertStartBeat(0, 11.4), 0);
  assert.equal(chords.resolveChordInsertStartBeat(0, 0), 0);
  assert.equal(chords.resolveChordInsertStartBeat(4, 0), 0);
  assert.equal(chords.resolveChordInsertStartBeat(4, 3.9), 0);
  assert.equal(chords.resolveChordInsertStartBeat(4, 4.0), 4);
  assert.equal(chords.resolveChordInsertStartBeat(4, 5.7), 4);
  assert.equal(chords.resolveChordInsertStartBeat(4, 16.0), 16);
  assert.equal(chords.resolveChordInsertStartBeat(4, -2.5), 0);
});

test("buildChordPreviewEvents produces bounded, deterministic schedules across rhythm styles and BPMs", () => {
  const cMaj = chords.resolveAllProgressionsForKey("C Major");
  const lofi = cMaj.find((p) => p.id === "lofi-chill");

  for (const bpm of [40, 120, 240]) {
    const sustained = chords.buildChordPreviewEvents(lofi.chords, "sustained", bpm);
    assert.ok(sustained.chordSlotMs >= 700 && sustained.chordSlotMs <= 1200);
    assert.equal(sustained.events.length, 16);
    assert.ok(
      sustained.events.every(
        (ev) => ev.timeMs >= 0 && ev.durationMs > 0 && ev.timeMs + ev.durationMs <= sustained.totalDurationMs
      )
    );
  }

  const pumping = chords.buildChordPreviewEvents(lofi.chords, "pumping", 120);
  // 4 chords × 2 preview pulses × 4 voices = 32 events
  assert.equal(pumping.events.length, 32);

  const strummed = chords.buildChordPreviewEvents(lofi.chords, "strummed", 120);
  assert.equal(strummed.events.length, 16);
  const firstChord = strummed.events.filter((ev) => ev.chordIndex === 0);
  assert.equal(firstChord.length, 4);
  for (let i = 1; i < firstChord.length; i += 1) {
    assert.equal(firstChord[i].timeMs - firstChord[i - 1].timeMs, 25);
    assert.ok(firstChord[i].velocity > firstChord[i - 1].velocity);
  }
});

test("handles flat keys (Bb Major, F Major, Eb Minor), all 6 F#m progressions, and non-finite BPM/playhead inputs", () => {
  const byId = (list, id) => list.find((p) => p.id === id);

  // Bb Major (flat spelling)
  const bbMaj = chords.resolveAllProgressionsForKey("Bb Major");
  assert.equal(bbMaj[0].keyLabel, "Bb Major");
  assert.equal(bbMaj[0].isDefaultKey, false);
  assert.deepEqual(
    byId(bbMaj, "pop-anthem").chords.map((c) => c.symbol),
    ["Bb", "F", "Gm", "Eb"]
  );
  assert.deepEqual(
    byId(bbMaj, "lofi-chill").chords.map((c) => c.symbol),
    ["Cm7", "F7", "Bbmaj7", "Gm7"]
  );

  // F Major (flat key without accidental in root name)
  const fMaj = chords.resolveAllProgressionsForKey("F Major");
  assert.deepEqual(
    byId(fMaj, "pop-anthem").chords.map((c) => c.symbol),
    ["F", "C", "Dm", "Bb"]
  );

  // Eb Minor (all 6 diatonic in Eb Minor with flat spelling)
  const ebMin = chords.resolveAllProgressionsForKey("Eb Minor");
  const ebScale = instruments.parseMusicalKey("Eb Minor").scalePitchClasses;
  assert.deepEqual(
    byId(ebMin, "dark-trap").chords.map((c) => c.symbol),
    ["Ebm", "B", "Gb", "Db"]
  );
  for (const prog of ebMin) {
    assert.equal(prog.hasBorrowedChords, false);
    for (const chord of prog.chords) {
      for (const pitch of chord.pitches) {
        assert.ok(ebScale.has(pitch % 12));
      }
    }
  }

  // Shorthand "F#m" matches "F# Minor" across all 6 progressions
  const fsFull = chords.resolveAllProgressionsForKey("F# Minor");
  const fsShort = chords.resolveAllProgressionsForKey("F#m");
  assert.deepEqual(
    fsShort.map((p) => p.chords.map((c) => c.symbol)),
    fsFull.map((p) => p.chords.map((c) => c.symbol))
  );

  // Non-finite / out-of-range BPM & playhead inputs stay safe and finite
  assert.equal(chords.resolveChordInsertStartBeat(4, Number.NaN), 0);
  assert.equal(chords.resolveChordInsertStartBeat(4, Number.POSITIVE_INFINITY), 0);
  for (const badBpm of [Number.NaN, 0, -50, 500]) {
    let seq = 0;
    const notes = chords.buildChordProgressionNotes({
      progression: byId(bbMaj, "lofi-chill"),
      rhythmStyle: "strummed",
      startBeat: Number.NaN,
      bpm: badBpm,
      createId: () => `bad-${++seq}`,
    });
    assert.equal(notes.length, 16);
    assert.ok(
      notes.every(
        (n) =>
          Number.isFinite(n.startBeat) &&
          n.startBeat >= 0 &&
          Number.isFinite(n.durationBeats) &&
          n.durationBeats >= 0.5
      )
    );
    const preview = chords.buildChordPreviewEvents(
      byId(bbMaj, "lofi-chill").chords,
      "strummed",
      badBpm
    );
    assert.ok(preview.chordSlotMs >= 700 && preview.chordSlotMs <= 1200);
  }
});

test("createChordPreviewController stops synchronously before a new piano-key noteOn and leaves zero stuck voices", () => {
  const cMaj = chords.resolveAllProgressionsForKey("C Major");
  const pop = cMaj.find((p) => p.id === "pop-anthem");
  const firstPitch = pop.chords[0].pitches[0];

  // Deterministic virtual clock
  let now = 0;
  let nextTimerId = 1;
  const timers = new Map();
  const log = [];
  const highlights = [];

  const scheduler = {
    setTimeout: (fn, delayMs) => {
      const id = nextTimerId++;
      timers.set(id, { at: now + delayMs, fn });
      return id;
    },
    clearTimeout: (id) => {
      timers.delete(id);
    },
  };
  const advanceTo = (targetMs) => {
    while (true) {
      let earliestId = null;
      let earliestAt = Infinity;
      for (const [id, entry] of timers.entries()) {
        if (entry.at <= targetMs && entry.at < earliestAt) {
          earliestAt = entry.at;
          earliestId = id;
        }
      }
      if (earliestId === null) break;
      const entry = timers.get(earliestId);
      timers.delete(earliestId);
      now = entry.at;
      entry.fn();
    }
    now = targetMs;
  };

  const controller = chords.createChordPreviewController({
    noteOn: (ch, pitch, vel) => log.push({ type: "on", ch, pitch, vel, at: now }),
    noteOff: (ch, pitch) => log.push({ type: "off", ch, pitch, at: now }),
    onStateChange: (st) => highlights.push(st),
    setTimeout: scheduler.setTimeout,
    clearTimeout: scheduler.clearTimeout,
  });

  // Start strummed preview on channel 0
  controller.start({
    progression: pop,
    rhythmStyle: "strummed",
    bpm: 120,
    channel: 0,
    program: 0,
    bank: 0,
  });
  assert.equal(controller.isActive(), true);

  // Advance 10ms so voice 0 (firstPitch) is sounding, voices 1..2 still pending
  advanceTo(10);
  assert.ok(log.some((e) => e.type === "on" && e.pitch === firstPitch));

  // Synchronous stop BEFORE user clicks piano key with the same pitch
  controller.stop();
  assert.equal(controller.isActive(), false);
  const logCountAfterStop = log.length;
  // Every sounding pitch was turned off synchronously
  assert.equal(log[logCountAfterStop - 1].type, "off");
  assert.equal(log[logCountAfterStop - 1].pitch, firstPitch);

  // User strikes the same pitch immediately after stop()
  log.push({ type: "user-on", ch: 0, pitch: firstPitch, at: now });

  // Advance well past original 4-bar preview end: ZERO stale timers or noteOffs may fire
  advanceTo(10_000);
  assert.equal(log.length, logCountAfterStop + 1);
  assert.equal(timers.size, 0);
  assert.equal(highlights[highlights.length - 1], null);
});

test("ChordPaletteDrawer avoids nested interactive buttons inside role=button and accepts trackId + imperative stopPreview", async () => {
  const fs = await import("node:fs");
  const drawerSrc = fs.readFileSync(
    path.resolve("src/components/Dock/PianoRoll/ChordPaletteDrawer.tsx"),
    "utf8"
  );
  assert.equal(
    drawerSrc.includes('role="button"'),
    false,
    "ChordPaletteDrawer must not nest <button> elements inside a div[role=button]"
  );
  assert.ok(
    drawerSrc.includes("trackId: string"),
    "ChordPaletteDrawerProps must accept trackId so switching tracks sharing a channel stops preview"
  );
  assert.ok(
    drawerSrc.includes("useImperativeHandle"),
    "ChordPaletteDrawer must expose synchronous stopPreview via useImperativeHandle"
  );
});
