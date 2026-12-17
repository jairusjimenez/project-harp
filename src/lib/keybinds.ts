import { DRUM_PADS, MELODIC_KEYS } from "./instruments";

export type KeybindCategory = "transport" | "drums" | "melodic";

export type TransportActionId =
  | "playPause"
  | "stop"
  | "record"
  | "toggleMetronome"
  | "toggleSnap"
  | "toggleLoop"
  | "undo"
  | "redo";

export type DrumActionId = `drum:${number}`;

export type MelodicKeyActionId = `melodic:${number}`;
export type MelodicControlActionId =
  | "octaveDown"
  | "octaveUp"
  | "toggleOneKeyChords";
export type MelodicActionId = MelodicKeyActionId | MelodicControlActionId;

export type KeybindActionId =
  | TransportActionId
  | DrumActionId
  | MelodicActionId;

export interface KeyBinding {
  /** Physical KeyboardEvent.code (e.g. "KeyA", "Space", "BracketLeft", "Digit2") */
  code: string;
  ctrl?: boolean;
  shift?: boolean;
  alt?: boolean;
}

export type KeybindMap = Record<KeybindActionId, KeyBinding | null>;

export interface KeybindActionMeta {
  id: KeybindActionId;
  category: KeybindCategory;
  label: string;
  description: string;
  /** Whether modifier combos (Ctrl/Shift/Alt) are allowed when rebinding this action */
  allowModifiers: boolean;
  /** Optional accent color (e.g. drum pad accent or black/white key hint) */
  accent?: string;
  /** Optional sub-group label for clean UI organization */
  group?: string;
}

export const KEYBIND_SCHEMA_VERSION = 1;
export const KEYBIND_STORAGE_KEY = "project-harp:keybinds:v1";

export function drumActionId(midi: number): DrumActionId {
  return `drum:${midi}`;
}

export function melodicKeyActionId(semitoneOffset: number): MelodicKeyActionId {
  return `melodic:${semitoneOffset}`;
}

const TRANSPORT_ACTIONS: KeybindActionMeta[] = [
  {
    id: "playPause",
    category: "transport",
    label: "Play / Pause",
    description: "Start or pause timeline playback",
    allowModifiers: true,
    group: "Playback",
  },
  {
    id: "stop",
    category: "transport",
    label: "Stop",
    description: "Stop playback and return to Bar 1",
    allowModifiers: true,
    group: "Playback",
  },
  {
    id: "record",
    category: "transport",
    label: "Record",
    description: "Arm or disarm live recording",
    allowModifiers: true,
    group: "Playback",
  },
  {
    id: "toggleMetronome",
    category: "transport",
    label: "Toggle Metronome",
    description: "Turn the beat click track on or off",
    allowModifiers: true,
    group: "Timing & Grid",
  },
  {
    id: "toggleSnap",
    category: "transport",
    label: "Toggle Snap to Grid",
    description: "Snap notes and clips to the beat grid",
    allowModifiers: true,
    group: "Timing & Grid",
  },
  {
    id: "toggleLoop",
    category: "transport",
    label: "Toggle Loop",
    description: "Loop playback across the active bar region",
    allowModifiers: true,
    group: "Timing & Grid",
  },
  {
    id: "undo",
    category: "transport",
    label: "Undo",
    description: "Undo the last timeline or mixer edit",
    allowModifiers: true,
    group: "Editing",
  },
  {
    id: "redo",
    category: "transport",
    label: "Redo",
    description: "Redo the last undone change",
    allowModifiers: true,
    group: "Editing",
  },
];

const DRUM_ACTIONS: KeybindActionMeta[] = DRUM_PADS.map((pad) => ({
  id: drumActionId(pad.midi),
  category: "drums",
  label: pad.label,
  description: `Trigger ${pad.label} pad (GM #${pad.midi})`,
  allowModifiers: false,
  accent: pad.accent,
  group: pad.isCore ? "Core Kit (Pads 1–8)" : "Extra Percussion (Pads 9–12)",
}));

const MELODIC_CONTROL_ACTIONS: KeybindActionMeta[] = [
  {
    id: "octaveDown",
    category: "melodic",
    label: "Octave Down",
    description: "Shift keyboard down by 1 octave",
    allowModifiers: false,
    group: "Keyboard Controls",
  },
  {
    id: "octaveUp",
    category: "melodic",
    label: "Octave Up",
    description: "Shift keyboard up by 1 octave",
    allowModifiers: false,
    group: "Keyboard Controls",
  },
  {
    id: "toggleOneKeyChords",
    category: "melodic",
    label: "Toggle 1-Key Chords",
    description: "Play full major/minor triads with a single key",
    allowModifiers: false,
    group: "Keyboard Controls",
  },
];

