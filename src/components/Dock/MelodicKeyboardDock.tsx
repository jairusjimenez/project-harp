import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { ChevronLeft, ChevronRight, Layers, Music2, Sparkles } from "lucide-react";
import { audioApi } from "../../lib/audioApi";
import {
  buildChordNotes,
  getInstrumentById,
  MELODIC_KEYS,
  midiToNoteName,
  parseMusicalKey,
  type MelodicKeyDef,
} from "../../lib/instruments";
import {
  formatKeybind,
  formatKeycapShort,
  matchesKeybind,
  melodicKeyActionId,
} from "../../lib/keybinds";
import { shouldIgnoreStudioShortcut } from "../../lib/keyboardGuards";
import { playbackClock } from "../../lib/playbackClock";
import { useDawStore } from "../../store/useDawStore";
import { useKeybindStore } from "../../store/useKeybindStore";
import type { ChordMode, Track } from "../../types/daw";

interface MelodicKeyboardDockProps {
  track: Track;
}

interface ActiveTrigger {
  notes: number[];
  strumTimers: number[];
  recordedStartBeat: number | null;
}

const CHORD_MODES: Array<{ id: ChordMode; label: string }> = [
  { id: "auto", label: "Auto" },
  { id: "major", label: "Major" },
  { id: "minor", label: "Minor" },
];

