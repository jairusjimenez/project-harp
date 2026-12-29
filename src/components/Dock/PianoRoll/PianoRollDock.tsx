import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Music2, Sparkles } from "lucide-react";
import { audioApi } from "../../../lib/audioApi";
import {
  buildChordProgressionNotes,
  resolveChordInsertStartBeat,
  type ChordRhythmStyle,
  type ResolvedProgression,
} from "../../../lib/chordProgressions";
import {
  getInstrumentById,
  midiToNoteName,
  parseMusicalKey,
} from "../../../lib/instruments";
import { shouldIgnoreStudioShortcut } from "../../../lib/keyboardGuards";
import {
  applyVelocitySweep,
  buildPitchRows,
  computeCanvasViewportSize,
  computeDefaultScrollRowIndex,
  copyNotesToClipboard,
  duplicateSelectedNotes,
  filterVisibleNoteIds,
  findNotesInMarquee,
  floorBeatToGrid,
  hitTestNote,
  MIN_NOTE_DURATION_BEATS,
  moveSelectedNotes,
  pasteNotesFromClipboard,
  pianoRollDrumLabel,
  quantizeNotes,
  resizeSelectedNotes,
  resolveSliceHit,
  shouldApplyFocusScroll,
  sliceNotesAtBeat,
  snapBeatToGrid,
  transposeSelectedNotes,
  type NoteHitZone,
  type PianoRollClipboard,
  type PianoRollTool,
  type QuantizeStrength,
  type SnapDivision,
} from "../../../lib/pianoRoll";
import { playbackClock } from "../../../lib/playbackClock";
import { isTrackMidiActive } from "../../../lib/smartHybrid";
import {
  BEATS_PER_BAR,
  computeTimelineTotalBars,
  useDawStore,
} from "../../../store/useDawStore";
import type { TrackNote } from "../../../types/daw";
import {
  ChordPaletteDrawer,
  type ChordPaletteDrawerHandle,
} from "./ChordPaletteDrawer";
import { PianoKeyboardSidebar } from "./PianoKeyboardSidebar";
import {
  drawPianoRollCanvas,
  drawVelocityLaneCanvas,
  type GhostNoteRenderItem,
} from "./pianoRollRenderer";
import { PianoRollToolbar } from "./PianoRollToolbar";

interface PianoRollDockProps {
  expanded: boolean;
  onToggleExpand: () => void;
}

type DragState =
  | {
      kind: "draw";
      pointerId: number;
      noteId: string;
      anchorStartBeat: number;
      pitch: number;
      originNotes: TrackNote[];
    }
  | {
      kind: "move";
      pointerId: number;
      startBeat: number;
      startRow: number;
      anchorNoteId: string;
      lastAnchorPitch: number;
      originNotes: TrackNote[];
      selectedSet: Set<string>;
      moved: boolean;
    }
  | {
      kind: "resize";
      pointerId: number;
      edge: "left" | "right";
      startBeat: number;
      anchorNoteId: string;
      originNotes: TrackNote[];
      selectedSet: Set<string>;
      resized: boolean;
    }
  | {
      kind: "marquee";
      pointerId: number;
      startBeat: number;
      startRow: number;
      startLocalX: number;
      startLocalY: number;
      additive: boolean;
      baseSelectedIds: string[];
    }
  | {
      kind: "erase";
      pointerId: number;
      workingNotes: TrackNote[];
      erasedAny: boolean;
    }
  | {
      kind: "slice";
      pointerId: number;
      cutBeat: number;
      workingNotes: TrackNote[];
      slicedNoteIds: Set<string>;
      slicedAny: boolean;
    };

type VelocityDragState = {
  pointerId: number;
  prevBeat: number;
  workingNotes: TrackNote[];
  changedAny: boolean;
};

let prNoteSeq = 1;
function makePianoRollNoteId(): string {
  prNoteSeq += 1;
  return `pr-${Date.now().toString(36)}-${prNoteSeq}`;
}

