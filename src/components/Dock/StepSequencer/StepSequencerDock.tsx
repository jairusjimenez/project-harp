import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { MoreHorizontal, Music2, Sparkles, Volume2 } from "lucide-react";
import { audioApi } from "../../../lib/audioApi";
import { getInstrumentById } from "../../../lib/instruments";
import { playbackClock } from "../../../lib/playbackClock";
import { isTrackMidiActive } from "../../../lib/smartHybrid";
import {
  applyPatternSwing,
  applyRowQuickFill,
  applyStarterDrumPattern,
  beatToStepIndex,
  buildStepSequencerRows,
  clearPatternNotes,
  clearRowInPattern,
  cycleStepVelocity,
  DEFAULT_STEP_VELOCITY,
  detectPatternSwingPercent,
  duplicateBarOneToBarTwo,
  indexBarStepNotes,
  isDrumPitchAudible,
  resolveExternalSwingSync,
  resolvePlayheadStep,
  setStepActive,
  setStepVelocity,
  STEPS_PER_BAR,
  type PatternBars,
  type QuickFillInterval,
  type StarterDrumPatternId,
} from "../../../lib/stepSequencer";
import { useDawStore } from "../../../store/useDawStore";
import type { Track, TrackNote } from "../../../types/daw";
import { StepSequencerToolbar } from "./StepSequencerToolbar";
import { StepVelocityStrip } from "./StepVelocityStrip";

interface StepSequencerDockProps {
  track: Track;
}

const BEAT_GROUPS = [
  { beatNum: 1, steps: [0, 1, 2, 3], isAlt: false },
  { beatNum: 2, steps: [4, 5, 6, 7], isAlt: true },
  { beatNum: 3, steps: [8, 9, 10, 11], isAlt: false },
  { beatNum: 4, steps: [12, 13, 14, 15], isAlt: true },
] as const;

let seqNoteIdCounter = 1;
function makeSeqNoteId(): string {
  seqNoteIdCounter += 1;
  return `seq-${Date.now().toString(36)}-${seqNoteIdCounter}`;
}

function hasBarTwoNotes(notes: TrackNote[]): boolean {
  return notes.some((n) => {
    if (!Number.isFinite(n.startBeat) || n.startBeat < -1e-6) return false;
    const step = beatToStepIndex(n.startBeat);
    return step >= STEPS_PER_BAR && step < STEPS_PER_BAR * 2;
  });
}

