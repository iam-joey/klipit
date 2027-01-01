// The colour look: tiles that show the clip's own picture in each look (drawn with the preview's approximation of the export's looks), how strong it is,
// and whether it is over the whole video or a part of it.

import { useCallback, useEffect, useRef, useState } from "react";
import type { EditDoc, Patch } from "@editdoc/index.ts";
import { Button } from "../../ui";
import { LEAST_STRETCH, LOOK_CHOICES, lookLabel, lookStretches, setLookStrength, setStretchLook, setWholeLook } from "./looks";
import { clock } from "./model";

/** How long a stretch is when the person has not said, in seconds. */
const USUAL_STRETCH = 5;
/** The pictures are taken again after this long, in ms: the first may be from before the preview's video was drawn. */
const LATER = [1200, 4000];
/** How long until a picture that could not be had is asked for again, in ms. */
const AGAIN = 500;
const TILE_WIDTH = 120;

type Draw = (into: HTMLCanvasElement) => boolean;

/** One tile's picture; a plain moving shade until the preview has one to give. (The corners are rounded by what is around it: the filter would draw on
 * transparent ones.) */
function Thumb({ name, draw, stamp, height }: { name: string | null; draw: Draw; stamp: string; height: number }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const [drawn, setDrawn] = useState(false);
  useEffect(() => {
    let timer: number | undefined;
    const take = () => {
      if (canvas.current && draw(canvas.current)) setDrawn(true);
      else timer = window.setTimeout(take, AGAIN);
    };
    take();
    return () => window.clearTimeout(timer);
  }, [draw, stamp]);
  return (
    <span className={drawn ? "look-frame" : "look-frame skeleton"}>
      <canvas ref={canvas} className="look-picture" width={TILE_WIDTH} height={height} style={name ? { filter: `url(#studio-look-${name})` } : undefined} aria-hidden />
    </span>
  );
}

/** The strength, changed when the slider is let go of, not at every step of a drag. */
function Strength({ value, onSet }: { value: number; onSet: (value: number) => void }) {
  const [moved, setMoved] = useState<number | null>(null);
  useEffect(() => setMoved(null), [value]);
  const commit = () => {
    if (moved !== null && moved !== value) onSet(moved);
  };
  const shown = moved ?? value;
  return (
    <label className="labelled">
      <span>Strength: {shown}%</span>
      <input type="range" aria-label="Strength of the colour look" min={5} max={100} step={5} value={shown} onChange={(event) => setMoved(Number(event.target.value))} onPointerUp={commit} onTouchEnd={commit} onKeyUp={commit} onBlur={commit} />
    </label>
  );
}

export function LookBox({
  doc,
  time,
  length,
  still,
  onChange,
  onSeek,
}: {
  doc: EditDoc;
  /** Where the player is, and how long the video is, in seconds. */
  time: number;
  length: number;
  /** Draws the preview's picture, without its look, into a tile. */
  still: Draw;
  onChange: (label: string, make: (now: EditDoc) => Patch | null) => void;
  onSeek: (t: number) => void;
}) {
  const stretches = lookStretches(doc);
  const [chosen, setChosen] = useState<boolean | null>(null);
  /** On a part of the video, not all of it. */
  const parted = chosen ?? (!doc.look && stretches.length > 0);
  const [range, setRange] = useState<{ from: number; to: number } | null>(null);
  const [tries, setTries] = useState(0);
  useEffect(() => {
    const timers = LATER.map((ms, n) => window.setTimeout(() => setTries(n + 1), ms));
    return () => timers.forEach(clearTimeout);
  }, []);
  // The picture follows the player, two seconds at a time, and every change.
  const stamp = `${Math.floor(time / 2)} ${doc.rev} ${tries}`;
  const draw = useCallback((into: HTMLCanvasElement) => still(into), [still]);

  const usual = (at: number) => {
    const from = Math.max(0, Math.min(at, length - LEAST_STRETCH));
    return { from, to: Math.min(length, from + USUAL_STRETCH) };
  };
  // (A cut may have made the video shorter than the stretch that was chosen.)
  const { from, to } = range && range.to <= length + 0.01 ? range : usual(range?.from ?? time);
  const under = stretches.filter((one) => one.start < to - 0.01 && one.end > from + 0.01)[0];
  const name = parted ? (under?.name ?? (doc.look ? undefined : null)) : (doc.look?.name ?? (stretches.length ? undefined : null));
  const strength = parted ? under?.strength : doc.look && (doc.look.strength ?? 1);
  const height = Math.round((TILE_WIDTH * doc.canvas.height) / doc.canvas.width);

  const pick = (next: string | null) => {
    if (!parted) return onChange("Colour look", (now) => setWholeLook(now, next));
    setRange({ from, to });
    onChange("Colour look", (now) => setStretchLook(now, from, to, next));
  };

  return (
    <div className="stack">
      <h2>Colour look</h2>
      <p className="muted small">A colour tone over your picture. Tap one to try it; Undo takes it back.</p>
      <div className="row look-where" role="group" aria-label="Where the colour look goes">
        <Button aria-pressed={!parted} onClick={() => setChosen(false)}>
          Whole video
        </Button>
        <Button
          aria-pressed={parted}
          onClick={() => {
            setChosen(true);
            if (!parted) setRange(usual(time));
          }}
        >
          Part of the video
        </Button>
      </div>
      {parted ? (
        <>
          <p className="small">
            From {clock(from)} to {clock(to)}. Move the player, then set where the look starts and ends.
          </p>
          <div className="row">
            <Button onClick={() => setRange({ from: Math.max(0, Math.min(time, length - LEAST_STRETCH)), to: time + LEAST_STRETCH > to ? usual(time).to : to })}>Start look here</Button>
            <Button onClick={() => setRange({ from: time - LEAST_STRETCH < from ? Math.max(0, time - USUAL_STRETCH) : from, to: Math.max(LEAST_STRETCH, Math.min(time, length)) })}>End look here</Button>
          </div>
          {doc.look ? <p className="muted small">Choosing one here takes the look off the rest of the video.</p> : null}
        </>
      ) : stretches.length ? (
        <p className="muted small">Choosing one here replaces the looks on parts of the video.</p>
      ) : null}
      <div className="look-grid" role="group" aria-label="Colour looks">
        {[[null, "None"] as const, ...LOOK_CHOICES].map(([value, label]) => (
          <button key={value ?? "none"} type="button" className="look-tile" aria-pressed={name === value} onClick={() => pick(value)}>
            <Thumb name={value} draw={draw} stamp={stamp} height={height} />
            <span>{label}</span>
          </button>
        ))}
      </div>
      {name && strength !== undefined ? <Strength key={parted ? under!.id : "whole"} value={Math.round(strength * 100)} onSet={(value) => onChange("Look strength", (now) => setLookStrength(now, parted ? under!.id : null, value / 100))} /> : null}
      {stretches.length ? (
        <ul className="look-list" aria-label="Looks on parts of the video">
          {stretches.map((one) => (
            <li key={one.id} className="row spread">
              <Button
                variant="plain"
                onClick={() => {
                  setChosen(true);
                  setRange({ from: one.start, to: one.end });
                  onSeek(one.start);
                }}
              >
                {clock(one.start)} to {clock(one.end)}: {lookLabel(one.name)}
              </Button>
              <Button aria-label={`Remove ${lookLabel(one.name)} from ${clock(one.start)}`} onClick={() => onChange("Take a colour look off", () => ({ effects: { [one.id]: null } }))}>
                Remove
              </Button>
            </li>
          ))}
        </ul>
      ) : null}
    </div>
  );
}
