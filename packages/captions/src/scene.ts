// A clip's captions and hook title, ready to draw at any moment of the clip.

import { animation, HIGHLIGHT, litWord, place as placeOf, PLACES, POP, SUB_LINE, type Place, type Plan } from './animations.ts';
import * as block from './block.ts';
import type { Canvas2D } from './canvas.ts';
import { canvasOf, CANVAS, type ClipFile, type RecipeCaptions, type Rect, type Zones } from './clipfile.ts';
import { colourOf, effectsOf, missingSticker, peakOf, popScale as emphasisScale, stickerLook, type StickerArt, type Stickers } from './effects.ts';
import { groupWords, type Group } from './group.ts';
import { drawLeak, LEAK_SECONDS, leakStarts } from './leak.ts';
import { backdropBehind, contrast, guard, parseColour, READABLE } from './contrast.ts';
import { BADGE_GAP, badgeBox, badgeLook, badgeSpot, badgeSeconds, drawBadge, drawLogo, FOLLOW_TEXT, touchesFace, type Frame } from './moves.ts';
import { Problem } from './problem.ts';
import type { CaptionStyle, Pop, Style, StyleSet, TitleStyle } from './styles.ts';
import { drawn, NEWS, pageOf, stickerRoom, type Page, type Ticker } from './template.ts';
import { captionWords, partAt, timeline, type Timeline } from './timeline.ts';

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
  kind: 'caption' | 'title' | 'sticker' | 'pop' | 'badge' | 'logo' | 'leak';
  start: number;
  end: number;
  /** The words as they are written on screen. */
  text: string;
  words: string[];
  zone: Rect;
  /** The part of the clip (its layout) it is in. */
  part: number;
}

export interface Scene {
  style: Style;
  fps: number;
  /** Seconds of the clip. */
  duration: number;
  /** The groups of caption words and the pieces of the title, in the order they appear. */
  shown: Shown[];
  /** Says what is on screen at `t` and how: equal for two moments exactly when their pictures are. `''` when nothing is. */
  keyAt(t: number): string;
  /** Clears `ctx` and draws what is on screen at `t` (seconds of the clip). Not the ticker, if the clip has one: it is drawn apart, so that this picture does not change with it. */
  draw(ctx: Canvas2D, t: number): void;
  /** What moves on its own along the bottom of the frame (the news card's ticker), under what `draw` draws; undefined when the clip has none. */
  ticker?: Ticker;
  /** The stretches of the clip in which the picture does not change, as `[start, end)`, in order. */
  changes(): { start: number; end: number; key: string }[];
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
  return clip.recipe?.template && !pageOf(clip.recipe.template) ? stickerRoom(zones).zone : zones.title;
}

/** The picture of a part that captions and badges are placed against: the layout's one picture, or the game of a layout that shows the streamer and the game (the captions go over the game). */
function pictureOf(clip: ClipFile, part: number): Rect | undefined {
  const placement = clip.layout_settings[clip.parts[part]?.layout ?? 'auto']?.placement;
  return placement?.picture ?? placement?.game;
}

/**
 * The room for the captions of a part of the clip. `below` is the one the layout planned. `over`, `middle` and `top` put it over the picture (round
 * a share of the picture's height, no lower than planned), and clear of the room the title has when the clip has one. What else a place does (a room
 * of its own height, keeping off the faces) is in its row of `PLACES`.
 */
