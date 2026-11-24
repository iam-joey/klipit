// The clip runs on its own clock: the kept parts of the source laid end to end, from 0.

import type { ClipFile, ClipWord } from './clipfile.ts';

export interface Timeline {
  /** Seconds of the clip. */
  duration: number;
  /** Source seconds to clip seconds. A moment that was cut out lands where the cut closes. */
  outTime(source: number): number;
  /** The kept part a source moment is in, or -1 when it was cut out. */
  spanAt(source: number): number;
  /**
   * Where a stretch of the source is on the clip's clock, as far as it is kept: an end inside a cut is where the picture before the cut ends, and a start
   * inside a cut is where the picture after it starts. Null when the stretch was cut out, or a cut left less of it than `SHORTEST_KEPT` (the rule of the
   * engine's `Timeline::clip_span`, which the effects list and the render follow).
   */
  keptSpan(start: number, end: number): { start: number; end: number } | null;
  /** Where each kept part starts and ends on the clip's clock. */
  spans: { start: number; end: number }[];
}

/** The least that must be left of a stretch that a cut ran into for it to stay, and how far a stretch may be off a kept part's edge before it counts as cut into. */
const SHORTEST_KEPT = 0.3;
const EDGE = 0.05;

export function timeline(kept: ClipFile['kept']): Timeline {
  const spans: { start: number; end: number }[] = [];
  let offset = 0;
  for (const { start, end } of kept) {
    spans.push({ start: offset, end: offset + end - start });
    offset += end - start;
  }
  return {
    duration: offset,
    spans,
    outTime(source) {
      for (const [index, { start, end }] of kept.entries()) {
        if (source <= start) return spans[index]!.start;
        if (source <= end) return spans[index]!.start + source - start;
      }
      return offset;
    },
    spanAt(source) {
      return kept.findIndex(({ start, end }) => source >= start && source < end);
    },
    keptSpan(start, end) {
      let first: { at: number; source: number } | null = null;
      let last: { at: number; source: number } | null = null;
      for (const [index, span] of kept.entries()) {
        const from = Math.max(start, span.start);
        const to = Math.min(end, span.end);
        if (from >= to) continue;
        first ??= { at: spans[index]!.start + from - span.start, source: from };
        last = { at: spans[index]!.start + to - span.start, source: to };
      }
      if (!first || !last) return null;
      const cutInto = first.source > start + EDGE || last.source < end - EDGE;
      return cutInto && last.at - first.at < SHORTEST_KEPT ? null : { start: first.at, end: last.at };
    },
  };
}

/** A word as it is captioned: its text, when it is said on the clip's clock, who says it and where it falls. */
export interface CaptionWord {
  text: string;
  start: number;
  end: number;
  speaker: string | null;
  /** The part of the clip (its layout) and the kept part of the source the word is in. */
  part: number;
  span: number;
}

/** A word may begin a hair before the kept part it belongs to. */
const EARLY = 0.02;
/** A part that begins a hair after a word's start is already on screen. */
const PART_LEAD = 0.05;

/** What the caption says for a word: what a person changed it to, else the word; `null` when left out. */
export function captionText(word: ClipWord): string | null {
  if (word.fix?.change === 'text') return word.fix.text;
  if (word.fix?.change === 'removed') return null;
  return word.text;
}

/** The words that stay in the clip, with their captions, on the clip's clock. */
export function captionWords(clip: ClipFile): CaptionWord[] {
  const out: CaptionWord[] = [];
  let offset = 0;
  for (const [span, { start: from, end: to }] of clip.kept.entries()) {
    for (const word of clip.words) {
      const text = captionText(word);
      if (text === null || text === '' || word.start < from - EARLY || word.start >= to) continue;
      const part = partAt(clip, word.start + PART_LEAD);
      out.push({
        text,
        start: Math.max(0, word.start - from) + offset,
        end: Math.min(word.end, to) - from + offset,
        speaker: clip.parts[part]?.speaker ?? null,
        part,
        span,
      });
    }
    offset += to - from;
  }
  return out;
}

/** The index of the part that holds at a source moment. */
export function partAt(clip: ClipFile, source: number): number {
  let found = 0;
  for (const [index, part] of clip.parts.entries()) if (part.start <= source) found = index;
  return found;
}
