import { createContext, memo, useContext, useEffect, useLayoutEffect, useRef, useState } from "react";
import type { StyleChoice } from "../../bridge/types";
import { FRAME } from "../../lib/studioFrame";
import { VIGNETTES } from "./draw";
import type { Stills, StillResult } from "./stills";

/** The stills of the clip on screen, for every tile under it; null where there are none to draw (the tiles then show their names alone). */
export const StillsContext = createContext<Stills<StyleChoice> | null>(null);

/** How far outside the window a tile's still is already drawn, so that it is there when scrolled to. */
const NEAR = "320px 0px";

/** A canvas with the same picture as another (a still that is on screen in one tile already). */
function copyOf(canvas: HTMLCanvasElement): HTMLCanvasElement {
  const copy = document.createElement("canvas");
  copy.width = canvas.width;
  copy.height = canvas.height;
  copy.getContext("2d")?.drawImage(canvas, 0, 0);
  return copy;
}

/**
 * The still of a choice: a phone-shaped box with the person's clip drawn the way the choice would make it. Empty and quiet until the still is drawn (it is
 * asked for when the box comes near the window; `eager`: also before that, after those in view); the last still stays while a new one is drawn.
 * `choice` null: nothing to draw (the option needs something from the person first). `moment`: the moment of the clip (seconds) to show, when not the usual one.
 */
export const StillPicture = memo(function StillPicture({ choice, width, eager = false, moment }: { choice: StyleChoice | null; width: number; eager?: boolean; moment?: number }) {
  const stills = useContext(StillsContext);
  const box = useRef<HTMLSpanElement>(null);
  const host = useRef<HTMLSpanElement>(null);
  const [near, setNear] = useState(false);
  const [shown, setShown] = useState<StillResult | null>(null);
  const key = stills && choice ? stills.keyOf(choice, width, moment) : null;
  const wanted = useRef(choice);
  wanted.current = choice;
  const from = useRef(stills);

  useEffect(() => {
    const element = box.current;
    // A window that cannot tell what is in view (a test) draws none.
    if (!element || typeof IntersectionObserver === "undefined") return;
    const watcher = new IntersectionObserver((entries) => setNear(entries.some((entry) => entry.isIntersecting)), { rootMargin: NEAR });
    watcher.observe(element);
    return () => watcher.disconnect();
  }, []);

  useEffect(() => {
    // Another clip: the last clip's picture goes at once (a new still of the same clip waits behind the old one instead).
    if (from.current !== stills) {
      from.current = stills;
      setShown(null);
    }
    if (!stills || !key || !wanted.current) return;
    const ready = stills.ready(key);
    if (ready) return setShown(ready);
    if (!near && !eager) return;
    return stills.want(wanted.current, width, near, setShown, moment);
  }, [stills, key, near, eager, width, moment]);

  // The still's own canvases are put in the box (a copy, if they are on screen in another tile).
  useLayoutEffect(() => {
    const element = host.current;
    if (!element || !shown || shown === "failed") return;
    // A canvas left in a tile that is gone is free to take: only one on screen elsewhere is copied.
    const mine = (canvas: HTMLCanvasElement) => (canvas.isConnected && canvas.parentElement !== element ? copyOf(canvas) : canvas);
    const picture = mine(shown.picture);
    picture.style.filter = shown.look ? `url(#studio-look-${shown.look})` : "";
    // In the preview's order: the picture, the news ticker, the darkened corners, then the words.
    const layers: HTMLElement[] = [picture];
    if (shown.ticker) layers.push(mine(shown.ticker));
    const corners = shown.look ? VIGNETTES[shown.look] : undefined;
    if (corners) {
      const shade = document.createElement("span");
      shade.style.backgroundImage = corners;
      layers.push(shade);
    }
    if (shown.words) layers.push(mine(shown.words));
    element.replaceChildren(...layers);
    element.style.aspectRatio = `${FRAME.width} / ${shown.frameHeight}`;
  }, [shown]);

  const state = !choice || shown === "failed" ? "none" : shown ? "ready" : "waiting";
  return (
    <span className="studio-still" data-state={state} ref={box} aria-hidden>
      <span className="studio-still-frame" ref={host} />
    </span>
  );
});

/**
 * A tile: the still of a choice with its name under it, and nothing else. Pressed, it is that choice; `note` says why it cannot be pressed.
 * `title` is its tooltip and what a screen reader says after its name.
 */
export function Tile({ label, choice, width, eager, moment, pressed, disabled, title, note, small, onClick }: { label: string; choice: StyleChoice | null; width: number; eager?: boolean; moment?: number; pressed: boolean; disabled?: boolean; title?: string; note?: string | null; small?: boolean; onClick: () => void }) {
  return (
    <button type="button" className={small ? "studio-tile small" : "studio-tile"} aria-pressed={pressed} disabled={disabled} title={title} onClick={onClick}>
      <StillPicture choice={choice} width={width} eager={eager} moment={moment} />
      <span className="studio-tile-name">{label}</span>
      {note ? <span className="studio-soon">{note}</span> : null}
    </button>
  );
}