function captionZone(clip: ClipFile, part: number, where: Place): Rect {
  const { captions } = zonesOf(clip, part);
  const title = titleRoom(clip, part);
  const picture = pictureOf(clip, part);
  if (where === 'below' || !picture) return captions;
  const lowest = captions.y + captions.height;
  const placing = PLACES[where];
  const height = Math.min(captions.height, placing.room ?? captions.height);
  const titled = clip.recipe?.template || clip.recipe?.title?.mode !== 'off';
  let y = Math.min(Math.max(0, picture.y + placing.at * picture.height - height / 2), lowest - height);
  if (titled && y < title.y + title.height && y + height > title.y) {
    y = title.y + title.height + height <= lowest ? title.y + title.height : Math.max(0, title.y - height);
  }
  const faces = placing.clearOfFaces ? (clip.parts[part]?.faces ?? []) : [];
  if (touchesFace({ ...captions, y, height }, faces, FACE_GAP)) {
    const floor = titled && title.y + title.height <= y + height ? title.y + title.height : 0;
    const above = Math.min(...faces.map((face) => face.y)) - FACE_GAP - height;
    const below = Math.max(...faces.map((face) => face.y + face.height)) + FACE_GAP;
    if (above >= floor) y = above;
    else if (below + height <= lowest) y = below;
  }
  return { ...captions, y, height };
}

const lookOf = (style: CaptionStyle | TitleStyle): block.Look => ({
  outline: style.outline,
  shadow: style.shadow,
  box: style.box,
  glow: style.glow,
  lineGap: style.lineGap,
});

/**
 * Text that is laid out the first time it is drawn: wrapped to its zone, shrunk if it is still too
 * big for the zone, and placed in it as the style says (0 at the top, 1 at the bottom).
 */
function placed(zone: Rect, anchor: number, wrap: boolean, paragraphs: block.Run[][], look: block.Look) {
  let made: { laid: block.Laid; scale: number; cy: number } | null = null;
  return {
    paint(ctx: Canvas2D, scale: number, opacity: (index: number) => number, emphasis?: (index: number) => block.Emphasis | null) {
      if (!made) {
        const laid = block.layout(ctx, paragraphs, look, wrap ? zone.width - 2 * block.reachOf(look) : null);
        const ink = block.inkSize(laid);
        const fit = Math.min(1, zone.width / ink.width, zone.height / ink.height);
        made = { laid, scale: fit, cy: zone.y + anchor * (zone.height - ink.height * fit) + (ink.height * fit) / 2 };
      }
      block.draw(ctx, made.laid, look, zone.x + zone.width / 2, made.cy, made.scale * scale, opacity, emphasis);
    },
  };
}

type Snap = (seconds: number) => number;
type Bounds = { start: number; end: number }[];

/** A stretch of the clip (its own clock) in which the words said pop, and how. */
interface Mark {
  from: number;
  to: number;
  peak: number;
  colour: string;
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
  const behind = flat ? parseColour(flat.colour) : backdropBehind(clip, group.part, group.words[0]!.start, group.words[group.words.length - 1]!.end, middle - LINE / 2, middle + LINE / 2);
  const outline = guard([...new Set(runs.map((run) => run.colour))], style.size, behind);
  if (!outline) return look;
  return { ...look, outline, shadow: look.shadow ?? { dx: 0, dy: 3, blur: 10, colour: 'rgba(0,0,0,0.85)' } };
}

/** What an animation does beyond the style's own (`createScene`): whether the spoken word is lit, and the pop each word has as it is said. */
interface Moves {
  lit: boolean;
  wordPop: Pop | null;
}

