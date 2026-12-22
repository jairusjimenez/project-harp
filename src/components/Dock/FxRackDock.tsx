import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import {
  ArrowLeft,
  ArrowRight,
  ChevronDown,
  ChevronRight,
  Plus,
  Power,
  Sparkles,
  Trash2,
  X,
} from "lucide-react";
import {
  formatFilterMode,
  FX_CATEGORY_ORDER,
  FX_EFFECT_CATALOG,
  FX_PRESETS,
  getFxEffectMeta,
  MAX_FX_SLOTS,
  normalizeFxParams,
} from "../../lib/fxCatalog";
import { useDawStore } from "../../store/useDawStore";
import type { FxEffectType, FxSlot, Track } from "../../types/daw";

interface FxRackDockProps {
  track: Track;
}

interface SliderRowProps {
  label: string;
  value: number;
  min?: number;
  max?: number;
  displayValue: string;
  disabled: boolean;
  accentColor: string;
  onChange: (value: number) => void;
}

function SliderRow({
  label,
  value,
  min = 0,
  max = 100,
  displayValue,
  disabled,
  accentColor,
  onChange,
}: SliderRowProps) {
  return (
    <div className="flex flex-col gap-0.5">
      <div className="flex items-center justify-between text-[10px]">
        <span className="text-[#9BA5B8]">{label}</span>
        <span
          className="font-semibold tabular-nums"
          style={{ color: disabled ? "#647086" : accentColor }}
        >
          {displayValue}
        </span>
      </div>
      <input
        type="range"
        min={min}
        max={max}
        value={value}
        disabled={disabled}
        aria-label={label}
        onChange={(e) => onChange(Number(e.target.value))}
        className="studio-slider w-full"
      />
    </div>
  );
}

interface FxSlotCardProps {
  slot: FxSlot;
  index: number;
  total: number;
  bypassed: boolean;
  onToggle: () => void;
  onRemove: () => void;
  onMove: (direction: -1 | 1) => void;
  onChange: (patch: Partial<Omit<FxSlot, "id" | "effect">>) => void;
}

