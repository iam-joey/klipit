import { test } from 'node:test';
import assert from 'node:assert/strict';

import { canvasOf, type ClipFile } from '../src/clipfile.ts';
import { coverFor, COVER } from '../src/cover.ts';

const clip = (size?: string) => ({ recipe: size ? { name: 'x', size } : undefined }) as unknown as ClipFile;

test('a clip is 1080 wide and as tall as its shape says, 1920 when its style says nothing', () => {
  assert.deepEqual(canvasOf(clip()), { width: 1080, height: 1920 });
  assert.deepEqual(canvasOf(clip('9:16')), { width: 1080, height: 1920 });
  assert.deepEqual(canvasOf(clip('1:1')), { width: 1080, height: 1080 });
  assert.deepEqual(canvasOf(clip('4:5')), { width: 1080, height: 1350 });
});

test('the cover of the other shapes keeps the 9:16 cover\'s shares: the picture below, the hook above it, nothing outside the frame', () => {
  assert.deepEqual(coverFor(), { ...COVER });
  for (const size of ['1:1', '4:5'] as const) {
    const cover = coverFor(size);
    assert.equal(cover.width, 1080);
    assert.ok(cover.textTop < cover.textBottom && cover.textBottom <= cover.pictureTop && cover.pictureTop < cover.height, size);
    assert.equal((cover.height - cover.pictureTop) % 2, 0, 'the picture is an even number of rows tall');
  }
  assert.equal(coverFor('1:1').height - coverFor('1:1').pictureTop, 630);
});
