// Whether a caption can be read over the picture behind it, and what to do when it cannot.
//
// The engine keeps the colours of the picture on the frame in bands (`Part.backdrop`, made by `crates/engine/src/layouts/backdrop.rs`). A caption in a colour that is close in lightness to what is behind it (neon green over yellow-green plants, white over a
// bright window) gets a dark outline, which reads over any picture.

import { canvasOf, type ClipFile } from './clipfile.ts';
import type { Outline } from './styles.ts';

/** The bands of a backdrop are this tall on the frame (the engine's `BAND`). */
const BAND = 120;
/** Below this contrast ratio (WCAG's, 1 to 21) a caption is not safe to leave plain. The usual floor for large text is 3. */
export const READABLE = 3;

type Colour = [number, number, number];

/** A `#rgb` or `#rrggbb` colour as red, green and blue, or null for any other way of writing one. */
export function parseColour(text: string): Colour | null {
  const hex = /^#([0-9a-f]{3}|[0-9a-f]{6})$/i.exec(text.trim())?.[1];
  if (!hex) return null;
  const full = hex.length === 3 ? [...hex].map((digit) => digit + digit).join('') : hex;
  return [0, 2, 4].map((at) => parseInt(full.slice(at, at + 2), 16)) as Colour;
}

/** How light a colour looks, 0 to 1 (WCAG's relative luminance). */
export function luminance([red, green, blue]: Colour): number {
  const linear = (channel: number) => {
    const value = channel / 255;
    return value <= 0.03928 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4;
  };
  return 0.2126 * linear(red) + 0.7152 * linear(green) + 0.0722 * linear(blue);
}

/** The contrast ratio of two colours, 1 (the same) to 21 (black on white). */
export function contrast(a: Colour, b: Colour): number {
  const [light, dark] = [luminance(a), luminance(b)].sort((x, y) => y - x) as [number, number];
  return (light + 0.05) / (dark + 0.05);
}

/**
 * The mean colour of the picture in `part` behind a line between the heights `top` and `bottom` of the frame, from source second `from`
 * to `to`; null when the part has no backdrop, or the picture does not reach there.
 */
export function backdropBehind(clip: ClipFile, part: number, from: number, to: number, top: number, bottom: number): Colour | null {
  const backdrop = clip.parts[part]?.backdrop;
  if (!backdrop || backdrop.slices.length === 0) return null;
  const first = Math.max(0, Math.floor((from - backdrop.from) / backdrop.step));
  const last = Math.min(backdrop.slices.length - 1, Math.max(first, Math.ceil((to - backdrop.from) / backdrop.step) - 1));
  const bands = [Math.max(0, Math.floor(top / BAND)), Math.min(Math.ceil(canvasOf(clip).height / BAND) - 1, Math.floor(bottom / BAND))] as const;
  const sum = [0, 0, 0];
  let count = 0;
  for (let slice = Math.min(first, backdrop.slices.length - 1); slice <= last; slice++) {
    const text = backdrop.slices[slice]!;
    for (let band = bands[0]; band <= bands[1]; band++) {
      const cell = text.slice(band * 6, band * 6 + 6);
      if (cell.length < 6 || cell.includes('-')) continue;
      for (let channel = 0; channel < 3; channel++) sum[channel]! += parseInt(cell.slice(channel * 2, channel * 2 + 2), 16);
      count++;
    }
  }
  return count === 0 ? null : (sum.map((total) => total / count) as Colour);
}

/**
 * The outline to give a caption of these `colours` and `size` over `behind`, when any of them is hard to read there; null when they
 * all read well or nothing is known about what is behind.
 */
export function guard(colours: string[], size: number, behind: Colour | null): Outline | null {
  if (!behind) return null;
  const hard = colours.some((text) => {
    const colour = parseColour(text);
    return colour !== null && contrast(colour, behind) < READABLE;
  });
  return hard ? { width: Math.max(3, Math.round(size * 0.09)), colour: 'rgba(0,0,0,0.9)' } : null;
}
