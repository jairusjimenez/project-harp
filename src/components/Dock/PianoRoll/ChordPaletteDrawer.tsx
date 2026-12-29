import {
  forwardRef,
  useCallback,
  useEffect,
  useImperativeHandle,
  useMemo,
  useRef,
  useState,
} from "react";
import { Music2, Play, Plus, Square, X } from "lucide-react";
import { audioApi } from "../../../lib/audioApi";
import {
  CHORD_RHYTHM_OPTIONS,
  createChordPreviewController,
  resolveAllProgressionsForKey,
  type ChordPreviewController,
  type ChordPreviewState,
  type ChordRhythmStyle,
  type ResolvedProgression,
} from "../../../lib/chordProgressions";
import type { InstrumentDef } from "../../../lib/instruments";

export interface ChordPaletteDrawerHandle {
  stopPreview: () => void;
  isPreviewActive: () => boolean;
}

export interface ChordPaletteDrawerProps {
  trackId: string;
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
}

export const ChordPaletteDrawer = forwardRef<
  ChordPaletteDrawerHandle,
  ChordPaletteDrawerProps
>(function ChordPaletteDrawer(
  {
    trackId,
    musicalKey,
    bpm,
    midiChannel,
    instrument,
    isPlaying,
    rhythmStyle,
    onChangeRhythmStyle,
    onInsertProgression,
    onClose,
  },
  ref
) {
  const progressions = useMemo(
    () => resolveAllProgressionsForKey(musicalKey),
    [musicalKey]
  );
  const activeKeyLabel = progressions[0]?.keyLabel ?? "C Major";
  const isDefaultKey = progressions[0]?.isDefaultKey ?? true;

  const [playingState, setPlayingState] = useState<ChordPreviewState | null>(
    null
  );

  const controllerRef = useRef<ChordPreviewController | null>(null);
  if (!controllerRef.current) {
    controllerRef.current = createChordPreviewController({
      noteOn: (ch, pitch, vel, program, isDrum, bank) =>
        audioApi.noteOn(ch, pitch, vel, program, isDrum, bank),
      noteOff: (ch, pitch) => audioApi.noteOff(ch, pitch),
      onStateChange: (next) => setPlayingState(next),
    });
  }

  const stopPreview = useCallback(() => {
    controllerRef.current?.stop();
  }, []);

  useImperativeHandle(
    ref,
    () => ({
      stopPreview,
      isPreviewActive: () => controllerRef.current?.isActive() ?? false,
    }),
    [stopPreview]
  );

  // Stop audition whenever playback starts, key/style/track changes, window blurs, or drawer unmounts.
  useEffect(() => {
    if (isPlaying) {
      stopPreview();
    }
  }, [isPlaying, stopPreview]);

  useEffect(() => {
    stopPreview();
  }, [
    trackId,
    musicalKey,
    rhythmStyle,
    bpm,
    midiChannel,
    instrument.id,
    stopPreview,
  ]);

  useEffect(() => {
    window.addEventListener("blur", stopPreview);
    return () => {
      window.removeEventListener("blur", stopPreview);
      stopPreview();
    };
  }, [stopPreview]);

  const togglePreview = useCallback(
    (progression: ResolvedProgression) => {
      const ctrl = controllerRef.current;
      if (!ctrl) return;
      if (ctrl.getState()?.progressionId === progression.id) {
        ctrl.stop();
        return;
      }
      ctrl.start({
        progression,
        rhythmStyle,
        bpm,
        channel: midiChannel,
        program: instrument.program,
        bank: instrument.bank,
      });
    },
    [rhythmStyle, bpm, midiChannel, instrument.program, instrument.bank]
  );

  const handleInsert = (progression: ResolvedProgression) => {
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
                ? "No project key set yet — defaulting to C Major. Change key in the Top Transport Bar or Piano Roll toolbar anytime."
                : `Transposed automatically to ${activeKeyLabel}`
            }
            className="px-1.5 py-0.5 rounded bg-violet-500/15 border border-violet-400/35 text-[10px] font-mono font-medium text-violet-200 truncate"
          >
            {isDefaultKey ? `${activeKeyLabel} (default)` : activeKeyLabel}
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
            <article
              key={prog.id}
              aria-label={prog.name}
              className={`rounded-lg border p-2 transition-colors ${
                isCardPlaying
                  ? "bg-[#1F2430] border-amber-400/60 shadow-[0_0_0_1px_rgba(251,191,36,0.2)]"
                  : "bg-[#1B1F27] border-[#2B3140] hover:border-[#3D465B] hover:bg-[#1E232D]"
              }`}
            >
              {/* Card Title + Sibling Action Buttons (valid ARIA, no nested buttons) */}
              <div className="flex items-start justify-between gap-1.5 mb-1">
                <button
                  type="button"
                  onClick={() => togglePreview(prog)}
                  title={
                    isCardPlaying
                      ? `Stop previewing ${prog.name}`
                      : `Preview ${prog.name} on ${instrument.name}`
                  }
                  className="min-w-0 flex-1 text-left cursor-pointer focus:outline-none focus-visible:ring-1 focus-visible:ring-amber-400/70 rounded"
                >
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
                </button>

                {/* Play/Stop + Insert Actions */}
                <div className="flex items-center gap-1 shrink-0">
                  <button
                    type="button"
                    onClick={() => togglePreview(prog)}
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
                    onClick={() => handleInsert(prog)}
                    title={`Insert 4-bar ${prog.name} progression into the Piano Roll`}
                    className="h-6 px-2 rounded bg-sky-500/15 hover:bg-sky-500/25 border border-sky-400/40 text-[10px] font-semibold text-sky-200 flex items-center gap-0.5 cursor-pointer transition-colors"
                  >
                    <Plus className="w-3 h-3" />
                    <span>Insert</span>
                  </button>
                </div>
              </div>

              {/* Transposed 4-Chord Strip (sibling button to preview on click) */}
              <button
                type="button"
                onClick={() => togglePreview(prog)}
                aria-label={`Preview ${prog.name} chords: ${prog.chords.map((c) => c.symbol).join(", ")}`}
                className="w-full grid grid-cols-4 gap-1 mt-1.5 cursor-pointer focus:outline-none focus-visible:ring-1 focus-visible:ring-amber-400/70 rounded"
              >
                {prog.chords.map((chord, idx) => {
                  const isChordActive =
                    isCardPlaying && playingState?.chordIndex === idx;
                  return (
                    <span
                      key={`${prog.id}-${idx}-${chord.symbol}`}
                      className={`px-1 py-1 rounded text-center font-mono text-[10px] font-semibold truncate border transition-colors ${
                        isChordActive
                          ? "bg-amber-500/25 border-amber-400/70 text-amber-100"
                          : "bg-[#12151B] border-[#262C39] text-[#D7DFEC]"
                      }`}
                      title={`${chord.roman} — ${chord.symbol}`}
                    >
                      {chord.symbol}
                    </span>
                  );
                })}
              </button>
            </article>
          );
        })}
      </div>

      {/* Footer Hint */}
      <div className="px-2.5 py-1.5 border-t border-[#2E3442] bg-[#13161C] text-[10px] text-[#7E8799] flex items-center justify-between gap-2 shrink-0">
        <span className="truncate">Click chords to preview</span>
        <span className="font-mono text-[#9AA3B5] shrink-0">4 bars</span>
      </div>
    </aside>
  );
});
