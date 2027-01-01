// A thumbnail: a frame of the video filling the picture, cut round the speaker's face, with a few big words low on it. Drawn on any 2D canvas, so that the
// editor shows and saves exactly this (the same words, outline and key word as the cover, `cover.ts`).

import type { Canvas2D } from './canvas.ts';
import { keyWord, plain, wrap } from './words.ts';

/** The two sizes a thumbnail is saved in: for a video page and for Shorts or Reels. */
export const THUMBNAILS = { '16:9': { width: 1280, height: 720 }, '9:16': { width: 1080, height: 1920 } } as const;
export type ThumbnailShape = keyof typeof THUMBNAILS;

const FONT = 'League Gothic';
const YELLOW = '#FFD600';
/** Where the top of the face lands, as a share of the height, where there is room to move. */
const FACE_AT = 0.16;
/** The words: their lowest edge and most height as shares of the frame, the side margin as a share of the width. Tall ones stay inside the 4:5 a profile grid shows. */
const WORDS = { '16:9': { bottom: 0.93, height: 0.4, most: 2 }, '9:16': { bottom: 0.84, height: 0.24, most: 3 } } as const;
const MARGIN = 0.055;
const OUTLINE = 0.12;
const LINE_GAP = 0.22;

export interface ThumbnailOptions {
  shape: ThumbnailShape;
  /** The frame of the video, and its size in pixels. */
  picture: unknown;
  width: number;
  height: number;
  /** Where the face is, as shares of the frame: its middle across and its top. */
  face?: { across: number; top: number } | null;
  words: string;
  font?: string;
  colour?: string;
  accent?: string;
}

const clamp = (value: number, low: number, high: number) => Math.min(Math.max(value, low), high);

/** The part of the frame shown: the thumbnail's shape, as large as the frame allows, round the face. */
export function cropFor(shape: ThumbnailShape, width: number, height: number, face?: { across: number; top: number } | null): { x: number; y: number; width: number; height: number } {
  const target = THUMBNAILS[shape].width / THUMBNAILS[shape].height;
  const w = Math.min(width, height * target);
  const h = w / target;
  return { x: clamp((face?.across ?? 0.5) * width - w / 2, 0, width - w), y: clamp((face?.top ?? 0.25) * height - h * FACE_AT, 0, height - h), width: w, height: h };
}

export function drawThumbnail(ctx: Canvas2D, options: ThumbnailOptions): void {
  const { width, height } = THUMBNAILS[options.shape];
  const crop = cropFor(options.shape, options.width, options.height, options.face);
  ctx.fillStyle = '#000000';
  ctx.fillRect(0, 0, width, height);
  ctx.drawImage(options.picture as never, crop.x, crop.y, crop.width, crop.height, 0, 0, width, height);

  const words = options.words.toUpperCase().replace(/[’‘]/g, "'").split(/\s+/).filter(Boolean).slice(0, 12);
  if (!words.length) return;
  const place = WORDS[options.shape];
  // Dark behind the words, so that they are read on any picture.
  const from = height * (place.bottom - place.height - 0.08);
  const fade = ctx.createLinearGradient(0, from, 0, height);
  fade.addColorStop(0, 'rgba(0,0,0,0)');
  fade.addColorStop(0.6, 'rgba(0,0,0,0.55)');
  fade.addColorStop(1, 'rgba(0,0,0,0.7)');
  ctx.fillStyle = fade;
  ctx.fillRect(0, from, width, height - from);

  const family = options.font ?? FONT;
  const room = width * (1 - 2 * MARGIN);
  const tall = place.height * height;
  const set = (size: number) => {
    ctx.font = `${size}px "${family}"`;
    return ctx.measureText('H').actualBoundingBoxAscent;
  };
  let size = Math.round(tall);
  let lines: string[][] | null = null;
  for (; size > 40; size -= 4) {
    const cap = set(size);
    lines = wrap(words, (text) => ctx.measureText(text).width, room, place.most);
    if (lines && lines.length * cap * (1 + LINE_GAP) <= tall) break;
  }
  const cap = set(size);
  lines ??= [words];
  const pitch = cap * (1 + LINE_GAP);
  const top = height * place.bottom - (lines.length - 1) * pitch - cap;
  const key = keyWord(words);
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
      const lit = !coloured && plain(word) === key;
      coloured ||= lit;
      return { word, at, lit };
    });
    // Every outline first, so that one word's outline never cuts into its neighbour's letters.
    for (const { word, at } of placed) ctx.strokeText(word, at, baseline, room);
    for (const { word, at, lit } of placed) {
      ctx.fillStyle = lit ? (options.accent ?? YELLOW) : (options.colour ?? '#FFFFFF');
      ctx.fillText(word, at, baseline, room);
    }
  });
}