export function StepSequencerDock({ track }: StepSequencerDockProps) {
  const isPlaying = useDawStore((s) => s.isPlaying);
  const loopEnabled = useDawStore((s) => s.loopEnabled);
  const loopStartBeat = useDawStore((s) => s.loopStartBeat);
  const loopEndBeat = useDawStore((s) => s.loopEndBeat);
  const setLoopRegion = useDawStore((s) => s.setLoopRegion);
  const commitTrackNotes = useDawStore((s) => s.commitTrackNotes);
  const previewTrackNotesSync = useDawStore((s) => s.previewTrackNotesSync);
  const toggleDrumPitchMute = useDawStore((s) => s.toggleDrumPitchMute);
  const toggleDrumPitchSolo = useDawStore((s) => s.toggleDrumPitchSolo);
  const toggleHybridTrackMode = useDawStore((s) => s.toggleHybridTrackMode);

  const midiActive = isTrackMidiActive(track);

  const [patternBars, setPatternBars] = useState<PatternBars>(() =>
    hasBarTwoNotes(track.notes) ? 2 : 1
  );
  const [activeBar, setActiveBar] = useState<0 | 1>(0);
  const [swingPercent, setSwingPercent] = useState<number>(() =>
    detectPatternSwingPercent(track.notes, hasBarTwoNotes(track.notes) ? 2 : 1)
  );
  const [activeRowPitch, setActiveRowPitch] = useState<number>(36);
  const [velocityOpen, setVelocityOpen] = useState<boolean>(false);
  const [draftNotes, setDraftNotes] = useState<TrackNote[] | null>(null);
  const [rowMenu, setRowMenu] = useState<{
    pitch: number;
    label: string;
    top: number;
    left: number;
  } | null>(null);

  const draftNotesRef = useRef<TrackNote[] | null>(null);
  const paintDragRef = useRef<{
    mode: "add" | "remove";
    pointerId: number;
    dirty: boolean;
    lastKey: string;
  } | null>(null);
  const velocityDragRef = useRef<{ dirty: boolean } | null>(null);
  const swingDragRef = useRef<{ active: boolean; dirty: boolean }>({
    active: false,
    dirty: false,
  });

  // Zero-re-render 60fps playhead DOM refs
  const gridContainerRef = useRef<HTMLDivElement | null>(null);
  const colLedRefs = useRef<Array<HTMLSpanElement | null>>([]);
  const bar1DotRef = useRef<HTMLSpanElement | null>(null);
  const bar2DotRef = useRef<HTMLSpanElement | null>(null);
  const prevPlayColRef = useRef<number | null>(null);
  const prevPlayBarRef = useRef<0 | 1 | null>(null);
  const rowMenuRef = useRef<HTMLDivElement | null>(null);
  const rowMenuTriggerRef = useRef<HTMLElement | null>(null);

  // Refs synced for the playbackClock subscription without re-subscribing
  const isPlayingRef = useRef(isPlaying);
  isPlayingRef.current = isPlaying;
  const activeBarRef = useRef<0 | 1>(activeBar);
  activeBarRef.current = activeBar;
  const patternBarsRef = useRef<PatternBars>(patternBars);
  patternBarsRef.current = patternBars;
  const trackNotesRef = useRef(track.notes);
  trackNotesRef.current = track.notes;
  const trackIdRef = useRef(track.id);
  trackIdRef.current = track.id;
  const swingPercentRef = useRef(swingPercent);
  swingPercentRef.current = swingPercent;
  const lastLocalCommitNotesRef = useRef<TrackNote[] | null>(null);
  const commitTrackNotesRef = useRef(commitTrackNotes);
  commitTrackNotesRef.current = commitTrackNotes;
  const previewTrackNotesSyncRef = useRef(previewTrackNotesSync);
  previewTrackNotesSyncRef.current = previewTrackNotesSync;

  const commitLocalNotes = useCallback(
    (
      targetTrackId: string,
      nextNotes: TrackNote[],
      options?: { recordHistory?: boolean; toast?: string }
    ) => {
      lastLocalCommitNotesRef.current = nextNotes;
      commitTrackNotesRef.current(targetTrackId, nextNotes, options);
    },
    []
  );

  const flushActiveDraft = useCallback(
    (targetTrackId: string, fallbackNotes: TrackNote[]) => {
      const hadPaint = paintDragRef.current;
      const hadVel = velocityDragRef.current;
      const hadSwing = swingDragRef.current.active;
      const isDirty = Boolean(
        hadPaint?.dirty || hadVel?.dirty || swingDragRef.current.dirty
      );
      const draft = draftNotesRef.current;

      paintDragRef.current = null;
      velocityDragRef.current = null;
      swingDragRef.current = { active: false, dirty: false };
      draftNotesRef.current = null;
      setDraftNotes(null);

      if (draft && isDirty) {
        commitLocalNotes(targetTrackId, draft, { recordHistory: true });
      } else if (draft || hadPaint || hadVel || hadSwing) {
        previewTrackNotesSyncRef.current(targetTrackId, fallbackNotes);
      }
    },
    [commitLocalNotes]
  );

  // Flush or rollback any live preview draft if the dock unmounts mid-drag
  useEffect(() => {
    return () => {
      flushActiveDraft(trackIdRef.current, trackNotesRef.current);
    };
  }, [flushActiveDraft]);

  // Re-initialize view state when switching tracks (committing/rolling back prior draft first)
  const prevTrackRef = useRef<{ id: string; notes: TrackNote[] }>({
    id: track.id,
    notes: track.notes,
  });
  if (prevTrackRef.current.id === track.id) {
    prevTrackRef.current.notes = track.notes;
  }
  useEffect(() => {
    if (prevTrackRef.current.id === track.id) return;
    const previous = prevTrackRef.current;
    const nextNotes = trackNotesRef.current;
    prevTrackRef.current = { id: track.id, notes: nextNotes };

    flushActiveDraft(previous.id, previous.notes);
    lastLocalCommitNotesRef.current = null;
    setRowMenu(null);

    const nextBars: PatternBars = hasBarTwoNotes(nextNotes) ? 2 : 1;
    setPatternBars(nextBars);
    setActiveBar(0);
    setSwingPercent(detectPatternSwingPercent(nextNotes, nextBars));
    setActiveRowPitch(36);
  }, [track.id, flushActiveDraft]);

  // Keep Swing slider in sync after external Undo/Redo or Piano Roll edits
  useEffect(() => {
    if (
      paintDragRef.current ||
      velocityDragRef.current ||
      swingDragRef.current.active
    ) {
      return;
    }
    const isExternal = track.notes !== lastLocalCommitNotesRef.current;
    if (!isExternal) return;
    setSwingPercent((current) =>
      resolveExternalSwingSync(track.notes, patternBars, current, true)
    );
  }, [track.notes, patternBars]);

  const effectiveNotes = draftNotes ?? track.notes;
  const rows = useMemo(
    () => buildStepSequencerRows(effectiveNotes),
    [effectiveNotes]
  );
  const stepNotes = useMemo(
    () => indexBarStepNotes(effectiveNotes, activeBar),
    [effectiveNotes, activeBar]
  );

  const activeRow = useMemo(
    () => rows.find((r) => r.pitch === activeRowPitch) ?? rows[0],
    [rows, activeRowPitch]
  );

  const hasPatternNotes = useMemo(() => {
    const limit = patternBars * STEPS_PER_BAR;
    return effectiveNotes.some((n) => {
      if (!Number.isFinite(n.startBeat) || n.startBeat < -1e-6) return false;
      return beatToStepIndex(n.startBeat) < limit;
    });
  }, [effectiveNotes, patternBars]);

  const isLoopingPattern =
    loopEnabled &&
    Math.abs(loopStartBeat) < 1e-4 &&
    Math.abs(loopEndBeat - patternBars * 4) < 1e-4;

  const auditionPitch = useCallback(
    (pitch: number, velocity = 112) => {
      if (!isTrackMidiActive(track)) return;
      const inst = getInstrumentById(track.instrumentId);
      audioApi.noteOn(
        track.midiChannel,
        pitch,
        Math.max(1, Math.min(127, Math.round(velocity))),
        inst.program,
        true,
        inst.bank
      );
    },
    [track]
  );

  const applyPlayheadDom = useCallback((beat: number, force = false) => {
    const { activeCol, activeBar: playingBar } = resolvePlayheadStep(
      beat,
      isPlayingRef.current,
      activeBarRef.current,
      patternBarsRef.current
    );

    if (force || activeCol !== prevPlayColRef.current) {
      const prevCol = prevPlayColRef.current;
      const container = gridContainerRef.current;

      if (prevCol !== null && (force || prevCol !== activeCol)) {
        const prevLed = colLedRefs.current[prevCol];
        if (prevLed) prevLed.dataset.playhead = "false";
        if (container) {
          const prevCells = container.querySelectorAll<HTMLElement>(
            `[data-step-col="${prevCol}"]`
          );
          for (let i = 0; i < prevCells.length; i++) {
            prevCells[i].dataset.playhead = "false";
          }
        }
      }

      if (activeCol !== null) {
        const nextLed = colLedRefs.current[activeCol];
        if (nextLed) nextLed.dataset.playhead = "true";
        if (container) {
          const nextCells = container.querySelectorAll<HTMLElement>(
            `[data-step-col="${activeCol}"]`
          );
          for (let i = 0; i < nextCells.length; i++) {
            nextCells[i].dataset.playhead = "true";
          }
        }
      }

      prevPlayColRef.current = activeCol;
    }

    if (force || playingBar !== prevPlayBarRef.current) {
      if (bar1DotRef.current) {
        bar1DotRef.current.dataset.active = playingBar === 0 ? "true" : "false";
      }
      if (bar2DotRef.current) {
        bar2DotRef.current.dataset.active = playingBar === 1 ? "true" : "false";
      }
      prevPlayBarRef.current = playingBar;
    }
  }, []);

  // Subscribe once to playbackClock for zero-re-render 60fps playhead updates
  useEffect(() => {
    const unsub = playbackClock.subscribe((beat) => applyPlayheadDom(beat));
    return unsub;
  }, [applyPlayheadDom]);

  // Force-sync playhead highlight whenever transport, bar, row count, or MIDI mode changes
  useEffect(() => {
    applyPlayheadDom(playbackClock.getBeat(), true);
  }, [isPlaying, activeBar, patternBars, rows.length, midiActive, applyPlayheadDom]);

  // Focus first item and close row Quick Fill menu on Escape, outside tap/click, or scroll/resize
  useEffect(() => {
    if (!rowMenu) return;
    const firstItem = rowMenuRef.current?.querySelector<HTMLElement>(
      '[role="menuitem"]'
    );
    firstItem?.focus();

    const onPointerDown = (e: PointerEvent) => {
      if (rowMenuRef.current?.contains(e.target as Node | null)) return;
      setRowMenu(null);
    };
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        setRowMenu(null);
        rowMenuTriggerRef.current?.focus();
      }
    };
    const onClose = () => setRowMenu(null);
    window.addEventListener("pointerdown", onPointerDown);
    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("resize", onClose);
    window.addEventListener("scroll", onClose, true);
    return () => {
      window.removeEventListener("pointerdown", onPointerDown);
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("resize", onClose);
      window.removeEventListener("scroll", onClose, true);
    };
  }, [rowMenu]);

  const finalizePaintDrag = useCallback(() => {
    const drag = paintDragRef.current;
    if (!drag) return;
    paintDragRef.current = null;
    const finalNotes = draftNotesRef.current;
    draftNotesRef.current = null;
    setDraftNotes(null);
    if (drag.dirty && finalNotes) {
      commitLocalNotes(trackIdRef.current, finalNotes, { recordHistory: true });
    }
  }, [commitLocalNotes]);

  const applyPaintCell = useCallback(
    (pitch: number, stepInBar: number) => {
      const drag = paintDragRef.current;
      if (!drag) return;
      const cellKey = `${pitch}:${stepInBar}`;
      if (drag.lastKey === cellKey) return;
      drag.lastKey = cellKey;

      const globalStep = activeBarRef.current * STEPS_PER_BAR + stepInBar;
      const baseNotes = draftNotesRef.current ?? trackNotesRef.current;
      const nextNotes = setStepActive(
        baseNotes,
        pitch,
        globalStep,
        drag.mode === "add",
        {
          swingPercent: swingPercentRef.current,
          velocity: DEFAULT_STEP_VELOCITY,
          makeId: makeSeqNoteId,
        }
      );

      if (nextNotes !== baseNotes) {
        drag.dirty = true;
        draftNotesRef.current = nextNotes;
        setDraftNotes(nextNotes);
        previewTrackNotesSync(trackIdRef.current, nextNotes);
        if (drag.mode === "add") {
          auditionPitch(pitch, DEFAULT_STEP_VELOCITY);
        }
      }
    },
    [auditionPitch, previewTrackNotesSync]
  );

  // Global pointer tracking for desktop click-and-drag painting + interrupted drag cleanup
  useEffect(() => {
    const onWindowPointerMove = (e: PointerEvent) => {
      const drag = paintDragRef.current;
      if (!drag || e.pointerId !== drag.pointerId) return;
      const target = document.elementFromPoint(e.clientX, e.clientY);
      const cellEl =
        target instanceof HTMLElement
          ? (target.closest("[data-step-cell]") as HTMLElement | null)
          : null;
      if (!cellEl || !gridContainerRef.current?.contains(cellEl)) return;
      const pRaw = cellEl.dataset.stepPitch;
      const cRaw = cellEl.dataset.stepCol;
      if (pRaw === undefined || cRaw === undefined) return;
      const pitch = Number.parseInt(pRaw, 10);
      const col = Number.parseInt(cRaw, 10);
      if (Number.isInteger(pitch) && Number.isInteger(col)) {
        applyPaintCell(pitch, col);
      }
    };

    const onPointerEnd = (e: PointerEvent) => {
      const drag = paintDragRef.current;
      if (!drag || e.pointerId !== drag.pointerId) return;
      finalizePaintDrag();
    };
    const onBlurEnd = () => finalizePaintDrag();

    window.addEventListener("pointermove", onWindowPointerMove);
    window.addEventListener("pointerup", onPointerEnd);
    window.addEventListener("pointercancel", onPointerEnd);
    window.addEventListener("blur", onBlurEnd);
    return () => {
      window.removeEventListener("pointermove", onWindowPointerMove);
      window.removeEventListener("pointerup", onPointerEnd);
      window.removeEventListener("pointercancel", onPointerEnd);
      window.removeEventListener("blur", onBlurEnd);
    };
  }, [applyPaintCell, finalizePaintDrag]);

  const handleStepPointerDown = (
    e: React.PointerEvent<HTMLButtonElement>,
    pitch: number,
    stepInBar: number
  ) => {
    if (!midiActive) return;
    // Let touch taps use onClick so horizontal scrolling stays silky smooth
    if (e.pointerType === "touch") return;
    if (e.button !== 0 && e.button !== 2) return;

    e.preventDefault();
    setRowMenu(null);
    setActiveRowPitch(pitch);

    const globalStep = activeBar * STEPS_PER_BAR + stepInBar;
    const existing = stepNotes.get(`${pitch}:${stepInBar}`);

    // Shift + Left-click cycles velocity (Normal -> Accent -> Ghost -> Normal)
    if (e.button === 0 && e.shiftKey) {
      const { nextNotes, velocity } = cycleStepVelocity(
        track.notes,
        pitch,
        globalStep,
        { swingPercent, makeId: makeSeqNoteId }
      );
      commitLocalNotes(track.id, nextNotes, { recordHistory: true });
      auditionPitch(pitch, velocity);
      return;
    }

    const mode: "add" | "remove" =
      e.button === 2 ? "remove" : existing ? "remove" : "add";

    paintDragRef.current = {
      mode,
      pointerId: e.pointerId,
      dirty: false,
      lastKey: "",
    };
    draftNotesRef.current = track.notes;
    applyPaintCell(pitch, stepInBar);
  };

  const handleStepKeyboardClick = (
    e: React.MouseEvent<HTMLButtonElement>,
    pitch: number,
    stepInBar: number
  ) => {
    // Mouse/pen uses pointerDown paint; touch uses pointerDown+pointerUp tap (with scroll threshold).
    // Only keyboard activation (Enter/Space -> e.detail === 0) is handled here to prevent double-toggle.
    if (!midiActive || e.detail !== 0) return;

    setActiveRowPitch(pitch);
    const globalStep = activeBar * STEPS_PER_BAR + stepInBar;
    const existing = stepNotes.get(`${pitch}:${stepInBar}`);
    const nextActive = !existing;
    const nextNotes = setStepActive(track.notes, pitch, globalStep, nextActive, {
      swingPercent,
      velocity: DEFAULT_STEP_VELOCITY,
      makeId: makeSeqNoteId,
    });
    if (nextNotes !== track.notes) {
      commitLocalNotes(track.id, nextNotes, { recordHistory: true });
      if (nextActive) {
        auditionPitch(pitch, DEFAULT_STEP_VELOCITY);
      }
    }
  };

  // Touch tap handler separated cleanly via pointerUp without movement
  const touchStartRef = useRef<{
    pointerId: number;
    x: number;
    y: number;
    pitch: number;
    stepInBar: number;
  } | null>(null);

  const handleTouchPointerDown = (
    e: React.PointerEvent<HTMLButtonElement>,
    pitch: number,
    stepInBar: number
  ) => {
    if (e.pointerType !== "touch" || !midiActive) return;
    touchStartRef.current = {
      pointerId: e.pointerId,
      x: e.clientX,
      y: e.clientY,
      pitch,
      stepInBar,
    };
  };

  const handleTouchPointerUp = (e: React.PointerEvent<HTMLButtonElement>) => {
    if (e.pointerType !== "touch" || !midiActive) return;
    const start = touchStartRef.current;
    touchStartRef.current = null;
    if (!start || start.pointerId !== e.pointerId) return;
    const dist = Math.hypot(e.clientX - start.x, e.clientY - start.y);
    if (dist > 10) return; // User was scrolling horizontally/vertically

    setRowMenu(null);
    setActiveRowPitch(start.pitch);
    const globalStep = activeBar * STEPS_PER_BAR + start.stepInBar;
    const existing = stepNotes.get(`${start.pitch}:${start.stepInBar}`);
    const nextActive = !existing;
    const nextNotes = setStepActive(
      track.notes,
      start.pitch,
      globalStep,
      nextActive,
      {
        swingPercent,
        velocity: DEFAULT_STEP_VELOCITY,
        makeId: makeSeqNoteId,
      }
    );
    if (nextNotes !== track.notes) {
      commitLocalNotes(track.id, nextNotes, { recordHistory: true });
      if (nextActive) {
        auditionPitch(start.pitch, DEFAULT_STEP_VELOCITY);
      }
    }
  };

  // Toolbar callbacks
  const handleChangePatternBars = (bars: PatternBars) => {
    setPatternBars(bars);
    if (bars === 1) {
      setActiveBar(0);
    }
    if (isLoopingPattern) {
      void setLoopRegion(true, 0, bars * 4);
    }
  };

  const handleDuplicateBar1To2 = () => {
    if (!midiActive) return;
    const nextNotes = duplicateBarOneToBarTwo(track.notes, makeSeqNoteId);
    setPatternBars(2);
    setActiveBar(1);
    commitLocalNotes(track.id, nextNotes, {
      recordHistory: true,
      toast: "Duplicated Bar 1 → Bar 2",
    });
    if (isLoopingPattern) {
      void setLoopRegion(true, 0, 8);
    }
  };

  const handleToggleLoopPattern = () => {
    if (isLoopingPattern) {
      void setLoopRegion(false, 0, patternBars * 4);
    } else {
      void setLoopRegion(true, 0, patternBars * 4);
    }
  };

  const handleSwingChangeStart = () => {
    if (!midiActive) return;
    swingDragRef.current = { active: true, dirty: false };
    draftNotesRef.current = track.notes;
  };

  const handleSwingChange = (percent: number) => {
    setSwingPercent(percent);
    if (!midiActive) return;
    const base = draftNotesRef.current ?? track.notes;
    const nextNotes = applyPatternSwing(base, patternBars, percent);
    if (nextNotes !== base) {
      swingDragRef.current.dirty = true;
      draftNotesRef.current = nextNotes;
      setDraftNotes(nextNotes);
      previewTrackNotesSync(track.id, nextNotes);
    }
  };

  const handleSwingChangeEnd = (percent: number) => {
    if (!swingDragRef.current.active) return;
    const dirty = swingDragRef.current.dirty;
    swingDragRef.current = { active: false, dirty: false };
    const finalNotes = draftNotesRef.current;
    draftNotesRef.current = null;
    setDraftNotes(null);
    if (dirty && finalNotes && midiActive) {
      commitLocalNotes(track.id, finalNotes, {
        recordHistory: true,
        toast: `Swing set to ${percent}%`,
      });
    }
  };

  const handleApplyStarterPattern = (id: StarterDrumPatternId) => {
    if (!midiActive) return;
    const nextNotes = applyStarterDrumPattern(
      track.notes,
      id,
      patternBars,
      swingPercent,
      makeSeqNoteId
    );
    commitLocalNotes(track.id, nextNotes, {
      recordHistory: true,
      toast: `Loaded starter pattern (${patternBars} ${patternBars === 1 ? "Bar" : "Bars"})`,
    });
  };

  const handleClearPattern = () => {
    if (!midiActive) return;
    const nextNotes = clearPatternNotes(track.notes, patternBars);
    if (nextNotes.length === track.notes.length) return;
    commitLocalNotes(track.id, nextNotes, {
      recordHistory: true,
      toast: `Cleared ${patternBars === 1 ? "Bar 1" : "Bars 1–2"} drum pattern`,
    });
  };

  // Row Quick Fill menu helpers
  const openRowQuickMenu = (
    pitch: number,
    label: string,
    anchorX: number,
    anchorY: number,
    triggerEl?: HTMLElement | null
  ) => {
    const menuW = 186;
    const menuH = 168;
    const left = Math.max(8, Math.min(window.innerWidth - menuW - 8, anchorX));
    const top = Math.max(8, Math.min(window.innerHeight - menuH - 8, anchorY));
    rowMenuTriggerRef.current = triggerEl ?? null;
    setActiveRowPitch(pitch);
    setRowMenu({ pitch, label, top, left });
  };

  const handleRowQuickFill = (pitch: number, interval: QuickFillInterval) => {
    setRowMenu(null);
    if (!midiActive) return;
    const nextNotes = applyRowQuickFill(
      track.notes,
      pitch,
      interval,
      patternBars,
      swingPercent,
      makeSeqNoteId
    );
    commitLocalNotes(track.id, nextNotes, {
      recordHistory: true,
      toast: `Filled every ${interval} steps`,
    });
  };

  const handleClearRow = (pitch: number, label: string) => {
    setRowMenu(null);
    if (!midiActive) return;
    const nextNotes = clearRowInPattern(track.notes, pitch, patternBars);
    if (nextNotes.length === track.notes.length) return;
    commitLocalNotes(track.id, nextNotes, {
      recordHistory: true,
      toast: `Cleared ${label}`,
    });
  };

  // Velocity strip callbacks
  const handleVelocityDragStart = (stepInBar: number, velocity: number) => {
    if (!midiActive || !activeRow) return;
    velocityDragRef.current = { dirty: false };
    const globalStep = activeBar * STEPS_PER_BAR + stepInBar;
    const nextNotes = setStepVelocity(
      track.notes,
      activeRow.pitch,
      globalStep,
      velocity
    );
    if (nextNotes !== track.notes) {
      velocityDragRef.current.dirty = true;
      draftNotesRef.current = nextNotes;
      setDraftNotes(nextNotes);
      previewTrackNotesSync(track.id, nextNotes);
    }
  };

  const handleVelocityDragMove = (stepInBar: number, velocity: number) => {
    if (!midiActive || !activeRow || !velocityDragRef.current) return;
    const globalStep = activeBar * STEPS_PER_BAR + stepInBar;
    const base = draftNotesRef.current ?? track.notes;
    const nextNotes = setStepVelocity(base, activeRow.pitch, globalStep, velocity);
    if (nextNotes !== base) {
      velocityDragRef.current.dirty = true;
      draftNotesRef.current = nextNotes;
      setDraftNotes(nextNotes);
      previewTrackNotesSync(track.id, nextNotes);
    }
  };

  const handleVelocityDragEnd = () => {
    const drag = velocityDragRef.current;
    if (!drag) return;
    velocityDragRef.current = null;
    const finalNotes = draftNotesRef.current;
    draftNotesRef.current = null;
    setDraftNotes(null);
    if (drag.dirty && finalNotes && midiActive) {
      commitLocalNotes(track.id, finalNotes, { recordHistory: true });
    }
  };

  if (!midiActive) {
    return (
      <div className="h-full w-full flex flex-col items-center justify-center p-6 text-center bg-[#121418]">
        <div className="max-w-md rounded-xl border border-[#2E3442] bg-[#1A1D24] p-5 flex flex-col items-center gap-3 shadow-xl">
          <div className="w-10 h-10 rounded-xl bg-[#F59E0B]/15 border border-[#F59E0B]/30 flex items-center justify-center text-[#F59E0B]">
            <Music2 className="w-5 h-5" />
          </div>
          <div className="space-y-1">
            <h3 className="text-sm font-semibold text-[#F1F4F9]">
              Audio Stem Active on {track.name}
            </h3>
            <p className="text-xs text-[#9BA5B8] leading-relaxed">
              This Smart Hybrid drum track is currently playing its synced Demucs
              Audio Stem. Switch it to MIDI Mode to edit individual hits in the
              16-Step Sequencer without touching the original stem.
            </p>
          </div>
          <button
            type="button"
            onClick={() => void toggleHybridTrackMode(track.id)}
            className="h-9 px-4 rounded-lg bg-[#F59E0B] hover:bg-[#FBBF24] text-[#121418] text-xs font-semibold flex items-center gap-1.5 transition-colors cursor-pointer"
          >
            <Sparkles className="w-3.5 h-3.5" />
            <span>Switch to MIDI Mode</span>
          </button>
        </div>
      </div>
    );
  }

  return (
    <div className="h-full w-full flex flex-col bg-[#121418] min-h-0 select-none">
      <StepSequencerToolbar
        patternBars={patternBars}
        activeBar={activeBar}
        bar1DotRef={bar1DotRef}
        bar2DotRef={bar2DotRef}
        isLoopingPattern={isLoopingPattern}
        swingPercent={swingPercent}
        velocityOpen={velocityOpen}
        activeRowLabel={activeRow?.label ?? "Kick"}
        hasPatternNotes={hasPatternNotes}
        onChangePatternBars={handleChangePatternBars}
        onSelectBar={setActiveBar}
        onDuplicateBar1To2={handleDuplicateBar1To2}
        onToggleLoopPattern={handleToggleLoopPattern}
        onSwingChangeStart={handleSwingChangeStart}
        onSwingChange={handleSwingChange}
        onSwingChangeEnd={handleSwingChangeEnd}
        onToggleVelocityOpen={() => setVelocityOpen((v) => !v)}
        onApplyStarterPattern={handleApplyStarterPattern}
        onClearPattern={handleClearPattern}
      />

      {/* Scrollable Channel Rack Grid + Sticky Beat Header + Optional Velocity Strip */}
      <div
        ref={gridContainerRef}
        onContextMenu={(e) => e.preventDefault()}
        className="flex-1 min-h-0 overflow-auto relative"
      >
        <div className="min-w-max flex flex-col">
          {/* Sticky Beat Header Row */}
          <div className="sticky top-0 z-20 h-7 bg-[#151820] border-b border-[#2E3442] flex items-center">
            <div className="sticky left-0 z-30 w-[152px] sm:w-[196px] shrink-0 h-full px-2.5 bg-[#151820] border-r border-[#2E3442] flex items-center justify-between text-[10px] font-semibold uppercase tracking-wider text-[#7D879A]">
              <span>Drum Kit • Bar {activeBar + 1}</span>
              <span className="hidden sm:inline text-[9px] font-normal normal-case text-[#647086]">
                Shift+Click Accent
              </span>
            </div>

            <div className="flex-1 px-2.5 flex items-center gap-2">
              {BEAT_GROUPS.map((group) => (
                <div
                  key={group.beatNum}
                  className="flex items-center gap-1 sm:flex-1 shrink-0"
                >
                  {group.steps.map((colIdx, subIdx) => (
                    <div
                      key={colIdx}
                      className="min-w-[38px] sm:min-w-[26px] sm:flex-1 flex flex-col items-center justify-center gap-0.5"
                    >
                      <span
                        className={`text-[10px] font-mono tabular-nums leading-none ${
                          subIdx === 0
                            ? "font-bold text-[#FDE68A]"
                            : "text-[#647086]"
                        }`}
                      >
                        {subIdx === 0 ? `B${group.beatNum}` : colIdx + 1}
                      </span>
                      <span
                        ref={(el) => {
                          colLedRefs.current[colIdx] = el;
                        }}
                        data-playhead="false"
                        className="w-3 h-1 rounded-full bg-[#2A303E] data-[playhead=true]:bg-[#F59E0B] data-[playhead=true]:shadow-[0_0_8px_#F59E0B] transition-colors"
                      />
                    </div>
                  ))}
                </div>
              ))}
            </div>
          </div>

          {/* Drum Kit Piece Rows */}
          <div className="flex flex-col divide-y divide-[#1E222D]">
            {rows.map((row) => {
              const isMuted = Boolean(
                track.mutedDrumPitches?.includes(row.pitch)
              );
              const isSoloed = Boolean(
                track.soloDrumPitches?.includes(row.pitch)
              );
              const audible = isDrumPitchAudible(track, row.pitch);
              const isSelectedRow = activeRow?.pitch === row.pitch;

              return (
                <div
                  key={row.pitch}
                  className={`flex items-center transition-colors ${
                    isSelectedRow ? "bg-[#191D27]" : "bg-[#121418]"
                  } ${!audible ? "opacity-55" : ""}`}
                >
                  {/* Sticky Left Row Control Cell */}
                  <div
                    onContextMenu={(e) => {
                      e.preventDefault();
                      e.stopPropagation();
                      openRowQuickMenu(
                        row.pitch,
                        row.label,
                        e.clientX,
                        e.clientY
                      );
                    }}
                    className={`sticky left-0 z-10 w-[152px] sm:w-[196px] shrink-0 py-1 px-2 border-r border-[#2E3442] flex items-center gap-1 ${
                      isSelectedRow ? "bg-[#1B202C]" : "bg-[#151820]"
                    }`}
                  >
                    <button
                      type="button"
                      onClick={() => {
                        setActiveRowPitch(row.pitch);
                        auditionPitch(row.pitch, 112);
                      }}
                      title={`Preview ${row.label} (GM ${row.pitch}) • Right-click for Quick Fill`}
                      className="flex-1 min-w-0 h-8 px-1.5 rounded-md hover:bg-[#232732] active:bg-[#2A3040] flex items-center gap-1.5 text-left transition-colors cursor-pointer group"
                    >
                      <span
                        className="w-2 h-2 rounded-full shrink-0"
                        style={{ backgroundColor: row.accent }}
                        aria-hidden="true"
                      />
                      <span className="text-xs font-medium text-[#E5E9F0] group-hover:text-white truncate">
                        {row.label}
                      </span>
                      <Volume2 className="w-3 h-3 text-[#647086] opacity-0 group-hover:opacity-100 ml-auto shrink-0 transition-opacity" />
                    </button>

                    <button
                      type="button"
                      onClick={() => {
                        setActiveRowPitch(row.pitch);
                        toggleDrumPitchMute(track.id, row.pitch);
                      }}
                      aria-pressed={isMuted}
                      title={`Mute ${row.label}`}
                      className={`w-6 h-6 rounded text-[10px] font-bold shrink-0 transition-colors cursor-pointer ${
                        isMuted
                          ? "bg-[#EF4444]/25 text-[#FCA5A5] border border-[#EF4444]/60"
                          : "bg-[#121418] text-[#7D879A] border border-[#2A303E] hover:text-[#F1F4F9]"
                      }`}
                    >
                      M
                    </button>

                    <button
                      type="button"
                      onClick={() => {
                        setActiveRowPitch(row.pitch);
                        toggleDrumPitchSolo(track.id, row.pitch);
                      }}
                      aria-pressed={isSoloed}
                      title={`Solo ${row.label}`}
                      className={`w-6 h-6 rounded text-[10px] font-bold shrink-0 transition-colors cursor-pointer ${
                        isSoloed
                          ? "bg-[#F59E0B]/25 text-[#FDE68A] border border-[#F59E0B]/60"
                          : "bg-[#121418] text-[#7D879A] border border-[#2A303E] hover:text-[#F1F4F9]"
                      }`}
                    >
                      S
                    </button>

                    <button
                      type="button"
                      onClick={(e) => {
                        const rect = e.currentTarget.getBoundingClientRect();
                        openRowQuickMenu(
                          row.pitch,
                          row.label,
                          rect.left,
                          rect.bottom + 4,
                          e.currentTarget
                        );
                      }}
                      aria-label={`Quick fill options for ${row.label}`}
                      title={`Quick Fill & Clear for ${row.label}`}
                      className="w-6 h-6 rounded text-[#7D879A] hover:text-[#F1F4F9] hover:bg-[#232732] flex items-center justify-center shrink-0 cursor-pointer"
                    >
                      <MoreHorizontal className="w-3.5 h-3.5" />
                    </button>
                  </div>

                  {/* 16 Step Buttons Grouped into 4 Alternating Beat Blocks */}
                  <div className="flex-1 px-2.5 py-1 flex items-center gap-2">
                    {BEAT_GROUPS.map((group) => (
                      <div
                        key={group.beatNum}
                        className="flex items-center gap-1 sm:flex-1 shrink-0"
                      >
                        {group.steps.map((colIdx) => {
                          const note = stepNotes.get(`${row.pitch}:${colIdx}`);
                          const isActive = Boolean(note);
                          const vel = note?.velocity ?? 0;
                          const isAccent = vel >= 115;
                          const isGhost = isActive && vel <= 70;
                          const velPct = isActive
                            ? Math.max(22, Math.round((vel / 127) * 100))
                            : 0;

                          return (
                            <button
                              key={colIdx}
                              type="button"
                              data-step-cell="true"
                              data-step-pitch={row.pitch}
                              data-step-col={colIdx}
                              data-playhead="false"
                              aria-label={`${row.label} Bar ${activeBar + 1} Step ${colIdx + 1}${
                                isActive ? ` active velocity ${vel}` : " off"
                              }`}
                              aria-pressed={isActive}
                              onContextMenu={(e) => e.preventDefault()}
                              onPointerDown={(e) => {
                                handleStepPointerDown(e, row.pitch, colIdx);
                                handleTouchPointerDown(e, row.pitch, colIdx);
                              }}
                              onPointerUp={handleTouchPointerUp}
                              onPointerCancel={() => {
                                touchStartRef.current = null;
                              }}
                              onClick={(e) =>
                                handleStepKeyboardClick(e, row.pitch, colIdx)
                              }
                              style={
                                isActive
                                  ? {
                                      backgroundColor: `${row.accent}${
                                        isAccent ? "40" : isGhost ? "1C" : "2E"
                                      }`,
                                      borderColor: isAccent
                                        ? "#FEF08A"
                                        : row.accent,
                                    }
                                  : undefined
                              }
                              className={`relative min-w-[38px] min-h-[38px] sm:min-w-[26px] sm:min-h-[32px] sm:flex-1 rounded-md border overflow-hidden touch-manipulation transition-[transform,box-shadow,border-color] duration-75 cursor-pointer
                                ${
                                  isActive
                                    ? "shadow-[inset_0_1px_0_rgba(255,255,255,0.22)]"
                                    : group.isAlt
                                      ? "bg-[#1B1F2A] border-[#262C3A] hover:border-[#3D4557]"
                                      : "bg-[#262B38] border-[#343B4B] hover:border-[#4B5568]"
                                }
                                data-[playhead=true]:ring-2 data-[playhead=true]:ring-[#F59E0B] data-[playhead=true]:brightness-125
                              `}
                            >
                              {isActive && (
                                <span
                                  className="absolute inset-x-1 bottom-1 rounded-sm pointer-events-none"
                                  style={{
                                    height: `${Math.round(velPct * 0.65)}%`,
                                    backgroundColor: row.accent,
                                    opacity: isGhost ? 0.55 : isAccent ? 1 : 0.85,
                                  }}
                                />
                              )}
                              {isAccent && (
                                <span
                                  className="absolute top-1 right-1 w-1.5 h-1.5 rounded-full bg-[#FEF08A] pointer-events-none"
                                  aria-hidden="true"
                                />
                              )}
                            </button>
                          );
                        })}
                      </div>
                    ))}
                  </div>
                </div>
              );
            })}
          </div>

          {/* Optional Collapsible Velocity Strip Aligned Beneath Grid */}
          {velocityOpen && activeRow && (
            <StepVelocityStrip
              row={activeRow}
              barIndex={activeBar}
              stepNotes={stepNotes}
              onVelocityDragStart={handleVelocityDragStart}
              onVelocityDragMove={handleVelocityDragMove}
              onVelocityDragEnd={handleVelocityDragEnd}
              onClose={() => setVelocityOpen(false)}
            />
          )}
        </div>
      </div>

      {/* Fixed Row Quick Fill Popover Menu */}
      {rowMenu && (
        <div
          ref={rowMenuRef}
          role="menu"
          aria-label={`${rowMenu.label} quick fill menu`}
          style={{ top: `${rowMenu.top}px`, left: `${rowMenu.left}px` }}
          className="fixed z-50 w-[186px] rounded-lg bg-[#1A1D24] border border-[#343B4B] shadow-2xl p-1 flex flex-col gap-0.5"
        >
          <div className="px-2 py-1 text-[10px] font-semibold uppercase tracking-wider text-[#8F99AB] truncate">
            {rowMenu.label} • {patternBars} {patternBars === 1 ? "Bar" : "Bars"}
          </div>
          <button
            type="button"
            role="menuitem"
            onClick={() => handleRowQuickFill(rowMenu.pitch, 2)}
            className="w-full text-left px-2.5 py-1.5 rounded text-xs text-[#E5E9F0] hover:bg-[#262C3A] cursor-pointer"
          >
            Fill each 2 steps
          </button>
          <button
            type="button"
            role="menuitem"
            onClick={() => handleRowQuickFill(rowMenu.pitch, 4)}
            className="w-full text-left px-2.5 py-1.5 rounded text-xs text-[#E5E9F0] hover:bg-[#262C3A] cursor-pointer"
          >
            Fill each 4 steps
          </button>
          <button
            type="button"
            role="menuitem"
            onClick={() => handleRowQuickFill(rowMenu.pitch, 8)}
            className="w-full text-left px-2.5 py-1.5 rounded text-xs text-[#E5E9F0] hover:bg-[#262C3A] cursor-pointer"
          >
            Fill each 8 steps
          </button>
          <div className="my-0.5 h-px bg-[#2E3442]" />
          <button
            type="button"
            role="menuitem"
            onClick={() => handleClearRow(rowMenu.pitch, rowMenu.label)}
            className="w-full text-left px-2.5 py-1.5 rounded text-xs text-[#FCA5A5] hover:bg-[#EF4444]/15 cursor-pointer"
          >
            Clear Row
          </button>
        </div>
      )}
    </div>
  );
}
