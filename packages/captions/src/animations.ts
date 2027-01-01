// The caption options a person picks from beside the caption style (its look): how the words come, where the captions sit, and
// the headline's second line. Each is a row of numbers here, not code, the way a style is a file.

import { Problem } from './problem.ts';
import type { Highlight, Pop, SubLine, TitleStyle } from './styles.ts';

/** How the words come: one word at a time, two words that move on with each spoken word, or a group of up to three words whose words each pop in as they are said, the whole group at once,
 * a line of up to six that builds word by word, a group whose spoken word is lit, a line of up to six shown whole, one word at a time that fades in softly, or a group that builds word by word, each word dim at first and then lit. */
export type Animation = 'onebyone' | 'twoatatime' | 'popin' | 'popline' | 'buildup' | 'highlight' | 'fullline' | 'softin' | 'lightup';

/** Where the captions sit: where the layout planned them, over the lower part of the picture, in the middle of the picture, near its top, at its bottom edge, just under the face, beside the face, in a tall room clear of the face for very big words, or behind the speaker (very big words across the picture at the height of the head, the person in front of them). */
export type Place = 'below' | 'over' | 'middle' | 'top' | 'low' | 'chest' | 'beside' | 'banner' | 'behind';

export interface Plan {
  /** As the style's `mode`, `words`, and, when not null, `chars`, `wrap` and `reveal`: what the animation sets in place of the style's own. */
  mode: 'phrase' | 'word';
  words: number;
  /** A group holds at most this many characters: the larger of this and the style's own (a longer line needs more). */
  chars: number | null;
  wrap: boolean | null;
  /** Words come in one by one: hidden until said (`reveal`), each popping in as it is said (`pop`: 'word'). */
  reveal: { dim: number; seconds: number } | null;
  /** What pops: the group when it comes (`group`), each word as it is said (`word`), nothing (null). The steps are the style's own, or `POP`. */
  pop: 'group' | 'word' | null;
  /** The word being said is lit (and a keyword is not coloured: the lit word is the one that stands out). */
  lit: boolean;
  /** What comes on screen fades in over this many seconds, a little big at first (not given: it is there at once). */
  fade?: number;
}

export const POP: Pop = [[0, 0.86], [0.03, 1.04], [0.065, 1]];

export const ANIMATIONS: Record<Animation, Plan> = {
  onebyone: { mode: 'word', words: 1, chars: null, wrap: null, reveal: null, pop: 'group', lit: false },
  twoatatime: { mode: 'word', words: 2, chars: null, wrap: null, reveal: null, pop: 'group', lit: false },
  popin: { mode: 'phrase', words: 3, chars: null, wrap: null, reveal: { dim: 0, seconds: 0 }, pop: 'word', lit: false },
  popline: { mode: 'phrase', words: 3, chars: null, wrap: null, reveal: null, pop: 'group', lit: false },
  buildup: { mode: 'phrase', words: 6, chars: 40, wrap: true, reveal: { dim: 0, seconds: 0 }, pop: 'word', lit: false },
  highlight: { mode: 'phrase', words: 3, chars: null, wrap: null, reveal: null, pop: null, lit: true },
  fullline: { mode: 'phrase', words: 6, chars: 40, wrap: true, reveal: null, pop: null, lit: false },
  softin: { mode: 'word', words: 1, chars: null, wrap: null, reveal: null, pop: null, lit: false, fade: 0.13 },
  lightup: { mode: 'phrase', words: 5, chars: null, wrap: true, reveal: { dim: 0.32, seconds: 0.16 }, pop: null, lit: false },
};

/** How a thing that fades in looks `after` seconds since it came, of a fade of `seconds`: its opacity and its scale, in steps a frame can show. */
export function fadeLook(after: number, seconds: number): { opacity: number; scale: number } {
  // Three looks and no more (faint, nearly there, whole), however many frames the fade lasts: each look is a picture to draw.
  const x = Math.min(FADE_STEPS, Math.floor((Math.max(0, after) / seconds) * FADE_STEPS + 1e-6) + 1) / FADE_STEPS;
  return { opacity: Math.round((0.05 + 0.95 * x) * 100) / 100, scale: Math.round((1.06 - 0.06 * x) * 500) / 500 };
}
const FADE_STEPS = 3;

