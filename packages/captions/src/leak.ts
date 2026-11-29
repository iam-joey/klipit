// The light leak: a warm orange flare that washes in from one side of the frame over a cut and fades away in a third of a second (the study's leaks are a few frames). It goes over the cuts of the
// clip that the picture jumps at (a stretch cut out, another speaker, a push in on the face), and, when the clip has no cut at all, once at the start.
// It is drawn on the picture the captions are drawn on, so the preview and the export run the same code.

import type { Canvas2D } from './canvas.ts';
import type { ClipFile } from './clipfile.ts';
import { clamp, easeOutCubic, smoothstep } from './ease.ts';
import type { Timeline } from './timeline.ts';

/** How long the flare lasts, and how much of that it takes to come in (it is brightest at the cut), in seconds. */
export const LEAK_SECONDS = 0.32;
export const LEAK_LEAD = 0.07;
/** The most flares a clip gets, and the least time between two: a clip that flares all the time looks cheap. */
const MOST = 3;
const APART = 4;
/** How far the picture must move across the frame between two parts of the clip for it to count as a cut (a share of the picture's width), and how much its zoom must change. */
export const JUMP = 0.2;
const ZOOM_STEP = 0.05;
/** A cut this close to the start or the end of the clip is no cut. */
export const EDGE = 0.4;
/** How bright it gets at the most (opacity of the orange). */
const PEAK = 0.85;

const zoomAt = (zooms: ClipFile['zooms'], source: number): number => (zooms ?? []).reduce((zoom, entry) => (entry.at <= source + 1e-6 ? entry.zoom : zoom), 1);

/** Where the clip's cuts are, as seconds of the clip, in order: where a kept stretch of the video begins after a cut, and where the picture of the next part is another one. */
function cutsOf(clip: ClipFile, time: Timeline): number[] {
  const found = time.spans.slice(1).map((span) => span.start);
  for (const [index, part] of clip.parts.entries()) {
    if (index === 0) continue;
    const before = clip.parts[index - 1]!;
    const [from, to] = [before.crop?.picture, part.crop?.picture];
    const moved = from && to ? Math.abs(to.x - from.x) >= JUMP * to.width : false;
    const zoomed = Math.abs(zoomAt(clip.zooms, part.start) - zoomAt(clip.zooms, part.start - 0.05)) >= ZOOM_STEP;
    if (before.layout !== part.layout || moved || zoomed) found.push(time.outTime(part.start));
  }
  // (The join of a best moment and the clip is a plain cut, not one the picture jumps at.)
  const join = clip.lead;
  return found.filter((at) => at > EDGE && at < time.duration - EDGE && (join === undefined || Math.abs(at - join) > 1e-6)).sort((a, b) => a - b);
}

/** Where the flares start, as seconds of the clip: a little before each cut that is far enough from the last one, the first few; a clip with no cut, one at its start. */
export function leakStarts(clip: ClipFile, time: Timeline): number[] {
  const cuts: number[] = [];
  for (const at of cutsOf(clip, time)) if (cuts.length < MOST && (cuts.length === 0 || at - cuts[cuts.length - 1]! >= APART)) cuts.push(at);
  return cuts.length === 0 ? [0] : cuts.map((at) => Math.max(0, at - LEAK_LEAD));
}

/** How bright the flare is `after` seconds since it began, from 0 to 1: in quickly, then away slowly. */
export const leakLevel = (after: number): number => (after < 0 || after >= LEAK_SECONDS ? 0 : after < LEAK_LEAD ? easeOutCubic(after / LEAK_LEAD) : 1 - smoothstep((after - LEAK_LEAD) / (LEAK_SECONDS - LEAK_LEAD)));

/** Draws one flare on a frame of `width` x `height`: a glow on one side (the other side for the next flare), drifting toward the middle as it fades. */
export function drawLeak(ctx: Canvas2D, width: number, height: number, after: number, side: 0 | 1): void {
  const level = leakLevel(after) * PEAK;
  if (level <= 0.005) return;
  const drift = clamp(after / LEAK_SECONDS) * 0.22;
  const x = (side === 0 ? 0.1 + drift : 0.9 - drift) * width;
  const y = height * 0.4;
  const reach = Math.max(width, height * 0.62);
  ctx.save();
  const glow = ctx.createRadialGradient(x, y, 0, x, y, reach);
  glow.addColorStop(0, `rgba(255,168,60,${(level * 0.95).toFixed(3)})`);
  glow.addColorStop(0.16, `rgba(255,140,40,${(level * 0.9).toFixed(3)})`);
  glow.addColorStop(0.5, `rgba(255,82,22,${(level * 0.42).toFixed(3)})`);
  glow.addColorStop(1, 'rgba(255,70,20,0)');
  ctx.fillStyle = glow;
  ctx.beginPath();
  ctx.rect(0, 0, width, height);
  ctx.fill();
  // A faint warm cast over everything, so that the whole picture feels the light.
  ctx.fillStyle = `rgba(255,140,50,${(level * 0.12).toFixed(3)})`;
  ctx.beginPath();
  ctx.rect(0, 0, width, height);
  ctx.fill();
  ctx.restore();
}
