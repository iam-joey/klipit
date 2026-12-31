// Which words are on screen together, and for how long.

import type { CaptionWord, PartRun } from './timeline.ts';
import type { CaptionStyle } from './styles.ts';

export interface Group {
  words: CaptionWord[];
  /** The word the group is for: a phrase is for its first word, a window of a word-by-word caption for the word being said. */
  at: CaptionWord;
  /** On screen from `start` to `end`, seconds of the clip. */
  start: number;
  end: number;
  /** The part of the clip and kept part of the source the group is in. */
  part: number;
  span: number;
  speaker: string | null;
}

/** A group ends after a word that ends like this. */
const BREAKS_AFTER = '.?!,';
/** A group appears just before its first word and stays a little after its last. */
const LEAD = 0.04;
const LINGER = 0.4;
const SHORTEST = 0.2;

/** What a group is made from, before its times are worked out: its words, and the first and last of those it is on screen for. */
interface Draft {
  words: CaptionWord[];
  from: CaptionWord;
  to: CaptionWord;
}

/**
 * Cuts the words into groups. A group ends when it holds as many words or characters as the style
 * allows, after punctuation, at a pause, when the speaker changes, and where the picture changes:
 * at a new part of the clip (a camera cut or a new crop) or a jump cut.
 * `bounds` gives where the parts of the clip play (`partRuns`) and where each kept part begins and ends on the clip's clock,
 * so a group never stays on screen past one.
 *
 * With the style's `mode` set to `word` a sentence is not cut into groups: each word has a group of its own, of that word and the ones
 * before it up to the style's `words`, which is on screen until the next word is said, so that what is on screen swaps with each word and
 * two groups are never on screen together.
 */
export function groupWords(
  words: CaptionWord[],
  style: Pick<CaptionStyle, 'words' | 'chars' | 'pause' | 'mode'>,
  bounds: { parts: PartRun[]; spans: { start: number; end: number }[] },
  snap: (seconds: number) => number,
): Group[] {
  const byWord = style.mode === 'word';
  const runs: CaptionWord[][] = [];
  let current: CaptionWord[] = [];
  for (const word of words) {
    const last = current[current.length - 1];
    if (last) {
      const chars = current.reduce((sum, one) => sum + one.text.length + 1, 0) + word.text.length;
      const ends = BREAKS_AFTER.includes(last.text.slice(-1));
      const full = !byWord && (current.length >= style.words || chars > style.chars);
      if (full || word.start - last.end > style.pause || ends || word.speaker !== last.speaker || word.part !== last.part || word.span !== last.span) {
        runs.push(current);
        current = [];
      }
    }
    current.push(word);
  }
  if (current.length) runs.push(current);

  const drafts: Draft[] = byWord
    ? runs.flatMap((run) => run.map((word, index): Draft => ({ words: run.slice(Math.max(0, index - style.words + 1), index + 1), from: word, to: word })))
    : runs.map((run) => ({ words: run, from: run[0]!, to: run[run.length - 1]! }));

  return drafts.map((draft, index) => {
    const { from, to } = draft;
    const span = bounds.spans[from.span]!;
    // The run of the word's part that is on when the word is said (a part whose moments were moved apart has several).
    const part = bounds.parts.find((run) => run.part === from.part && run.end > from.start) ?? span;
    const start = Math.max(0, from.start - LEAD, part.start, span.start);
    let end = to.end + LINGER;
    const next = drafts[index + 1];
    if (next) end = Math.min(end, Math.max(next.from.start - LEAD, byWord ? start : start + SHORTEST));
    end = Math.min(end, part.end, span.end);
    return { words: draft.words, at: from, start: snap(start), end: snap(end), part: from.part, span: from.span, speaker: from.speaker };
  });
}
