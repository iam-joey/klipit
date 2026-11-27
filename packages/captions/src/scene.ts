// A clip's captions and hook title, ready to draw at any moment of the clip.

import * as block from './block.ts';
import type { Canvas2D } from './canvas.ts';
import { CANVAS, type ClipFile, type Rect, type Zones } from './clipfile.ts';
import { colourOf, effectsOf, missingSticker, peakOf, popScale as emphasisScale, stickerLook, type Stickers } from './effects.ts';
import { groupWords, type Group } from './group.ts';
import { backdropBehind, guard } from './contrast.ts';
import { Problem } from './problem.ts';
import type { CaptionStyle, Pop, Style, StyleSet, TitleStyle } from './styles.ts';
import { captionWords, partAt, timeline, type Timeline } from './timeline.ts';

export interface SceneOptions {
  /** Frames per second of the picture the text goes over: text appears and changes on these. */
  fps?: number;
  /** Use this style (by name) instead of the one the clip file names. */
  style?: string;
  /** The pictures for the sticker effects, by name; a clip that has a sticker needs it here. */
  stickers?: Stickers;
}

/** Something on screen from `start` to `end` (seconds of the clip), and where it may sit. */
export interface Shown {
  kind: 'caption' | 'title' | 'sticker' | 'pop';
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
  /** Clears `ctx` and draws what is on screen at `t` (seconds of the clip). */
  draw(ctx: Canvas2D, t: number): void;
  /** The stretches of the clip in which the picture does not change, as `[start, end)`, in order. */
  changes(): { start: number; end: number; key: string }[];
}

/** Floating point noise in times that sit on the frame grid. */
const EPS = 1e-6;
/** The height of the strip of the picture a line of captions is read over, round the middle of its zone. */
const LINE = 120;

/** How a thing looks at one moment: its scale (the pop) and, for each word, 0 hidden, 1 coming in, 2 there. */
interface View {
  scale: number;
  steps: number[];
  /** For each word of a caption: how it stands out, when it does. */
  marks?: (block.Emphasis | null)[];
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
function readable(clip: ClipFile, group: Group, zone: Rect, style: CaptionStyle, runs: block.Run[]): block.Look {
  const look = lookOf(style);
  if (style.box || group.words.length === 0) return look;
  const middle = zone.y + zone.height / 2;
  const behind = backdropBehind(clip, group.part, group.words[0]!.start, group.words[group.words.length - 1]!.end, middle - LINE / 2, middle + LINE / 2);
  const outline = guard([...new Set(runs.map((run) => run.colour))], style.size, behind);
  if (!outline) return look;
  return { ...look, outline, shadow: look.shadow ?? { dx: 0, dy: 3, blur: 10, colour: 'rgba(0,0,0,0.85)' } };
}

function captionItems(clip: ClipFile, style: CaptionStyle, groups: Group[], snap: Snap, marks: Mark[]): Item[] {
  const keywords = new Set(clip.captions.keywords.map(norm));
  return groups.map((group): Item => {
    // Always the zone the layout planned, on empty canvas under the picture: captions are never over the video.
    const zone = zonesOf(clip, group.part).captions;
    const keyword = style.keyword && group.words.findIndex((word) => keywords.has(norm(word.text)));
    // A word is emphasised when the middle of it is said inside one of the stretches.
    const stressed = group.words.map((word) => marks.find((mark) => (word.start + word.end) / 2 >= mark.from - EPS && (word.start + word.end) / 2 <= mark.to + EPS) ?? null);
    const popping = stressed.some(Boolean);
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
        peak: stressed[index]?.peak,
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
    const text = placed(zone, style.anchor, style.wrap, paragraphs, readable(clip, group, zone, style, runs));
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
        const marked = popping
          ? stressed.map((mark, index) => {
              const said = snap(group.words[index]!.start);
              return mark && t >= said - EPS ? { scale: Math.round(emphasisScale(mark.peak, t - said) * 500) / 500, colour: mark.colour } : null;
            })
          : undefined;
        const emphasis = marked ? `|${marked.map((one) => (one ? `${one.scale}${one.colour}` : '-')).join(',')}` : '';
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

function stickerItems(clip: ClipFile, time: Timeline, snap: Snap, stickers: Stickers | undefined): Item[] {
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
    const zone = zonesOf(clip, part).captions;
    const size = (typeof effect.params?.size === 'number' ? effect.params.size : 0.24) * CANVAS.width;
    const at = Array.isArray(effect.params?.at) ? (effect.params.at as number[]) : null;
    // By default it sits just over the captions.
    const cx = at ? at[0]! * CANVAS.width : CANVAS.width / 2;
    const cy = at ? at[1]! * CANVAS.height : Math.max(size * 0.6, zone.y - size * 0.62);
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

export function createScene(clip: ClipFile, styles: StyleSet, options: SceneOptions = {}): Scene {
  const style = styles.get(options.style ?? clip.captions.style);
  const fps = options.fps ?? 30;
  const snap: Snap = (seconds) => Math.round(seconds * fps) / fps;
  const time = timeline(clip.kept);
  const parts: Bounds = clip.parts.map((part, index) => ({
    start: time.outTime(part.start),
    end: index + 1 < clip.parts.length ? time.outTime(clip.parts[index + 1]!.start) : time.duration,
  }));
  // A style preset can say how many words are on screen and whether they move on with each word said.
  const wanted = clip.recipe?.captions;
  const caption: CaptionStyle = { ...style.caption, mode: wanted?.mode ?? style.caption.mode, words: wanted?.words ?? style.caption.words };
  const groups = wanted?.off ? [] : groupWords(captionWords(clip), caption, { parts, spans: time.spans }, snap).filter((group) => group.end - group.start > EPS);

  const marks: Mark[] = effectsOf(clip, 'emphasis').map((effect) => ({ from: time.outTime(effect.start), to: time.outTime(effect.end), peak: peakOf(effect), colour: colourOf(effect, style.caption.keyword?.colour) }));
  const items = [...stickerItems(clip, time, snap, options.stickers), ...popItems(clip, time, snap, style.caption), ...captionItems(clip, caption, groups, snap, marks), ...titleItems(clip, style.title, parts, time.duration, snap, options.stickers)];
  const visible = (t: number) => items.filter((item) => item.shown.start - EPS <= t && t < item.shown.end - EPS);

  const scene: Scene = {
    style,
    fps,
    duration: time.duration,
    shown: items.map((item) => item.shown),
    keyAt: (t) =>
      visible(t)
        .map((item) => item.state(t).key)
        .join(';'),
    draw(ctx, t) {
      ctx.clearRect(0, 0, CANVAS.width, CANVAS.height);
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
