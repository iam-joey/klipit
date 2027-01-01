import { useRef, useSyncExternalStore } from "react";

const NARROW = "(max-width: 640px)";
const FINGER = "(pointer: coarse)";
/** A finger's screen this low is a phone held sideways. */
const LOW = 500;

const matches = (query: string) => window.matchMedia?.(query).matches ?? false;

function watch(changed: () => void) {
  const lists = [NARROW, FINGER].map((query) => window.matchMedia?.(query));
  for (const list of lists) list?.addEventListener("change", changed);
  window.addEventListener("resize", changed);
  return () => {
    for (const list of lists) list?.removeEventListener("change", changed);
    window.removeEventListener("resize", changed);
  };
}

/** Text is being typed, so an on-screen keyboard is likely up. */
function typing(): boolean {
  const at = document.activeElement;
  if (at instanceof HTMLInputElement) return !["button", "checkbox", "radio", "range", "file", "submit", "reset"].includes(at.type);
  return at instanceof HTMLTextAreaElement || (at instanceof HTMLElement && at.isContentEditable);
}

/**
 * Whether the editor is laid out for a phone. The two layouts are different elements, so what is being typed is lost when one takes the other's place:
 * an on-screen keyboard can make the page lower (Android), so the height that counts is the most the window has had at this width, and nothing changes
 * while text is being typed (a tablet turned with its keyboard up).
 */
export function usePhone(): boolean {
  const seen = useRef<{ width: number; height: number; phone: boolean } | null>(null);
  return useSyncExternalStore(watch, () => {
    const was = seen.current;
    if (was && typing()) return was.phone;
    const { clientWidth: width, clientHeight } = document.documentElement;
    const height = was?.width === width ? Math.max(was.height, clientHeight) : clientHeight;
    const phone = matches(NARROW) || (matches(FINGER) && height <= LOW);
    seen.current = { width, height, phone };
    return phone;
  });
}