const MELODIC_KEY_ACTIONS: KeybindActionMeta[] = MELODIC_KEYS.map((k) => {
  const octTag = k.semitoneOffset >= 12 ? " (Upper)" : "";
  return {
    id: melodicKeyActionId(k.semitoneOffset),
    category: "melodic",
    label: `${k.noteName}${octTag}`,
    description: k.isBlack
      ? `Black key — ${k.noteName}${octTag}`
      : `White key — ${k.noteName}${octTag}`,
    allowModifiers: false,
    accent: k.isBlack ? "#64748B" : "#E2E8F0",
    group: k.semitoneOffset < 12 ? "Lower Octave (C–B)" : "Upper Octave (C–F)",
  };
});

export const KEYBIND_ACTIONS: KeybindActionMeta[] = [
  ...TRANSPORT_ACTIONS,
  ...DRUM_ACTIONS,
  ...MELODIC_CONTROL_ACTIONS,
  ...MELODIC_KEY_ACTIONS,
];

export const KEYBIND_ACTION_BY_ID: Record<KeybindActionId, KeybindActionMeta> =
  Object.fromEntries(KEYBIND_ACTIONS.map((a) => [a.id, a])) as Record<
    KeybindActionId,
    KeybindActionMeta
  >;

export function getActionsForCategory(
  category: KeybindCategory
): KeybindActionMeta[] {
  return KEYBIND_ACTIONS.filter((a) => a.category === category);
}

export function createDefaultKeybinds(): KeybindMap {
  const map: Record<string, KeyBinding | null> = {
    // Transport & Editing
    playPause: { code: "Space" },
    stop: { code: "Home" },
    record: { code: "KeyR", shift: true },
    toggleMetronome: { code: "KeyM", shift: true },
    toggleSnap: { code: "KeyS", shift: true },
    toggleLoop: { code: "KeyL", shift: true },
    undo: { code: "KeyZ", ctrl: true },
    redo: { code: "KeyY", ctrl: true },

    // Melodic Controls
    octaveDown: { code: "BracketLeft" },
    octaveUp: { code: "BracketRight" },
    toggleOneKeyChords: { code: "Backslash" },
  };

  for (const pad of DRUM_PADS) {
    map[drumActionId(pad.midi)] = { code: pad.code };
  }

  for (const k of MELODIC_KEYS) {
    map[melodicKeyActionId(k.semitoneOffset)] = { code: k.codes[0] };
  }

  return map as KeybindMap;
}

export const DEFAULT_KEYBINDS: KeybindMap = createDefaultKeybinds();

const MODIFIER_CODES = new Set([
  "ShiftLeft",
  "ShiftRight",
  "ControlLeft",
  "ControlRight",
  "AltLeft",
  "AltRight",
  "MetaLeft",
  "MetaRight",
  "OSLeft",
  "OSRight",
]);

export function isModifierOnlyCode(code: string): boolean {
  return MODIFIER_CODES.has(code);
}

const CODE_LABEL_MAP: Record<string, string> = {
  Space: "Space",
  Enter: "Enter",
  NumpadEnter: "Num Enter",
  Tab: "Tab",
  Backspace: "Backspace",
  Delete: "Del",
  Escape: "Esc",
  Home: "Home",
  End: "End",
  PageUp: "PgUp",
  PageDown: "PgDn",
  Insert: "Ins",
  ArrowUp: "↑",
  ArrowDown: "↓",
  ArrowLeft: "←",
  ArrowRight: "→",
  BracketLeft: "[",
  BracketRight: "]",
  Backslash: "\\",
  Semicolon: ";",
  Quote: "'",
  Comma: ",",
  Period: ".",
  Slash: "/",
  Minus: "-",
  Equal: "=",
  Backquote: "`",
  NumpadAdd: "Num +",
  NumpadSubtract: "Num -",
  NumpadMultiply: "Num *",
  NumpadDivide: "Num /",
  NumpadDecimal: "Num .",
};

/** Formats a physical KeyboardEvent.code into a clean human-readable keycap label. */
export function formatKeyCode(code: string): string {
  if (CODE_LABEL_MAP[code]) return CODE_LABEL_MAP[code];
  if (code.startsWith("Key") && code.length === 4) {
    return code.slice(3).toUpperCase();
  }
  if (code.startsWith("Digit") && code.length === 6) {
    return code.slice(5);
  }
  if (code.startsWith("Numpad") && code.length === 7) {
    return `Num ${code.slice(6)}`;
  }
  if (/^F\d{1,2}$/.test(code)) {
    return code;
  }
  return code;
}

/** Formats a full KeyBinding (including modifiers) e.g. "Ctrl + Z", "Shift + R", "Space". */
export function formatKeybind(binding: KeyBinding | null | undefined): string {
  if (!binding) return "Unbound";
  const parts: string[] = [];
  if (binding.ctrl) parts.push("Ctrl");
  if (binding.alt) parts.push("Alt");
  if (binding.shift) parts.push("Shift");
  parts.push(formatKeyCode(binding.code));
  return parts.join(" + ");
}

