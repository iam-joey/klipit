// Motion graphics ("motion moments"): a few seconds of drawing over the picture at a moment of the talk. Each kind is drawn after a reel:
//
//   side_text  a big keyword beside the speaker with a small line under it, word by word (prime.thinkers DedZJAwS0iZ)
//   count      a big number that counts up, with a few small words under it, over a dimmed picture (nathanazareth DeK988mxoYq)
//   gauge      a white card with a five-colour meter whose needle sweeps to the value (prime.thinkers DcwAnnSSLXz)
//   quote      a paper card on which the quote is typed word by word over a yellow marker line (draxium.7 DfUFd16p4jq)
//   pop        a big glowing emoji that drops onto the chest on a word (cortexarchive DXcSwPVTOlM)
//
// A moment never covers the captions or the title, and keeps out of the parts of a 9:16 frame that Instagram's own buttons and text cover.

import type { Canvas2D } from './canvas.ts';
import type { Motion, Rect } from './clipfile.ts';
import { clamp, easeOutCubic, smoothstep } from './ease.ts';
import type { StickerArt } from './effects.ts';

export const MOTION_KINDS = ['side_text', 'count', 'gauge', 'quote', 'pop'] as const;

/**
 * Where Instagram draws over a 9:16 reel, as shares of the frame: its header at the top, the name, text and sound under `bottom`, and the column of
 * buttons (like, comment, share) right of `buttons.x` from `buttons.y` down.
 */
export const INSTAGRAM = { top: 0.1, bottom: 0.78, buttons: { x: 0.86, y: 0.5 }, side: 0.045 };
/** How far a moment keeps from the captions, the title and a face, in pixels of the frame. */
const GAP = 24;

/** What the moment has round it on the frame at its part of the clip. */
export interface Surroundings {
  frame: { width: number; height: number };
  /** The picture's rectangle; the whole frame when the layout has none of its own. */
  picture: Rect;
  /** The rooms the captions, the title and the hook's words are drawn in while the moment is on: it is never on them. */
  taken: Rect[];
  faces: Rect[];
  /** When the words said during the moment begin, in seconds from its start: words of the moment come in step with them. */
  spoken: number[];
  /** The sticker picture of a `pop`. */
  art?: StickerArt;
  /** The video's own accent colour and fonts, in place of each kind's (a clip with a `motion_style`). */
  style?: { accent: string; display: string; text: string };
}

export interface MotionDrawing {
  /** Where it is on the frame (without its dimming of the picture). */
  box: Rect;
  /** Says how it looks `after` seconds from its start: the same for two moments exactly when their pictures are. */
  key(after: number): string;
  paint(ctx: Canvas2D, after: number): void;
}

/** The part of the frame that is clear of Instagram's own things (the whole frame less a margin, for a shape that is not 9:16). */
export function safeArea(frame: { width: number; height: number }): Rect {
  const tall = frame.height > frame.width * 1.5;
  const x = Math.round(INSTAGRAM.side * frame.width);
  const top = Math.round((tall ? INSTAGRAM.top : INSTAGRAM.side) * frame.height);
  const bottom = Math.round((tall ? INSTAGRAM.bottom : 1 - INSTAGRAM.side) * frame.height);
  return { x, y: top, width: frame.width - 2 * x, height: bottom - top };
}

/** The tallest band of the safe area with no captions and no title in it; as wide as Instagram's buttons leave it. */
export function freeBand({ frame, taken }: Pick<Surroundings, 'frame' | 'taken'>): Rect {
  const safe = safeArea(frame);
  let bands = [{ from: safe.y, to: safe.y + safe.height }];
  for (const room of taken) {
    if (room.height <= 0) continue;
    const [from, to] = [room.y - GAP, room.y + room.height + GAP];
    bands = bands.flatMap((band) => [{ from: band.from, to: Math.min(band.to, from) }, { from: Math.max(band.from, to), to: band.to }]).filter((band) => band.to > band.from);
  }
  const best = bands.reduce((most, band) => (band.to - band.from > most.to - most.from ? band : most), { from: safe.y, to: safe.y });
  const tall = frame.height > frame.width * 1.5;
  const right = tall && best.to > INSTAGRAM.buttons.y * frame.height ? INSTAGRAM.buttons.x * frame.width : safe.x + safe.width;
  return { x: safe.x, y: best.from, width: right - safe.x, height: best.to - best.from };
}

