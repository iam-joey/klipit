// The clip runs on its own clock: the kept parts of the source laid end to end, from 0.

import type { ClipFile, ClipWord } from './clipfile.ts';

export interface Timeline {
  /** Seconds of the clip. */
  duration: number;
  /** Source seconds to clip seconds. A moment that was cut out lands where the cut closes. */
  outTime(source: number): number;
  /** The kept part a source moment is in, or -1 when it was cut out. */
  spanAt(source: number): number;
  /** Where each kept part starts and ends on the clip's clock. */
  spans: { start: number; end: number }[];
}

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
