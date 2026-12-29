import type {
  AutomationLane,
  AutomationPoint,
  AutomationPresetId,
  AutomationTarget,
  Track,
} from "../types/daw";

export const AUTOMATION_VOLUME_MIN = 0;
export const AUTOMATION_VOLUME_MAX = 1.25;
export const AUTOMATION_VOLUME_DEFAULT = 1.0;

export const AUTOMATION_FILTER_MIN_HZ = 120;
export const AUTOMATION_FILTER_MAX_HZ = 20000;
export const AUTOMATION_FILTER_DEFAULT = 1.0;
export const AUTOMATION_FILTER_BYPASS_THRESHOLD = 0.999;

const SAME_BEAT_EPSILON = 1e-4;

export interface AutomationPresetMeta {
  id: AutomationPresetId;
  label: string;
  target: AutomationTarget;
  description: string;
}

export const AUTOMATION_PRESETS: AutomationPresetMeta[] = [
  {
    id: "fade_in_2_bars",
    label: "Fade In (2 Bars)",
    target: "volume",
    description: "Smooth 0% to 100% volume swell across 2 bars",
  },
  {
    id: "fade_out_2_bars",
    label: "Fade Out (2 Bars)",
    target: "volume",
    description: "Smooth 100% to 0% fade out across 2 bars",
  },
  {
    id: "filter_sweep_drop",
    label: "Filter Sweep Drop",
    target: "filterCutoff",
    description: "Muffled 220 Hz buildup opening cleanly to 20 kHz on the drop",
  },
];

export function getAutomationDefaultValue(target: AutomationTarget): number {
  return target === "volume" ? AUTOMATION_VOLUME_DEFAULT : AUTOMATION_FILTER_DEFAULT;
}

export function clampAutomationValue(target: AutomationTarget, value: number): number {
  if (!Number.isFinite(value)) return getAutomationDefaultValue(target);
  if (target === "volume") {
    return Math.max(AUTOMATION_VOLUME_MIN, Math.min(AUTOMATION_VOLUME_MAX, value));
  }
  return Math.max(0, Math.min(1, value));
}

export function filterNormToHz(norm: number): number {
  const n = Number.isFinite(norm) ? Math.max(0, Math.min(1, norm)) : 1;
  const ratio = AUTOMATION_FILTER_MAX_HZ / AUTOMATION_FILTER_MIN_HZ;
  return AUTOMATION_FILTER_MIN_HZ * Math.pow(ratio, n);
}

export function hzToFilterNorm(hz: number): number {
  if (!Number.isFinite(hz)) return 1;
  const clamped = Math.max(AUTOMATION_FILTER_MIN_HZ, Math.min(AUTOMATION_FILTER_MAX_HZ, hz));
  const ratio = AUTOMATION_FILTER_MAX_HZ / AUTOMATION_FILTER_MIN_HZ;
  return Math.log(clamped / AUTOMATION_FILTER_MIN_HZ) / Math.log(ratio);
}

/** Converts a parameter value into normalized vertical height `[0..1]` (`0` = bottom, `1` = top). */
export function valueToNormalizedY(target: AutomationTarget, value: number): number {
  const clamped = clampAutomationValue(target, value);
  if (target === "volume") {
    return clamped / AUTOMATION_VOLUME_MAX;
  }
  return clamped;
}

/** Converts normalized vertical height `[0..1]` (`0` = bottom, `1` = top) back to parameter value. */
export function normalizedYToValue(target: AutomationTarget, yNorm: number): number {
  const y = Number.isFinite(yNorm) ? Math.max(0, Math.min(1, yNorm)) : 1;
  if (target === "volume") {
    return clampAutomationValue("volume", y * AUTOMATION_VOLUME_MAX);
  }
  return clampAutomationValue("filterCutoff", y);
}

export function formatAutomationValue(target: AutomationTarget, value: number): string {
  const clamped = clampAutomationValue(target, value);
  if (target === "volume") {
    if (clamped <= 0.0005) return "-∞ dB";
    const db = 20 * Math.log10(clamped);
    const rounded = Math.abs(db) < 0.05 ? 0 : db;
    const prefix = rounded > 0 ? "+" : "";
    return `${prefix}${rounded.toFixed(1)} dB`;
  }
  if (clamped >= AUTOMATION_FILTER_BYPASS_THRESHOLD) {
    return "20.0 kHz (Open)";
  }
  const hz = filterNormToHz(clamped);
  if (hz >= 1000) {
    return `${(hz / 1000).toFixed(1)} kHz`;
  }
  return `${Math.round(hz)} Hz`;
}

