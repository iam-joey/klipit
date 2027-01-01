// The changes the editor makes to motion moments: one added at the player or over chosen words, one turned into another kind, started or ended earlier or
// later, one or all taken off. The words and numbers of a new one are taken from what is said there, for the person to change.

import type { Patch } from './patch.ts';
import { layout, range, segmentAt, type Layout, type Placed } from './timeline.ts';
import type { Anchor, EditDoc, MotionMoment } from './types.ts';
import { MOST_MOTION, MOTION_SECONDS, MOTION_TEXT } from './validate.ts';

export type MotionKind = MotionMoment['kind'];
type Filled = Omit<MotionMoment, 'kind' | 'from' | 'to'>;

/** How long a moment added by hand is on, and the shortest one worth adding, in seconds. */
const SECONDS: Record<MotionKind, number> = { side_text: 3, count: 3, gauge: 4, quote: 4, pop: 1.6 };
const LEAST = 0.8;

const clean = (text: string) => text.replace(/[\u0000-\u001f\u007f-\u009f\u2028\u2029]+/g, ' ').trim();
/** The first words that fit in `most` characters. */
function fitted(words: string[], most: number): string {
  let out = '';
  for (const word of words) {
    const longer = out ? `${out} ${word}` : word;
    if ([...longer].length > most) break;
    out = longer;
  }
  return out || [...(words[0] ?? '')].slice(0, most).join('');
}

/** The number a word says in figures ("$40,000" is 40000, "75%" is 75), or null. */
export function numberIn(word: string): { value: number; prefix?: MotionMoment['prefix']; suffix?: MotionMoment['suffix'] } | null {
  const found = /^([$€£])?(\d{1,3}(?:,\d{3})+|\d+)(\.\d+)?([%xX+KMB])?[.,!?;:]?$/.exec(word.trim());
  if (!found) return null;
  const value = Number(`${found[2]!.replace(/,/g, '')}${found[3] ?? ''}`);
  if (!(value <= 1e12)) return null;
  const suffix = found[4] === 'X' ? 'x' : found[4];
  return { value, ...(found[1] ? { prefix: found[1] as MotionMoment['prefix'] } : {}), ...(suffix ? { suffix: suffix as MotionMoment['suffix'] } : {}) };
}

