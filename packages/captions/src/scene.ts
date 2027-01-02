// A clip's captions and hook title, ready to draw at any moment of the clip.

import { animation, BESIDE, CLEAN_CHEST, fadeLook, LINE_PLACE, PUNCH_LINE, type Placing, HIGHLIGHT, litWord, place as placeOf, PLACES, POP, SUB_LINE, TITLE_PLACES, titleLook, titlePlace, type Place, type Plan, type TitlePlace } from './animations.ts';
import * as block from './block.ts';
import type { Canvas2D } from './canvas.ts';
import { canvasOf, CANVAS, pictureOf, textScale, type ClipFile, type RecipeCaptions, type Rect, type Zones } from './clipfile.ts';
import { colourOf, effectsOf, missingSticker, peakOf, popScale as emphasisScale, stickerLook, type StickerArt, type Stickers } from './effects.ts';
import { groupWords, pointOf, type Group } from './group.ts';
import { played as playedClip } from './played.ts';
import { drawLeak, LEAK_SECONDS, leakStarts } from './leak.ts';
import { motionDrawing } from './motion.ts';
import { FONT_PAIRS } from './pairs.ts';
import { backdropBehind, contrast, guard, parseColour, READABLE } from './contrast.ts';
import { BADGE_GAP, badgeBox, badgeHeight, badgeLook, badgeSpot, badgeSeconds, drawBadge, drawLogo, drawMarkText, FOLLOW_TEXT, logoSize, markSpot, markTextSize, touchesFace, type Frame } from './moves.ts';
import { Problem } from './problem.ts';
import { keyWord, plain } from './words.ts';
import { branded, cased, scaled, type CaptionStyle, type Pop, type Style, type StyleSet, type TitleStyle } from './styles.ts';
import { drawn, NEWS, pageOf, stickerRoom, type Page, type Ticker } from './template.ts';
import { captionWords, partAt, partRuns, timeline, type PartRun, type Timeline } from './timeline.ts';

export interface SceneOptions {
  /** Frames per second of the picture the text goes over: text appears and changes on these. */
  fps?: number;
  /** Use this style (by name) instead of the one the clip file names. */
  style?: string;
  /** The pictures for the sticker effects, by name; a clip that has a sticker needs it here. */
  stickers?: Stickers;
  /** The picture of the person's logo, when the clip's recipe has one (`ending.logo`): a browser's `Image`, or @napi-rs/canvas's. */
  logo?: StickerArt;
  /** The size of the frame the moves (the follow badge and the logo) are drawn on: what the clip's recipe `size` says (1080 x 1920 for 9:16, 1080 x 1080 for 1:1, 1080 x 1350 for 4:5) unless this says another. */
  frame?: Frame;
}

/** Something on screen from `start` to `end` (seconds of the clip), and where it may sit. */
export interface Shown {
  kind: 'caption' | 'title' | 'sticker' | 'badge' | 'logo' | 'leak' | 'motion';
  start: number;
  end: number;
  /** The words as they are written on screen. */
  text: string;
  words: string[];
  zone: Rect;
  /** The part of the clip (its layout) it is in. */
  part: number;
  /** Where a sticker that was put clear of the faces is on the frame. */
  box?: Rect;
  /** It is drawn behind the speaker: the person is put back over it from the clip's matte. */
  behind?: true;
}

/** Which of what is on screen: everything (as one picture), only what goes behind the speaker, or only the rest. */
export type Layer = 'all' | 'behind' | 'front';

export interface Scene {
  style: Style;
  fps: number;
  /** Seconds of the clip. */
  duration: number;
  /** The groups of caption words and the pieces of the title, in the order they appear. */
  shown: Shown[];
  /** Says what is on screen at `t` and how: equal for two moments exactly when their pictures are. `''` when nothing is. */
  keyAt(t: number, layer?: Layer): string;
  /** Clears `ctx` and draws what is on screen at `t` (seconds of the clip). Not the ticker, if the clip has one: it is drawn apart, so that this picture does not change with it. */
  draw(ctx: Canvas2D, t: number, layer?: Layer): void;
  /** The motion moments (their places in the clip's `motion`) that are not drawn: there is no room to read them in. */
  crowded: number[];
  /** Whether anything of the clip goes behind the speaker (and so is drawn as a layer of its own for the export). */
  layered: boolean;
  /** What moves on its own along the bottom of the frame (the news card's ticker), under what `draw` draws; undefined when the clip has none. */
  ticker?: Ticker;
  /** The stretches of the clip in which the picture does not change, as `[start, end)`, in order. */
  changes(layer?: Layer): { start: number; end: number; key: string }[];
}

/** Floating point noise in times that sit on the frame grid. */
const EPS = 1e-6;
/** How far captions that keep off faces stay from one, in pixels of the frame. */
const FACE_GAP = 12;
/** The height of the strip of the picture a line of captions is read over, round the middle of its zone. */
const LINE = 120;

/** How a thing looks at one moment: its scale (the pop) and, for each word, 0 hidden, 1 coming in, 2 there. */
interface View {
  scale: number;
  steps: number[];
  /** For each word of a caption: how it stands out, when it does. */
  marks?: (block.Emphasis | null)[];
  /** When it is drawn (seconds of the clip), for what moves with the time (a ticker). */
  at?: number;
  /** A sticker's turn (radians) and opacity. */
  turn?: number;
  opacity?: number;
}

interface Item {
  shown: Shown;
  state(t: number): { key: string; view: View };
  paint(ctx: Canvas2D, view: View): void;
}

const norm = (text: string) => [...text.toLowerCase()].filter((ch) => /[\p{L}\p{N}%]/u.test(ch)).join('');

const overlap = (a: Rect, b: Rect): boolean => a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height;

/** The scale of a pop `after` seconds since the text came on. */
function stylePop(pop: Pop | null, after: number): number {
  let scale = 1;
  if (pop) for (const [at, to] of pop) if (at <= after + EPS) scale = to;
  return scale;
}

function zonesOf(clip: ClipFile, part: number): Zones {
  const layout = clip.parts[part]?.layout ?? 'auto';
  const zones = clip.layout_settings[layout]?.safe_zones;
  if (!zones) {
    throw new Problem('no_layouts', `The clip ${clip.id} has no room planned for its captions: its layout "${layout}" has no safe zones.`, {
      fix: 'Plan the layouts first.',
      subject: clip.id,
    });
  }
  return zones;
}

/** The room the title of a part has; for a sticker, where the sticker goes (the top of the frame when the layout has room there). */
function titleRoom(clip: ClipFile, part: number): Rect {
  const zones = zonesOf(clip, part);
  if (clip.recipe?.template) return pageOf(clip.recipe.template) ? zones.title : stickerRoom(zones).zone;
  return titleZone(clip, part);
}

/**
 * The room of the clip's title in a part. A title with a place of its own (`recipe.title.place`) is there: at the top of the frame (the room the layout
 * planned, when that is in the top third of the frame), or over the picture (`titleAt`). One with none is where it always was: a look that is drawn over
 * the picture there, every other in the room the layout planned.
 */
function titleZone(clip: ClipFile, part: number): Rect {
  const zones = zonesOf(clip, part);
  const title = clip.recipe?.title;
  const own = title && title.mode !== 'off' && title.place !== undefined ? titlePlace(title.place) : undefined;
  if (own === 'top' && zones.title.y + zones.title.height / 2 < canvasOf(clip).height / 3) return zones.title;
  if (own !== undefined) {
    const placed = titleAt(clip, part, own);
    // The captions move clear of a title that was placed. Where that would leave them less than a line to be written in (a face above the title, the
    // bottom of the picture under it), the title goes back to the room the layout planned, and the captions keep theirs.
    const captions = clip.recipe?.captions;
    if (placed !== zones.title && !captions?.off && !clip.recipe?.template) {
      const room = captionZone(clip, part, placeOf(captions?.place), placed);
      if (room.height < CAPTIONS_LEAST) return zones.title;
    }
    return placed;
  }
  const over = title?.mode === 'bar' && title.look ? titleLook(title.look).over : undefined;
  return over === undefined ? zones.title : titleOver(clip, part, over);
}

/** The highest and the lowest edge of the faces. */
const facesSpan = (faces: Rect[]): { top: number; bottom: number } => ({ top: Math.min(...faces.map((face) => face.y)), bottom: Math.max(...faces.map((face) => face.y + face.height)) });

