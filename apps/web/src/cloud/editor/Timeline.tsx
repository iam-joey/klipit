// The clip as a bar: its parts side by side, each as wide as it is long, and where the player is. A click or tap moves the player; the two ends of the
// part the player is in can be dragged (or moved with the arrow keys once they have the keyboard). A part dragged along the bar (a finger holds it a
// moment first) goes to another place in the video. Two fingers, or the two buttons, make the bar longer than the screen, to work on it closely.

import type { Placed } from "@editdoc/index.ts";
import { useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent, type PointerEvent, type ReactNode } from "react";
import { clock } from "./model";

type Edge = "in" | "out";
/** How far one press of an arrow key moves an end, in seconds. */
const NUDGE = 0.1;
/** How many times the screen's width the bar can be, and what one press of a zoom button does. */
const MOST_ZOOM = 12;
const ZOOM_STEP = 1.6;
/** A pointer that has moved less than this, in pixels, has not been dragged. */
const SLOP = 8;
/** How long a finger rests on a part before it is picked up. */
const HOLD_MS = 350;
/** This close to a side of the bar, in pixels, a part being moved scrolls it. */
const EDGE_SCROLL = 32;

/** What the pointer that is down on the bar is doing: nothing yet, moving the player along, leaving the bar to be scrolled, or carrying a part. */
interface Press {
  id: string | null;
  x: number;
  y: number;
  scroll: number;
  touch: boolean;
  pointer: number;
  doing: "press" | "scrub" | "scroll" | "carry";
  timer?: number;
}

/** A part being carried: how far it has been taken, and the place it would go to. */
interface Carried {
  id: string;
  by: number;
  to: number;
}

const within = (zoom: number) => Math.max(1, Math.min(MOST_ZOOM, zoom));

/** Something shown over the video from `start` to `end`, marked above the bar (a motion graphic). */
export interface Mark {
  id: string;
  start: number;
  end: number;
  says: string;
  /** It is not drawn: switched off, or no room for it. */
  off?: boolean;
}