/** Compact label for Drum Pad / Piano Key caps (returns "—" when unbound). */
export function formatKeycapShort(
  binding: KeyBinding | null | undefined
): string {
  if (!binding) return "—";
  return formatKeyCode(binding.code);
}

export function normalizeBinding(
  binding: KeyBinding,
  allowModifiers: boolean
): KeyBinding {
  if (!allowModifiers) {
    return { code: binding.code };
  }
  const next: KeyBinding = { code: binding.code };
  if (binding.ctrl) next.ctrl = true;
  if (binding.shift) next.shift = true;
  if (binding.alt) next.alt = true;
  return next;
}

export function bindingsEqual(
  a: KeyBinding | null | undefined,
  b: KeyBinding | null | undefined
): boolean {
  if (!a || !b) return false;
  return (
    a.code === b.code &&
    Boolean(a.ctrl) === Boolean(b.ctrl) &&
    Boolean(a.shift) === Boolean(b.shift) &&
    Boolean(a.alt) === Boolean(b.alt)
  );
}

/** Checks whether a DOM KeyboardEvent matches a configured KeyBinding. */
export function matchesKeybind(
  e: KeyboardEvent,
  binding: KeyBinding | null | undefined
): boolean {
  if (!binding) return false;
  const ctrlPressed = e.ctrlKey || e.metaKey;
  return (
    e.code === binding.code &&
    ctrlPressed === Boolean(binding.ctrl) &&
    e.shiftKey === Boolean(binding.shift) &&
    e.altKey === Boolean(binding.alt)
  );
}

/**
 * Finds conflicting actions for a proposed binding on `targetId`.
 *
 * Rules:
 * - Same category always conflicts (e.g. Drum vs Drum, Melodic vs Melodic, Transport vs Transport).
 * - Transport shortcuts are global, so Transport conflicts with Drums & Melodic (and vice versa).
 * - Drums and Melodic are mutually exclusive modes, so they MAY share physical keys without conflict.
 */
export function findKeybindConflicts(
  bindings: KeybindMap,
  targetId: KeybindActionId,
  candidate: KeyBinding
): KeybindActionMeta[] {
  const targetMeta = KEYBIND_ACTION_BY_ID[targetId];
  if (!targetMeta) return [];

  const conflicts: KeybindActionMeta[] = [];
  for (const action of KEYBIND_ACTIONS) {
    if (action.id === targetId) continue;
    const existing = bindings[action.id];
    if (!existing) continue;

    // Drums <-> Melodic sharing is explicitly allowed
    if (
      (targetMeta.category === "drums" && action.category === "melodic") ||
      (targetMeta.category === "melodic" && action.category === "drums")
    ) {
      continue;
    }

    if (bindingsEqual(existing, candidate)) {
      conflicts.push(action);
    }
  }
  return conflicts;
}

export interface SerializedKeybindsFile {
  version: number;
  bindings: Partial<KeybindMap>;
}

export function serializeKeybindsJson(bindings: KeybindMap): string {
  const payload: SerializedKeybindsFile = {
    version: KEYBIND_SCHEMA_VERSION,
    bindings,
  };
  return JSON.stringify(payload, null, 2);
}

function isValidKeyBinding(val: unknown): val is KeyBinding {
  if (!val || typeof val !== "object") return false;
  const obj = val as Record<string, unknown>;
  if (typeof obj.code !== "string" || obj.code.trim().length === 0) {
    return false;
  }
  if (obj.ctrl !== undefined && typeof obj.ctrl !== "boolean") return false;
  if (obj.shift !== undefined && typeof obj.shift !== "boolean") return false;
  if (obj.alt !== undefined && typeof obj.alt !== "boolean") return false;
  return true;
}

/**
 * Parses and sanitizes a JSON string (from localStorage, app config, or user import),
 * merging cleanly onto DEFAULT_KEYBINDS so new actions always have valid defaults.
 */
export function parseKeybindsJson(raw: string): KeybindMap {
  const parsed: unknown = JSON.parse(raw);
  if (!parsed || typeof parsed !== "object") {
    throw new Error("Invalid keybinds file: expected a JSON object.");
  }

  const root = parsed as Record<string, unknown>;
  const source =
    root.bindings && typeof root.bindings === "object"
      ? (root.bindings as Record<string, unknown>)
      : root;

  const result = createDefaultKeybinds();
  let matchedAny = false;

  for (const action of KEYBIND_ACTIONS) {
    if (!(action.id in source)) continue;
    const val = source[action.id];
    if (val === null) {
      result[action.id] = null;
      matchedAny = true;
    } else if (isValidKeyBinding(val)) {
      result[action.id] = normalizeBinding(val, action.allowModifiers);
      matchedAny = true;
    }
  }

  if (!matchedAny) {
    throw new Error("No recognized Project Harp keybinds were found in this file.");
  }

  return result;
}
