// The cards the second reel study ends on: the handle written as a page's mark. (The moves at the cuts of that study are the video's own and draw nothing here.)
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { CANVAS, createScene, type ClipFile } from '../src/index.ts';
import { drawEndCard } from '../src/endcard.ts';
import { canvas, changed, fixture, inkBox, styles } from './helpers.ts';

const carded = (text: string, look?: 'mark'): ClipFile =>
  changed(fixture('podcast'), (copy) => {
    copy.recipe = { name: 'studio', ending: { fade_out: 0.166, card: { seconds: 2.55, fade_in: 0.47, fade_out: 0.5, text, ...(look ? { look } : {}) } } };
  });

const drawn = (clip: ClipFile) => {
  const { ctx } = canvas();
  drawEndCard(ctx, clip, createScene(clip, styles).style);
  const box = inkBox(ctx, 128);
  return box && { x: box.x0, y: box.y0, width: box.x1 - box.x0, height: box.y1 - box.y0 };
};

test('a mark fills six tenths of the frame in the middle, and a short one is no taller than its size', () => {
  const mark = drawn(carded('@yourname', 'mark'))!;
  // The letters, with a breath of glow round them.
  assert.ok(Math.abs(mark.width - 0.6 * CANVAS.width) <= 30, JSON.stringify(mark));
  assert.ok(Math.abs(mark.x + mark.width / 2 - CANVAS.width / 2) <= 6 && Math.abs(mark.y + mark.height / 2 - CANVAS.height / 2) <= 40, JSON.stringify(mark));
  const short = drawn(carded('@ab', 'mark'))!;
  assert.ok(short.width < 0.6 * CANVAS.width && short.height <= 205 + 40, JSON.stringify(short));
  // The handle card is as it was: the caption style's title letters at their own size, not the mark's.
  const handle = drawn(carded('@yourname'))!;
  assert.ok(Math.abs(handle.width - mark.width) > 40, `${handle.width} against ${mark.width}`);
});

test('a dissolve, a slide and a dip at the cuts draw nothing with the captions', () => {
  const clip = fixture('podcast');
  const hard = createScene(changed(clip, (copy) => { copy.recipe = { name: 'studio' }; }), styles).shown;
  for (const cuts of ['dissolve', 'slide', 'dip'] as const) {
    const shown = createScene(changed(clip, (copy) => { copy.recipe = { name: 'studio', cuts }; }), styles).shown;
    assert.deepEqual(shown.map((one) => [one.kind, one.start, one.end]), hard.map((one) => [one.kind, one.start, one.end]), cuts);
  }
});
