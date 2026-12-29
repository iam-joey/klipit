import { useRef, useState, type PointerEvent } from "react";
import type { FacecamAsk, Rect } from "../../bridge/types";
import { useBridge } from "../../context";
import { Button } from "../../ui";

interface Box {
  x: number;
  y: number;
  w: number;
  h: number;
}

type Drag = { mode: "move" | "draw" | "nw" | "ne" | "sw" | "se"; from: { x: number; y: number }; box: Box };

const MIN = 0.06;
const clamp = (n: number, lo = 0, hi = 1) => Math.max(lo, Math.min(hi, n));

/** Applies one pointer movement of `dx`, `dy` (fractions of the picture) to a drag. */
export function dragged({ mode, from, box }: Drag, to: { x: number; y: number }): Box {
  const [dx, dy] = [to.x - from.x, to.y - from.y];
  if (mode === "move") return { ...box, x: clamp(box.x + dx, 0, 1 - box.w), y: clamp(box.y + dy, 0, 1 - box.h) };
  if (mode === "draw") {
    const [x1, x2] = [Math.min(from.x, to.x), Math.max(from.x, to.x)];
    const [y1, y2] = [Math.min(from.y, to.y), Math.max(from.y, to.y)];
    return { x: x1, y: y1, w: x2 - x1, h: y2 - y1 };
  }
  // A corner moves with the pointer while the opposite corner stays where it is.
  const left = mode.includes("w") ? clamp(box.x + dx, 0, box.x + box.w - MIN) : box.x;
  const right = mode.includes("e") ? clamp(box.x + box.w + dx, box.x + MIN, 1) : box.x + box.w;
  const top = mode.includes("n") ? clamp(box.y + dy, 0, box.y + box.h - MIN) : box.y;
  const bottom = mode.includes("s") ? clamp(box.y + box.h + dy, box.y + MIN, 1) : box.y + box.h;
  return { x: left, y: top, w: right - left, h: bottom - top };
}

const toBox = (rect: Rect, ask: FacecamAsk): Box => ({ x: rect.x / ask.video_width, y: rect.y / ask.video_height, w: rect.width / ask.video_width, h: rect.height / ask.video_height });
const toRect = (box: Box, ask: FacecamAsk): Rect => ({ x: Math.round(box.x * ask.video_width), y: Math.round(box.y * ask.video_height), width: Math.round(box.w * ask.video_width), height: Math.round(box.h * ask.video_height) });

/** One picture from the video with the facecam box on it: confirm it, drag it, draw one, or give up on a camera. */
export function FacecamPicker({ ask, onConfirm, onBlur }: { ask: FacecamAsk; onConfirm: (box: Rect) => void; onBlur: () => void }) {
  const bridge = useBridge();
  const [box, setBox] = useState<Box | null>(ask.box ? toBox(ask.box, ask) : null);
  const frame = useRef<HTMLDivElement>(null);
  const drag = useRef<Drag | null>(null);

  const at = (event: PointerEvent) => {
    const r = frame.current!.getBoundingClientRect();
    return { x: clamp((event.clientX - r.left) / r.width), y: clamp((event.clientY - r.top) / r.height) };
  };
  const begin = (mode: Drag["mode"], event: PointerEvent) => {
    event.stopPropagation();
    const point = at(event);
    drag.current = { mode, from: point, box: box ?? { x: point.x, y: point.y, w: 0, h: 0 } };
    frame.current?.setPointerCapture?.(event.pointerId);
  };
  const move = (event: PointerEvent) => {
    if (drag.current) setBox(dragged(drag.current, at(event)));
  };
  const end = () => {
    // A box drawn too small to be a camera is thrown away.
    setBox((now) => (now && (now.w < MIN || now.h < MIN) ? null : now));
    drag.current = null;
  };

  return (
    <div className="stack">
      {ask.box ? (
        <p>Is this your facecam? Drag the box or its corners if it is not quite right.</p>
      ) : (
        <p>No clean facecam was found. Draw one on the picture by dragging, or use the full frame on a blurred background.</p>
      )}
      <div ref={frame} className="frame" style={{ aspectRatio: `${ask.video_width} / ${ask.video_height}` }} onPointerDown={(e) => begin("draw", e)} onPointerMove={move} onPointerUp={end} data-testid="frame">
        <img src={bridge.assetUrl(ask.frame)} alt="A picture from the video" />
        {box ? (
          <div className="cam-box" data-testid="cam-box" style={{ left: `${box.x * 100}%`, top: `${box.y * 100}%`, width: `${box.w * 100}%`, height: `${box.h * 100}%` }} onPointerDown={(e) => begin("move", e)}>
            {(["nw", "ne", "sw", "se"] as const).map((corner) => (
              <i key={corner} data-corner={corner} onPointerDown={(e) => begin(corner, e)} />
            ))}
          </div>
        ) : null}
      </div>
      <div className="row" style={{ flexWrap: "wrap" }}>
        <Button variant="primary" disabled={!box} onClick={() => box && onConfirm(toRect(box, ask))}>
          {ask.box ? "Confirm" : "Use this box"}
        </Button>
        <Button onClick={onBlur}>
          Use full frame on blur
        </Button>
      </div>
    </div>
  );
}