export function sanitizeAutomationPoints(
  target: AutomationTarget,
  points: AutomationPoint[]
): AutomationPoint[] {
  const indexed = points
    .map((p, idx) => ({
      idx,
      beat: Number.isFinite(p.beat) ? Math.max(0, p.beat) : NaN,
      value: Number.isFinite(p.value) ? clampAutomationValue(target, p.value) : NaN,
    }))
    .filter((p) => Number.isFinite(p.beat) && Number.isFinite(p.value));

  indexed.sort((a, b) => (a.beat !== b.beat ? a.beat - b.beat : a.idx - b.idx));

  const out: AutomationPoint[] = [];
  for (const pt of indexed) {
    const prev = out[out.length - 1];
    if (prev && Math.abs(pt.beat - prev.beat) <= SAME_BEAT_EPSILON) {
      out[out.length - 1] = { beat: pt.beat, value: pt.value };
    } else {
      out.push({ beat: pt.beat, value: pt.value });
    }
  }
  return out;
}

export function evaluateAutomationAtBeat(
  points: AutomationPoint[],
  beat: number,
  target: AutomationTarget
): number {
  const def = getAutomationDefaultValue(target);
  if (points.length === 0 || !Number.isFinite(beat)) return def;
  if (beat <= points[0].beat) return points[0].value;
  if (beat >= points[points.length - 1].beat) return points[points.length - 1].value;

  let lo = 0;
  let hi = points.length - 1;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if (points[mid].beat <= beat) {
      lo = mid + 1;
    } else {
      hi = mid;
    }
  }
  const idx = Math.max(1, Math.min(points.length - 1, lo));
  const prev = points[idx - 1];
  const next = points[idx];
  const span = next.beat - prev.beat;
  if (span <= 1e-9) return next.value;
  const t = Math.max(0, Math.min(1, (beat - prev.beat) / span));
  return prev.value + (next.value - prev.value) * t;
}

export function upsertAutomationPoint(
  points: AutomationPoint[],
  beat: number,
  value: number,
  target: AutomationTarget
): { points: AutomationPoint[]; index: number } {
  const safeBeat = Math.max(0, Number.isFinite(beat) ? beat : 0);
  const safeValue = clampAutomationValue(target, value);
  const base = sanitizeAutomationPoints(target, points);
  const existingIdx = base.findIndex((p) => Math.abs(p.beat - safeBeat) <= SAME_BEAT_EPSILON);
  if (existingIdx >= 0) {
    const next = base.slice();
    next[existingIdx] = { beat: safeBeat, value: safeValue };
    return { points: next, index: existingIdx };
  }
  const next = [...base, { beat: safeBeat, value: safeValue }];
  next.sort((a, b) => a.beat - b.beat);
  const index = next.findIndex(
    (p) => Math.abs(p.beat - safeBeat) <= SAME_BEAT_EPSILON && Math.abs(p.value - safeValue) < 1e-6
  );
  return { points: next, index: Math.max(0, index) };
}

export function moveAutomationPoint(
  points: AutomationPoint[],
  index: number,
  beat: number,
  value: number,
  target: AutomationTarget
): { points: AutomationPoint[]; index: number } {
  if (index < 0 || index >= points.length) {
    return upsertAutomationPoint(points, beat, value, target);
  }
  const safeBeat = Math.max(0, Number.isFinite(beat) ? beat : 0);
  const safeValue = clampAutomationValue(target, value);
  const tagged = points.map((p, i) => ({
    beat: i === index ? safeBeat : p.beat,
    value: i === index ? safeValue : p.value,
    moved: i === index,
    order: i,
  }));
  tagged.sort((a, b) => {
    if (a.beat !== b.beat) return a.beat - b.beat;
    if (a.moved !== b.moved) return a.moved ? 1 : -1;
    return a.order - b.order;
  });

  // Deduplicate exact beat collisions while keeping the moved point intact
  const out: Array<{ beat: number; value: number; moved: boolean }> = [];
  for (const pt of tagged) {
    const prev = out[out.length - 1];
    if (prev && Math.abs(pt.beat - prev.beat) <= SAME_BEAT_EPSILON) {
      if (pt.moved) {
        out[out.length - 1] = { beat: pt.beat, value: pt.value, moved: true };
      }
    } else {
      out.push({ beat: pt.beat, value: pt.value, moved: pt.moved });
    }
  }
  const newIndex = Math.max(
    0,
    out.findIndex((p) => p.moved)
  );
  return {
    points: out.map(({ beat: b, value: v }) => ({ beat: b, value: v })),
    index: newIndex,
  };
}

/**
 * Non-destructive drag move computed from a drag-start baseline snapshot.
 * Sweeping the dragged point past a neighbor at the exact same snapped beat NEVER
 * deletes the neighbor; it keeps all other baseline points intact in sorted order.
 */