/**
 * Whether a part of a clean video shows the whole of its picture in the middle of the frame (a title card of the source's own, which is not to be
 * cropped): its words are then under the picture, where the layout planned them, not over it.
 */
function fitted(clip: ClipFile, part: number): boolean {
  const picture = pictureOf(clip, part);
  return isClean(clip) && !!picture && picture.height < 0.6 * canvasOf(clip).height;
}

/** Where a clip's captions go: as its style says, but `chest` is the clean look's own there. */
const spot = (clip: ClipFile, where: Place): Place | Placing => (isClean(clip) && where === 'chest' ? CLEAN_CHEST : where);

/**
 * The room for the captions of a part of the clip. `below` is the one the layout planned. The other places put it over the picture (round
 * a share of the picture's height, no lower than planned), and clear of the room the title has when the clip has one. What else a place does (a room
 * of its own height, keeping off the faces) is in its row of `PLACES`.
 */
function captionZone(clip: ClipFile, part: number, where: Place | Placing, givenTitle?: Rect): Rect {
  const { captions } = zonesOf(clip, part);
  const picture = pictureOf(clip, part);
  if (where === 'below' || !picture || fitted(clip, part)) return captions;
  // (`givenTitle`: the room the title would have, when it is being decided where the title goes.)
  const title = givenTitle ?? titleRoom(clip, part);
  const lowest = captions.y + captions.height;
  const placing = typeof where === 'string' ? PLACES[where] : where;
  if (placing.behind) {
    // Across the picture at the height of the head: the biggest face of the part, or a share of the picture where no face is known.
    const faces = clip.parts[part]?.faces ?? [];
    const face = faces.length ? faces.reduce((best, one) => (one.width * one.height > best.width * best.height ? one : best)) : null;
    const tall = Math.round(placing.behind.share * picture.height);
    const middle = face ? face.y + face.height / 2 : picture.y + placing.at * picture.height;
    const inset = Math.round(placing.behind.margin * picture.width);
    return { x: picture.x + inset, y: Math.min(Math.max(picture.y, middle - tall / 2), picture.y + picture.height - tall), width: picture.width - 2 * inset, height: tall };
  }
  let height = placing.fixed ?? Math.min(captions.height, placing.room ?? captions.height);
  const titled = clip.recipe?.template || clip.recipe?.title?.mode !== 'off';
  let y = Math.min(Math.max(0, picture.y + placing.at * picture.height - height / 2), lowest - height);
  if (titled && y < title.y + title.height && y + height > title.y) {
    y = title.y + title.height + height <= lowest ? title.y + title.height : Math.max(0, title.y - height);
  }
  const seen = placing.clearOfFaces || placing.underFaces ? (clip.parts[part]?.faces ?? []) : [];
  const faces = placing.grow ? seen.map((face) => ({ ...face, height: Math.round(face.height * (1 + placing.grow!)) })) : seen;
  if (placing.beside && faces.length) {
    // The widest free room level with the faces, inside the picture: left of them, between two of them, or right of them.
    const across = [...faces].sort((a, b) => a.x - b.x);
    const rooms: { x: number; width: number }[] = [];
    let from = picture.x + BESIDE.edge;
    for (const face of across) {
      rooms.push({ x: from, width: face.x - BESIDE.gap - from });
      from = Math.max(from, face.x + face.width + BESIDE.gap);
    }
    rooms.push({ x: from, width: picture.x + picture.width - BESIDE.edge - from });
    const room = rooms.reduce((best, one) => (one.width > best.width ? one : best));
    if (room.width >= BESIDE.least) {
      const span = facesSpan(faces);
      const middle = (span.top + span.bottom) / 2;
      const top = Math.min(Math.max(picture.y, middle - height / 2), Math.max(picture.y, picture.y + picture.height - height));
      return { x: room.x, y: top, width: room.width, height };
    }
  }
  if (touchesFace({ ...captions, y, height }, faces, FACE_GAP)) {
    const floor = titled && title.y + title.height <= y + height ? title.y + title.height : 0;
    const span = facesSpan(faces);
    const above = span.top - FACE_GAP - height;
    const below = span.bottom + FACE_GAP;
    // Above the faces when there is room (not for a place that only goes under them), else under them when there is room there.
    if (!placing.underFaces && above >= floor) y = above;
    else if (below + height <= lowest) y = below;
    else if (placing.fixed) {
      // A room of a fixed height that fits neither way is made as tall as the bigger free band, so that it is never on a face.
      const [over, under] = [span.top - FACE_GAP - floor, lowest - below];
      height = Math.max(0, Math.max(over, under));
      y = over >= under ? floor : below;
    }
  }
  // A title that was given a place over the picture may be where the faces sent the captions: they go under it, in what room is left there.
  const placedTitle = clip.recipe?.title && clip.recipe.title.mode !== 'off' && clip.recipe.title.place !== undefined && !clip.recipe.template;
  if (placedTitle && y < title.y + title.height && y + height > title.y) {
    const under = title.y + title.height;
    if (under + height <= lowest) y = under;
    else if (title.y - height >= 0 && !touchesFace({ ...captions, y: title.y - height, height }, faces, FACE_GAP)) y = title.y - height;
    else [y, height] = [under, Math.max(0, lowest - under)];
  }
  return { ...captions, y, height };
}

const lookOf = (style: CaptionStyle | TitleStyle): block.Look => ({
  outline: style.outline,
  shadow: style.shadow,
  box: style.box,
  glow: style.glow,
  lineGap: style.lineGap,
  ...(style.slant ? { slant: style.slant } : {}),
  ...('gradient' in style && style.gradient ? { gradient: style.gradient } : {}),
  ...('justify' in style && style.justify ? { justify: true } : {}),
  ...('align' in style && style.align ? { align: style.align } : {}),
});

/**
 * Text that is laid out the first time it is drawn: wrapped to its zone, shrunk if it is still too
 * big for the zone, and placed in it as the style says (0 at the top, 1 at the bottom).
 */
function placed(zone: Rect, anchor: number, wrap: boolean, paragraphs: block.Run[][], look: block.Look, mostLines?: number, fill = false, column = Infinity, above?: { room: (ctx: Canvas2D) => number; top: number }) {
  let made: { laid: block.Laid; scale: number; cx: number; cy: number; height: number } | null = null;
  return {
    /** Where the top edge of the block is, once it is laid out (it is when it has been painted). */
    top: (): number | null => (made ? made.cy - made.height / 2 : null),
    paint(ctx: Canvas2D, scale: number, opacity: (index: number) => number, emphasis?: (index: number) => block.Emphasis | null) {
      if (!made) {
        let laid = block.layout(ctx, paragraphs, look, wrap ? Math.min(zone.width, column) - 2 * block.reachOf(look) : null);
        // Text that may have only so many lines is laid out wider until it has, and is then made smaller to fit the zone's width.
        for (let wider = 1.1; wrap && mostLines !== undefined && laid.lines.length > mostLines && wider < 2.55; wider += 0.1) {
          laid = block.layout(ctx, paragraphs, look, (zone.width - 2 * block.reachOf(look)) * wider);
        }
        const ink = block.inkSize(laid);
        const within = (room: { y: number; height: number }) => {
          // A block that fills its room is made bigger to its width too, not only smaller.
          const fit = Math.min(fill ? Infinity : 1, zone.width / ink.width, room.height / ink.height);
          // Lines that start at the left start at the left of the room.
          const cx = look.align === 'left' ? zone.x + (ink.width * fit) / 2 : zone.x + zone.width / 2;
          return { laid, scale: fit, cx, cy: room.y + anchor * (room.height - ink.height * fit) + (ink.height * fit) / 2, height: ink.height * fit };
        };
        made = within(zone);
        // What is drawn over the block (a row of emoji) has to stay under `above.top`: a block that would push it higher is placed again in the
        // room that is left under it.
        const room = above?.room(ctx) ?? 0;
        if (above && made.cy - made.height / 2 - room < above.top) {
          const y = above.top + room;
          made = within({ y, height: Math.max(1, zone.y + zone.height - y) });
        }
      }
      block.draw(ctx, made.laid, look, made.cx, made.cy, made.scale * scale, opacity, emphasis);
    },
  };
}

/** Whether the clip's matte can be drawn with all through `start` to `end` (seconds of the clip): it has one, and no poor stretch of it touches them. */
function stands(clip: ClipFile, start: number, end: number): boolean {
  return clip.matte !== undefined && !clip.matte.poor.some(([from, to]) => from < end && start < to);
}

