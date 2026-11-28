// The Style Studio's templates: a card the clip sits in (a social post, breaking news) or a sticker over the picture (a hook box, a poll, a
// reply to a comment). They replace the clip's headline: the title goes on them. Drawn on the same transparent canvas as the captions, so the
// export and the editor's preview draw them the same way.
//
// A card is the whole frame: the page (a plain colour), the card on it, and a hole where the picture is, so that the video shows through. The
// engine's card layouts (`crates/engine/src/layouts/kinds/cards.rs`) place the picture and plan the room, and this reads it from the clip file:
//   * the window is the placement of the picture;
//   * the title zone is what is above the window (a post: the avatar row and the post's text; news: the headline block);
//   * the captions zone is below the card (below the window, for news, down to the ticker).
// The measures below that the layout also has (the padding, the gaps, the icon row, the banner and the ticker) must stay the same as there.
// Where the zone of a layout cannot hold a sticker whole, the sticker is drawn smaller.

import { HIGHLIGHT } from './animations.ts';
import type { Canvas2D } from './canvas.ts';
import { CANVAS, canvasOf, type ClipFile, type Rect, type RecipeTemplate, type Zones } from './clipfile.ts';
import { Problem } from './problem.ts';

const SANS = 'Nunito Sans Bold';
const SANS_BOLD = 'Nunito Sans ExtraBold';
const SANS_LIGHT = 'Nunito Sans SemiBold';

const INK = '#101014';
const MUTED = '#71808f';
const WHITE = '#ffffff';
const ACCENT = '#6246ea';
/** The red of the news's banner and ticker, and of the follow badge. */
export const RED = '#d92626';
/** The news's own colours: the red, the navy page, the yellow of its captions. */
export const NEWS = { red: RED, page: '#0b1630', yellow: '#ffd60a' } as const;

/** What a card is drawn on, and what the captions on it must read against: its page colour, its ink and its accent. */
export interface Page {
  colour: string;
  ink: string;
  accent: string;
}

/** The page behind a card's captions, or null for a sticker (the captions read over the picture then). */
export function pageOf(template: RecipeTemplate | undefined): Page | null {
  if (template?.kind === 'post') return template.dark ? { colour: '#000000', ink: WHITE, accent: HIGHLIGHT.colour } : { colour: '#e9eef2', ink: INK, accent: ACCENT };
  if (template?.kind === 'news') return { colour: NEWS.page, ink: NEWS.yellow, accent: NEWS.yellow };
  return null;
}

// ------------------------------------------------------------------ text ---

const fontOf = (family: string, size: number) => `${size}px "${family}"`;

/** The words of `text` broken into lines no wider than `width` (a word wider than that is left alone, on its own line). */
function wrapLines(ctx: Canvas2D, text: string, width: number): string[] {
  const lines: string[] = [];
  let line = '';
  for (const word of text.split(/\s+/).filter(Boolean)) {
    const next = line ? `${line} ${word}` : word;
    if (line && ctx.measureText(next).width > width) {
      lines.push(line);
      line = word;
    } else line = next;
  }
  if (line) lines.push(line);
  return lines;
}

interface Setting {
  size: number;
  lines: string[];
}

/** The largest size from `biggest` down to `smallest` at which `text` is set in `family` in no more than `height`, `lineHeight` times its size a line; at the smallest, the lines that do not fit are cut off with a dots. */
function setText(ctx: Canvas2D, text: string, family: string, width: number, height: number, lineHeight: number, biggest: number, smallest: number): Setting {
  let set: Setting = { size: smallest, lines: [] };
  for (let size = biggest; size >= smallest; size -= 2) {
    ctx.font = fontOf(family, size);
    const lines = wrapLines(ctx, text, width);
    set = { size, lines };
    if (lines.length * size * lineHeight <= height + 0.5) return set;
  }
  const most = Math.max(1, Math.floor(height / (smallest * lineHeight)));
  if (set.lines.length > most) {
    const kept = set.lines.slice(0, most);
    let last = kept[most - 1]!;
    while (last.length > 1 && ctx.measureText(`${last}…`).width > width) last = last.slice(0, -1);
    kept[most - 1] = `${last}…`;
    set = { size: smallest, lines: kept };
  }
  return set;
}