function captionItems(clip: ClipFile, style: CaptionStyle, groups: Group[], snap: Snap, marks: Mark[], where: Place, moves: Moves, flat: Page | null): Item[] {
  const keywords = new Set(clip.captions.keywords.map(norm));
  const light = litWord(style);
  const wordPeak = moves.wordPop ? Math.max(...moves.wordPop.map(([, scale]) => scale)) : 1;
  return groups.map((group): Item => {
    const zone = captionZone(clip, group.part, where);
    // The lit word stands out instead of the keyword.
    const keyword = style.keyword && (moves.lit ? -1 : group.words.findIndex((word) => keywords.has(norm(word.text))));
    // A word is emphasised when the middle of it is said inside one of the stretches.
    const stressed = group.words.map((word) => marks.find((mark) => (word.start + word.end) / 2 >= mark.from - EPS && (word.start + word.end) / 2 <= mark.to + EPS) ?? null);
    // A style that lights words on a box puts its keyword on one too.
    const boxed = style.highlight?.box && !moves.lit && typeof keyword === 'number' && keyword >= 0 ? keyword : -1;
    const popping = stressed.some(Boolean) || moves.lit || moves.wordPop !== null || boxed >= 0;
    const texts = group.words.map((word) => (style.case === 'upper' ? word.text.toUpperCase() : word.text));
    const runs: block.Run[] = texts.map((text, index) => {
      const special = style.keyword !== null && index === keyword;
      return {
        text,
        font: (special && style.keyword?.font) || style.font,
        size: (special && style.keyword?.size) || style.size,
        colour: special && style.keyword ? style.keyword.colour : (group.speaker && style.speakerColours?.[group.speaker]) || style.colour,
        glows: style.glow !== null && (style.glow.words === 'all' || special),
        // Room for the pop, so that the word jumps over its own space and not over the words round it.
        peak: Math.max(stressed[index]?.peak ?? 1, wordPeak),
        // And for the box the word may be put on when it is lit.
        pad: moves.lit || index === boxed ? light.box?.padX : undefined,
      };
    });
    // A keyword on a line of its own splits the group into lines: its own, and those of the words around it.
    const paragraphs: block.Run[][] = [];
    for (const [index, run] of runs.entries()) {
      const own = style.keyword?.ownLine === true && index === keyword;
      const last = paragraphs[paragraphs.length - 1];
      const lastIsOwn = style.keyword?.ownLine === true && index - 1 === keyword;
      if (last && !own && !lastIsOwn) last.push(run);
      else paragraphs.push([run]);
    }
    const reveal = group.words.map((word, index) => (index === 0 ? 0 : snap(word.start) - group.start));
    const text = placed(zone, style.anchor, style.wrap, paragraphs, readable(clip, group, zone, style, runs, flat));
    const id = `c${group.at.start.toFixed(3)}`;
    return {
      shown: { kind: 'caption', start: group.start, end: group.end, text: texts.join(' '), words: texts, zone, part: group.part },
      state(t) {
        const after = t - group.start;
        const steps = style.reveal
          ? reveal.map((at) => (after < at - EPS ? 0 : after < at + style.reveal!.seconds - EPS ? 1 : 2))
          : reveal.map(() => 2);
        const scale = stylePop(style.pop, after);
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
        return { key: `${id}|${scale}|${steps.join('')}${emphasis}`, view: { scale, steps, marks: marked } };
      },
      paint: (ctx, view) => text.paint(ctx, view.scale, (index) => [0, style.reveal?.dim ?? 1, 1][view.steps[index] ?? 2]!, view.marks ? (index) => view.marks![index] ?? null : undefined),
    };
  });
}

/** The index of the longest word, for a title bar whose clip has no word marked: one word in the bar's colour is what makes it a bar. */
function longest(words: string[]): number {
  return words.reduce((best, word, index) => (word.length > words[best]!.length ? index : best), 0);
}

