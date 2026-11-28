// The end card: a handle or a name in the middle of a black frame, drawn here (with the captions' fonts) as a transparent picture that the
// render lays over black after the last line. A logo is a picture file the render reads itself, so only text is drawn here.

import * as block from './block.ts';
import type { Canvas2D } from './canvas.ts';
import { canvasOf, type ClipFile } from './clipfile.ts';
import type { Style } from './styles.ts';

/** The size of the handle, and how much of the frame's width it may take. */
const SIZE = 132;
const WIDEST = 0.84;
/**
 * The `mark` look, as the reels end on their page's own mark (viapreneurs, DSkmPnOk6mG): heavy upright letters that fill six tenths of the frame's width, at
 * most this tall, with only a breath of glow.
 */
const MARK = { font: 'Inter Bold', size: 205, width: 0.6, glow: { blur: 5, words: 'all', passes: 1 } } as const;

/** The text of the end card of the clip, or null when it has none (no card, or a card with a logo or nothing on it). */
export function endCardText(clip: ClipFile): string | null {
  const card = clip.recipe?.ending?.card;
  return card?.text && !card.image ? card.text : null;
}

/** Draws the text of the end card on `ctx`, clearing it first. */
export function drawEndCard(ctx: Canvas2D, clip: ClipFile, style: Style): void {
  const canvas = canvasOf(clip);
  ctx.clearRect(0, 0, canvas.width, canvas.height);
  const card = clip.recipe?.ending?.card;
  const text = endCardText(clip);
  if (!card || !text) return;
  const colour = card.colour ?? '#ffffff';
  const mark = card.look === 'mark';
  const paragraphs = text.split('\n').map((line) => [{ text: line, font: mark ? MARK.font : style.title.font, size: mark ? MARK.size : SIZE, colour, glows: true } satisfies block.Run]);
  const look: block.Look = { outline: null, shadow: null, box: null, glow: mark ? MARK.glow : { blur: 14, words: 'all' }, lineGap: 8 };
  const laid = block.layout(ctx, paragraphs, look, null);
  const ink = block.inkSize(laid);
  // A mark is as wide as its share of the frame, unless that would make it taller than its size; the handle is its own size, made smaller when it is too wide.
  const scale = Math.min(1, (canvas.width * (mark ? MARK.width : WIDEST)) / ink.width);
  block.draw(ctx, laid, look, canvas.width / 2, canvas.height / 2, scale, () => 1);
}