type Fit = typeof setText;

/** `setText` that keeps its answers: the same text in the same room is set once, not again for every picture drawn. */
function remembering(): Fit {
  const seen = new Map<string, Setting>();
  return (ctx, text, family, width, height, lineHeight, biggest, smallest) => {
    const key = JSON.stringify([text, family, width, height, lineHeight, biggest, smallest]);
    let set = seen.get(key);
    if (!set) {
      set = setText(ctx, text, family, width, height, lineHeight, biggest, smallest);
      seen.set(key, set);
    }
    return set;
  };
}

/** Draws `lines` from `top`, each `size * lineHeight` tall, with their baseline set in the line's middle. */
function drawLines(ctx: Canvas2D, set: Setting, family: string, x: number, top: number, lineHeight: number, align: CanvasTextAlign = 'left'): void {
  ctx.font = fontOf(family, set.size);
  ctx.textAlign = align;
  ctx.textBaseline = 'middle';
  for (const [index, line] of set.lines.entries()) ctx.fillText(line, x, top + (index + 0.5) * set.size * lineHeight);
}

/** The text of the title: the lines of the clip's hook as one. */
const titleOf = (clip: ClipFile): string => clip.hook.lines.join(' ').replace(/\s+/g, ' ').trim();

/** The at most two letters the avatar shows: the first letter of the first and last word of the name. */
export function initials(name: string): string {
  const words = name.split(/\s+/).filter(Boolean);
  const letter = (word: string) => [...word.replace(/^[^\p{L}\p{N}]+/u, '')][0]?.toUpperCase() ?? '';
  return (words.length > 1 ? letter(words[0]!) + letter(words[words.length - 1]!) : letter(words[0] ?? '')) || '?';
}

const withAt = (handle: string): string => (handle.startsWith('@') ? handle : `@${handle}`);

// ----------------------------------------------------------------- cards ---

/** The measures of a card: the room round what is in a post card, the gap, the rows (`pad`, `gap`, `avatar`, `icons`) and the news card's banner, gap, ticker and the room kept under it. */
type Measures = Record<'pad' | 'gap' | 'avatar' | 'icons' | 'banner' | 'news_gap' | 'ticker' | 'safe_bottom', number>;

/** What the card layouts (`crates/engine/src/layouts/kinds/cards.rs`) wrote into a clip file before they wrote their measures there (`layout_settings.<layout>.measures`): such a file is drawn with these, as it always was. */
const FIRST_MEASURES: Measures = { pad: 44, gap: 28, avatar: 104, icons: 40, banner: 84, news_gap: 22, ticker: 66, safe_bottom: 330 };

/** The measures of the card the layout of `part` planned: the layout wrote them in the clip file, so that what draws the card and what laid it out cannot disagree. */
export function measuresOf(clip: ClipFile, part: number): Measures {
  const written = clip.layout_settings[clip.parts[part]?.layout ?? 'auto']?.measures ?? {};
  const measures = { ...FIRST_MEASURES };
  for (const name of Object.keys(measures) as (keyof Measures)[]) {
    const value = written[name];
    if (typeof value === 'number' && Number.isFinite(value)) measures[name] = value;
  }
  return measures;
}

/** A sticker goes no higher than this: the top of the frame is covered by the app's own marks. */
const STICKER_TOP = 140;
/** The ticker moves this many pixels a second. */
const TICKER_SPEED = 180;

/** Fills the frame with `colour`, except where the window is: a hole the video shows through. */
function page(ctx: Canvas2D, colour: string, window: Rect, radius: number, height: number): void {
  ctx.beginPath();
  ctx.rect(0, 0, CANVAS.width, height);
  ctx.roundRect(window.x, window.y, window.width, window.height, radius);
  ctx.fillStyle = colour;
  ctx.fill('evenodd');
}