function titleItems(clip: ClipFile, style: TitleStyle, parts: Bounds, duration: number, snap: Snap, stickers: Stickers | undefined): Item[] {
  const setting = clip.recipe?.title;
  if (setting?.mode === 'off') return [];
  // A title bar is on screen from the first frame to the last, not for the first seconds; its text is the clip's hook unless it has its own.
  const bar = setting?.mode === 'bar' ? setting : null;
  const second = setting?.mode === 'sub' ? setting.text.split(/\s+/).filter(Boolean) : [];
  const lines = (bar?.text ? [bar.text] : clip.hook.lines).map((line) => line.split(/\s+/).filter(Boolean));
  const words = lines.flat();
  if (words.length === 0) return [];
  const marked = bar?.text ? bar.highlight : bar?.highlight ?? clip.hook.highlight;
  const highlighted = new Set(marked?.length ? marked : bar ? [longest(words)] : []);
  const emoji = bar?.emoji;
  const art = emoji ? stickers?.get(emoji) : undefined;
  if (emoji && art === undefined) throw missingSticker(emoji, stickers?.keys() ?? []);
  const start = bar ? 0 : snap(style.start);
  const end = bar ? duration : Math.min(duration, snap(style.until));
  const items: Item[] = [];
  for (const [part, bounds] of parts.entries()) {
    const from = Math.max(start, bounds.start);
    const to = Math.min(end, bounds.end);
    if (to - from <= EPS) continue;
    const zone = zonesOf(clip, part).title;
    let counter = 0;
    const paragraphs = lines.map((line) =>
      line.map((word): block.Run => {
        const lit = highlighted.has(counter++);
        return {
          text: style.case === 'upper' ? word.toUpperCase() : word,
          font: style.font,
          size: style.size,
          colour: (lit && style.highlight) || style.colour,
          glows: style.glow !== null && (style.glow.words === 'all' || lit),
        };
      }),
    );
    // The second line is smaller, in its own colour when the style has one for it.
    const line = style.sub ?? SUB_LINE;
    if (second.length) {
      paragraphs.push(second.map((word): block.Run => ({ text: style.case === 'upper' ? word.toUpperCase() : word, font: style.font, size: Math.round(style.size * line.size), colour: line.colour ?? style.colour, glows: false })));
    }
    if (art !== undefined) paragraphs[paragraphs.length - 1]!.push({ text: '', font: style.font, size: style.size, colour: style.colour, glows: false, image: art });
    const text = placed(zone, style.anchor, true, paragraphs, lookOf(style));
    const pop = bar ? null : style.pop;
    items.push({
      shown: { kind: 'title', start: from, end: to, text: words.join(' '), words, zone, part },
      state(t) {
        const scale = stylePop(pop, t - start);
        return { key: `t${part}|${scale}`, view: { scale, steps: [] } };
      },
      paint: (ctx, view) => text.paint(ctx, view.scale, () => 1),
    });
  }
  return items;
}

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
    const part = partAt(clip, effect.start);
    const zone = captionZone(clip, part, where);
    const canvas = canvasOf(clip);
    const size = (typeof effect.params?.size === 'number' ? effect.params.size : 0.24) * canvas.width;
    const at = Array.isArray(effect.params?.at) ? (effect.params.at as number[]) : null;
    // By default it sits just over the captions.
    const cx = at ? at[0]! * canvas.width : canvas.width / 2;
    const cy = at ? at[1]! * canvas.height : Math.max(size * 0.6, zone.y - size * 0.62);
    return [
      {
        shown: { kind: 'sticker' as const, start, end, text: name, words: [], zone, part },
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
          ctx.shadowColor = 'rgba(0,0,0,0.35)';
          ctx.shadowBlur = size * 0.07;
          ctx.shadowOffsetY = size * 0.035;
          ctx.drawImage(art, -size / 2, -size / 2, size, size);
          ctx.restore();
        },
      },
    ];
  });
}

/**
 * Words that pop onto the picture ("HITS WALL", "WHO DID THAT?!") for the stretch of a `pop` effect: in the caption font of the style, in capitals,
 * with its outline and shadow, in the keyword colour (or the effect's own), slapped on like a sticker and gone. They sit where the effect says
 * (`at`, the middle of them as a share of the frame; the middle of the frame when not given), no wider than `size` of the frame.
 */
