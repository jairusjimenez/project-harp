import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  Copy,
  LayoutTemplate,
  Magnet,
  Plus,
  Repeat,
  Scissors,
  ZoomIn,
  ZoomOut,
} from "lucide-react";
import { areTracksCompatibleForClip } from "../../lib/arrangement";
import { getTrackAutomationLane } from "../../lib/automation";
import { getInstrumentById } from "../../lib/instruments";
import { formatKeybind } from "../../lib/keybinds";
import { canTrackRecordAudio } from "../../lib/recording";
import { isDrumTrackForPitchFilter } from "../../lib/stepSequencer";
import {
  BEATS_PER_BAR,
  computeTimelineTotalBars,
  isTrackAudioActive,
  isTrackMidiActive,
  SNAP_SUBDIVISION_BEATS,
  useDawStore,
} from "../../store/useDawStore";
import { useKeybindStore } from "../../store/useKeybindStore";
import type { Track } from "../../types/daw";
import { AddTrackMenu } from "./AddTrackMenu";
import { AudioClipBlock, LiveRecordingClipBlock } from "./AudioClipBlock";
import { AutomationLaneOverlay } from "./AutomationLaneOverlay";
import { CountInOverlay } from "./CountInOverlay";
import {
  MidiClipBlock,
  type AltCloneDragStartPayload,
} from "./MidiClipBlock";
import { PlayheadOverlay } from "./PlayheadOverlay";
import {
  SectionMarkerLane,
  type ExternalMarkerAddRequest,
} from "./SectionMarkerLane";
import { TimelineGridCanvas } from "./TimelineGridCanvas";
import { TrackHeader } from "./TrackHeader";

const TRACK_HEADER_WIDTH_DESKTOP = 268;
const TRACK_HEADER_WIDTH_COMPACT = 210;
const TRACK_ROW_HEIGHT = 86;
const RULER_TOTAL_HEIGHT_PX = 52; // 24px SectionMarkerLane + 28px Bar Ruler

interface TimelineZoneProps {
  onOpenTemplates: () => void;
}

interface AltCloneGhost {
  payload: AltCloneDragStartPayload;
  targetTrackId: string;
  targetTrackIdx: number;
  targetStartBeat: number;
  compatible: boolean;
  didMove: boolean;
}