/** The hole of a card's window: it is the placement of the picture the layout planned. */
function windowOf(clip: ClipFile, part: number): Rect {
  const layout = clip.parts[part]?.layout ?? 'auto';
  const placed = clip.layout_settings[layout]?.placement?.picture;
  if (!placed || (layout !== 'post_card' && layout !== 'news_card')) {
    throw new Problem('no_layouts', `The clip ${clip.id} has a card but no room planned for it: its layout is "${layout}", not a card layout.`, {
      fix: 'Plan the layouts again after choosing the card.',
      subject: clip.id,
    });
  }
  return placed;
}

/** How round the corners of a card's window are: the card layout writes its own (`corners.picture`), and the preview and the export read the same. */
function windowRadius(clip: ClipFile, part: number): number {
  return clip.layout_settings[clip.parts[part]?.layout ?? 'auto']?.corners?.picture ?? 0;
}

/** One small line drawing of an icon, centred on `cx`, `cy`, `s` across: reply, repost, like, share. No mark of any service's own. */
function icon(ctx: Canvas2D, kind: 'reply' | 'repost' | 'like' | 'share', cx: number, cy: number, s: number): void {
  ctx.beginPath();
  const h = s / 2;
  if (kind === 'reply') {
    ctx.roundRect(cx - h, cy - h * 0.9, s, s * 0.72, 9);
    ctx.moveTo(cx - h * 0.45, cy + h * 0.54);
    ctx.lineTo(cx - h * 0.45, cy + h);
    ctx.lineTo(cx + h * 0.05, cy + h * 0.54);
  } else if (kind === 'repost') {
    for (const [y, way] of [[cy - h * 0.4, 1] as const, [cy + h * 0.4, -1] as const]) {
      ctx.moveTo(cx - h * way, y);
      ctx.lineTo(cx + h * way, y);
      ctx.moveTo(cx + h * way - 0.45 * h * way, y - 0.35 * h);
      ctx.lineTo(cx + h * way, y);
      ctx.lineTo(cx + h * way - 0.45 * h * way, y + 0.35 * h);
    }
  } else if (kind === 'like') {
    ctx.moveTo(cx, cy + h * 0.85);
    ctx.bezierCurveTo(cx - h * 1.35, cy + h * 0.05, cx - h * 0.95, cy - h * 0.95, cx, cy - h * 0.35);
    ctx.bezierCurveTo(cx + h * 0.95, cy - h * 0.95, cx + h * 1.35, cy + h * 0.05, cx, cy + h * 0.85);
  } else {
    ctx.moveTo(cx, cy + h * 0.2);
    ctx.lineTo(cx, cy - h);
    ctx.moveTo(cx - h * 0.4, cy - h * 0.55);
    ctx.lineTo(cx, cy - h);
    ctx.lineTo(cx + h * 0.4, cy - h * 0.55);
    ctx.moveTo(cx - h * 0.8, cy - h * 0.1);
    ctx.lineTo(cx - h * 0.8, cy + h * 0.9);
    ctx.lineTo(cx + h * 0.8, cy + h * 0.9);
    ctx.lineTo(cx + h * 0.8, cy - h * 0.1);
  }
  ctx.stroke();
}