type Snap = (seconds: number) => number;

/** A stretch of the clip (its own clock) in which the words said pop, and how. */
interface Mark {
  from: number;
  to: number;
  peak: number;
  colour: string;
  /** The words said in it are written as one glowing line low on the picture, in place of their captions (`PUNCH_LINE`). */
  line: boolean;
}

/** The caption style of a big moment's line: the style's own letters, bigger, in the moment's colour with a glow, on one line that is written out word by word. */
function lineStyle(own: CaptionStyle, colour: string, by: number): CaptionStyle {
  const { tail: _tail, gradient: _gradient, perLine: _perLine, column: _column, justify: _justify, align: _align, fill: _fill, most: _most, highlight: _highlight, ...rest } = own;
  return {
    ...rest,
    size: PUNCH_LINE.size * by,
    case: 'upper',
    colour,
    speakerColours: null,
    keyword: null,
    box: null,
    glow: { ...PUNCH_LINE.glow, blur: PUNCH_LINE.glow.blur * by, words: 'all', colour },
    wrap: false,
    mode: 'phrase',
    words: PUNCH_LINE.words,
    chars: PUNCH_LINE.chars,
    reveal: PUNCH_LINE.reveal,
    pop: null,
    anchor: 0.5,
  };
}

/**
 * The look of a group's text: the style's, with a dark outline added when a colour of the text is close in lightness to the picture
 * behind it (a style with a box of its own is left, the box is the contrast).
 */
function readable(clip: ClipFile, group: Group, zone: Rect, style: CaptionStyle, runs: block.Run[], flat: Page | null): block.Look {
  const look = lookOf(style);
  if (style.box || group.words.length === 0) return look;
  const middle = zone.y + zone.height / 2;
  // On a card the captions are on its page, a plain colour; over the picture they are read against the picture's colours.
  // The backdrop is told in seconds of the source and the words in the clip's: the kept part a word is in says where that is in the source.
  const spans = timeline(clip.kept).spans;
  const inSource = (word: Group['words'][number], time: number) => clip.kept[word.span]!.start + time - spans[word.span]!.start;
  const [first, last] = [group.words[0]!, group.words[group.words.length - 1]!];
  const behind = flat ? parseColour(flat.colour) : backdropBehind(clip, group.part, inSource(first, first.start), inSource(last, last.end), middle - LINE / 2, middle + LINE / 2);
  const outline = guard([...new Set(runs.map((run) => run.colour))], style.size, behind);
  if (!outline) return look;
  return { ...look, outline, shadow: look.shadow ?? { dx: 0, dy: 3, blur: 10, colour: 'rgba(0,0,0,0.85)' } };
}

/** What an animation does beyond the style's own (`createScene`): whether the spoken word is lit, and the pop each word has as it is said. */
interface Moves {
  lit: boolean;
  wordPop: Pop | null;
  /** A group fades in over this many seconds (0: it is there at once). */
  fade: number;
}

/** Captions that do nothing as they come. */
const STILL: Moves = { lit: false, wordPop: null, fade: 0 };

/** `named`: the name of the caption style the clip is drawn in (a place can sit a style's words in its own way). */
function captionItems(clip: ClipFile, style: CaptionStyle, groups: Group[], snap: Snap, marks: Mark[], where: Place | Placing, moves: Moves, flat: Page | null, named: string): Item[] {
  const keywords = new Set(clip.captions.keywords.map(norm));
  const clean = isClean(clip);
  const balance = isTightened(clip);
  const light = litWord(style);
  const wordPeak = moves.wordPop ? Math.max(...moves.wordPop.map(([, scale]) => scale)) : 1;
  return groups.map((group): Item => {
    // Words that go behind the speaker do so only where the clip's matte can be drawn with: elsewhere they are placed as the place says for that case.
    const placing = typeof where === 'string' && where !== 'below' ? PLACES[where] : null;
    const behind = placing?.behind !== undefined && stands(clip, group.start, group.end);
    const zone = captionZone(clip, group.part, placing?.behind && !behind ? placing.behind.otherwise : where);
    const anchor = (behind ? placing?.behind?.anchors?.[named] : undefined) ?? style.anchor;
    // The lit word stands out instead of the keyword. The clean look highlights one word of every line: the one chosen for it,
    // else the one its own rules find.
    // A hollow word is a rare thing: only a chosen one is.
    const chosen = group.words.findIndex((word) => keywords.has(norm(word.text)));
    const keyword = style.keyword && (moves.lit ? -1 : chosen >= 0 || !clean || style.keyword.hollow ? chosen : pointOf(group.words.map((word) => word.text)));
    // A word is emphasised when the middle of it is said inside one of the stretches.
    const stressed = group.words.map((word) => marks.find((mark) => (word.start + word.end) / 2 >= mark.from - EPS && (word.start + word.end) / 2 <= mark.to + EPS) ?? null);
    // A style that lights words on a box puts its keyword on one too.
    const boxed = style.highlight?.box && !moves.lit && typeof keyword === 'number' && keyword >= 0 ? keyword : -1;
    const popping = stressed.some(Boolean) || moves.lit || moves.wordPop !== null || boxed >= 0;
    // The clean look's words have no full stops or commas, as its reels have none.
    const texts = group.words.map((word) => cased(clean ? word.text.replace(/(?<=.)[.,;:]+$/u, '') : word.text, style.case));
    const runs: block.Run[] = texts.map((text, index) => {
      const special = style.keyword !== null && index === keyword;
      return {
        text,
        font: (special && style.keyword?.font) || style.font,
        size: (special && style.keyword?.size) || style.size,
        colour: special && style.keyword ? style.keyword.colour : (group.speaker && style.speakerColours?.[group.speaker]) || style.colour,
        ...(special && style.keyword?.hollow ? { hollow: true } : {}),
        glows: style.glow !== null && (style.glow.words === 'all' || special),
        // Room for the pop, so that the word jumps over its own space and not over the words round it.
        peak: Math.max(stressed[index]?.peak ?? 1, wordPeak),
        // And for the box the word may be put on when it is lit.
        pad: moves.lit || index === boxed ? light.box?.padX : undefined,
      };
    });
    // A style with a tail puts the last words of the group on a line of their own, bigger: one word of a short group, and never all of a longer one.
    const paragraphs: block.Run[][] = [];
    const tail = style.tail;
    if (tail && !(tail.sameLine && runs.length < 2)) {
      const split = runs.length - (runs.length <= 2 ? 1 : Math.min(tail.words, runs.length - 1));
      for (const run of runs.slice(split)) {
        run.size = tail.size;
        run.colour = tail.colour ?? run.colour;
        run.font = tail.font ?? run.font;
        run.plain = tail.colour !== null;
        // A handwritten word's strokes swing past its own width: room for them at each side.
        if (tail.font) run.pad = Math.round(tail.size * 0.1);
        if (tail.case) run.text = cased(run.text, tail.case);
      }
      paragraphs.push(...(tail.sameLine ? [runs] : [runs.slice(0, split), runs.slice(split)].filter((line) => line.length > 0)));
    } else if (style.perLine) {
      // So many words to a line.
      for (let at = 0; at < runs.length; at += style.perLine) paragraphs.push(runs.slice(at, at + style.perLine));
    } else {
      // A keyword on a line of its own splits the group into lines: its own, and those of the words around it.
      for (const [index, run] of runs.entries()) {
        const own = style.keyword?.ownLine === true && index === keyword;
        const last = paragraphs[paragraphs.length - 1];
        const lastIsOwn = style.keyword?.ownLine === true && index - 1 === keyword;
        if (last && !own && !lastIsOwn) last.push(run);
        else paragraphs.push([run]);
      }
    }
    const reveal = group.words.map((word, index) => (index === 0 ? 0 : snap(word.start) - group.start));
    const look = readable(clip, group, zone, style, runs, flat);
    const text = placed(zone, anchor, style.wrap, paragraphs, balance ? { ...look, balance } : look, undefined, style.fill, style.column);
    const id = `c${group.at.start.toFixed(3)}`;
    return {
      shown: { kind: 'caption', start: group.start, end: group.end, text: texts.join(' '), words: texts, zone, part: group.part, ...(behind ? { behind: true as const } : {}) },
      state(t) {
        const after = t - group.start;
        const steps = style.reveal
          ? reveal.map((at) => (after < at - EPS ? 0 : after < at + style.reveal!.seconds - EPS ? 1 : 2))
          : reveal.map(() => 2);
        const soft = moves.fade > 0 ? fadeLook(after, moves.fade) : null;
        const scale = stylePop(style.pop, after) * (soft?.scale ?? 1);
        // Each emphasised word jumps when it is said (to the frame, like the group appears), and keeps its colour from then on.
        // A word that pops as it comes in does so with the style's pop; the word being said is lit.
        const said = group.words.map((word) => snap(word.start));
        const spoken = moves.lit ? Math.max(0, said.findLastIndex((at) => at <= t + EPS)) : -1;
        const marked = popping
          ? stressed.map((mark, index): block.Emphasis | null => {
              const own = mark && t >= said[index]! - EPS ? { scale: Math.round(emphasisScale(mark.peak, t - said[index]!) * 500) / 500, colour: mark.colour } : null;
              const scale = moves.wordPop ? stylePop(moves.wordPop, t - said[index]!) : 1;
              if (index === spoken || index === boxed) return { scale, colour: light.box ? light.ink : light.colour, box: light.box && { colour: light.colour, ...light.box } };
              return scale === 1 ? own : { scale: scale * (own?.scale ?? 1), colour: own?.colour ?? null };
            })
          : undefined;
        const emphasis = marked ? `|${marked.map((one) => (one ? `${one.scale}${one.colour}${one.box ? 'b' : ''}` : '-')).join(',')}` : '';
        return { key: `${id}|${scale}|${steps.join('')}${emphasis}${soft ? `|${soft.opacity}` : ''}`, view: { scale, steps, marks: marked, ...(soft ? { opacity: soft.opacity } : {}) } };
      },
      paint: (ctx, view) => text.paint(ctx, view.scale, (index) => [0, style.reveal?.dim ?? 1, 1][view.steps[index] ?? 2]! * (view.opacity ?? 1), view.marks ? (index) => view.marks![index] ?? null : undefined),
    };
  });
}