function popItems(clip: ClipFile, time: Timeline, snap: Snap, style: CaptionStyle): Item[] {
  return effectsOf(clip, 'pop').flatMap((effect, index) => {
    const words = String(effect.params?.text ?? '')
      .toUpperCase()
      .split(/\s+/)
      .filter(Boolean);
    const kept = time.keptSpan(effect.start, effect.end);
    if (words.length === 0 || !kept) return [];
    const start = snap(kept.start);
    const end = snap(kept.end);
    if (end - start <= EPS) return [];
    const part = partAt(clip, effect.start);
    const zone = zonesOf(clip, part).captions;
    const at = Array.isArray(effect.params?.at) ? (effect.params.at as number[]) : [0.5, 0.5];
    const wide = (typeof effect.params?.size === 'number' ? effect.params.size : 0.84) * CANVAS.width;
    const turn = (typeof effect.params?.turn === 'number' ? effect.params.turn : 0) * (Math.PI / 180);
    const colour = typeof effect.params?.colour === 'string' ? effect.params.colour : style.keyword?.colour ?? '#ffe23d';
    const size = Math.round(style.size * 1.3);
    const runs: block.Run[] = words.map((text) => ({ text, font: style.font, size, colour, glows: false }));
    const look = lookOf(style);
    let made: { laid: block.Laid; fit: number } | null = null;
    return [
      {
        shown: { kind: 'pop' as const, start, end, text: words.join(' '), words, zone, part },
        state(t: number) {
          const look = stickerLook(t - start, end - start);
          return { key: `p${index}|${look.scale.toFixed(3)}|${look.opacity.toFixed(2)}`, view: { scale: look.scale, steps: [], turn, opacity: look.opacity } };
        },
        paint(ctx: Canvas2D, view: View) {
          if (view.scale <= 0.001) return;
          if (!made) {
            const laid = block.layout(ctx, [runs], look, wide - 2 * block.reachOf(look));
            const ink = block.inkSize(laid);
            made = { laid, fit: Math.min(1, wide / ink.width) };
          }
          ctx.save();
          ctx.translate(at[0]! * CANVAS.width, at[1]! * CANVAS.height);
          ctx.rotate(view.turn ?? 0);
          ctx.globalAlpha = view.opacity ?? 1;
          block.draw(ctx, made.laid, look, 0, 0, made.fit * view.scale, () => 1);
          ctx.restore();
        },
      },
    ];
  });
}

/** The light leaks over the cuts of the clip, when its style says so: drawn under the captions, a flare from one side and then the other. */
function leakItems(clip: ClipFile, time: Timeline, parts: Bounds, snap: Snap): Item[] {
  if (clip.recipe?.cuts !== 'leak') return [];
  const { width, height } = canvasOf(clip);
  return leakStarts(clip, time).flatMap((at, index): Item[] => {
    const start = snap(at);
    const end = Math.min(time.duration, start + LEAK_SECONDS);
    if (end - start <= EPS) return [];
    const side = index % 2 === 0 ? 0 : 1;
    return [
      {
        shown: { kind: 'leak', start, end, text: '', words: [], zone: { x: 0, y: 0, width, height }, part: Math.max(0, parts.findLastIndex((part) => part.start <= start + EPS)) },
        state: (t) => ({ key: `k${index}|${(t - start).toFixed(3)}`, view: { scale: 1, steps: [], at: t - start } }),
        paint: (ctx, view) => drawLeak(ctx, width, height, view.at ?? 0, side),
      },
    ];
  });
}

