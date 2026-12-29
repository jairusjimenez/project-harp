import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Music2, Play, Plus, Square, X } from "lucide-react";
import { audioApi } from "../../../lib/audioApi";
import {
  buildChordPreviewEvents,
  CHORD_RHYTHM_OPTIONS,
  resolveAllProgressionsForKey,
  type ChordRhythmStyle,
  type ResolvedProgression,
} from "../../../lib/chordProgressions";
import type { InstrumentDef } from "../../../lib/instruments";

export interface ChordPaletteDrawerProps {
  musicalKey: string | null;
  bpm: number;
  midiChannel: number;
  instrument: InstrumentDef;
  isPlaying: boolean;
  rhythmStyle: ChordRhythmStyle;
  onChangeRhythmStyle: (style: ChordRhythmStyle) => void;
  onInsertProgression: (
    progression: ResolvedProgression,
    rhythmStyle: ChordRhythmStyle
  ) => void;
  onClose: () => void;
  stopPreviewSignal: number;
  onPreviewActiveChange?: (active: boolean) => void;
}

interface PlayingPreviewState {
  progressionId: string;
  chordIndex: number;
}

export function ChordPaletteDrawer({
  musicalKey,
  bpm,
  midiChannel,
  instrument,
  isPlaying,
  rhythmStyle,
  onChangeRhythmStyle,
  onInsertProgression,
  onClose,
  stopPreviewSignal,
  onPreviewActiveChange,
}: ChordPaletteDrawerProps) {
  const progressions = useMemo(
    () => resolveAllProgressionsForKey(musicalKey),
    [musicalKey]
  );
  const activeKeyLabel = progressions[0]?.keyLabel ?? "C Major";
  const isDefaultKey = progressions[0]?.isDefaultKey ?? true;

  const [playingState, setPlayingState] = useState<PlayingPreviewState | null>(
    null
  );

  const timersRef = useRef<number[]>([]);
  const activeVoicesRef = useRef<
    Map<string, { channel: number; pitch: number; token: number }>
  >(new Map());
  const previewGenerationRef = useRef(0);
  const voiceTokenRef = useRef(0);
  const onPreviewActiveChangeRef = useRef(onPreviewActiveChange);
  onPreviewActiveChangeRef.current = onPreviewActiveChange;

  const stopPreview = useCallback(() => {
    previewGenerationRef.current += 1;
    for (const id of timersRef.current) {
      window.clearTimeout(id);
    }
    timersRef.current = [];
    for (const voice of activeVoicesRef.current.values()) {
      audioApi.noteOff(voice.channel, voice.pitch);
    }
    activeVoicesRef.current.clear();
    setPlayingState(null);
    onPreviewActiveChangeRef.current?.(false);
  }, []);

  // Stop audition whenever playback starts, key/style/track changes, window blurs,
  // parent signals stop, or drawer unmounts.
  useEffect(() => {
    if (isPlaying) {
      stopPreview();
    }
  }, [isPlaying, stopPreview]);

  useEffect(() => {
    stopPreview();
  }, [musicalKey, rhythmStyle, midiChannel, instrument.id, stopPreviewSignal, stopPreview]);

  useEffect(() => {
    window.addEventListener("blur", stopPreview);
    return () => {
      window.removeEventListener("blur", stopPreview);
      stopPreview();
    };
  }, [stopPreview]);

  const startPreview = useCallback(
    (progression: ResolvedProgression) => {
      // Toggle off if clicking the currently auditioning progression
      if (playingState?.progressionId === progression.id) {
        stopPreview();
        return;
      }

      stopPreview();
      const generation = previewGenerationRef.current;
      const schedule = buildChordPreviewEvents(
        progression.chords,
        rhythmStyle,
        bpm
      );
      if (schedule.events.length === 0) return;

      const channel = midiChannel;
      const program = instrument.program;
      const bank = instrument.bank;

      setPlayingState({ progressionId: progression.id, chordIndex: 0 });
      onPreviewActiveChangeRef.current?.(true);

      // Schedule chord highlight steps
      for (let idx = 1; idx < progression.chords.length; idx += 1) {
        const highlightTimer = window.setTimeout(() => {
          if (previewGenerationRef.current !== generation) return;
          setPlayingState({ progressionId: progression.id, chordIndex: idx });
        }, idx * schedule.chordSlotMs);
        timersRef.current.push(highlightTimer);
      }

      // Schedule note-on / note-off pairs with per-pitch token ownership so
      // overlapping repeated pitches never prematurely silence a fresh strike.
      for (const ev of schedule.events) {
        const onTimer = window.setTimeout(() => {
          if (previewGenerationRef.current !== generation) return;
          const voiceKey = `${channel}:${ev.pitch}`;
          const existing = activeVoicesRef.current.get(voiceKey);
          if (existing) {
            audioApi.noteOff(existing.channel, existing.pitch);
          }
          voiceTokenRef.current += 1;
          const token = voiceTokenRef.current;
          activeVoicesRef.current.set(voiceKey, {
            channel,
            pitch: ev.pitch,
            token,
          });
          audioApi.noteOn(channel, ev.pitch, ev.velocity, program, false, bank);

          const offTimer = window.setTimeout(() => {
            if (previewGenerationRef.current !== generation) return;
            const current = activeVoicesRef.current.get(voiceKey);
            if (current && current.token === token) {
              activeVoicesRef.current.delete(voiceKey);
              audioApi.noteOff(channel, ev.pitch);
            }
          }, ev.durationMs);
          timersRef.current.push(offTimer);
        }, ev.timeMs);
        timersRef.current.push(onTimer);
      }

      const endTimer = window.setTimeout(() => {
        if (previewGenerationRef.current !== generation) return;
        stopPreview();
      }, schedule.totalDurationMs + 40);
      timersRef.current.push(endTimer);
    },
    [
      playingState?.progressionId,
      stopPreview,
      rhythmStyle,
      bpm,
      midiChannel,
      instrument.program,
      instrument.bank,
    ]
  );

  const handleInsert = (
    e: React.MouseEvent,
    progression: ResolvedProgression
  ) => {
    e.stopPropagation();
    stopPreview();
    onInsertProgression(progression, rhythmStyle);
  };

  return (
    <aside
      aria-label="Chord Progression Palette"
      className="w-[276px] sm:w-[296px] max-w-[46vw] shrink-0 border-l border-[#2E3442] bg-[#161920] flex flex-col overflow-hidden select-none"
    >
      {/* Header */}
      <div className="px-2.5 py-2 border-b border-[#2E3442] bg-[#1A1E26] flex items-center justify-between gap-2 shrink-0">
        <div className="flex items-center gap-1.5 min-w-0">
          <Music2 className="w-3.5 h-3.5 text-amber-400 shrink-0" />
          <span className="text-[11px] font-semibold text-[#F1F4F9] truncate">
            Chord Palette
          </span>
          <span
            title={
              isDefaultKey
                ? "No project key set yet — defaulting to C Major. Change key in the Top Transport Bar anytime."
                : `Transposed automatically to ${activeKeyLabel}`
            }
            className="px-1.5 py-0.5 rounded bg-violet-500/15 border border-violet-400/35 text-[10px] font-mono font-medium text-violet-200 shrink-0"
          >
            {activeKeyLabel}
            {isDefaultKey ? " *" : ""}
          </span>
        </div>
        <button
          type="button"
          onClick={() => {
            stopPreview();
            onClose();
          }}
          title="Close Chord Palette"
          aria-label="Close Chord Palette"
          className="p-0.5 rounded text-[#8E97A8] hover:text-[#F1F4F9] hover:bg-[#232834] cursor-pointer transition-colors"
        >
          <X className="w-3.5 h-3.5" />
        </button>
      </div>

      {/* 3-Way Rhythm Style Toggle */}
      <div className="px-2.5 py-2 border-b border-[#2E3442] bg-[#14171E] shrink-0">
        <div
          className="grid grid-cols-3 gap-1 p-0.5 rounded bg-[#0F1218] border border-[#262C39]"
          role="group"
          aria-label="Chord rhythm style"
        >
          {CHORD_RHYTHM_OPTIONS.map((opt) => {
            const active = rhythmStyle === opt.id;
            return (
              <button
                key={opt.id}
                type="button"
                onClick={() => onChangeRhythmStyle(opt.id)}
                aria-pressed={active}
                title={opt.description}
                className={`py-1 px-1.5 rounded text-[10px] font-semibold transition-colors cursor-pointer ${
                  active
                    ? "bg-amber-500/20 text-amber-200 border border-amber-400/45"
                    : "text-[#8E97A8] hover:text-[#F1F4F9] border border-transparent"
                }`}
              >
                {opt.shortLabel}
              </button>
            );
          })}
        </div>
      </div>

      {/* 6 Starter Progression Cards */}
      <div className="flex-1 overflow-y-auto p-2 space-y-2">
        {progressions.map((prog) => {
          const isCardPlaying = playingState?.progressionId === prog.id;
          return (
            <div
              key={prog.id}
              onClick={() => startPreview(prog)}
              role="button"
              tabIndex={0}
              onKeyDown={(e) => {
                if (e.key === "Enter" || e.key === " ") {
                  e.preventDefault();
                  startPreview(prog);
                }
              }}
              aria-label={`${prog.name}: ${prog.chords.map((c) => c.symbol).join(", ")}. Click to preview.`}
              className={`rounded-lg border p-2 transition-colors cursor-pointer ${
                isCardPlaying
                  ? "bg-[#1F2430] border-amber-400/60 shadow-[0_0_0_1px_rgba(251,191,36,0.2)]"
                  : "bg-[#1B1F27] border-[#2B3140] hover:border-[#3D465B] hover:bg-[#1E232D]"
              }`}
            >
              {/* Card Title Row */}
              <div className="flex items-start justify-between gap-1.5 mb-1">
                <div className="min-w-0">
                  <div className="flex items-center gap-1.5">
                    <span className="text-[11px] font-semibold text-[#F1F4F9] truncate">
                      {prog.name}
                    </span>
                    {prog.hasBorrowedChords && (
                      <span
                        title="Includes borrowed modal/parallel chord color outside the strict major diatonic scale"
                        className="px-1 py-0 rounded bg-[#252B38] text-[9px] font-mono text-[#9AA3B5] shrink-0"
                      >
                        Modal
                      </span>
                    )}
                  </div>
                  <div className="text-[10px] font-mono text-[#7E8799] truncate">
                    {prog.romanLabel}
                  </div>
                </div>

                {/* Play/Stop + Insert Actions */}
                <div className="flex items-center gap-1 shrink-0">
                  <button
                    type="button"
                    onClick={(e) => {
                      e.stopPropagation();
                      startPreview(prog);
                    }}
                    title={
                      isCardPlaying
                        ? "Stop chord preview"
                        : `Preview ${prog.name} on ${instrument.name}`
                    }
                    aria-label={
                      isCardPlaying
                        ? `Stop previewing ${prog.name}`
                        : `Preview ${prog.name}`
                    }
                    className={`w-6 h-6 rounded flex items-center justify-center border transition-colors cursor-pointer ${
                      isCardPlaying
                        ? "bg-amber-500/25 border-amber-400/55 text-amber-200"
                        : "bg-[#14171E] border-[#2E3442] text-[#9AA3B5] hover:text-[#F1F4F9] hover:border-[#424C63]"
                    }`}
                  >
                    {isCardPlaying ? (
                      <Square className="w-2.5 h-2.5 fill-current" />
                    ) : (
                      <Play className="w-2.5 h-2.5 fill-current ml-0.5" />
                    )}
                  </button>

                  <button
                    type="button"
                    onClick={(e) => handleInsert(e, prog)}
                    title={`Insert 4-bar ${prog.name} progression into the Piano Roll`}
                    className="h-6 px-2 rounded bg-sky-500/15 hover:bg-sky-500/25 border border-sky-400/40 text-[10px] font-semibold text-sky-200 flex items-center gap-0.5 cursor-pointer transition-colors"
                  >
                    <Plus className="w-3 h-3" />
                    <span>Insert</span>
                  </button>
                </div>
              </div>

              {/* Transposed 4-Chord Strip */}
              <div className="grid grid-cols-4 gap-1 mt-1.5">
                {prog.chords.map((chord, idx) => {
                  const isChordActive =
                    isCardPlaying && playingState?.chordIndex === idx;
                  return (
                    <div
                      key={`${prog.id}-${idx}-${chord.symbol}`}
                      className={`px-1 py-1 rounded text-center font-mono text-[10px] font-semibold truncate border transition-colors ${
                        isChordActive
                          ? "bg-amber-500/25 border-amber-400/70 text-amber-100"
                          : "bg-[#12151B] border-[#262C39] text-[#D7DFEC]"
                      }`}
                      title={`${chord.roman} — ${chord.symbol}`}
                    >
                      {chord.symbol}
                    </div>
                  );
                })}
              </div>
            </div>
          );
        })}
      </div>

      {/* Footer Hint */}
      <div className="px-2.5 py-1.5 border-t border-[#2E3442] bg-[#13161C] text-[10px] text-[#7E8799] flex items-center justify-between gap-2 shrink-0">
        <span className="truncate">Click card to preview</span>
        <span className="font-mono text-[#9AA3B5] shrink-0">4 bars</span>
      </div>
    </aside>
  );
}