export function MelodicKeyboardDock({ track }: MelodicKeyboardDockProps) {
  const setTrackDockOptions = useDawStore((s) => s.setTrackDockOptions);
  const recordNotes = useDawStore((s) => s.recordNotes);
  const musicalKey = useDawStore((s) => s.musicalKey);
  const highlightScaleKeys = useDawStore((s) => s.highlightScaleKeys);
  const toggleHighlightScaleKeys = useDawStore((s) => s.toggleHighlightScaleKeys);
  const bindings = useKeybindStore((s) => s.bindings);

  const parsedKey = useMemo(() => parseMusicalKey(musicalKey), [musicalKey]);
  const scaleHighlightActive = Boolean(parsedKey && highlightScaleKeys);

  const instrument = getInstrumentById(track.instrumentId);
  const baseMidi = (track.octave + 1) * 12; // C4 = 60 when octave = 4

  // Reference count per MIDI pitch so overlapping chords never cut off shared notes
  const noteRefCounts = useRef<Map<number, number>>(new Map());
  const activeTriggers = useRef<Map<string, ActiveTrigger>>(new Map());
  const [litNotes, setLitNotes] = useState<Set<number>>(() => new Set());

  const syncLitNotes = useCallback(() => {
    const active = new Set<number>();
    for (const [midi, count] of noteRefCounts.current.entries()) {
      if (count > 0) active.add(midi);
    }
    setLitNotes(active);
  }, []);

  const releaseAllTriggers = useCallback(() => {
    for (const [, trig] of activeTriggers.current.entries()) {
      for (const timerId of trig.strumTimers) {
        window.clearTimeout(timerId);
      }
      for (const midi of trig.notes) {
        audioApi.noteOff(track.midiChannel, midi);
      }
    }
    activeTriggers.current.clear();
    noteRefCounts.current.clear();
    setLitNotes(new Set());
  }, [track.midiChannel]);

  const startTrigger = useCallback(
    (triggerId: string, rootMidi: number) => {
      if (activeTriggers.current.has(triggerId)) return;

      const notes = track.oneKeyChords
        ? buildChordNotes(rootMidi, track.chordMode)
        : [rootMidi];
      const vel = 106;

      const strumTimers: number[] = [];
      const shouldStrum = track.strumEnabled && notes.length > 1;

      notes.forEach((midi, idx) => {
        const prevCount = noteRefCounts.current.get(midi) ?? 0;
        noteRefCounts.current.set(midi, prevCount + 1);

        if (shouldStrum && idx > 0) {
          const tId = window.setTimeout(() => {
            audioApi.noteOn(
              track.midiChannel,
              midi,
              Math.max(24, vel - idx * 4),
              instrument.program,
              false,
              instrument.bank
            );
          }, idx * 20);
          strumTimers.push(tId);
        } else {
          audioApi.noteOn(
            track.midiChannel,
            midi,
            vel,
            instrument.program,
            false,
            instrument.bank
          );
        }
      });

      const { isRecording, isPlaying } = useDawStore.getState();
      const recordedStartBeat =
        isRecording && isPlaying ? playbackClock.getBeat() : null;

      activeTriggers.current.set(triggerId, {
        notes,
        strumTimers,
        recordedStartBeat,
      });
      syncLitNotes();
    },
    [
      instrument.bank,
      instrument.program,
      syncLitNotes,
      track.chordMode,
      track.midiChannel,
      track.oneKeyChords,
      track.strumEnabled,
    ]
  );

  const stopTrigger = useCallback(
    (triggerId: string) => {
      const trig = activeTriggers.current.get(triggerId);
      if (!trig) return;
      activeTriggers.current.delete(triggerId);

      for (const timerId of trig.strumTimers) {
        window.clearTimeout(timerId);
      }

      for (const midi of trig.notes) {
        const nextCount = (noteRefCounts.current.get(midi) ?? 1) - 1;
        if (nextCount <= 0) {
          noteRefCounts.current.delete(midi);
          audioApi.noteOff(track.midiChannel, midi);
        } else {
          noteRefCounts.current.set(midi, nextCount);
        }
      }

      if (trig.recordedStartBeat !== null) {
        const endBeat = playbackClock.getBeat();
        const durationBeats = Math.max(0.25, endBeat - trig.recordedStartBeat);
        recordNotes(
          track.id,
          trig.notes.map((midi) => ({
            pitch: midi,
            startBeat: trig.recordedStartBeat!,
            durationBeats,
            velocity: 106,
            label: midiToNoteName(midi),
          }))
        );
      }

      syncLitNotes();
    },
    [recordNotes, syncLitNotes, track.id, track.midiChannel]
  );

  // Release any held notes when switching tracks, instruments, or octaves
  useEffect(() => {
    return () => {
      releaseAllTriggers();
    };
  }, [releaseAllTriggers, track.id, track.octave, track.instrumentId]);

  // Global QWERTY input driven dynamically by useKeybindStore
  useEffect(() => {
    const codeToOffset = new Map<string, number>();
    for (const def of MELODIC_KEYS) {
      const b = bindings[melodicKeyActionId(def.semitoneOffset)];
      if (b?.code) {
        codeToOffset.set(b.code, def.semitoneOffset);
      }
    }

    const onKeyDown = (e: KeyboardEvent) => {
      if (e.defaultPrevented || e.repeat) return;
      if (shouldIgnoreStudioShortcut(e.target)) return;

      if (matchesKeybind(e, bindings.octaveDown)) {
        e.preventDefault();
        releaseAllTriggers();
        setTrackDockOptions(track.id, { octave: track.octave - 1 });
        return;
      }
      if (matchesKeybind(e, bindings.octaveUp)) {
        e.preventDefault();
        releaseAllTriggers();
        setTrackDockOptions(track.id, { octave: track.octave + 1 });
        return;
      }
      if (matchesKeybind(e, bindings.toggleOneKeyChords)) {
        e.preventDefault();
        setTrackDockOptions(track.id, { oneKeyChords: !track.oneKeyChords });
        return;
      }

      if (e.ctrlKey || e.metaKey || e.altKey || e.shiftKey) return;

      const offset = codeToOffset.get(e.code);
      if (offset !== undefined) {
        e.preventDefault();
        startTrigger(`kbd:${e.code}`, baseMidi + offset);
      }
    };

    const onKeyUp = (e: KeyboardEvent) => {
      if (codeToOffset.has(e.code)) {
        stopTrigger(`kbd:${e.code}`);
      }
    };

    const onBlur = () => releaseAllTriggers();
    const onVisibilityChange = () => {
      if (document.hidden) releaseAllTriggers();
    };

    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("keyup", onKeyUp);
    window.addEventListener("blur", onBlur);
    document.addEventListener("visibilitychange", onVisibilityChange);
    return () => {
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("keyup", onKeyUp);
      window.removeEventListener("blur", onBlur);
      document.removeEventListener("visibilitychange", onVisibilityChange);
      releaseAllTriggers();
    };
  }, [
    baseMidi,
    bindings,
    releaseAllTriggers,
    setTrackDockOptions,
    startTrigger,
    stopTrigger,
    track.id,
    track.octave,
    track.oneKeyChords,
  ]);

  const whiteKeys = useMemo(
    () => MELODIC_KEYS.filter((k) => !k.isBlack),
    []
  );

  const blackKeysPositioned = useMemo(() => {
    const result: Array<{ key: MelodicKeyDef; whiteIndexBefore: number }> = [];
    let whites = 0;
    for (const k of MELODIC_KEYS) {
      if (!k.isBlack) {
        whites += 1;
      } else {
        result.push({ key: k, whiteIndexBefore: whites });
      }
    }
    return result;
  }, []);

  const accent = track.color;
  const whiteCount = whiteKeys.length;

  return (
    <div className="h-full w-full max-w-5xl mx-auto flex flex-col gap-2">
      {/* Beginner Playing Helpers Bar: Octave, Strum, 1-Key Chords */}
      <div className="flex flex-wrap items-center justify-between gap-2 shrink-0">
        <div className="flex items-center gap-2">
          {/* Octave Shift ([ / ]) */}
          <div className="h-8 pointer-coarse:h-10 flex items-center bg-[#121418] border border-[#2E3442] rounded-lg px-1 gap-1">
            <button
              type="button"
              onClick={() => {
                releaseAllTriggers();
                setTrackDockOptions(track.id, { octave: track.octave - 1 });
              }}
              disabled={track.octave <= 2}
              title={`Shift octave down (${formatKeybind(bindings.octaveDown)})`}
              aria-label="Octave down"
              className="h-7 w-7 pointer-coarse:h-9 pointer-coarse:w-9 rounded flex items-center justify-center text-[#9BA5B8] hover:text-white hover:bg-[#232732] disabled:opacity-35 cursor-pointer"
            >
              <ChevronLeft className="w-3.5 h-3.5" />
            </button>
            <span className="text-[11px] font-semibold tabular-nums text-[#F1F4F9] px-1">
              Octave C{track.octave}
            </span>
            <button
              type="button"
              onClick={() => {
                releaseAllTriggers();
                setTrackDockOptions(track.id, { octave: track.octave + 1 });
              }}
              disabled={track.octave >= 6}
              title={`Shift octave up (${formatKeybind(bindings.octaveUp)})`}
              aria-label="Octave up"
              className="h-7 w-7 pointer-coarse:h-9 pointer-coarse:w-9 rounded flex items-center justify-center text-[#9BA5B8] hover:text-white hover:bg-[#232732] disabled:opacity-35 cursor-pointer"
            >
              <ChevronRight className="w-3.5 h-3.5" />
            </button>
            <kbd className="text-[9px] text-[#8F99AB] pr-1 hidden sm:inline">
              {formatKeycapShort(bindings.octaveDown)}{" "}
              {formatKeycapShort(bindings.octaveUp)}
            </kbd>
          </div>

          {/* Strum Toggle (~20ms chord stagger) */}
          <button
            type="button"
            onClick={() =>
              setTrackDockOptions(track.id, {
                strumEnabled: !track.strumEnabled,
              })
            }
            aria-pressed={track.strumEnabled}
            title="Stagger chord notes by 20ms so chords sound strummed like a guitar"
            className={`h-8 pointer-coarse:h-10 px-2.5 rounded-lg border text-[11px] font-medium flex items-center gap-1.5 transition-colors cursor-pointer ${
              track.strumEnabled
                ? "bg-[#34D399]/15 border-[#34D399]/50 text-[#6EE7B7]"
                : "bg-[#121418] border-[#2E3442] text-[#8F99AB] hover:text-[#F1F4F9]"
            }`}
          >
            <Sparkles className="w-3 h-3" />
            <span>Strum</span>
          </button>

          {/* 1-Key Chords Toggle */}
          <button
            type="button"
            onClick={() =>
              setTrackDockOptions(track.id, {
                oneKeyChords: !track.oneKeyChords,
              })
            }
            aria-pressed={track.oneKeyChords}
            title={`Press any single key to play a full 3-note triad chord (${formatKeybind(bindings.toggleOneKeyChords)})`}
            className={`h-8 pointer-coarse:h-10 px-2.5 rounded-lg border text-[11px] font-medium flex items-center gap-1.5 transition-colors cursor-pointer ${
              track.oneKeyChords
                ? "bg-[#38BDF8]/15 border-[#38BDF8]/50 text-[#7DD3FC]"
                : "bg-[#121418] border-[#2E3442] text-[#8F99AB] hover:text-[#F1F4F9]"
            }`}
          >
            <Layers className="w-3 h-3" />
            <span>1-Key Chords</span>
          </button>

          {track.oneKeyChords && (
            <div
              role="group"
              aria-label="Chord quality"
              className="h-8 pointer-coarse:h-10 flex items-center bg-[#121418] border border-[#2E3442] rounded-lg p-0.5 gap-0.5"
            >
              {CHORD_MODES.map((m) => (
                <button
                  key={m.id}
                  type="button"
                  onClick={() =>
                    setTrackDockOptions(track.id, { chordMode: m.id })
                  }
                  className={`h-7 pointer-coarse:h-9 px-2.5 rounded text-[10px] font-semibold transition-colors cursor-pointer ${
                    track.chordMode === m.id
                      ? "bg-[#2E3442] text-[#F1F4F9]"
                      : "text-[#8F99AB] hover:text-[#F1F4F9]"
                  }`}
                >
                  {m.label}
                </button>
              ))}
            </div>
          )}

          {/* Highlight Scale Keys Toggle */}
          <button
            type="button"
            onClick={toggleHighlightScaleKeys}
            aria-pressed={highlightScaleKeys}
            title={
              parsedKey
                ? `Softly highlight keys in ${parsedKey.label} so you can jam in key`
                : "Set or import a song to detect a Musical Key, then highlight scale keys"
            }
            className={`h-8 pointer-coarse:h-10 px-2.5 rounded-lg border text-[11px] font-medium flex items-center gap-1.5 transition-colors cursor-pointer ${
              scaleHighlightActive
                ? "bg-[#A78BFA]/15 border-[#A78BFA]/50 text-[#DDD6FE]"
                : highlightScaleKeys
                  ? "bg-[#121418] border-[#3B3552] text-[#A59EC4] hover:text-[#F1F4F9]"
                  : "bg-[#121418] border-[#2E3442] text-[#8F99AB] hover:text-[#F1F4F9]"
            }`}
          >
            <Music2 className="w-3 h-3" />
            <span>Highlight Scale Keys</span>
            {parsedKey && (
              <span className="hidden sm:inline text-[10px] px-1.5 py-0.5 rounded bg-[#A78BFA]/20 text-[#E9D5FF] font-semibold">
                {parsedKey.label}
              </span>
            )}
          </button>
        </div>

        <span className="text-[11px] text-[#8F99AB] hidden lg:inline">
          Hold keys to sustain • Chords: {formatKeycapShort(bindings.toggleOneKeyChords)} • Customize in Settings → Keybinds
        </span>
      </div>

      {/* 1.5-Octave Playable Keyboard (horizontally scrollable on narrow mobile screens) */}
      <div className="flex-1 min-h-[126px] w-full overflow-x-auto">
        <div className="relative h-full min-w-[560px] w-full flex rounded-xl overflow-hidden border border-[#2E3442] bg-[#121418] p-1 gap-1">
          {whiteKeys.map((k) => {
            const midi = baseMidi + k.semitoneOffset;
            const pitchClass = ((midi % 12) + 12) % 12;
            const active = litNotes.has(midi);
            const inScale = Boolean(
              scaleHighlightActive && parsedKey?.scalePitchClasses.has(pitchClass)
            );
            const isRoot = Boolean(
              scaleHighlightActive && parsedKey?.rootPitchClass === pitchClass
            );
            const noteLabel = midiToNoteName(midi);
            const triggerKey = `ptr:${midi}`;

            const whiteBg = active
              ? accent
              : isRoot
                ? "#EDE9FE"
                : inScale
                  ? "#F3F0FF"
                  : scaleHighlightActive
                    ? "#D4DAE4"
                    : "#E5EAF2";

            return (
              <button
                key={k.semitoneOffset}
                type="button"
                data-active={active}
                data-in-scale={inScale}
                onPointerDown={(e) => {
                  e.preventDefault();
                  startTrigger(triggerKey, midi);
                }}
                onPointerUp={() => stopTrigger(triggerKey)}
                onPointerLeave={() => stopTrigger(triggerKey)}
                onPointerCancel={() => stopTrigger(triggerKey)}
                style={{
                  backgroundColor: whiteBg,
                  color: active ? "#0B1117" : "#1D2430",
                  boxShadow:
                    !active && isRoot
                      ? "inset 0 -3px 0 #8B5CF6"
                      : !active && inScale
                        ? "inset 0 -2px 0 rgba(139, 92, 246, 0.45)"
                        : undefined,
                }}
                className="pad-surface-scroll-x relative flex-1 h-full rounded-b-lg rounded-t-xs flex flex-col justify-end items-center pb-2 gap-1 cursor-pointer shadow-sm"
              >
                {inScale && !active && (
                  <span
                    aria-hidden="true"
                    title={isRoot ? `${parsedKey?.label} root note` : `In ${parsedKey?.label} scale`}
                    className={`mb-auto mt-2 rounded-full ${
                      isRoot
                        ? "w-2.5 h-2.5 bg-[#7C3AED] ring-2 ring-[#C4B5FD]"
                        : "w-1.5 h-1.5 bg-[#8B5CF6]/70"
                    }`}
                  />
                )}
                <span className="text-[11px] font-semibold leading-none">
                  {noteLabel}
                </span>
                <kbd
                  className={`px-1.5 py-0.5 rounded text-[10px] font-bold leading-none ${
                    active
                      ? "bg-black/20 text-[#0B1117]"
                      : "bg-[#121418]/12 text-[#3B4454]"
                  }`}
                >
                  {formatKeycapShort(bindings[melodicKeyActionId(k.semitoneOffset)])}
                </kbd>
              </button>
            );
          })}

          {blackKeysPositioned.map(({ key: k, whiteIndexBefore }) => {
            const midi = baseMidi + k.semitoneOffset;
            const pitchClass = ((midi % 12) + 12) % 12;
            const active = litNotes.has(midi);
            const inScale = Boolean(
              scaleHighlightActive && parsedKey?.scalePitchClasses.has(pitchClass)
            );
            const isRoot = Boolean(
              scaleHighlightActive && parsedKey?.rootPitchClass === pitchClass
            );
            const noteLabel = midiToNoteName(midi).replace(/\d+$/, "");
            const leftPercent = (whiteIndexBefore / whiteCount) * 100;
            const widthPercent = (0.64 / whiteCount) * 100;
            const triggerKey = `ptr:${midi}`;

            const blackBg = active
              ? accent
              : isRoot
                ? "#3B276B"
                : inScale
                  ? "#282042"
                  : "#181C24";

            const blackBorder = active
              ? "#FFFFFF"
              : isRoot
                ? "#C4B5FD"
                : inScale
                  ? "#7C3AED"
                  : "#0D0F14";

            return (
              <button
                key={k.semitoneOffset}
                type="button"
                data-active={active}
                data-in-scale={inScale}
                onPointerDown={(e) => {
                  e.preventDefault();
                  e.stopPropagation();
                  startTrigger(triggerKey, midi);
                }}
                onPointerUp={(e) => {
                  e.stopPropagation();
                  stopTrigger(triggerKey);
                }}
                onPointerLeave={() => stopTrigger(triggerKey)}
                onPointerCancel={() => stopTrigger(triggerKey)}
                style={{
                  left: `calc(${leftPercent}% - ${widthPercent / 2}%)`,
                  width: `${widthPercent}%`,
                  backgroundColor: blackBg,
                  borderColor: blackBorder,
                }}
                className="pad-surface-scroll-x absolute top-1 h-[60%] z-10 rounded-b-md border flex flex-col justify-end items-center pb-1.5 gap-0.5 cursor-pointer shadow-lg"
              >
                {inScale && !active && (
                  <span
                    aria-hidden="true"
                    className={`mb-auto mt-1.5 rounded-full ${
                      isRoot
                        ? "w-2 h-2 bg-[#DDD6FE]"
                        : "w-1.5 h-1.5 bg-[#A78BFA]/85"
                    }`}
                  />
                )}
                <span
                  className={`text-[9px] font-semibold leading-none ${
                    active ? "text-[#0B1117]/80" : inScale ? "text-[#DDD6FE]" : "text-[#8F99AB]"
                  }`}
                >
                  {noteLabel}
                </span>
                <kbd
                  className={`text-[10px] font-bold leading-none ${
                    active ? "text-[#0B1117]" : "text-[#C9D1DF]"
                  }`}
                >
                  {formatKeycapShort(bindings[melodicKeyActionId(k.semitoneOffset)])}
                </kbd>
              </button>
            );
          })}
        </div>
      </div>
    </div>
  );
}
