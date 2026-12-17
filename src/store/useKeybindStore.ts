import { create } from "zustand";
import { audioApi } from "../lib/audioApi";
import {
  createDefaultKeybinds,
  getActionsForCategory,
  KEYBIND_ACTION_BY_ID,
  KEYBIND_STORAGE_KEY,
  normalizeBinding,
  parseKeybindsJson,
  serializeKeybindsJson,
  type KeybindActionId,
  type KeybindCategory,
  type KeyBinding,
  type KeybindMap,
} from "../lib/keybinds";

function loadInitialFromLocalStorage(): KeybindMap {
  if (typeof window === "undefined") return createDefaultKeybinds();
  try {
    const raw = window.localStorage.getItem(KEYBIND_STORAGE_KEY);
    if (!raw) return createDefaultKeybinds();
    return parseKeybindsJson(raw);
  } catch {
    return createDefaultKeybinds();
  }
}

function persistKeybinds(bindings: KeybindMap): void {
  const json = serializeKeybindsJson(bindings);
  if (typeof window !== "undefined") {
    try {
      window.localStorage.setItem(KEYBIND_STORAGE_KEY, json);
    } catch {
      // Ignore storage quota errors in restricted webviews
    }
  }
  void audioApi.saveKeybindsConfig(json).catch(() => {
    // Non-fatal in browser preview
  });
}

interface KeybindStoreState {
  bindings: KeybindMap;
  isRebinding: boolean;
  diskSynced: boolean;

  setRebinding: (active: boolean) => void;
  setKeybind: (id: KeybindActionId, binding: KeyBinding | null) => void;
  swapKeybind: (
    targetId: KeybindActionId,
    conflictIds: KeybindActionId[],
    newBinding: KeyBinding
  ) => void;
  replaceKeybind: (
    targetId: KeybindActionId,
    conflictIds: KeybindActionId[],
    newBinding: KeyBinding
  ) => void;
  resetCategory: (category: KeybindCategory) => void;
  resetAll: () => void;
  importFromJson: (rawJson: string) => void;
  exportToJson: () => string;
  hydrateFromDisk: () => Promise<void>;
}

export const useKeybindStore = create<KeybindStoreState>((set, get) => ({
  bindings: loadInitialFromLocalStorage(),
  isRebinding: false,
  diskSynced: false,

  setRebinding: (active) => set({ isRebinding: active }),

  setKeybind: (id, binding) => {
    const meta = KEYBIND_ACTION_BY_ID[id];
    const normalized = binding
      ? normalizeBinding(binding, meta?.allowModifiers ?? false)
      : null;
    const next: KeybindMap = {
      ...get().bindings,
      [id]: normalized,
    };
    set({ bindings: next });
    persistKeybinds(next);
  },

  swapKeybind: (targetId, conflictIds, newBinding) => {
    const current = get().bindings;
    const targetMeta = KEYBIND_ACTION_BY_ID[targetId];
    const oldTargetBinding = current[targetId];
    const next: KeybindMap = {
      ...current,
      [targetId]: normalizeBinding(
        newBinding,
        targetMeta?.allowModifiers ?? false
      ),
    };

    // Give the primary conflicting action the target's previous binding (if valid for it),
    // and clear any secondary conflicts so no duplicate remains.
    conflictIds.forEach((cid, idx) => {
      if (idx === 0 && oldTargetBinding) {
        const cMeta = KEYBIND_ACTION_BY_ID[cid];
        const hasModifiers = Boolean(
          oldTargetBinding.ctrl || oldTargetBinding.shift || oldTargetBinding.alt
        );
        if (cMeta?.allowModifiers || !hasModifiers) {
          next[cid] = normalizeBinding(
            oldTargetBinding,
            cMeta?.allowModifiers ?? false
          );
          return;
        }
      }
      next[cid] = null;
    });

    set({ bindings: next });
    persistKeybinds(next);
  },

  replaceKeybind: (targetId, conflictIds, newBinding) => {
    const targetMeta = KEYBIND_ACTION_BY_ID[targetId];
    const next: KeybindMap = {
      ...get().bindings,
      [targetId]: normalizeBinding(
        newBinding,
        targetMeta?.allowModifiers ?? false
      ),
    };
    for (const cid of conflictIds) {
      next[cid] = null;
    }
    set({ bindings: next });
    persistKeybinds(next);
  },

  resetCategory: (category) => {
    const defaults = createDefaultKeybinds();
    const next: KeybindMap = { ...get().bindings };
    for (const action of getActionsForCategory(category)) {
      next[action.id] = defaults[action.id];
    }
    set({ bindings: next });
    persistKeybinds(next);
  },

  resetAll: () => {
    const defaults = createDefaultKeybinds();
    set({ bindings: defaults });
    persistKeybinds(defaults);
  },

  importFromJson: (rawJson) => {
    const parsed = parseKeybindsJson(rawJson);
    set({ bindings: parsed });
    persistKeybinds(parsed);
  },

  exportToJson: () => serializeKeybindsJson(get().bindings),

  hydrateFromDisk: async () => {
    if (get().diskSynced) return;
    set({ diskSynced: true });
    try {
      const diskJson = await audioApi.loadKeybindsConfig();
      if (diskJson) {
        const parsed = parseKeybindsJson(diskJson);
        set({ bindings: parsed });
        if (typeof window !== "undefined") {
          try {
            window.localStorage.setItem(
              KEYBIND_STORAGE_KEY,
              serializeKeybindsJson(parsed)
            );
          } catch {
            // ignore
          }
        }
      }
    } catch {
      // Fall back silently to localStorage/defaults
    }
  },
}));
