import { join } from 'node:path';
import { createCanvas } from '@napi-rs/canvas';
import { CANVAS, type ClipFile, type Canvas2D } from '../src/index.ts';
import { loadStyles, readClipFileAt, registerFonts, STYLES_DIR } from '../src/node.ts';

export const root = join(import.meta.dirname, '..');

registerFonts();
export const styles = loadStyles(STYLES_DIR);

export const fixture = (name: string): ClipFile => readClipFileAt(join(root, 'test/fixtures', `${name}.json`));

/** A copy of a clip file with changes made to it. */
export const changed = (clip: ClipFile, edit: (copy: ClipFile) => void): ClipFile => {
  const copy: ClipFile = structuredClone(clip);
  edit(copy);
  return copy;
};

export function canvas() {
  const surface = createCanvas(CANVAS.width, CANVAS.height);
  return { surface, ctx: surface.getContext('2d') as unknown as Canvas2D & { getImageData(x: number, y: number, w: number, h: number): { data: Uint8ClampedArray } } };
}

/** The box around the pixels that are more than `above` opaque, or null when nothing is drawn. */
export function inkBox(ctx: ReturnType<typeof canvas>['ctx'], above = 16): { x0: number; y0: number; x1: number; y1: number } | null {
  const { data } = ctx.getImageData(0, 0, CANVAS.width, CANVAS.height);
  let box: { x0: number; y0: number; x1: number; y1: number } | null = null;
  for (let y = 0; y < CANVAS.height; y++) {
    for (let x = 0; x < CANVAS.width; x++) {
      if (data[(y * CANVAS.width + x) * 4 + 3]! <= above) continue;
      box = box ? { x0: Math.min(box.x0, x), y0: Math.min(box.y0, y), x1: Math.max(box.x1, x + 1), y1: Math.max(box.y1, y + 1) } : { x0: x, y0: y, x1: x + 1, y1: y + 1 };
    }
  }
  return box;
}
