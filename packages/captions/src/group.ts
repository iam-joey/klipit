// Which words are on screen together, and for how long.

import type { CaptionWord } from './timeline.ts';
import type { CaptionStyle } from './styles.ts';

export interface Group {
  words: CaptionWord[];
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

/**
 * Cuts the words into groups. A group ends when it holds as many words or characters as the style
 * allows, after punctuation, at a pause, when the speaker changes, and where the picture changes:
 * at a new part of the clip (a camera cut or a new crop) or a jump cut.
 * `bounds` gives where each part of the clip and each kept part begin and end on the clip's clock,
 * so a group never stays on screen past one.
 */
export function groupWords(
  words: CaptionWord[],
  style: Pick<CaptionStyle, 'words' | 'chars' | 'pause'>,
  bounds: { parts: { start: number; end: number }[]; spans: { start: number; end: number }[] },
  snap: (seconds: number) => number,
): Group[] {
  const runs: CaptionWord[][] = [];
  let current: CaptionWord[] = [];
  for (const word of words) {
    const last = current[current.length - 1];
    if (last) {
      const chars = current.reduce((sum, one) => sum + one.text.length + 1, 0) + word.text.length;
      const ends = BREAKS_AFTER.includes(last.text.slice(-1));
      if (current.length >= style.words || chars > style.chars || word.start - last.end > style.pause || ends || word.speaker !== last.speaker || word.part !== last.part || word.span !== last.span) {
        runs.push(current);
        current = [];
      }
    }
    current.push(word);
  }
  if (current.length) runs.push(current);

  return runs.map((run, index) => {
    const first = run[0]!;
    const part = bounds.parts[first.part]!;
    const span = bounds.spans[first.span]!;
    const start = Math.max(0, first.start - LEAD, part.start, span.start);
    let end = run[run.length - 1]!.end + LINGER;
    const next = runs[index + 1];
    if (next) end = Math.min(end, Math.max(next[0]!.start - LEAD, start + SHORTEST));
    end = Math.min(end, part.end, span.end);
    return { words: run, start: snap(start), end: snap(end), part: first.part, span: first.span, speaker: first.speaker };
  });
}
