// The changes the editor makes to motion moments: one added at the player, one turned into another kind, one taken off. The words and numbers of a new
// one are taken from what is said there, for the person to change.

import type { Patch } from './patch.ts';
import { layout, range, segmentAt } from './timeline.ts';
import type { EditDoc, MotionMoment } from './types.ts';
import { MOST_MOTION, MOTION_TEXT } from './validate.ts';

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

/**
 * Adds a moment of `kind` that starts at `t` of the finished video and stays with the words there. It ends with the video's shot, or where the next
 * moment starts, at the latest. Null when there is no room for it there, or the clip has its most already.
 */
export function addMotionPatch(doc: EditDoc, t: number, kind: MotionKind): Patch | null {
  if (Object.keys(doc.motion ?? {}).length >= MOST_MOTION) return null;
  const lay = layout(doc, { frames: false });
  const segment = t >= 0 && t < lay.duration ? segmentAt(lay, t) : undefined;
  if (!segment) return null;
  const others = Object.values(doc.motion ?? {}).flatMap((moment) => range(lay, moment.from, moment.to) ?? []);
  if (others.some((run) => run.start <= t + 1e-6 && t < run.end - 1e-6)) return null;
  const next = Math.min(...others.filter((run) => run.start > t).map((run) => run.start), Infinity);
  const ms = (n: number) => Math.floor(n * 1000 + 1e-6) / 1000;
  const src = ms(segment.in + Math.max(0, t - segment.start));
  const length = ms(Math.min(SECONDS[kind], segment.out - src, next - t));
  if (length < LEAST) return null;
  let n = 1;
  while (doc.motion?.[`m${n}`]) n += 1;
  const anchor = (at: number) => ({ src: at, ...(segment.asset === lay.asset ? {} : { asset: segment.asset }), seg: segment.id });
  const end = ms(src + length);
  return { motion: { [`m${n}`]: { kind, from: anchor(src), to: anchor(end), ...motionFrom(kind, said(doc, src, end, segment.asset, lay.asset)) } } };
}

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