/** The moves of the clip's ending that are drawn over the picture: the follow badge over its last seconds, and the logo for all of it. */
function moveItems(clip: ClipFile, style: Style, duration: number, snap: Snap, where: Place, frame: Frame, logo: StickerArt | undefined, drawn: Item[], onCard: boolean): Item[] {
  const items: Item[] = [];
  const last = clip.parts.length - 1;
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
  if (clip.recipe?.ending?.logo) {
    if (logo === undefined) throw new Problem('bad_input', `The logo of the clip ${clip.id} has not been loaded.`, { fix: 'Pick the logo again.', subject: clip.id });
    items.push({
      shown: { kind: 'logo', start: 0, end: duration, text: '', words: [], zone: { x: 0, y: 0, width: frame.width, height: 0 }, part: 0 },
      state: () => ({ key: 'logo', view: { scale: 1, steps: [] } }),
      paint: (ctx) => drawLogo(ctx, logo, frame),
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
  const caption: CaptionStyle = { ...own, mode: plan?.mode ?? wanted?.mode ?? own.mode, words: plan?.words ?? wanted?.words ?? own.words };
  if (!plan) return { caption, moves: { lit: false, wordPop: null } };
  const steps = own.pop ?? POP;
  return {
    caption: { ...caption, chars: Math.max(own.chars, plan.chars ?? 0), wrap: plan.wrap ?? own.wrap, reveal: plan.reveal, pop: plan.pop === 'group' ? steps : null },
    moves: { lit: plan.lit, wordPop: plan.pop === 'word' ? steps : null },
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
function templateItems(clip: ClipFile, parts: Bounds, duration: number, fps: number): { items: Item[]; ticker?: Ticker } {
  const template = clip.recipe?.template;
  if (!template) return { items: [] };
  const words = clip.hook.lines.join(' ').split(/\s+/).filter(Boolean);
  const items: Item[] = [];
  let ticker: Ticker | undefined;
  for (const [part, bounds] of parts.entries()) {
    const [from, to] = [Math.max(0, bounds.start), Math.min(duration, bounds.end)];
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

export function createScene(clip: ClipFile, styles: StyleSet, options: SceneOptions = {}): Scene {
  const style = styles.get(options.style ?? clip.captions.style);
  const fps = options.fps ?? 30;
  const snap: Snap = (seconds) => Math.round(seconds * fps) / fps;
  const time = timeline(clip.kept);
  const parts: Bounds = clip.parts.map((part, index) => ({
    start: time.outTime(part.start),
    end: index + 1 < clip.parts.length ? time.outTime(clip.parts[index + 1]!.start) : time.duration,
  }));
  const template = clip.recipe?.template;
  // A card has a page of its own colour, so the captions read against that; they sit in the room the card's layout left below it.
  const flat = pageOf(template);
  const own = captionOf(style.caption, clip.recipe?.captions);
  const [caption, moves] = [flat ? onPage(own.caption, flat, template?.kind === 'news') : own.caption, own.moves];
  const where = flat ? 'below' : placeOf(clip.recipe?.captions?.place);
  const groups = clip.recipe?.captions?.off ? [] : groupWords(captionWords(clip), caption, { parts, spans: time.spans }, snap).filter((group) => group.end - group.start > EPS);

  const marks: Mark[] = effectsOf(clip, 'emphasis').map((effect) => ({ from: time.outTime(effect.start), to: time.outTime(effect.end), peak: peakOf(effect), colour: colourOf(effect, style.caption.keyword?.colour) }));
  const frame = options.frame ?? canvasOf(clip);
  const card = templateItems(clip, parts, time.duration, fps);
  const made = [
    ...card.items,
    ...stickerItems(clip, time, snap, options.stickers, where),
    ...popItems(clip, time, snap, style.caption),
    ...leakItems(clip, time, parts, snap),
    ...captionItems(clip, caption, groups, snap, marks, where, moves, flat),
    ...(template ? [] : titleItems(clip, style.title, parts, time.duration, snap, options.stickers)),
  ];
  const items = [...made, ...moveItems(clip, style, time.duration, snap, where, frame, options.logo, made, flat !== null)];
  const visible = (t: number) => items.filter((item) => item.shown.start - EPS <= t && t < item.shown.end - EPS);

  const scene: Scene = {
    style,
    fps,
    duration: time.duration,
    shown: items.map((item) => item.shown),
    ...(card.ticker ? { ticker: card.ticker } : {}),
    keyAt: (t) =>
      visible(t)
        .map((item) => item.state(t).key)
        .join(';'),
    draw(ctx, t) {
      ctx.clearRect(0, 0, Math.max(CANVAS.width, frame.width), Math.max(CANVAS.height, frame.height));
      for (const item of visible(t)) item.paint(ctx, item.state(t).view);
    },
    changes() {
      const out: { start: number; end: number; key: string }[] = [];
      const count = Math.ceil(time.duration * fps - EPS);
      for (let frame = 0; frame < count; frame++) {
        const key = scene.keyAt(frame / fps);
        const last = out[out.length - 1];
        if (last && last.key === key) last.end = (frame + 1) / fps;
        else out.push({ start: frame / fps, end: (frame + 1) / fps, key });
      }
      return out;
    },
  };
  return scene;
}