/** The index of the longest word, for a title bar whose clip has no word marked: one word in the bar's colour is what makes it a bar. */
function longest(words: string[]): number {
  return words.reduce((best, word, index) => (word.length > words[best]!.length ? index : best), 0);
}

/** The words of a title as two lines, cut where the two are nearest in length. */
function halves(words: string[]): string[][] {
  const length = (from: number, to: number) => words.slice(from, to).join(' ').length;
  let cut = 1;
  for (let at = 2; at < words.length; at++) {
    if (Math.abs(length(0, at) - length(at, words.length)) < Math.abs(length(0, cut) - length(cut, words.length))) cut = at;
  }
  return [words.slice(0, cut), words.slice(cut)];
}

/** The least height of the captions' room next to a title that was placed (pixels of the frame): a line of captions and a little air. */
const CAPTIONS_LEAST = 130;

/** How tall the room of a title over the picture is (pixels of the frame). */
const TITLE_OVER = 230;

/** The room of a title that sits over the picture: its middle at a share of the picture's height, under the lowest face when it would touch one, or above the faces, and never on one. */
function titleOver(clip: ClipFile, part: number, at: number): Rect {
  const zones = zonesOf(clip, part);
  const picture = pictureOf(clip, part);
  if (!picture) return zones.title;
  const floor = picture.y + picture.height;
  const zone = { x: zones.captions.x, width: zones.captions.width, height: TITLE_OVER, y: Math.min(picture.y + at * picture.height - TITLE_OVER / 2, floor - TITLE_OVER) };
  const faces = clip.parts[part]?.faces ?? [];
  if (!touchesFace(zone, faces, FACE_GAP)) return zone;
  // Under the face, in what is left of the picture there; where that is too little for a title, above the face, in what is left there.
  const span = facesSpan(faces);
  const [under, over] = [floor - (span.bottom + FACE_GAP), span.top - FACE_GAP - picture.y];
  if (under >= TITLE_OVER || under >= over) return { ...zone, y: span.bottom + FACE_GAP, height: Math.max(0, Math.min(TITLE_OVER, under)) };
  const height = Math.max(0, Math.min(TITLE_OVER, over));
  return { ...zone, y: span.top - FACE_GAP - height, height };
}

/** The least height of a room a title over the picture is written in (smaller than usual): with less than this free, it goes elsewhere. */
const TITLE_LEAST = 120;

/**
 * The room of a title that was put over the picture (`TITLE_PLACES`): its middle at the place's share of the picture's height. It is never on a face, and
 * never on captions that are planned on the picture under it (captions in any other place move clear of the title themselves, `captionZone`). When one of
 * those is where it would be it moves to the nearest free room inside the place's band of the picture, written smaller when the band has no room for a
 * whole title; then to the nearest free room anywhere on the picture; and with no room there at all it is in the room the layout planned.
 */
function titleAt(clip: ClipFile, part: number, where: TitlePlace): Rect {
  const zones = zonesOf(clip, part);
  const picture = pictureOf(clip, part);
  if (!picture) return zones.title;
  const { at, from, to } = TITLE_PLACES[where];
  const [top, floor] = [picture.y, picture.y + picture.height];
  // What is in the way, as bands across the frame: each face with its gap, and the captions' own room when they are on the picture under the title.
  const taken: [number, number][] = (clip.parts[part]?.faces ?? []).map((face) => [face.y - FACE_GAP, face.y + face.height + FACE_GAP]);
  const captions = zones.captions;
  const below = !clip.recipe?.captions?.off && placeOf(clip.recipe?.captions?.place) === 'below';
  if (below && captions.y < floor && captions.y + captions.height > top) taken.push([captions.y, captions.y + captions.height]);
  taken.sort((a, b) => a[0] - b[0]);
  /** The free stretches between `lo` and `hi`. */
  const free = (lo: number, hi: number): [number, number][] => {
    const found: [number, number][] = [];
    let start = lo;
    for (const [a, b] of taken) {
      if (a > start) found.push([start, Math.min(a, hi)]);
      start = Math.max(start, b);
      if (start >= hi) break;
    }
    if (start < hi) found.push([start, hi]);
    return found.filter(([a, b]) => b - a > 0);
  };
  const wanted = top + at * picture.height;
  const base = { x: captions.x, width: captions.width };
  const bands: [number, number][] = [[top + from * picture.height, top + to * picture.height], [top, floor]];
  for (const [lo, hi] of bands) {
    const open = free(lo, hi);
    const height = Math.min(TITLE_OVER, hi - lo);
    const rooms = open.filter(([a, b]) => b - a >= height);
    if (rooms.length > 0) {
      // The room that lets the title sit nearest to where it was wanted.
      const spot = (room: [number, number]) => Math.min(Math.max(wanted - height / 2, room[0]), room[1] - height);
      const best = rooms.reduce((nearest, room) => (Math.abs(spot(room) + height / 2 - wanted) < Math.abs(spot(nearest) + height / 2 - wanted) ? room : nearest));
      return { ...base, y: spot(best), height };
    }
    // No room for a whole title: the tallest that is left, when a smaller title can be read in it.
    const tallest = open.reduce<[number, number] | null>((most, room) => (!most || room[1] - room[0] > most[1] - most[0] ? room : most), null);
    if (tallest && tallest[1] - tallest[0] >= TITLE_LEAST) return { ...base, y: tallest[0], height: tallest[1] - tallest[0] };
  }
  return zones.title;
}

/** How much larger than the title the hook's words are, and the most lines they take. */
const HOOK_LARGER = 1.25;
const HOOK_LINES = 3;
/** How far apart (a share of the frame's height) two parts may put the hook's words for them to stay in one place all the same. */
const HOOK_STILL = 0.025;

/**
 * The band of a style that has one (`TitleStyle.band`), as shares of the frame's height: how tall it is, how far under the middle of the captions it
 * starts, and the lowest its bottom edge may be (what Instagram writes over a reel starts below that).
 */
const BAND = { height: 0.104, under: 0.047, lowest: 0.84, top: 0.06 };
/** The room kept at each side of the band's words, in pixels of the frame. */
const BAND_SIDE = 60;

