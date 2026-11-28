// What the studio's Moves put over the picture besides the captions: the "Follow for more" badge that slides up near the bottom at the end of the
// clip, and the person's own logo as a small watermark in the top right corner. Drawn here, from the clip's recipe, so that the editor's live
// preview and the export draw them the same way. Sizes are shares of the frame's width, so they sit the same on 9:16, 1:1 and 4:5.

import type { Canvas2D } from './canvas.ts';
import type { FollowBadge, Rect } from './clipfile.ts';
import { clamp, easeOutCubic } from './ease.ts';
import { RED } from './template.ts';

/** The size of the frame the moves are drawn on, in pixels (the usual 1080 x 1920 unless the caller says another). */
export interface Frame {
  width: number;
  height: number;
}

/** What the badge says, and how long it is on screen at the end of the clip (seconds), when the recipe does not say. */
export const FOLLOW_TEXT = 'Follow for more';
export const FOLLOW_SECONDS = 2;

/** The gap between the badge and what it rests on, as a share of the frame's width. */
export const BADGE_GAP = 0.03;
/** The badge: its colour, its text's size and the room round the text (shares of the frame's width), the gap round it, and how wide it may get. */
const BADGE = { fill: RED, ink: '#ffffff', size: 0.0426, padX: 0.05, padY: 0.02, gap: BADGE_GAP, widest: 0.84 };
/** How long the badge takes to slide up (seconds), and how far under its place it starts (a share of its own height). */
const SLIDE = 0.35;
const FROM_BELOW = 0.6;

/** The logo: the box it fits in (shares of the frame's width), how far it keeps from the top and the right edge, and how opaque it is. */
const LOGO = { widest: 0.2, tallest: 0.1, margin: 0.05, opacity: 0.9 };

/** How far along a badge is `after` seconds since it appeared: how much of its slide is done (0 to 1, easing out) and its opacity. */
export function badgeLook(after: number): { rise: number; opacity: number } {
  const done = clamp(after / SLIDE);
  return { rise: easeOutCubic(done), opacity: done };
}

/** The seconds the badge is on screen (at the end of the clip), as the recipe says or the usual. */
export const badgeSeconds = (badge: FollowBadge): number => badge.seconds ?? FOLLOW_SECONDS;

/** Where and how big the badge is: its size and its left and top, its bottom edge at `bottom`, centred on the frame. */
export function badgeBox(ctx: Canvas2D, font: string, text: string, frame: Frame, bottom: number): { x: number; y: number; width: number; height: number; size: number } {
  let size = BADGE.size * frame.width;
  ctx.font = `${size}px "${font}"`;
  const padX = BADGE.padX * frame.width;
  const wide = ctx.measureText(text).width + 2 * padX;
  // A long text is made smaller to fit, not wider than the frame allows.
  const shrink = Math.min(1, (BADGE.widest * frame.width) / wide);
  size *= shrink;
  const width = wide * shrink;
  const height = size + 2 * BADGE.padY * frame.width * shrink;
  return { x: (frame.width - width) / 2, y: Math.max(0, bottom - height), width, height, size };
}

/** What is on the frame where the badge could go: it keeps clear of all of it. */
export interface Around {
  /** The room of the captions, and of the title when it is on screen at the end. */
  captions: Rect;
  title: Rect | null;
  /** Where the faces are on the frame. */
  faces: Rect[];
  /** The picture's rectangle (the window of a card), when the layout says one. */
  picture: Rect | null;
  /** A card (the post, the news) has its own marks under its window: the badge rests on the window's lower edge there. */
  card: boolean;
}

const MOCK_BOTTOM = 1540 / 1920;

const crosses = (a: Rect, b: Rect): boolean => a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height;

/** Whether `box` is on a face or closer to one than `gap` (the face boxes on the frame run from the hair to the chin). */
export const touchesFace = (box: Rect, faces: Rect[], gap: number): boolean => faces.some((face) => crosses(box, { x: face.x - gap, y: face.y - gap, width: face.width + 2 * gap, height: face.height + 2 * gap }));

