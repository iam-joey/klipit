import { useEffect, useRef } from "react";

/**
 * The keyboard shortcuts of the screens where clips are watched and styled. This table is the one place they are written: the key handler
 * (`useShortcuts`) and the list the person reads (`ShortcutsDialog`) both come from it.
 *
 * Plain keys only, except two with Cmd that the app menu does not use (the menu has Cmd+, Cmd+1 Cmd+2 and the usual Mac ones: see `RESERVED`).
 * A shortcut never runs while a person types in a field, and every one of them can be done with the mouse too (a button, the video's own controls, or a click on a clip).
 */

export type Screen = "clips" | "studio";

export type ShortcutId =
  | "play"
  | "back"
  | "forward"
  | "backMore"
  | "forwardMore"
  | "previousClip"
  | "nextClip"
  | "sound"
  | "section1"
  | "section2"
  | "section3"
  | "section4"
  | "section5"
  | "section6"
  | "applyToClip"
  | "saveAsMine"
  | "close"
  | "help";

/** One key. `mod` is Cmd on a Mac (Ctrl elsewhere); `shift` must match, except for a key that is itself a shifted character (`?`). */
export interface Key {
  key: string;
  mod?: boolean;
  shift?: boolean;
}

export interface Shortcut {
  id: ShortcutId;
  keys: Key[];
  /** What it does, in plain words. */
  label: string;
  /** The screens it works on. */
  screens: Screen[];
  /** The heading it is listed under. */
  group: "Watching" | "Style Studio" | "Help";
  /** Holding the key repeats it (a step, the next clip). */
  repeats?: boolean;
  /** A native control uses this key itself when it has the focus: a button is pressed by Space, a slider moved by the arrows, a video played by Space. */
  nativeOn?: "activate" | "arrows";
}

/** How far a step goes, in seconds. */
export const STEP_SECONDS = 2;
export const BIG_STEP_SECONDS = 10;
/** The seconds a step moves by: small or big, back (negative) or forward. */
export const stepSeconds = (big: boolean, forward: boolean) => (big ? BIG_STEP_SECONDS : STEP_SECONDS) * (forward ? 1 : -1);

const both: Screen[] = ["clips", "studio"];
const section = (n: number, label: string): Shortcut => ({ id: `section${n}` as ShortcutId, keys: [{ key: String(n) }], label: `Go to ${n}. ${label}`, screens: ["studio"], group: "Style Studio" });

export const SHORTCUTS: Shortcut[] = [
  { id: "play", keys: [{ key: " " }], label: "Play or pause", screens: both, group: "Watching", nativeOn: "activate" },
  { id: "back", keys: [{ key: "ArrowLeft" }], label: `Back ${STEP_SECONDS} seconds`, screens: both, group: "Watching", repeats: true, nativeOn: "arrows" },
  { id: "forward", keys: [{ key: "ArrowRight" }], label: `Forward ${STEP_SECONDS} seconds`, screens: both, group: "Watching", repeats: true, nativeOn: "arrows" },
  { id: "backMore", keys: [{ key: "ArrowLeft", shift: true }], label: `Back ${BIG_STEP_SECONDS} seconds`, screens: both, group: "Watching", repeats: true, nativeOn: "arrows" },
  { id: "forwardMore", keys: [{ key: "ArrowRight", shift: true }], label: `Forward ${BIG_STEP_SECONDS} seconds`, screens: both, group: "Watching", repeats: true, nativeOn: "arrows" },
  { id: "previousClip", keys: [{ key: "ArrowUp" }, { key: "j" }], label: "Previous clip", screens: both, group: "Watching", repeats: true, nativeOn: "arrows" },
  { id: "nextClip", keys: [{ key: "ArrowDown" }, { key: "k" }], label: "Next clip", screens: both, group: "Watching", repeats: true, nativeOn: "arrows" },
  { id: "sound", keys: [{ key: "m" }], label: "Sound on or off", screens: both, group: "Watching" },
  section(1, "Frame"),
  section(2, "Captions"),
  section(3, "Templates"),
  section(4, "Background and colour"),
  section(5, "Music"),
  section(6, "Moves"),
  { id: "applyToClip", keys: [{ key: "Enter", mod: true }], label: "Apply to this clip", screens: ["studio"], group: "Style Studio" },
  { id: "saveAsMine", keys: [{ key: "s", mod: true }], label: "Save as my style", screens: ["studio"], group: "Style Studio" },
  { id: "close", keys: [{ key: "Escape" }], label: "Back to the clips", screens: ["studio"], group: "Style Studio" },
  { id: "help", keys: [{ key: "?" }], label: "Show this list", screens: both, group: "Help" },
];

/** The keys the app menu (src-tauri/src/menu.rs) and the Mac itself use with Cmd: a shortcut here never takes one. */
export const RESERVED: Key[] = [",", "1", "2", "q", "h", "m", "w", "c", "v", "x", "a", "z", "f"].map((key) => ({ key, mod: true }));