function drawPost(ctx: Canvas2D, clip: ClipFile, part: number, zone: Rect, template: Extract<RecipeTemplate, { kind: 'post' }>, height: number, fit: Fit): void {
  const window = windowOf(clip, part);
  const dark = template.dark;
  const colours = dark ? { card: '#16181c', border: '#2f3336', ink: WHITE } : { card: WHITE, border: '#d3dbe2', ink: INK };
  const radius = windowRadius(clip, part);
  const { pad, gap, avatar, icons } = measuresOf(clip, part);
  page(ctx, pageOf(template)!.colour, window, radius, height);
  // The card: its edge, its body with the window left out.
  const card = { x: zone.x - pad, y: zone.y - pad, width: zone.width + 2 * pad, height: window.y + window.height + gap + icons + pad - (zone.y - pad) };
  ctx.beginPath();
  ctx.roundRect(card.x, card.y, card.width, card.height, pad);
  ctx.roundRect(window.x, window.y, window.width, window.height, radius);
  ctx.fillStyle = colours.card;
  ctx.fill('evenodd');
  ctx.beginPath();
  ctx.roundRect(card.x, card.y, card.width, card.height, pad);
  ctx.strokeStyle = colours.border;
  ctx.lineWidth = dark ? 3 : 2;
  ctx.stroke();
  // The avatar: a round of the accent colour with the person's initials.
  ctx.beginPath();
  ctx.arc(zone.x + avatar / 2, zone.y + avatar / 2, avatar / 2, 0, Math.PI * 2);
  ctx.fillStyle = ACCENT;
  ctx.fill();
  ctx.fillStyle = WHITE;
  ctx.font = fontOf(SANS_BOLD, 40);
  ctx.textAlign = 'center';
  ctx.textBaseline = 'middle';
  ctx.fillText(initials(template.name), zone.x + avatar / 2, zone.y + avatar / 2 + 2);
  // The name and the handle, set smaller when they are long.
  const left = zone.x + avatar + 26;
  const room = zone.x + zone.width - left;
  const name = fit(ctx, template.name, SANS_BOLD, room, 48, 1.2, 40, 26);
  ctx.fillStyle = colours.ink;
  drawLines(ctx, { size: name.size, lines: [name.lines.join(' ')] }, SANS_BOLD, left, zone.y + avatar / 2 - 48, 1.2);
  const handle = fit(ctx, withAt(template.handle), SANS_LIGHT, room, 44, 1.2, 36, 24);
  ctx.fillStyle = MUTED;
  drawLines(ctx, { size: handle.size, lines: [handle.lines.join(' ')] }, SANS_LIGHT, left, zone.y + avatar / 2 + 2, 1.2);
  // The title is the post.
  const text = fit(ctx, titleOf(clip), SANS_LIGHT, zone.width, zone.height - avatar - gap, 1.3, 46, 28);
  ctx.fillStyle = colours.ink;
  drawLines(ctx, text, SANS_LIGHT, zone.x, zone.y + avatar + gap, 1.3);
  // A quiet row of icons under the window: no counts, nothing that is not the person's.
  ctx.strokeStyle = MUTED;
  ctx.lineWidth = 3.5;
  ctx.lineCap = 'round';
  ctx.lineJoin = 'round';
  const row = window.y + window.height + gap + icons / 2;
  (['reply', 'repost', 'like', 'share'] as const).forEach((kind, index) => icon(ctx, kind, zone.x + 24 + (index * (zone.width - 48)) / 3, row, 34));
}

/** The text that runs along the ticker: the title, then a dot, over and over. */
const tickerText = (clip: ClipFile): string => `${titleOf(clip).toUpperCase()}   ·   `;

/** How far the ticker has moved at `t`, in whole pixels (the picture changes by that much from one frame to the next). */
const tickerAt = (t: number, fps: number): number => Math.round(Math.round(t * fps) * (TICKER_SPEED / fps));

/** Where the news ticker's bar starts, from the top of a frame `height` tall. */
const tickerTop = (height: number, { safe_bottom, ticker }: Measures): number => height - safe_bottom - ticker;

/**
 * The news ticker: a red bar along the bottom of the frame with the title running along it, to the left. It is not part of the card's picture (which is then the
 * same from one frame to the next, with a hole where the bar goes): it is one wide strip, drawn once, that whatever shows the clip slides along under the card, a whole
 * number of pixels more at each frame (the export with ffmpeg, from the `ticker` of the caption list; the studio's preview with its own small canvas). All sizes are
 * those of the 1080-wide frame.
 */
export interface Ticker {
  /** Where the bar is on the frame, and how tall. */
  y: number;
  height: number;
  /** How many pixels a second the text moves to the left. */
  speed: number;
  /** The frame's rate that the moves are whole pixels at. */
  fps: number;
  /** How wide the strip is (the text repeated enough to cover the frame wherever the move has got to) and after how many pixels the text repeats; measured on a canvas, as it is drawn with the card's font. */
  measure(ctx: Canvas2D): { width: number; period: number };
  /** Draws the strip (as `measure` sized it), from the left edge of the canvas: the red bar and the text. */
  draw(ctx: Canvas2D, size: { width: number; period: number }): void;
  /** How many pixels the strip has gone to the left at `t` (seconds of the clip), given its `period`. */
  offset(t: number, period: number): number;
}

