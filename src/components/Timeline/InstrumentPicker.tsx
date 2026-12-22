import { useEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { Check, ChevronDown, Disc3, Search, Sparkles, X } from "lucide-react";
import {
  getInstrumentById,
  gmFamilyForProgram,
  INSTRUMENT_CATALOG,
  INSTRUMENT_CATEGORIES,
  makeSf2InstrumentId,
  sfzEntryToInstrumentDef,
} from "../../lib/instruments";
import { useDawStore } from "../../store/useDawStore";
import { usePluginsStore } from "../../store/usePluginsStore";
import type {
  InstrumentCategory,
  SoundFontPresetInfo,
  TrackPreset,
} from "../../types/daw";

interface InstrumentPickerProps {
  value: string;
  trackPreset?: TrackPreset;
  onChange: (instrumentId: string) => void;
  compact?: boolean;
  ariaLabel?: string;
}

type BrowserTab = "starter" | "all";

interface PopoverPos {
  left: number;
  top?: number;
  bottom?: number;
  maxHeight: number;
}

const POPOVER_WIDTH = 304;

interface PresetTypeConfig {
  label: string;
  allTabLabel: string;
  searchPlaceholder: string;
  categories: InstrumentCategory[];
  matchesSf2: (preset: SoundFontPresetInfo) => boolean;
}

function getPresetTypeConfig(preset: TrackPreset): PresetTypeConfig {
  switch (preset) {
    case "drums":
      return {
        label: "Drum Kits",
        allTabLabel: "All Drum Kits",
        searchPlaceholder: "Search drum kits...",
        categories: ["drums"],
        matchesSf2: (p) => p.isDrum,
      };
    case "piano":
      return {
        label: "Piano & Keys",
        allTabLabel: "All Keys",
        searchPlaceholder: "Search pianos, organs, keys...",
        categories: ["piano"],
        matchesSf2: (p) => !p.isDrum && p.program <= 23,
      };
    case "guitar":
      return {
        label: "Guitars & Plucked",
        allTabLabel: "All Guitars",
        searchPlaceholder: "Search acoustic, electric, sitar, koto...",
        categories: ["acoustic-guitar", "electric-guitar"],
        matchesSf2: (p) =>
          !p.isDrum &&
          ((p.program >= 24 && p.program <= 31) ||
            (p.program >= 104 && p.program <= 111)),
      };
    case "bass":
      return {
        label: "Bass",
        allTabLabel: "All Bass",
        searchPlaceholder: "Search bass instruments...",
        categories: ["bass"],
        matchesSf2: (p) => !p.isDrum && p.program >= 32 && p.program <= 39,
      };
    case "strings":
      return {
        label: "Strings & Harp",
        allTabLabel: "All Strings",
        searchPlaceholder: "Search strings, violin, cello, harp...",
        categories: ["strings"],
        matchesSf2: (p) => !p.isDrum && p.program >= 40 && p.program <= 51,
      };
    case "brass":
      return {
        label: "Brass & Winds",
        allTabLabel: "All Brass & Winds",
        searchPlaceholder: "Search brass, horns, choir, flute, sax...",
        categories: ["brass"],
        matchesSf2: (p) => !p.isDrum && p.program >= 52 && p.program <= 79,
      };
    case "synth":
    default:
      return {
        label: "Synth & Melodic",
        allTabLabel: "All Synth & More",
        searchPlaceholder: "Search synths, leads, pads, percussion...",
        categories: ["synth"],
        matchesSf2: (p) =>
          !p.isDrum &&
          ((p.program >= 80 && p.program <= 103) || p.program >= 112),
      };
  }
}

function inferTrackPresetFromInstrument(instrumentId: string): TrackPreset {
  const inst = getInstrumentById(instrumentId);
  if (inst.isDrum) return "drums";
  if (inst.category === "piano") return "piano";
  if (
    inst.category === "acoustic-guitar" ||
    inst.category === "electric-guitar"
  ) {
    return "guitar";
  }
  if (inst.category === "bass") return "bass";
  if (inst.category === "strings") return "strings";
  if (inst.category === "brass") return "brass";
  return "synth";
}

/** Track-type-locked Instrument Picker showing matching kits/instruments right at the top. */
export function InstrumentPicker({
  value,
  trackPreset,
  onChange,
  compact = false,
  ariaLabel = "Choose instrument",
}: InstrumentPickerProps) {
  const soundfontPresets = useDawStore((s) => s.soundfontPresets);
  const soundfont = useDawStore((s) => s.soundfont);
  const sfzInstruments = usePluginsStore((s) => s.sfzInstruments);
  const setActiveDockTab = useDawStore((s) => s.setActiveDockTab);

  const [open, setOpen] = useState(false);
  const [tab, setTab] = useState<BrowserTab>("starter");
  const [query, setQuery] = useState("");
  const [pos, setPos] = useState<PopoverPos>({
    left: 16,
    top: 64,
    maxHeight: 360,
  });

  const triggerRef = useRef<HTMLButtonElement | null>(null);
  const popoverRef = useRef<HTMLDivElement | null>(null);
  const listRef = useRef<HTMLDivElement | null>(null);

  const currentInst = getInstrumentById(value, sfzInstruments);
  const resolvedPreset = trackPreset ?? inferTrackPresetFromInstrument(value);
  const typeConfig = useMemo(
    () => getPresetTypeConfig(resolvedPreset),
    [resolvedPreset]
  );

  // Lock SoundFont presets strictly to this track's instrument type
  const matchingSf2Presets = useMemo(
    () => soundfontPresets.filter(typeConfig.matchesSf2),
    [soundfontPresets, typeConfig]
  );

  const hasMatchingSf2 = matchingSf2Presets.length > 0;
  // For drums, all 13 drum kits are already shown directly — no need for two separate tabs
  const showTabs = resolvedPreset !== "drums" && hasMatchingSf2;

  const updatePosition = () => {
    const rect = triggerRef.current?.getBoundingClientRect();
    if (!rect) return;
    const vw = window.innerWidth;
    const vh = window.innerHeight;
    const margin = 10;

    const left = Math.max(
      margin,
      Math.min(rect.left, vw - POPOVER_WIDTH - margin)
    );
    const spaceBelow = vh - rect.bottom - margin;
    const spaceAbove = rect.top - margin;

    if (spaceBelow >= 280 || spaceBelow >= spaceAbove) {
      setPos({
        left,
        top: rect.bottom + 6,
        maxHeight: Math.max(200, Math.min(400, spaceBelow - 6)),
      });
    } else {
      setPos({
        left,
        bottom: vh - rect.top + 6,
        maxHeight: Math.max(200, Math.min(400, spaceAbove - 6)),
      });
    }
  };

  useEffect(() => {
    setOpen(false);
  }, [resolvedPreset]);

  useEffect(() => {
    if (!open) return;
    updatePosition();
    if (listRef.current) {
      listRef.current.scrollTop = 0;
    }

    const handlePointerDown = (e: PointerEvent) => {
      const target = e.target as Node | null;
      if (!target) return;
      if (triggerRef.current?.contains(target)) return;
      if (popoverRef.current?.contains(target)) return;
      setOpen(false);
    };

    const handleKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        setOpen(false);
        triggerRef.current?.blur();
      }
    };

    const handleResize = () => updatePosition();

    window.addEventListener("pointerdown", handlePointerDown);
    window.addEventListener("keydown", handleKeyDown);
    window.addEventListener("resize", handleResize);
    return () => {
      window.removeEventListener("pointerdown", handlePointerDown);
      window.removeEventListener("keydown", handleKeyDown);
      window.removeEventListener("resize", handleResize);
    };
  }, [open]);

  const handleToggle = (e: React.MouseEvent) => {
    e.stopPropagation();
    if (!open) {
      setQuery("");
      if (showTabs && value.startsWith("sf2:")) {
        setTab("all");
      } else {
        setTab("starter");
      }
      setOpen(true);
    } else {
      setOpen(false);
    }
  };

  const handleSelect = (id: string) => {
    onChange(id);
    setOpen(false);
    triggerRef.current?.blur();
  };

  const normalizedQuery = query.trim().toLowerCase();

  // Starter list: strictly locked to this track type's categories (starts right at the top!)
  const matchingSfzItems = useMemo(() => {
    return sfzInstruments
      .map(sfzEntryToInstrumentDef)
      .filter((def) => typeConfig.categories.includes(def.category))
      .filter(
        (def) =>
          !normalizedQuery ||
          def.name.toLowerCase().includes(normalizedQuery) ||
          def.categoryLabel.toLowerCase().includes(normalizedQuery)
      )
      .map((def) => ({
        id: def.id,
        altId: def.id,
        name: def.name,
        badge: "Studio",
        color: def.color,
      }));
  }, [sfzInstruments, typeConfig, normalizedQuery]);

  const starterGroups = useMemo(() => {
    const baseGroups = INSTRUMENT_CATEGORIES.filter((cat) =>
      typeConfig.categories.includes(cat.id)
    )
      .map((cat) => {
        if (cat.id === "drums" && matchingSf2Presets.length > 0) {
          const items = matchingSf2Presets
            .map((p) => ({
              id:
                p.program === 0
                  ? "gm-drums-standard"
                  : makeSf2InstrumentId(128, p.program),
              altId: makeSf2InstrumentId(128, p.program),
              name: p.name,
              badge: `Kit #${p.program}`,
              color: cat.color,
            }))
            .filter(
              (item) =>
                !normalizedQuery ||
                item.name.toLowerCase().includes(normalizedQuery)
            );
          return {
            id: cat.id,
            label: `Drum Kits (${matchingSf2Presets.length})`,
            color: cat.color,
            items,
          };
        }

        const items = INSTRUMENT_CATALOG.filter((i) => i.category === cat.id)
          .map((i) => ({
            id: i.id,
            altId: makeSf2InstrumentId(i.bank, i.program),
            name: i.name,
            badge: `#${i.program}`,
            color: i.color,
          }))
          .filter(
            (item) =>
              !normalizedQuery ||
              item.name.toLowerCase().includes(normalizedQuery) ||
              cat.label.toLowerCase().includes(normalizedQuery)
          );

        return {
          id: cat.id,
          label: cat.label,
          color: cat.color,
          items,
        };
      })
      .filter((g) => g.items.length > 0);

    if (matchingSfzItems.length > 0) {
      return [
        {
          id: "studio-sfz",
          label: `Studio Packs (${matchingSfzItems.length})`,
          color: "#A78BFA",
          items: matchingSfzItems,
        },
        ...baseGroups,
      ];
    }
    return baseGroups;
  }, [matchingSfzItems, matchingSf2Presets, normalizedQuery, typeConfig]);

  // All Sounds list: strictly locked to this track type's SoundFont presets, grouped by GM family
  const allGroups = useMemo(() => {
    if (!hasMatchingSf2) return [];

    const groups = new Map<
      string,
      Array<{
        id: string;
        altId: string;
        name: string;
        badge: string;
        color: string;
      }>
    >();

    for (const p of matchingSf2Presets) {
      const family = p.isDrum ? "Drum Kits" : gmFamilyForProgram(p.program);
      if (
        normalizedQuery &&
        !p.name.toLowerCase().includes(normalizedQuery) &&
        !family.toLowerCase().includes(normalizedQuery)
      ) {
        continue;
      }

      const id =
        p.isDrum && p.program === 0
          ? "gm-drums-standard"
          : makeSf2InstrumentId(p.bank, p.program);
      const badge = p.isDrum
        ? `Kit #${p.program}`
        : p.bank > 0
          ? `B${p.bank}:#${p.program}`
          : `#${p.program}`;
      const color = currentInst.color;

      const list = groups.get(family) ?? [];
      list.push({
        id,
        altId: makeSf2InstrumentId(p.bank, p.program),
        name: p.name,
        badge,
        color,
      });
      groups.set(family, list);
    }

    return Array.from(groups.entries()).map(([label, items]) => ({
      label,
      items,
    }));
  }, [currentInst.color, hasMatchingSf2, matchingSf2Presets, normalizedQuery]);

  const isSelected = (id: string, altId: string) =>
    value === id ||
    value === altId ||
    (value === "gm-drums-standard" && altId === "sf2:128:0");

  return (
    <>
      <button
        ref={triggerRef}
        type="button"
        aria-label={ariaLabel}
        aria-haspopup="listbox"
        aria-expanded={open}
        title={currentInst.name}
        onClick={handleToggle}
        className={`flex items-center justify-between gap-1 rounded-md bg-[#121418] border border-[#2E3442] hover:border-[#475169] text-[#E2E7F0] focus:outline-none focus:border-[#38BDF8] cursor-pointer transition-colors ${
          compact
            ? "h-7 text-[11px] px-1.5 min-w-0 max-w-[112px] md:max-w-[132px]"
            : "h-8 text-xs px-2 max-w-[200px]"
        }`}
      >
        <span className="flex items-center gap-1.5 min-w-0">
          <span
            className="w-1.5 h-1.5 rounded-full shrink-0"
            style={{ backgroundColor: currentInst.color }}
          />
          <span className="truncate">{currentInst.name}</span>
        </span>
        <ChevronDown
          className={`w-3 h-3 text-[#8F99AB] shrink-0 transition-transform ${
            open ? "rotate-180" : ""
          }`}
        />
      </button>

      {open &&
        createPortal(
          <div
            ref={popoverRef}
            role="dialog"
            aria-label={`${typeConfig.label} browser`}
            onClick={(e) => e.stopPropagation()}
            style={{
              left: pos.left,
              top: pos.top,
              bottom: pos.bottom,
              width: POPOVER_WIDTH,
              maxHeight: pos.maxHeight,
            }}
            className="fixed z-50 rounded-xl bg-[#1A1D24] border border-[#343C4E] shadow-2xl flex flex-col overflow-hidden"
          >
            {/* Header */}
            <div className="px-2.5 pt-2.5 pb-2 border-b border-[#2A303E] flex flex-col gap-2 shrink-0 bg-[#151820]">
              <div className="flex items-center justify-between gap-1.5">
                {showTabs ? (
                  <div className="flex items-center gap-1 bg-[#101217] p-0.5 rounded-lg border border-[#262B38] flex-1">
                    <button
                      type="button"
                      onClick={() => {
                        setTab("starter");
                        if (listRef.current) listRef.current.scrollTop = 0;
                      }}
                      className={`flex-1 h-7 rounded-md text-[11px] font-semibold transition-colors cursor-pointer ${
                        tab === "starter"
                          ? "bg-[#262C3B] text-[#F1F4F9]"
                          : "text-[#8F99AB] hover:text-[#C9D1DF]"
                      }`}
                    >
                      Starter
                    </button>
                    <button
                      type="button"
                      onClick={() => {
                        setTab("all");
                        if (listRef.current) listRef.current.scrollTop = 0;
                      }}
                      className={`flex-1 h-7 rounded-md text-[11px] font-semibold transition-colors cursor-pointer ${
                        tab === "all"
                          ? "bg-[#262C3B] text-[#F1F4F9]"
                          : "text-[#8F99AB] hover:text-[#C9D1DF]"
                      }`}
                    >
                      {typeConfig.allTabLabel} ({matchingSf2Presets.length})
                    </button>
                  </div>
                ) : (
                  <div className="flex items-center gap-1.5 px-1 text-xs font-semibold text-[#F1F4F9]">
                    {resolvedPreset === "drums" && (
                      <Disc3 className="w-3.5 h-3.5 text-[#F59E0B]" />
                    )}
                    <span>
                      {typeConfig.label}
                      {hasMatchingSf2 ? ` (${matchingSf2Presets.length})` : ""}
                    </span>
                  </div>
                )}
                <button
                  type="button"
                  onClick={() => setOpen(false)}
                  aria-label="Close instrument picker"
                  className="h-7 w-7 rounded-md flex items-center justify-center text-[#8F99AB] hover:text-[#F1F4F9] hover:bg-[#232732] cursor-pointer"
                >
                  <X className="w-3.5 h-3.5" />
                </button>
              </div>

              {/* Search Input */}
              <div className="relative">
                <Search className="w-3.5 h-3.5 text-[#667085] absolute left-2.5 top-1/2 -translate-y-1/2 pointer-events-none" />
                <input
                  type="text"
                  value={query}
                  onChange={(e) => setQuery(e.target.value)}
                  placeholder={typeConfig.searchPlaceholder}
                  className="w-full h-8 pl-8 pr-7 rounded-lg bg-[#101217] border border-[#2A303E] focus:border-[#38BDF8] focus:outline-none text-xs text-[#F1F4F9] placeholder-[#667085]"
                />
                {query && (
                  <button
                    type="button"
                    onClick={() => setQuery("")}
                    aria-label="Clear search"
                    className="absolute right-1.5 top-1/2 -translate-y-1/2 h-5 w-5 rounded flex items-center justify-center text-[#8F99AB] hover:text-[#F1F4F9] cursor-pointer"
                  >
                    <X className="w-3 h-3" />
                  </button>
                )}
              </div>
            </div>

            {/* Scrollable Preset List (starts right at the top for this track type) */}
            <div
              ref={listRef}
              className="flex-1 min-h-0 overflow-y-auto p-1.5 space-y-2"
            >
              {tab === "starter" || !showTabs ? (
                starterGroups.length === 0 ? (
                  <div className="py-6 text-center text-xs text-[#8F99AB]">
                    No {typeConfig.label.toLowerCase()} match &ldquo;{query}
                    &rdquo;.
                    {showTabs && (
                      <button
                        type="button"
                        onClick={() => setTab("all")}
                        className="block mx-auto mt-2 text-[#38BDF8] hover:underline cursor-pointer"
                      >
                        Search {typeConfig.allTabLabel} (
                        {matchingSf2Presets.length})
                      </button>
                    )}
                  </div>
                ) : (
                  starterGroups.map((group) => (
                    <div key={group.id}>
                      {starterGroups.length > 1 && (
                        <div className="px-2 py-1 text-[10px] font-semibold uppercase tracking-wider text-[#8F99AB] flex items-center gap-1.5">
                          <span
                            className="w-1.5 h-1.5 rounded-full"
                            style={{ backgroundColor: group.color }}
                          />
                          <span>{group.label}</span>
                        </div>
                      )}
                      <div className="space-y-0.5">
                        {group.items.map((item) => {
                          const active = isSelected(item.id, item.altId);
                          return (
                            <button
                              key={`${group.id}-${item.id}`}
                              type="button"
                              onClick={() => handleSelect(item.id)}
                              className={`w-full px-2 py-1.5 rounded-lg text-left text-xs flex items-center justify-between gap-2 transition-colors cursor-pointer ${
                                active
                                  ? "bg-[#38BDF8]/18 text-[#F1F4F9] font-semibold"
                                  : "text-[#D4DBE7] hover:bg-[#232732]"
                              }`}
                            >
                              <span className="truncate">{item.name}</span>
                              <span className="flex items-center gap-1.5 shrink-0">
                                <span className="text-[10px] font-mono text-[#667085]">
                                  {item.badge}
                                </span>
                                {active && (
                                  <Check className="w-3.5 h-3.5 text-[#38BDF8]" />
                                )}
                              </span>
                            </button>
                          );
                        })}
                      </div>
                    </div>
                  ))
                )
              ) : allGroups.length === 0 ? (
                <div className="py-6 text-center text-xs text-[#8F99AB]">
                  No {typeConfig.label.toLowerCase()} match &ldquo;{query}
                  &rdquo;.
                </div>
              ) : (
                allGroups.map((group) => (
                  <div key={group.label}>
                    {allGroups.length > 1 && (
                      <div className="px-2 py-1 text-[10px] font-semibold uppercase tracking-wider text-[#8F99AB]">
                        {group.label} ({group.items.length})
                      </div>
                    )}
                    <div className="space-y-0.5">
                      {group.items.map((item) => {
                        const active = isSelected(item.id, item.altId);
                        return (
                          <button
                            key={item.altId}
                            type="button"
                            onClick={() => handleSelect(item.id)}
                            className={`w-full px-2 py-1.5 rounded-lg text-left text-xs flex items-center justify-between gap-2 transition-colors cursor-pointer ${
                              active
                                ? "bg-[#38BDF8]/18 text-[#F1F4F9] font-semibold"
                                : "text-[#D4DBE7] hover:bg-[#232732]"
                            }`}
                          >
                            <span className="truncate">{item.name}</span>
                            <span className="flex items-center gap-1.5 shrink-0">
                              <span className="text-[10px] font-mono text-[#667085]">
                                {item.badge}
                              </span>
                              {active && (
                                <Check className="w-3.5 h-3.5 text-[#38BDF8]" />
                              )}
                            </span>
                          </button>
                        );
                      })}
                    </div>
                  </div>
                ))
              )}
            </div>

            {/* Footer Status / Sound Pack Upsell */}
            <div className="px-2.5 py-2 border-t border-[#2A303E] bg-[#151820] shrink-0">
              {hasMatchingSf2 ? (
                <div className="flex items-center justify-between text-[10.5px] text-[#8F99AB]">
                  <span className="truncate">
                    Pack:{" "}
                    <strong className="text-[#C9D1DF]">{soundfont.name}</strong>
                  </span>
                  <span className="shrink-0 tabular-nums">
                    {matchingSf2Presets.length}{" "}
                    {resolvedPreset === "drums" ? "kits" : "sounds"}
                  </span>
                </div>
              ) : (
                <button
                  type="button"
                  onClick={() => {
                    setOpen(false);
                    setActiveDockTab("plugins");
                  }}
                  className="w-full h-7 px-2 rounded-lg bg-[#38BDF8]/15 hover:bg-[#38BDF8]/25 border border-[#38BDF8]/35 text-[#7DD3FC] text-[11px] font-semibold flex items-center justify-center gap-1.5 cursor-pointer transition-colors"
                >
                  <Sparkles className="w-3.5 h-3.5" />
                  <span>Install Sound Pack (261+ sounds &amp; 13 kits)</span>
                </button>
              )}
            </div>
          </div>,
          document.body
        )}
    </>
  );
}