/** Where the band goes in a part: across the frame under the captions; with no room there, over them; with none there either (a face), near the top. */
function bandZone(clip: ClipFile, part: number, where: Place | Placing): Rect {
  const frame = canvasOf(clip);
  const by = textScale(frame);
  // (On a wide frame the words are far taller for its height than `under` was measured for: there it goes by the size of the words.)
  const [height, away] = [Math.round(BAND.height * frame.height), Math.round(by === 1 ? BAND.under * frame.height : BAND.under * CANVAS.height * by)];
  const captions = captionZone(clip, part, where);
  const middle = Math.round(captions.y + captions.height / 2);
  const band = (y: number): Rect => ({ x: 0, y, width: frame.width, height });
  if (middle + away + height <= BAND.lowest * frame.height) return band(middle + away);
  const over = band(middle - away - height);
  // Over a whole picture it would be on the picture itself.
  return over.y >= 0 && !fitted(clip, part) && !touchesFace(over, clip.parts[part]?.faces ?? [], FACE_GAP) ? over : band(Math.round(BAND.top * frame.height));
}

/** Until when the hook's words are on screen (seconds of the video as played); 0 when there are none. */
const hookEnd = (clip: ClipFile, duration: number, snap: Snap) => (clip.hook_words ? Math.min(duration, snap(clip.hook_words.seconds)) : 0);

/** The hook's words on the first seconds of the video, large, in the title's room (or on the style's band); the title comes after them. */
function hookItems(clip: ClipFile, style: TitleStyle, parts: PartRun[], duration: number, snap: Snap, where: Place | Placing): Item[] {
  const end = hookEnd(clip, duration, snap);
  const words = (clip.hook_words?.text ?? '').split(/\s+/).filter(Boolean);
  if (end <= 0 || words.length === 0) return [];
  const key = keyWord(words.map((word) => word.toUpperCase()));
  let lit = false;
  const items: Item[] = [];
  const shown = parts.flatMap((run) => {
    const [from, to] = [Math.max(0, run.start), Math.min(end, run.end)];
    return to - from <= EPS ? [] : [{ part: run.part, from, to, zone: style.band ? bandZone(clip, run.part, where) : titleZone(clip, run.part) }];
  });
  // Parts that would move the words only a little (a face sits a bit lower after a camera cut) leave them where the lowest of those places is; a part
  // far from them has its own place.
  const near = HOOK_STILL * canvasOf(clip).height;
  const places: number[] = [];
  for (const y of shown.map((one) => one.zone.y).sort((a, b) => b - a)) if (!places.length || places.at(-1)! - y > near) places.push(y);
  for (const { part, from, to, zone: own } of shown) {
    const zone = { ...own, y: places.find((y) => y - own.y <= near)! };
    const size = Math.round((style.sizeIn?.[clip.parts[part]?.layout ?? ''] ?? style.size) * HOOK_LARGER);
    lit = false;
    const line = words.map((word): block.Run => {
      const marked = !lit && plain(word.toUpperCase()) === key;
      lit ||= marked;
      return { text: cased(word, style.case), font: style.font, size, colour: (marked && style.highlight) || style.colour, glows: style.glow !== null && (style.glow.words === 'all' || marked) };
    });
    const room = style.band ? { ...zone, x: zone.x + BAND_SIDE, width: zone.width - 2 * BAND_SIDE } : zone;
    const text = placed(room, style.anchor, true, [line], { ...lookOf(style), balance: true }, HOOK_LINES);
    items.push({
      shown: { kind: 'title', start: from, end: to, text: words.join(' '), words, zone, part },
      state(t) {
        const scale = stylePop(style.pop, t);
        return { key: `h${part}|${scale}`, view: { scale, steps: [] } };
      },
      paint: (ctx, view) => {
        if (style.band) {
          const shade = ctx.createLinearGradient(0, zone.y, 0, zone.y + zone.height);
          shade.addColorStop(0, style.band[0]);
          shade.addColorStop(1, style.band[1]);
          ctx.save();
          ctx.fillStyle = shade;
          ctx.fillRect(zone.x, zone.y, zone.width, zone.height);
          ctx.restore();
        }
        text.paint(ctx, view.scale, () => 1);
      },
    });
  }
  return items;
}

function titleItems(clip: ClipFile, own: TitleStyle, parts: PartRun[], duration: number, snap: Snap, stickers: Stickers | undefined): Item[] {
  const setting = clip.recipe?.title;
  if (setting?.mode === 'off') return [];
  // A title bar is on screen from the first frame to the last, not for the first seconds; its text is the clip's hook unless it has its own.
  const bar = setting?.mode === 'bar' ? setting : null;
  // A bar with a look of its own is drawn in it, whatever the caption style's title is.
  const look = bar?.look ? titleLook(bar.look) : null;
  const style = look?.style ?? own;
  const second = setting?.mode === 'sub' ? setting.text.split(/\s+/).filter(Boolean) : [];
  // A look that shows the short title is one short line: the clip's short title when it has one, else its full title on the lines the look allows.
  const short = look?.short && !bar?.text ? clip.hook.short?.trim() : undefined;
  const written = (bar?.text ? [bar.text] : short ? [short] : clip.hook.lines).map((line) => line.split(/\s+/).filter(Boolean));
  const words = written.flat();
  // A look of two lines cuts a title that is one line (or more than two) where its halves are nearest in length.
  const lines = look?.split && words.length > 1 && written.length !== 2 ? halves(words) : written;
  if (words.length === 0) return [];
  // The words in colour are counted over the full title, so a short title has its longest word in colour instead.
  const marked = bar?.text ? bar.highlight : short ? undefined : bar?.highlight ?? clip.hook.highlight;
  const highlighted = new Set(marked?.length ? marked : bar ? [longest(words)] : []);
  const emoji = bar?.emoji;
  const art = emoji ? stickers?.get(emoji) : undefined;
  if (emoji && art === undefined) throw missingSticker(emoji, stickers?.keys() ?? []);
  // (After the hook's words, when the video opens with them.)
  const after = hookEnd(clip, duration, snap);
  const start = bar ? after : snap(style.start) + after;
  // (A title that is not a bar stays up as long as it would have on the clip: the lead comes before.)
  const end = bar ? duration : Math.min(duration, snap(style.until) + (clip.lead ?? 0) + after);
  const items: Item[] = [];
  for (const run of parts) {
    const part = run.part;
    const from = Math.max(start, run.start);
    const to = Math.min(end, run.end);
    if (to - from <= EPS) continue;
    const zone = titleZone(clip, part);
    // The style may have another size for the title in this part's layout.
    const size = style.sizeIn?.[clip.parts[part]?.layout ?? ''] ?? style.size;
    let counter = 0;
    const paragraphs = lines.map((line) =>
      line.map((word): block.Run => {
        const lit = highlighted.has(counter++);
        return {
          text: cased(word, style.case),
          font: style.font,
          size,
          colour: (lit && style.highlight) || style.colour,
          glows: style.glow !== null && (style.glow.words === 'all' || lit),
        };
      }),
    );
    // The last line of a look that has its own colour for it, with the mark written after it.
    if (look?.last) {
      const end = paragraphs[paragraphs.length - 1]!;
      if (look.last.mark) end.push({ text: look.last.mark, font: style.font, size, colour: look.last.colour, glows: false });
      for (const run of end) Object.assign(run, { colour: look.last.colour, glows: style.glow !== null });
    }
    // The second line is smaller, in its own colour when the style has one for it.
    const line = style.sub ?? SUB_LINE;
    if (second.length) {
      paragraphs.push(second.map((word): block.Run => ({ text: cased(word, style.case), font: style.font, size: Math.round(size * line.size), colour: line.colour ?? style.colour, glows: false })));
    }
    // The emoji is at the end of the last line, or (a look with a crown) in a row above the title.
    const crown = art !== undefined && look?.crown ? look.crown : 0;
    if (art !== undefined && !crown) paragraphs[paragraphs.length - 1]!.push({ text: '', font: style.font, size, colour: style.colour, glows: false, image: art });
    // A title that was moved over the picture is in the middle of its room; one in the room the layout planned sits in it as its style says.
    const moved = zone !== zonesOf(clip, part).title && setting?.place !== undefined;
    // The row of emoji over the title stays inside the title's room when the title is over the picture (the room is clear of the faces, the picture
    // above it is not) or has a picture above its room (the camera over the seam), and inside the frame when the title is where the layout planned
    // it on the background.
    const covered = moved || Object.values(clip.layout_settings[clip.parts[part]?.layout ?? 'auto']?.placement ?? {}).some((piece) => piece.y < zone.y);
    let row: block.Laid | null = null;
    const rowOf = (ctx: Canvas2D) => (row ??= block.layout(ctx, [Array.from({ length: crown }, (): block.Run => ({ text: '', font: style.font, size: CROWN_SIZE, colour: style.colour, glows: false, image: art }))], CROWN_LOOK, null));
    const over = crown ? { room: (ctx: Canvas2D) => CROWN_GAP + block.inkSize(rowOf(ctx)).height, top: covered ? zone.y : Math.min(zone.y, CROWN_EDGE) } : undefined;
    const text = placed(zone, moved ? 0.5 : style.anchor, true, paragraphs, lookOf(style), look?.lines ?? style.lines, false, Infinity, over);
    const pop = bar ? null : style.pop;
    items.push({
      shown: { kind: 'title', start: from, end: to, text: words.join(' '), words, zone, part },
      state(t) {
        const scale = stylePop(pop, t - start);
        return { key: `t${part}|${scale}`, view: { scale, steps: [] } };
      },
      paint: (ctx, view) => {
        text.paint(ctx, view.scale, () => 1);
        const top = text.top();
        if (!crown || top === null) return;
        // The row of emoji sits on the title, a little clear of it, in the middle of its room.
        const laid = rowOf(ctx);
        block.draw(ctx, laid, CROWN_LOOK, zone.x + zone.width / 2, top - CROWN_GAP - block.inkSize(laid).height / 2, view.scale, () => 1);
      },
    });
  }
  return items;
}

