import {
  BarChart2,
  BoxSelect,
  FoldVertical,
  Layers,
  ListMusic,
  Magnet,
  Maximize2,
  Minimize2,
  Music2,
  Pencil,
  Scissors,
  Sparkles,
  ZoomIn,
  ZoomOut,
} from "lucide-react";
import { MUSICAL_KEY_ROOTS } from "../../../lib/instruments";
import {
  SNAP_OPTIONS,
  type PianoRollTool,
  type QuantizeStrength,
  type SnapDivision,
} from "../../../lib/pianoRoll";

interface PianoRollToolbarProps {
  trackName: string;
  trackColor: string;
  noteCount: number;
  selectedCount: number;
  isDrum: boolean;
  tool: PianoRollTool;
  onSelectTool: (tool: PianoRollTool) => void;
  snapDivision: SnapDivision;
  onChangeSnap: (division: SnapDivision) => void;
  musicalKey: string | null;
  onChangeMusicalKey: (key: string | null) => void;
  scaleHighlight: boolean;
  onToggleScaleHighlight: () => void;
  foldToScale: boolean;
  onToggleFoldToScale: () => void;
  hiddenOutOfScaleCount: number;
  chordPaletteOpen?: boolean;
  onToggleChordPalette?: () => void;
  ghostNotesEnabled: boolean;
  onToggleGhostNotes: () => void;
  quantizeStrength: QuantizeStrength;
  onChangeQuantizeStrength: (strength: QuantizeStrength) => void;
  onQuantize: () => void;
  velocityLaneOpen: boolean;
  onToggleVelocityLane: () => void;
  zoomX: number;
  onZoomXChange: (nextZoom: number) => void;
  expanded: boolean;
  onToggleExpand: () => void;
}

const KEY_CHOICES: string[] = [
  ...MUSICAL_KEY_ROOTS.map((r) => `${r} Major`),
  ...MUSICAL_KEY_ROOTS.map((r) => `${r} Minor`),
];

