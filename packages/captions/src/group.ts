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
/** A word this long may be on screen by itself in a style of two words at a time. */
const ALONE = 5;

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
 *
 * With `pairs` ("Edit my video") no word is left on screen by itself where the words round it, of its sentence, can take it or share with it within
 * the style's words and characters. With `over` too (the clean look) the group that takes it may be over them.
 */
export function groupWords(
  words: CaptionWord[],
  style: Pick<CaptionStyle, 'words' | 'chars' | 'pause' | 'mode'> & { pairs?: boolean; over?: boolean },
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
  // A style of two words at a time lets a long word stand alone, as its reel does.
  const fits = (group: CaptionWord[]) => style.over || (group.length <= style.words && group.map((one) => one.text).join(' ').length <= style.chars);
  if (style.pairs && !byWord) pair(runs, style.pause, style.words <= 2 ? ALONE : Infinity, fits);

  const drafts: Draft[] = byWord
    ? runs.flatMap((run) => run.map((word, index): Draft => ({ words: run.slice(Math.max(0, index - style.words + 1), index + 1), from: word, to: word })))
    : runs.map((run) => ({ words: run, from: run[0]!, to: run[run.length - 1]! }));

  return drafts.map((draft, index) => {
    const { from, to } = draft;
    const span = bounds.spans[from.span]!;
    // The run of the word's part that is on when the word is said (a part whose moments were moved apart has several).
    const runOf = (word: CaptionWord) => bounds.parts.find((run) => run.part === word.part && run.end > word.start) ?? bounds.spans[word.span]!;
    const part = runOf(from);
    const start = Math.max(0, from.start - LEAD, part.start, span.start);
    let end = to.end + LINGER;
    const next = drafts[index + 1];
    if (next) end = Math.min(end, Math.max(next.from.start - LEAD, byWord ? start : start + SHORTEST));
    // (A joined group may run over a jump cut: it ends where its last word's part does.)
    end = Math.min(end, runOf(to).end, bounds.spans[to.span]!.end);
    return { words: draft.words, at: from, start: snap(start), end: snap(end), part: from.part, span: from.span, speaker: from.speaker };
  });
}

/** Gives a word that is a group by itself a neighbour: it joins the group before or after, or takes a word of a full one. Never across a sentence's end. */
function pair(runs: CaptionWord[][], pause: number, alone: number, fits: (group: CaptionWord[]) => boolean): void {
  const along = (a: CaptionWord, b: CaptionWord) => !'.?!'.includes(a.text.slice(-1)) && a.part === b.part && a.speaker === b.speaker && b.start - a.end <= pause * 2;
  for (let i = 0; i < runs.length; i++) {
    const run = runs[i]!;
    if (run.length > 1) continue;
    const word = run[0]!;
    if (word.text.replace(/[^\p{L}\p{M}\p{N}]+/gu, '').length >= alone) continue;
    const before = runs[i - 1];
    const after = runs[i + 1];
    // A short neighbour takes the word; a longer one gives it one of its own and keeps two or more.
    const last = before?.[before.length - 1];
    if (before && last && along(last, word)) {
      if (before.length < 3 && fits([...before, word])) {
        before.push(word);
        runs.splice(i--, 1);
        continue;
      }
      if (before.length >= 3 && fits([last, word])) {
        run.unshift(before.pop()!);
        continue;
      }
    }
    if (after && along(word, after[0]!)) {
      if (after.length < 4 && fits([word, ...after])) {
        after.unshift(word);
        runs.splice(i--, 1);
      } else if (after.length >= 3 && fits([word, after[0]!])) run.push(after.shift()!);
    }
  }
}

const NUMBERS = new Set('zero two three four five six seven eight nine ten eleven twelve twenty thirty forty fifty sixty seventy eighty ninety hundred thousand million billion lakh crore half double triple percent hazaar'.split(' '));
/** Words that say little on their own, in English and in Hindi written in Roman letters. */
const SMALL = new Set(
  ('a an the and or but if so of to in on at for from with by as is am are was were be been being do does did done have has had will would can could should may might must not no yes it its this that these those there here he she they them his her their we us our you your i me my mine ' +
    'what which who whom when where why how all any some more most very just also then than too only even much many few lot like really actually basically literally going gonna want wanna got get gets make made know thing things something anything because about into over under out up down again still one mean obviously honestly personally definitely probably totally absolutely always never guys okay yeah well sure maybe kind sort feel guess think ' +
    'hai hain ho hu hoon tha thi the ka ki ke ko se me mein par pe aur ya toh to bhi nahi nahin na ji haan kya kyu kyun kaise jab tab agar lekin magar phir fir ye yeh wo woh yah vah is us iss uss hum aap tum main mai mera meri mere apna apni apne aapka aapko aapke hamara unka unki unke uska uski uske jo koi kuch sab bahut bohot thoda ek liye wala wali wale waala raha rahe rahi kar karo karna karte karti karta kiya gaya gayi hoga hogi honge hota hoti hote sakta sakte sakti chahiye matlab yaani waise bas abhi').split(' '),
);

/** The word of a line that is highlighted in the clean look when nobody said which: a number, else its longest word that says something; -1 for none. */
export function pointOf(words: string[]): number {
  const plain = words.map((word) => word.toLowerCase().replace(/[^\p{L}\p{M}\p{N}']+/gu, ''));
  const number = plain.findIndex((word) => /\p{N}/u.test(word) || NUMBERS.has(word));
  if (number >= 0) return number;
  let best = -1;
  for (const [index, word] of plain.entries()) if (word.length >= 3 && !SMALL.has(word) && !word.includes("'") && word.length > (plain[best]?.length ?? 0)) best = index;
  return best;
}