export function PianoRollDock({
  expanded,
  onToggleExpand,
}: PianoRollDockProps) {
  const tracks = useDawStore((s) => s.tracks);
  const markers = useDawStore((s) => s.markers);
  const selectedTrackId = useDawStore((s) => s.selectedTrackId);
  const selectedNoteIds = useDawStore((s) => s.selectedNoteIds);
  const bpm = useDawStore((s) => s.bpm);
  const isPlaying = useDawStore((s) => s.isPlaying);
  const loopEnabled = useDawStore((s) => s.loopEnabled);
  const loopStartBeat = useDawStore((s) => s.loopStartBeat);
  const loopEndBeat = useDawStore((s) => s.loopEndBeat);
  const musicalKey = useDawStore((s) => s.musicalKey);
  const highlightScaleKeys = useDawStore((s) => s.highlightScaleKeys);
  const pianoRollFocusRequest = useDawStore((s) => s.pianoRollFocusRequest);

  const setMusicalKey = useDawStore((s) => s.setMusicalKey);
  const toggleHighlightScaleKeys = useDawStore((s) => s.toggleHighlightScaleKeys);
  const selectNotes = useDawStore((s) => s.selectNotes);
  const commitTrackNotes = useDawStore((s) => s.commitTrackNotes);
  const previewTrackNotesSync = useDawStore((s) => s.previewTrackNotesSync);
  const seekToBeat = useDawStore((s) => s.seekToBeat);
  const toggleHybridTrackMode = useDawStore((s) => s.toggleHybridTrackMode);

  const [tool, setTool] = useState<PianoRollTool>("smart");
  const [snapDivision, setSnapDivision] = useState<SnapDivision>("1/16");
  const [foldToScale, setFoldToScale] = useState(false);
  const [ghostNotesEnabled, setGhostNotesEnabled] = useState(true);
  const [quantizeStrength, setQuantizeStrength] = useState<QuantizeStrength>(1.0);
  const [velocityLaneOpen, setVelocityLaneOpen] = useState(true);
  const [chordPaletteOpen, setChordPaletteOpen] = useState(false);
  const [chordRhythmStyle, setChordRhythmStyle] =
    useState<ChordRhythmStyle>("sustained");
  const [zoomX, setZoomX] = useState(96);
  const [melodicRowHeight, setMelodicRowHeight] = useState(18);
  const [drumRowHeight, setDrumRowHeight] = useState(24);
  const [activePreviewPitch, setActivePreviewPitch] = useState<number | null>(null);
  const [cursorStyle, setCursorStyle] = useState<string>("crosshair");

  const selectedTrack = useMemo(
    () => tracks.find((t) => t.id === selectedTrackId) ?? null,
    [tracks, selectedTrackId]
  );
  const isMidiTrack = selectedTrack ? isTrackMidiActive(selectedTrack) : false;
  const instrument = useMemo(
    () => (selectedTrack ? getInstrumentById(selectedTrack.instrumentId) : null),
    [selectedTrack]
  );
  const isDrum = Boolean(instrument?.isDrum);
  const rowHeight = isDrum ? drumRowHeight : melodicRowHeight;
  const sidebarWidth = isDrum ? 98 : 76;

  const parsedKey = useMemo(() => parseMusicalKey(musicalKey), [musicalKey]);
  const scaleHighlightActive = Boolean(!isDrum && highlightScaleKeys && parsedKey);

  const { rows, hiddenOutOfScaleCount } = useMemo(() => {
    if (!selectedTrack || !isMidiTrack) {
      return { rows: [], hiddenOutOfScaleCount: 0 };
    }
    return buildPitchRows({
      isDrum,
      trackNotes: selectedTrack.notes,
      parsedKey,
      foldToScale: !isDrum && foldToScale,
    });
  }, [selectedTrack, isMidiTrack, isDrum, parsedKey, foldToScale]);

  const totalBars = useMemo(
    () => computeTimelineTotalBars(tracks, bpm, markers),
    [tracks, bpm, markers]
  );
  const totalBeats = totalBars * BEATS_PER_BAR;
  const totalGridWidth = Math.max(800, totalBeats * zoomX);
  const totalRowsHeight = Math.max(120, rows.length * rowHeight);

  const visiblePitches = useMemo(
    () =>
      !isDrum && foldToScale && parsedKey
        ? new Set(rows.map((r) => r.pitch))
        : undefined,
    [isDrum, foldToScale, parsedKey, rows]
  );

  const ghostNotes = useMemo<GhostNoteRenderItem[]>(() => {
    if (!ghostNotesEnabled || !selectedTrack || !isMidiTrack || isDrum) return [];
    const items: GhostNoteRenderItem[] = [];
    for (const track of tracks) {
      if (track.id === selectedTrack.id) continue;
      if (!isTrackMidiActive(track)) continue;
      const otherInst = getInstrumentById(track.instrumentId);
      if (otherInst.isDrum) continue;
      for (const note of track.notes) {
        items.push({
          pitch: note.pitch,
          startBeat: note.startBeat,
          durationBeats: note.durationBeats,
          color: track.color,
        });
      }
    }
    return items;
  }, [ghostNotesEnabled, selectedTrack, isMidiTrack, isDrum, tracks]);

  const selectedIdsSet = useMemo(
    () => new Set(selectedNoteIds),
    [selectedNoteIds]
  );

  // Refs for 60fps imperative canvas rendering & interaction
  const scrollerRef = useRef<HTMLDivElement | null>(null);
  const gridContainerRef = useRef<HTMLDivElement | null>(null);
  const mainCanvasRef = useRef<HTMLCanvasElement | null>(null);
  const velocityCanvasRef = useRef<HTMLCanvasElement | null>(null);
  const velocityWrapRef = useRef<HTMLDivElement | null>(null);
  const rulerCanvasRef = useRef<HTMLCanvasElement | null>(null);
  const rulerWrapRef = useRef<HTMLDivElement | null>(null);

  const draftNotesRef = useRef<TrackNote[] | null>(null);
  const draftSelectedIdsRef = useRef<Set<string> | null>(null);
  const marqueeRef = useRef<{ x1: number; y1: number; x2: number; y2: number } | null>(
    null
  );
  const slicePreviewBeatRef = useRef<number | null>(null);
  const hoverRef = useRef<{ noteId: string | null; zone: NoteHitZone | null }>({
    noteId: null,
    zone: null,
  });
  const activeVelocityLabelRef = useRef<{
    x: number;
    y: number;
    velocity: number;
  } | null>(null);
  const playheadBeatRef = useRef<number>(playbackClock.getBeat());
  const dragRef = useRef<DragState | null>(null);
  const velocityDragRef = useRef<VelocityDragState | null>(null);
  const lastUsedDurationRef = useRef<number>(0.5);
  const clipboardRef = useRef<PianoRollClipboard | null>(null);
  const lastPreviewSyncMsRef = useRef<number>(0);
  const rafIdRef = useRef<number | null>(null);
  const previewVoiceRef = useRef<{
    channel: number;
    pitch: number;
    isDrum: boolean;
    timer: number | null;
  } | null>(null);
  const lastAutoScrolledTrackIdRef = useRef<string | null>(null);
  const lastHandledFocusSeqRef = useRef<number | null>(null);
  const rulerScrubRef = useRef(false);
  const chordPaletteRef = useRef<ChordPaletteDrawerHandle | null>(null);

  // Live snapshot ref so rAF draw & event handlers always read fresh state without re-binding listeners
  const latestRef = useRef({
    selectedTrack,
    isMidiTrack,
    instrument,
    isDrum,
    rows,
    visiblePitches,
    ghostNotes,
    selectedIdsSet,
    zoomX,
    rowHeight,
    totalBars,
    totalGridWidth,
    totalRowsHeight,
    snapDivision,
    foldToScale,
    scaleHighlightActive,
    loopEnabled,
    loopStartBeat,
    loopEndBeat,
    isPlaying,
    tool,
    sidebarWidth,
    velocityLaneOpen,
  });
  latestRef.current = {
    selectedTrack,
    isMidiTrack,
    instrument,
    isDrum,
    rows,
    visiblePitches,
    ghostNotes,
    selectedIdsSet,
    zoomX,
    rowHeight,
    totalBars,
    totalGridWidth,
    totalRowsHeight,
    snapDivision,
    foldToScale,
    scaleHighlightActive,
    loopEnabled,
    loopStartBeat,
    loopEndBeat,
    isPlaying,
    tool,
    sidebarWidth,
    velocityLaneOpen,
  };

  // Live note preview management — guarantees zero stuck notes (Review Focus #4)
  const releasePreviewNote = useCallback(() => {
    const active = previewVoiceRef.current;
    if (!active) return;
    if (active.timer !== null) {
      window.clearTimeout(active.timer);
    }
    if (!active.isDrum) {
      audioApi.noteOff(active.channel, active.pitch);
    }
    previewVoiceRef.current = null;
    setActivePreviewPitch(null);
  }, []);

  const triggerPreviewNote = useCallback(
    (pitch: number, velocity = 104, autoReleaseMs?: number) => {
      const { selectedTrack: track, instrument: inst } = latestRef.current;
      if (!track || !inst) return;
      chordPaletteRef.current?.stopPreview();
      releasePreviewNote();
      const clampedPitch = Math.max(0, Math.min(127, Math.round(pitch)));
      const clampedVel = Math.max(1, Math.min(127, Math.round(velocity)));
      audioApi.noteOn(
        track.midiChannel,
        clampedPitch,
        clampedVel,
        inst.program,
        inst.isDrum,
        inst.bank
      );
      setActivePreviewPitch(clampedPitch);
      let timer: number | null = null;
      if (autoReleaseMs && !inst.isDrum) {
        timer = window.setTimeout(() => {
          releasePreviewNote();
        }, autoReleaseMs);
      }
      previewVoiceRef.current = {
        channel: track.midiChannel,
        pitch: clampedPitch,
        isDrum: inst.isDrum,
        timer,
      };
    },
    [releasePreviewNote]
  );

  // Close Chord Palette automatically when switching to a Drum or Audio-active track
  useEffect(() => {
    if (isDrum || !isMidiTrack) {
      setChordPaletteOpen(false);
    }
  }, [isDrum, isMidiTrack]);

  // Release preview voices on blur, track change, or unmount
  useEffect(() => {
    window.addEventListener("blur", releasePreviewNote);
    return () => {
      window.removeEventListener("blur", releasePreviewNote);
      releasePreviewNote();
    };
  }, [releasePreviewNote, selectedTrackId]);

  const throttledLiveSync = useCallback(
    (trackId: string, notes: TrackNote[]) => {
      if (!latestRef.current.isPlaying) return;
      const now = performance.now();
      if (now - lastPreviewSyncMsRef.current < 60) return;
      lastPreviewSyncMsRef.current = now;
      previewTrackNotesSync(trackId, notes);
    },
    [previewTrackNotesSync]
  );

  // Master rAF draw routine for Ruler + Main Piano Roll Canvas + Velocity Lane Canvas
  const renderAll = useCallback(() => {
    rafIdRef.current = null;
    const state = latestRef.current;
    const scroller = scrollerRef.current;
    const mainCanvas = mainCanvasRef.current;
    if (!scroller || !mainCanvas || !state.selectedTrack || !state.isMidiTrack) {
      return;
    }

    const { width: viewportW, height: viewportH } = computeCanvasViewportSize(
      scroller.clientWidth,
      scroller.clientHeight,
      state.sidebarWidth,
      state.totalGridWidth,
      state.totalRowsHeight
    );
    const maxScrollLeft = Math.max(0, state.totalGridWidth - viewportW);
    const maxScrollTop = Math.max(0, state.totalRowsHeight - viewportH);
    const scrollLeft = Math.max(0, Math.min(maxScrollLeft, scroller.scrollLeft));
    const scrollTop = Math.max(0, Math.min(maxScrollTop, scroller.scrollTop));
    const activeNotes = draftNotesRef.current ?? state.selectedTrack.notes;
    const activeSelection = draftSelectedIdsRef.current ?? state.selectedIdsSet;

    mainCanvas.style.transform = `translate3d(${scrollLeft}px, ${scrollTop}px, 0)`;
    drawPianoRollCanvas({
      canvas: mainCanvas,
      viewportWidth: viewportW,
      viewportHeight: viewportH,
      scrollLeft,
      scrollTop,
      zoomX: state.zoomX,
      rowHeight: state.rowHeight,
      totalBars: state.totalBars,
      snapDivision: state.snapDivision,
      rows: state.rows,
      notes: activeNotes,
      ghostNotes: state.ghostNotes,
      selectedIds: activeSelection,
      trackColor: state.selectedTrack.color,
      loopEnabled: state.loopEnabled,
      loopStartBeat: state.loopStartBeat,
      loopEndBeat: state.loopEndBeat,
      scaleHighlightActive: state.scaleHighlightActive,
      marqueeRect: marqueeRef.current,
      slicePreviewBeat: slicePreviewBeatRef.current,
      hoverNoteId: hoverRef.current.noteId,
      hoverZone: hoverRef.current.zone,
      playheadBeat: playheadBeatRef.current,
    });

    // Ruler canvas
    const rulerCanvas = rulerCanvasRef.current;
    const rulerWrap = rulerWrapRef.current;
    if (rulerCanvas && rulerWrap) {
      const rw = Math.max(160, Math.min(4096, Math.ceil(rulerWrap.clientWidth)));
      const rh = Math.max(24, Math.min(4096, Math.ceil(rulerWrap.clientHeight)));
      const dpr = Math.min(window.devicePixelRatio || 1, 2);
      const targetW = Math.ceil(rw * dpr);
      const targetH = Math.ceil(rh * dpr);
      if (rulerCanvas.width !== targetW || rulerCanvas.height !== targetH) {
        rulerCanvas.width = targetW;
        rulerCanvas.height = targetH;
      }
      rulerCanvas.style.width = `${rw}px`;
      rulerCanvas.style.height = `${rh}px`;
      const rctx = rulerCanvas.getContext("2d");
      if (rctx) {
        rctx.setTransform(dpr, 0, 0, dpr, 0, 0);
        rctx.fillStyle = "#171A21";
        rctx.fillRect(0, 0, rw, rh);

        // Active loop bracket
        if (state.loopEnabled && state.loopEndBeat > state.loopStartBeat) {
          const lx1 = state.loopStartBeat * state.zoomX - scrollLeft;
          const lx2 = state.loopEndBeat * state.zoomX - scrollLeft;
          if (lx2 >= 0 && lx1 <= rw) {
            rctx.fillStyle = "rgba(245, 158, 11, 0.2)";
            rctx.fillRect(Math.max(0, lx1), 0, Math.min(rw, lx2) - Math.max(0, lx1), rh);
            rctx.fillStyle = "#F59E0B";
            rctx.fillRect(Math.max(0, lx1), 0, Math.min(rw, lx2) - Math.max(0, lx1), 2);
          }
        }

        // Beat ticks when zoomed in enough
        if (state.zoomX >= 48) {
          const totalRulerBeats = Math.max(1, state.totalBars * BEATS_PER_BAR);
          const firstBeat = Math.max(1, Math.floor(scrollLeft / state.zoomX));
          const lastBeat = Math.min(
            totalRulerBeats - 1,
            Math.ceil((scrollLeft + rw) / state.zoomX)
          );
          rctx.strokeStyle = "rgba(96, 110, 138, 0.38)";
          rctx.lineWidth = 1;
          rctx.beginPath();
          for (let beat = firstBeat; beat <= lastBeat; beat++) {
            if (beat % BEATS_PER_BAR === 0) continue;
            const bx = Math.floor(beat * state.zoomX - scrollLeft) + 0.5;
            rctx.moveTo(bx, rh - 5);
            rctx.lineTo(bx, rh);
          }
          rctx.stroke();
        }

        const barWidth = BEATS_PER_BAR * state.zoomX;
        const firstBar = Math.max(0, Math.floor(scrollLeft / barWidth));
        const lastBar = Math.min(
          state.totalBars,
          Math.ceil((scrollLeft + rw) / barWidth)
        );
        rctx.strokeStyle = "rgba(96, 110, 138, 0.7)";
        rctx.fillStyle = "#9AA3B5";
        rctx.font = "600 10px ui-monospace, SFMono-Regular, Menlo, monospace";
        rctx.textBaseline = "middle";
        rctx.lineWidth = 1;
        for (let bar = firstBar; bar <= lastBar; bar++) {
          const x = Math.floor(bar * barWidth - scrollLeft) + 0.5;
          rctx.beginPath();
          rctx.moveTo(x, rh - 10);
          rctx.lineTo(x, rh);
          rctx.stroke();
          rctx.fillText(`${bar + 1}`, x + 4, rh * 0.5);
        }

        // Playhead triangle
        const px = playheadBeatRef.current * state.zoomX - scrollLeft;
        if (px >= -8 && px <= rw + 8) {
          rctx.fillStyle = "#FF5A4E";
          rctx.beginPath();
          rctx.moveTo(px - 5, 0);
          rctx.lineTo(px + 5, 0);
          rctx.lineTo(px, 8);
          rctx.closePath();
          rctx.fill();
          rctx.fillRect(Math.round(px) - 1, 6, 2, rh - 6);
        }
      }
    }

    // Velocity lane canvas
    if (state.velocityLaneOpen) {
      const velCanvas = velocityCanvasRef.current;
      const velWrap = velocityWrapRef.current;
      if (velCanvas && velWrap) {
        drawVelocityLaneCanvas({
          canvas: velCanvas,
          viewportWidth: Math.max(160, velWrap.clientWidth),
          viewportHeight: Math.max(48, velWrap.clientHeight),
          scrollLeft,
          zoomX: state.zoomX,
          totalBars: state.totalBars,
          notes: activeNotes,
          visiblePitches: state.visiblePitches,
          selectedIds: activeSelection,
          trackColor: state.selectedTrack.color,
          hoverNoteId: hoverRef.current.noteId,
          activeVelocityLabel: activeVelocityLabelRef.current,
          playheadBeat: playheadBeatRef.current,
        });
      }
    }
  }, []);

  const scheduleRender = useCallback(() => {
    if (rafIdRef.current !== null) return;
    rafIdRef.current = window.requestAnimationFrame(renderAll);
  }, [renderAll]);

  // Redraw when React-level state updates
  useEffect(() => {
    scheduleRender();
  }, [
    scheduleRender,
    selectedTrack,
    isMidiTrack,
    rows,
    ghostNotes,
    selectedIdsSet,
    zoomX,
    rowHeight,
    totalBars,
    snapDivision,
    scaleHighlightActive,
    loopEnabled,
    loopStartBeat,
    loopEndBeat,
    velocityLaneOpen,
    chordPaletteOpen,
    expanded,
  ]);

  // Subscribe to scroll, resize, and 60fps playbackClock outside React state
  useEffect(() => {
    const scroller = scrollerRef.current;
    const velWrap = velocityWrapRef.current;
    const rulerWrap = rulerWrapRef.current;

    const onScroll = () => scheduleRender();
    scroller?.addEventListener("scroll", onScroll, { passive: true });

    const ro =
      typeof ResizeObserver !== "undefined"
        ? new ResizeObserver(() => scheduleRender())
        : null;
    if (ro) {
      if (scroller) ro.observe(scroller);
      if (velWrap) ro.observe(velWrap);
      if (rulerWrap) ro.observe(rulerWrap);
    }

    const unsubClock = playbackClock.subscribe((beat) => {
      playheadBeatRef.current = beat;
      scheduleRender();
    });

    return () => {
      scroller?.removeEventListener("scroll", onScroll);
      ro?.disconnect();
      unsubClock();
      if (rafIdRef.current !== null) {
        window.cancelAnimationFrame(rafIdRef.current);
        rafIdRef.current = null;
      }
    };
  }, [scheduleRender, isMidiTrack, velocityLaneOpen]);

  // Strip hidden out-of-scale notes from selection when Fold to Scale activates or key changes
  useEffect(() => {
    if (!visiblePitches || !selectedTrack || selectedNoteIds.length === 0) return;
    const kept = filterVisibleNoteIds(
      selectedTrack.notes,
      selectedNoteIds,
      visiblePitches
    );
    if (kept.length !== selectedNoteIds.length) {
      selectNotes(kept);
    }
  }, [visiblePitches, selectedTrack, selectedNoteIds, selectNotes]);

  // Native non-passive wheel listener so Ctrl+Wheel and Alt+Wheel cleanly block browser zoom/scroll
  useEffect(() => {
    const scroller = scrollerRef.current;
    if (!scroller) return;
    const onWheel = (e: WheelEvent) => {
      if (e.ctrlKey) {
        e.preventDefault();
        const factor = e.deltaY < 0 ? 1.15 : 0.87;
        setZoomX((z) => Math.round(Math.max(32, Math.min(240, z * factor))));
      } else if (e.altKey) {
        e.preventDefault();
        const delta = e.deltaY < 0 ? 2 : -2;
        if (latestRef.current.isDrum) {
          setDrumRowHeight((h) => Math.max(16, Math.min(36, h + delta)));
        } else {
          setMelodicRowHeight((h) => Math.max(12, Math.min(32, h + delta)));
        }
      }
    };
    scroller.addEventListener("wheel", onWheel, { passive: false });
    return () => scroller.removeEventListener("wheel", onWheel);
  }, [isMidiTrack]);

  // Center scroll when switching track or responding once to a new double-click focus request
  useEffect(() => {
    const scroller = scrollerRef.current;
    const state = latestRef.current;
    if (!scroller || !selectedTrack || !isMidiTrack || state.rows.length === 0) return;

    const focusSeq =
      pianoRollFocusRequest && pianoRollFocusRequest.trackId === selectedTrack.id
        ? pianoRollFocusRequest.seq
        : null;
    const trackChanged = lastAutoScrolledTrackIdRef.current !== selectedTrack.id;
    if (!shouldApplyFocusScroll(focusSeq, lastHandledFocusSeqRef.current, trackChanged)) {
      return;
    }

    lastAutoScrolledTrackIdRef.current = selectedTrack.id;
    if (focusSeq !== null) {
      lastHandledFocusSeqRef.current = focusSeq;
    }

    const matchesFocus = focusSeq !== null && pianoRollFocusRequest !== null;
    let targetRowIdx: number;
    if (matchesFocus && typeof pianoRollFocusRequest.pitch === "number") {
      const idx = state.rows.findIndex((r) => r.pitch === pianoRollFocusRequest.pitch);
      targetRowIdx =
        idx >= 0
          ? idx
          : computeDefaultScrollRowIndex(
              selectedTrack.notes,
              state.rows,
              selectedTrack.octave
            );
    } else {
      targetRowIdx = computeDefaultScrollRowIndex(
        selectedTrack.notes,
        state.rows,
        selectedTrack.octave
      );
    }

    const desiredTop = Math.max(
      0,
      targetRowIdx * state.rowHeight - Math.max(80, scroller.clientHeight) * 0.45
    );
    scroller.scrollTop = desiredTop;

    if (matchesFocus && typeof pianoRollFocusRequest.beat === "number") {
      const desiredLeft = Math.max(
        0,
        pianoRollFocusRequest.beat * state.zoomX -
          Math.max(120, scroller.clientWidth - state.sidebarWidth) * 0.3
      );
      scroller.scrollLeft = desiredLeft;
    }
    scheduleRender();
  }, [
    selectedTrack?.id,
    isMidiTrack,
    pianoRollFocusRequest?.seq,
    scheduleRender,
  ]);

  // Keyboard shortcuts while Piano Roll is active
  useEffect(() => {
    if (!isMidiTrack) return;

    const onKeyDown = (e: KeyboardEvent) => {
      if (e.defaultPrevented) return;
      if (shouldIgnoreStudioShortcut(e.target)) return;
      const state = latestRef.current;
      const track = state.selectedTrack;
      if (!track || !state.isMidiTrack) return;

      const mod = e.ctrlKey || e.metaKey;
      const lower = e.key.toLowerCase();

      // Tool hotkeys (no modifier)
      if (!mod && !e.altKey && !e.shiftKey && !e.repeat) {
        if (e.key === "1") {
          setTool("smart");
          return;
        }
        if (e.key === "2") {
          setTool("select");
          return;
        }
        if (e.key === "3") {
          setTool("slice");
          return;
        }
        if (e.key === "Escape") {
          if (chordPaletteRef.current?.isPreviewActive()) {
            e.preventDefault();
            chordPaletteRef.current.stopPreview();
            return;
          }
          if (state.selectedIdsSet.size > 0) {
            e.preventDefault();
            selectNotes([]);
          }
          return;
        }
      }

      // Select all (respecting Fold to Scale visibility)
      if (mod && lower === "a") {
        e.preventDefault();
        const allVisibleIds = filterVisibleNoteIds(
          track.notes,
          track.notes.map((n) => n.id),
          state.visiblePitches
        );
        selectNotes(allVisibleIds);
        return;
      }

      // Copy (respecting Fold to Scale visibility)
      if (mod && lower === "c") {
        if (state.selectedIdsSet.size === 0) return;
        e.preventDefault();
        clipboardRef.current = copyNotesToClipboard(
          track.notes,
          state.selectedIdsSet,
          state.visiblePitches
        );
        return;
      }

      // Paste at playhead (snapped)
      if (mod && lower === "v") {
        if (e.repeat || !clipboardRef.current || clipboardRef.current.notes.length === 0) return;
        e.preventDefault();
        const pasteBeat = snapBeatToGrid(
          playbackClock.getBeat(),
          state.snapDivision,
          false
        );
        const pasted = pasteNotesFromClipboard(
          clipboardRef.current,
          pasteBeat,
          state.isDrum,
          makePianoRollNoteId
        );
        commitTrackNotes(track.id, [...track.notes, ...pasted], {
          selectedNoteIds: pasted.map((n) => n.id),
          toast: `Pasted ${pasted.length} note${pasted.length === 1 ? "" : "s"}`,
        });
        return;
      }

      // Duplicate (respecting Fold to Scale visibility)
      if (mod && lower === "d") {
        if (e.repeat || state.selectedIdsSet.size === 0) return;
        e.preventDefault();
        const dup = duplicateSelectedNotes(
          track.notes,
          state.selectedIdsSet,
          state.isDrum,
          makePianoRollNoteId,
          state.visiblePitches
        );
        if (dup.duplicatedIds.length > 0) {
          commitTrackNotes(track.id, dup.nextNotes, {
            selectedNoteIds: dup.duplicatedIds,
          });
        }
        return;
      }

      // Transpose Up/Down (±1 semitone, drum row, or scale step when folded; Shift = ±1 octave for melodic)
      if (
        (e.key === "ArrowUp" || e.key === "ArrowDown") &&
        state.selectedIdsSet.size > 0 &&
        !mod &&
        !e.altKey
      ) {
        e.preventDefault();
        const dir = e.key === "ArrowUp" ? 1 : -1;
        const useFoldStep = !e.shiftKey && state.foldToScale && !state.isDrum;
        const steps = e.shiftKey && !state.isDrum ? dir * 12 : dir;
        const nextNotes = transposeSelectedNotes(
          track.notes,
          state.selectedIdsSet,
          steps,
          state.rows,
          useFoldStep,
          state.isDrum,
          state.visiblePitches
        );
        if (nextNotes !== track.notes) {
          commitTrackNotes(track.id, nextNotes);
          const lead = nextNotes.find(
            (n) =>
              state.selectedIdsSet.has(n.id) &&
              (!state.visiblePitches || state.visiblePitches.has(n.pitch))
          );
          if (lead) triggerPreviewNote(lead.pitch, lead.velocity, 180);
        }
      }
    };

    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [isMidiTrack, selectNotes, commitTrackNotes, triggerPreviewNote]);

  // Coordinate helpers for the grid
  const getGridCoords = (clientX: number, clientY: number) => {
    const grid = gridContainerRef.current;
    const scroller = scrollerRef.current;
    if (!grid || !scroller) return null;
    const rect = grid.getBoundingClientRect();
    const localX = Math.max(0, clientX - rect.left);
    const localY = Math.max(0, clientY - rect.top);
    const beat = localX / latestRef.current.zoomX;
    const rowIndex = Math.max(
      0,
      Math.min(
        latestRef.current.rows.length - 1,
        Math.floor(localY / latestRef.current.rowHeight)
      )
    );
    return {
      localX,
      localY,
      viewX: localX - scroller.scrollLeft,
      viewY: localY - scroller.scrollTop,
      beat,
      rowIndex,
    };
  };

  // Grid pointer interaction (Smart Tool / Select / Slice / Right-Click Erase)
  const handleGridPointerDown = (e: React.PointerEvent<HTMLDivElement>) => {
    const state = latestRef.current;
    const track = state.selectedTrack;
    if (!track || !state.isMidiTrack || state.rows.length === 0) return;

    const coords = getGridCoords(e.clientX, e.clientY);
    if (!coords) return;

    // Right-click erase (single click or sweep)
    if (e.button === 2) {
      e.preventDefault();
      e.currentTarget.setPointerCapture(e.pointerId);
      const hit = hitTestNote(
        track.notes,
        coords.beat,
        coords.rowIndex,
        state.rows,
        state.zoomX
      );
      const workingNotes = hit
        ? track.notes.filter((n) => n.id !== hit.note.id)
        : [...track.notes];
      dragRef.current = {
        kind: "erase",
        pointerId: e.pointerId,
        workingNotes,
        erasedAny: Boolean(hit),
      };
      if (hit) {
        draftNotesRef.current = workingNotes;
        throttledLiveSync(track.id, workingNotes);
        scheduleRender();
      }
      return;
    }

    if (e.button !== 0) return;
    e.preventDefault();
    e.currentTarget.setPointerCapture(e.pointerId);

    // Slice tool (hit-tests snapped cutBeat to match the visual guide)
    if (state.tool === "slice") {
      const { cutBeat, hit } = resolveSliceHit(
        track.notes,
        coords.beat,
        coords.rowIndex,
        state.rows,
        state.zoomX,
        state.snapDivision,
        e.altKey
      );
      slicePreviewBeatRef.current = cutBeat;
      let workingNotes = track.notes;
      const slicedNoteIds = new Set<string>();
      let slicedAny = false;
      if (hit) {
        const res = sliceNotesAtBeat(
          workingNotes,
          cutBeat,
          new Set([hit.note.id]),
          makePianoRollNoteId
        );
        if (res.slicedCount > 0) {
          workingNotes = res.nextNotes;
          slicedNoteIds.add(hit.note.id);
          slicedAny = true;
        }
      }
      dragRef.current = {
        kind: "slice",
        pointerId: e.pointerId,
        cutBeat,
        workingNotes,
        slicedNoteIds,
        slicedAny,
      };
      if (slicedAny) {
        draftNotesRef.current = workingNotes;
        throttledLiveSync(track.id, workingNotes);
      }
      scheduleRender();
      return;
    }

    const hit = hitTestNote(
      track.notes,
      coords.beat,
      coords.rowIndex,
      state.rows,
      state.zoomX
    );

    // Select tool OR Shift/Ctrl+Drag on empty space -> Marquee box selection
    if (state.tool === "select" || (!hit && (e.shiftKey || e.ctrlKey || e.metaKey))) {
      const additive = e.shiftKey;
      const baseSelectedIds = additive ? Array.from(state.selectedIdsSet) : [];
      if (hit && state.tool === "select") {
        const nextSet = new Set(baseSelectedIds);
        if (additive && nextSet.has(hit.note.id)) {
          nextSet.delete(hit.note.id);
        } else {
          nextSet.add(hit.note.id);
        }
        selectNotes(Array.from(nextSet));
        return;
      }
      dragRef.current = {
        kind: "marquee",
        pointerId: e.pointerId,
        startBeat: coords.beat,
        startRow: coords.rowIndex,
        startLocalX: coords.localX,
        startLocalY: coords.localY,
        additive,
        baseSelectedIds,
      };
      marqueeRef.current = {
        x1: coords.viewX,
        y1: coords.viewY,
        x2: coords.viewX,
        y2: coords.viewY,
      };
      draftSelectedIdsRef.current = new Set(baseSelectedIds);
      scheduleRender();
      return;
    }

    // Smart Tool on an existing note -> Move or Resize
    if (hit) {
      let activeSelection: Set<string>;
      if (e.shiftKey) {
        activeSelection = new Set(state.selectedIdsSet);
        if (activeSelection.has(hit.note.id) && activeSelection.size > 1) {
          activeSelection.delete(hit.note.id);
          selectNotes(Array.from(activeSelection));
          return;
        }
        activeSelection.add(hit.note.id);
        selectNotes(Array.from(activeSelection));
      } else if (state.selectedIdsSet.has(hit.note.id)) {
        activeSelection = new Set(state.selectedIdsSet);
      } else {
        activeSelection = new Set([hit.note.id]);
        selectNotes([hit.note.id]);
      }

      if (hit.zone === "left" || hit.zone === "right") {
        dragRef.current = {
          kind: "resize",
          pointerId: e.pointerId,
          edge: hit.zone,
          startBeat: coords.beat,
          anchorNoteId: hit.note.id,
          originNotes: track.notes,
          selectedSet: activeSelection,
          resized: false,
        };
      } else {
        triggerPreviewNote(hit.note.pitch, hit.note.velocity, 160);
        dragRef.current = {
          kind: "move",
          pointerId: e.pointerId,
          startBeat: coords.beat,
          startRow: coords.rowIndex,
          anchorNoteId: hit.note.id,
          lastAnchorPitch: hit.note.pitch,
          originNotes: track.notes,
          selectedSet: activeSelection,
          moved: false,
        };
      }
      return;
    }

    // Smart Tool on empty grid -> Create new note & allow live length drag
    const row = state.rows[coords.rowIndex];
    const startBeat = floorBeatToGrid(coords.beat, state.snapDivision, e.altKey);
    const defaultDur = state.isDrum
      ? 0.25
      : Math.max(MIN_NOTE_DURATION_BEATS, lastUsedDurationRef.current);
    const newId = makePianoRollNoteId();
    const created: TrackNote = {
      id: newId,
      pitch: row.pitch,
      startBeat,
      durationBeats: defaultDur,
      velocity: 102,
      label: state.isDrum
        ? pianoRollDrumLabel(row.pitch)
        : midiToNoteName(row.pitch),
    };
    const nextNotes = [...track.notes, created];
    draftNotesRef.current = nextNotes;
    draftSelectedIdsRef.current = new Set([newId]);
    dragRef.current = {
      kind: "draw",
      pointerId: e.pointerId,
      noteId: newId,
      anchorStartBeat: startBeat,
      pitch: row.pitch,
      originNotes: track.notes,
    };
    triggerPreviewNote(row.pitch, 102);
    throttledLiveSync(track.id, nextNotes);
    scheduleRender();
  };

  const handleGridPointerMove = (e: React.PointerEvent<HTMLDivElement>) => {
    const state = latestRef.current;
    const track = state.selectedTrack;
    if (!track || !state.isMidiTrack || state.rows.length === 0) return;

    const coords = getGridCoords(e.clientX, e.clientY);
    if (!coords) return;

    const active = dragRef.current;
    if (!active) {
      // Hover feedback
      if (state.tool === "slice") {
        slicePreviewBeatRef.current = snapBeatToGrid(
          coords.beat,
          state.snapDivision,
          e.altKey
        );
        hoverRef.current = { noteId: null, zone: null };
        if (cursorStyle !== "col-resize") setCursorStyle("col-resize");
        scheduleRender();
        return;
      }

      if (slicePreviewBeatRef.current !== null) {
        slicePreviewBeatRef.current = null;
      }

      const hit = hitTestNote(
        track.notes,
        coords.beat,
        coords.rowIndex,
        state.rows,
        state.zoomX
      );
      const prev = hoverRef.current;
      const nextId = hit?.note.id ?? null;
      const nextZone = hit?.zone ?? null;
      if (prev.noteId !== nextId || prev.zone !== nextZone) {
        hoverRef.current = { noteId: nextId, zone: nextZone };
        const nextCursor =
          state.tool === "select"
            ? "crosshair"
            : nextZone === "left" || nextZone === "right"
              ? "ew-resize"
              : nextZone === "body"
                ? "grab"
                : "crosshair";
        setCursorStyle(nextCursor);
        scheduleRender();
      }
      return;
    }

    if (active.kind === "draw") {
      if (!state.isDrum) {
        const endBeat = snapBeatToGrid(coords.beat, state.snapDivision, e.altKey);
        const dragDur = endBeat - active.anchorStartBeat;
        if (dragDur >= MIN_NOTE_DURATION_BEATS) {
          const updated = (draftNotesRef.current ?? active.originNotes).map((n) =>
            n.id === active.noteId ? { ...n, durationBeats: dragDur } : n
          );
          draftNotesRef.current = updated;
          lastUsedDurationRef.current = dragDur;
          throttledLiveSync(track.id, updated);
          scheduleRender();
        }
      }
      return;
    }

    if (active.kind === "move") {
      const deltaBeat = coords.beat - active.startBeat;
      const deltaRow = coords.rowIndex - active.startRow;
      const nextNotes = moveSelectedNotes(
        active.originNotes,
        active.selectedSet,
        deltaBeat,
        deltaRow,
        state.rows,
        state.snapDivision,
        e.altKey,
        state.isDrum
      );
      if (nextNotes !== active.originNotes) {
        active.moved = true;
      }
      draftNotesRef.current = nextNotes;
      const anchorAfter = nextNotes.find((n) => n.id === active.anchorNoteId);
      if (anchorAfter && anchorAfter.pitch !== active.lastAnchorPitch) {
        active.lastAnchorPitch = anchorAfter.pitch;
        triggerPreviewNote(anchorAfter.pitch, anchorAfter.velocity, 160);
      }
      throttledLiveSync(track.id, nextNotes);
      scheduleRender();
      return;
    }

    if (active.kind === "resize") {
      const deltaBeat = coords.beat - active.startBeat;
      const nextNotes = resizeSelectedNotes(
        active.originNotes,
        active.selectedSet,
        active.edge,
        deltaBeat,
        state.snapDivision,
        e.altKey,
        state.visiblePitches
      );
      if (nextNotes !== active.originNotes) {
        active.resized = true;
      }
      draftNotesRef.current = nextNotes;
      throttledLiveSync(track.id, nextNotes);
      scheduleRender();
      return;
    }

    if (active.kind === "marquee") {
      const scroller = scrollerRef.current;
      const sl = scroller?.scrollLeft ?? 0;
      const st = scroller?.scrollTop ?? 0;
      marqueeRef.current = {
        x1: active.startLocalX - sl,
        y1: active.startLocalY - st,
        x2: coords.localX - sl,
        y2: coords.localY - st,
      };
      const inside = findNotesInMarquee(
        track.notes,
        active.startBeat,
        coords.beat,
        active.startRow,
        coords.rowIndex,
        state.rows
      );
      const nextSel = new Set(active.additive ? active.baseSelectedIds : []);
      for (const id of inside) nextSel.add(id);
      draftSelectedIdsRef.current = nextSel;
      scheduleRender();
      return;
    }

    if (active.kind === "erase") {
      const hit = hitTestNote(
        active.workingNotes,
        coords.beat,
        coords.rowIndex,
        state.rows,
        state.zoomX
      );
      if (hit) {
        active.workingNotes = active.workingNotes.filter(
          (n) => n.id !== hit.note.id
        );
        active.erasedAny = true;
        draftNotesRef.current = active.workingNotes;
        throttledLiveSync(track.id, active.workingNotes);
        scheduleRender();
      }
      return;
    }

    if (active.kind === "slice") {
      const hit = hitTestNote(
        active.workingNotes,
        active.cutBeat,
        coords.rowIndex,
        state.rows,
        state.zoomX
      );
      if (hit && !active.slicedNoteIds.has(hit.note.id)) {
        const res = sliceNotesAtBeat(
          active.workingNotes,
          active.cutBeat,
          new Set([hit.note.id]),
          makePianoRollNoteId
        );
        if (res.slicedCount > 0) {
          active.workingNotes = res.nextNotes;
          active.slicedNoteIds.add(hit.note.id);
          active.slicedAny = true;
          draftNotesRef.current = active.workingNotes;
          throttledLiveSync(track.id, active.workingNotes);
          scheduleRender();
        }
      }
    }
  };

  const finishGridPointer = () => {
    const active = dragRef.current;
    dragRef.current = null;
    releasePreviewNote();
    if (!active) return;

    const state = latestRef.current;
    const track = state.selectedTrack;
    const draftNotes = draftNotesRef.current;
    const draftSel = draftSelectedIdsRef.current;

    draftNotesRef.current = null;
    draftSelectedIdsRef.current = null;
    marqueeRef.current = null;

    if (!track || !state.isMidiTrack) {
      scheduleRender();
      return;
    }

    if (active.kind === "draw" && draftNotes) {
      const created = draftNotes.find((n) => n.id === active.noteId);
      if (created && !state.isDrum) {
        lastUsedDurationRef.current = created.durationBeats;
      }
      commitTrackNotes(track.id, draftNotes, {
        selectedNoteIds: [active.noteId],
      });
    } else if (active.kind === "move" && active.moved && draftNotes) {
      commitTrackNotes(track.id, draftNotes);
    } else if (active.kind === "resize" && active.resized && draftNotes) {
      const anchor = draftNotes.find((n) => n.id === active.anchorNoteId);
      if (anchor && !state.isDrum) {
        lastUsedDurationRef.current = anchor.durationBeats;
      }
      commitTrackNotes(track.id, draftNotes);
    } else if (active.kind === "marquee" && draftSel) {
      selectNotes(Array.from(draftSel));
    } else if (active.kind === "erase" && active.erasedAny) {
      const remainingIds = new Set(active.workingNotes.map((n) => n.id));
      const keptSel = Array.from(state.selectedIdsSet).filter((id) =>
        remainingIds.has(id)
      );
      commitTrackNotes(track.id, active.workingNotes, {
        selectedNoteIds: keptSel,
      });
    } else if (active.kind === "slice" && active.slicedAny) {
      commitTrackNotes(track.id, active.workingNotes);
    }

    scheduleRender();
  };

  const cancelGridPointer = () => {
    const active = dragRef.current;
    dragRef.current = null;
    releasePreviewNote();
    const hadDraft = draftNotesRef.current !== null;
    draftNotesRef.current = null;
    draftSelectedIdsRef.current = null;
    marqueeRef.current = null;

    if (active && hadDraft) {
      const state = latestRef.current;
      if (state.isPlaying && state.selectedTrack && state.isMidiTrack) {
        previewTrackNotesSync(state.selectedTrack.id, state.selectedTrack.notes);
      }
    }
    scheduleRender();
  };

  const handleGridPointerLeave = () => {
    if (dragRef.current) return;
    if (hoverRef.current.noteId !== null || slicePreviewBeatRef.current !== null) {
      hoverRef.current = { noteId: null, zone: null };
      slicePreviewBeatRef.current = null;
      scheduleRender();
    }
  };

  // Ruler click & drag scrubbing
  const seekFromRulerClientX = (clientX: number) => {
    const scroller = scrollerRef.current;
    const wrap = rulerWrapRef.current;
    if (!scroller || !wrap) return;
    const rect = wrap.getBoundingClientRect();
    const beat = Math.max(
      0,
      (scroller.scrollLeft + (clientX - rect.left)) / latestRef.current.zoomX
    );
    void seekToBeat(beat);
  };

  const handleRulerPointerDown = (e: React.PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0) return;
    e.preventDefault();
    e.currentTarget.setPointerCapture(e.pointerId);
    rulerScrubRef.current = true;
    seekFromRulerClientX(e.clientX);
  };

  const handleRulerPointerMove = (e: React.PointerEvent<HTMLDivElement>) => {
    if (!rulerScrubRef.current) return;
    seekFromRulerClientX(e.clientX);
  };

  const handleRulerPointerUp = () => {
    rulerScrubRef.current = false;
  };

  // Velocity lane pointer sweep
  const velocityCoordsFromEvent = (e: React.PointerEvent<HTMLCanvasElement>) => {
    const scroller = scrollerRef.current;
    const wrap = velocityWrapRef.current;
    if (!scroller || !wrap) return null;
    const rect = wrap.getBoundingClientRect();
    const x = Math.max(0, Math.min(rect.width, e.clientX - rect.left));
    const y = Math.max(0, Math.min(rect.height, e.clientY - rect.top));
    const beat = (scroller.scrollLeft + x) / latestRef.current.zoomX;
    const topPad = 10;
    const bottomPad = 6;
    const usableH = Math.max(12, rect.height - topPad - bottomPad);
    const norm = Math.max(0, Math.min(1, 1 - (y - topPad) / usableH));
    const velocity = Math.max(1, Math.min(127, Math.round(1 + norm * 126)));
    return { x, y, beat, velocity };
  };

  const handleVelocityPointerDown = (e: React.PointerEvent<HTMLCanvasElement>) => {
    if (e.button !== 0) return;
    const state = latestRef.current;
    const track = state.selectedTrack;
    if (!track || !state.isMidiTrack) return;
    const coords = velocityCoordsFromEvent(e);
    if (!coords) return;

    e.preventDefault();
    e.currentTarget.setPointerCapture(e.pointerId);
    const hitWindowBeats = Math.max(0.06, 10 / state.zoomX);
    const swept = applyVelocitySweep(
      track.notes,
      state.selectedIdsSet,
      coords.beat,
      coords.beat,
      coords.velocity,
      hitWindowBeats,
      state.visiblePitches
    );
    velocityDragRef.current = {
      pointerId: e.pointerId,
      prevBeat: coords.beat,
      workingNotes: swept.nextNotes,
      changedAny: swept.changedIds.length > 0,
    };
    activeVelocityLabelRef.current = {
      x: coords.x,
      y: coords.y,
      velocity: coords.velocity,
    };
    if (swept.changedIds.length > 0) {
      draftNotesRef.current = swept.nextNotes;
      throttledLiveSync(track.id, swept.nextNotes);
    }
    scheduleRender();
  };

  const handleVelocityPointerMove = (e: React.PointerEvent<HTMLCanvasElement>) => {
    const active = velocityDragRef.current;
    if (!active) return;
    const state = latestRef.current;
    const track = state.selectedTrack;
    if (!track || !state.isMidiTrack) return;
    const coords = velocityCoordsFromEvent(e);
    if (!coords) return;

    const hitWindowBeats = Math.max(0.06, 10 / state.zoomX);
    const swept = applyVelocitySweep(
      active.workingNotes,
      state.selectedIdsSet,
      active.prevBeat,
      coords.beat,
      coords.velocity,
      hitWindowBeats,
      state.visiblePitches
    );
    active.prevBeat = coords.beat;
    active.workingNotes = swept.nextNotes;
    if (swept.changedIds.length > 0) {
      active.changedAny = true;
      draftNotesRef.current = swept.nextNotes;
      throttledLiveSync(track.id, swept.nextNotes);
    }
    activeVelocityLabelRef.current = {
      x: coords.x,
      y: coords.y,
      velocity: coords.velocity,
    };
    scheduleRender();
  };

  const finishVelocityPointer = () => {
    const active = velocityDragRef.current;
    velocityDragRef.current = null;
    activeVelocityLabelRef.current = null;
    const draftNotes = draftNotesRef.current;
    draftNotesRef.current = null;

    if (active && active.changedAny && draftNotes && latestRef.current.selectedTrack) {
      commitTrackNotes(latestRef.current.selectedTrack.id, draftNotes);
    }
    scheduleRender();
  };

  const cancelVelocityPointer = () => {
    const active = velocityDragRef.current;
    velocityDragRef.current = null;
    activeVelocityLabelRef.current = null;
    const hadDraft = draftNotesRef.current !== null;
    draftNotesRef.current = null;

    if (active && hadDraft) {
      const state = latestRef.current;
      if (state.isPlaying && state.selectedTrack && state.isMidiTrack) {
        previewTrackNotesSync(state.selectedTrack.id, state.selectedTrack.notes);
      }
    }
    scheduleRender();
  };

  // Toolbar handlers
  const handleChangeMusicalKey = (nextKey: string | null) => {
    setMusicalKey(nextKey);
    if (!nextKey) {
      setFoldToScale(false);
    }
  };

  const handleToggleScaleHighlight = () => {
    if (!musicalKey) {
      setMusicalKey("C Major");
      if (!highlightScaleKeys) toggleHighlightScaleKeys();
      return;
    }
    toggleHighlightScaleKeys();
  };

  const handleToggleFoldToScale = () => {
    if (!foldToScale && !musicalKey) {
      setMusicalKey("C Major");
    }
    setFoldToScale((prev) => !prev);
  };

  const handleQuantize = () => {
    if (!selectedTrack || !isMidiTrack || selectedTrack.notes.length === 0) return;
    const nextNotes = quantizeNotes(
      selectedTrack.notes,
      selectedIdsSet,
      snapDivision,
      quantizeStrength,
      visiblePitches
    );
    if (nextNotes === selectedTrack.notes) {
      useDawStore.getState().showToast("Notes are already aligned to the grid");
      return;
    }
    const targetLabel =
      selectedIdsSet.size > 0
        ? `${selectedIdsSet.size} selected note${selectedIdsSet.size === 1 ? "" : "s"}`
        : "track";
    commitTrackNotes(selectedTrack.id, nextNotes, {
      toast: `Quantized ${targetLabel} (${quantizeStrength === 1 ? "100% Exact" : "50% Tight"})`,
    });
  };

  const handleInsertProgression = useCallback(
    (progression: ResolvedProgression, rhythmStyle: ChordRhythmStyle) => {
      const state = latestRef.current;
      const track = state.selectedTrack;
      if (!track || !state.isMidiTrack || state.isDrum) return;

      const startBeat = resolveChordInsertStartBeat(
        track.notes.length,
        playbackClock.getBeat()
      );
      const insertedNotes = buildChordProgressionNotes({
        progression,
        rhythmStyle,
        startBeat,
        bpm,
        createId: makePianoRollNoteId,
      });
      if (insertedNotes.length === 0) return;

      const insertedIds = insertedNotes.map((n) => n.id);
      const startBar = Math.floor(startBeat / BEATS_PER_BAR) + 1;
      const foldHint =
        state.foldToScale && progression.hasBorrowedChords
          ? " — borrowed modal chords are hidden & unselected while Fold is on"
          : "";

      commitTrackNotes(track.id, [...track.notes, ...insertedNotes], {
        selectedNoteIds: insertedIds,
        toast: `Inserted ${progression.name} (${progression.keyLabel}) at Bar ${startBar}${foldHint}`,
      });

      // Scroll viewport to frame the newly inserted progression cleanly
      window.requestAnimationFrame(() => {
        const scroller = scrollerRef.current;
        const fresh = latestRef.current;
        if (!scroller || !fresh.selectedTrack) return;
        const targetRowIdx = computeDefaultScrollRowIndex(
          insertedNotes,
          fresh.rows,
          fresh.selectedTrack.octave
        );
        const desiredTop = Math.max(
          0,
          targetRowIdx * fresh.rowHeight -
            Math.max(80, scroller.clientHeight) * 0.45
        );
        scroller.scrollTop = desiredTop;

        const viewW = Math.max(120, scroller.clientWidth - fresh.sidebarWidth);
        const startX = startBeat * fresh.zoomX;
        if (
          startX < scroller.scrollLeft ||
          startX > scroller.scrollLeft + viewW * 0.7
        ) {
          scroller.scrollLeft = Math.max(0, startX - viewW * 0.12);
        }
        scheduleRender();
      });
    },
    [bpm, commitTrackNotes, scheduleRender]
  );

  // Non-MIDI / Smart Hybrid Audio-Active empty state (Review Focus #5)
  if (!selectedTrack || !isMidiTrack) {
    const isHybridAudio = selectedTrack?.hybridSourceMode === "audio";
    return (
      <div className="h-full w-full flex flex-col items-center justify-center gap-3 px-6 text-center bg-[#14171E]">
        <div className="w-10 h-10 rounded-xl bg-[#1E222B] border border-[#2E3442] flex items-center justify-center text-sky-400">
          <Music2 className="w-5 h-5" />
        </div>
        {isHybridAudio && selectedTrack ? (
          <>
            <div className="space-y-1 max-w-md">
              <p className="text-sm font-semibold text-[#F1F4F9]">
                {selectedTrack.name} is currently using its Audio Stem
              </p>
              <p className="text-xs text-[#8E97A8]">
                Switch this track to Editable MIDI to inspect and edit its notes
                in the Piano Roll. You can toggle back to the audio stem anytime.
              </p>
            </div>
            <button
              type="button"
              onClick={() => void toggleHybridTrackMode(selectedTrack.id)}
              className="px-3.5 py-1.5 rounded-lg bg-sky-500/20 hover:bg-sky-500/30 border border-sky-400/45 text-xs font-semibold text-sky-200 flex items-center gap-1.5 cursor-pointer transition-colors"
            >
              <Sparkles className="w-3.5 h-3.5" />
              <span>Switch to Editable MIDI</span>
            </button>
          </>
        ) : (
          <div className="space-y-1 max-w-md">
            <p className="text-sm font-semibold text-[#F1F4F9]">
              Select a MIDI track to open the Piano Roll
            </p>
            <p className="text-xs text-[#8E97A8]">
              Piano Roll edits Drums, Piano, Guitar, Bass, Strings, Brass, and
              Synth tracks. Double-click any MIDI lane or note on the Timeline to
              jump straight in.
            </p>
          </div>
        )}
      </div>
    );
  }

  return (
    <div className="h-full w-full flex flex-col bg-[#121418] overflow-hidden select-none">
      <PianoRollToolbar
        trackName={selectedTrack.name}
        trackColor={selectedTrack.color}
        noteCount={selectedTrack.notes.length}
        selectedCount={selectedNoteIds.length}
        isDrum={isDrum}
        tool={tool}
        onSelectTool={setTool}
        snapDivision={snapDivision}
        onChangeSnap={setSnapDivision}
        musicalKey={musicalKey}
        onChangeMusicalKey={handleChangeMusicalKey}
        scaleHighlight={highlightScaleKeys}
        onToggleScaleHighlight={handleToggleScaleHighlight}
        foldToScale={foldToScale}
        onToggleFoldToScale={handleToggleFoldToScale}
        hiddenOutOfScaleCount={hiddenOutOfScaleCount}
        chordPaletteOpen={!isDrum && chordPaletteOpen}
        onToggleChordPalette={() => setChordPaletteOpen((v) => !v)}
        ghostNotesEnabled={ghostNotesEnabled}
        onToggleGhostNotes={() => setGhostNotesEnabled((v) => !v)}
        quantizeStrength={quantizeStrength}
        onChangeQuantizeStrength={setQuantizeStrength}
        onQuantize={handleQuantize}
        velocityLaneOpen={velocityLaneOpen}
        onToggleVelocityLane={() => setVelocityLaneOpen((v) => !v)}
        zoomX={zoomX}
        onZoomXChange={setZoomX}
        expanded={expanded}
        onToggleExpand={onToggleExpand}
      />

      {/* Body: Left Piano Roll Column + Collapsible Right Chord Palette Drawer */}
      <div className="flex-1 min-h-0 flex overflow-hidden">
        <div className="flex-1 min-w-0 flex flex-col overflow-hidden">
          {/* Top Beat/Bar Ruler */}
          <div className="h-6 shrink-0 flex bg-[#171A21] border-b border-[#2E3442]">
            <div
              style={{ width: sidebarWidth }}
              className="shrink-0 border-r border-[#2E3442] px-2 flex items-center justify-between text-[9px] font-mono uppercase tracking-wider text-[#7E8799]"
            >
              <span>{isDrum ? "KIT" : "KEY"}</span>
              <span>BAR</span>
            </div>
            <div
              ref={rulerWrapRef}
              onPointerDown={handleRulerPointerDown}
              onPointerMove={handleRulerPointerMove}
              onPointerUp={handleRulerPointerUp}
              onPointerCancel={handleRulerPointerUp}
              onLostPointerCapture={handleRulerPointerUp}
              title="Click or drag ruler to scrub playhead"
              className="flex-1 relative overflow-hidden cursor-ew-resize touch-none"
            >
              <canvas ref={rulerCanvasRef} className="block" />
            </div>
          </div>

          {/* Main Scrollable Piano Keyboard + Virtualized Note Grid */}
          <div
            ref={scrollerRef}
            className="flex-1 overflow-auto relative bg-[#121418]"
          >
            <div
              className="flex relative"
              style={{
                width: sidebarWidth + totalGridWidth,
                height: totalRowsHeight,
              }}
            >
              <PianoKeyboardSidebar
                rows={rows}
                rowHeight={rowHeight}
                width={sidebarWidth}
                scaleHighlightActive={scaleHighlightActive}
                trackColor={selectedTrack.color}
                activePreviewPitch={activePreviewPitch}
                onKeyDownPitch={(pitch) => triggerPreviewNote(pitch, 108)}
                onKeyUpPitch={releasePreviewNote}
              />

              <div
                ref={gridContainerRef}
                style={{
                  width: totalGridWidth,
                  height: totalRowsHeight,
                  cursor: cursorStyle,
                }}
                onPointerDown={handleGridPointerDown}
                onPointerMove={handleGridPointerMove}
                onPointerUp={finishGridPointer}
                onPointerCancel={cancelGridPointer}
                onLostPointerCapture={cancelGridPointer}
                onPointerLeave={handleGridPointerLeave}
                onContextMenu={(e) => e.preventDefault()}
                className="relative shrink-0 overflow-hidden touch-none"
              >
                <canvas
                  ref={mainCanvasRef}
                  className="pointer-events-none absolute top-0 left-0 will-change-transform"
                />
              </div>
            </div>
          </div>

          {/* Collapsible Bottom Velocity Lane */}
          {velocityLaneOpen && (
            <div className="h-[86px] shrink-0 flex border-t border-[#2E3442] bg-[#14171E]">
              <div
                style={{ width: sidebarWidth }}
                className="shrink-0 border-r border-[#2E3442] px-2 py-1.5 flex flex-col justify-between text-[9px] font-mono text-[#7E8799]"
              >
                <div className="flex items-center justify-between">
                  <span className="font-semibold text-[#9AA3B5]">VEL</span>
                  <span>127</span>
                </div>
                <div className="flex justify-end">
                  <span>64</span>
                </div>
                <div className="flex justify-end">
                  <span>1</span>
                </div>
              </div>
              <div ref={velocityWrapRef} className="flex-1 relative overflow-hidden">
                <canvas
                  ref={velocityCanvasRef}
                  onPointerDown={handleVelocityPointerDown}
                  onPointerMove={handleVelocityPointerMove}
                  onPointerUp={finishVelocityPointer}
                  onPointerCancel={cancelVelocityPointer}
                  onLostPointerCapture={cancelVelocityPointer}
                  title="Drag or sweep across bars to shape note loudness in real time"
                  className="block cursor-ns-resize touch-none"
                />
              </div>
            </div>
          )}
        </div>

        {/* Collapsible Right-Hand Chord Progression Palette Drawer */}
        {!isDrum && chordPaletteOpen && instrument && (
          <ChordPaletteDrawer
            ref={chordPaletteRef}
            trackId={selectedTrack.id}
            musicalKey={musicalKey}
            bpm={bpm}
            midiChannel={selectedTrack.midiChannel}
            instrument={instrument}
            isPlaying={isPlaying}
            rhythmStyle={chordRhythmStyle}
            onChangeRhythmStyle={setChordRhythmStyle}
            onInsertProgression={handleInsertProgression}
            onClose={() => setChordPaletteOpen(false)}
          />
        )}
      </div>
    </div>
  );
}
