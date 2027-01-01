// The one rule for where everything is in time. The finished video is the segments laid end to end in `video.order`; everything else is placed by an
// anchor. A stretch of the source shows as its first unbroken run on the output, the rule of the captions library and of the engine.

import type { Anchor, EditDoc, Segment } from './types.ts';

export interface Placed extends Segment {
  id: string;
  /** Seconds of the finished video. */
  start: number;
  end: number;
}

export interface Layout {
  segments: Placed[];
  duration: number;
  /** The asset the video is cut from. */
  asset: string;
}

export interface Span {
  start: number;
  end: number;
}

/** Two pieces this close on the output clock are one run (the engine's `EDGE`). */
const EDGE = 0.05;

/**
 * The segments on the output clock. With `frames` (what the editor shows), each ends on a whole frame, counted as the export counts them; without, on the
 * exact seconds, which is what the clip file and the engine's own clock use.
 */
export function layout(doc: EditDoc, { frames = true }: { frames?: boolean } = {}): Layout {
  const fps = doc.canvas.fps;
  let clock = 0;
  let at = 0;
  const segments: Placed[] = [];
  for (const id of doc.video.order) {
    const segment = doc.video.segments[id];
    if (!segment) continue;
    clock += segment.out - segment.in;
    const end = frames ? Math.round(clock * fps) / fps : clock;
    segments.push({ ...segment, id, start: at, end });
    at = end;
  }
  return { segments, duration: at, asset: segments[0]?.asset ?? 'main' };
}

export const segmentAt = ({ segments }: Layout, t: number): Placed | undefined => segments.find((s) => t < s.end - 1e-6) ?? segments.at(-1);

export interface Run extends Span {
  /** The stretches of the source that play in it, in order. */
  source: Span[];
}

/** Where the source stretch `from` to `to` shows: the first unbroken run of it (the hint `seg` picks another). Null when it was all cut out. */
export function sourceRun(lay: Layout, asset: string, from: number, to: number, seg?: string): Run | null {
  const runs: (Run & { ids: string[] })[] = [];
  for (const s of lay.segments) {
    const a = Math.max(from, s.in);
    const b = Math.min(to, s.out);
    // (A single moment may be a segment's first or last; a stretch must have some of itself in it.)
    if (s.asset !== asset || a > b || (a === b && from !== to)) continue;
    const piece = { start: s.start + a - s.in, end: Math.min(s.end, s.start + b - s.in) };
    const last = runs.at(-1);
    if (last && piece.start - last.end <= EDGE) {
      last.end = piece.end;
      last.source.push({ start: a, end: b });
      last.ids.push(s.id);
    } else runs.push({ ...piece, source: [{ start: a, end: b }], ids: [s.id] });
  }
  const found = runs.find((run) => seg !== undefined && run.ids.includes(seg)) ?? runs[0];
  return found ? { start: found.start, end: found.end, source: found.source } : null;
}

/** The stretches of the source that play from `start` to `end` of the finished video, in the order they play. */
export function sourcePieces(lay: Layout, start: number, end: number): Span[] {
  return lay.segments.flatMap((s) => {
    const a = Math.max(start, s.start);
    const b = Math.min(end, s.end);
    return b - a > 1e-3 ? [{ start: s.in + a - s.start, end: Math.min(s.out, s.in + b - s.start) }] : [];
  });
}

/** One anchor on the output clock; null when its moment was cut out. */
export function at(lay: Layout, anchor: Anchor): number | null {
  if ('t' in anchor) return Math.min(anchor.t, lay.duration);
  if ('end' in anchor) return Math.max(0, lay.duration - anchor.end);
  return sourceRun(lay, anchor.asset ?? lay.asset, anchor.src, anchor.src, anchor.seg)?.start ?? null;
}

/** An item from one anchor to another: where it is on the output and which of the source plays under it; null when nothing of it is left. */
export function range(lay: Layout, from: Anchor, to: Anchor): Run | null {
  if ('src' in from && 'src' in to && (from.asset ?? lay.asset) === (to.asset ?? lay.asset)) {
    return to.src > from.src ? sourceRun(lay, from.asset ?? lay.asset, from.src, to.src, from.seg) : null;
  }
  const start = at(lay, from);
  const end = at(lay, to);
  return start === null || end === null || end <= start ? null : { start, end, source: sourcePieces(lay, start, end) };
}