/** What a moment of `kind` says when it is made of the words said during it. */
export function motionFrom(kind: MotionKind, said: string[]): Filled {
  const words = said.map(clean).filter(Boolean);
  const bare = words.map((word) => word.replace(/^["'“]+|[.,!?;:"'”]+$/g, '')).filter(Boolean);
  const at = words.findIndex((word) => numberIn(word) !== null);
  const number = at < 0 ? null : numberIn(words[at]!)!;
  if (kind === 'pop') return { emoji: 'fire' };
  if (kind === 'quote') {
    const end = words.findIndex((word) => /[.!?]$/.test(word));
    return { text: fitted(end < 0 ? words : words.slice(0, end + 1), MOTION_TEXT.quote) || 'Your quote' };
  }
  if (kind === 'count') {
    const under = at < 0 ? '' : fitted(bare.slice(at + 1, at + 4), MOTION_TEXT.count);
    return { value: number?.value ?? 100, ...(number?.prefix ? { prefix: number.prefix } : {}), ...(number?.suffix ? { suffix: number.suffix } : {}), ...(under ? { text: under } : {}) };
  }
  if (kind === 'gauge') return { value: number && number.value <= 100 ? number.value : 80 };
  return { text: fitted(bare.slice(0, 3), MOTION_TEXT.side_text) || 'Keyword' };
}

/** The words of the source said from `from` to `to`, as they are written. */
function said(doc: EditDoc, from: number, to: number, asset: string, main: string): string[] {
  return Object.values(doc.captions.words)
    .filter((word) => !word.hidden && (word.asset ?? main) === asset && word.s >= from - 0.05 && word.s < to)
    .sort((a, b) => a.s - b.s)
    .map((word) => word.show ?? word.text);
}

const ms = (n: number) => Math.floor(n * 1000 + 1e-6) / 1000;

/** Where the moments are in the finished video; `but` is left out. */
const runs = (doc: EditDoc, lay: Layout, but?: string) => Object.entries(doc.motion ?? {}).flatMap(([id, moment]) => (id === but ? [] : (range(lay, moment.from, moment.to) ?? [])));

/** The second `src` of a part's source, tied to that part. */
const inPart = (lay: Layout, part: Placed, src: number): Anchor => ({ src, ...(part.asset === lay.asset ? {} : { asset: part.asset }), seg: part.id });

/**
 * A new moment of `kind` from `t` of the finished video, for as long as that kind is usually on and at least until `until`, but not past the shot or into
 * the next moment. `heard` says its words, from the stretch of source it turns out to be over. Null where there is no room, or the clip has its most.
 */
function placed(doc: EditDoc, lay: Layout, t: number, until: number, kind: MotionKind, heard: (from: number, to: number, asset: string) => string[]): Patch | null {
  if (Object.keys(doc.motion ?? {}).length >= MOST_MOTION) return null;
  const segment = t >= 0 && t < lay.duration ? segmentAt(lay, t) : undefined;
  if (!segment) return null;
  const others = runs(doc, lay);
  if (others.some((run) => run.start <= t + 1e-6 && t < run.end - 1e-6)) return null;
  const next = Math.min(...others.filter((run) => run.start > t).map((run) => run.start), Infinity);
  const src = ms(segment.in + Math.max(0, t - segment.start));
  const length = ms(Math.min(Math.max(SECONDS[kind], until - t), MOTION_SECONDS, segment.out - src, next - t));
  if (length < LEAST) return null;
  let n = 1;
  while (doc.motion?.[`m${n}`]) n += 1;
  const end = ms(src + length);
  return { motion: { [`m${n}`]: { kind, from: inPart(lay, segment, src), to: inPart(lay, segment, end), ...motionFrom(kind, heard(src, end, segment.asset)) } } };
}

/**
 * Adds a moment of `kind` that starts at `t` of the finished video and stays with the words there. It ends with the video's shot, or where the next
 * moment starts, at the latest. Null when there is no room for it there, or the clip has its most already.
 */
export function addMotionPatch(doc: EditDoc, t: number, kind: MotionKind): Patch | null {
  const lay = layout(doc, { frames: false });
  return placed(doc, lay, t, t, kind, (from, to, asset) => said(doc, from, to, asset, lay.asset));
}

/**
 * Adds a moment over the chosen words, saying them: a counting number where one of them is a number, a quote for a long run, else a keyword. It starts
 * with the first of them that is in the video. Null when there is no room for it there, or the clip has its most already.
 */
export function wordsMotionPatch(doc: EditDoc, ids: string[]): Patch | null {
  const lay = layout(doc, { frames: false });
  const chosen = ids
    .flatMap((id) => {
      const word = doc.captions.words[id];
      const part = word && lay.segments.find((one) => one.asset === (word.asset ?? lay.asset) && word.s >= one.in - 0.05 && word.s < one.out);
      return word && part ? [{ text: word.show ?? word.text, start: part.start + Math.max(0, word.s - part.in), end: part.start + Math.min(word.e, part.out) - part.in }] : [];
    })
    .sort((a, b) => a.start - b.start);
  if (!chosen.length) return null;
  const heard = chosen.map((word) => word.text);
  const kind: MotionKind = heard.some((word) => numberIn(word) !== null) ? 'count' : heard.length > 5 ? 'quote' : 'side_text';
  return placed(doc, lay, ms(chosen[0]!.start), Math.max(...chosen.map((word) => word.end)), kind, () => heard);
}

/**
 * Starts (`from`) or ends (`to`) the moment `id` `by` seconds later (earlier when negative). It stays at least a short while, at most as long as a moment
 * is drawn, inside the shot that end of it is in, and clear of the other moments. Null when that end cannot move that way.
 */
export function motionNudgePatch(doc: EditDoc, id: string, edge: 'from' | 'to', by: number): Patch | null {
  const moment = doc.motion?.[id];
  const lay = layout(doc, { frames: false });
  const run = moment && range(lay, moment.from, moment.to);
  if (!run) return null;
  // (Drawn no longer than this, so that is where its end is for the person.)
  const end = Math.min(run.end, run.start + MOTION_SECONDS);
  const others = runs(doc, lay, id);
  const part = segmentAt(lay, edge === 'from' ? run.start + 1e-4 : end - 1e-4)!;
  const low = edge === 'from' ? Math.max(part.start, end - MOTION_SECONDS, ...others.filter((one) => one.end <= run.start + 1e-6).map((one) => one.end)) : run.start + LEAST;
  const high = edge === 'from' ? end - LEAST : Math.min(part.end, run.start + MOTION_SECONDS, ...others.filter((one) => one.start >= end - 1e-6).map((one) => one.start));
  const was = edge === 'from' ? run.start : end;
  const now = ms(Math.min(high, Math.max(low, was + by)));
  // (Held at a limit: not moved the other way by it.)
  if (Math.abs(now - was) < 0.002 || (now - was) * by < 0) return null;
  const anchor = inPart(lay, part, ms(part.in + Math.max(0, now - part.start)));
  const [from, to] = edge === 'from' ? [anchor, moment.to] : [moment.from, anchor];
  const [start, stop] = edge === 'from' ? [now, end] : [run.start, now];
  const on = range(lay, from, to);
  // Where the words under it do not say the same stretch (moved parts), it is tied to the seconds of the video.
  const fits = on && Math.abs(on.start - start) < 0.05 && Math.abs(on.end - stop) < 0.05;
  return { motion: { [id]: fits ? { from: replaced(moment.from, from), to: replaced(moment.to, to) } : { from: replaced(moment.from, { t: start }), to: replaced(moment.to, { t: stop }) } } };
}

/** An anchor written over another by a merge patch: what the old one said and the new one does not is taken off. */
const replaced = (old: Anchor, next: Anchor) => ({ ...Object.fromEntries(Object.keys(old).map((key) => [key, null])), ...next });

/** The moment `id` as another kind: over the same words, with its words and number made from what it said, else from what is said there. */
export function motionKindPatch(doc: EditDoc, id: string, kind: MotionKind): Patch | null {
  const moment = doc.motion?.[id];
  if (!moment || moment.kind === kind) return null;
  const lay = layout(doc, { frames: false });
  const run = range(lay, moment.from, moment.to);
  const source = run?.source[0];
  const heard = source ? said(doc, source.start, source.end, lay.asset, lay.asset) : [];
  const own = clean(moment.text ?? '').split(' ').filter(Boolean);
  const made = motionFrom(kind, own.length && kind !== 'count' && kind !== 'gauge' ? own : heard);
  const none = { text: null, sub: null, value: null, prefix: null, suffix: null, emoji: null };
  return { motion: { [id]: { ...none, ...made, kind } } };
}

export const removeMotionPatch = (doc: EditDoc, id: string): Patch | null => (doc.motion?.[id] ? { motion: { [id]: null } } : null);

/** Takes every moment off, and the switch that hid them with them. */
export const removeAllMotionPatch = (doc: EditDoc): Patch | null => {
  const ids = Object.keys(doc.motion ?? {});
  return ids.length ? { motion: Object.fromEntries(ids.map((id) => [id, null])), ...(doc.motionOff ? { motionOff: null } : {}) } : null;
};
