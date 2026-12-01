import { useEffect, useRef, type ReactNode } from "react";

const CAN_FOCUS = 'button:not(:disabled), [href], input:not(:disabled), select:not(:disabled), textarea:not(:disabled), [tabindex]:not([tabindex="-1"])';

/**
 * A box over the screen, for one small decision. Escape or a click outside closes it. The keyboard goes into it when it opens, Tab stays inside it, and
 * what had the keyboard before gets it back when it closes.
 */
export function Dialog({ title, onClose, children, wide }: { title: string; onClose: () => void; children: ReactNode; /** For a dialog with a form in it: wider, and it scrolls when the window is short. */ wide?: boolean }) {
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => event.key === "Escape" && onClose();
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const before = document.activeElement as HTMLElement | null;
    box.current?.focus({ preventScroll: true });
    return () => {
      if (before?.isConnected) before.focus({ preventScroll: true });
    };
  }, []);
  /** Tab from the last control goes to the first, and Shift+Tab from the first (or from the box itself) to the last. */
  const onTab = (event: React.KeyboardEvent) => {
    if (event.key !== "Tab" || !box.current) return;
    const inside = [...box.current.querySelectorAll<HTMLElement>(CAN_FOCUS)];
    const [first, last] = [inside[0], inside[inside.length - 1]];
    if (!first || !last) return event.preventDefault();
    const at = document.activeElement;
    if (event.shiftKey && (at === first || at === box.current)) {
      event.preventDefault();
      last.focus();
    } else if (!event.shiftKey && at === last) {
      event.preventDefault();
      first.focus();
    }
  };
  return (
    <div className="overlay" onMouseDown={(event) => event.target === event.currentTarget && onClose()}>
      <div className={wide ? "dialog wide" : "dialog"} role="dialog" aria-modal="true" aria-label={title} tabIndex={-1} ref={box} onKeyDown={onTab}>
        <h2>{title}</h2>
        {children}
      </div>
    </div>
  );
}
