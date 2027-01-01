// How words are set large, for the cover, the thumbnails and the hook's words: which one is the key word, and how lines are broken. No files and no canvas
// here, so that the window can use it too.

/** Words that are never the key word: small ones, fillers and the big but empty ones (everyone, something, actually). */
const STOP = new Set(
  `ABOUT ACTUALLY ALWAYS ANOTHER ANYBODY ANYTHING ANYWAY AFTER ALREADY BASICALLY BECAUSE BEFORE BETWEEN COULD EVERYBODY EVERYONE EVERYTHING FROM GONNA
  HONESTLY JUST KIND LITERALLY MAYBE NEVER NOBODY NOTHING OTHER PEOPLE PROBABLY REALLY SHOULD SOMEBODY SOMEONE SOMETHING STILL STUFF TELLS THEIR THERE THESE
  THING THINGS THOSE THROUGH WANT WHENEVER WHERE WHICH WHILE WITH WITHOUT WOULD YOURSELF YOUR THEY THAT THIS WHAT WHEN`.split(/\s+/),
);

export const plain = (word: string): string => word.replace(/^[.,!?:;"'“”‘’()-]+|[.,!?:;"'“”‘’()-]+$/g, '');

/** The key word of a hook: the longest word that is not a stop word and not a contraction; the last word when there is none. */
export function keyWord(words: string[]): string {
  const candidates = words.map(plain).filter((word) => word && !STOP.has(word) && !/['’]/.test(word));
  return candidates.reduce((best, word) => (word.length > best.length ? word : best), '') || plain(words.at(-1) ?? '');
}

/** The text split into at most `most` lines no wider than `limit`, the lines as even as that allows. `null` when it cannot be done. */
export function wrap(words: string[], width: (text: string) => number, limit: number, most: number): string[][] | null {
  const greedy = (room: number): string[][] => {
    const lines: string[][] = [];
    let line: string[] = [];
    for (const word of words) {
      if (line.length && width([...line, word].join(' ')) > room) {
        lines.push(line);
        line = [];
      }
      line.push(word);
    }
    lines.push(line);
    return lines;
  };
  if (words.some((word) => width(word) > limit)) return null;
  const first = greedy(limit);
  if (first.length > most) return null;
  // The narrowest room that keeps the same number of lines: the lines come out even.
  let [low, high] = [Math.max(...words.map(width)), limit];
  for (let step = 0; step < 24; step++) {
    const middle = (low + high) / 2;
    if (greedy(middle).length <= first.length) high = middle;
    else low = middle;
  }
  return greedy(high);
}