/** The anchor that pins output time `t` to the picture under it. */
export function anchorAt(lay: Layout, t: number): Anchor {
  const s = segmentAt(lay, t);
  if (!s) return { t };
  const src = Math.round((s.in + Math.min(Math.max(t - s.start, 0), s.end - s.start)) * 1000) / 1000;
  const twice = lay.segments.some((other) => other.id !== s.id && other.asset === s.asset && src >= other.in && src <= other.out);
  return { src, ...(s.asset === lay.asset ? {} : { asset: s.asset }), ...(twice ? { seg: s.id } : {}) };
}

const worked = new WeakMap<Layout, (t: number) => number>();

/** How much of the kept source lies before a moment of it. Worked out once for a layout: a long document asks thousands of times. */
function covered(lay: Layout): (t: number) => number {
  let found = worked.get(lay);
  if (found) return found;
  const kept = lay.segments.filter((s) => s.asset === lay.asset).sort((a, b) => a.in - b.in);
  const sums = [0];
  for (const s of kept) sums.push(sums.at(-1)! + s.out - s.in);
  found = (t) => {
    // The number of kept stretches that have begun by `t`.
    let [low, high] = [0, kept.length];
    while (low < high) {
      const middle = (low + high) >> 1;
      if (kept[middle]!.in <= t) low = middle + 1;
      else high = middle;
    }
    const last = kept[low - 1];
    return last ? sums[low - 1]! + Math.min(t, last.out) - last.in : 0;
  };
  worked.set(lay, found);
  return found;
}

/**
 * The stretches of the source that say the same as `pieces` (which play one after the other): the one from the first moment of the source in them to the
 * last, when nothing else that is kept lies in it, else one for each run of pieces that go forward in the source with nothing kept between them.
 */
export function sourceSpans(lay: Layout, pieces: Span[]): Span[] {
  if (pieces.length === 0) return [];
  const before = covered(lay);
  // How much kept source lies from `from` to `to`.
  const keptIn = (from: number, to: number) => Math.max(0, before(to) - before(from));
  const hull = { start: Math.min(...pieces.map((p) => p.start)), end: Math.max(...pieces.map((p) => p.end)) };
  if (keptIn(hull.start, hull.end) - pieces.reduce((sum, p) => sum + p.end - p.start, 0) < 1e-3) return [hull];
  const spans: Span[] = [];
  for (const piece of pieces) {
    const last = spans.at(-1);
    if (last && piece.start >= last.end - 1e-6 && keptIn(last.end, piece.start) < 1e-3) last.end = piece.end;
    else spans.push({ ...piece });
  }
  return spans;
}

/**
 * The stretches of the source an overlay lies over, one for each file the export reads: as `sourceSpans` when the video plays in the source's order, and
 * part by part when segments were moved (each then carries on in the asset where the one before stopped).
 */
export function overlaySpans(lay: Layout, run: Run): Span[] {
  const ordered = lay.segments.every((segment, i) => i === 0 || segment.in >= lay.segments[i - 1]!.out - 1e-6);
  return ordered ? sourceSpans(lay, run.source) : run.source;
}

/** A zoom's scale `seconds` after its start: the same formulas the export must use. */
export function zoomScale(keys: { at: number; scale: number; ease?: string }[], seconds: number): number {
  let previous = keys[0]!;
  for (const key of keys) {
    if (seconds < key.at) {
      if (key === previous || key.ease === 'hold') return previous.scale;
      const x = Math.min(1, Math.max(0, (seconds - previous.at) / (key.at - previous.at)));
      const e = key.ease === 'in' ? x ** 3 : key.ease === 'out' ? 1 - (1 - x) ** 3 : key.ease === 'smooth' ? x * x * (3 - 2 * x) : x;
      return previous.scale + (key.scale - previous.scale) * e;
    }
    previous = key;
  }
  return previous.scale;
}