export interface Placing {
  /** Where the middle of the caption zone goes, as a share of the picture's height from its top. */
  at: number;
  /** The zone is no taller than this (pixels of the frame), when the place wants less than the one the layout planned. */
  room?: number;
  /**
   * The zone is this tall whatever the layout planned (in place of `room`): for words bigger than a layout leaves room for. Where that fits neither above the
   * faces nor under them, it is as tall as the bigger of the two free bands.
   */
  fixed?: number;
  /** The zone keeps off the faces: above the highest of them when there is room, else under the lowest. */
  clearOfFaces?: boolean;
  /** The zone goes under the lowest face when it would touch one and there is room there; else it stays. */
  underFaces?: boolean;
  /** Each face is taken to reach this share of its height further down. */
  grow?: number;
  /** The zone is the widest free room level with the faces: at a side of them or between two of them; where none is wide enough for words, the place is as it is without this. */
  beside?: boolean;
  /**
   * The words go behind the speaker: the zone is the picture's width (less a margin), `share` of the picture's height tall, its middle level with the
   * middle of the biggest face (at `at` of the picture when no face is known). It is not moved off the faces or the title: the person is put back over it.
   */
  behind?: {
    share: number;
    margin: number;
    /** The place to use where the words cannot go behind the speaker (the clip's matte is poor there, or there is none). */
    otherwise: Exclude<Place, 'below' | 'behind'>;
    /**
     * Where the block of words sits in the zone (0 at its top, 1 at its bottom) for a caption style that is not in the middle of it there, by the style's
     * name: the style's own `anchor` is for every other place, and is not changed for this one.
     */
    anchors?: Record<string, number>;
  };
}

/**
 * The line a clip's big moment is written as, in place of its captions, when an emphasis effect says `line`: one line as wide as the frame allows, low on
 * the picture, glowing in the effect's colour and written out word by word.
 */
export const PUNCH_LINE = { size: 84, words: 7, chars: 44, glow: { blur: 11, passes: 3 }, reveal: { dim: 0.3, seconds: 0.1 } };

/** The least room at the side of a face that captions go in, how far they keep from the face and from the edge of the picture (pixels of the frame). */
export const BESIDE = { least: 150, gap: 28, edge: 44 };

/** `below` is the zone the layout planned and has no row. */
export const PLACES: Record<Exclude<Place, 'below'>, Placing> = {
  over: { at: 0.8 },
  middle: { at: 0.5 },
  top: { at: 0.2, room: 220, clearOfFaces: true },
  low: { at: 0.93, room: 130 },
  chest: { at: 0.62, room: 220, underFaces: true },
  beside: { at: 0.62, room: 300, underFaces: true, beside: true },
  banner: { at: 0.22, fixed: 440, clearOfFaces: true },
  // (The red wall starts at the top of the picture, so that the head cuts into the letters from below, as its reel has it.)
  behind: { at: 0.45, behind: { share: 0.94, margin: 0.03, otherwise: 'banner', anchors: { red_wall: 0.08 } } },
};

/**
 * `chest` in the clean look: a little under the middle, where its reels have their words, and just under the chin when a face is there. `room` is
 * one line's, so that a face counts only where the words themselves would touch it. A punch-in brings the chin down by about `grow` of the face.
 */
export const CLEAN_CHEST: Placing = { at: 0.535, room: 170, underFaces: true, grow: 0.03 };

/** Where the line of a big moment sits: low on the picture, and under the face when it would touch one. Not a place a person picks. */
export const LINE_PLACE: Placing = { at: 0.8, room: 200, underFaces: true };

/** The lit word of a style that does not say how: in its keyword colour (or yellow), on dark ink when boxed. */
export const HIGHLIGHT: Highlight = { colour: '#ffe23d', ink: '#0e0e12', box: null };

