import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  LayoutTemplate,
  Magnet,
  Plus,
  Repeat,
  X,
  ZoomIn,
  ZoomOut,
} from "lucide-react";
import { getInstrumentById } from "../../lib/instruments";
import { formatKeybind } from "../../lib/keybinds";
import {
  BEATS_PER_BAR,
  computeTimelineTotalBars,
  isTrackAudioActive,
  isTrackMidiActive,
  useDawStore,
} from "../../store/useDawStore";
import { useKeybindStore } from "../../store/useKeybindStore";
import type { TrackNote } from "../../types/daw";
import { AddTrackMenu } from "./AddTrackMenu";
import { AudioClipBlock, LiveRecordingClipBlock } from "./AudioClipBlock";
import { PlayheadOverlay } from "./PlayheadOverlay";
import { TimelineGridCanvas } from "./TimelineGridCanvas";
import { TrackHeader } from "./TrackHeader";

const TRACK_HEADER_WIDTH_DESKTOP = 268;
const TRACK_HEADER_WIDTH_COMPACT = 210;
const TRACK_ROW_HEIGHT = 86;

interface TimelineZoneProps {
  onOpenTemplates: () => void;
}

/** Maps a note's MIDI pitch to a clean vertical position inside its timeline lane (0..100%). */
function noteTopPercent(
  pitch: number,
  isDrum: boolean,
  minPitch: number,
  maxPitch: number
): number {
  if (isDrum) {
    // Spread common GM percussion notes vertically (Kick low, Snare mid, Hats/Crash high)
    const drumOrder = [36, 43, 45, 47, 48, 50, 38, 39, 37, 42, 46, 70, 51, 49];
    const idx = drumOrder.indexOf(pitch);
    const normalized = idx >= 0 ? idx / (drumOrder.length - 1) : 0.5;
    return 8 + (1 - normalized) * 66;
  }
  // Auto-fit melodic notes across the track's own pitch span (min 12 semitones)
  // so 3-note chords fan out cleanly across the row without colliding labels.
  const span = Math.max(12, maxPitch - minPitch);
  const norm = Math.max(0, Math.min(1, (pitch - minPitch) / span));
  return 6 + (1 - norm) * 68;
}