const biggest = (faces: Rect[]): Rect | null => (faces.length ? faces.reduce((best, one) => (one.width * one.height > best.width * best.height ? one : best)) : null);

/** A box of `width` by `height` (made smaller to fit the band) as near as it can be to the middle of `on`, inside the band. */
function centred(band: Rect, on: Rect, width: number, height: number, frame: { width: number }): Rect & { scale: number } {
  const scale = Math.min(1, band.width / width, band.height / height);
  const [w, h] = [width * scale, height * scale];
  const x = clamp(frame.width / 2 - w / 2, band.x, band.x + band.width - w);
  const y = clamp(on.y + on.height / 2 - h / 2, band.y, band.y + band.height - h);
  return { x, y, width: w, height: h, scale };
}

/**
 * When each of `count` words comes, in seconds from the moment's start: in step with the words spoken in it (the i-th of ours with its share of theirs),
 * `step` apart when none are, and all of them in by `latest`.
 */
export function wordTimes(count: number, spoken: number[], latest: number, step: number): number[] {
  return Array.from({ length: count }, (_, index) => {
    let at = index * step;
    if (spoken.length) {
      const share = Math.floor((index * spoken.length) / count);
      // Two of ours that fall on one spoken word still come one after the other.
      at = spoken[share]! + (index - Math.ceil((share * count) / spoken.length)) * step;
    }
    return Math.max(0, Math.min(at, (latest * (index + 1)) / count));
  });
}

const FADE = 0.15;
const fadeIn = (after: number, from: number, seconds = FADE) => clamp((after - from) / seconds);
/** All of a moment fades away over its last moments. */
const leaving = (after: number, length: number) => clamp((length - after) / FADE);
const two = (value: number) => value.toFixed(2);
const words = (text: string | undefined) => (text ?? '').split(/\s+/).filter(Boolean);

/** The size (at most `most`) at which `text` in `font` is no wider than `width`. */
function fitting(ctx: Canvas2D, font: string, text: string, width: number, most: number): number {
  ctx.font = `100px "${font}"`;
  return Math.min(most, (100 * width) / Math.max(1, ctx.measureText(text).width));
}

/** Words put into lines no wider than `width` at the font set on `ctx`: the numbers of the words of each line. */
function broken(ctx: Canvas2D, list: string[], width: number): number[][] {
  const lines: number[][] = [];
  let line = '';
  for (const [index, word] of list.entries()) {
    const longer = line ? `${line} ${word}` : word;
    if (line && ctx.measureText(longer).width <= width) {
      lines[lines.length - 1]!.push(index);
      line = longer;
    } else {
      lines.push([index]);
      line = word;
    }
  }
  return lines;
}

function dim(ctx: Canvas2D, picture: Rect, opacity: number): void {
  if (opacity <= 0) return;
  ctx.save();
  ctx.globalAlpha = opacity;
  ctx.fillStyle = '#000000';
  ctx.beginPath();
  ctx.rect(picture.x, picture.y, picture.width, picture.height);
  ctx.fill();
  ctx.restore();
}

// ------------------------------------------------------------------------------------------------ side_text ---

const SIDE = { font: 'League Gothic', cream: '#fbeabb', white: '#ffffff', most: 250, sub: 0.4, leastRoom: 330, shadow: 'rgba(0,0,0,0.6)' };