function tickerOf(clip: ClipFile, part: number, height: number, fps: number): Ticker {
  const text = tickerText(clip);
  const measures = measuresOf(clip, part);
  const bar = measures.ticker;
  const measured = (ctx: Canvas2D): number => {
    ctx.font = fontOf(SANS, 34);
    return ctx.measureText(text).width;
  };
  return {
    y: tickerTop(height, measures),
    height: bar,
    speed: TICKER_SPEED,
    fps,
    measure: (ctx) => {
      const period = measured(ctx);
      return { width: Math.ceil(period) + CANVAS.width, period };
    },
    draw: (ctx, { width, period }) => {
      ctx.font = fontOf(SANS, 34);
      ctx.fillStyle = NEWS.red;
      ctx.beginPath();
      ctx.rect(0, 0, width, bar);
      ctx.fill();
      ctx.textAlign = 'left';
      ctx.textBaseline = 'middle';
      ctx.fillStyle = WHITE;
      for (let x = 0; x < width; x += period) ctx.fillText(text, x, bar / 2 + 2);
    },
    offset: (t, period) => tickerAt(t, fps) % period,
  };
}

function drawNews(ctx: Canvas2D, clip: ClipFile, part: number, zone: Rect, height: number, fit: Fit): void {
  const window = windowOf(clip, part);
  const measures = measuresOf(clip, part);
  const { banner: bannerHeight, news_gap: gap } = measures;
  page(ctx, NEWS.page, window, windowRadius(clip, part), height);
  // The banner: red, with a white dot and the words, and a LIVE tag.
  const banner = { x: zone.x, y: zone.y - gap - bannerHeight, width: zone.width, height: bannerHeight };
  ctx.beginPath();
  ctx.roundRect(banner.x, banner.y, banner.width, banner.height, 10);
  ctx.fillStyle = NEWS.red;
  ctx.fill();
  ctx.beginPath();
  ctx.arc(banner.x + 46, banner.y + bannerHeight / 2, 11, 0, Math.PI * 2);
  ctx.fillStyle = WHITE;
  ctx.fill();
  ctx.font = fontOf(SANS_BOLD, 40);
  ctx.textAlign = 'left';
  ctx.textBaseline = 'middle';
  ctx.fillText('BREAKING NEWS', banner.x + 76, banner.y + bannerHeight / 2 + 2);
  ctx.font = fontOf(SANS_BOLD, 30);
  const live = ctx.measureText('LIVE').width + 32;
  ctx.beginPath();
  ctx.roundRect(banner.x + banner.width - 28 - live, banner.y + bannerHeight / 2 - 22, live, 44, 6);
  ctx.fillStyle = WHITE;
  ctx.fill();
  ctx.fillStyle = NEWS.red;
  ctx.textAlign = 'center';
  ctx.fillText('LIVE', banner.x + banner.width - 28 - live / 2, banner.y + bannerHeight / 2 + 2);
  // The headline: a faint block with a red edge, the title in capitals, in the middle of it.
  ctx.beginPath();
  ctx.rect(zone.x, zone.y, zone.width, zone.height);
  ctx.fillStyle = 'rgba(255,255,255,0.07)';
  ctx.fill();
  ctx.beginPath();
  ctx.rect(zone.x, zone.y, 14, zone.height);
  ctx.fillStyle = NEWS.red;
  ctx.fill();
  const room = zone.width - 14 - 2 * 32;
  const head = fit(ctx, titleOf(clip).toUpperCase(), SANS_BOLD, room, zone.height - 48, 1.18, 50, 28);
  ctx.fillStyle = WHITE;
  drawLines(ctx, head, SANS_BOLD, zone.x + 14 + 32, zone.y + (zone.height - head.lines.length * head.size * 1.18) / 2, 1.18);
  // A thin outline round the window.
  ctx.beginPath();
  ctx.rect(window.x - 1.5, window.y - 1.5, window.width + 3, window.height + 3);
  ctx.rect(window.x, window.y, window.width, window.height);
  ctx.fillStyle = 'rgba(255,255,255,0.35)';
  ctx.fill('evenodd');
  // The ticker goes along the bottom, under the card: a hole is left for it.
  ctx.clearRect(0, tickerTop(height, measures), CANVAS.width, measures.ticker);
}