function FxSlotCard({
  slot,
  index,
  total,
  bypassed,
  onToggle,
  onRemove,
  onMove,
  onChange,
}: FxSlotCardProps) {
  const meta = getFxEffectMeta(slot.effect);
  const active = slot.enabled && !bypassed;
  const isDense = meta.params.length >= 3;

  return (
    <div
      className={`h-full rounded-xl border p-2.5 flex flex-col justify-between gap-1.5 transition-all shrink-0 ${
        isDense ? "min-w-[228px] w-[232px]" : "min-w-[196px] w-[200px]"
      } ${
        active
          ? "bg-[#232732] border-[#3A4254]"
          : "bg-[#161920] border-[#262B37]"
      }`}
    >
      {/* Card Header */}
      <div className="flex items-start justify-between gap-1.5 shrink-0">
        <div className="min-w-0 flex-1">
          <div className="flex items-center gap-1.5">
            <span
              className="w-2 h-2 rounded-full shrink-0"
              style={{ backgroundColor: active ? meta.accent : "#4B5568" }}
            />
            <span className="text-xs font-semibold text-[#F1F4F9] leading-tight truncate">
              {meta.name}
            </span>
          </div>
          <div className="text-[10px] text-[#7E899E] truncate pl-3.5">
            {meta.subtitle}
          </div>
        </div>

        <button
          type="button"
          onClick={onToggle}
          disabled={bypassed}
          aria-pressed={slot.enabled}
          title={slot.enabled ? `Turn ${meta.name} off` : `Turn ${meta.name} on`}
          className={`h-7 pointer-coarse:h-9 px-2 rounded border text-[10px] font-semibold flex items-center gap-1 shrink-0 cursor-pointer transition-colors disabled:opacity-40 ${
            active
              ? "text-[#F1F4F9]"
              : "bg-[#121418] border-[#2E3442] text-[#7E899E] hover:text-[#F1F4F9]"
          }`}
          style={
            active
              ? {
                  backgroundColor: `${meta.accent}24`,
                  borderColor: `${meta.accent}88`,
                  color: meta.accent,
                }
              : undefined
          }
        >
          {slot.enabled ? "ON" : "OFF"}
        </button>
      </div>

      {/* Effect Sliders (2-column grid for 3-param effects like 3-Band EQ so nothing clips vertically) */}
      <div
        className={`flex-1 min-h-0 overflow-y-auto pr-0.5 transition-opacity ${
          active ? "opacity-100" : "opacity-45"
        }`}
      >
        {isDense ? (
          <div className="grid grid-cols-2 gap-x-2.5 gap-y-1.5">
            {meta.params.map((spec) =>
              slot.effect === "filter" && spec.key === "param3" ? (
                <div key={spec.key} className="flex flex-col gap-0.5">
                  <div className="flex items-center justify-between text-[10px]">
                    <span className="text-[#9BA5B8]">{spec.label}</span>
                    <span
                      className="font-semibold tabular-nums"
                      style={{ color: !active ? "#647086" : meta.accent }}
                    >
                      {formatFilterMode(slot.param3)}
                    </span>
                  </div>
                  <div className="grid grid-cols-3 gap-0.5 bg-[#121418] p-0.5 rounded-md border border-[#2A303E]">
                    {(
                      [
                        { label: "LPF", value: 15 },
                        { label: "HPF", value: 50 },
                        { label: "BPF", value: 85 },
                      ] as const
                    ).map((opt) => {
                      const isCurrent = formatFilterMode(slot.param3) === opt.label;
                      return (
                        <button
                          key={opt.label}
                          type="button"
                          disabled={!active}
                          onClick={() => onChange({ param3: opt.value })}
                          className={`h-5 rounded text-[9px] font-semibold transition-colors cursor-pointer disabled:cursor-default ${
                            isCurrent
                              ? "bg-[#06B6D4]/25 text-[#67E8F9]"
                              : "text-[#8F99AB] hover:text-[#E2E8F0]"
                          }`}
                        >
                          {opt.label}
                        </button>
                      );
                    })}
                  </div>
                </div>
              ) : (
                <SliderRow
                  key={spec.key}
                  label={spec.label}
                  min={spec.min}
                  max={spec.max}
                  value={slot[spec.key]}
                  displayValue={spec.format(slot[spec.key])}
                  disabled={!active}
                  accentColor={meta.accent}
                  onChange={(v) => onChange({ [spec.key]: v })}
                />
              )
            )}
            <SliderRow
              label="Wet / Dry"
              value={slot.mix}
              displayValue={`${Math.round(slot.mix)}%`}
              disabled={!active}
              accentColor="#CBD5E1"
              onChange={(v) => onChange({ mix: v })}
            />
          </div>
        ) : (
          <div className="flex flex-col gap-1.5">
            {meta.params.map((spec) => (
              <SliderRow
                key={spec.key}
                label={spec.label}
                min={spec.min}
                max={spec.max}
                value={slot[spec.key]}
                displayValue={spec.format(slot[spec.key])}
                disabled={!active}
                accentColor={meta.accent}
                onChange={(v) => onChange({ [spec.key]: v })}
              />
            ))}

            {/* Wet / Dry Mix */}
            <div className="pt-1 border-t border-[#2D3342]">
              <SliderRow
                label="Wet / Dry Mix"
                value={slot.mix}
                displayValue={`${Math.round(slot.mix)}%`}
                disabled={!active}
                accentColor="#CBD5E1"
                onChange={(v) => onChange({ mix: v })}
              />
            </div>
          </div>
        )}
      </div>

      {/* Reorder & Remove Footer */}
      <div className="flex items-center justify-between pt-0.5 text-[10px] text-[#7E899E]">
        <div className="flex items-center gap-1">
          <button
            type="button"
            disabled={index === 0}
            onClick={() => onMove(-1)}
            title="Move earlier in FX chain"
            aria-label="Move effect earlier in chain"
            className="w-7 h-7 pointer-coarse:w-9 pointer-coarse:h-9 rounded bg-[#121418] border border-[#2A303E] flex items-center justify-center hover:text-[#F1F4F9] hover:border-[#4B5568] disabled:opacity-30 cursor-pointer disabled:cursor-default"
          >
            <ArrowLeft className="w-3.5 h-3.5" />
          </button>
          <button
            type="button"
            disabled={index === total - 1}
            onClick={() => onMove(1)}
            title="Move later in FX chain"
            aria-label="Move effect later in chain"
            className="w-7 h-7 pointer-coarse:w-9 pointer-coarse:h-9 rounded bg-[#121418] border border-[#2A303E] flex items-center justify-center hover:text-[#F1F4F9] hover:border-[#4B5568] disabled:opacity-30 cursor-pointer disabled:cursor-default"
          >
            <ArrowRight className="w-3.5 h-3.5" />
          </button>
          <span className="text-[9px] text-[#647086] tabular-nums pl-0.5">
            #{index + 1}
          </span>
        </div>

        <button
          type="button"
          onClick={onRemove}
          title={`Remove ${meta.name}`}
          className="h-7 pointer-coarse:h-9 px-2 rounded bg-[#121418] border border-[#2A303E] text-[#8F99AB] hover:text-[#FB7185] hover:border-[#FB7185]/50 flex items-center gap-1 cursor-pointer transition-colors"
        >
          <X className="w-3 h-3" />
          <span>Remove</span>
        </button>
      </div>
    </div>
  );
}