/** The room for words beside the speaker: the wider side of the faces, else under them, else over them. */
function besideRoom(around: Surroundings): Rect {
  const band = freeBand(around);
  const { faces } = around;
  if (!faces.length) return { x: band.x, y: band.y + band.height * 0.25, width: band.width * 0.62, height: band.height * 0.5 };
  const left = Math.min(...faces.map((face) => face.x));
  const right = Math.max(...faces.map((face) => face.x + face.width));
  const top = Math.min(...faces.map((face) => face.y));
  const bottom = Math.max(...faces.map((face) => face.y + face.height));
  const sides = [
    { x: band.x, width: left - GAP - band.x },
    { x: right + GAP, width: band.x + band.width - right - GAP },
  ];
  const side = sides[0]!.width >= sides[1]!.width ? sides[0]! : sides[1]!;
  if (side.width >= SIDE.leastRoom) {
    const height = Math.min(460, band.height);
    return { x: side.x, width: side.width, y: clamp((top + bottom) / 2 - height / 2, band.y, band.y + band.height - height), height };
  }
  // Under the faces (at the chest), or over them; with no room either way, the foot of the band.
  const under = { y: Math.max(band.y, bottom + GAP), end: band.y + band.height };
  const over = { y: band.y, end: Math.min(band.y + band.height, top - GAP) };
  const pick = under.end - under.y >= 160 || under.end - under.y >= over.end - over.y ? under : over;
  const height = pick.end - pick.y >= 120 ? pick.end - pick.y : Math.min(300, band.height);
  return { x: band.x, width: band.width, y: pick.end - pick.y >= 120 ? pick.y : band.y + band.height - height, height: Math.min(height, 460) };
}

function sideText(motion: Motion, around: Surroundings, length: number): MotionDrawing {
  const big = words(motion.text).map((word) => word.toUpperCase());
  const small = words(motion.sub).map((word) => word.toUpperCase());
  const room = besideRoom(around);
  const [display, plain] = [around.style?.display ?? SIDE.font, around.style?.text ?? SIDE.font];
  const times = wordTimes(big.length + small.length, around.spoken, Math.max(0.2, length * 0.65), 0.2);
  const shown = (after: number) => times.map((at) => fadeIn(after, at));
  let made: { run: string; font: string; x: number; y: number; size: number; colour: string; index: number }[] | null = null;
  const layout = (ctx: Canvas2D) => {
    // A long keyword goes on two lines rather than getting small.
    ctx.font = `100px "${display}"`;
    const whole = big.join(' ');
    const split = big.length > 1 && fitting(ctx, display, whole, room.width, SIDE.most) < 150;
    ctx.font = `100px "${display}"`;
    const lines = split ? broken(ctx, big, Math.max(...big.map((word) => ctx.measureText(word).width), ctx.measureText(whole).width * 0.6)) : [big.map((_, index) => index)];
    let size = Math.min(...lines.map((line) => fitting(ctx, display, line.map((index) => big[index]!).join(' '), room.width, SIDE.most)));
    const subSize = clamp(size * SIDE.sub, 54, 90);
    ctx.font = `${subSize}px "${plain}"`;
    const subLines = small.length ? broken(ctx, small, room.width) : [];
    const under = subLines.length * subSize * 1.08;
    if (size * lines.length * 0.86 + under > room.height) size = Math.max(40, (room.height - under) / (lines.length * 0.86));
    const out: NonNullable<typeof made> = [];
    let y = room.y + Math.max(0, room.height - size * lines.length * 0.86 - under) / 2;
    const put = (line: number[], list: string[], font: string, lineSize: number, colour: string, offset: number) => {
      ctx.font = `${lineSize}px "${font}"`;
      let x = room.x;
      for (const index of line) {
        out.push({ run: list[index]!, font, x, y, size: lineSize, colour, index: index + offset });
        x += ctx.measureText(`${list[index]!} `).width;
      }
    };
    for (const line of lines) {
      y += size * 0.84;
      put(line, big, display, size, around.style?.accent ?? SIDE.cream, 0);
      y += size * 0.02;
    }
    for (const line of subLines) {
      y += subSize * 1.08;
      put(line, small, plain, subSize, SIDE.white, big.length);
    }
    return out;
  };
  return {
    box: room,
    key: (after) => `${shown(after).map(two).join(',')}|${two(leaving(after, length))}`,
    paint(ctx, after) {
      made ??= layout(ctx);
      const opacity = shown(after);
      ctx.save();
      ctx.textAlign = 'left';
      ctx.textBaseline = 'alphabetic';
      ctx.shadowColor = SIDE.shadow;
      ctx.shadowBlur = 22;
      ctx.shadowOffsetY = 4;
      for (const word of made) {
        const alpha = opacity[word.index]! * leaving(after, length);
        if (alpha <= 0) continue;
        ctx.globalAlpha = alpha;
        ctx.font = `${word.size}px "${word.font}"`;
        ctx.fillStyle = word.colour;
        // Each word drifts up into its place as it fades in.
        ctx.fillText(word.run, word.x, word.y + (1 - opacity[word.index]!) * word.size * 0.12);
      }
      ctx.restore();
    },
  };
}