/** How a caption style lights the spoken word: its own highlight, else the usual one in its keyword's colour. */
export const litWord = (style: { highlight?: Highlight; keyword: { colour: string } | null }): Highlight => style.highlight ?? { ...HIGHLIGHT, colour: style.keyword?.colour ?? HIGHLIGHT.colour };

/** A small white line with one word in red: the plain headline. */
const PLAIN_TITLE: TitleStyle = {
  font: 'Nunito Sans ExtraBold',
  size: 64,
  case: 'none',
  colour: '#ffffff',
  highlight: '#ff2b2b',
  outline: null,
  shadow: null,
  box: null,
  glow: null,
  lineGap: 4,
  start: 0,
  until: 4,
  anchor: 1,
  pop: null,
};

/** Two lines of narrow serif letters, each word with a capital, white and then blue with a glow: the title that stands in for captions over the lower middle of the picture. */
const SERIF_TWO: TitleStyle = {
  font: 'Noto Serif Condensed Bold',
  size: 68,
  case: 'title',
  colour: '#ffffff',
  highlight: null,
  outline: { width: 3, colour: '#0b0b10' },
  shadow: { dx: 0, dy: 3, blur: 8, colour: 'rgba(0,0,0,0.8)' },
  box: null,
  glow: { blur: 9, words: 'keyword', passes: 2 },
  lineGap: -8,
  start: 0,
  until: 4,
  anchor: 0.5,
  pop: null,
};

/** Dark heavy letters in a rounded yellow box round all the lines: the title of the gaming reels that sits on the black above the game. */
const YELLOW_BOX: TitleStyle = {
  font: 'Nunito Sans ExtraBold',
  size: 60,
  case: 'none',
  colour: '#0b0b0f',
  highlight: null,
  outline: null,
  shadow: null,
  box: { colour: '#ffe812', padX: 36, padY: 26, radius: 46, unified: true },
  glow: null,
  lineGap: 6,
  start: 0,
  until: 4,
  anchor: 1,
  pop: null,
};

/** Plain white lines on the black above the picture, with nothing round them. */
const WHITE_PLAIN: TitleStyle = {
  font: 'Inter Medium',
  size: 60,
  case: 'none',
  colour: '#ffffff',
  highlight: null,
  outline: null,
  shadow: null,
  box: null,
  glow: null,
  lineGap: 10,
  start: 0,
  until: 4,
  anchor: 1,
  pop: null,
};

/** Big white capitals with a dark outline, written across the seam between the streamer and the game. */
const OUTLINE_CAPS: TitleStyle = {
  font: 'Inter Bold',
  size: 70,
  case: 'upper',
  colour: '#ffffff',
  highlight: null,
  outline: { width: 9, colour: '#0b0b0f' },
  shadow: { dx: 0, dy: 3, blur: 6, colour: 'rgba(0,0,0,0.6)' },
  box: null,
  glow: null,
  lineGap: 2,
  start: 0,
  until: 4,
  anchor: 0.5,
  pop: null,
};

/** Narrow dark capitals in a white box, with the title's emoji in a row above the box. */
const CAPS_BOX: TitleStyle = {
  font: 'League Gothic',
  size: 92,
  case: 'upper',
  colour: '#0b0b0f',
  highlight: null,
  outline: null,
  shadow: null,
  box: { colour: '#ffffff', padX: 30, padY: 16, radius: 14, unified: true },
  glow: null,
  lineGap: 0,
  start: 0,
  until: 4,
  anchor: 1,
  pop: null,
};

