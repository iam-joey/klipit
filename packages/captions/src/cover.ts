// The Instagram cover of a clip: a 1080 x 1920 picture, black above and the speaker's face below, with the hook in big capitals on top.
//
// The engine finds the picture (a frame of the source video, cropped round the face and sized to fill the lower area, y 800 to 1920);
// this draws the rest with the captions' own font: the soft fade at the top of the picture, and the hook, up to three lines, white with a thick
// black outline, one key word in yellow. The text stays inside the 4:5 crop Instagram's profile grid shows (y 285 to 1635): it sits between
// y 300 and y 800.

import { writeFileSync } from 'node:fs';
import { createCanvas, loadImage } from '@napi-rs/canvas';

export const COVER = { width: 1080, height: 1920, pictureTop: 800, textTop: 300, textBottom: 790 } as const;
const FONT = 'League Gothic';
const YELLOW = '#FFD600';
/** The picture fades in over this share of its height from the top, and out over this share at the bottom. */
const FADE_IN = 0.2;
const FADE_OUT = 0.12;
const SIDE_MARGIN = 70;
const MOST_LINES = 3;
const BIGGEST = 240;
const SMALLEST = 90;
/** The gap between lines, in cap heights, and the outline's width, in sizes of the type. */
const LINE_GAP = 0.2;
const OUTLINE = 0.1;

/** Words that are never the key word: small ones, fillers and the big but empty ones (everyone, something, actually). */
const STOP = new Set(
  `ABOUT ACTUALLY ALWAYS ANOTHER ANYBODY ANYTHING ANYWAY AFTER ALREADY BASICALLY BECAUSE BEFORE BETWEEN COULD EVERYBODY EVERYONE EVERYTHING FROM GONNA
  HONESTLY JUST KIND LITERALLY MAYBE NEVER NOBODY NOTHING OTHER PEOPLE PROBABLY REALLY SHOULD SOMEBODY SOMEONE SOMETHING STILL STUFF TELLS THEIR THERE THESE
  THING THINGS THOSE THROUGH WANT WHENEVER WHERE WHICH WHILE WITH WITHOUT WOULD YOURSELF YOUR THEY THAT THIS WHAT WHEN`.split(/\s+/),
);