// ---------------------------------------------------------------------------------------------------- count ---

const COUNT = { font: 'Inter Bold', most: 104, width: 0.62, small: 0.46, dim: 0.5, seconds: 1.8 };

/** The number at `share` of its count: the reel starts a good way up (about a third) and climbs at one pace; a small number starts at nothing. */
export function counted(value: number, share: number): number {
  const from = Math.abs(value) <= 20 ? 0 : value * 0.35;
  const decimals = Math.min(2, (String(value).split('.')[1] ?? '').length);
  const at = from + (value - from) * clamp(share);
  return share >= 1 ? value : Number(at.toFixed(decimals));
}

/** A number as it is written: thousands with commas, and as many decimals as the value it counts to has. A year (1900 to 2100, no unit) has no comma. */
export function written(motion: Pick<Motion, 'value' | 'prefix' | 'suffix'>, at: number): string {
  const value = motion.value ?? 0;
  const decimals = Math.min(2, (String(value).split('.')[1] ?? '').length);
  const year = !motion.prefix && !motion.suffix && Number.isInteger(value) && value >= 1900 && value <= 2100;
  const number = at.toLocaleString('en-US', { minimumFractionDigits: decimals, maximumFractionDigits: decimals, useGrouping: !year });
  return `${motion.prefix ?? ''}${number}${motion.suffix ?? ''}`;
}

function count(motion: Motion, around: Surroundings, length: number): MotionDrawing {
  const under = words(motion.text);
  const final = written(motion, motion.value ?? 0);
  const counting = Math.min(COUNT.seconds, length * 0.65);
  const times = wordTimes(under.length, around.spoken, counting, 0.35);
  const band = freeBand(around);
  const [display, plain] = [around.style?.display ?? COUNT.font, around.style?.text ?? COUNT.font];
  const width = Math.min(band.width, COUNT.width * around.frame.width + 80);
  const box = centred(band, around.picture, width, COUNT.most * (under.length ? 1.35 : 1), around.frame);
  const shownAt = (after: number) => written(motion, counted(motion.value ?? 0, after / counting));
  const alpha = (after: number) => fadeIn(after, 0) * leaving(after, length);
  return {
    box,
    key: (after) => `${shownAt(after)}|${times.map((at) => two(fadeIn(after, at))).join(',')}|${two(alpha(after))}`,
    paint(ctx, after) {
      const opacity = alpha(after);
      dim(ctx, around.picture, COUNT.dim * opacity);
      ctx.save();
      ctx.textAlign = 'left';
      ctx.textBaseline = 'alphabetic';
      ctx.fillStyle = '#ffffff';
      ctx.shadowColor = 'rgba(0,0,0,0.45)';
      ctx.shadowBlur = 16;
      const size = fitting(ctx, display, final, box.width, COUNT.most * box.scale);
      const smallSize = under.length ? fitting(ctx, plain, under.join(' '), box.width, size * COUNT.small) : 0;
      const tall = size * 0.75 + (under.length ? smallSize * 1.15 : 0);
      const top = box.y + (box.height - tall) / 2;
      const cx = box.x + box.width / 2;
      ctx.globalAlpha = opacity;
      ctx.font = `${size}px "${display}"`;
      ctx.fillStyle = around.style?.accent ?? '#ffffff';
      const now = shownAt(after);
      ctx.fillText(now, cx - ctx.measureText(now).width / 2, top + size * 0.75);
      if (under.length) {
        ctx.font = `${smallSize}px "${plain}"`;
        ctx.fillStyle = '#ffffff';
        let x = cx - ctx.measureText(under.join(' ')).width / 2;
        for (const [index, word] of under.entries()) {
          ctx.globalAlpha = opacity * fadeIn(after, times[index]!);
          ctx.fillText(word, x, top + tall);
          x += ctx.measureText(`${word} `).width;
        }
      }
      ctx.restore();
    },
  };
}