export function PianoRollToolbar({
  trackName,
  trackColor,
  noteCount,
  selectedCount,
  isDrum,
  tool,
  onSelectTool,
  snapDivision,
  onChangeSnap,
  musicalKey,
  onChangeMusicalKey,
  scaleHighlight,
  onToggleScaleHighlight,
  foldToScale,
  onToggleFoldToScale,
  hiddenOutOfScaleCount,
  chordPaletteOpen = false,
  onToggleChordPalette,
  ghostNotesEnabled,
  onToggleGhostNotes,
  quantizeStrength,
  onChangeQuantizeStrength,
  onQuantize,
  velocityLaneOpen,
  onToggleVelocityLane,
  zoomX,
  onZoomXChange,
  expanded,
  onToggleExpand,
}: PianoRollToolbarProps) {
  return (
    <div className="h-9 shrink-0 px-2.5 bg-[#1B1F27] border-b border-[#2E3442] flex items-center justify-between gap-2 overflow-x-auto select-none">
      {/* Left: Track badge & Tools */}
      <div className="flex items-center gap-2 shrink-0">
        <div className="flex items-center gap-1.5 px-2 py-0.5 rounded bg-[#14171E] border border-[#2E3442]">
          <span
            className="w-2 h-2 rounded-full shrink-0"
            style={{ backgroundColor: trackColor }}
          />
          <span className="text-[11px] font-semibold text-[#F1F4F9] max-w-[120px] truncate">
            {trackName}
          </span>
          <span className="text-[10px] font-mono text-[#7E8799]">
            {noteCount}
          </span>
          {selectedCount > 0 && (
            <span className="text-[10px] font-mono font-semibold text-sky-300 bg-sky-500/15 px-1 rounded">
              {selectedCount} sel
            </span>
          )}
        </div>

        {/* Tool selector */}
        <div
          className="flex items-center rounded bg-[#14171E] border border-[#2E3442] p-0.5"
          role="group"
          aria-label="Piano Roll tools"
        >
          <button
            type="button"
            onClick={() => onSelectTool("smart")}
            title="Smart Tool (1): Left-click draw, drag move/resize, right-click delete"
            className={`px-2 py-0.5 rounded text-[11px] font-medium flex items-center gap-1 transition-colors cursor-pointer ${
              tool === "smart"
                ? "bg-sky-500/20 text-sky-300 border border-sky-400/40"
                : "text-[#9AA3B5] hover:text-[#F1F4F9] border border-transparent"
            }`}
          >
            <Pencil className="w-3 h-3" />
            <span>Smart</span>
          </button>
          <button
            type="button"
            onClick={() => onSelectTool("select")}
            title="Select Tool (2): Drag marquee box to select multiple notes"
            className={`px-2 py-0.5 rounded text-[11px] font-medium flex items-center gap-1 transition-colors cursor-pointer ${
              tool === "select"
                ? "bg-sky-500/20 text-sky-300 border border-sky-400/40"
                : "text-[#9AA3B5] hover:text-[#F1F4F9] border border-transparent"
            }`}
          >
            <BoxSelect className="w-3 h-3" />
            <span>Select</span>
          </button>
          <button
            type="button"
            onClick={() => onSelectTool("slice")}
            title="Slice Tool (3): Split notes cleanly at the grid line (hold Alt for free cut)"
            className={`px-2 py-0.5 rounded text-[11px] font-medium flex items-center gap-1 transition-colors cursor-pointer ${
              tool === "slice"
                ? "bg-amber-500/20 text-amber-300 border border-amber-400/40"
                : "text-[#9AA3B5] hover:text-[#F1F4F9] border border-transparent"
            }`}
          >
            <Scissors className="w-3 h-3" />
            <span>Slice</span>
          </button>
        </div>

        {/* Snap selector */}
        <label className="flex items-center gap-1 px-2 py-0.5 rounded bg-[#14171E] border border-[#2E3442] text-[11px] text-[#9AA3B5]">
          <Magnet className="w-3 h-3 text-sky-400 shrink-0" />
          <span className="sr-only">Snap Grid</span>
          <select
            value={snapDivision}
            onChange={(e) => onChangeSnap(e.target.value as SnapDivision)}
            title="Snap Grid Division (hold Alt while dragging to temporarily bypass snap)"
            className="bg-transparent text-[#F1F4F9] text-[11px] font-mono focus:outline-none cursor-pointer"
          >
            {SNAP_OPTIONS.map((opt) => (
              <option key={opt.id} value={opt.id} className="bg-[#1B1F27] text-[#F1F4F9]">
                {opt.label}
              </option>
            ))}
          </select>
        </label>
      </div>

      {/* Center: Beginner Superpowers */}
      <div className="flex items-center gap-1.5 shrink-0">
        {!isDrum && (
          <>
            <label
              className="flex items-center gap-1 px-1.5 py-0.5 rounded bg-[#14171E] border border-[#2E3442] text-[11px] text-[#9AA3B5]"
              title="Project Musical Key for Scale Highlight & Fold"
            >
              <Music2 className="w-3 h-3 text-violet-400 shrink-0" />
              <select
                value={musicalKey ?? ""}
                onChange={(e) => onChangeMusicalKey(e.target.value || null)}
                className="bg-transparent text-[#F1F4F9] text-[11px] font-medium focus:outline-none cursor-pointer max-w-[92px]"
              >
                <option value="" className="bg-[#1B1F27] text-[#9AA3B5]">
                  Key: None
                </option>
                {KEY_CHOICES.map((k) => (
                  <option key={k} value={k} className="bg-[#1B1F27] text-[#F1F4F9]">
                    {k}
                  </option>
                ))}
              </select>
            </label>

            <button
              type="button"
              onClick={onToggleScaleHighlight}
              title="Highlight in-scale notes on the grid and piano keyboard"
              className={`px-2 py-0.5 rounded text-[11px] font-medium border transition-colors cursor-pointer ${
                scaleHighlight && musicalKey
                  ? "bg-violet-500/20 text-violet-200 border-violet-400/45"
                  : "bg-[#14171E] text-[#9AA3B5] border-[#2E3442] hover:text-[#F1F4F9]"
              }`}
            >
              Scale
            </button>

            <button
              type="button"
              onClick={onToggleFoldToScale}
              title="Fold to Scale: hide out-of-key rows so every note stays in key"
              className={`px-2 py-0.5 rounded text-[11px] font-medium flex items-center gap-1 border transition-colors cursor-pointer ${
                foldToScale && musicalKey
                  ? "bg-violet-500/25 text-violet-100 border-violet-400/55"
                  : "bg-[#14171E] text-[#9AA3B5] border-[#2E3442] hover:text-[#F1F4F9]"
              }`}
            >
              <FoldVertical className="w-3 h-3" />
              <span>Fold</span>
            </button>

            {foldToScale && hiddenOutOfScaleCount > 0 && (
              <span
                title="Out-of-scale notes are safely preserved. Disable Fold to view or edit them."
                className="px-1.5 py-0.5 rounded bg-amber-500/15 border border-amber-400/35 text-[10px] font-mono text-amber-300"
              >
                {hiddenOutOfScaleCount} hidden
              </span>
            )}

            {onToggleChordPalette && (
              <button
                type="button"
                onClick={onToggleChordPalette}
                aria-pressed={chordPaletteOpen}
                title="Chord Progression Palette: audition and drop key-matched 4-bar progressions in one click"
                className={`px-2 py-0.5 rounded text-[11px] font-medium flex items-center gap-1 border transition-colors cursor-pointer ${
                  chordPaletteOpen
                    ? "bg-amber-500/20 text-amber-200 border-amber-400/50"
                    : "bg-[#14171E] text-[#9AA3B5] border-[#2E3442] hover:text-[#F1F4F9]"
                }`}
              >
                <ListMusic className="w-3 h-3" />
                <span>Chords</span>
              </button>
            )}
          </>
        )}

        <button
          type="button"
          onClick={onToggleGhostNotes}
          title="Ghost Notes: show notes from other MIDI tracks faintly in the background"
          className={`px-2 py-0.5 rounded text-[11px] font-medium flex items-center gap-1 border transition-colors cursor-pointer ${
            ghostNotesEnabled
              ? "bg-teal-500/15 text-teal-200 border-teal-400/40"
              : "bg-[#14171E] text-[#9AA3B5] border-[#2E3442] hover:text-[#F1F4F9]"
          }`}
        >
          <Layers className="w-3 h-3" />
          <span>Ghost</span>
        </button>

        {/* Quantize split button */}
        <div className="flex items-center rounded bg-[#14171E] border border-[#2E3442] overflow-hidden">
          <button
            type="button"
            onClick={onQuantize}
            disabled={noteCount === 0}
            title={
              selectedCount > 0
                ? `Quantize ${selectedCount} selected notes (${quantizeStrength === 1 ? "100% Exact" : "50% Tight"})`
                : `Quantize all notes in track (${quantizeStrength === 1 ? "100% Exact" : "50% Tight"})`
            }
            className="px-2 py-0.5 text-[11px] font-medium text-[#F1F4F9] hover:bg-[#232834] disabled:opacity-40 flex items-center gap-1 cursor-pointer transition-colors"
          >
            <Sparkles className="w-3 h-3 text-emerald-400" />
            <span>Quantize</span>
          </button>
          <button
            type="button"
            onClick={() =>
              onChangeQuantizeStrength(quantizeStrength === 1.0 ? 0.5 : 1.0)
            }
            title="Toggle Quantize Strength: 50% Tight vs 100% Exact"
            className="px-1.5 py-0.5 border-l border-[#2E3442] text-[10px] font-mono text-emerald-300 hover:bg-[#232834] cursor-pointer transition-colors"
          >
            {quantizeStrength === 1.0 ? "100%" : "50%"}
          </button>
        </div>
      </div>

      {/* Right: Velocity, Zoom, Expand */}
      <div className="flex items-center gap-1.5 shrink-0">
        <button
          type="button"
          onClick={onToggleVelocityLane}
          title="Toggle Velocity Lane"
          className={`px-2 py-0.5 rounded text-[11px] font-medium flex items-center gap-1 border transition-colors cursor-pointer ${
            velocityLaneOpen
              ? "bg-sky-500/15 text-sky-200 border-sky-400/40"
              : "bg-[#14171E] text-[#9AA3B5] border-[#2E3442] hover:text-[#F1F4F9]"
          }`}
        >
          <BarChart2 className="w-3 h-3" />
          <span>Vel</span>
        </button>

        <div className="flex items-center rounded bg-[#14171E] border border-[#2E3442]">
          <button
            type="button"
            onClick={() => onZoomXChange(Math.max(32, Math.round(zoomX * 0.8)))}
            title="Zoom Out Horizontally"
            className="p-1 text-[#9AA3B5] hover:text-[#F1F4F9] cursor-pointer"
          >
            <ZoomOut className="w-3 h-3" />
          </button>
          <button
            type="button"
            onClick={() => onZoomXChange(Math.min(240, Math.round(zoomX * 1.25)))}
            title="Zoom In Horizontally"
            className="p-1 border-l border-[#2E3442] text-[#9AA3B5] hover:text-[#F1F4F9] cursor-pointer"
          >
            <ZoomIn className="w-3 h-3" />
          </button>
        </div>

        <button
          type="button"
          onClick={onToggleExpand}
          title={expanded ? "Restore standard dock height" : "Expand Piano Roll height"}
          className="p-1 rounded bg-[#14171E] border border-[#2E3442] text-[#9AA3B5] hover:text-[#F1F4F9] cursor-pointer"
        >
          {expanded ? (
            <Minimize2 className="w-3.5 h-3.5" />
          ) : (
            <Maximize2 className="w-3.5 h-3.5" />
          )}
        </button>
      </div>
    </div>
  );
}
