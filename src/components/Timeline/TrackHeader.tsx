import { memo, useEffect, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import {
  Activity,
  Eraser,
  Grid3X3,
  Headphones,
  Loader2,
  Mic,
  Pencil,
  Sparkles,
  Trash2,
  Wand2,
} from "lucide-react";
import {
  AUTOMATION_PRESETS,
  getTrackAutomationIndicatorColor,
  hasTrackAutomation,
} from "../../lib/automation";
import { normalizeFxParams } from "../../lib/fxCatalog";
import { canTrackRecordAudio } from "../../lib/recording";
import { isTrackMidiActive } from "../../store/useDawStore";
import { PresetIcon } from "./AddTrackMenu";
import { InstrumentPicker } from "./InstrumentPicker";
import { formatPan, PanKnob } from "./PanKnob";
import type {
  AudioInputDevice,
  AutomationPresetId,
  AutomationTarget,
  AutomationViewMode,
  HumanizeStyle,
  Track,
} from "../../types/daw";

const HUMANIZE_STYLE_OPTIONS: Array<{ value: HumanizeStyle; label: string }> = [
  { value: "trap_pocket", label: "Trap Pocket" },
  { value: "guitar_strum", label: "Guitar Strum" },
  { value: "piano_touch", label: "Piano Touch" },
  { value: "expressive_orchestra", label: "Expressive Orchestra" },
  { value: "subtle_groove", label: "Subtle Groove" },
];

function defaultHumanizeStyleForTrack(track: Track): HumanizeStyle {
  const lower = `${track.preset} ${track.name}`.toLowerCase();
  if (track.preset === "drums" || lower.includes("drum") || lower.includes("808")) {
    return "trap_pocket";
  }
  if (track.preset === "guitar" || lower.includes("guitar")) {
    return "guitar_strum";
  }
  if (track.preset === "piano" || lower.includes("piano")) {
    return "piano_touch";
  }
  if (
    track.preset === "strings" ||
    track.preset === "brass" ||
    lower.includes("string") ||
    lower.includes("brass")
  ) {
    return "expressive_orchestra";
  }
  return "subtle_groove";
}

interface TrackHeaderProps {
  track: Track;
  width: number;
  selected: boolean;
  isRecordingActive: boolean;
  isExtractingMidi?: boolean;
  automationView: AutomationViewMode;
  micDevices: AudioInputDevice[];
  onSelect: (id: string) => void;
  onRename: (id: string, name: string) => void;
  onInstrumentChange: (id: string, instrumentId: string) => void;
  onMicDeviceChange: (id: string, deviceName: string | null) => void;
  onToggleMute: (id: string) => void;
  onToggleSolo: (id: string) => void;
  onToggleArm?: (id: string) => void;
  onToggleMonitor?: (id: string) => void;
  onVolumeChange: (id: string, volume: number) => void;
  onPanChange: (id: string, pan: number) => void;
  onOpenFx: (id: string) => void;
  onOpenPianoRoll?: (id: string) => void;
  onSetAutomationView: (id: string, mode: AutomationViewMode) => void;
  onApplyAutomationPreset: (id: string, presetId: AutomationPresetId) => void;
  onClearAutomationLane: (id: string, target: AutomationTarget) => void;
  onHumanize: (id: string, amount: number, style: HumanizeStyle) => void;
  onExtractMidi?: (id: string) => void;
  onToggleHybridMode?: (id: string) => void;
  onClearNotes: (id: string) => void;
  onRemove: (id: string) => void;
}

export const TrackHeader = memo(function TrackHeader({
  track,
  width,
  selected,
  isRecordingActive,
  isExtractingMidi = false,
  automationView,
  micDevices,
  onSelect,
  onRename,
  onInstrumentChange,
  onMicDeviceChange,
  onToggleMute,
  onToggleSolo,
  onToggleArm,
  onToggleMonitor,
  onVolumeChange,
  onPanChange,
  onOpenFx,
  onOpenPianoRoll,
  onSetAutomationView,
  onApplyAutomationPreset,
  onClearAutomationLane,
  onHumanize,
  onExtractMidi,
  onToggleHybridMode,
  onClearNotes,
  onRemove,
}: TrackHeaderProps) {
  const [editing, setEditing] = useState(false);
  const [nameDraft, setNameDraft] = useState(track.name);
  const [humanizeOpen, setHumanizeOpen] = useState(false);
  const [autoMenuOpen, setAutoMenuOpen] = useState(false);
  const [humanizeStyle, setHumanizeStyle] = useState<HumanizeStyle>(() =>
    defaultHumanizeStyleForTrack(track)
  );
  const [humanizeAmount, setHumanizeAmount] = useState(55);
  const humanizeBtnRef = useRef<HTMLButtonElement | null>(null);
  const humanizePopoverRef = useRef<HTMLDivElement | null>(null);
  const autoBtnRef = useRef<HTMLButtonElement | null>(null);
  const autoPopoverRef = useRef<HTMLDivElement | null>(null);
  const [popoverPos, setPopoverPos] = useState<{ top: number; left: number }>({
    top: 100,
    left: 280,
  });
  const [autoPopoverPos, setAutoPopoverPos] = useState<{
    top: number;
    left: number;
  }>({
    top: 100,
    left: 280,
  });

  useLayoutEffect(() => {
    if (!autoMenuOpen || !autoBtnRef.current) return;
    const updatePos = () => {
      const rect = autoBtnRef.current?.getBoundingClientRect();
      if (!rect) return;
      const popWidth = 256;
      const left = Math.min(rect.right + 8, window.innerWidth - popWidth - 12);
      const top = Math.min(Math.max(12, rect.top - 10), window.innerHeight - 280);
      setAutoPopoverPos({ top, left });
    };
    updatePos();
    window.addEventListener("resize", updatePos);
    return () => window.removeEventListener("resize", updatePos);
  }, [autoMenuOpen]);

  useEffect(() => {
    if (!autoMenuOpen) return;
    const onPointerDown = (e: PointerEvent) => {
      const t = e.target as Node;
      if (
        autoPopoverRef.current?.contains(t) ||
        autoBtnRef.current?.contains(t)
      ) {
        return;
      }
      setAutoMenuOpen(false);
    };
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") setAutoMenuOpen(false);
    };
    window.addEventListener("pointerdown", onPointerDown);
    window.addEventListener("keydown", onKeyDown);
    return () => {
      window.removeEventListener("pointerdown", onPointerDown);
      window.removeEventListener("keydown", onKeyDown);
    };
  }, [autoMenuOpen]);

  useLayoutEffect(() => {
    if (!humanizeOpen || !humanizeBtnRef.current) return;
    const updatePos = () => {
      const rect = humanizeBtnRef.current?.getBoundingClientRect();
      if (!rect) return;
      const width = 260;
      const left = Math.min(rect.right + 8, window.innerWidth - width - 12);
      const top = Math.min(Math.max(12, rect.top - 10), window.innerHeight - 230);
      setPopoverPos({ top, left });
    };
    updatePos();
    window.addEventListener("resize", updatePos);
    return () => window.removeEventListener("resize", updatePos);
  }, [humanizeOpen]);

  useEffect(() => {
    if (!humanizeOpen) return;
    const onPointerDown = (e: PointerEvent) => {
      const target = e.target as Node;
      if (
        humanizePopoverRef.current?.contains(target) ||
        humanizeBtnRef.current?.contains(target)
      ) {
        return;
      }
      setHumanizeOpen(false);
    };
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") setHumanizeOpen(false);
    };
    window.addEventListener("pointerdown", onPointerDown);
    window.addEventListener("keydown", onKeyDown);
    return () => {
      window.removeEventListener("pointerdown", onPointerDown);
      window.removeEventListener("keydown", onKeyDown);
    };
  }, [humanizeOpen]);

  const isHybridTrack =
    track.hybridSourceMode === "audio" || track.hybridSourceMode === "midi";
  const isInstrumentTrack = isTrackMidiActive(track);
  const canArmAudio = canTrackRecordAudio(track);
  const trackAutomationDotColor = getTrackAutomationIndicatorColor(track);
  const trackHasVolAutomation = hasTrackAutomation(track, "volume");
  const trackHasFilterAutomation = hasTrackAutomation(track, "filterCutoff");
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

          {isRecordingActive && (selected || (canArmAudio && track.mic.armed)) && (
            <span className="px-1.5 py-0.5 rounded text-[9px] font-bold tracking-wide shrink-0 bg-[#FF5A4E]/25 text-[#FF5A4E] animate-pulse">
              REC
            </span>
          )}
        </div>

        <div className="flex items-center gap-1 shrink-0">
          {canArmAudio && onToggleArm && (
            <button
              type="button"
              onClick={(e) => {
                e.stopPropagation();
                onToggleArm(track.id);
              }}
              aria-pressed={track.mic.armed}
              aria-label={
                track.mic.armed
                  ? `Disarm ${track.name} for audio recording`
                  : `Arm ${track.name} for mic or guitar recording`
              }
              title={
                track.mic.armed
                  ? "Armed for Live Recording — click to disarm"
                  : "Arm Record (Mic / Direct Guitar)"
              }
              className={`h-7 w-7 pointer-coarse:h-10 pointer-coarse:w-10 rounded flex items-center justify-center transition-colors cursor-pointer border ${
                isRecordingActive && track.mic.armed
                  ? "bg-[#FF5A4E] border-[#FCA5A5] text-[#121418] animate-pulse"
                  : track.mic.armed
                    ? "bg-[#EF4444] border-[#FCA5A5]/80 text-white shadow-[0_0_10px_rgba(239,68,68,0.45)]"
                    : "bg-[#121418] border-[#2E3442] text-[#8F99AB] hover:text-[#FB7185] hover:border-[#FB7185]/50"
              }`}
            >
              <Mic className="w-3.5 h-3.5" />
            </button>
          )}
          {canArmAudio && track.mic.armed && onToggleMonitor && (
            <button
              type="button"
              onClick={(e) => {
                e.stopPropagation();
                onToggleMonitor(track.id);
              }}
              aria-pressed={track.mic.monitor}
              aria-label={`Toggle live input monitoring on ${track.name}`}
              title="Live Input Monitor (routes through this track's FX Rack) — Use headphones to avoid feedback"
              className={`h-7 w-7 pointer-coarse:h-10 pointer-coarse:w-10 rounded flex items-center justify-center transition-colors cursor-pointer border ${
                track.mic.monitor
                  ? "bg-[#F59E0B]/25 border-[#F59E0B]/70 text-[#FDE68A]"
                  : "bg-[#121418] border-[#2E3442] text-[#8F99AB] hover:text-[#FDE68A]"
              }`}
            >
              <Headphones className="w-3.5 h-3.5" />
            </button>
          )}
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

          <button
            ref={autoBtnRef}
            type="button"
            onClick={(e) => {
              e.stopPropagation();
              setAutoMenuOpen((v) => !v);
            }}
            aria-expanded={autoMenuOpen}
            aria-label={`Automation curves for ${track.name}`}
            title={
              automationView === "volume"
                ? "Automation: Volume (click to switch or apply presets)"
                : automationView === "filterCutoff"
                  ? "Automation: Filter Cutoff (click to switch or apply presets)"
                  : "Automation Curves (Volume & Filter sweeps)"
            }
            className={`relative h-7 w-7 pointer-coarse:h-10 pointer-coarse:w-10 rounded flex items-center justify-center transition-colors cursor-pointer border ${
              automationView === "volume"
                ? "bg-[#34D399]/20 border-[#34D399]/60 text-[#6EE7B7]"
                : automationView === "filterCutoff"
                  ? "bg-[#38BDF8]/20 border-[#38BDF8]/60 text-[#7DD3FC]"
                  : autoMenuOpen
                    ? "bg-[#232732] border-[#3D4557] text-white"
                    : "bg-[#121418] border-[#2E3442] text-[#8F99AB] hover:text-white"
            }`}
          >
            <Activity className="w-3.5 h-3.5" />
            {trackAutomationDotColor && automationView === "off" && (
              <span
                className="absolute top-0.5 right-0.5 w-1.5 h-1.5 rounded-full"
                style={{ backgroundColor: trackAutomationDotColor }}
              />
            )}
          </button>

          {isInstrumentTrack && onOpenPianoRoll && (
            <button
              type="button"
              onClick={(e) => {
                e.stopPropagation();
                onOpenPianoRoll(track.id);
              }}
              title="Open Piano Roll editor"
              aria-label={`Open Piano Roll for ${track.name}`}
              className={`touch-action-reveal p-1.5 rounded transition-opacity cursor-pointer ${
                selected
                  ? "text-[#8F99AB] hover:text-[#7DD3FC] hover:bg-[#121418] opacity-100"
                  : "text-[#8F99AB] hover:text-[#7DD3FC] hover:bg-[#121418] opacity-0 group-hover:opacity-100 focus:opacity-100"
              }`}
            >
              <Grid3X3 className="w-3.5 h-3.5" />
            </button>
          )}

          {isInstrumentTrack && track.notes.length > 0 && (
            <button
              ref={humanizeBtnRef}
              type="button"
              onClick={(e) => {
                e.stopPropagation();
                if (!humanizeOpen) {
                  setHumanizeStyle(defaultHumanizeStyleForTrack(track));
                }
                setHumanizeOpen((v) => !v);
              }}
              title="Humanize MIDI feel"
              aria-label={`Humanize ${track.name}`}
              aria-expanded={humanizeOpen}
              className={`touch-action-reveal p-1.5 rounded transition-opacity cursor-pointer ${
                humanizeOpen
                  ? "bg-[#38BDF8]/20 text-[#7DD3FC] opacity-100"
                  : selected
                  ? "text-[#8F99AB] hover:text-[#7DD3FC] hover:bg-[#121418] opacity-100"
                  : "text-[#8F99AB] hover:text-[#7DD3FC] hover:bg-[#121418] opacity-0 group-hover:opacity-100 focus:opacity-100"
              }`}
            >
              <Sparkles className="w-3.5 h-3.5" />
            </button>
          )}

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

      {/* Row 2: Smart Hybrid Audio/MIDI Toggle + Instrument/Mic Picker + Volume + Pan */}
      <div className="flex items-center gap-1.5 pl-1">
        {isHybridTrack && onToggleHybridMode && (
          <button
            type="button"
            disabled={isExtractingMidi}
            onClick={(e) => {
              e.stopPropagation();
              onToggleHybridMode(track.id);
            }}
            title={
              track.hybridSourceMode === "midi"
                ? `Playing editable MIDI${
                    track.hybridMatchScore != null
                      ? ` (${Math.round(track.hybridMatchScore)}% audio match)`
                      : ""
                  } — click to switch to synced Audio Stem`
                : isExtractingMidi
                  ? "Extracting editable MIDI from this stem..."
                  : `Playing synced Audio Stem${
                      track.hybridMatchScore != null
                        ? ` (MIDI match ${Math.round(track.hybridMatchScore)}%)`
                        : ""
                    } — click to switch to editable MIDI`
            }
            aria-label={
              track.hybridSourceMode === "midi"
                ? `Switch ${track.name} to Audio Stem`
                : `Switch ${track.name} to editable MIDI`
            }
            className={`h-7 px-2 rounded border text-[10px] font-semibold tracking-tight shrink-0 flex items-center gap-1 transition-colors cursor-pointer disabled:opacity-60 disabled:cursor-wait ${
              track.hybridSourceMode === "midi"
                ? "bg-[#34D399]/18 hover:bg-[#34D399]/30 border-[#34D399]/50 text-[#A7F3D0]"
                : "bg-[#38BDF8]/16 hover:bg-[#38BDF8]/28 border-[#38BDF8]/45 text-[#BAE6FD]"
            }`}
          >
            {isExtractingMidi ? (
              <>
                <Loader2 className="w-3 h-3 animate-spin" />
                <span>Extracting...</span>
              </>
            ) : track.hybridSourceMode === "midi" ? (
              <span>
                {track.hybridMatchScore != null
                  ? `MIDI • ${Math.round(track.hybridMatchScore)}%`
                  : "MIDI"}
              </span>
            ) : (
              <span>Audio Stem</span>
            )}
          </button>
        )}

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
        ) : isHybridTrack ? null : track.audioClips.length > 0 && onExtractMidi ? (
          <button
            type="button"
            disabled={isExtractingMidi}
            onClick={(e) => {
              e.stopPropagation();
              onExtractMidi(track.id);
            }}
            title={
              isExtractingMidi
                ? "Transcribing stem to editable MIDI..."
                : "Extract editable MIDI track from this audio stem and mute the original"
            }
            aria-label={`Extract MIDI from ${track.name}`}
            className="h-7 px-2 rounded bg-[#A78BFA]/15 hover:bg-[#A78BFA]/28 border border-[#A78BFA]/45 text-[10.5px] font-semibold text-[#E9D5FF] flex items-center gap-1 shrink-0 transition-colors cursor-pointer disabled:opacity-60 disabled:cursor-wait"
          >
            {isExtractingMidi ? (
              <Loader2 className="w-3 h-3 animate-spin" />
            ) : (
              <Wand2 className="w-3 h-3" />
            )}
            <span>{isExtractingMidi ? "Extracting..." : "Extract MIDI"}</span>
          </button>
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

      {autoMenuOpen &&
        createPortal(
          <div
            ref={autoPopoverRef}
            role="dialog"
            aria-label={`Automation for ${track.name}`}
            style={{
              top: `${autoPopoverPos.top}px`,
              left: `${autoPopoverPos.left}px`,
            }}
            onClick={(e) => e.stopPropagation()}
            onPointerDown={(e) => e.stopPropagation()}
            className="fixed z-50 w-[256px] rounded-xl bg-[#1A1D24] border border-[#3D4557] shadow-2xl p-3 flex flex-col gap-2.5 text-[#F1F4F9]"
          >
            <div className="flex items-center justify-between">
              <div className="flex items-center gap-1.5 text-xs font-semibold">
                <Activity className="w-3.5 h-3.5 text-[#34D399]" />
                <span>Automation Lane</span>
              </div>
              <span className="text-[10px] text-[#8F99AB] truncate max-w-[100px]">
                {track.name}
              </span>
            </div>

            {/* Mode selector: Off | Volume | Filter */}
            <div className="grid grid-cols-3 gap-1 p-0.5 rounded-lg bg-[#121418] border border-[#2E3442]">
              {(
                [
                  { id: "off", label: "Off" },
                  { id: "volume", label: "Volume" },
                  { id: "filterCutoff", label: "Filter" },
                ] as const
              ).map((opt) => {
                const active = automationView === opt.id;
                const hasPts =
                  opt.id === "volume"
                    ? trackHasVolAutomation
                    : opt.id === "filterCutoff"
                      ? trackHasFilterAutomation
                      : false;
                return (
                  <button
                    key={opt.id}
                    type="button"
                    onClick={() => onSetAutomationView(track.id, opt.id)}
                    className={`h-7 rounded-md text-[11px] font-semibold flex items-center justify-center gap-1 transition-colors cursor-pointer ${
                      active
                        ? opt.id === "volume"
                          ? "bg-[#34D399]/25 text-[#6EE7B7]"
                          : opt.id === "filterCutoff"
                            ? "bg-[#38BDF8]/25 text-[#7DD3FC]"
                            : "bg-[#2C3240] text-white"
                        : "text-[#8F99AB] hover:text-white"
                    }`}
                  >
                    <span>{opt.label}</span>
                    {hasPts && (
                      <span
                        className="w-1.5 h-1.5 rounded-full"
                        style={{
                          backgroundColor:
                            opt.id === "volume" ? "#34D399" : "#38BDF8",
                        }}
                      />
                    )}
                  </button>
                );
              })}
            </div>

            {/* One-click starter presets */}
            <div className="flex flex-col gap-1">
              <span className="text-[10px] font-semibold uppercase tracking-wider text-[#7E899E]">
                Quick Starter Curves
              </span>
              {AUTOMATION_PRESETS.map((preset) => (
                <button
                  key={preset.id}
                  type="button"
                  title={preset.description}
                  onClick={() => {
                    onApplyAutomationPreset(track.id, preset.id);
                    setAutoMenuOpen(false);
                  }}
                  className="h-7 px-2.5 rounded-lg bg-[#121418] hover:bg-[#232732] border border-[#2E3442] hover:border-[#3D4557] text-[11px] font-medium text-[#E2E8F0] flex items-center justify-between transition-colors cursor-pointer"
                >
                  <span>{preset.label}</span>
                  <span
                    className="text-[9px] font-bold uppercase"
                    style={{
                      color:
                        preset.target === "volume" ? "#34D399" : "#38BDF8",
                    }}
                  >
                    {preset.target === "volume" ? "Vol" : "LPF"}
                  </span>
                </button>
              ))}
            </div>

            {automationView !== "off" &&
              hasTrackAutomation(track, automationView) && (
                <button
                  type="button"
                  onClick={() => {
                    onClearAutomationLane(track.id, automationView);
                  }}
                  className="h-7 rounded-lg bg-[#3A1E24] hover:bg-[#4D252D] border border-[#FB7185]/40 text-[11px] font-semibold text-[#FDA4AF] transition-colors cursor-pointer"
                >
                  Clear {automationView === "volume" ? "Volume" : "Filter"} Lane
                </button>
              )}
          </div>,
          document.body
        )}

      {humanizeOpen &&
        createPortal(
          <div
            ref={humanizePopoverRef}
            role="dialog"
            aria-label={`Humanize ${track.name}`}
            style={{ top: `${popoverPos.top}px`, left: `${popoverPos.left}px` }}
            onClick={(e) => e.stopPropagation()}
            onPointerDown={(e) => e.stopPropagation()}
            className="fixed z-50 w-[260px] rounded-xl bg-[#1A1D24] border border-[#3D4557] shadow-2xl p-3 flex flex-col gap-2.5 text-[#F1F4F9]"
          >
            <div className="flex items-center justify-between">
              <div className="flex items-center gap-1.5 text-xs font-semibold">
                <Sparkles className="w-3.5 h-3.5 text-[#38BDF8]" />
                <span>Humanize MIDI Feel</span>
              </div>
              <span className="text-[10px] text-[#8F99AB] tabular-nums">
                {humanizeAmount}%
              </span>
            </div>

            <label className="flex flex-col gap-1 text-[11px] text-[#C9D1DF]">
              <span>Feel Style</span>
              <select
                value={humanizeStyle}
                onChange={(e) =>
                  setHumanizeStyle(e.target.value as HumanizeStyle)
                }
                className="h-7 rounded bg-[#121418] border border-[#2E3442] px-2 text-xs text-[#F1F4F9] focus:outline-none focus:border-[#38BDF8] cursor-pointer"
              >
                {HUMANIZE_STYLE_OPTIONS.map((opt) => (
                  <option key={opt.value} value={opt.value}>
                    {opt.label}
                  </option>
                ))}
              </select>
            </label>

            <label className="flex flex-col gap-1 text-[11px] text-[#C9D1DF]">
              <span>Amount</span>
              <input
                type="range"
                min={0}
                max={100}
                value={humanizeAmount}
                onChange={(e) => setHumanizeAmount(Number(e.target.value))}
                className="studio-slider w-full"
              />
            </label>

            <p className="text-[10px] leading-relaxed text-[#8F99AB]">
              Adds subtle timing, loudness &amp; strum variations so MIDI feels
              played by a real musician.
            </p>

            <button
              type="button"
              onClick={() => {
                onHumanize(track.id, humanizeAmount / 100, humanizeStyle);
                setHumanizeOpen(false);
              }}
              className="h-8 rounded-lg bg-[#2563EB] hover:bg-[#3B82F6] text-xs font-semibold text-white transition-colors cursor-pointer"
            >
              Apply Humanize
            </button>
          </div>,
          document.body
        )}
    </div>
  );
});