// -------------------------------------------------------------- stickers ---

/** A sticker may be this much taller than the title zone, if the captions' room starts low enough (the zone is clear of faces, and a little below it is likelier than not). */
const STICKER_MORE = 1.35;

/**
 * The sticker's box: where it goes in its zone, and how much of its natural size it can have there (`limit` is the top of the captions' room). The
 * title zone is clear of faces only down to its own bottom edge, the top of the frame (`clear`) to its whole height.
 */
function stickerAt(zone: Rect, limit: number, width: number, height: number, left?: number, clear = false): { x: number; y: number; scale: number } {
  const top = clear ? zone.y : Math.max(zone.y, STICKER_TOP);
  const bottom = Math.min(zone.y + zone.height * (clear ? 1 : STICKER_MORE), limit - 24);
  const scale = Math.min(1, (bottom - top) / height, zone.width / width);
  return { x: left ?? zone.x + (zone.width - width * scale) / 2, y: top, scale };
}

/** Draws a white sticker `width` x `height` at `x`, `y` with a soft shadow. */
function sticker(ctx: Canvas2D, x: number, y: number, width: number, height: number, radius: number | number[]): void {
  ctx.save();
  ctx.shadowColor = 'rgba(0,0,0,0.4)';
  ctx.shadowBlur = 30;
  ctx.shadowOffsetY = 10;
  ctx.beginPath();
  ctx.roundRect(x, y, width, height, radius);
  ctx.fillStyle = WHITE;
  ctx.fill();
  ctx.restore();
}

/** Runs `paint` with the origin at the sticker's top left corner and the sticker's own size scaled to what fits (`at`). */
function withSticker(ctx: Canvas2D, at: { x: number; y: number; scale: number }, paint: () => void): void {
  ctx.save();
  ctx.translate(at.x, at.y);
  ctx.scale(at.scale, at.scale);
  paint();
  ctx.restore();
}

function drawHook(ctx: Canvas2D, clip: ClipFile, zone: Rect, limit: number, clear: boolean, fit: Fit): void {
  const text = titleOf(clip);
  const room = 940 - 2 * 34;
  const set = fit(ctx, text, SANS_BOLD, room, 4 * 58 * 1.18, 1.18, 58, 36);
  ctx.font = fontOf(SANS_BOLD, set.size);
  const widest = Math.max(...set.lines.map((line) => ctx.measureText(line).width));
  const [width, height] = [widest + 2 * 34, set.lines.length * set.size * 1.18 + 2 * 30];
  const at = stickerAt(zone, limit, width, height, undefined, clear);
  withSticker(ctx, at, () => {
    sticker(ctx, 0, 0, width, height, 32);
    ctx.fillStyle = INK;
    drawLines(ctx, set, SANS_BOLD, width / 2, 30, 1.18, 'center');
  });
}