/**
 * The bottom edge of the badge. It goes low in the frame (as the studio's mock-up has it: its bottom 80% of the way down) when that is clear of
 * the captions, the title and every face; if not, just above the captions, or between the picture and the captions, or just under the captions; if not,
 * the highest free place above the captions. A face is never covered (the face boxes on the frame run from the hair to the chin).
 */
export function badgeSpot(frame: Frame, text: string, around: Around): number {
  const height = badgeHeight(frame);
  const width = Math.min(BADGE.widest * frame.width, (text.length * BADGE.size * 0.55 + 2 * BADGE.padX) * frame.width);
  const room = BADGE.gap * frame.width;
  const free = (bottom: number): boolean => {
    const box = { x: (frame.width - width) / 2, y: bottom - height, width, height };
    return (
      box.y >= 0 &&
      bottom <= frame.height - room &&
      ![around.captions, ...(around.title ? [around.title] : [])].some((other) => crosses(box, other)) &&
      !touchesFace(box, around.faces, room)
    );
  };
  const above = around.captions.y - room;
  const under = around.picture ? around.picture.y + around.picture.height + room + height : null;
  // Under the captions' room is the last of the places in order: low in the frame, still clear of the picture.
  const below = around.captions.y + around.captions.height + room + height;
  const first = [...(around.card && around.picture ? [around.picture.y + around.picture.height - room] : []), MOCK_BOTTOM * frame.height, above, ...(under === null ? [] : [under]), below].find(free);
  if (first !== undefined) return first;
  for (let bottom = above - 0.02 * frame.height; bottom >= height; bottom -= 0.02 * frame.height) if (free(bottom)) return bottom;
  return Math.max(height, above);
}

/** The most height the badge has (its text at the usual size), in pixels: for deciding where it can rest before it is drawn. */
export const badgeHeight = (frame: Frame): number => (BADGE.size + 2 * BADGE.padY) * frame.width;

/** Draws the badge at `box`, `rise` of the way up from under its place and `opacity` opaque. */
export function drawBadge(ctx: Canvas2D, font: string, text: string, box: ReturnType<typeof badgeBox>, rise: number, opacity: number): void {
  if (opacity <= 0) return;
  ctx.save();
  ctx.globalAlpha = opacity;
  ctx.translate(0, (1 - rise) * FROM_BELOW * box.height);
  ctx.fillStyle = BADGE.fill;
  ctx.beginPath();
  ctx.roundRect(box.x, box.y, box.width, box.height, box.height / 2);
  ctx.fill();
  ctx.fillStyle = BADGE.ink;
  ctx.font = `${box.size}px "${font}"`;
  ctx.textAlign = 'center';
  ctx.textBaseline = 'middle';
  ctx.fillText(text, box.x + box.width / 2, box.y + box.height / 2);
  ctx.restore();
}

/** A picture's own size, whatever kind it is (a browser's `Image` or @napi-rs/canvas's). */
const sizeOf = (art: unknown): { width: number; height: number } => {
  const { width, height } = art as { width?: number; height?: number };
  return { width: width || 1, height: height || 1 };
};

/** Where the logo `art` goes on `frame`: as large as fits its box, in the top right corner. */
export function logoBox(art: unknown, frame: Frame): { x: number; y: number; width: number; height: number } {
  const own = sizeOf(art);
  const fit = Math.min((LOGO.widest * frame.width) / own.width, (LOGO.tallest * frame.width) / own.height);
  const width = own.width * fit;
  const margin = LOGO.margin * frame.width;
  return { x: frame.width - margin - width, y: margin, width, height: own.height * fit };
}

export function drawLogo(ctx: Canvas2D, art: unknown, frame: Frame): void {
  const box = logoBox(art, frame);
  ctx.save();
  ctx.globalAlpha = LOGO.opacity;
  ctx.drawImage(art, box.x, box.y, box.width, box.height);
  ctx.restore();
}