export function FxRackDock({ track }: FxRackDockProps) {
  const updateTrackFx = useDawStore((s) => s.updateTrackFx);
  const addTrackFxSlot = useDawStore((s) => s.addTrackFxSlot);
  const removeTrackFxSlot = useDawStore((s) => s.removeTrackFxSlot);
  const updateTrackFxSlot = useDawStore((s) => s.updateTrackFxSlot);
  const moveTrackFxSlot = useDawStore((s) => s.moveTrackFxSlot);
  const applyTrackFxPreset = useDawStore((s) => s.applyTrackFxPreset);
  const clearTrackFx = useDawStore((s) => s.clearTrackFx);
  const setTrackSidechainDuck = useDawStore((s) => s.setTrackSidechainDuck);

  const [addMenuOpen, setAddMenuOpen] = useState(false);
  const [presetMenuOpen, setPresetMenuOpen] = useState(false);
  const [popoverPos, setPopoverPos] = useState<{
    right: number;
    bottom: number;
  }>({ right: 16, bottom: 260 });

  const addButtonRef = useRef<HTMLButtonElement>(null);
  const presetButtonRef = useRef<HTMLButtonElement>(null);
  const popoverRef = useRef<HTMLDivElement>(null);

  // Position portal popover directly above the active trigger button
  useLayoutEffect(() => {
    const trigger = addMenuOpen
      ? addButtonRef.current
      : presetMenuOpen
        ? presetButtonRef.current
        : null;
    if (!trigger) return;

    const updatePosition = () => {
      const rect = trigger.getBoundingClientRect();
      const right = Math.max(12, window.innerWidth - rect.right);
      const bottom = Math.max(12, window.innerHeight - rect.top + 8);
      setPopoverPos({ right, bottom });
    };

    updatePosition();
    window.addEventListener("resize", updatePosition);
    return () => window.removeEventListener("resize", updatePosition);
  }, [addMenuOpen, presetMenuOpen]);

  // Close popovers on outside click or Escape
  useEffect(() => {
    if (!addMenuOpen && !presetMenuOpen) return;
    const handlePointerDown = (e: PointerEvent) => {
      const target = e.target as Node;
      if (
        popoverRef.current?.contains(target) ||
        addButtonRef.current?.contains(target) ||
        presetButtonRef.current?.contains(target)
      ) {
        return;
      }
      setAddMenuOpen(false);
      setPresetMenuOpen(false);
    };
    const handleKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        setAddMenuOpen(false);
        setPresetMenuOpen(false);
      }
    };
    window.addEventListener("pointerdown", handlePointerDown);
    window.addEventListener("keydown", handleKeyDown);
    return () => {
      window.removeEventListener("pointerdown", handlePointerDown);
      window.removeEventListener("keydown", handleKeyDown);
    };
  }, [addMenuOpen, presetMenuOpen]);

  const normalizedFx = normalizeFxParams(track.fx);
  const slots = normalizedFx.slots ?? [];
  const activeCount = normalizedFx.bypassed
    ? 0
    : slots.filter((s) => s.enabled).length;
  const isFull = slots.length >= MAX_FX_SLOTS;

  const handleAddEffect = (effect: FxEffectType) => {
    addTrackFxSlot(track.id, effect);
    setAddMenuOpen(false);
  };

  const handleApplyPreset = (presetId: string) => {
    applyTrackFxPreset(track.id, presetId);
    setPresetMenuOpen(false);
  };

  return (
    <div className="h-full w-full flex flex-col gap-2">
      {/* Compact Modular Rack Header */}
      <div className="flex items-center justify-between gap-2 shrink-0">
        <div className="flex items-center gap-2 min-w-0">
          <span
            className="w-2.5 h-2.5 rounded-full shrink-0"
            style={{ backgroundColor: track.color }}
          />
          <span className="text-xs font-semibold text-[#F1F4F9] truncate">
            {track.name} FX Chain
          </span>
          <span className="px-1.5 py-0.5 rounded bg-[#121418] border border-[#2E3442] text-[10px] text-[#9BA5B8] tabular-nums shrink-0">
            {normalizedFx.bypassed
              ? "Bypassed"
              : `${activeCount} / ${slots.length} active`}
          </span>
          <span className="text-[11px] text-[#7E899E] hidden xl:inline truncate">
            Live Effects • Stack up to {MAX_FX_SLOTS} effects in order
          </span>
        </div>

        {/* Action Controls (Pump with Kick, Presets, + Add Effect, Clear, Bypass) */}
        <div className="flex items-center gap-1.5 shrink-0">
          {track.preset !== "drums" && (
            <label
              className="h-8 px-2 rounded-lg bg-[#1C202B] border border-[#343C4F] flex items-center gap-1.5 text-[10px] text-[#9BA5B8]"
              title="Automatically duck this track slightly when the Kick/Drums hit"
            >
              <span className="hidden sm:inline">Pump w/ Kick</span>
              <input
                type="range"
                min={0}
                max={100}
                value={Math.round(track.sidechainDuck ?? 0)}
                aria-label="Pump with Kick"
                onChange={(e) => setTrackSidechainDuck(track.id, Number(e.target.value))}
                className="studio-slider w-14"
              />
              <span className="tabular-nums text-[#38BDF8] font-semibold w-7 text-right">
                {Math.round(track.sidechainDuck ?? 0)}%
              </span>
            </label>
          )}
          {/* FX Presets Dropdown */}
          <button
            ref={presetButtonRef}
            type="button"
            onClick={() => {
              setPresetMenuOpen((v) => !v);
              setAddMenuOpen(false);
            }}
            className="h-8 px-2.5 rounded-lg bg-[#1C202B] border border-[#343C4F] text-[11px] font-medium text-[#E2E8F0] hover:border-[#A78BFA]/60 hover:text-white flex items-center gap-1.5 cursor-pointer transition-colors"
          >
            <Sparkles className="w-3.5 h-3.5 text-[#A78BFA]" />
            <span>FX Presets</span>
            <ChevronDown className="w-3 h-3 text-[#7E899E]" />
          </button>

          {/* + Add Effect Button */}
          <button
            ref={addButtonRef}
            type="button"
            disabled={isFull}
            onClick={() => {
              setAddMenuOpen((v) => !v);
              setPresetMenuOpen(false);
            }}
            title={
              isFull
                ? `Maximum ${MAX_FX_SLOTS} effects reached`
                : "Add an effect to this track"
            }
            className="h-8 px-2.5 rounded-lg bg-[#2563EB] hover:bg-[#3B82F6] disabled:bg-[#1E2430] disabled:text-[#647086] text-[11px] font-semibold text-white flex items-center gap-1 cursor-pointer disabled:cursor-not-allowed transition-colors"
          >
            <Plus className="w-3.5 h-3.5" />
            <span>Add Effect</span>
          </button>

          {slots.length > 0 && (
            <button
              type="button"
              onClick={() => clearTrackFx(track.id)}
              title="Clear all effects on this track"
              className="h-8 px-2.5 rounded-lg bg-[#121418] border border-[#2E3442] text-[11px] text-[#9BA5B8] hover:text-[#FB7185] hover:border-[#FB7185]/40 flex items-center gap-1 cursor-pointer transition-colors"
            >
              <Trash2 className="w-3 h-3" />
              <span className="hidden sm:inline">Clear</span>
            </button>
          )}

          <button
            type="button"
            onClick={() =>
              updateTrackFx(track.id, { bypassed: !normalizedFx.bypassed })
            }
            aria-pressed={!normalizedFx.bypassed}
            className={`h-8 px-2.5 rounded-lg border text-[11px] font-medium flex items-center gap-1.5 cursor-pointer transition-colors ${
              !normalizedFx.bypassed
                ? "bg-[#A78BFA]/15 border-[#A78BFA]/50 text-[#DDD6FE]"
                : "bg-[#121418] border-[#2E3442] text-[#8F99AB]"
            }`}
          >
            <Power className="w-3.5 h-3.5" />
            <span>{normalizedFx.bypassed ? "Bypassed" : "Rack Active"}</span>
          </button>
        </div>
      </div>

      {/* Modular Horizontal Signal Chain */}
      {slots.length === 0 ? (
        <div className="flex-1 min-h-0 rounded-xl border border-dashed border-[#2D3446] bg-[#14171F]/80 flex flex-col items-center justify-center gap-2.5 p-4 text-center">
          <div className="text-xs font-medium text-[#CBD5E1]">
            No effects on <span style={{ color: track.color }}>{track.name}</span> yet
          </div>
          <div className="text-[11px] text-[#7E899E] max-w-md">
            Click <strong className="text-[#E2E8F0]">+ Add Effect</strong> to stack Lo-Fi,
            Tape Wobble, Chorus, Ping-Pong Delay, Pitch Shifter, and more — or try a 1-click preset:
          </div>
          <div className="flex flex-wrap items-center justify-center gap-1.5 pt-0.5">
            <button
              type="button"
              onClick={() => setAddMenuOpen(true)}
              className="h-7 px-3 rounded-lg bg-[#2563EB] hover:bg-[#3B82F6] text-[11px] font-semibold text-white flex items-center gap-1 cursor-pointer transition-colors"
            >
              <Plus className="w-3.5 h-3.5" />
              <span>Add Effect</span>
            </button>
            {FX_PRESETS.slice(0, 4).map((preset) => (
              <button
                key={preset.id}
                type="button"
                onClick={() => handleApplyPreset(preset.id)}
                className="h-7 px-2.5 rounded-lg bg-[#1D2230] hover:bg-[#272E40] border border-[#30384D] text-[11px] text-[#CBD5E1] hover:text-white flex items-center gap-1 cursor-pointer transition-colors"
              >
                <Sparkles className="w-3 h-3 text-[#A78BFA]" />
                <span>{preset.name}</span>
              </button>
            ))}
          </div>
        </div>
      ) : (
        <div
          className={`flex-1 min-h-0 flex items-stretch gap-1.5 overflow-x-auto pb-1 ${
            normalizedFx.bypassed ? "opacity-55" : "opacity-100"
          }`}
        >
          {slots.map((slot, index) => (
            <div key={slot.id} className="flex items-center gap-1.5 shrink-0">
              <FxSlotCard
                slot={slot}
                index={index}
                total={slots.length}
                bypassed={normalizedFx.bypassed}
                onToggle={() =>
                  updateTrackFxSlot(track.id, slot.id, {
                    enabled: !slot.enabled,
                  })
                }
                onRemove={() => removeTrackFxSlot(track.id, slot.id)}
                onMove={(dir) => moveTrackFxSlot(track.id, slot.id, dir)}
                onChange={(patch) => updateTrackFxSlot(track.id, slot.id, patch)}
              />
              {index < slots.length - 1 && (
                <ChevronRight className="w-4 h-4 text-[#4B5568] shrink-0" />
              )}
            </div>
          ))}

          {/* Quick Append Slot Card */}
          {!isFull && (
            <div className="flex items-center gap-1.5 shrink-0">
              <ChevronRight className="w-4 h-4 text-[#343B4D] shrink-0" />
              <button
                type="button"
                onClick={() => setAddMenuOpen(true)}
                className="h-full min-w-[108px] rounded-xl border border-dashed border-[#2F374A] hover:border-[#3B82F6]/70 bg-[#14171F]/60 hover:bg-[#1B2030] text-[#7E899E] hover:text-[#E2E8F0] flex flex-col items-center justify-center gap-1.5 px-3 cursor-pointer transition-colors"
              >
                <Plus className="w-4 h-4" />
                <span className="text-[11px] font-medium">Add Effect</span>
              </button>
            </div>
          )}
        </div>
      )}

      {/* Portal Popovers — rendered on document.body so they never clip behind the Timeline */}
      {presetMenuOpen &&
        createPortal(
          <div
            ref={popoverRef}
            style={{ right: popoverPos.right, bottom: popoverPos.bottom }}
            className="fixed z-50 w-72 max-h-[70vh] overflow-y-auto rounded-xl bg-[#181B24] border border-[#343C4F] shadow-2xl p-1.5 flex flex-col gap-0.5"
          >
            <div className="px-2 py-1 text-[10px] font-semibold uppercase tracking-wider text-[#7E899E]">
              Beginner FX Presets (1-Click)
            </div>
            {FX_PRESETS.map((preset) => (
              <button
                key={preset.id}
                type="button"
                onClick={() => handleApplyPreset(preset.id)}
                className="w-full text-left px-2.5 py-1.5 rounded-lg hover:bg-[#252A38] transition-colors cursor-pointer flex flex-col gap-0.5"
              >
                <div className="flex items-center justify-between gap-2">
                  <span className="text-xs font-semibold text-[#F1F4F9]">
                    {preset.name}
                  </span>
                  <span className="text-[10px] text-[#7E899E] tabular-nums">
                    {preset.slots.length} FX
                  </span>
                </div>
                <span className="text-[10px] text-[#9BA5B8] leading-tight">
                  {preset.tagline}
                </span>
              </button>
            ))}
          </div>,
          document.body
        )}

      {addMenuOpen &&
        createPortal(
          <div
            ref={popoverRef}
            style={{ right: popoverPos.right, bottom: popoverPos.bottom }}
            className="fixed z-50 w-[460px] max-w-[92vw] max-h-[70vh] overflow-y-auto rounded-xl bg-[#181B24] border border-[#343C4F] shadow-2xl p-2.5"
          >
            <div className="flex items-center justify-between pb-1.5 mb-1.5 border-b border-[#272D3C]">
              <span className="text-[11px] font-semibold text-[#F1F4F9]">
                Add Effect to {track.name}
              </span>
              <span className="text-[10px] text-[#7E899E] tabular-nums">
                {slots.length} / {MAX_FX_SLOTS} slots used
              </span>
            </div>

            <div className="grid grid-cols-2 gap-2.5">
              {FX_CATEGORY_ORDER.map((category) => {
                const items = FX_EFFECT_CATALOG.filter(
                  (e) => e.category === category
                );
                return (
                  <div key={category} className="flex flex-col gap-1">
                    <div className="text-[9px] font-semibold uppercase tracking-wider text-[#7E899E] px-1">
                      {category}
                    </div>
                    {items.map((item) => (
                      <button
                        key={item.type}
                        type="button"
                        onClick={() => handleAddEffect(item.type)}
                        className="w-full text-left px-2 py-1.5 rounded-lg bg-[#12141B] hover:bg-[#252B3B] border border-[#232836] hover:border-[#3D465C] transition-colors cursor-pointer flex items-center gap-2"
                      >
                        <span
                          className="w-2 h-2 rounded-full shrink-0"
                          style={{ backgroundColor: item.accent }}
                        />
                        <div className="min-w-0 flex-1">
                          <div className="flex items-center gap-1.5">
                            <span className="text-[11px] font-semibold text-[#F1F4F9] truncate">
                              {item.name}
                            </span>
                            {item.isNew && (
                              <span className="px-1 py-0 rounded bg-[#2563EB]/25 text-[#93C5FD] text-[8px] font-bold uppercase tracking-wide shrink-0">
                                New
                              </span>
                            )}
                          </div>
                          <div className="text-[9px] text-[#7E899E] truncate">
                            {item.subtitle}
                          </div>
                        </div>
                      </button>
                    ))}
                  </div>
                );
              })}
            </div>
          </div>,
          document.body
        )}
    </div>
  );
}
