import { useKeybindStore } from "../store/useKeybindStore";

const NON_TEXT_INPUT_TYPES = new Set([
  "range",
  "checkbox",
  "radio",
  "button",
  "submit",
  "reset",
  "color",
  "file",
  "hidden",
  "image",
]);

/**
 * Returns true only when the user is typing in a text-entry control or
 * actively navigating an open <select> dropdown — never for range sliders
 * or buttons, which should not trap studio keyboard shortcuts or QWERTY play.
 */
export function isTextInputTarget(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  if (target.isContentEditable) return true;

  const tag = target.tagName;
  if (tag === "TEXTAREA" || tag === "SELECT") return true;

  if (tag === "INPUT") {
    const type = (target as HTMLInputElement).type.toLowerCase();
    return !NON_TEXT_INPUT_TYPES.has(type);
  }

  return false;
}

/** Returns true when any modal or dialog popover is open. */
export function isModalOpen(): boolean {
  return Boolean(
    document.querySelector('[aria-modal="true"], [role="dialog"]')
  );
}

/** Combined guard for global transport shortcuts and QWERTY instrument playing. */
export function shouldIgnoreStudioShortcut(target: EventTarget | null): boolean {
  return (
    useKeybindStore.getState().isRebinding ||
    isModalOpen() ||
    isTextInputTarget(target)
  );
}