// ---------------------------------------------------------------------------------------------------- gauge ---

/** The card and the meter, in the units of the reel's own picture (1900 wide). */
const GAUGE = {
  width: 1900, height: 1078, hub: { x: 953, y: 984 }, outer: 632, inner: 337, needle: 456, title: { y: 128, size: 92 }, label: 62,
  colours: ['#00ca30', '#9ac934', '#fdcb32', '#fd6100', '#fd0000'], card: '#fbfafc', ink: '#17171a', needleInk: '#2f2e33', gap: 18,
  /** Where the needle starts (of 0 to 100), and how long it takes to get to the value. */
  from: 10, seconds: 2.2, slide: 0.25,
};

function gauge(motion: Motion, around: Surroundings, length: number): MotionDrawing {
  const value = clamp(motion.value ?? 80, 0, 100);
  const title = (motion.text ?? '').toUpperCase();
  const band = freeBand(around);
  const width = Math.min(940, band.width);
  const height = (width * GAUGE.height) / GAUGE.width;
  // The reel's card is a picture of its own; over a speaker it goes under the face when there is room for most of it there.
  const face = biggest(around.faces);
  const top = face ? face.y + face.height + GAP : band.y;
  const under = { ...band, y: Math.max(band.y, top), height: band.y + band.height - Math.max(band.y, top) };
  const box = centred(face && under.height >= height * 0.75 ? under : band, around.picture, width, height, around.frame);
  const sweep = Math.min(GAUGE.seconds, length * 0.7);
  const plain = around.style?.text ?? 'Inter Medium';
  // With an accent of its own the meter is that one colour, from pale to full.
  const colours = around.style ? GAUGE.colours.map((_, index) => `${around.style!.accent}${['47', '75', 'a3', 'd1', 'ff'][index]}`) : GAUGE.colours;
  const needle = (after: number) => GAUGE.from + (value - GAUGE.from) * smoothstep((after - GAUGE.slide) / sweep);
  const arrive = (after: number) => easeOutCubic(fadeIn(after, 0, GAUGE.slide));
  return {
    box,
    key: (after) => `${needle(after).toFixed(1)}|${arrive(after).toFixed(3)}|${two(leaving(after, length))}`,
    paint(ctx, after) {
      const in_ = arrive(after);
      const unit = box.width / GAUGE.width;
      ctx.save();
      ctx.globalAlpha = in_ * leaving(after, length);
      // It slides down into its place.
      ctx.translate(box.x, box.y - (1 - in_) * Math.min(120, box.height * 0.25));
      ctx.scale(unit, unit);
      ctx.shadowColor = 'rgba(0,0,0,0.45)';
      ctx.shadowBlur = 30 * unit;
      ctx.shadowOffsetY = 10 * unit;
      ctx.fillStyle = GAUGE.card;
      ctx.beginPath();
      ctx.roundRect(0, 0, GAUGE.width, GAUGE.height, 28);
      ctx.fill();
      ctx.shadowColor = 'rgba(0,0,0,0)';
      ctx.shadowBlur = 0;
      ctx.shadowOffsetY = 0;
      ctx.textAlign = 'center';
      ctx.textBaseline = 'alphabetic';
      ctx.fillStyle = GAUGE.ink;
      if (title) {
        ctx.font = `${fitting(ctx, plain, title, GAUGE.width * 0.9, GAUGE.title.size)}px "${plain}"`;
        ctx.fillText(title, GAUGE.width / 2, GAUGE.title.y);
      }
      const { x, y } = GAUGE.hub;
      for (const [index, colour] of colours.entries()) {
        ctx.fillStyle = colour;
        ctx.beginPath();
        ctx.moveTo(x, y);
        ctx.arc(x, y, GAUGE.outer, Math.PI + (index * Math.PI) / 5, Math.PI + ((index + 1) * Math.PI) / 5);
        ctx.closePath();
        ctx.fill();
      }
      ctx.strokeStyle = GAUGE.card;
      ctx.lineWidth = GAUGE.gap;
      for (let index = 1; index < 5; index++) {
        const angle = Math.PI + (index * Math.PI) / 5;
        ctx.beginPath();
        ctx.moveTo(x, y);
        ctx.lineTo(x + Math.cos(angle) * (GAUGE.outer + 4), y + Math.sin(angle) * (GAUGE.outer + 4));
        ctx.stroke();
      }
      ctx.fillStyle = GAUGE.card;
      ctx.beginPath();
      ctx.arc(x, y, GAUGE.inner, 0, Math.PI * 2);
      ctx.fill();
      // The labels round the top, each turned with the meter.
      ctx.fillStyle = GAUGE.ink;
      ctx.font = `${GAUGE.label}px "${plain}"`;
      for (const [label, degrees, reach] of [['LOW', -54, 1.1], ['NORMAL', 0, 1.07], ['HIGH', 54, 1.1]] as const) {
        const angle = ((degrees - 90) * Math.PI) / 180;
        ctx.save();
        ctx.translate(x + Math.cos(angle) * GAUGE.outer * reach, y + Math.sin(angle) * GAUGE.outer * reach);
        ctx.rotate((degrees * Math.PI) / 180);
        ctx.fillText(label, 0, 0);
        ctx.restore();
      }
      ctx.save();
      ctx.translate(x, y);
      ctx.rotate(Math.PI + (needle(after) / 100) * Math.PI);
      ctx.fillStyle = GAUGE.needleInk;
      ctx.beginPath();
      ctx.moveTo(0, -46);
      ctx.lineTo(GAUGE.needle, -3);
      ctx.lineTo(GAUGE.needle, 3);
      ctx.lineTo(0, 46);
      ctx.closePath();
      ctx.fill();
      ctx.restore();
      for (const [radius, colour] of [[74, GAUGE.needleInk], [55, '#ffffff'], [42, GAUGE.needleInk]] as const) {
        ctx.fillStyle = colour;
        ctx.beginPath();
        ctx.arc(x, y, radius, 0, Math.PI * 2);
        ctx.fill();
      }
      ctx.restore();
    },
  };
}

