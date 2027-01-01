// The effects the captions library draws: words that pop (emphasis) and stickers. The other effects are made
// by the render (`crates/engine/src/export/effects.rs`) and the library ignores them.

import type { ClipFile, Effect } from './clipfile.ts';
import { clamp, easeOutCubic, smoothstep } from './ease.ts';
import { HIGHLIGHT } from './animations.ts';
import { Problem } from './problem.ts';

/** A picture a sticker is drawn from: a browser's `Image`, or @napi-rs/canvas's. */
export type StickerArt = unknown;

/** The stickers there are: a name and the picture of it. */
export type Stickers = ReadonlyMap<string, StickerArt>;

export interface StickerIndex {
  [name: string]: { file: string; emoji: string };
}

export const effectsOf = (clip: ClipFile, kind: string): Effect[] => (clip.effects ?? []).filter((effect) => effect.kind === kind);

const num = (value: unknown): number | undefined => (typeof value === 'number' && Number.isFinite(value) ? value : undefined);

/** The names of the stickers a clip uses. */
export const stickerNames = (clip: ClipFile): string[] => {
  const names = effectsOf(clip, 'sticker').map((effect) => String(effect.params?.emoji ?? ''));
  // The emoji at the end of a title bar is a sticker's picture too.
  if (clip.recipe?.title?.mode === 'bar' && clip.recipe.title.emoji) names.push(clip.recipe.title.emoji);
  for (const motion of clip.motion ?? []) if (motion.kind === 'pop') names.push(motion.emoji ?? '');
  return [...new Set(names)];
};

/** How long a word takes to jump up to its biggest, and then to settle, in seconds. */
const RISE = 0.07;
const SETTLE = 0.15;
/** How much of the jump the word keeps for as long as it stays on screen. */
const KEEP = 0.4;


/** The scale of an emphasised word `after` seconds since it was said: it jumps to `peak`, eases back, and stays a little big. */
export function popScale(peak: number, after: number): number {
  if (after < 0) return 1;
  const jump = peak - 1;
  if (after < RISE) return 1 + jump * easeOutCubic(after / RISE);
  return 1 + jump * (1 - (1 - KEEP) * smoothstep((after - RISE) / SETTLE));
}

/** How big the emphasised word gets, at the effect's strength; an effect can say `scale` itself. */
export const peakOf = (effect: Effect): number => num(effect.params?.scale) ?? 1 + 0.5 * (effect.strength ?? 0.5);

/** The colour an emphasised word takes: the effect's own, else the style's keyword colour, else yellow. */
export const colourOf = (effect: Effect, keyword: string | undefined): string => (typeof effect.params?.colour === 'string' ? effect.params.colour : keyword ?? HIGHLIGHT.colour);

// --------------------------------------------------------------------------------------------- stickers ---

/** How long a sticker takes to pop up, and to go. */
const POP_IN = 0.26;
const POP_OUT = 0.18;

const easeOutBack = (x: number) => {
  const c1 = 1.70158;
  return 1 + (c1 + 1) * (x - 1) ** 3 + c1 * (x - 1) ** 2;
};

/** How a sticker looks `after` seconds since it appeared, of `length` seconds: its size (0 to a little over 1), its turn and its opacity. */
export function stickerLook(after: number, length: number): { scale: number; turn: number; opacity: number } {
  if (after < POP_IN) {
    const x = clamp(after / POP_IN);
    // It overshoots its size and wobbles upright, like a sticker slapped on.
    return { scale: easeOutBack(x), turn: 0.2 * (1 - x) * Math.cos(x * Math.PI * 2), opacity: Math.min(1, x * 4) };
  }
  const out = clamp((after - (length - POP_OUT)) / POP_OUT);
  return { scale: 1 - out * out, turn: 0, opacity: 1 - out * out };
}

export function missingSticker(name: string, known: Iterable<string>): Problem {
  return new Problem('bad_input', `There is no sticker called "${name}".`, { fix: `Use one of ${[...known].sort().join(', ') || 'the names in the stickers folder'}.` });
}