export function TimelineZone({ onOpenTemplates }: TimelineZoneProps) {
  const tracks = useDawStore((s) => s.tracks);
  const selectedTrackId = useDawStore((s) => s.selectedTrackId);
  const selectedNoteId = useDawStore((s) => s.selectedNoteId);
  const selectedNoteIds = useDawStore((s) => s.selectedNoteIds);
  const selectedNoteIdsSet = useMemo(
    () => new Set(selectedNoteIds),
    [selectedNoteIds]
  );
  const selectedClipId = useDawStore((s) => s.selectedClipId);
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
  const extractingStemTrackIds = useDawStore((s) => s.extractingStemTrackIds);
  const extractStemMidi = useDawStore((s) => s.extractStemMidi);
  const snapKeybind = useKeybindStore((s) => s.bindings.toggleSnap);
  const loopKeybind = useKeybindStore((s) => s.bindings.toggleLoop);

  const selectTrack = useDawStore((s) => s.selectTrack);
  const setActiveDockTab = useDawStore((s) => s.setActiveDockTab);
  const openPianoRoll = useDawStore((s) => s.openPianoRoll);
  const selectNote = useDawStore((s) => s.selectNote);
  const selectClip = useDawStore((s) => s.selectClip);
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
  const moveNote = useDawStore((s) => s.moveNote);
  const moveAudioClip = useDawStore((s) => s.moveAudioClip);
  const trimAudioClip = useDawStore((s) => s.trimAudioClip);
  const commitSequencerSync = useDawStore((s) => s.commitSequencerSync);
  const toggleClipSyncToBpm = useDawStore((s) => s.toggleClipSyncToBpm);
  const setClipPitchSemitones = useDawStore((s) => s.setClipPitchSemitones);
  const deleteAudioClip = useDawStore((s) => s.deleteAudioClip);
  const pushHistoryCheckpoint = useDawStore((s) => s.pushHistoryCheckpoint);
  const deleteNote = useDawStore((s) => s.deleteNote);
  const clearTrackNotes = useDawStore((s) => s.clearTrackNotes);
  const humanizeTrack = useDawStore((s) => s.humanizeTrack);
  const toggleHybridTrackMode = useDawStore((s) => s.toggleHybridTrackMode);

  const [addMenuOpen, setAddMenuOpen] = useState(false);
  const addTrackButtonRef = useRef<HTMLButtonElement | null>(null);
  const scrollContainerRef = useRef<HTMLDivElement | null>(null);
  const rulerScrubRef = useRef(false);

  // Track horizontal scroll viewport so 3,000+ note songs only render visible notes (60 FPS)
  const [viewportPx, setViewportPx] = useState<{ left: number; width: number }>(
    () => ({
      left: 0,
      width: typeof window !== "undefined" ? window.innerWidth : 1440,
    })
  );

  useEffect(() => {
    const el = scrollContainerRef.current;
    if (!el) return;
    let rafId = 0;
    const syncViewport = () => {
      rafId = 0;
      const nextLeft = el.scrollLeft;
      const nextWidth = el.clientWidth || window.innerWidth;
      setViewportPx((prev) =>
        Math.abs(prev.left - nextLeft) < 24 && Math.abs(prev.width - nextWidth) < 24
          ? prev
          : { left: nextLeft, width: nextWidth }
      );
    };
    const scheduleSync = () => {
      if (!rafId) {
        rafId = requestAnimationFrame(syncViewport);
      }
    };
    syncViewport();
    el.addEventListener("scroll", scheduleSync, { passive: true });
    const ro =
      typeof ResizeObserver !== "undefined"
        ? new ResizeObserver(scheduleSync)
        : null;
    ro?.observe(el);
    return () => {
      el.removeEventListener("scroll", scheduleSync);
      ro?.disconnect();
      if (rafId) cancelAnimationFrame(rafId);
    };
  }, []);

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

  const handleSelectClip = useCallback(
    (tid: string, cid: string) => {
      selectTrack(tid);
      selectClip(cid);
    },
    [selectTrack, selectClip]
  );

  const handleMoveAudioClip = useCallback(
    (tid: string, cid: string, nextBeat: number) => {
      moveAudioClip(tid, cid, nextBeat, false, false);
    },
    [moveAudioClip]
  );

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

  const dragRef = useRef<{
    trackId: string;
    noteId: string;
    startClientX: number;
    origStartBeat: number;
    didMove: boolean;
  } | null>(null);

  const totalBars = computeTimelineTotalBars(tracks, bpm);
  const totalBeats = totalBars * BEATS_PER_BAR;
  const totalGridWidth = totalBeats * zoom;
  const totalLanesHeight = Math.max(tracks.length * TRACK_ROW_HEIGHT, 240);
  const isLiveRecording = isRecording && isPlaying;

  // Visible beat window with 6-beat overscan on each side for smooth 60 FPS scrolling
  const visibleStartBeat = Math.max(
    0,
    (viewportPx.left - headerWidth) / zoom - 6
  );
  const visibleEndBeat =
    (viewportPx.left + viewportPx.width) / zoom + 6;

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

  const handleNotePointerDown = (
    e: React.PointerEvent<HTMLDivElement>,
    trackId: string,
    note: TrackNote
  ) => {
    if (e.button !== 0) return;

    e.stopPropagation();
    selectTrack(trackId);
    selectNote(note.id);
    e.currentTarget.setPointerCapture(e.pointerId);

    dragRef.current = {
      trackId,
      noteId: note.id,
      startClientX: e.clientX,
      origStartBeat: note.startBeat,
      didMove: false,
    };
  };

  const handleNotePointerMove = (e: React.PointerEvent<HTMLDivElement>) => {
    const drag = dragRef.current;
    if (!drag) return;
    const dx = e.clientX - drag.startClientX;
    if (!drag.didMove && Math.abs(dx) < 3) return;

    if (!drag.didMove) {
      drag.didMove = true;
      pushHistoryCheckpoint();
    }
    const nextBeat = drag.origStartBeat + dx / zoom;
    moveNote(drag.trackId, drag.noteId, nextBeat, false);
  };

  const handleNotePointerUp = (e: React.PointerEvent<HTMLDivElement>) => {
    const drag = dragRef.current;
    if (drag) {
      try {
        e.currentTarget.releasePointerCapture(e.pointerId);
      } catch {
        // ignore if not captured
      }
      dragRef.current = null;
      if (drag.didMove) {
        commitSequencerSync();
      }
    }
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

        {/* Right: Snap-to-grid + Helper hint + Zoom */}
        <div className="flex-1 flex items-center justify-between gap-3 pl-3 min-w-0">
          <div className="flex items-center gap-3 min-w-0">
            <button
              type="button"
              onClick={toggleSnap}
              aria-pressed={snapEnabled}
              title={`Snap recorded and dragged notes to the 1/16 beat grid (${formatKeybind(snapKeybind)})`}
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

            <span className="text-[11px] text-[#8F99AB] truncate hidden lg:inline">
              {isLiveRecording
                ? "Recording live — play pads or keys to capture notes onto the selected track"
                : "Drag notes to move • Right-click or Delete key to remove • Double-click MIDI lane or note to open Piano Roll"}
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
          {/* Sticky Ruler Row */}
          <div className="sticky top-0 z-20 h-8 flex bg-[#171A21] border-b border-[#2E3442]">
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
              style={{ width: `${totalGridWidth}px`, touchAction: "none" }}
              title="Click or drag to scrub playhead"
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

          {/* Track Rows + Grid Canvas Layer */}
          <div className="relative flex-1 flex">
            {/* Sticky Left Track Headers Column */}
            <div
              style={{ width: `${headerWidth}px` }}
              className="sticky left-0 z-20 shrink-0 bg-[#1A1D24]"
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
                    micDevices={micDevices}
                    onSelect={selectTrack}
                    onRename={renameTrack}
                    onInstrumentChange={setTrackInstrument}
                    onMicDeviceChange={handleMicDeviceChange}
                    onToggleMute={toggleMute}
                    onToggleSolo={toggleSolo}
                    onVolumeChange={setTrackVolume}
                    onPanChange={setTrackPan}
                    onOpenFx={handleOpenFx}
                    onOpenPianoRoll={openPianoRoll}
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
                let minPitch = 60;
                let maxPitch = 72;
                if (showMidi && !inst.isDrum && track.notes.length > 0) {
                  minPitch = track.notes[0].pitch;
                  maxPitch = track.notes[0].pitch;
                  for (const n of track.notes) {
                    if (n.pitch < minPitch) minPitch = n.pitch;
                    if (n.pitch > maxPitch) maxPitch = n.pitch;
                  }
                }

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
                      isSelected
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
                          selected={clip.id === selectedClipId}
                          zoom={zoom}
                          bpm={bpm}
                          headerWidth={headerWidth}
                          scrollContainerRef={scrollContainerRef}
                          onSelect={handleSelectClip}
                          onPushHistory={pushHistoryCheckpoint}
                          onMove={handleMoveAudioClip}
                          onTrim={trimAudioClip}
                          onCommitDrag={commitSequencerSync}
                          onToggleSyncToBpm={toggleClipSyncToBpm}
                          onSetPitchSemitones={setClipPitchSemitones}
                          onDelete={deleteAudioClip}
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

                    {isSelected &&
                      (!showMidi || track.notes.length === 0) &&
                      (!showAudio || track.audioClips.length === 0) &&
                      (!liveRecording || liveRecording.trackId !== track.id) && (
                        <div className="pointer-events-none absolute inset-y-0 left-4 flex items-center text-[11px] text-[#7E899E]/75 select-none">
                          {track.preset === "mic"
                            ? "Arm this track below and press Record to capture vocals or audio"
                            : !showMidi
                              ? "Drop trimmed sounds from Clip Extractor or FX Library here"
                              : inst.isDrum
                                ? "Press A–K to play drums, or double-click here to open the Piano Roll"
                                : "Press Z–M to play notes, or double-click here to open the Piano Roll"}
                        </div>
                      )}

                    {showMidi &&
                      track.notes.map((note) => {
                      const isNoteSelected =
                        note.id === selectedNoteId ||
                        selectedNoteIdsSet.has(note.id);
                      if (
                        !isNoteSelected &&
                        (note.startBeat + note.durationBeats < visibleStartBeat ||
                          note.startBeat > visibleEndBeat)
                      ) {
                        return null;
                      }
                      const widthPx = Math.max(
                        inst.isDrum ? 24 : 28,
                        note.durationBeats * zoom - 2
                      );
                      const topPct = noteTopPercent(
                        note.pitch,
                        inst.isDrum,
                        minPitch,
                        maxPitch
                      );
                      const compactLabel =
                        widthPx < 42 ? note.label.slice(0, 2) : note.label;

                      return (
                        <div
                          key={note.id}
                          role="button"
                          tabIndex={0}
                          aria-label={`${note.label} at beat ${note.startBeat + 1}`}
                          title={`${note.label} • Double-click for Piano Roll, drag to move, right-click to delete`}
                          onDoubleClick={(e) => {
                            e.stopPropagation();
                            openPianoRoll(track.id, {
                              beat: note.startBeat,
                              pitch: note.pitch,
                            });
                          }}
                          onPointerDown={(e) =>
                            handleNotePointerDown(e, track.id, note)
                          }
                          onPointerMove={handleNotePointerMove}
                          onPointerUp={handleNotePointerUp}
                          onPointerCancel={handleNotePointerUp}
                          onContextMenu={(e) => {
                            e.preventDefault();
                            e.stopPropagation();
                            deleteNote(track.id, note.id);
                          }}
                          style={{
                            left: `${note.startBeat * zoom + 1}px`,
                            top: `${topPct}%`,
                            width: `${widthPx}px`,
                            borderColor: isNoteSelected
                              ? "#FFFFFF"
                              : track.color,
                            backgroundColor: isNoteSelected
                              ? `${track.color}66`
                              : `${track.color}38`,
                            touchAction: "none",
                          }}
                          className={`coarse-note-block group/note absolute h-[18px] rounded-[5px] border px-1.5 flex items-center justify-between gap-1 select-none cursor-grab active:cursor-grabbing ${
                            track.muted ? "opacity-35" : "opacity-100"
                          } ${isNoteSelected ? "z-10 shadow-md" : "z-[5]"}`}
                        >
                          <span className="text-[9px] font-semibold text-[#F1F4F9] truncate leading-none pointer-events-none">
                            {compactLabel}
                          </span>

                          <button
                            type="button"
                            onPointerDown={(e) => e.stopPropagation()}
                            onClick={(e) => {
                              e.stopPropagation();
                              deleteNote(track.id, note.id);
                            }}
                            title={`Delete ${note.label}`}
                            aria-label={`Delete ${note.label}`}
                            className={`touch-action-reveal shrink-0 rounded hover:bg-black/40 p-0.5 text-[#F1F4F9] cursor-pointer transition-opacity ${
                              isNoteSelected
                                ? "opacity-100"
                                : "opacity-0 group-hover/note:opacity-100 focus:opacity-100"
                            }`}
                          >
                            <X className="w-2.5 h-2.5" />
                          </button>
                        </div>
                      );
                    })}
                  </div>
                );
              })}
            </div>
          </div>

          {/* 60fps Ref-Driven Playhead Overlay */}
          <PlayheadOverlay zoom={zoom} headerWidth={headerWidth} />
        </div>
      </div>
    </section>
  );
}
