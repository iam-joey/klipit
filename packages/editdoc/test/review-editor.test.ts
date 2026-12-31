// SECURITY-REVIEW-editor.md. Each test states what must hold; they fail until fixed.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { parseEditDoc } from '../src/index.ts';
import { changed, example } from './helpers.ts';

test('L2: stickers are counted in the pictures the export draws them on, which are the source video’s', () => {
  // A 120 fps upload: the canvas is held to 60 (apps/api seed.ts), the engine renders at the source's rate.
  const doc = changed(example('podcast-clip'), (d) => {
    d.canvas.fps = 60;
    d.assets.main!.fps = 120;
    d.effects = Object.fromEntries(Array.from({ length: 4 }, (_, i) => [`k${i}`, { kind: 'sticker', from: { t: 0 }, to: { t: 7 }, params: { emoji: 'fire' } }]));
    delete d.look;
  });
  // 4 stickers x 7 s x 120 pictures = 3,360, past the 1,800 that fit in a render's time.
  assert.equal(parseEditDoc(doc, { reorder: true }).ok, false);
});