/** The row of emoji above a title whose look has one (`TitleLook.crown`): how big each is, how far above the title, and that nothing is round them. */
const CROWN_SIZE = 84;
const CROWN_GAP = 6;
/** The nearest the row comes to the top of the frame. */
const CROWN_EDGE = 24;
const CROWN_LOOK: block.Look = { outline: null, shadow: null, box: null, glow: null, lineGap: 0 };

function stickerItems(clip: ClipFile, time: Timeline, snap: Snap, stickers: Stickers | undefined, where: Place): Item[] {
  return effectsOf(clip, 'sticker').flatMap((effect, index) => {
    const name = String(effect.params?.emoji ?? '');
    const art = stickers?.get(name);
    if (art === undefined) throw missingSticker(name, stickers?.keys() ?? []);
    // One that was cut out of the clip has nothing to show; one a cut ran into is shown for what is kept.
    const kept = time.keptSpan(effect.start, effect.end);
    if (!kept) return [];
    const start = snap(kept.start);
    const end = snap(kept.end);
    if (end - start <= EPS) return [];
    const part = partAt(clip, time.run(effect.start, effect.end)!.from);
    const zone = captionZone(clip, part, where);
    const canvas = canvasOf(clip);
    const size = (typeof effect.params?.size === 'number' ? effect.params.size : 0.24) * canvas.width * textScale(canvas);
    const at = Array.isArray(effect.params?.at) ? (effect.params.at as number[]) : null;
    // By default it sits just over the captions. One that goes on the chest sits under the biggest face of its part of the clip, inside the picture, and lower
    // still when it would touch a face there.
    const faces = effect.params?.on === 'chest' && !at ? (clip.parts[part]?.faces ?? []) : [];
    const face = faces.length ? faces.reduce((best, one) => (one.width * one.height > best.width * best.height ? one : best)) : null;
    const picture = pictureOf(clip, part);
    const floor = picture ? picture.y + picture.height : canvas.height;
    const cx = at ? at[0]! * canvas.width : face ? face.x + face.width / 2 : canvas.width / 2;
    let cy = at ? at[1]! * canvas.height : face ? Math.min(face.y + face.height + FACE_GAP + size * 0.55, floor - size * 0.5) : Math.max(size * 0.6, zone.y - size * 0.62);
    const boxAt = (y: number): Rect => ({ x: cx - size / 2, y: y - size / 2, width: size, height: size });
    if (face && touchesFace(boxAt(cy), faces, 0)) cy = Math.min(facesSpan(faces).bottom + FACE_GAP + size / 2, floor - size * 0.5);
    const glow = typeof effect.params?.glow === 'string' ? effect.params.glow : null;
    return [
      {
        shown: { kind: 'sticker' as const, start, end, text: name, words: [], zone, part, ...(face ? { box: boxAt(cy) } : {}) },
        state(t: number) {
          const look = stickerLook(t - start, end - start);
          return { key: `s${index}|${look.scale.toFixed(3)}|${look.turn.toFixed(3)}|${look.opacity.toFixed(2)}`, view: { scale: look.scale, steps: [], turn: look.turn, opacity: look.opacity } };
        },
        paint(ctx: Canvas2D, view: View) {
          if (view.scale <= 0.001) return;
          ctx.save();
          ctx.translate(cx, cy);
          ctx.rotate(view.turn ?? 0);
          ctx.scale(view.scale, view.scale);
          ctx.globalAlpha = view.opacity ?? 1;
          if (glow) {
            // A soft glow of its own colour, laid down twice so that it shows on a bright picture too.
            ctx.shadowColor = glow;
            ctx.shadowBlur = size * 0.3;
            ctx.drawImage(art, -size / 2, -size / 2, size, size);
          } else {
            ctx.shadowColor = 'rgba(0,0,0,0.35)';
            ctx.shadowBlur = size * 0.07;
            ctx.shadowOffsetY = size * 0.035;
          }
          ctx.drawImage(art, -size / 2, -size / 2, size, size);
          ctx.restore();
        },
      },
    ];
  });
}

/** The smallest rectangle round all of `rects`. */
const round = (rects: Rect[]): Rect => {
  const [x, y] = [Math.min(...rects.map((rect) => rect.x)), Math.min(...rects.map((rect) => rect.y))];
  return { x, y, width: Math.max(...rects.map((rect) => rect.x + rect.width)) - x, height: Math.max(...rects.map((rect) => rect.y + rect.height)) - y };
};

/** Made by "Edit my video", as filmed or opened in the editor since. (The recipe's name does not say it: the editor calls every edit "edit".) */
function isTightened(clip: ClipFile): boolean {
  return clip.recipe?.tightened === true;
}

/** "Edit my video" in the clean look (`ClipFile::clean` of the engine). */
function isClean(clip: ClipFile): boolean {
  return clip.recipe?.name === 'edit' && clip.motion_style?.look === 'clean';
}

