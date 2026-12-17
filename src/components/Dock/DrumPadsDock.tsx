import { useCallback, useEffect, useState } from "react";
import { audioApi } from "../../lib/audioApi";
import {
  DRUM_PADS,
  getInstrumentById,
  type DrumPadDef,
} from "../../lib/instruments";
import { drumActionId, formatKeycapShort } from "../../lib/keybinds";
import { shouldIgnoreStudioShortcut } from "../../lib/keyboardGuards";
import { playbackClock } from "../../lib/playbackClock";
import { useDawStore } from "../../store/useDawStore";
import { useKeybindStore } from "../../store/useKeybindStore";
import type { Track } from "../../types/daw";

interface DrumPadsDockProps {
  track: Track;
}

export function DrumPadsDock({ track }: DrumPadsDockProps) {
  const [activePads, setActivePads] = useState<Set<number>>(() => new Set());
  const [mobileBank, setMobileBank] = useState<"core" | "extra">("core");
  const recordNotes = useDawStore((s) => s.recordNotes);
  const bindings = useKeybindStore((s) => s.bindings);

  const corePads = DRUM_PADS.filter((p) => p.isCore);
  const extraPads = DRUM_PADS.filter((p) => !p.isCore);

  const triggerPad = useCallback(
    (pad: DrumPadDef) => {
      const vel = 112;
      const inst = getInstrumentById(track.instrumentId);
      audioApi.noteOn(
        track.midiChannel,
        pad.midi,
        vel,
        inst.program,
        true,
        inst.bank
      );

      setActivePads((prev) => {
        const next = new Set(prev);
        next.add(pad.midi);
        return next;
      });

      const { isRecording, isPlaying } = useDawStore.getState();
      if (isRecording && isPlaying) {
        recordNotes(track.id, [
          {
            pitch: pad.midi,
            startBeat: playbackClock.getBeat(),
            durationBeats: 0.25,
            velocity: vel,
            label: pad.label,
          },
        ]);
      }
    },
    [recordNotes, track.id, track.instrumentId, track.midiChannel]
  );

  const releasePad = useCallback((midi: number) => {
    setActivePads((prev) => {
      if (!prev.has(midi)) return prev;
      const next = new Set(prev);
      next.delete(midi);
      return next;
    });
  }, []);

  useEffect(() => {
    const codeToPad = new Map<string, DrumPadDef>();
    for (const pad of DRUM_PADS) {
      const b = bindings[drumActionId(pad.midi)];
      if (b?.code) {
        codeToPad.set(b.code, pad);
      }
    }

    const onKeyDown = (e: KeyboardEvent) => {
      if (
        e.defaultPrevented ||
        e.repeat ||
        e.ctrlKey ||
        e.metaKey ||
        e.altKey ||
        e.shiftKey
      ) {
        return;
      }
      if (shouldIgnoreStudioShortcut(e.target)) return;
      const pad = codeToPad.get(e.code);
      if (pad) {
        e.preventDefault();
        triggerPad(pad);
      }
    };

    const onKeyUp = (e: KeyboardEvent) => {
      const pad = codeToPad.get(e.code);
      if (pad) {
        releasePad(pad.midi);
      }
    };

    const onBlur = () => setActivePads(new Set());

    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("keyup", onKeyUp);
    window.addEventListener("blur", onBlur);
    return () => {
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("keyup", onKeyUp);
      window.removeEventListener("blur", onBlur);
    };
  }, [bindings, triggerPad, releasePad]);

  const renderPad = (pad: DrumPadDef) => {
    const active = activePads.has(pad.midi);
    const keycap = formatKeycapShort(bindings[drumActionId(pad.midi)]);
    return (
      <button
        key={pad.midi}
        type="button"
        data-active={active}
        onPointerDown={(e) => {
          e.preventDefault();
          triggerPad(pad);
        }}
        onPointerUp={() => releasePad(pad.midi)}
        onPointerLeave={() => releasePad(pad.midi)}
        onPointerCancel={() => releasePad(pad.midi)}
        style={{
          borderColor: active ? pad.accent : "#343B4C",
          backgroundColor: active ? `${pad.accent}33` : "#232732",
          boxShadow: active
            ? `0 0 18px ${pad.accent}48, inset 0 0 0 1px ${pad.accent}99`
            : "inset 0 1px 0 rgba(255,255,255,0.04)",
          touchAction: "none",
        }}
        className="pad-surface relative overflow-hidden rounded-xl border px-3 py-2.5 flex flex-col justify-between text-left cursor-pointer min-h-[66px]"
      >
        {/* Radial hit-flash overlay */}
        <span
          aria-hidden="true"
          style={{
            background: `radial-gradient(circle at 50% 50%, ${pad.accent}55 0%, transparent 72%)`,
            opacity: active ? 1 : 0,
            transform: active ? "scale(1)" : "scale(0.65)",
          }}
          className="pointer-events-none absolute inset-0 transition-all duration-100"
        />
        <div className="relative flex items-center justify-between w-full">
          <span
            className="w-2.5 h-2.5 rounded-full transition-transform duration-75"
            style={{
              backgroundColor: pad.accent,
              transform: active ? "scale(1.25)" : "scale(1)",
            }}
          />
          <kbd className="px-1.5 py-0.5 rounded bg-[#121418] border border-[#2E3442] text-[10px] font-semibold text-[#C9D1DF]">
            {keycap}
          </kbd>
        </div>
        <div className="relative text-xs sm:text-sm font-semibold text-[#F1F4F9] leading-tight truncate">
          {pad.label}
        </div>
      </button>
    );
  };

  return (
    <div className="h-full w-full max-w-5xl mx-auto flex flex-col gap-2">
      {/* Mobile Bank Switcher so all 12 pads are reachable on narrow viewports */}
      <div
        role="group"
        aria-label="Drum pad bank"
        className="flex sm:hidden items-center justify-between gap-2 shrink-0"
      >
        <div className="flex items-center bg-[#121418] border border-[#2E3442] rounded-lg p-0.5 gap-0.5">
          <button
            type="button"
            onClick={() => setMobileBank("core")}
            aria-pressed={mobileBank === "core"}
            className={`h-7 px-3 rounded-md text-[11px] font-semibold transition-colors cursor-pointer ${
              mobileBank === "core"
                ? "bg-[#232732] text-[#F1F4F9]"
                : "text-[#8F99AB]"
            }`}
          >
            Kit A (1–8)
          </button>
          <button
            type="button"
            onClick={() => setMobileBank("extra")}
            aria-pressed={mobileBank === "extra"}
            className={`h-7 px-3 rounded-md text-[11px] font-semibold transition-colors cursor-pointer ${
              mobileBank === "extra"
                ? "bg-[#232732] text-[#F1F4F9]"
                : "text-[#8F99AB]"
            }`}
          >
            Kit B (9–12)
          </button>
        </div>
        <span className="text-[10px] text-[#8F99AB]">Tap pads to play</span>
      </div>

      <div className="flex-1 min-h-0 flex gap-3 items-stretch">
        {/* Primary 8 Core Drum Pads (A S D F / G H J K) */}
        <div
          className={`flex-[2] grid-cols-4 grid-rows-2 gap-2 ${
            mobileBank === "core" ? "grid" : "hidden sm:grid"
          }`}
        >
          {corePads.map(renderPad)}
        </div>

        {/* Bonus 4 Percussion Pads (Z X / C V) */}
        <div
          className={`flex-1 grid-cols-2 grid-rows-2 gap-2 sm:pl-2 sm:border-l border-[#2E3442] ${
            mobileBank === "extra" ? "grid" : "hidden sm:grid"
          }`}
        >
          {extraPads.map(renderPad)}
        </div>
      </div>
    </div>
  );
}