// ---------------------------------------------------------------------------------------------------- quote ---

// `thin`: the bundled serif is the bold one; this much of its outline, as a share of the size, is painted back over with the marker.
const QUOTE = { font: 'Gelasio Bold', side: 820, size: 72, thin: 0.013, ink: '#141210', marker: '#d6bf1c', paper: ['#d9d2bf', '#c3bba6', '#7d7564'], dim: 0.62, grain: 2200 };

function quote(motion: Motion, around: Surroundings, length: number): MotionDrawing {
  const list = words(motion.text);
  const band = freeBand(around);
  const box = centred(band, around.picture, QUOTE.side, QUOTE.side, around.frame);
  const times = wordTimes(list.length, around.spoken, Math.max(0.3, length * 0.7), 0.28);
  const typed = (after: number) => times.filter((at) => after >= at).length;
  const arrive = (after: number) => easeOutCubic(fadeIn(after, 0, 0.12));
  const [font, marker] = [around.style?.display ?? QUOTE.font, around.style?.accent ?? QUOTE.marker];
  let lines: { words: number[]; width: number }[] | null = null;
  let size = QUOTE.size;
  const layout = (ctx: Canvas2D) => {
    const width = QUOTE.side * 0.8;
    size = QUOTE.size;
    for (;;) {
      ctx.font = `${size}px "${font}"`;
      const made = broken(ctx, list, width).map((line) => ({ words: line, width: ctx.measureText(line.map((index) => list[index]!).join(' ')).width }));
      if ((made.length * size * 1.7 <= QUOTE.side * 0.8 && made.every((line) => line.width <= width)) || size <= 30) return made;
      size -= 4;
    }
  };
  return {
    box,
    key: (after) => `${typed(after)}|${two(arrive(after))}|${two(leaving(after, length))}`,
    paint(ctx, after) {
      lines ??= layout(ctx);
      const opacity = arrive(after) * leaving(after, length);
      dim(ctx, around.picture, QUOTE.dim * opacity);
      const unit = (box.width / QUOTE.side) * (0.94 + 0.06 * arrive(after));
      const half = QUOTE.side / 2;
      ctx.save();
      ctx.globalAlpha = opacity;
      ctx.translate(box.x + box.width / 2, box.y + box.height / 2);
      ctx.scale(unit, unit);
      const paper = ctx.createRadialGradient(0, 0, 0, 0, 0, QUOTE.side * 0.72);
      paper.addColorStop(0, QUOTE.paper[0]!);
      paper.addColorStop(0.6, QUOTE.paper[1]!);
      paper.addColorStop(1, QUOTE.paper[2]!);
      ctx.fillStyle = paper;
      ctx.beginPath();
      ctx.rect(-half, -half, QUOTE.side, QUOTE.side);
      ctx.fill();
      // The grain of the paper: the same specks every time, in place of a picture of paper.
      let seed = 7;
      const next = () => (seed = (seed * 16807) % 2147483647) / 2147483647;
      for (const speck of ['rgba(60,50,30,0.13)', 'rgba(255,252,240,0.16)']) {
        ctx.fillStyle = speck;
        ctx.beginPath();
        for (let n = 0; n < QUOTE.grain; n++) ctx.rect(next() * (QUOTE.side - 4) - half, next() * (QUOTE.side - 4) - half, 3, 2);
        ctx.fill();
      }
      const done = typed(after);
      const step = size * 1.7;
      ctx.font = `${size}px "${font}"`;
      ctx.textAlign = 'left';
      ctx.textBaseline = 'alphabetic';
      for (const [row, line] of lines.entries()) {
        if (done <= line.words[0]!) break;
        const x = -line.width / 2;
        const y = (row - (lines.length - 1) / 2) * step + size * 0.35;
        ctx.fillStyle = marker;
        ctx.beginPath();
        ctx.roundRect(x - 14, y - size * 0.92, line.width + 28, size * 1.24, 5);
        ctx.fill();
        ctx.fillStyle = QUOTE.ink;
        const said = line.words.filter((index) => index < done).map((index) => list[index]!).join(' ');
        ctx.fillText(said, x, y);
        ctx.strokeStyle = marker;
        ctx.lineWidth = size * QUOTE.thin;
        ctx.strokeText(said, x, y);
      }
      ctx.restore();
    },
  };
}