export function Timeline({ parts, time, current, label, marks = [], picked, onMark, onSeek, onTrim, onMove }: { parts: Placed[]; time: number; current: string; /** What is said beside the zoom buttons. */ label?: ReactNode; marks?: Mark[]; /** The mark being looked at. */ picked?: string | null; onMark?: (mark: Mark) => void; onSeek: (t: number) => void; /** `to` is a moment of the source. */ onTrim: (id: string, edge: Edge, to: number) => void; /** `to` is the place among the parts, from 0. */ onMove: (id: string, to: number) => void }) {
  const view = useRef<HTMLDivElement>(null);
  const bar = useRef<HTMLDivElement>(null);
  const duration = parts[parts.length - 1]!.end;
  const [drag, setDrag] = useState<{ edge: Edge; from: number; by: number } | null>(null);
  const [zoom, setZoom] = useState(1);
  const [carried, setCarried] = useState<Carried | null>(null);
  const press = useRef<Press | null>(null);
  /** The place on the bar (a share of it) to keep under a point of the screen while it is made longer or shorter. */
  const anchor = useRef<{ share: number; x: number } | null>(null);
  const share = (t: number) => `${(t / duration) * 100}%`;
  /** Seconds that a distance along the bar stands for. */
  const seconds = (pixels: number) => (pixels / (bar.current?.clientWidth || 1)) * duration;
  const momentOf = (x: number) => seconds(x - bar.current!.getBoundingClientRect().left);

  /** The place a part taken to `x` would go to: after every other part whose middle is before it. */
  const placeAt = (id: string, x: number) => parts.filter((part) => part.id !== id && (part.start + part.end) / 2 < momentOf(x)).length;

  function end() {
    window.clearTimeout(press.current?.timer);
    press.current = null;
    setCarried(null);
  }
  useEffect(() => () => window.clearTimeout(press.current?.timer), []);

  function carry(now: Press, x: number) {
    now.doing = "carry";
    setCarried({ id: now.id!, by: x - now.x + (view.current!.scrollLeft - now.scroll), to: placeAt(now.id!, x) });
  }

  function down(event: PointerEvent<HTMLDivElement>) {
    // A second finger makes it a pinch, which moves neither the player nor a part.
    if (press.current && press.current.pointer !== event.pointerId) return end();
    if (event.button !== 0) return;
    const id = (event.target as Element).closest<HTMLElement>("[data-part]")?.dataset.part ?? null;
    const touch = event.pointerType === "touch";
    const now: Press = { id: parts.length > 1 ? id : null, x: event.clientX, y: event.clientY, scroll: view.current!.scrollLeft, touch, pointer: event.pointerId, doing: "press" };
    press.current = now;
    event.currentTarget.setPointerCapture?.(event.pointerId);
    // A pointer goes there at once; a finger may be about to scroll, so it does when it is lifted.
    if (!touch) onSeek(momentOf(event.clientX));
    else if (now.id) now.timer = window.setTimeout(() => press.current === now && carry(now, now.x), HOLD_MS);
  }

  function move(event: PointerEvent) {
    const now = press.current;
    if (!now || now.pointer !== event.pointerId) return;
    if (now.doing === "press" && Math.hypot(event.clientX - now.x, event.clientY - now.y) > SLOP) {
      window.clearTimeout(now.timer);
      // A pointer dragged on a part takes it along. A finger that did not wait scrubs, or scrolls a bar longer than the screen.
      now.doing = !now.touch && now.id ? "carry" : now.touch && zoom > 1 ? "scroll" : "scrub";
    }
    if (now.doing === "scrub") onSeek(momentOf(event.clientX));
    if (now.doing !== "carry") return;
    const box = view.current!.getBoundingClientRect();
    if (event.clientX > box.right - EDGE_SCROLL) view.current!.scrollLeft += 12;
    else if (event.clientX < box.left + EDGE_SCROLL) view.current!.scrollLeft -= 12;
    carry(now, event.clientX);
  }

  function up(event: PointerEvent) {
    const now = press.current;
    if (!now || now.pointer !== event.pointerId) return;
    if (now.doing === "carry" && now.id) {
      const to = placeAt(now.id, event.clientX);
      if (to !== parts.findIndex((part) => part.id === now.id)) onMove(now.id, to);
    } else if (now.doing === "press" && now.touch) onSeek(momentOf(event.clientX));
    end();
  }

  // Two fingers, and a part being carried, must not also scroll or zoom the page: only a listener that may say no to the browser can see to that.
  const shown = useRef(zoom);
  shown.current = zoom;
  useEffect(() => {
    const box = view.current!;
    let pinch: { apart: number; zoom: number } | null = null;
    const apart = (touches: TouchList) => Math.hypot(touches[0]!.clientX - touches[1]!.clientX, touches[0]!.clientY - touches[1]!.clientY);
    const start = (event: TouchEvent) => {
      if (event.touches.length !== 2) return;
      // Also when one of the fingers came down on an end of a part: it is not being dragged.
      end();
      setDrag(null);
      const middle = (event.touches[0]!.clientX + event.touches[1]!.clientX) / 2;
      const strip = bar.current!.getBoundingClientRect();
      pinch = { apart: apart(event.touches) || 1, zoom: shown.current };
      anchor.current = { share: (middle - strip.left) / (strip.width || 1), x: middle - box.getBoundingClientRect().left };
    };
    const moved = (event: TouchEvent) => {
      if (pinch && event.touches.length === 2) {
        event.preventDefault();
        setZoom(within((pinch.zoom * apart(event.touches)) / pinch.apart));
      } else if (press.current?.doing === "carry") event.preventDefault();
    };
    const lifted = (event: TouchEvent) => {
      if (event.touches.length < 2) pinch = null;
    };
    box.addEventListener("touchstart", start, { passive: true });
    box.addEventListener("touchmove", moved, { passive: false });
    box.addEventListener("touchend", lifted);
    box.addEventListener("touchcancel", lifted);
    return () => {
      box.removeEventListener("touchstart", start);
      box.removeEventListener("touchmove", moved);
      box.removeEventListener("touchend", lifted);
      box.removeEventListener("touchcancel", lifted);
    };
  }, []);

  useLayoutEffect(() => {
    const [box, strip, kept] = [view.current!, bar.current!, anchor.current];
    if (kept) box.scrollLeft = strip.offsetLeft + kept.share * strip.offsetWidth - kept.x;
  }, [zoom]);

  /** A button's zoom keeps where the player is in the middle. */
  function zoomBy(factor: number) {
    anchor.current = { share: Math.min(1, time / duration), x: view.current!.clientWidth / 2 };
    setZoom((was) => within(was * factor));
  }

  // A bar longer than the screen is scrolled along with the player, as it moves: a change of the zoom keeps what the fingers were on.
  useEffect(() => {
    const [box, strip] = [view.current!, bar.current!];
    if (shown.current === 1 || press.current) return;
    const at = strip.offsetLeft + (Math.min(time, duration) / duration) * strip.offsetWidth;
    if (at < box.scrollLeft || at > box.scrollLeft + box.clientWidth - 20) box.scrollLeft = at - box.clientWidth / 3;
  }, [time, duration]);

  const handle = (part: Placed, edge: Edge, number: number) => (
    <div
      role="slider"
      tabIndex={0}
      className={`timeline-handle ${edge}`}
      aria-label={`${edge === "in" ? "Start" : "End"} of part ${number}`}
      aria-valuenow={Math.round(part[edge] * 10) / 10}
      aria-valuetext={`${clock(part[edge])} of the video`}
      onKeyDown={(event: KeyboardEvent) => {
        if (event.key !== "ArrowLeft" && event.key !== "ArrowRight") return;
        event.preventDefault();
        onTrim(part.id, edge, part[edge] + (event.key === "ArrowLeft" ? -NUDGE : NUDGE));
      }}
      onPointerDown={(event) => {
        // (A second finger is the bar's: it makes a pinch.)
        if (press.current) return;
        event.stopPropagation();
        event.currentTarget.setPointerCapture?.(event.pointerId);
        setDrag({ edge, from: event.clientX, by: 0 });
      }}
      onPointerMove={(event) => {
        event.stopPropagation();
        if (drag) setDrag({ ...drag, by: seconds(event.clientX - drag.from) });
      }}
      onPointerUp={(event) => {
        event.stopPropagation();
        if (!drag) return;
        const by = seconds(event.clientX - drag.from);
        setDrag(null);
        if (by) onTrim(part.id, edge, part[edge] + by);
      }}
      onPointerCancel={() => setDrag(null)}
    />
  );

  const from = carried ? parts.findIndex((part) => part.id === carried.id) : -1;
  const others = carried ? parts.filter((part) => part.id !== carried.id) : [];
  return (
    <div className="timeline-box">
      <div className="timeline-view" ref={view} data-zoomed={zoom > 1 || undefined}>
        {marks.length ? (
          // Above the bar and as long as it, so that it is zoomed and scrolled with it.
          <div className="timeline-marks" role="group" aria-label="Motion graphics on the bar" style={{ width: `${zoom * 100}%` }}>
            {marks.map((mark) => (
              <button key={mark.id} type="button" className="timeline-mark" aria-pressed={picked === mark.id} data-off={mark.off || undefined} aria-label={`Motion graphic at ${clock(mark.start)}: ${mark.says}`} title={mark.says} style={{ left: share(mark.start), width: share(mark.end - mark.start) }} onClick={() => onMark?.(mark)}>
                {mark.says}
              </button>
            ))}
          </div>
        ) : null}
        <div className="timeline" ref={bar} style={{ width: `${zoom * 100}%` }} onPointerDown={down} onPointerMove={move} onPointerUp={up} onPointerCancel={end} onContextMenu={(event) => event.preventDefault()}>
          {parts.map((part, index) => (
            <div key={part.id} data-part={part.id} className="timeline-part" data-current={part.id === current || undefined} data-carried={carried?.id === part.id || undefined} style={{ left: share(part.start), width: share(part.end - part.start), ...(carried?.id === part.id ? { transform: `translateX(${carried.by}px)` } : {}) }}>
              {/* A click is the bar's (it goes to the place clicked); the keyboard goes to the part's start, and Alt with an arrow moves the part. */}
              <button
                type="button"
                className="timeline-label"
                aria-pressed={part.id === current}
                aria-label={`Part ${index + 1}, ${(part.end - part.start).toFixed(1)} seconds`}
                onClick={(event) => event.detail === 0 && onSeek(part.start)}
                onKeyDown={(event) => {
                  if (!event.altKey || (event.key !== "ArrowLeft" && event.key !== "ArrowRight")) return;
                  event.preventDefault();
                  event.stopPropagation();
                  onMove(part.id, index + (event.key === "ArrowLeft" ? -1 : 1));
                }}
              >
                {index + 1}
              </button>
              {part.id === current && !carried ? (
                <>
                  {handle(part, "in", index + 1)}
                  {handle(part, "out", index + 1)}
                  {drag ? <span className={`timeline-drag ${drag.edge}`}>{`${drag.by < 0 ? "−" : "+"}${Math.abs(drag.by).toFixed(1)} s`}</span> : null}
                </>
              ) : null}
            </div>
          ))}
          {carried && carried.to !== from ? <div className="timeline-drop" style={{ left: share(carried.to ? others[carried.to - 1]!.end : 0) }} /> : null}
          <div className="timeline-head" style={{ left: share(Math.min(time, duration)) }} />
        </div>
      </div>
      <div className="row timeline-zoom">
        <span className="muted small">{carried ? "Let go where the part should play." : label}</span>
        <button type="button" className="btn" aria-label="Zoom out" disabled={zoom <= 1} onClick={() => zoomBy(1 / ZOOM_STEP)}>
          −
        </button>
        <button type="button" className="btn" aria-label="Zoom in" disabled={zoom >= MOST_ZOOM} onClick={() => zoomBy(ZOOM_STEP)}>
          +
        </button>
      </div>
    </div>
  );
}