/** The accent and fonts of the clip's motion design; the person's brand, where it has them, comes first. */
function designOf(clip: ClipFile): { accent: string; display: string; text: string } | undefined {
  const design = clip.motion_style;
  if (!design) return undefined;
  const [display, text] = FONT_PAIRS[design.fonts] ?? FONT_PAIRS.bold;
  // In six digits, whichever way it was written: the meter adds an alpha to it.
  const accent = (clip.recipe?.brand?.accent ?? design.accent).replace(/^#(.)(.)(.)$/, '#$1$1$2$2$3$3');
  return { accent, display: clip.recipe?.brand?.font ?? display, text };
}

/**
 * The motion moments of the clip, each placed clear of what Instagram draws over a reel, of the captions and titles as they are drawn while it is on
 * (`written`), and of the faces in every part it runs over. One with no room to be read in is left out, and its place in the list noted in `crowded`.
 */
function motionItems(clip: ClipFile, time: Timeline, parts: PartRun[], snap: Snap, stickers: Stickers | undefined, written: Item[], crowded: number[]): Item[] {
  return (clip.motion ?? []).flatMap((motion, index): Item[] => {
    const kept = time.keptSpan(motion.start, motion.end);
    if (!kept) return [];
    const start = snap(kept.start);
    const end = snap(kept.end);
    if (end - start <= EPS) return [];
    const art = motion.kind === 'pop' ? stickers?.get(motion.emoji ?? '') : undefined;
    if (motion.kind === 'pop' && art === undefined) throw missingSticker(motion.emoji ?? '', stickers?.keys() ?? []);
    const over = parts.filter((run) => run.start < end - EPS && run.end > start + EPS).map((run) => run.part);
    const part = over[0] ?? partAt(clip, time.run(motion.start, motion.end)!.from);
    const covered = over.length ? over : [part];
    const frame = canvasOf(clip);
    const spoken = captionWords(clip)
      .filter((word) => word.start >= start - 0.05 && word.start < end - 0.2)
      .map((word) => Math.max(0, snap(word.start) - start));
    // Where text is smaller (a wide frame), the moment is laid out on a frame that much bigger and drawn that much smaller.
    const by = textScale(frame);
    const grown = (rect: Rect): Rect => ({ x: rect.x / by, y: rect.y / by, width: rect.width / by, height: rect.height / by });
    const drawing = motionDrawing(
      motion,
      {
        frame: { width: frame.width / by, height: frame.height / by },
        picture: grown(round(covered.map((one) => pictureOf(clip, one) ?? { x: 0, y: 0, ...frame }))),
        taken: written.filter((item) => item.shown.start < end - EPS && item.shown.end > start + EPS).map((item) => grown(item.shown.zone)),
        faces: covered.flatMap((one) => clip.parts[one]?.faces ?? []).map(grown),
        spoken,
        art,
        style: designOf(clip),
      },
      end - start,
    );
    if (!drawing) {
      crowded.push(index);
      return [];
    }
    const text = [motion.text, motion.sub].filter(Boolean).join(' ');
    const box: Rect = { x: drawing.box.x * by, y: drawing.box.y * by, width: drawing.box.width * by, height: drawing.box.height * by };
    return [
      {
        shown: { kind: 'motion', start, end, text, words: text.split(/\s+/).filter(Boolean), zone: box, part, box },
        state: (t) => ({ key: `m${index}|${drawing.key(t - start)}`, view: { scale: 1, steps: [], at: t - start } }),
        paint(ctx, view) {
          ctx.save();
          ctx.scale(by, by);
          drawing.paint(ctx, view.at ?? 0);
          ctx.restore();
        },
      },
    ];
  });
}

/** The light leaks over the cuts of the clip, when its style says so: drawn under the captions, a flare from one side and then the other. */
function leakItems(clip: ClipFile, time: Timeline, parts: PartRun[], snap: Snap): Item[] {
  if (clip.recipe?.cuts !== 'leak') return [];
  const { width, height } = canvasOf(clip);
  return leakStarts(clip, time).flatMap((at, index): Item[] => {
    const start = snap(at);
    const end = Math.min(time.duration, start + LEAK_SECONDS);
    if (end - start <= EPS) return [];
    const side = index % 2 === 0 ? 0 : 1;
    return [
      {
        shown: { kind: 'leak', start, end, text: '', words: [], zone: { x: 0, y: 0, width, height }, part: parts.findLast((run) => run.start <= start + EPS)?.part ?? 0 },
        state: (t) => ({ key: `k${index}|${(t - start).toFixed(3)}`, view: { scale: 1, steps: [], at: t - start } }),
        paint: (ctx, view) => drawLeak(ctx, width, height, view.at ?? 0, side),
      },
    ];
  });
}

/** The moves of the clip's ending that are drawn over the picture: the follow badge over its last seconds, and the logo for all of it. */
function moveItems(clip: ClipFile, style: Style, parts: PartRun[], duration: number, snap: Snap, where: Place, frame: Frame, logo: StickerArt | undefined, drawn: Item[], onCard: boolean): Item[] {
  const items: Item[] = [];
  // The part that is on screen at the end of the clip.
  const last = parts[parts.length - 1]?.part ?? 0;
  const badge = clip.recipe?.ending?.follow;
  if (badge) {
    const text = badge.text ?? FOLLOW_TEXT;
    const start = Math.max(0, snap(duration - badgeSeconds(badge)));
    // It goes low in the frame, clear of the captions, the title and every face (see `badgeSpot`).
    const captions = captionZone(clip, last, where);
    const title = drawn.find((item) => item.shown.kind === 'title' && item.shown.part === last && item.shown.end > start)?.shown.zone ?? null;
    const picture = pictureOf(clip, last) ?? null;
    const bottom = badgeSpot(frame, text, { captions, title, faces: clip.parts[last]?.faces ?? [], picture, card: onCard });
    // The line it rests on: just under it.
    const zone = { ...captions, y: bottom + BADGE_GAP * frame.width };
    let box: ReturnType<typeof badgeBox> | null = null;
    items.push({
      shown: { kind: 'badge', start, end: duration, text, words: text.split(/\s+/).filter(Boolean), zone, part: last },
      state(t) {
        const look = badgeLook(t - start);
        return { key: `b|${look.rise.toFixed(3)}|${look.opacity.toFixed(2)}`, view: { scale: look.rise, steps: [], opacity: look.opacity } };
      },
      paint(ctx, view) {
        box ??= badgeBox(ctx, style.title.font, text, frame, bottom);
        drawBadge(ctx, style.title.font, text, box, view.scale, view.opacity ?? 1);
      },
    });
  }
  const mark = clip.recipe?.ending?.logo;
  if (mark && (mark.image || mark.text)) {
    if (mark.image && logo === undefined) throw new Problem('bad_input', `The logo of the clip ${clip.id} has not been loaded.`, { fix: 'Pick the logo again.', subject: clip.id });
    const text = mark.image ? '' : (mark.text ?? '');
    const size = mark.image ? logoSize(logo, frame) : markTextSize(text, frame);
    // Just in the top right corner, where it always was, for a clip from before the watermark and the title had places (neither says one): its picture is
    // what it was. Otherwise it keeps clear of everything that is on the frame at any moment of the clip (it does not move): the rooms of the title and the
    // captions, the follow badge, and every face.
    const place = mark.place ?? 'top_right';
    const title = clip.recipe?.title;
    const asItWas = mark.place === undefined && !(title && title.mode !== 'off' && title.place !== undefined);
    let box: Rect;
    if (asItWas) box = markSpot(size, frame, place, []);
    else {
      const gap = BADGE_GAP * frame.width;
      const taken: Rect[] = drawn.filter((item) => item.shown.kind === 'title' || item.shown.kind === 'caption').map((item) => item.shown.zone);
      const faces: Rect[] = clip.parts.flatMap((part) => (part.faces ?? []).map((face) => ({ x: face.x - gap, y: face.y - gap, width: face.width + 2 * gap, height: face.height + 2 * gap })));
      const badged = items.find((item) => item.shown.kind === 'badge');
      if (badged) taken.push({ x: 0.08 * frame.width, y: badged.shown.zone.y - gap - badgeHeight(frame), width: 0.84 * frame.width, height: badgeHeight(frame) });
      box = markSpot(size, frame, place, taken, faces);
    }
    items.push({
      shown: { kind: 'logo', start: 0, end: duration, text, words: text ? [text] : [], zone: { x: 0, y: 0, width: frame.width, height: 0 }, part: 0, box },
      state: () => ({ key: 'logo', view: { scale: 1, steps: [] } }),
      paint: (ctx) => (mark.image ? drawLogo(ctx, logo, frame, box) : drawMarkText(ctx, style.title.font, text, box, place)),
    });
  }
  return items;
}

/**
 * The style's captions as a clip's recipe has them: a style preset can say how many words are on screen and whether they move on with each
 * word said, and a way for the words to come (`anim`, which sets those itself, and how they appear and what pops).
 */
function captionOf(own: CaptionStyle, wanted: RecipeCaptions | undefined): { caption: CaptionStyle; moves: Moves } {
  const plan: Plan | null = wanted?.anim === undefined ? null : animation(wanted.anim);
  const caption: CaptionStyle = { ...own, mode: plan?.mode ?? wanted?.mode ?? own.mode, words: Math.min(plan?.words ?? wanted?.words ?? own.words, own.most ?? Infinity) };
  if (!plan) return { caption, moves: STILL };
  const steps = own.pop ?? POP;
  return {
    caption: { ...caption, chars: Math.max(own.chars, plan.chars ?? 0), wrap: (plan.wrap ?? own.wrap) && !own.fill && !own.perLine, reveal: plan.reveal, pop: plan.pop === 'group' ? steps : null },
    moves: { lit: plan.lit, wordPop: plan.pop === 'word' ? steps : null, fade: plan.fade ?? 0 },
  };
}

/**
 * The caption style as it reads on a card's plain page: a colour that is hard to see on it (white on a pale page, yellow on it) becomes the
 * page's ink or accent, and the dark outline that went with it is dropped. The news's captions are all in its yellow, the spoken word in white.
 */
function onPage(own: CaptionStyle, page: Page, news: boolean): CaptionStyle {
  const background = parseColour(page.colour)!;
  const reads = (colour: string) => {
    const parsed = parseColour(colour);
    return parsed === null || contrast(parsed, background) >= READABLE;
  };
  const colour = news ? NEWS.yellow : reads(own.colour) ? own.colour : page.ink;
  const keyword = own.keyword && { ...own.keyword, colour: news ? NEWS.yellow : reads(own.keyword.colour) ? own.keyword.colour : page.accent };
  // The word being said is lit in the style's highlight, or in its keyword colour, or in yellow.
  const light = litWord(own);
  const highlight = news
    ? light?.box
      ? { ...light, colour: NEWS.yellow }
      : { colour: '#ffffff', ink: HIGHLIGHT.ink, box: null }
    : light.box || reads(light.colour) ? light : { ...light, colour: page.accent };
  const speakerColours = own.speakerColours && Object.fromEntries(Object.entries(own.speakerColours).map(([who, one]) => [who, news ? NEWS.yellow : reads(one) ? one : page.ink]));
  const darkOnPale = !news && colour === page.ink && page.ink !== '#ffffff';
  return { ...own, colour, keyword, speakerColours, highlight, ...(darkOnPale ? { outline: null, shadow: null } : {}) };
}

/** The template items: the card or sticker of each part of the clip, in the title zone of its layout, the same for the whole of it. */
function templateItems(clip: ClipFile, parts: PartRun[], duration: number, fps: number): { items: Item[]; ticker?: Ticker } {
  const template = clip.recipe?.template;
  if (!template) return { items: [] };
  const words = clip.hook.lines.join(' ').split(/\s+/).filter(Boolean);
  const items: Item[] = [];
  let ticker: Ticker | undefined;
  for (const { part, start, end } of parts) {
    const [from, to] = [Math.max(0, start), Math.min(duration, end)];
    if (to - from <= EPS) continue;
    const zones = zonesOf(clip, part);
    const zone = titleRoom(clip, part);
    const made = drawn(clip, template, part, zones, fps);
    // The same bar under every part of the clip.
    ticker ??= made.ticker;
    items.push({
      shown: { kind: 'title', start: from, end: to, text: words.join(' '), words, zone, part },
      state: (t) => ({ key: `${made.key(t)}|${part}`, view: { scale: 1, steps: [], at: t } }),
      paint: (ctx, view) => made.paint(ctx, view.at ?? 0),
    });
  }
  return { items, ticker };
}

export function createScene(played: ClipFile, styles: StyleSet, options: SceneOptions = {}): Scene {
  // A clip that opens with its best moment is drawn as the longer clip it plays as (`played.ts`); any other clip is drawn as it always was.
  const clip = playedClip(played);
  const by = textScale(canvasOf(clip));
  const style = scaled(branded(styles.get(options.style ?? clip.captions.style), clip.recipe?.brand), by);
  const fps = options.fps ?? 30;
  const snap: Snap = (seconds) => Math.round(seconds * fps) / fps;
  const time = timeline(clip.kept);
  const parts = partRuns(clip, time);
  const template = clip.recipe?.template;
  // A card has a page of its own colour, so the captions read against that; they sit in the room the card's layout left below it.
  const flat = pageOf(template);
  const own = captionOf(style.caption, clip.recipe?.captions);
  const [caption, moves] = [flat ? onPage(own.caption, flat, template?.kind === 'news') : own.caption, own.moves];
  const where = flat ? 'below' : placeOf(clip.recipe?.captions?.place);
  // A card's captions are on its page, where a big moment has no line of its own.
  const marks: Mark[] = effectsOf(clip, 'emphasis').flatMap((effect): Mark[] => {
    const run = time.run(effect.start, effect.end);
    return run ? [{ from: run.start, to: run.end, peak: peakOf(effect), colour: colourOf(effect, style.caption.keyword?.colour), line: effect.params?.line === true && !flat }] : [];
  });
  // The words of a big moment that is written as a line are grouped apart from the captions round them, and drawn as that line.
  const lines = marks.filter((mark) => mark.line);
  const lineOf = (word: { start: number; end: number }) => lines.findIndex((mark) => (word.start + word.end) / 2 >= mark.from - EPS && (word.start + word.end) / 2 <= mark.to + EPS);
  const stretches: { line: number; words: ReturnType<typeof captionWords> }[] = [];
  for (const word of clip.recipe?.captions?.off ? [] : captionWords(clip)) {
    const line = lineOf(word);
    const last = stretches[stretches.length - 1];
    if (last && last.line === line) last.words.push(word);
    else stretches.push({ line, words: [word] });
  }
  const grouped = stretches.map((stretch) => {
    const drawnAs = stretch.line < 0 ? caption : lineStyle(caption, lines[stretch.line]!.colour, by);
    return { line: stretch.line >= 0, style: drawnAs, groups: groupWords(stretch.words, { ...drawnAs, pairs: (isTightened(clip) || isClean(clip)) && stretch.line < 0, over: isClean(clip) }, { parts, spans: time.spans }, snap) };
  });
  // The last group of a stretch leaves when the next stretch comes.
  for (const [index, stretch] of grouped.entries()) {
    const [last, next] = [stretch.groups[stretch.groups.length - 1], grouped[index + 1]?.groups[0]];
    // (A group that would come on the frame the next stretch comes on is not shown at all.)
    if (last && next) last.end = Math.min(last.end, Math.max(last.start, next.start));
  }
  const plain = marks.filter((mark) => !mark.line);
  const captions = grouped.flatMap((stretch) => {
    const groups = stretch.groups.filter((group) => group.end - group.start > EPS);
    return stretch.line ? captionItems(clip, stretch.style, groups, snap, [], LINE_PLACE, STILL, flat, style.name) : captionItems(clip, stretch.style, groups, snap, plain, spot(clip, where), moves, flat, style.name);
  });
  const frame = options.frame ?? canvasOf(clip);
  const card = templateItems(clip, parts, time.duration, fps);
  const stickers = stickerItems(clip, time, snap, options.stickers, where);
  // A sticker that was put clear of the faces is never over a caption either: a caption whose room it is in leaves when it comes, and one that would come while it is up waits out.
  const boxes = stickers.filter((item) => item.shown.box);
  const under = (shown: Shown) => boxes.find((item) => item.shown.start < shown.end - EPS && shown.start < item.shown.end - EPS && overlap(item.shown.box!, shown.zone));
  for (const item of captions) {
    const sticker = under(item.shown);
    if (sticker) item.shown.end = Math.min(item.shown.end, Math.max(item.shown.start, sticker.shown.start));
  }
  const words = captions.filter((item) => item.shown.end - item.shown.start > EPS);
  const titles = [...hookItems(clip, style.title, parts, time.duration, snap, spot(clip, where)), ...(template ? [] : titleItems(clip, style.title, parts, time.duration, snap, options.stickers))];
  const crowded: number[] = [];
  const made = [
    ...card.items,
    ...stickers,
    ...leakItems(clip, time, parts, snap),
    // Under the captions and the title, so that a moment's dimming never darkens them.
    ...motionItems(clip, time, parts, snap, options.stickers, [...words, ...titles], crowded),
    ...words,
    ...titles,
  ];
  const items = [...made, ...moveItems(clip, style, parts, time.duration, snap, where, frame, options.logo, made, flat !== null)];
  const of = (layer: Layer) => (item: Item) => layer === 'all' || (layer === 'behind') === (item.shown.behind === true);
  const visible = (t: number, layer: Layer = 'all') => items.filter((item) => item.shown.start - EPS <= t && t < item.shown.end - EPS).filter(of(layer));

  const scene: Scene = {
    style,
    fps,
    duration: time.duration,
    shown: items.map((item) => item.shown),
    ...(card.ticker ? { ticker: card.ticker } : {}),
    crowded,
    layered: items.some((item) => item.shown.behind),
    keyAt: (t, layer) =>
      visible(t, layer)
        .map((item) => item.state(t).key)
        .join(';'),
    draw(ctx, t, layer) {
      ctx.clearRect(0, 0, Math.max(CANVAS.width, frame.width), Math.max(CANVAS.height, frame.height));
      for (const item of visible(t, layer)) item.paint(ctx, item.state(t).view);
    },
    changes(layer) {
      const out: { start: number; end: number; key: string }[] = [];
      const count = Math.ceil(time.duration * fps - EPS);
      for (let frame = 0; frame < count; frame++) {
        const key = scene.keyAt(frame / fps, layer);
        const last = out[out.length - 1];
        if (last && last.key === key) last.end = (frame + 1) / fps;
        else out.push({ start: frame / fps, end: (frame + 1) / fps, key });
      }
      return out;
    },
  };
  return scene;
}