export function moveAutomationPointFromBaseline(
  baseline: AutomationPoint[],
  originalIndex: number,
  beat: number,
  value: number,
  target: AutomationTarget
): { points: AutomationPoint[]; index: number } {
  if (originalIndex < 0 || originalIndex >= baseline.length) {
    return upsertAutomationPoint(baseline, beat, value, target);
  }
  const safeBeat = Math.max(0, Number.isFinite(beat) ? beat : 0);
  const safeValue = clampAutomationValue(target, value);

  const tagged = baseline.map((p, i) => ({
    beat: i === originalIndex ? safeBeat : p.beat,
    value: i === originalIndex ? safeValue : p.value,
    moved: i === originalIndex,
    order: i,
  }));

  tagged.sort((a, b) => {
    if (a.beat !== b.beat) return a.beat - b.beat;
    if (a.moved !== b.moved) return a.moved ? 1 : -1;
    return a.order - b.order;
  });

  const newIndex = Math.max(
    0,
    tagged.findIndex((p) => p.moved)
  );
  return {
    points: tagged.map(({ beat: b, value: v }) => ({ beat: b, value: v })),
    index: newIndex,
  };
}

export function removeAutomationPoint(
  points: AutomationPoint[],
  index: number
): AutomationPoint[] {
  if (index < 0 || index >= points.length) return points.slice();
  return points.filter((_, i) => i !== index);
}

export function buildAutomationPreset(
  presetId: AutomationPresetId,
  anchorBeat: number,
  clipEndBeat?: number
): { target: AutomationTarget; points: AutomationPoint[] } {
  const safeAnchor = Math.max(0, Number.isFinite(anchorBeat) ? Math.floor(anchorBeat / 4) * 4 : 0);

  if (presetId === "fade_in_2_bars") {
    return {
      target: "volume",
      points: [
        { beat: safeAnchor, value: 0 },
        { beat: safeAnchor + 4, value: 0.6 },
        { beat: safeAnchor + 8, value: 1.0 },
      ],
    };
  }

  if (presetId === "fade_out_2_bars") {
    let start: number;
    let end: number;
    if (clipEndBeat !== undefined && Number.isFinite(clipEndBeat) && clipEndBeat > 0) {
      if (clipEndBeat >= 8) {
        end = Math.ceil(clipEndBeat / 4) * 4;
        start = Math.max(0, end - 8);
      } else {
        start = 0;
        end = clipEndBeat;
      }
    } else {
      start = safeAnchor;
      end = safeAnchor + 8;
    }
    const mid = start + (end - start) / 2;
    return {
      target: "volume",
      points: [
        { beat: start, value: 1.0 },
        { beat: mid, value: 0.45 },
        { beat: end, value: 0 },
      ],
    };
  }

  // "filter_sweep_drop": muffled buildup -> quick pre-drop lift -> wide-open 20 kHz drop
  const startCutoff = hzToFilterNorm(220);
  const midCutoff = hzToFilterNorm(900);
  const preDropCutoff = hzToFilterNorm(3200);
  return {
    target: "filterCutoff",
    points: [
      { beat: safeAnchor, value: startCutoff },
      { beat: safeAnchor + 4, value: midCutoff },
      { beat: safeAnchor + 7, value: preDropCutoff },
      { beat: safeAnchor + 8, value: 1.0 },
    ],
  };
}

export function getTrackAutomationLane(
  track: Pick<Track, "automationLanes">,
  target: AutomationTarget
): AutomationPoint[] {
  const lane = track.automationLanes?.find((l) => l.target === target);
  return lane ? lane.points : [];
}

export function setTrackAutomationLanePoints(
  lanes: AutomationLane[] | undefined,
  target: AutomationTarget,
  points: AutomationPoint[]
): AutomationLane[] {
  const cleaned = sanitizeAutomationPoints(target, points);
  const rest = (lanes ?? []).filter((l) => l.target !== target && l.points.length > 0);
  if (cleaned.length === 0) return rest;
  return [...rest, { target, points: cleaned }];
}

export function hasTrackAutomation(
  track: Pick<Track, "automationLanes">,
  target?: AutomationTarget
): boolean {
  const lanes = track.automationLanes ?? [];
  if (target) {
    return lanes.some((l) => l.target === target && l.points.length > 0);
  }
  return lanes.some((l) => l.points.length > 0);
}

/**
 * Returns the badge indicator dot color for a track with automation:
 * emerald (`#34D399`) when Volume automation is present, sky-blue (`#38BDF8`)
 * when only Filter Cutoff automation is present, or `null` when empty.
 */
export function getTrackAutomationIndicatorColor(
  track: Pick<Track, "automationLanes">
): string | null {
  if (hasTrackAutomation(track, "volume")) return "#34D399";
  if (hasTrackAutomation(track, "filterCutoff")) return "#38BDF8";
  return null;
}