/** A look a title bar has whatever the caption style is (`recipe.title.look`), in place of the style's own title look. */
export interface TitleLook {
  style: TitleStyle;
  /** It sits over the picture, its middle at this share of the picture's height (under the face when it would touch one), in place of the room above the picture. */
  over?: number;
  /** A title of one line is cut into two lines of about the same length. */
  split?: boolean;
  /** The colour of the last line, which glows when the style has a glow, and what is written after it. */
  last?: { colour: string; mark?: string };
  /** The most lines it has: a longer title is made smaller. */
  lines: number;
  /** It shows the clip's short title (`hook.short`) when the clip has one, on one line. */
  short: boolean;
  /** The title's emoji is not at the end of its last line but this many times in a row above the title. */
  crown?: number;
}

/** A place of its own for a title: at the top of the frame, or over the picture round its middle or over its lower part (`clips::TitlePlace`). */
export type TitlePlace = 'top' | 'middle' | 'bottom';

/**
 * A place over the picture: the title's middle at `at` of the picture's height, and the band of the picture (`from` to `to` of its height) it stays in when
 * a face or the captions are where it would be. `top` is this only where the layout planned the title's room lower down (a full-screen picture, where it is
 * under the face): where that room is at the top of the frame already, the top is that room.
 */
export const TITLE_PLACES: Record<TitlePlace, { at: number; from: number; to: number }> = {
  top: { at: 0.12, from: 0, to: 1 / 3 },
  middle: { at: 0.5, from: 1 / 3, to: 2 / 3 },
  bottom: { at: 0.75, from: 0.5, to: 1 },
};

/** The looks by name (`clips::TitleLook` in the engine has the same names). In capitals the plain line is a little smaller, as the reels have it. */
export const TITLE_LOOKS = {
  plain: { style: PLAIN_TITLE, lines: 2, short: true },
  plain_caps: { style: { ...PLAIN_TITLE, case: 'upper', size: 42 }, lines: 2, short: true },
  serif_two: { style: SERIF_TWO, lines: 2, short: true, over: 0.75, split: true, last: { colour: '#3ea2ff', mark: '>>' } },
  yellow_box: { style: YELLOW_BOX, lines: 3, short: false },
  white_plain: { style: WHITE_PLAIN, lines: 3, short: false },
  outline_caps: { style: OUTLINE_CAPS, lines: 3, short: false },
  caps_box: { style: CAPS_BOX, lines: 2, short: false, crown: 3 },
} satisfies Record<string, TitleLook>;
export type TitleLookName = keyof typeof TITLE_LOOKS;

/** The title look by name; a name that is not one is a plain problem. */
export function titleLook(name: string): TitleLook {
  if (!Object.hasOwn(TITLE_LOOKS, name)) {
    throw new Problem('bad_input', `"${name}" is not a look for the title.`, { fix: `Use one of: ${Object.keys(TITLE_LOOKS).join(', ')}.` });
  }
  return TITLE_LOOKS[name as TitleLookName];
}

/** The place of a title by name; a name that is not one is a plain problem. */
export function titlePlace(name: string): TitlePlace {
  if (!Object.hasOwn(TITLE_PLACES, name)) {
    throw new Problem('bad_input', `"${name}" is not a place for the title.`, { fix: `Use one of: ${Object.keys(TITLE_PLACES).join(', ')}.` });
  }
  return name as TitlePlace;
}

/** The second line of a headline, unless the style says how. */
export const SUB_LINE: SubLine = { size: 0.68, colour: null };

/** The plan of an animation by name; a name that is not one is a plain problem. */
export function animation(name: string): Plan {
  if (!Object.hasOwn(ANIMATIONS, name)) {
    throw new Problem('bad_input', `"${name}" is not a way for the caption words to come.`, { fix: `Use one of: ${Object.keys(ANIMATIONS).join(', ')}.` });
  }
  return ANIMATIONS[name as Animation];
}

/** The place by name (`below` when not given); a name that is not one is a plain problem. */
export function place(name: string | undefined): Place {
  if (name === undefined) return 'below';
  if (name !== 'below' && !Object.hasOwn(PLACES, name)) {
    throw new Problem('bad_input', `"${name}" is not a place for the captions.`, { fix: `Use one of: below, ${Object.keys(PLACES).join(', ')}.` });
  }
  return name as Place;
}
