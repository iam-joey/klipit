// Caption styles are data: one JSON file each (styles/*.json). A new style is a new file.

import { isObject } from './clipfile.ts';
import { Problem } from './problem.ts';

export interface Outline { width: number; colour: string }
export interface Shadow { dx: number; dy: number; blur: number; colour: string }
/** `unified`: one box round all the lines (a title card), not one box for each line. */
export interface Box { colour: string; padX: number; padY: number; radius: number; unified?: boolean }
/** `blur` is the spread of the halo in pixels; `words` says which words glow. `colour` is the halo's (the word's own when not given), and `passes` how many times it is laid down (2 when not given: more is a stronger halo). */
export interface Glow { blur: number; words: 'all' | 'keyword'; colour?: string; passes?: number }
/** Scale steps of the pop: `[seconds after the text appears, scale]`. */
export type Pop = [number, number][];

interface Text {
  font: string;
  size: number;
  /** As written, in capitals, in small letters, or each word with a capital first letter. */
  case: 'none' | 'upper' | 'lower' | 'title';
  colour: string;
  outline: Outline | null;
  shadow: Shadow | null;
  box: Box | null;
  glow: Glow | null;
  lineGap: number;
  /** Where the block sits in its zone: 0 at the top, 1 at the bottom. */
  anchor: number;
  pop: Pop | null;
  /** The text leans to the right by this many degrees (none when not given). */
  slant?: number;
}

/** The last words of a group go on a line of their own, in another size and colour: a small line with the words that land under it bigger. */
export interface Tail {
  /** How many words, at most (a group always keeps a word on the small line when it has more than two). */
  words: number;
  size: number;
  colour: string | null;
  /** Another font for those words (a handwritten one), and how they are written (`lower`: in small letters whatever the style's case is). */
  font?: string;
  case?: 'lower';
  /** They stay on the line of the words before them, and only a group of two words or more has them. */
  sameLine?: boolean;
}

export interface Keyword {
  colour: string;
  /** Another font or size for the keyword, or null for the style's own. */
  font: string | null;
  size: number | null;
  /** The keyword goes on a line of its own. */
  ownLine: boolean;
  /** Its letters are only outlined, in `colour`, over a little shade. Only the words chosen for the clip are, never one found by rule. */
  hollow?: boolean;
}

/**
 * How the word being said is lit when the animation is `highlight`: its letters go `colour`, or, with a `box`, `ink` on a box of `colour`.
 * A style that leaves it out lights words in its keyword colour (or yellow).
 */
export interface Highlight {
  colour: string;
  ink: string;
  box: { padX: number; padY: number; radius: number } | null;
}

/** The smaller second line of a `sub` headline: its size as a share of the title's, and its colour (null: the title's own). */
export interface SubLine {
  size: number;
  colour: string | null;
}

export interface CaptionStyle extends Text {
  /** Colour by who is talking (`left`, `right`), or null for the style's colour. */
  speakerColours: Record<string, string> | null;
  keyword: Keyword | null;
  /** A group has at most this many words and characters, and a pause longer than `pause` seconds ends it. */
  words: number;
  chars: number;
  pause: number;
  /** Wrap to the zone's width, otherwise a line that is too wide is shrunk to fit. */
  wrap: boolean;
  /** Words appear one by one: not yet said ones are hidden, the one being said starts at `dim` opacity for `seconds`. */
  reveal: { dim: number; seconds: number } | null;
  /**
   * `phrase` (the default): a group of words appears and holds until it has been said. `word`: what is on screen moves on with each
   * spoken word, the word being said and the `words - 1` before it (so `words: 1` is one word at a time), swapped at once.
   */
  mode?: 'phrase' | 'word';
  highlight?: Highlight;
  tail?: Tail;
  /** The block is made as wide as its room (wall to wall), however short the words are, as long as it is no taller than the room. */
  fill?: boolean;
  /** The letters are filled with a blend of these two colours, from the left of the block to its right, in place of `colour`. */
  gradient?: [string, string];
  /** Never more than this many words on screen, whatever the way the words come says. */
  most?: number;
  /** The lines are no wider than this (pixels of the frame), however wide the room is: a narrow stack of short lines. */
  column?: number;
  /** At most this many words on a line. */
  perLine?: number;
  /** The words of each line are spread to the width of the widest line, with gaps between them. */
  justify?: boolean;
  /** The lines start at the left of the block (centred when not given). */
  align?: 'left';
}

export interface TitleStyle extends Text {
  /** The colour of highlighted words, or null for the style's colour. */
  highlight: string | null;
  /** The title is on screen from `start` until `until`, in seconds of the clip. */
  start: number;
  until: number;
  sub?: SubLine;
  /** Another size for the title in a part of the clip with that layout (the seam title of a gaming clip, `facecam_above_gameplay`). */
  sizeIn?: Record<string, number>;
  /** The opening words are on a band across the whole frame, under the captions, shaded from the first colour (top) to the second. */
  band?: [string, string];
  /** The most lines the title has: a longer one is written smaller, on as many (the title box of a gaming clip). As many as it takes when not given. */
  lines?: number;
}

