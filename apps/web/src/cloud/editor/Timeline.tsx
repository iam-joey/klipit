// The clip as a bar: its parts side by side, each as wide as it is long, and where the player is. A click moves the player; the two ends of the part
// the player is in can be dragged (or moved with the arrow keys once they have the keyboard).

import type { Placed } from "@editdoc/index.ts";
import { useRef, useState, type KeyboardEvent, type PointerEvent } from "react";
import { clock } from "./model";

type Edge = "in" | "out";
/** How far one press of an arrow key moves an end, in seconds. */
const NUDGE = 0.1;

export function Timeline({ parts, time, current, onSeek, onTrim }: { parts: Placed[]; time: number; current: string; onSeek: (t: number) => void; /** `to` is a moment of the source. */ onTrim: (id: string, edge: Edge, to: number) => void }) {
  const bar = useRef<HTMLDivElement>(null);
  const duration = parts[parts.length - 1]!.end;
  const [drag, setDrag] = useState<{ edge: Edge; from: number; by: number } | null>(null);
  const share = (t: number) => `${(t / duration) * 100}%`;
  /** Seconds that a distance along the bar stands for. */
  const seconds = (pixels: number) => (pixels / (bar.current?.clientWidth || 1)) * duration;

  const seek = (event: PointerEvent) => onSeek(seconds(event.clientX - bar.current!.getBoundingClientRect().left));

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
        event.stopPropagation();
        event.currentTarget.setPointerCapture?.(event.pointerId);
        setDrag({ edge, from: event.clientX, by: 0 });
      }}
      onPointerMove={(event) => drag && setDrag({ ...drag, by: seconds(event.clientX - drag.from) })}
      onPointerUp={(event) => {
        if (!drag) return;
        const by = seconds(event.clientX - drag.from);
        setDrag(null);
        if (by) onTrim(part.id, edge, part[edge] + by);
      }}
      onPointerCancel={() => setDrag(null)}
    />
  );

  return (
    <div className="timeline" ref={bar} onPointerDown={seek}>
      {parts.map((part, index) => (
        <div key={part.id} className="timeline-part" data-current={part.id === current || undefined} style={{ left: share(part.start), width: share(part.end - part.start) }}>
          {/* A click is the bar's (it goes to the place clicked); the keyboard goes to the part's start. */}
          <button type="button" className="timeline-label" aria-pressed={part.id === current} aria-label={`Part ${index + 1}, ${(part.end - part.start).toFixed(1)} seconds`} onClick={(event) => event.detail === 0 && onSeek(part.start)}>
            {index + 1}
          </button>
          {part.id === current ? (
            <>
              {handle(part, "in", index + 1)}
              {handle(part, "out", index + 1)}
              {drag ? <span className={`timeline-drag ${drag.edge}`}>{`${drag.by < 0 ? "−" : "+"}${Math.abs(drag.by).toFixed(1)} s`}</span> : null}
            </>
          ) : null}
        </div>
      ))}
      <div className="timeline-head" style={{ left: share(Math.min(time, duration)) }} />
    </div>
  );
}
