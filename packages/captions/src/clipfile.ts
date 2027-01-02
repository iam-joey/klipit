// The part of a clip file (crates/engine/src/clips) that captions are drawn from.
// All times in the file are seconds of the source video.

import type { MotionStyle } from './pairs.ts';
import type { Animation, Place, TitleLookName, TitlePlace } from './animations.ts';
import { Problem } from './problem.ts';

export interface Rect {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface ClipWord {
  text: string;
  start: number;
  end: number;
  fix?: { change: 'text'; text: string } | { change: 'removed' };
}

export interface Part {
  start: number;
  layout: string;
  speaker?: string;
  /** The pieces of the source picture this part shows ("picture", and "focus", the face it is centred on), in pixels of the video. */
  crop?: Record<string, Rect>;
  /** The colours of the picture on the frame through the part: for each slice of `step` seconds from `from` (source), `rrggbb` for each band of 120 px of the frame, top to bottom, `------` where there is no picture. */
  backdrop?: { from: number; step: number; slices: string[] };
  /** Where the faces of the people in the part land on the frame (hair to chin, over the whole part); empty when the layouts were planned before they were kept. */
  faces?: Rect[];
}

/** Something that makes the clip look edited (`crates/engine/src/clips/effects.rs`). Times are seconds of the source video. */
export interface Effect {
  kind: string;
  start: number;
  end: number;
  strength?: number;
  params?: Record<string, unknown>;
}

/**
 * A few seconds of drawing over the picture at a moment of the talk (`motion.ts`): a keyword beside the speaker, a counting number, a meter, a typed
 * quote or a big emoji. Times are seconds of the source video.
 */
export interface Motion {
  kind: 'side_text' | 'count' | 'gauge' | 'quote' | 'pop';
  start: number;
  end: number;
  /** The keyword of `side_text`, the words under a `count`, the title of a `gauge`, the words of a `quote`. */
  text?: string;
  /** The small line under the keyword of `side_text`. */
  sub?: string;
  /** What a `count` counts to, or where a `gauge`'s needle stops (0 to 100). */
  value?: number;
  /** Written before and after the number of a `count` (`$`, `%`...). */
  prefix?: string;
  suffix?: string;
  /** The sticker of a `pop`. */
  emoji?: string;
}

export interface Zones {
  title: Rect;
  captions: Rect;
  /** The room at the top of the frame for a sticker (the hook box, a poll, a comment), clear of every face; absent when the faces leave none. */
  sticker?: Rect;
}

/** How a style preset changes the captions of a clip (`crates/engine/src/clips/recipe.rs`). */
export interface RecipeCaptions {
  /** `word`: a few words at a time that move on with each spoken word, `phrase`: a group that holds until it is said. */
  mode?: 'phrase' | 'word';
  /** The most words on screen at once. */
  words?: number;
  /** How the words come (see `animations.ts`); it sets `mode` and `words` itself. */
  anim?: Animation;
  /** Where the captions sit: `below` (the default) is where the layout planned them. */
  place?: Place;
  /**
   * Read for old clip files and ignored: captions always sit where the layout planned them, on empty canvas under the picture
   * (`side` and `offset` likewise).
   */
  position?: 'middle' | 'top' | 'bottom' | 'beside';
  side?: 'left' | 'right';
  offset?: number;
  /** No captions at all (a gaming clip keeps the game's own subtitles readable). */
  off?: boolean;
}

/**
 * A card or sticker the title goes on, in place of the headline (`template.ts`). A card needs the clip to be planned with its layout
 * (`post_card`, `news_card`); a sticker goes over the full-frame picture, in the title zone.
 */
export type RecipeTemplate =
  | { kind: 'post'; dark: boolean; name: string; handle: string }
  | { kind: 'news' }
  | { kind: 'hook' }
  | { kind: 'poll'; question: string; a: string; b: string }
  | { kind: 'comment'; text: string };

/** The title of the clip: left as the caption style has it, off, that with a smaller second line (`text`) under it, or a bar on screen for the whole clip. */
export type RecipeTitle =
  | { mode: 'off' }
  | { mode: 'sub'; text: string; /** Where it sits (`TITLE_PLACES`): at the top when not given. */ place?: TitlePlace }
  | { mode: 'bar'; text?: string; emoji?: string; highlight?: number[]; /** A look of its own for the bar (`TITLE_LOOKS`), in place of the caption style's title look. */ look?: TitleLookName; /** Where it sits: where its look puts it when not given. */ place?: TitlePlace };

export interface EndCard {
  seconds: number;
  text?: string;
  image?: string;
  colour?: string;
  fade_in?: number;
  /** The content fades away again over this long at the end of the card; it stays when not given. */
  fade_out?: number;
  /** A look of its own for the text: `mark`, heavy upright letters across six tenths of the frame (`endcard.ts`). */
  look?: 'mark';
}

/** The "Follow for more" badge that slides up near the bottom over the last seconds of the clip. */
export interface FollowBadge {
  /** What it says ("Follow for more" when not given). */
  text?: string;
  /** How long it is on screen at the end of the clip (2 when not given). */
  seconds?: number;
}

/**
 * The person's own mark on the picture for the whole clip: their logo, a picture file (full path), or a line of text (their handle); in the top right
 * corner unless `place` says another (`MARK_PLACES` in `moves.ts`).
 */
export interface Watermark {
  image?: string;
  text?: string;
  place?: MarkPlace;
}

/** Where a watermark is. */
export type MarkPlace = 'top_left' | 'top_right' | 'bottom_left' | 'bottom_right' | 'bottom_centre';

export interface Recipe {
  name: string;
  /** Made by "Edit my video" (the engine's `tighten`): no caption word is left by itself where its sentence can take it. */
  tightened?: boolean;
  captions?: RecipeCaptions;
  title?: RecipeTitle;
  /** `fade_out`: the clip fades to black over this long at its end (the video's own: the export does it). */
  ending?: { fade_out?: number; card?: EndCard; follow?: FollowBadge; logo?: Watermark };
  template?: RecipeTemplate;
  /** The shape of the video: `9:16` (the usual), `1:1`, `4:5` or `16:9`. */
  size?: Shape;
  /**
   * What the picture does at a cut: `leak`, a warm flare over it (`leak.ts`); `dissolve`, `slide` and `dip` are the video's own (the export draws them on the
   * picture, and the studio's window as it plays), and nothing is drawn for them here. Hard cuts when not given.
   */
  cuts?: 'leak' | 'dissolve' | 'slide' | 'dip';
  /** The person's font and colours in place of the caption style's (`branded` in `styles.ts`). */
  brand?: { font?: string; text?: string; accent?: string };
  /** The clip opens with its best moment (`best_moment` of the clip file), then starts from its beginning, when the moment can be shown first (`leadOf`). */
  best_first?: boolean;
}

/** The five to seven seconds of the clip that are shown before it when its style says so (seconds of the source video, inside the clip). */
export interface BestMoment {
  start: number;
  end: number;
  by?: 'model' | 'rules' | 'manual';
}

export interface ClipFile {
  id: string;
  kept: { start: number; end: number }[];
  words: ClipWord[];
  /** `short`: the title in two to five words, for the small plain headline (not in clips made before it was written). */
  hook: { lines: string[]; highlight: number[]; short?: string };
  /** Words shown large on the first `seconds` of the video (an edit document's hook). The title comes after them. */
  hook_words?: { text: string; seconds: number };
  parts: Part[];
  /** The close-up the picture is cut in to from a moment of the video on (1 is the whole crop): `[{at, zoom}]`, `at` in seconds of the video. */
  zooms?: { at: number; zoom: number }[];
  layout_settings: Record<string, { safe_zones?: Zones; placement?: Record<string, Rect>; corners?: Record<string, number>; measures?: Record<string, number> } | undefined>;
  captions: { style: string; keywords: string[] };
  /** Pictures and videos laid over the video (`crates/engine/src/clips/overlay.rs`): the export draws them, nothing here does. */
  overlays?: { asset: string; kind: 'video' | 'image'; start: number; end: number; from?: number; fit?: 'cover' | 'contain'; rect?: Rect; opacity?: number }[];
  /** What is done to the voice ("Clean voice"): the engine's to do, nothing here draws it. */
  voice?: { clean?: 'off' | 'light' | 'strong'; level?: boolean };
  /** Motion moments, drawn here. */
  motion?: Motion[];
  /** The design of those moments; without one each kind is drawn as its reel has it. */
  motion_style?: MotionStyle;
  /** Only the emphasis and sticker effects are drawn here; the rest is the video's. */
  effects?: Effect[];
  /** Set when a style preset was applied: how the captions, the title and the end card differ from the plain ones. */
  recipe?: Recipe;
  /** The moment shown first when the style says so; see `played.ts` for the one rule of whether it plays. */
  best_moment?: BestMoment;
  /** How long the lead is, in seconds. Not in the clip file: only `played` sets it, on the copy of the clip it makes. */
  lead?: number;
  /**
   * What is known of the clip's matte (which pixels are a person; the engine makes it, `crates/engine/src/matte`), when the clip's style draws with one:
   * the stretches of the clip (seconds of the clip, from and to) where it is too poor to put anything behind the speaker. Not in the clip file itself: the
   * engine says it to whoever draws. With none, nothing goes behind the speaker.
   */
  matte?: { poor: [number, number][] };
}

/** The frame every layout is planned on: 1080 wide, and 1920 tall for 9:16 (see {@link canvasOf} for the other shapes). */
export const CANVAS = { width: 1080, height: 1920 } as const;

/** The shape of a video: `9:16` (the usual), `1:1`, `4:5` or `16:9` (a whole recording made tight for YouTube). */
export type Shape = '9:16' | '1:1' | '4:5' | '16:9';

/** How tall the frame is, by the shape a clip's style gives it (`recipe.size`). */
export const HEIGHTS: Record<Shape, number> = { '9:16': 1920, '1:1': 1080, '4:5': 1350, '16:9': 608 };

/** How tall the frame of a shape is (the 9:16 one when there is none, or it is not one of them). */
export const heightOf = (shape: Shape = '9:16'): number => HEIGHTS[shape] ?? CANVAS.height;

/** The frame of a clip: 1080 wide, and as tall as its shape says (9:16 when its style says nothing). */
export function canvasOf(clip: ClipFile): { width: number; height: number } {
  return { width: CANVAS.width, height: heightOf(clip.recipe?.size) };
}

/**
 * How much smaller text is on a wide (16:9) frame. Styles are written for a tall one: on a frame 608 tall their sizes would cover a large part of the
 * picture, so on a wide frame every length of the text is this much of what the style says.
 */
export const textScale = (frame: { width: number; height: number }): number => (frame.width > frame.height * 1.5 ? 0.6 : 1);

/** Where the picture of a part of the clip is on the frame, as its layout planned it; undefined for a layout that shows no one picture, or a clip planned before that was kept. */
export const pictureOf = (clip: ClipFile, part: number): Rect | undefined => {
  const placement = clip.layout_settings[clip.parts[part]?.layout ?? 'auto']?.placement;
  // (A layout that shows the streamer and the game has no one picture: captions and badges go over the game.)
  return placement?.picture ?? placement?.game;
};

export const isObject = (value: unknown): value is Record<string, unknown> => typeof value === 'object' && value !== null && !Array.isArray(value);

/** A clip file as parsed JSON, checked for what drawing needs. */
export function readClipFile(value: unknown, source = 'This clip file'): ClipFile {
  const broken = (reason: string) =>
    new Problem('bad_file', `${source} is broken: ${reason}.`, { fix: 'Make the clip again, or put back an earlier copy of the file.' });
  if (!isObject(value)) throw broken('it is not an object');
  const { id, kept, words, hook, parts, layout_settings: settings, captions, recipe } = value;
  if (recipe !== undefined && !isObject(recipe)) throw broken('its style settings are not an object');
  if (typeof id !== 'string' || !id) throw broken('it has no name');
  // The id names the clip's caption folder (`<out>/<id>`), so it must not be a path.
  if (id === '.' || id === '..' || id.length > 200 || /[\u0000-\u001f\u007f/\\:]/.test(id)) throw broken('its name is not a plain name (it has a slash or an odd character in it)');
  if (!Array.isArray(kept) || kept.length === 0) throw broken('it keeps nothing of the video');
  if (!Array.isArray(words)) throw broken('it has no words');
  if (!isObject(hook) || !Array.isArray(hook.lines) || !Array.isArray(hook.highlight)) throw broken('it has no hook title');
  const opening = (value as Record<string, unknown>).hook_words;
  if (opening !== undefined && (!isObject(opening) || typeof opening.text !== 'string' || typeof opening.seconds !== 'number')) throw broken('its hook words cannot be read');
  if (!Array.isArray(parts) || parts.length === 0) throw broken('it has no parts');
  if (!isObject(settings)) throw broken('it has no layout settings');
  if (!isObject(captions) || typeof captions.style !== 'string' || !Array.isArray(captions.keywords)) throw broken('it has no caption style');
  return value as unknown as ClipFile;
}