export interface Style {
  name: string;
  aliases: string[];
  caption: CaptionStyle;
  title: TitleStyle;
}

// ---------------------------------------------------------------- checking ---

/** Throws when `value` is wrong. `path` says where in the file, `source` which file. */
type Rule = (value: unknown, path: string, source: string) => void;

const fail = (path: string, wanted: string, source: string): never => {
  throw new Problem('bad_input', `The caption style ${source} is not right: "${path}" should be ${wanted}.`, {
    fix: 'Fix the file, or delete it to use the built-in styles.',
  });
};
const num = (min?: number, max?: number): Rule => (value, path, source) => {
  if (typeof value !== 'number' || !Number.isFinite(value) || (min !== undefined && value < min) || (max !== undefined && value > max)) {
    fail(path, min !== undefined && max !== undefined ? `a number from ${min} to ${max}` : 'a number', source);
  }
};
const str: Rule = (value, path, source) => {
  if (typeof value !== 'string' || value === '') fail(path, 'text', source);
};
const colour: Rule = (value, path, source) => {
  if (typeof value !== 'string' || !/^(#[0-9a-f]{3,8}|rgba?\([\d\s.,%]+\))$/i.test(value)) fail(path, 'a colour such as #ffe23d', source);
};
const bool: Rule = (value, path, source) => {
  if (typeof value !== 'boolean') fail(path, 'true or false', source);
};
const oneOf = (...options: string[]): Rule => (value, path, source) => {
  if (!options.includes(value as string)) fail(path, `one of ${options.join(', ')}`, source);
};
const orNull = (rule: Rule): Rule => (value, path, source) => {
  if (value !== null) rule(value, path, source);
};
const list = (rule: Rule): Rule => (value, path, source) => {
  if (!Array.isArray(value)) return fail(path, 'a list', source);
  value.forEach((item, index) => rule(item, `${path}[${index}]`, source));
};
const step: Rule = (value, path, source) => {
  if (!Array.isArray(value) || value.length !== 2) return fail(path, 'a pair [seconds, scale]', source);
  num(0)(value[0], path, source);
  num(0.1, 3)(value[1], path, source);
};
const colours: Rule = (value, path, source) => {
  if (!isObject(value)) return fail(path, 'a list of colours by name', source);
  for (const [key, one] of Object.entries(value)) colour(one, `${path}.${key}`, source);
};
const pair: Rule = (value, path, source) => {
  if (!Array.isArray(value) || value.length !== 2) return fail(path, 'two colours', source);
  value.forEach((one, index) => colour(one, `${path}[${index}]`, source));
};
const sizes: Rule = (value, path, source) => {
  if (!isObject(value)) return fail(path, 'a list of sizes by layout', source);
  for (const [key, one] of Object.entries(value)) num(1)(one, `${path}.${key}`, source);
};
/** `optional` are settings a file may leave out (older files do), so that adding one does not break the styles people made. */
const shape = (fields: Record<string, Rule>, optional: Record<string, Rule> = {}): Rule => (value, path, source) => {
  if (!isObject(value)) return fail(path, 'an object', source);
  for (const key of Object.keys(value)) if (!(key in fields) && !(key in optional)) fail(`${path}.${key}`, 'a name this style knows', source);
  for (const [key, rule] of Object.entries(fields)) {
    if (!(key in value)) fail(`${path}.${key}`, 'there', source);
    rule(value[key], `${path}.${key}`, source);
  }
  for (const [key, rule] of Object.entries(optional)) if (key in value) rule(value[key], `${path}.${key}`, source);
};

const text = {
  font: str,
  size: num(1),
  case: oneOf('none', 'upper', 'lower', 'title'),
  colour,
  outline: orNull(shape({ width: num(0), colour })),
  shadow: orNull(shape({ dx: num(), dy: num(), blur: num(0), colour })),
  box: orNull(shape({ colour, padX: num(0), padY: num(0), radius: num(0) }, { unified: bool })),
  glow: orNull(shape({ blur: num(0), words: oneOf('all', 'keyword') }, { colour, passes: num(1, 6) })),
  lineGap: num(),
  anchor: num(0, 1),
  pop: orNull(list(step)),
};
const rules = shape({
  name: str,
  aliases: list(str),
  caption: shape(
    {
      ...text,
      speakerColours: orNull(colours),
      keyword: orNull(shape({ colour, font: orNull(str), size: orNull(num(1)), ownLine: bool }, { hollow: bool })),
      words: num(1),
      chars: num(1),
      pause: num(0),
      wrap: bool,
      reveal: orNull(shape({ dim: num(0, 1), seconds: num(0) })),
    },
    { mode: oneOf('phrase', 'word'), highlight: shape({ colour, ink: colour, box: orNull(shape({ padX: num(0), padY: num(0), radius: num(0) })) }), slant: num(-30, 30), tail: shape({ words: num(1), size: num(1), colour: orNull(colour) }, { font: str, case: oneOf('lower'), sameLine: bool }),
      fill: bool,
      gradient: pair,
      most: num(1),
      column: num(1),
      perLine: num(1),
      justify: bool,
      align: oneOf('left'),
    },
  ),
  title: shape({ ...text, highlight: orNull(colour), start: num(0), until: num(0) }, { sub: shape({ size: num(0.1, 1), colour: orNull(colour) }), slant: num(-30, 30), sizeIn: sizes, lines: num(1, 6), band: pair }),
});

/** A style from parsed JSON, checked. `source` names the file, for the message. */
export function parseStyle(value: unknown, source: string): Style {
  rules(value, 'style', source);
  return value as Style;
}

/** Styles by name; an old name works as an alias of the style that replaced it. */
export class StyleSet {
  private readonly byName = new Map<string, Style>();

  constructor(styles: Style[]) {
    for (const style of styles) this.add(style);
  }

  /** Adds a style, replacing any with the same name. */
  add(style: Style): void {
    this.byName.set(style.name, style);
  }

  names(): string[] {
    return [...this.byName.keys()];
  }

  get(name: string): Style {
    const found = this.byName.get(name) ?? [...this.byName.values()].find((style) => style.aliases.includes(name));
    if (!found) {
      throw new Problem('bad_input', `"${name}" is not a caption style.`, { fix: `Use one of: ${this.names().join(', ')}.` });
    }
    return found;
  }
}

/** The person's own font and colours (their brand kit), as a clip's recipe has them (`recipe.brand`). */
export interface BrandLook {
  /** One of the fonts that come with the captions (`fonts/fonts.json`). */
  font?: string;
  /** The colour of the words. */
  text?: string;
  /** The colour of the words that stand out: the key words, the word being said, the title's highlighted words. */
  accent?: string;
}

/** A style with the person's font and colours in place of its own; the style itself when there are none. */
export function branded(style: Style, brand: BrandLook | undefined): Style {
  if (!brand) return style;
  const { font, text, accent } = brand;
  const caption = { ...style.caption };
  const title = { ...style.title };
  if (font) {
    caption.font = title.font = font;
    if (caption.keyword) caption.keyword = { ...caption.keyword, font: null };
    if (caption.tail) caption.tail = { ...caption.tail, font: undefined };
  }
  if (text) {
    caption.colour = text;
    caption.speakerColours = null;
    delete caption.gradient;
    // A title in a box keeps the colours that read on its box.
    if (!title.box) title.colour = text;
  }
  if (accent) {
    if (caption.keyword) caption.keyword = { ...caption.keyword, colour: accent };
    if (caption.highlight) caption.highlight = { ...caption.highlight, colour: accent };
    else if (!caption.keyword) caption.highlight = { colour: accent, ink: '#111111', box: null };
    if (caption.tail?.colour) caption.tail = { ...caption.tail, colour: accent };
    if (!title.box) title.highlight = accent;
  }
  return { ...style, caption, title };
}

/** A style with every length in it `by` times as long (sizes, outlines, shadows, boxes, glows, gaps); how many words and lines it has are not lengths. */
export function scaled(style: Style, by: number): Style {
  if (by === 1) return style;
  const text = <T extends Text>(own: T): T => ({
    ...own,
    size: own.size * by,
    lineGap: own.lineGap * by,
    outline: own.outline && { ...own.outline, width: own.outline.width * by },
    shadow: own.shadow && { ...own.shadow, dx: own.shadow.dx * by, dy: own.shadow.dy * by, blur: own.shadow.blur * by },
    box: own.box && { ...own.box, padX: own.box.padX * by, padY: own.box.padY * by, radius: own.box.radius * by },
    glow: own.glow && { ...own.glow, blur: own.glow.blur * by },
  });
  const caption = text(style.caption);
  const title = text(style.title);
  const { keyword, tail, highlight, column } = style.caption;
  if (keyword?.size) caption.keyword = { ...keyword, size: keyword.size * by };
  if (tail) caption.tail = { ...tail, size: tail.size * by };
  if (highlight?.box) caption.highlight = { ...highlight, box: { padX: highlight.box.padX * by, padY: highlight.box.padY * by, radius: highlight.box.radius * by } };
  if (column) caption.column = column * by;
  if (title.sizeIn) title.sizeIn = Object.fromEntries(Object.entries(title.sizeIn).map(([layout, size]) => [layout, size * by]));
  return { ...style, caption, title };
}

/** A word as a style writes it. */
export function cased(word: string, how: Text['case']): string {
  if (how === 'upper') return word.toUpperCase();
  if (how === 'lower') return word.toLowerCase();
  if (how === 'title') return word.replace(/\p{L}/u, (letter) => letter.toUpperCase());
  return word;
}