export function TimelineZone({ onOpenTemplates }: TimelineZoneProps) {
  const tracks = useDawStore((s) => s.tracks);
  const markers = useDawStore((s) => s.markers);
  const selectedTrackId = useDawStore((s) => s.selectedTrackId);
  const selectedClips = useDawStore((s) => s.selectedClips);
  const bpm = useDawStore((s) => s.bpm);
  const isRecording = useDawStore((s) => s.isRecording);
  const isPlaying = useDawStore((s) => s.isPlaying);
  const snapEnabled = useDawStore((s) => s.snapEnabled);
  const loopEnabled = useDawStore((s) => s.loopEnabled);
  const loopStartBeat = useDawStore((s) => s.loopStartBeat);
  const loopEndBeat = useDawStore((s) => s.loopEndBeat);
  const zoom = useDawStore((s) => s.zoom);
  const micDevices = useDawStore((s) => s.micDevices);
  const liveRecording = useDawStore((s) => s.liveRecording);
  const countInState = useDawStore((s) => s.countInState);
  const cancelCountIn = useDawStore((s) => s.cancelCountIn);
  const toggleArmTrack = useDawStore((s) => s.toggleArmTrack);
  const updateTrackMic = useDawStore((s) => s.updateTrackMic);
  const extractingStemTrackIds = useDawStore((s) => s.extractingStemTrackIds);
  const trackAutomationView = useDawStore((s) => s.trackAutomationView);
  const extractStemMidi = useDawStore((s) => s.extractStemMidi);
  const snapKeybind = useKeybindStore((s) => s.bindings.toggleSnap);
  const loopKeybind = useKeybindStore((s) => s.bindings.toggleLoop);

  const selectTrack = useDawStore((s) => s.selectTrack);
  const setActiveDockTab = useDawStore((s) => s.setActiveDockTab);
  const openPianoRoll = useDawStore((s) => s.openPianoRoll);
  const selectNote = useDawStore((s) => s.selectNote);
  const selectClip = useDawStore((s) => s.selectClip);
  const selectClips = useDawStore((s) => s.selectClips);
  const toggleClipSelection = useDawStore((s) => s.toggleClipSelection);
  const addSectionMarker = useDawStore((s) => s.addSectionMarker);
  const updateSectionMarker = useDawStore((s) => s.updateSectionMarker);
  const moveSectionMarker = useDawStore((s) => s.moveSectionMarker);
  const deleteSectionMarker = useDawStore((s) => s.deleteSectionMarker);
  const addTrack = useDawStore((s) => s.addTrack);
  const removeTrack = useDawStore((s) => s.removeTrack);
  const renameTrack = useDawStore((s) => s.renameTrack);
  const setTrackInstrument = useDawStore((s) => s.setTrackInstrument);
  const selectMicDevice = useDawStore((s) => s.selectMicDevice);
  const toggleMute = useDawStore((s) => s.toggleMute);
  const toggleSolo = useDawStore((s) => s.toggleSolo);
  const setTrackVolume = useDawStore((s) => s.setTrackVolume);
  const setTrackPan = useDawStore((s) => s.setTrackPan);
  const toggleSnap = useDawStore((s) => s.toggleSnap);
  const toggleLoop = useDawStore((s) => s.toggleLoop);
  const setZoom = useDawStore((s) => s.setZoom);
  const seekToBeat = useDawStore((s) => s.seekToBeat);
  const moveAudioClip = useDawStore((s) => s.moveAudioClip);
  const trimAudioClip = useDawStore((s) => s.trimAudioClip);
  const trimAudioClipEdge = useDawStore((s) => s.trimAudioClipEdge);
  const loopDragAudioClip = useDawStore((s) => s.loopDragAudioClip);
  const setAudioClipFades = useDawStore((s) => s.setAudioClipFades);
  const moveMidiClip = useDawStore((s) => s.moveMidiClip);
  const trimMidiClip = useDawStore((s) => s.trimMidiClip);
  const loopDragMidiClip = useDawStore((s) => s.loopDragMidiClip);
  const setMidiClipFades = useDawStore((s) => s.setMidiClipFades);
  const deleteMidiClip = useDawStore((s) => s.deleteMidiClip);
  const splitSelectedClipsAtPlayhead = useDawStore(
    (s) => s.splitSelectedClipsAtPlayhead
  );
  const cloneClipToTrack = useDawStore((s) => s.cloneClipToTrack);
  const commitSequencerSync = useDawStore((s) => s.commitSequencerSync);
  const toggleClipSyncToBpm = useDawStore((s) => s.toggleClipSyncToBpm);
  const setClipPitchSemitones = useDawStore((s) => s.setClipPitchSemitones);
  const deleteAudioClip = useDawStore((s) => s.deleteAudioClip);
  const pushHistoryCheckpoint = useDawStore((s) => s.pushHistoryCheckpoint);
  const clearTrackNotes = useDawStore((s) => s.clearTrackNotes);
  const humanizeTrack = useDawStore((s) => s.humanizeTrack);
  const toggleHybridTrackMode = useDawStore((s) => s.toggleHybridTrackMode);
  const setTrackAutomationView = useDawStore((s) => s.setTrackAutomationView);
  const upsertTrackAutomationPoint = useDawStore(
    (s) => s.upsertTrackAutomationPoint
  );
  const replaceTrackAutomationLane = useDawStore(
    (s) => s.replaceTrackAutomationLane
  );
  const removeTrackAutomationPoint = useDawStore(
    (s) => s.removeTrackAutomationPoint
  );
  const applyTrackAutomationPreset = useDawStore(
    (s) => s.applyTrackAutomationPreset
  );
  const clearTrackAutomationLane = useDawStore(
    (s) => s.clearTrackAutomationLane
  );

  const [addMenuOpen, setAddMenuOpen] = useState(false);
  const [externalMarkerAdd, setExternalMarkerAdd] =
    useState<ExternalMarkerAddRequest | null>(null);
  const [altCloneGhost, setAltCloneGhost] = useState<AltCloneGhost | null>(null);

  const addTrackButtonRef = useRef<HTMLButtonElement | null>(null);
  const scrollContainerRef = useRef<HTMLDivElement | null>(null);
  const lanesContainerRef = useRef<HTMLDivElement | null>(null);
  const rulerScrubRef = useRef(false);
  const markerSeqRef = useRef(0);
  const altCloneRef = useRef<AltCloneGhost | null>(null);

  const selectedClipKeys = useMemo(
    () =>
      new Set(
        selectedClips.map((c) => `${c.trackId}:${c.kind}:${c.clipId}`)
      ),
    [selectedClips]
  );

  const handleMicDeviceChange = useCallback(
    (id: string, dev: string | null) => {
      void selectMicDevice(id, dev);
    },
    [selectMicDevice]
  );

  const handleOpenFx = useCallback(
    (id: string) => {
      selectTrack(id);
      setActiveDockTab("fx");
    },
    [selectTrack, setActiveDockTab]
  );

  const handleSelectAudioClip = useCallback(
    (tid: string, cid: string, additive = false) => {
      if (additive) {
        toggleClipSelection({ trackId: tid, clipId: cid, kind: "audio" });
      } else {
        selectTrack(tid);
        selectClips([{ trackId: tid, clipId: cid, kind: "audio" }]);
      }
    },
    [selectTrack, selectClips, toggleClipSelection]
  );

  const handleSelectMidiClip = useCallback(
    (tid: string, cid: string, additive: boolean) => {
      if (additive) {
        toggleClipSelection({ trackId: tid, clipId: cid, kind: "midi" });
      } else {
        selectTrack(tid);
        selectClips([{ trackId: tid, clipId: cid, kind: "midi" }]);
      }
    },
    [selectTrack, selectClips, toggleClipSelection]
  );

  const handleMoveAudioClip = useCallback(
    (tid: string, cid: string, nextBeat: number, bypassSnap = false) => {
      moveAudioClip(tid, cid, nextBeat, false, false, bypassSnap);
    },
    [moveAudioClip]
  );

  const handleMoveMidiClip = useCallback(
    (tid: string, cid: string, nextBeat: number, bypassSnap = false) => {
      moveMidiClip(tid, cid, nextBeat, false, false, bypassSnap);
    },
    [moveMidiClip]
  );

  const handleOpenPianoRollFromClip = useCallback(
    (tid: string, beat: number) => {
      openPianoRoll(tid, { beat });
    },
    [openPianoRoll]
  );

  const handleJumpToMarkerBeat = useCallback(
    (beat: number) => {
      void seekToBeat(beat);
    },
    [seekToBeat]
  );

  const handleAltCloneStart = useCallback(
    (payload: AltCloneDragStartPayload) => {
      const idx = tracks.findIndex((t) => t.id === payload.sourceTrackId);
      const initial: AltCloneGhost = {
        payload,
        targetTrackId: payload.sourceTrackId,
        targetTrackIdx: Math.max(0, idx),
        targetStartBeat: payload.origStartBeat,
        compatible: true,
        didMove: false,
      };
      altCloneRef.current = initial;
      setAltCloneGhost(initial);
    },
    [tracks]
  );

  // Window pointer tracking while Alt+Dragging a clip clone across bars and tracks
  useEffect(() => {
    if (!altCloneGhost) return;

    const isDrumTrack = (t: Track) => {
      const inst = getInstrumentById(t.instrumentId);
      return isDrumTrackForPitchFilter(t.preset, inst.isDrum);
    };

    const cancelClone = () => {
      altCloneRef.current = null;
      setAltCloneGhost(null);
    };

    const onPointerMove = (e: PointerEvent) => {
      const cur = altCloneRef.current;
      if (!cur) return;
      if (!e.altKey) {
        cancelClone();
        return;
      }
      const dx = e.clientX - cur.payload.startClientX;
      const dy = e.clientY - cur.payload.startClientY;
      const didMove = cur.didMove || Math.hypot(dx, dy) >= 4;

      const rawBeat = Math.max(0, cur.payload.origStartBeat + dx / zoom);
      const snappedBeat = snapEnabled
        ? Math.round(rawBeat / SNAP_SUBDIVISION_BEATS) * SNAP_SUBDIVISION_BEATS
        : Math.round(rawBeat * 100) / 100;

      let targetIdx = cur.targetTrackIdx;
      const lanesEl = lanesContainerRef.current;
      if (lanesEl && tracks.length > 0) {
        const rect = lanesEl.getBoundingClientRect();
        const localY = e.clientY - rect.top;
        targetIdx = Math.max(
          0,
          Math.min(tracks.length - 1, Math.floor(localY / TRACK_ROW_HEIGHT))
        );
      }

      const sourceTrack = tracks.find((t) => t.id === cur.payload.sourceTrackId);
      const targetTrack = tracks[targetIdx];
      const compatible =
        Boolean(sourceTrack && targetTrack) &&
        areTracksCompatibleForClip(
          sourceTrack!,
          targetTrack!,
          cur.payload.kind,
          isDrumTrack
        );

      const next: AltCloneGhost = {
        ...cur,
        targetTrackId: targetTrack?.id ?? cur.payload.sourceTrackId,
        targetTrackIdx: targetIdx,
        targetStartBeat: snappedBeat,
        compatible,
        didMove,
      };
      altCloneRef.current = next;
      setAltCloneGhost(next);
    };

    const onPointerUp = (e: PointerEvent) => {
      const cur = altCloneRef.current;
      cancelClone();
      if (cur && cur.didMove && cur.compatible && e.altKey) {
        cloneClipToTrack(
          cur.payload.sourceTrackId,
          cur.payload.clipId,
          cur.payload.kind,
          cur.targetTrackId,
          cur.targetStartBeat
        );
      }
    };

    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        cancelClone();
      }
    };

    const onKeyUp = (e: KeyboardEvent) => {
      if (e.key === "Alt") {
        cancelClone();
      }
    };

    window.addEventListener("pointermove", onPointerMove);
    window.addEventListener("pointerup", onPointerUp);
    window.addEventListener("pointercancel", cancelClone);
    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("keyup", onKeyUp);
    return () => {
      window.removeEventListener("pointermove", onPointerMove);
      window.removeEventListener("pointerup", onPointerUp);
      window.removeEventListener("pointercancel", cancelClone);
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("keyup", onKeyUp);
    };
  }, [Boolean(altCloneGhost), zoom, snapEnabled, tracks, cloneClipToTrack]);

  const [headerWidth, setHeaderWidth] = useState(() =>
    typeof window !== "undefined" && window.innerWidth < 768
      ? TRACK_HEADER_WIDTH_COMPACT
      : TRACK_HEADER_WIDTH_DESKTOP
  );

  useEffect(() => {
    const mq = window.matchMedia("(min-width: 768px)");
    const update = () =>
      setHeaderWidth(
        mq.matches ? TRACK_HEADER_WIDTH_DESKTOP : TRACK_HEADER_WIDTH_COMPACT
      );
    update();
    mq.addEventListener("change", update);
    return () => mq.removeEventListener("change", update);
  }, []);

  const totalBars = computeTimelineTotalBars(tracks, bpm, markers);
  const totalBeats = totalBars * BEATS_PER_BAR;
  const totalGridWidth = totalBeats * zoom;
  const totalLanesHeight = Math.max(tracks.length * TRACK_ROW_HEIGHT, 240);
  const isLiveRecording = isRecording && isPlaying;

  const handleRulerPointerDown = (e: React.PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0) return;
    e.currentTarget.setPointerCapture(e.pointerId);
    rulerScrubRef.current = true;
    const rect = e.currentTarget.getBoundingClientRect();
    const x = Math.max(0, e.clientX - rect.left);
    void seekToBeat(x / zoom);
  };

  const handleRulerPointerMove = (e: React.PointerEvent<HTMLDivElement>) => {
    if (!rulerScrubRef.current) return;
    const rect = e.currentTarget.getBoundingClientRect();
    const x = Math.max(0, e.clientX - rect.left);
    void seekToBeat(x / zoom);
  };

  const handleRulerPointerUp = (e: React.PointerEvent<HTMLDivElement>) => {
    if (!rulerScrubRef.current) return;
    rulerScrubRef.current = false;
    try {
      e.currentTarget.releasePointerCapture(e.pointerId);
    } catch {
      // ignore
    }
  };

  const handleRulerDoubleClick = (e: React.MouseEvent<HTMLDivElement>) => {
    const rect = e.currentTarget.getBoundingClientRect();
    const beat = Math.max(0, (e.clientX - rect.left) / zoom);
    markerSeqRef.current += 1;
    setExternalMarkerAdd({
      beat,
      clientX: e.clientX,
      clientY: e.clientY,
      seq: markerSeqRef.current,
    });
  };

  return (
    <section
      aria-label="Multi-track timeline"
      className="flex-1 min-h-0 flex flex-col bg-[#121418] overflow-hidden"
    >
      {/* Timeline Toolbar Strip */}
      <div className="h-11 shrink-0 bg-[#171A21] border-b border-[#2E3442] flex items-center justify-between gap-2 pr-3">
        {/* Left: Track column header + "+ Add Track" */}
        <div
          style={{ width: `${headerWidth}px` }}
          className="relative h-full shrink-0 border-r border-[#2E3442] px-2.5 md:px-3 flex items-center justify-between"
        >
          <span className="text-xs font-semibold text-[#C9D1DF]">
            Tracks ({tracks.length})
          </span>
          <button
            ref={addTrackButtonRef}
            type="button"
            onClick={() => setAddMenuOpen((v) => !v)}
            aria-expanded={addMenuOpen}
            className="h-8 px-2.5 rounded-md bg-[#232732] hover:bg-[#2E3442] border border-[#3D4557] text-xs font-medium text-[#F1F4F9] flex items-center gap-1 transition-colors cursor-pointer"
          >
            <Plus className="w-3.5 h-3.5 text-[#38BDF8]" />
            <span>Add Track</span>
          </button>

          <AddTrackMenu
            open={addMenuOpen}
            anchorRef={addTrackButtonRef}
            onClose={() => setAddMenuOpen(false)}
            onSelect={(preset) => addTrack(preset)}
          />
        </div>

        {/* Right: Snap, Loop, Split, Helper hint + Zoom */}
        <div className="flex-1 flex items-center justify-between gap-3 pl-3 min-w-0">
          <div className="flex items-center gap-2 min-w-0">
            <button
              type="button"
              onClick={toggleSnap}
              aria-pressed={snapEnabled}
              title={`Snap recorded and dragged clips to the 1/16 beat grid (${formatKeybind(snapKeybind)})`}
              className={`h-7 px-2.5 rounded-md border text-xs font-medium flex items-center gap-1.5 transition-colors cursor-pointer shrink-0 ${
                snapEnabled
                  ? "bg-[#38BDF8]/15 border-[#38BDF8]/50 text-[#7DD3FC]"
                  : "bg-[#121418] border-[#2E3442] text-[#8F99AB] hover:text-[#F1F4F9]"
              }`}
            >
              <Magnet className="w-3.5 h-3.5" />
              <span>Snap: {snapEnabled ? "On" : "Off"}</span>
            </button>

            <button
              type="button"
              onClick={() => void toggleLoop()}
              aria-pressed={loopEnabled}
              title={
                loopEnabled
                  ? `Looping bars ${Math.floor(loopStartBeat / BEATS_PER_BAR) + 1}–${Math.max(1, Math.round(loopEndBeat / BEATS_PER_BAR))} (${formatKeybind(loopKeybind)})`
                  : `Loop the first 4 bars continuously (${formatKeybind(loopKeybind)})`
              }
              className={`h-7 px-2.5 rounded-md border text-xs font-medium flex items-center gap-1.5 transition-colors cursor-pointer shrink-0 ${
                loopEnabled
                  ? "bg-[#F59E0B]/15 border-[#F59E0B]/55 text-[#FCD34D]"
                  : "bg-[#121418] border-[#2E3442] text-[#8F99AB] hover:text-[#F1F4F9]"
              }`}
            >
              <Repeat className="w-3.5 h-3.5" />
              <span>
                Loop:{" "}
                {loopEnabled
                  ? `${Math.max(1, Math.round((loopEndBeat - loopStartBeat) / BEATS_PER_BAR))} Bars`
                  : "Off"}
              </span>
            </button>

            <button
              type="button"
              disabled={selectedClips.length === 0}
              onClick={(e) => splitSelectedClipsAtPlayhead(e.altKey)}
              title="Split selected clip(s) at the playhead (S • Alt+S for free unsnapped split)"
              className="h-7 px-2.5 rounded-md border text-xs font-medium flex items-center gap-1.5 transition-colors cursor-pointer shrink-0 bg-[#121418] border-[#2E3442] text-[#C9D1DF] hover:text-white hover:border-[#38BDF8]/60 hover:bg-[#38BDF8]/10 disabled:opacity-40 disabled:cursor-not-allowed"
            >
              <Scissors className="w-3.5 h-3.5 text-[#38BDF8]" />
              <span>Split (S)</span>
            </button>

            <span className="text-[11px] text-[#8F99AB] truncate hidden xl:inline ml-1">
              {isLiveRecording
                ? "Recording live — play pads or keys to capture notes onto the selected track"
                : "Upper-right corner loops • Top corners fade • S splits • Ctrl+D duplicates • Alt+Drag clones • Double-click MIDI clip for Piano Roll"}
            </span>
          </div>

          <div className="flex items-center gap-1.5 shrink-0">
            <button
              type="button"
              onClick={() => setZoom(zoom - 12)}
              aria-label="Zoom out timeline"
              title="Zoom out"
              className="h-7 w-7 rounded flex items-center justify-center text-[#8F99AB] hover:text-white hover:bg-[#232732] cursor-pointer"
            >
              <ZoomOut className="w-3.5 h-3.5" />
            </button>
            <input
              type="range"
              min={24}
              max={128}
              value={zoom}
              aria-label="Timeline zoom"
              onChange={(e) => setZoom(Number(e.target.value))}
              className="studio-slider w-20 sm:w-28"
            />
            <button
              type="button"
              onClick={() => setZoom(zoom + 12)}
              aria-label="Zoom in timeline"
              title="Zoom in"
              className="h-7 w-7 rounded flex items-center justify-center text-[#8F99AB] hover:text-white hover:bg-[#232732] cursor-pointer"
            >
              <ZoomIn className="w-3.5 h-3.5" />
            </button>
          </div>
        </div>
      </div>

      {/* Scrollable Multi-Track Workspace */}
      <div
        ref={scrollContainerRef}
        className="relative flex-1 min-h-0 overflow-auto"
      >
        <div
          style={{ width: `${headerWidth + totalGridWidth}px` }}
          className="relative min-h-full flex flex-col"
        >
          {/* Sticky Ruler Stack: Section Marker Lane (24px) + Bar Ruler (28px) = 52px */}
          <div className="sticky top-0 z-20 flex flex-col bg-[#171A21] border-b border-[#2E3442]">
            <SectionMarkerLane
              markers={markers}
              totalGridWidth={totalGridWidth}
              headerWidth={headerWidth}
              zoom={zoom}
              externalAddRequest={externalMarkerAdd}
              onAddMarker={addSectionMarker}
              onJumpToBeat={handleJumpToMarkerBeat}
              onPushHistory={pushHistoryCheckpoint}
              onMoveMarker={moveSectionMarker}
              onUpdateMarker={updateSectionMarker}
              onDeleteMarker={deleteSectionMarker}
            />

            <div className="h-7 flex bg-[#171A21]">
              <div
                style={{ width: `${headerWidth}px` }}
                className="sticky left-0 z-30 shrink-0 h-full bg-[#171A21] border-r border-[#2E3442] px-3 flex items-center justify-between text-[11px] text-[#8F99AB]"
              >
                <span>4/4 Grid</span>
                <span>1/16 Snap</span>
              </div>

              <div
                onPointerDown={handleRulerPointerDown}
                onPointerMove={handleRulerPointerMove}
                onPointerUp={handleRulerPointerUp}
                onPointerCancel={handleRulerPointerUp}
                onDoubleClick={handleRulerDoubleClick}
                style={{ width: `${totalGridWidth}px`, touchAction: "none" }}
                title="Click or drag to scrub playhead • Double-click to add a Section Marker"
                className="relative h-full cursor-ew-resize select-none"
              >
                {loopEnabled && loopEndBeat > loopStartBeat && (
                  <div
                    aria-label="Active loop region"
                    style={{
                      left: `${loopStartBeat * zoom}px`,
                      width: `${(loopEndBeat - loopStartBeat) * zoom}px`,
                    }}
                    className="pointer-events-none absolute inset-y-0 bg-[#F59E0B]/15 border-t-2 border-x border-[#F59E0B]/70"
                  />
                )}
                {Array.from({ length: totalBars }, (_, barIdx) => (
                  <div
                    key={barIdx}
                    style={{
                      left: `${barIdx * BEATS_PER_BAR * zoom}px`,
                      width: `${BEATS_PER_BAR * zoom}px`,
                    }}
                    className="absolute top-0 bottom-0 border-l border-[#3D4557] px-1.5 flex items-center"
                  >
                    <span className="text-[11px] font-medium tabular-nums text-[#9BA5B8]">
                      {barIdx + 1}
                    </span>
                  </div>
                ))}
              </div>
            </div>
          </div>

          {/* Track Rows + Grid Canvas Layer */}
          <div className="relative flex-1 flex">
            {/* Sticky Left Track Headers Column */}
            <div
              style={{ width: `${headerWidth}px` }}
              className="sticky left-0 z-30 shrink-0 bg-[#1A1D24]"
            >
              {tracks.length === 0 ? (
                <div className="p-4 text-xs text-[#8F99AB]">
                  No tracks yet. Click{" "}
                  <span className="text-[#F1F4F9] font-medium">+ Add Track</span>{" "}
                  above to start.
                </div>
              ) : (
                tracks.map((track) => (
                  <TrackHeader
                    key={track.id}
                    track={track}
                    width={headerWidth}
                    selected={track.id === selectedTrackId}
                    isRecordingActive={isLiveRecording}
                    isExtractingMidi={Boolean(extractingStemTrackIds[track.id])}
                    automationView={trackAutomationView[track.id] ?? "off"}
                    micDevices={micDevices}
                    onSelect={selectTrack}
                    onRename={renameTrack}
                    onInstrumentChange={setTrackInstrument}
                    onMicDeviceChange={handleMicDeviceChange}
                    onToggleMute={toggleMute}
                    onToggleSolo={toggleSolo}
                    onToggleArm={toggleArmTrack}
                    onToggleMonitor={(id) => {
                      const tr = tracks.find((t) => t.id === id);
                      if (tr) updateTrackMic(id, { monitor: !tr.mic.monitor });
                    }}
                    onVolumeChange={setTrackVolume}
                    onPanChange={setTrackPan}
                    onOpenFx={handleOpenFx}
                    onOpenPianoRoll={openPianoRoll}
                    onSetAutomationView={setTrackAutomationView}
                    onApplyAutomationPreset={applyTrackAutomationPreset}
                    onClearAutomationLane={clearTrackAutomationLane}
                    onHumanize={(id, amt, style) => void humanizeTrack(id, amt, style)}
                    onExtractMidi={(id) => void extractStemMidi(id)}
                    onToggleHybridMode={(id) => void toggleHybridTrackMode(id)}
                    onClearNotes={clearTrackNotes}
                    onRemove={removeTrack}
                  />
                ))
              )}
            </div>

            {/* Timeline Lanes + Canvas Grid */}
            <div
              ref={lanesContainerRef}
              style={{
                width: `${totalGridWidth}px`,
                minHeight: `${totalLanesHeight}px`,
              }}
              className="relative flex-1"
            >
              <TimelineGridCanvas
                zoom={zoom}
                height={totalLanesHeight}
                totalBars={totalBars}
                headerWidth={headerWidth}
                scrollContainerRef={scrollContainerRef}
              />

              {/* Centered Empty-Timeline CTA when project has 0 tracks */}
              {tracks.length === 0 && (
                <div className="sticky left-0 top-0 z-10 w-[calc(100vw-210px)] md:w-[calc(100vw-268px)] min-h-[240px] flex flex-col items-center justify-center gap-3 p-6 text-center">
                  <div className="text-sm font-semibold text-[#F1F4F9]">
                    Your timeline is empty
                  </div>
                  <p className="text-xs text-[#9BA5B8] max-w-sm">
                    Add your first instrument track or load a ready-to-play
                    4-bar starter beat to jump right in.
                  </p>
                  <div className="flex flex-wrap items-center justify-center gap-2 pt-1">
                    <button
                      type="button"
                      onClick={() => setAddMenuOpen(true)}
                      className="h-9 px-3.5 rounded-lg bg-[#2563EB] hover:bg-[#3B82F6] text-xs font-semibold text-white flex items-center gap-1.5 cursor-pointer transition-colors"
                    >
                      <Plus className="w-4 h-4" />
                      <span>Add Track</span>
                    </button>
                    <button
                      type="button"
                      onClick={onOpenTemplates}
                      className="h-9 px-3.5 rounded-lg bg-[#232732] hover:bg-[#2E3442] border border-[#3D4557] text-xs font-medium text-[#F1F4F9] flex items-center gap-1.5 cursor-pointer transition-colors"
                    >
                      <LayoutTemplate className="w-4 h-4 text-[#F59E0B]" />
                      <span>Load Starter Template</span>
                    </button>
                  </div>
                </div>
              )}

              {tracks.map((track) => {
                const isSelected = track.id === selectedTrackId;
                const showMidi = isTrackMidiActive(track);
                const showAudio = isTrackAudioActive(track);
                const inst = getInstrumentById(track.instrumentId);
                const midiClips = track.midiClips ?? [];
                const isAltCloneTarget =
                  altCloneGhost?.didMove &&
                  altCloneGhost.targetTrackId === track.id;

                return (
                  <div
                    key={track.id}
                    onClick={() => {
                      selectTrack(track.id);
                      selectNote(null);
                      selectClip(null);
                    }}
                    onDoubleClick={(e) => {
                      if (!showMidi) return;
                      const rect = e.currentTarget.getBoundingClientRect();
                      const beat = Math.max(0, (e.clientX - rect.left) / zoom);
                      openPianoRoll(track.id, { beat });
                    }}
                    style={{ height: `${TRACK_ROW_HEIGHT}px` }}
                    className={`relative border-b border-[#2E3442]/80 transition-colors ${
                      isAltCloneTarget
                        ? altCloneGhost.compatible
                          ? "bg-[#38BDF8]/10 ring-1 ring-inset ring-[#38BDF8]/60"
                          : "bg-[#EF4444]/10 ring-1 ring-inset ring-[#EF4444]/50"
                        : isSelected
                          ? isLiveRecording
                            ? "bg-[#FF5A4E]/[0.06]"
                            : "bg-white/[0.025]"
                          : ""
                    }`}
                  >
                    {showAudio &&
                      track.audioClips.map((clip) => (
                        <AudioClipBlock
                          key={clip.id}
                          clip={clip}
                          trackId={track.id}
                          color={track.color}
                          muted={track.muted}
                          selected={selectedClipKeys.has(
                            `${track.id}:audio:${clip.id}`
                          )}
                          snapEnabled={snapEnabled}
                          zoom={zoom}
                          bpm={bpm}
                          headerWidth={headerWidth}
                          scrollContainerRef={scrollContainerRef}
                          onSelect={handleSelectAudioClip}
                          onPushHistory={pushHistoryCheckpoint}
                          onMove={handleMoveAudioClip}
                          onTrim={trimAudioClip}
                          onTrimEdge={trimAudioClipEdge}
                          onLoopDrag={loopDragAudioClip}
                          onSetFades={setAudioClipFades}
                          onCommitDrag={commitSequencerSync}
                          onToggleSyncToBpm={toggleClipSyncToBpm}
                          onSetPitchSemitones={setClipPitchSemitones}
                          onDelete={deleteAudioClip}
                          onAltCloneStart={handleAltCloneStart}
                        />
                      ))}

                    {showMidi &&
                      midiClips.map((clip) => (
                        <MidiClipBlock
                          key={clip.id}
                          clip={clip}
                          trackId={track.id}
                          color={track.color}
                          isDrum={inst.isDrum}
                          muted={track.muted}
                          selected={selectedClipKeys.has(
                            `${track.id}:midi:${clip.id}`
                          )}
                          snapEnabled={snapEnabled}
                          zoom={zoom}
                          headerWidth={headerWidth}
                          scrollContainerRef={scrollContainerRef}
                          onSelect={handleSelectMidiClip}
                          onOpenPianoRoll={handleOpenPianoRollFromClip}
                          onPushHistory={pushHistoryCheckpoint}
                          onMove={handleMoveMidiClip}
                          onTrim={trimMidiClip}
                          onLoopDrag={loopDragMidiClip}
                          onSetFades={setMidiClipFades}
                          onCommitDrag={commitSequencerSync}
                          onDelete={deleteMidiClip}
                          onAltCloneStart={handleAltCloneStart}
                        />
                      ))}

                    {liveRecording && liveRecording.trackId === track.id && (
                      <LiveRecordingClipBlock
                        live={liveRecording}
                        color={track.color}
                        zoom={zoom}
                        bpm={bpm}
                      />
                    )}

                    {(trackAutomationView[track.id] === "volume" ||
                      trackAutomationView[track.id] === "filterCutoff") && (
                      <AutomationLaneOverlay
                        trackId={track.id}
                        target={trackAutomationView[track.id] as "volume" | "filterCutoff"}
                        points={getTrackAutomationLane(
                          track,
                          trackAutomationView[track.id] as "volume" | "filterCutoff"
                        )}
                        totalBeats={totalBars * BEATS_PER_BAR}
                        zoom={zoom}
                        heightPx={TRACK_ROW_HEIGHT}
                        headerWidth={headerWidth}
                        snapEnabled={snapEnabled}
                        onPushHistory={pushHistoryCheckpoint}
                        onUpsertPoint={upsertTrackAutomationPoint}
                        onReplaceLane={replaceTrackAutomationLane}
                        onRemovePoint={removeTrackAutomationPoint}
                        onClearLane={clearTrackAutomationLane}
                        onClose={(id) => setTrackAutomationView(id, "off")}
                      />
                    )}

                    {/* Floating Alt+Drag Clone Ghost Preview */}
                    {isAltCloneTarget && altCloneGhost && (
                      <div
                        style={{
                          left: `${altCloneGhost.targetStartBeat * zoom + 1}px`,
                          width: `${Math.max(28, altCloneGhost.payload.lengthBeats * zoom - 2)}px`,
                          borderColor: altCloneGhost.compatible
                            ? "#38BDF8"
                            : "#EF4444",
                          backgroundColor: altCloneGhost.compatible
                            ? `${altCloneGhost.payload.color}40`
                            : "rgba(239, 68, 68, 0.22)",
                        }}
                        className="pointer-events-none absolute top-[6px] bottom-[6px] z-30 rounded-md border-2 border-dashed flex items-center justify-center gap-1.5 px-2 shadow-xl"
                      >
                        <Copy className="w-3.5 h-3.5 text-white shrink-0" />
                        <span className="text-[11px] font-bold text-white truncate">
                          {altCloneGhost.compatible
                            ? `Clone "${altCloneGhost.payload.name}"`
                            : "Incompatible track"}
                        </span>
                      </div>
                    )}

                    {isSelected &&
                      (!showMidi || midiClips.length === 0) &&
                      (!showAudio || track.audioClips.length === 0) &&
                      (!liveRecording || liveRecording.trackId !== track.id) && (
                        <div className="pointer-events-none absolute inset-y-0 left-4 flex items-center text-[11px] text-[#7E899E]/75 select-none">
                          {canTrackRecordAudio(track)
                            ? "Arm this track (red Mic button) and press Record to capture vocals or direct guitar"
                            : !showMidi
                              ? "Drop trimmed sounds from Clip Extractor or FX Library here"
                              : inst.isDrum
                                ? "Press A–K to play drums, or double-click here to open the Piano Roll"
                                : "Press Z–M to play notes, or double-click here to open the Piano Roll"}
                        </div>
                      )}
                  </div>
                );
              })}
            </div>
          </div>

          {/* 60fps Ref-Driven Playhead Overlay */}
          <PlayheadOverlay
            zoom={zoom}
            headerWidth={headerWidth}
            rulerHeightPx={RULER_TOTAL_HEIGHT_PX}
          />
        </div>
      </div>

      {countInState?.active && (
        <CountInOverlay
          countIn={countInState}
          bpm={bpm}
          onCancel={cancelCountIn}
        />
      )}
    </section>
  );
}