// ------------------------------------------------------------------------------------------------------ pop ---

const POP_EMOJI = { size: 0.24, from: 2.2, seconds: 0.4, ghost: 1.28 };

function pop(_motion: Motion, around: Surroundings, length: number): MotionDrawing {
  const band = freeBand(around);
  const { faces, frame } = around;
  const size = Math.min(POP_EMOJI.size * frame.width, band.height);
  const face = biggest(faces);
  // On the chest under the face; with no face, low in the picture. A wide frame has no room under a face: there it goes in the wider room at a side of it.
  let across = face ? face.x + face.width / 2 : frame.width / 2;
  let wanted = face ? face.y + face.height + GAP + size / 2 : around.picture.y + around.picture.height * 0.7;
  if (face && frame.width > frame.height && wanted + size / 2 > band.y + band.height) {
    const [left, right] = [face.x - GAP - band.x, band.x + band.width - (face.x + face.width + GAP)];
    if (Math.max(left, right) >= size) {
      across = left >= right ? band.x + left / 2 : band.x + band.width - right / 2;
      wanted = face.y + face.height / 2;
    }
  }
  const cx = clamp(across, band.x + size / 2, band.x + band.width - size / 2);
  const cy = clamp(wanted, band.y + size / 2, band.y + band.height - size / 2);
  const landed = (after: number) => easeOutCubic(clamp(after / POP_EMOJI.seconds));
  return {
    box: { x: cx - size / 2, y: cy - size / 2, width: size, height: size },
    key: (after) => `${two(landed(after))}|${two(leaving(after, length))}`,
    paint(ctx, after) {
      const art = around.art;
      if (art === undefined) return;
      const done = landed(after);
      const scale = POP_EMOJI.from + (1 - POP_EMOJI.from) * done;
      const alpha = Math.min(1, after / 0.08) * leaving(after, length);
      ctx.save();
      ctx.translate(cx, cy);
      // The bloom of light round it.
      const bloom = ctx.createRadialGradient(0, 0, size * 0.1, 0, 0, size * 0.95 * scale);
      bloom.addColorStop(0, 'rgba(255,255,255,0.5)');
      bloom.addColorStop(1, 'rgba(255,255,255,0)');
      ctx.globalAlpha = alpha;
      ctx.fillStyle = bloom;
      ctx.beginPath();
      ctx.arc(0, 0, size * 0.95 * scale, 0, Math.PI * 2);
      ctx.fill();
      // A faint bigger copy trails it as it comes down.
      if (done < 1) {
        const big = size * scale * POP_EMOJI.ghost;
        ctx.globalAlpha = alpha * 0.35 * (1 - done);
        ctx.drawImage(art, -big / 2, -big / 2, big, big);
      }
      const side = size * scale;
      ctx.globalAlpha = alpha;
      ctx.shadowColor = 'rgba(255,255,255,0.95)';
      ctx.shadowBlur = size * 0.22;
      ctx.drawImage(art, -side / 2, -side / 2, side, side);
      ctx.drawImage(art, -side / 2, -side / 2, side, side);
      ctx.restore();
    },
  };
}

const KINDS = { side_text: sideText, count, gauge, quote, pop } satisfies Record<(typeof MOTION_KINDS)[number], (motion: Motion, around: Surroundings, length: number) => MotionDrawing>;

/** The least height of free room each kind can be read in, in pixels of the frame. */
const LEAST_ROOM: Record<Motion['kind'], number> = { side_text: 220, count: 160, gauge: 240, quote: 360, pop: 140 };

/** The drawing of a moment that is `length` seconds long; null when there is no room for it, or for a kind this version does not know. */
export function motionDrawing(motion: Motion, around: Surroundings, length: number): MotionDrawing | null {
  if (!Object.hasOwn(KINDS, motion.kind) || freeBand(around).height < LEAST_ROOM[motion.kind]) return null;
  return KINDS[motion.kind](motion, around, length);
}
