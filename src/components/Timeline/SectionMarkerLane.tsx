import { memo, useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { Flag, Plus, Trash2, X } from "lucide-react";
import {
  SECTION_MARKER_PRESETS,
  snapMarkerBeat,
} from "../../lib/arrangement";
import { playbackClock } from "../../lib/playbackClock";
import { BEATS_PER_BAR } from "../../store/useDawStore";
import type { SectionMarker } from "../../types/daw";

const MARKER_SWATCHES = [
  "#38BDF8",
  "#34D399",
  "#A78BFA",
  "#F97316",
  "#F472B6",
  "#FACC15",
  "#FB7185",
  "#94A3B8",
];

export interface ExternalMarkerAddRequest {
  beat: number;
  clientX: number;
  clientY: number;
  seq: number;
}

interface SectionMarkerLaneProps {
  markers: SectionMarker[];
  totalGridWidth: number;
  headerWidth: number;
  zoom: number;
  externalAddRequest?: ExternalMarkerAddRequest | null;
  onAddMarker: (beat: number, name: string, color: string) => void;
  onJumpToBeat: (beat: number) => void;
  onPushHistory: () => void;
  onMoveMarker: (id: string, nextBeat: number) => void;
  onUpdateMarker: (
    id: string,
    patch: Partial<Omit<SectionMarker, "id">>,
    commitHistory?: boolean
  ) => void;
  onDeleteMarker: (id: string) => void;
}

function clampPopoverPosition(
  clientX: number,
  clientY: number,
  width: number,
  height: number
): { left: number; top: number } {
  const left = Math.max(10, Math.min(window.innerWidth - width - 10, clientX));
  const top = Math.max(10, Math.min(window.innerHeight - height - 10, clientY));
  return { left, top };
}

export const SectionMarkerLane = memo(function SectionMarkerLane({
  markers,
  totalGridWidth,
  headerWidth,
  zoom,
  externalAddRequest,
  onAddMarker,
  onJumpToBeat,
  onPushHistory,
  onMoveMarker,
  onUpdateMarker,
  onDeleteMarker,
}: SectionMarkerLaneProps) {
  const [addPopover, setAddPopover] = useState<{
    beat: number;
    left: number;
    top: number;
  } | null>(null);
  const [customName, setCustomName] = useState("");
  const [customColor, setCustomColor] = useState(MARKER_SWATCHES[0]);

  const [editPopover, setEditPopover] = useState<{
    markerId: string;
    left: number;
    top: number;
  } | null>(null);
  const [editName, setEditName] = useState("");

  const addPopoverRef = useRef<HTMLDivElement | null>(null);
  const editPopoverRef = useRef<HTMLDivElement | null>(null);
  const addButtonRef = useRef<HTMLButtonElement | null>(null);
  const lastHandledExternalSeqRef = useRef<number>(0);
  const markersCountRef = useRef<number>(markers.length);
  markersCountRef.current = markers.length;

  const dragRef = useRef<{
    id: string;
    startClientX: number;
    origBeat: number;
    didDrag: boolean;
  } | null>(null);

  // Allow double-clicking the bar ruler below to open the quick-add popover strictly once per seq.
  useEffect(() => {
    if (!externalAddRequest) return;
    if (externalAddRequest.seq === lastHandledExternalSeqRef.current) return;
    lastHandledExternalSeqRef.current = externalAddRequest.seq;
    const snapped = snapMarkerBeat(externalAddRequest.beat);
    const pos = clampPopoverPosition(
      externalAddRequest.clientX,
      externalAddRequest.clientY + 8,
      252,
      244
    );
    setEditPopover(null);
    setCustomName("");
    setCustomColor(
      SECTION_MARKER_PRESETS[
        markersCountRef.current % SECTION_MARKER_PRESETS.length
      ].color
    );
    setAddPopover({ beat: snapped, ...pos });
  }, [externalAddRequest]);

  useEffect(() => {
    if (!addPopover && !editPopover) return;
    const onPointerDown = (e: PointerEvent) => {
      const target = e.target as Node;
      if (
        addPopoverRef.current?.contains(target) ||
        editPopoverRef.current?.contains(target) ||
        addButtonRef.current?.contains(target)
      ) {
        return;
      }
      setAddPopover(null);
      setEditPopover(null);
    };
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        setAddPopover(null);
        setEditPopover(null);
      }
    };
    window.addEventListener("pointerdown", onPointerDown);
    window.addEventListener("keydown", onKeyDown);
    return () => {
      window.removeEventListener("pointerdown", onPointerDown);
      window.removeEventListener("keydown", onKeyDown);
    };
  }, [addPopover, editPopover]);

  const openAddAtPlayhead = () => {
    const btn = addButtonRef.current;
    const rect = btn?.getBoundingClientRect();
    const snapped = snapMarkerBeat(playbackClock.getBeat());
    const pos = clampPopoverPosition(
      rect ? rect.left : 24,
      rect ? rect.bottom + 6 : 96,
      252,
      244
    );
    setEditPopover(null);
    setCustomName("");
    setCustomColor(
      SECTION_MARKER_PRESETS[markers.length % SECTION_MARKER_PRESETS.length]
        .color
    );
    setAddPopover((prev) => (prev ? null : { beat: snapped, ...pos }));
  };

  const handleLaneDoubleClick = (e: React.MouseEvent<HTMLDivElement>) => {
    const rect = e.currentTarget.getBoundingClientRect();
    const rawBeat = Math.max(0, (e.clientX - rect.left) / zoom);
    const snapped = snapMarkerBeat(rawBeat);
    const pos = clampPopoverPosition(e.clientX, e.clientY + 10, 252, 244);
    setEditPopover(null);
    setCustomName("");
    setCustomColor(
      SECTION_MARKER_PRESETS[markers.length % SECTION_MARKER_PRESETS.length]
        .color
    );
    setAddPopover({ beat: snapped, ...pos });
  };

  const handleMarkerPointerDown = (
    e: React.PointerEvent<HTMLDivElement>,
    marker: SectionMarker
  ) => {
    if (e.button !== 0) return;
    e.stopPropagation();
    e.currentTarget.setPointerCapture(e.pointerId);
    dragRef.current = {
      id: marker.id,
      startClientX: e.clientX,
      origBeat: marker.beat,
      didDrag: false,
    };
  };

  const handleMarkerPointerMove = (e: React.PointerEvent<HTMLDivElement>) => {
    const drag = dragRef.current;
    if (!drag) return;
    const dx = e.clientX - drag.startClientX;
    if (!drag.didDrag && Math.abs(dx) < 3) return;
    if (!drag.didDrag) {
      drag.didDrag = true;
      onPushHistory();
    }
    const rawBeat = Math.max(0, drag.origBeat + dx / zoom);
    onMoveMarker(drag.id, snapMarkerBeat(rawBeat));
  };

  const handleMarkerPointerUp = (
    e: React.PointerEvent<HTMLDivElement>,
    marker: SectionMarker
  ) => {
    const drag = dragRef.current;
    if (!drag) return;
    try {
      e.currentTarget.releasePointerCapture(e.pointerId);
    } catch {
      // ignore
    }
    const wasDrag = drag.didDrag;
    dragRef.current = null;
    if (!wasDrag) {
      onJumpToBeat(marker.beat);
    }
  };

  const handleMarkerPointerCancel = (e: React.PointerEvent<HTMLDivElement>) => {
    if (!dragRef.current) return;
    try {
      e.currentTarget.releasePointerCapture(e.pointerId);
    } catch {
      // ignore
    }
    dragRef.current = null;
  };

  const openEditMenu = (
    e: React.MouseEvent<HTMLDivElement>,
    marker: SectionMarker
  ) => {
    e.preventDefault();
    e.stopPropagation();
    const pos = clampPopoverPosition(e.clientX, e.clientY + 8, 252, 252);
    setAddPopover(null);
    setEditName(marker.name);
    setEditPopover({ markerId: marker.id, ...pos });
  };

  const editingMarker = editPopover
    ? markers.find((m) => m.id === editPopover.markerId) ?? null
    : null;

  return (
    <div className="h-6 flex bg-[#13161D] border-b border-[#262C39]">
      {/* Sticky Left Corner: "+ Marker" button */}
      <div
        style={{ width: `${headerWidth}px` }}
        className="sticky left-0 z-30 shrink-0 h-full bg-[#13161D] border-r border-[#2E3442] px-2.5 flex items-center justify-between"
      >
        <span className="text-[10px] font-semibold uppercase tracking-wider text-[#7E899E] flex items-center gap-1 select-none">
          <Flag className="w-2.5 h-2.5 text-[#38BDF8]" />
          <span>Sections</span>
        </span>
        <button
          ref={addButtonRef}
          type="button"
          onClick={openAddAtPlayhead}
          title="Place a color-coded Song Section Marker at the playhead bar"
          className="h-[18px] px-1.5 rounded bg-[#1E232F] hover:bg-[#2A3142] border border-[#343C4F] text-[10px] font-semibold text-[#E2E8F0] flex items-center gap-0.5 cursor-pointer transition-colors"
        >
          <Plus className="w-2.5 h-2.5 text-[#38BDF8]" />
          <span>Marker</span>
        </button>
      </div>

      {/* Marker Strip */}
      <div
        onDoubleClick={handleLaneDoubleClick}
        style={{ width: `${totalGridWidth}px`, touchAction: "none" }}
        title="Double-click to place a Section Marker • Click marker to jump • Drag to snap to bars • Right-click to edit"
        className="relative h-full select-none cursor-pointer"
      >
        {markers.map((marker) => (
          <div
            key={marker.id}
            role="button"
            tabIndex={0}
            aria-label={`Section marker ${marker.name} at bar ${Math.floor(marker.beat / BEATS_PER_BAR) + 1}`}
            title={`${marker.name} (Bar ${Math.floor(marker.beat / BEATS_PER_BAR) + 1}) • Click to jump, drag to move, right-click to edit`}
            onPointerDown={(e) => handleMarkerPointerDown(e, marker)}
            onPointerMove={handleMarkerPointerMove}
            onPointerUp={(e) => handleMarkerPointerUp(e, marker)}
            onPointerCancel={handleMarkerPointerCancel}
            onContextMenu={(e) => openEditMenu(e, marker)}
            onDoubleClick={(e) => openEditMenu(e, marker)}
            style={{
              left: `${marker.beat * zoom}px`,
              borderColor: marker.color,
              backgroundColor: `${marker.color}26`,
            }}
            className="absolute top-[2px] bottom-[2px] z-[6] max-w-[140px] rounded-r-md border-l-[3px] border px-1.5 flex items-center gap-1 cursor-grab active:cursor-grabbing hover:brightness-115 transition-all"
          >
            <span
              style={{ backgroundColor: marker.color }}
              className="w-1.5 h-1.5 rounded-full shrink-0"
            />
            <span className="text-[10px] font-bold text-[#F8FAFC] truncate leading-none pointer-events-none">
              {marker.name}
            </span>
          </div>
        ))}
      </div>

      {/* Portaled Quick-Add Marker Popover */}
      {addPopover &&
        createPortal(
          <div
            ref={addPopoverRef}
            onPointerDown={(e) => e.stopPropagation()}
            style={{ left: `${addPopover.left}px`, top: `${addPopover.top}px` }}
            className="fixed z-[1000] w-[252px] rounded-xl bg-[#161922] border border-[#323949] shadow-2xl p-3 text-[#F1F4F9] select-none"
          >
            <div className="flex items-center justify-between pb-2 mb-2 border-b border-[#262B38]">
              <span className="text-[11px] font-bold">
                Add Marker · Bar{" "}
                {Math.floor(addPopover.beat / BEATS_PER_BAR) + 1}
              </span>
              <button
                type="button"
                onClick={() => setAddPopover(null)}
                aria-label="Close marker menu"
                className="p-0.5 rounded hover:bg-[#262B38] text-[#9BA5B8] hover:text-white cursor-pointer"
              >
                <X className="w-3.5 h-3.5" />
              </button>
            </div>

            <div className="grid grid-cols-2 gap-1.5 mb-2.5">
              {SECTION_MARKER_PRESETS.map((preset) => (
                <button
                  key={preset.name}
                  type="button"
                  onClick={() => {
                    onAddMarker(addPopover.beat, preset.name, preset.color);
                    setAddPopover(null);
                  }}
                  style={{ borderColor: `${preset.color}66` }}
                  className="h-7 px-2 rounded-md bg-[#1D222D] hover:bg-[#272E3D] border text-[11px] font-semibold text-[#F1F4F9] flex items-center gap-1.5 cursor-pointer transition-colors"
                >
                  <span
                    style={{ backgroundColor: preset.color }}
                    className="w-2 h-2 rounded-full shrink-0"
                  />
                  <span className="truncate">{preset.name}</span>
                </button>
              ))}
            </div>

            <form
              onSubmit={(e) => {
                e.preventDefault();
                const name = customName.trim();
                if (!name) return;
                onAddMarker(addPopover.beat, name, customColor);
                setAddPopover(null);
              }}
              className="space-y-2 pt-2 border-t border-[#262B38]"
            >
              <div className="flex items-center gap-1.5">
                <input
                  type="text"
                  value={customName}
                  onChange={(e) => setCustomName(e.target.value)}
                  placeholder="Custom section name..."
                  maxLength={32}
                  className="flex-1 h-7 px-2 rounded-md bg-[#0F1218] border border-[#2E3442] focus:border-[#38BDF8] outline-none text-[11px] text-[#F1F4F9]"
                />
                <button
                  type="submit"
                  disabled={!customName.trim()}
                  className="h-7 px-2.5 rounded-md bg-[#2563EB] hover:bg-[#3B82F6] disabled:opacity-40 text-[11px] font-semibold text-white cursor-pointer"
                >
                  Add
                </button>
              </div>
              <div className="flex items-center gap-1.5">
                {MARKER_SWATCHES.map((swatch) => (
                  <button
                    key={swatch}
                    type="button"
                    onClick={() => setCustomColor(swatch)}
                    aria-label={`Select color ${swatch}`}
                    style={{ backgroundColor: swatch }}
                    className={`w-4 h-4 rounded-full cursor-pointer transition-transform ${
                      customColor === swatch
                        ? "ring-2 ring-white scale-110"
                        : "opacity-75 hover:opacity-100"
                    }`}
                  />
                ))}
              </div>
            </form>
          </div>,
          document.body
        )}

      {/* Portaled Right-Click Edit / Recolor / Delete Popover */}
      {editPopover &&
        editingMarker &&
        createPortal(
          <div
            ref={editPopoverRef}
            onPointerDown={(e) => e.stopPropagation()}
            style={{ left: `${editPopover.left}px`, top: `${editPopover.top}px` }}
            className="fixed z-[1000] w-[252px] rounded-xl bg-[#161922] border border-[#323949] shadow-2xl p-3 text-[#F1F4F9] select-none"
          >
            <div className="flex items-center justify-between pb-2 mb-2 border-b border-[#262B38]">
              <span className="text-[11px] font-bold truncate">
                Edit Marker · Bar{" "}
                {Math.floor(editingMarker.beat / BEATS_PER_BAR) + 1}
              </span>
              <button
                type="button"
                onClick={() => setEditPopover(null)}
                aria-label="Close marker editor"
                className="p-0.5 rounded hover:bg-[#262B38] text-[#9BA5B8] hover:text-white cursor-pointer"
              >
                <X className="w-3.5 h-3.5" />
              </button>
            </div>

            <form
              onSubmit={(e) => {
                e.preventDefault();
                if (editName.trim()) {
                  onUpdateMarker(editingMarker.id, { name: editName.trim() });
                }
                setEditPopover(null);
              }}
              className="flex items-center gap-1.5 mb-2.5"
            >
              <input
                type="text"
                autoFocus
                value={editName}
                onChange={(e) => setEditName(e.target.value)}
                maxLength={32}
                className="flex-1 h-7 px-2 rounded-md bg-[#0F1218] border border-[#2E3442] focus:border-[#38BDF8] outline-none text-[11px] text-[#F1F4F9]"
              />
              <button
                type="submit"
                className="h-7 px-2.5 rounded-md bg-[#2563EB] hover:bg-[#3B82F6] text-[11px] font-semibold text-white cursor-pointer"
              >
                Save
              </button>
            </form>

            <div className="flex flex-wrap gap-1 mb-2.5">
              {SECTION_MARKER_PRESETS.map((preset) => (
                <button
                  key={preset.name}
                  type="button"
                  onClick={() => {
                    onUpdateMarker(editingMarker.id, {
                      name: preset.name,
                      color: preset.color,
                    });
                    setEditPopover(null);
                  }}
                  className="h-6 px-1.5 rounded bg-[#1E232F] hover:bg-[#2A3142] text-[10px] font-medium text-[#CBD5E1] cursor-pointer"
                >
                  {preset.name}
                </button>
              ))}
            </div>

            <div className="flex items-center justify-between pt-2 border-t border-[#262B38]">
              <div className="flex items-center gap-1.5">
                {MARKER_SWATCHES.map((swatch) => (
                  <button
                    key={swatch}
                    type="button"
                    onClick={() =>
                      onUpdateMarker(editingMarker.id, { color: swatch })
                    }
                    aria-label={`Recolor marker ${swatch}`}
                    style={{ backgroundColor: swatch }}
                    className={`w-4 h-4 rounded-full cursor-pointer transition-transform ${
                      editingMarker.color === swatch
                        ? "ring-2 ring-white scale-110"
                        : "opacity-75 hover:opacity-100"
                    }`}
                  />
                ))}
              </div>
              <button
                type="button"
                onClick={() => {
                  onDeleteMarker(editingMarker.id);
                  setEditPopover(null);
                }}
                title="Delete marker"
                aria-label="Delete marker"
                className="h-7 px-2 rounded-md bg-[#EF4444]/15 hover:bg-[#EF4444]/30 border border-[#EF4444]/40 text-[#FCA5A5] flex items-center gap-1 text-[10px] font-semibold cursor-pointer"
              >
                <Trash2 className="w-3 h-3" />
                <span>Delete</span>
              </button>
            </div>
          </div>,
          document.body
        )}
    </div>
  );
});
