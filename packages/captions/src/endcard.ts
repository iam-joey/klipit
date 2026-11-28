// The end card: a handle or a name in the middle of a black frame, drawn here (with the captions' fonts) as a transparent picture that the
// render lays over black after the last line. A logo is a picture file the render reads itself, so only text is drawn here.

import * as block from './block.ts';
import type { Canvas2D } from './canvas.ts';
import { canvasOf, type ClipFile } from './clipfile.ts';
import type { Style } from './styles.ts';

/** The handle as it always was: the caption style's title letters (`font: null`) at this size, at most this share of the frame's width, with a strong glow. */
const HANDLE = { font: null, size: 132, width: 0.84, glow: { blur: 14, words: 'all' } } as const;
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
  const letters = card.look === 'mark' ? MARK : HANDLE;
  const paragraphs = text.split('\n').map((line) => [{ text: line, font: letters.font ?? style.title.font, size: letters.size, colour, glows: true } satisfies block.Run]);
  const look: block.Look = { outline: null, shadow: null, box: null, glow: letters.glow, lineGap: 8 };
  const laid = block.layout(ctx, paragraphs, look, null);
  const ink = block.inkSize(laid);
  // The text is its own size, made smaller when it is wider than its share of the frame.
  const scale = Math.min(1, (canvas.width * letters.width) / ink.width);
  block.draw(ctx, laid, look, canvas.width / 2, canvas.height / 2, scale, () => 1);
}
