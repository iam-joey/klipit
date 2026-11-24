// Picture tests: frames drawn now against frames stored when the look was last approved.
// After changing a style on purpose, look at the pictures and run `UPDATE_GOLDEN=1 npm test`.
import assert from 'node:assert/strict';
import { existsSync, mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { test } from 'node:test';
import { createCanvas, loadImage } from '@napi-rs/canvas';
import { createScene } from '../src/index.ts';
import { canvas, fixture, root, styles } from './helpers.ts';

const golden = join(root, 'test/golden');
/** How much a picture may differ from the stored one: mean over the whole frame, 0-255 on premultiplied channels. */
const TOLERANCE = 0.02;

function premultiplied(data: Uint8ClampedArray): Uint8ClampedArray {
  const out = new Uint8ClampedArray(data.length);
  for (let i = 0; i < data.length; i += 4) {
    for (let c = 0; c < 3; c++) out[i + c] = Math.round((data[i + c]! * data[i + 3]!) / 255);
    out[i + 3] = data[i + 3]!;
  }
  return out;
}

/** The moments that are looked at: with the title, early in a group (the pop), and late in one (everything revealed). */
function moments(clipName: string, style: string): [string, number][] {
  const scene = createScene(fixture(clipName), styles, { style });
  const captions = scene.shown.filter((shown) => shown.kind === 'caption');
  // A style that holds fewer than three words at a time (one word after another) is looked at with as many as it holds.
  const most = Math.min(3, scene.style.caption.words);
  const wide = captions.filter((shown) => shown.start > 6 && shown.words.length >= most);
  const late = wide[Math.floor(wide.length / 2)]!;
  return [
    ['title', 1.5],
    ['pop', late.start + 1 / 30],
    ['settled', late.end - 1 / 30],
  ];
}

for (const clipName of ['podcast', 'gaming']) {
  for (const style of styles.names()) {
    test(`${style} looks as approved on the ${clipName} clip`, async () => {
      const { ctx, surface } = canvas();
      const scene = createScene(fixture(clipName), styles, { style });
      for (const [label, t] of moments(clipName, style)) {
        scene.draw(ctx, t);
        const file = join(golden, `${clipName}-${style}-${label}.png`);
        if (process.env.UPDATE_GOLDEN || !existsSync(file)) {
          mkdirSync(golden, { recursive: true });
          writeFileSync(file, surface.toBuffer('image/png', { compressionLevel: 9 }));
          continue;
        }
        const stored = createCanvas(1080, 1920);
        const sctx = stored.getContext('2d');
        sctx.drawImage(await loadImage(file), 0, 0);
        const a = premultiplied(ctx.getImageData(0, 0, 1080, 1920).data);
        const b = premultiplied(sctx.getImageData(0, 0, 1080, 1920).data);
        let sum = 0;
        for (let i = 0; i < a.length; i++) sum += Math.abs(a[i]! - b[i]!);
        const mean = sum / a.length;
        assert.ok(mean <= TOLERANCE, `${clipName}/${style}/${label} differs from ${file} by ${mean.toFixed(4)} (allowed ${TOLERANCE})`);
      }
    });
  }
}
