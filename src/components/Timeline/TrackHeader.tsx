import { memo, useState } from "react";
import { Eraser, Pencil, Trash2 } from "lucide-react";
import { normalizeFxParams } from "../../lib/fxCatalog";
import { PresetIcon } from "./AddTrackMenu";
import { InstrumentPicker } from "./InstrumentPicker";
import { formatPan, PanKnob } from "./PanKnob";
import type { AudioInputDevice, Track } from "../../types/daw";

interface TrackHeaderProps {
  track: Track;
  width: number;
  selected: boolean;
  isRecordingActive: boolean;
  micDevices: AudioInputDevice[];
  onSelect: (id: string) => void;
  onRename: (id: string, name: string) => void;
  onInstrumentChange: (id: string, instrumentId: string) => void;
  onMicDeviceChange: (id: string, deviceName: string | null) => void;
  onToggleMute: (id: string) => void;
  onToggleSolo: (id: string) => void;
  onVolumeChange: (id: string, volume: number) => void;
  onPanChange: (id: string, pan: number) => void;
  onOpenFx: (id: string) => void;
  onClearNotes: (id: string) => void;
  onRemove: (id: string) => void;
}

export const TrackHeader = memo(function TrackHeader({
  track,
  width,
  selected,
  isRecordingActive,
  micDevices,
  onSelect,
  onRename,
  onInstrumentChange,
  onMicDeviceChange,
  onToggleMute,
  onToggleSolo,
  onVolumeChange,
  onPanChange,
  onOpenFx,
  onClearNotes,
  onRemove,
}: TrackHeaderProps) {
  const [editing, setEditing] = useState(false);
  const [nameDraft, setNameDraft] = useState(track.name);

  const isInstrumentTrack = track.preset !== "mic" && track.preset !== "fx";
  const normalizedFx = normalizeFxParams(track.fx);
  const activeFxCount = normalizedFx.bypassed
    ? 0
    : (normalizedFx.slots?.filter((s) => s.enabled).length ?? 0);

  const commitName = () => {
    setEditing(false);
    if (nameDraft.trim() && nameDraft.trim() !== track.name) {
      onRename(track.id, nameDraft.trim());
    } else {
      setNameDraft(track.name);
    }
  };

  return (
    <div
      onClick={() => onSelect(track.id)}
      style={{ width: `${width}px` }}
      className={`group relative h-[86px] shrink-0 border-b border-r border-[#2E3442] px-2.5 md:px-3 py-2 flex flex-col justify-between transition-colors cursor-pointer ${
        selected ? "bg-[#222733]" : "bg-[#1A1D24] hover:bg-[#1E222B]"
      }`}
    >
      {/* Color-coded left track rail */}
      <span
        className="absolute left-0 top-0 bottom-0 w-1 transition-opacity"
        style={{
          backgroundColor: track.color,
          opacity: selected ? 1 : 0.65,
        }}
      />

      {/* Row 1: Icon + Track name + REC/ARM + M/S + Clear/Delete */}
      <div className="flex items-center justify-between gap-1.5 pl-1">
        <div className="flex items-center gap-1.5 min-w-0 flex-1">
          <span
            className="w-6 h-6 rounded-md flex items-center justify-center shrink-0"
            style={{
              backgroundColor: `${track.color}26`,
              color: track.color,
            }}
          >
            <PresetIcon preset={track.preset} className="w-3.5 h-3.5" />
          </span>

          {editing ? (
            <input
              type="text"
              autoFocus
              value={nameDraft}
              onClick={(e) => e.stopPropagation()}
              onChange={(e) => setNameDraft(e.target.value)}
              onBlur={commitName}
              onKeyDown={(e) => {
                if (e.key === "Enter") commitName();
                if (e.key === "Escape") {
                  setNameDraft(track.name);
                  setEditing(false);
                }
              }}
              className="w-full bg-[#121418] text-xs font-medium text-[#F1F4F9] px-1.5 py-0.5 rounded border border-[#3D4557] focus:outline-none"
            />
          ) : (
            <div className="flex items-center gap-1 min-w-0">
              <span
                onDoubleClick={(e) => {
                  e.stopPropagation();
                  setNameDraft(track.name);
                  setEditing(true);
                }}
                title="Double-click to rename track"
                className="text-xs font-semibold text-[#F1F4F9] truncate"
              >
                {track.name}
              </span>
              <button
                type="button"
                onClick={(e) => {
                  e.stopPropagation();
                  setNameDraft(track.name);
                  setEditing(true);
                }}
                title="Rename track"
                aria-label={`Rename ${track.name}`}
                className={`touch-action-reveal p-0.5 rounded text-[#7E899E] hover:text-[#F1F4F9] transition-opacity cursor-pointer shrink-0 ${
                  selected
                    ? "opacity-75 hover:opacity-100"
                    : "opacity-0 group-hover:opacity-75 focus:opacity-100"
                }`}
              >
                <Pencil className="w-2.5 h-2.5" />
              </button>
            </div>
          )}

          {activeFxCount > 0 && (
            <button
              type="button"
              onClick={(e) => {
                e.stopPropagation();
                onOpenFx(track.id);
              }}
              title={`${activeFxCount} active effect${activeFxCount === 1 ? "" : "s"} — click to open FX Rack`}
              aria-label={`Open FX Rack for ${track.name} (${activeFxCount} active)`}
              className="px-1.5 py-0.5 rounded bg-[#A78BFA]/20 hover:bg-[#A78BFA]/35 border border-[#A78BFA]/45 text-[9px] font-bold text-[#DDD6FE] shrink-0 cursor-pointer transition-colors"
            >
              FX {activeFxCount}
            </button>
          )}

          {((isRecordingActive && selected) ||
            (track.preset === "mic" && track.mic.armed)) && (
            <span
              className={`px-1.5 py-0.5 rounded text-[9px] font-bold tracking-wide shrink-0 ${
                isRecordingActive && (selected || track.mic.armed)
                  ? "bg-[#FF5A4E]/25 text-[#FF5A4E] animate-pulse"
                  : "bg-[#FB7185]/15 text-[#FDA4AF]"
              }`}
            >
              {isRecordingActive ? "REC" : "ARM"}
            </span>
          )}
        </div>

        <div className="flex items-center gap-1 shrink-0">
          <button
            type="button"
            onClick={(e) => {
              e.stopPropagation();
              onToggleMute(track.id);
            }}
            aria-pressed={track.muted}
            title="Mute track"
            className={`h-7 w-7 pointer-coarse:h-10 pointer-coarse:w-10 rounded text-[11px] font-semibold transition-colors cursor-pointer ${
              track.muted
                ? "bg-[#FF5A4E] text-[#121418]"
                : "bg-[#121418] text-[#8F99AB] hover:text-white border border-[#2E3442]"
            }`}
          >
            M
          </button>
          <button
            type="button"
            onClick={(e) => {
              e.stopPropagation();
              onToggleSolo(track.id);
            }}
            aria-pressed={track.solo}
            title="Solo track"
            className={`h-7 w-7 pointer-coarse:h-10 pointer-coarse:w-10 rounded text-[11px] font-semibold transition-colors cursor-pointer ${
              track.solo
                ? "bg-[#F59E0B] text-[#121418]"
                : "bg-[#121418] text-[#8F99AB] hover:text-white border border-[#2E3442]"
            }`}
          >
            S
          </button>

          {(track.notes.length > 0 || track.audioClips.length > 0) && (
            <button
              type="button"
              onClick={(e) => {
                e.stopPropagation();
                onClearNotes(track.id);
              }}
              title="Clear all recorded notes or clips on this track"
              aria-label={`Clear content on ${track.name}`}
              className={`touch-action-reveal p-1.5 rounded text-[#8F99AB] hover:text-[#F59E0B] hover:bg-[#121418] transition-opacity cursor-pointer ${
                selected
                  ? "opacity-100"
                  : "opacity-0 group-hover:opacity-100 focus:opacity-100"
              }`}
            >
              <Eraser className="w-3.5 h-3.5" />
            </button>
          )}
          <button
            type="button"
            onClick={(e) => {
              e.stopPropagation();
              onRemove(track.id);
            }}
            title="Remove track"
            aria-label={`Remove ${track.name}`}
            className={`touch-action-reveal p-1.5 rounded text-[#8F99AB] hover:text-[#FF5A4E] hover:bg-[#121418] transition-opacity cursor-pointer ${
              selected
                ? "opacity-100"
                : "opacity-0 group-hover:opacity-100 focus:opacity-100"
            }`}
          >
            <Trash2 className="w-3.5 h-3.5" />
          </button>
        </div>
      </div>

      {/* Row 2: Instrument/Mic Picker + Wide Volume Slider + Pan Knob */}
      <div className="flex items-center gap-2 pl-1">
        {isInstrumentTrack ? (
          <InstrumentPicker
            compact
            value={track.instrumentId}
            trackPreset={track.preset}
            ariaLabel={`${track.name} instrument`}
            onChange={(instId) => onInstrumentChange(track.id, instId)}
          />
        ) : track.preset === "mic" ? (
          <select
            value={track.mic.inputDevice ?? ""}
            aria-label={`${track.name} microphone input`}
            title="Choose microphone input device"
            onClick={(e) => e.stopPropagation()}
            onChange={(e) => {
              onMicDeviceChange(
                track.id,
                e.target.value === "" ? null : e.target.value
              );
              e.currentTarget.blur();
            }}
            className="h-7 max-w-[100px] md:max-w-[116px] rounded bg-[#121418] border border-[#2E3442] hover:border-[#3D4557] px-1.5 text-[11px] text-[#E2E8F0] truncate focus:outline-none focus:border-[#FB7185] cursor-pointer"
          >
            <option value="">Default Mic</option>
            {micDevices.map((dev) => (
              <option key={dev.id} value={dev.name}>
                {dev.isDefault ? `★ ${dev.name}` : dev.name}
              </option>
            ))}
          </select>
        ) : (
          <span className="text-[11px] text-[#8F99AB] px-1.5 py-0.5 rounded bg-[#121418] border border-[#2E3442] truncate shrink-0">
            FX Track
          </span>
        )}

        <input
          type="range"
          min={0}
          max={100}
          value={track.volume}
          aria-label={`${track.name} volume`}
          title={`Volume: ${track.volume}%`}
          onClick={(e) => e.stopPropagation()}
          onChange={(e) => onVolumeChange(track.id, Number(e.target.value))}
          className="studio-slider flex-1 min-w-[68px] md:min-w-[82px]"
        />

        <div className="flex items-center gap-1 shrink-0">
          <PanKnob
            value={track.pan}
            color={track.color}
            label={track.name}
            onChange={(pan) => onPanChange(track.id, pan)}
          />
          <span
            className="text-[9px] font-medium tabular-nums text-[#8F99AB] w-5 text-center select-none hidden md:inline"
            title="Stereo Pan (L/C/R)"
          >
            {formatPan(track.pan)}
          </span>
        </div>
      </div>
    </div>
  );
});
