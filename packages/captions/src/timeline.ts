// The clip runs on its own clock: the kept parts of the source laid end to end, from 0, in the order the clip file lists them. That need not be their
// order in the source (a moment may have been moved), so nothing here reads "earlier in the list" as "earlier in the video". Parts never overlap.

import type { ClipFile, ClipWord } from './clipfile.ts';

export interface Timeline {
  /** Seconds of the clip. */
  duration: number;
  /** Source seconds to clip seconds. A moment that was cut out lands where the kept moment that follows it in the source plays. */
  outTime(source: number): number;
  /** The kept part a source moment is in, or -1 when it was cut out. */
  spanAt(source: number): number;
  /**
   * The first unbroken run of a stretch of the source on the clip's clock: `start` and `end` there, and `from`, the source moment that plays at `start`.
   * `whole` says that both ends of the stretch are in the run. Null when the stretch was cut out. A stretch split over parts that moved apart plays as
   * several runs; only the first is given (the rule of the engine's `Timeline::clip_span`).
   */
  run(start: number, end: number): { start: number; end: number; from: number; whole: boolean } | null;
  /**
   * Where a stretch of the source is on the clip's clock, as far as it is kept (`run`): an end inside a cut is where the picture before the cut ends,
   * and a start inside a cut is where the picture after it starts. Null when the stretch was cut out, or a cut left less of it than `SHORTEST_KEPT`
   * (the rule of the engine's `Timeline::clip_span`, which the effects list and the render follow).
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
  const run: Timeline['run'] = (start, end) => {
    let found = null as { start: number; end: number; from: number } | null;
    let [hasStart, hasEnd] = [false, false];
    for (const [index, span] of kept.entries()) {
      const from = Math.max(start, span.start);
      const to = Math.min(end, span.end);
      if (from >= to) continue;
      const at = spans[index]!.start + from - span.start;
      if (found && at > found.end + EDGE) break;
      found = { start: found?.start ?? at, end: at + to - from, from: found?.from ?? from };
      hasStart ||= from <= start + EDGE;
      hasEnd ||= to >= end - EDGE;
    }
    return found && { ...found, whole: hasStart && hasEnd };
  };
  return {
    duration: offset,
    spans,
    outTime(source) {
      // The part the moment is in (a part's last moment counts when no other part begins with it).
      let inside = kept.findIndex(({ start, end }) => source >= start && source < end);
      if (inside < 0) inside = kept.findIndex(({ end }) => source === end);
      if (inside >= 0) return spans[inside]!.start + source - kept[inside]!.start;
      // Cut out: where the next kept moment of the source plays, or after all of them where the last one ends.
      let [after, before] = [-1, -1];
      for (const [index, { start, end }] of kept.entries()) {
        if (start > source && (after < 0 || start < kept[after]!.start)) after = index;
        if (end < source && (before < 0 || end > kept[before]!.end)) before = index;
      }
      return after >= 0 ? spans[after]!.start : before >= 0 ? spans[before]!.end : 0;
    },
    spanAt(source) {
      return kept.findIndex(({ start, end }) => source >= start && source < end);
    },
    run,
    keptSpan(start, end) {
      const found = run(start, end);
      if (!found || (!found.whole && found.end - found.start < SHORTEST_KEPT)) return null;
      return { start: found.start, end: found.end };
    },
  };
}

/** A stretch of the clip's clock that one part (layout) of the clip is on screen for. */
export interface PartRun {
  part: number;
  start: number;
  end: number;
}

/**
 * The parts as they play, in the order of the clip's clock. A part holds from its source moment to the next part's, so one whose moments were moved
 * apart plays more than once, and one that was cut out altogether not at all.
 */
export function partRuns(clip: ClipFile, time: Timeline): PartRun[] {
  const runs: PartRun[] = [];
  for (const [index, { start: from, end: to }] of clip.kept.entries()) {
    const edges = [from, ...clip.parts.map((part) => part.start).filter((at) => at > from && at < to), to];
    const at = (source: number) => (source === from ? time.spans[index]!.start : source === to ? (time.spans[index + 1]?.start ?? time.duration) : time.spans[index]!.start + source - from);
    for (let edge = 0; edge + 1 < edges.length; edge++) {
      const part = partAt(clip, edges[edge]!);
      const last = runs[runs.length - 1];
      if (last && last.part === part) last.end = at(edges[edge + 1]!);
      else runs.push({ part, start: at(edges[edge]!), end: at(edges[edge + 1]!) });
    }
  }
  return runs;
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
      // A word that begins a hair before this part but inside another one belongs to that one only.
      if (word.start < from && clip.kept.some((other) => word.start >= other.start && word.start < other.end)) continue;
      // (Never a part that begins after this kept part ends: what follows on the clip's clock need not be what follows in the source.)
      const part = partAt(clip, Math.min(word.start + PART_LEAD, to - 1e-6));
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