function drawPoll(ctx: Canvas2D, zone: Rect, limit: number, clear: boolean, template: Extract<RecipeTemplate, { kind: 'poll' }>, fit: Fit): void {
  const [width, pad, bar, gap] = [860, 28, 66, 14];
  const question = fit(ctx, template.question, SANS_BOLD, width - 2 * pad, 2 * 40 * 1.2, 1.2, 40, 28);
  const height = pad + question.lines.length * question.size * 1.2 + gap + 2 * bar + gap + pad;
  const at = stickerAt(zone, limit, width, height, undefined, clear);
  withSticker(ctx, at, () => {
    sticker(ctx, 0, 0, width, height, 36);
    ctx.fillStyle = INK;
    drawLines(ctx, question, SANS_BOLD, pad, pad, 1.2);
    let y = pad + question.lines.length * question.size * 1.2 + gap;
    for (const answer of [template.a, template.b]) {
      ctx.beginPath();
      ctx.roundRect(pad, y, width - 2 * pad, bar, 20);
      ctx.fillStyle = '#e9e9ef';
      ctx.fill();
      const set = fit(ctx, answer, SANS_LIGHT, width - 2 * pad - 52 - 36, bar, 1.2, 34, 24);
      ctx.fillStyle = INK;
      drawLines(ctx, { size: set.size, lines: [set.lines.join(' ')] }, SANS_LIGHT, pad + 24, y + (bar - set.size * 1.2) / 2, 1.2);
      // An empty round to tap: there is no result on it.
      ctx.beginPath();
      ctx.arc(width - pad - 34, y + bar / 2, 13, 0, Math.PI * 2);
      ctx.strokeStyle = MUTED;
      ctx.lineWidth = 3;
      ctx.stroke();
      y += bar + gap;
    }
  });
}

function drawComment(ctx: Canvas2D, zone: Rect, limit: number, clear: boolean, template: Extract<RecipeTemplate, { kind: 'comment' }>, fit: Fit): void {
  const width = 720;
  const [padX, padY] = [32, 26];
  const label = 30;
  const set = fit(ctx, `“${template.text}”`, SANS_LIGHT, width - 2 * padX, 3 * 42 * 1.25, 1.25, 42, 28);
  const height = padY + label * 1.2 + 6 + set.lines.length * set.size * 1.25 + padY;
  const at = stickerAt(zone, limit, width, height, 64, clear);
  withSticker(ctx, at, () => {
    sticker(ctx, 0, 0, width, height, [36, 36, 36, 8]);
    ctx.fillStyle = '#6a6a70';
    drawLines(ctx, { size: label, lines: ['Replying to a comment'] }, SANS, padX, padY, 1.2);
    ctx.fillStyle = INK;
    drawLines(ctx, set, SANS_LIGHT, padX, padY + label * 1.2 + 6, 1.25);
  });
}

// ----------------------------------------------------------------- scene ---

/** What the scene needs of a template: the part of the clip it is drawn for, its key (the same for two moments exactly when their pictures are) and how to draw it. */
export interface Drawn {
  key(t: number): string;
  paint(ctx: Canvas2D, t: number): void;
  /** What moves on its own under the picture (the news ticker): not part of `paint`, so that `key` does not change with it. */
  ticker?: Ticker;
}

/** Where a sticker goes: the room at the top of the frame when the layout has some clear of the faces, else the title zone (below them). */
export const stickerRoom = (zones: Zones): { zone: Rect; clear: boolean } => (zones.sticker ? { zone: zones.sticker, clear: true } : { zone: zones.title, clear: false });

/** The template of a part of the clip, drawn in the title zone of `zones`. `fps` is the picture's: the ticker moves a whole step every frame. */
export function drawn(clip: ClipFile, template: RecipeTemplate, part: number, zones: Zones, fps: number): Drawn {
  const zone = zones.title;
  const height = canvasOf(clip).height;
  const fit = remembering();
  const { kind } = template;
  const room = stickerRoom(zones);
  switch (template.kind) {
    case 'post':
      return { key: () => kind, paint: (ctx) => drawPost(ctx, clip, part, zone, template, height, fit) };
    case 'news':
      return { key: () => kind, paint: (ctx) => drawNews(ctx, clip, part, zone, height, fit), ticker: tickerOf(clip, part, height, fps) };
    case 'hook':
      return { key: () => kind, paint: (ctx) => drawHook(ctx, clip, room.zone, zones.captions.y, room.clear, fit) };
    case 'poll':
      return { key: () => kind, paint: (ctx) => drawPoll(ctx, room.zone, zones.captions.y, room.clear, template, fit) };
    case 'comment':
      return { key: () => kind, paint: (ctx) => drawComment(ctx, room.zone, zones.captions.y, room.clear, template, fit) };
  }
}