/** The shortcuts of a screen, in the order they are listed. */
export const shortcutsFor = (screen: Screen): Shortcut[] => SHORTCUTS.filter((shortcut) => shortcut.screens.includes(screen));

/** The text fields of a page: what is typed there is never a shortcut. */
function isTyping(target: EventTarget | null): boolean {
  const element = target as HTMLElement | null;
  if (!element || typeof element.tagName !== "string") return false;
  const tag = element.tagName.toLowerCase();
  if (tag === "textarea" || tag === "select" || element.isContentEditable) return true;
  if (tag !== "input") return false;
  return !["checkbox", "radio", "range", "button", "submit", "reset", "file", "color", "image"].includes((element as HTMLInputElement).type);
}

/** Whether the control that has the focus would use this key itself. */
function takenByControl(target: EventTarget | null, native: Shortcut["nativeOn"]): boolean {
  const element = target as HTMLElement | null;
  if (!native || !element || typeof element.tagName !== "string") return false;
  const tag = element.tagName.toLowerCase();
  const type = tag === "input" ? (element as HTMLInputElement).type : "";
  const role = element.getAttribute?.("role") ?? "";
  if (native === "activate") return ["button", "a", "summary", "video"].includes(tag) || ["checkbox", "radio", "button", "submit"].includes(type) || ["button", "tab", "checkbox", "radio", "switch"].includes(role);
  return tag === "video" || type === "range" || type === "radio" || ["tab", "slider", "radio", "listbox", "option"].includes(role);
}

const same = (event: Pick<KeyboardEvent, "key" | "shiftKey" | "metaKey" | "ctrlKey" | "altKey">, spec: Key, isMac: boolean): boolean => {
  if (event.altKey) return false;
  const mod = isMac ? event.metaKey : event.ctrlKey;
  const stray = isMac ? event.ctrlKey : event.metaKey;
  if (stray || mod !== !!spec.mod) return false;
  const key = event.key.length === 1 ? event.key.toLowerCase() : event.key;
  if (key !== spec.key) return false;
  // A shifted character (`?`) is typed with Shift whatever the keyboard; for the rest, Shift must be as the table says.
  return spec.key.length === 1 && !/[a-z0-9 ]/.test(spec.key) ? true : event.shiftKey === !!spec.shift;
};

/** The shortcut a key press is, for a screen, or null: not one, typed in a field, or a key the control that has the focus uses itself. */
export function matchShortcut(event: Pick<KeyboardEvent, "key" | "shiftKey" | "metaKey" | "ctrlKey" | "altKey" | "repeat" | "target">, screen: Screen, isMac = navigator.platform.startsWith("Mac")): Shortcut | null {
  if (isTyping(event.target)) return null;
  for (const shortcut of shortcutsFor(screen)) {
    const spec = shortcut.keys.find((one) => same(event, one, isMac));
    if (!spec) continue;
    if (event.repeat && !shortcut.repeats) return null;
    // The control's own use is of the space bar and the arrows, not of a letter.
    if ((spec.key.length > 1 || spec.key === " ") && takenByControl(event.target, shortcut.nativeOn)) return null;
    return shortcut;
  }
  return null;
}

/** Runs the handler of the shortcut a key press is (and keeps the page from also doing what the key does by itself). Nothing runs while a box is open over the screen. */
export function useShortcuts(screen: Screen, handlers: Partial<Record<ShortcutId, () => void>>) {
  const latest = useRef(handlers);
  latest.current = handlers;
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.defaultPrevented || event.isComposing) return;
      if (document.querySelector('[role="dialog"]')) return;
      const found = matchShortcut(event, screen);
      const run = found && latest.current[found.id];
      if (!run) return;
      event.preventDefault();
      run();
    };
    // A button pressed with the mouse lets go of the keyboard, so that the space bar still plays after a click on an option (it would press the button again).
    const onClick = (event: MouseEvent) => {
      if (event.detail > 0 && event.target instanceof HTMLButtonElement) event.target.blur();
    };
    window.addEventListener("keydown", onKey);
    window.addEventListener("click", onClick);
    return () => {
      window.removeEventListener("keydown", onKey);
      window.removeEventListener("click", onClick);
    };
  }, [screen]);
}

const NAMES: Record<string, string> = { " ": "Space", ArrowLeft: "←", ArrowRight: "→", ArrowUp: "↑", ArrowDown: "↓", Enter: "Return", Escape: "Esc" };

/** A key as it is written on the keycaps list: "Space", "Shift ←", "⌘ S". */
export function keyName({ key, mod, shift }: Key): string {
  const name = NAMES[key] ?? key.toUpperCase();
  return [mod ? "⌘" : "", shift ? "Shift" : "", name].filter(Boolean).join(" ");
}