const plain = (word: string): string => word.replace(/^[.,!?:;"'“”‘’()-]+|[.,!?:;"'“”‘’()-]+$/g, '');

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

export interface CoverText {
  size: number;
  lines: string[][];
}

/** The cover of a shape: the frame 1080 wide and as tall as the shape, the picture below and the hook above it, in the 9:16 cover's shares. */
export function coverFor(size: '9:16' | '1:1' | '4:5' = '9:16'): { width: number; height: number; pictureTop: number; textTop: number; textBottom: number } {
  const height = { '9:16': 1920, '1:1': 1080, '4:5': 1350 }[size] ?? 1920;
  if (height === COVER.height) return { ...COVER };
  const by = (value: number) => Math.round((value / COVER.height) * height);
  return { width: COVER.width, height, pictureTop: height - 2 * Math.round(((COVER.height - COVER.pictureTop) / COVER.height) * height / 2), textTop: by(COVER.textTop), textBottom: by(COVER.textBottom) };
}

export interface CoverOptions {
  /** The shape of the cover: `9:16` (the usual), `1:1` or `4:5`. */
  size?: '9:16' | '1:1' | '4:5';
  /** The 1080 x 1120 picture for the lower part, as a PNG or JPEG file. */
  picture: string;
  hook: string;
  /** Words the clip's hook highlights; the first is the yellow one. The key word is chosen when there are none. */
  accent?: string[];
  /** The JPEG file to write. */
  out: string;
  quality?: number;
}

/** Draws the cover and writes it. Returns how the hook was set, for the log. */
export async function drawCover(options: CoverOptions): Promise<CoverText & { accent: string }> {
  const { width, height, pictureTop, textTop, textBottom } = coverFor(options.size);
  const canvas = createCanvas(width, height);
  const ctx = canvas.getContext('2d');
  ctx.fillStyle = '#000000';
  ctx.fillRect(0, 0, width, height);

  const picture = await loadImage(options.picture);
  const pictureHeight = height - pictureTop;
  ctx.drawImage(picture, 0, pictureTop, width, pictureHeight);
  // The fades are black laid over the picture: black above and below it, so they come out the same as a mask.
  for (const [from, to, start, end] of [
    [pictureTop, pictureTop + FADE_IN * pictureHeight, 1, 0],
    [height - FADE_OUT * pictureHeight, height, 0, 1],
  ] as const) {
    const fade = ctx.createLinearGradient(0, from, 0, to);
    fade.addColorStop(0, `rgba(0,0,0,${start})`);
    fade.addColorStop(1, `rgba(0,0,0,${end})`);
    ctx.fillStyle = fade;
    ctx.fillRect(0, from, width, to - from);
  }

  const words = options.hook.toUpperCase().replace(/[’‘]/g, "'").split(/\s+/).filter(Boolean);
  const accent = plain((options.accent?.find((word) => word.trim()) ?? '').toUpperCase().replace(/[’‘]/g, "'")) || keyWord(words);
  const room = width - 2 * SIDE_MARGIN;
  const heightOf = (size: number) => {
    ctx.font = `${size}px "${FONT}"`;
    return ctx.measureText('H').actualBoundingBoxAscent;
  };
  let set: CoverText | null = null;
  for (let size = BIGGEST; size >= SMALLEST && !set; size -= 4) {
    ctx.font = `${size}px "${FONT}"`;
    const lines = wrap(words, (text) => ctx.measureText(text).width, room, MOST_LINES);
    const cap = heightOf(size);
    if (lines && lines.length * cap + (lines.length - 1) * LINE_GAP * cap + OUTLINE * size <= textBottom - textTop) set = { size, lines };
  }
  // Text too long even at the smallest size is set in the smallest, over as many lines as it takes within the area.
  set ??= { size: SMALLEST, lines: wrap(words, (text) => ctx.measureText(text).width, room, 99) ?? [words] };

  const { size, lines } = set;
  ctx.font = `${size}px "${FONT}"`;
  const cap = heightOf(size);
  const pitch = cap * (1 + LINE_GAP);
  const block = lines.length * cap + (lines.length - 1) * LINE_GAP * cap;
  const top = textTop + (textBottom - textTop - block) / 2;
  ctx.textAlign = 'left';
  ctx.textBaseline = 'alphabetic';
  ctx.lineJoin = 'round';
  ctx.lineWidth = OUTLINE * size;
  ctx.strokeStyle = '#000000';
  let coloured = false;
  lines.forEach((line, index) => {
    const baseline = top + cap + index * pitch;
    let x = (width - ctx.measureText(line.join(' ')).width) / 2;
    const placed = line.map((word) => {
      const at = x;
      x += ctx.measureText(`${word} `).width;
      const key = !coloured && plain(word) === accent;
      coloured ||= key;
      return { word, at, key };
    });
    // Every outline first, so that one word's outline never cuts into its neighbour's letters.
    for (const { word, at } of placed) ctx.strokeText(word, at, baseline);
    for (const { word, at, key } of placed) {
      // The key word is yellow; the comma or the quotation mark beside it is not.
      const [, lead = '', core = word, trail = ''] = key ? (word.match(/^([^\p{L}\p{N}]*)(.*?)([^\p{L}\p{N}]*)$/u) ?? []) : [];
      const parts = key ? [lead, core, trail] : [word];
      let x = at;
      for (const part of parts) {
        ctx.fillStyle = key && part === core ? YELLOW : '#FFFFFF';
        ctx.fillText(part, x, baseline);
        x += ctx.measureText(part).width;
      }
    }
  });

  writeFileSync(options.out, canvas.toBuffer('image/jpeg', options.quality ?? 95));
  return { size, lines, accent };
}
