import assert from 'node:assert/strict';
import { test } from 'node:test';
import { anchorAt, at, layout, range, sourceSpans, zoomScale } from '../src/index.ts';
import { changed, example } from './helpers.ts';

const moved = () => layout(example('ai-hook-first'), { frames: false });
const close = (got: number | null | undefined, want: number) => assert.ok(got != null && Math.abs(got - want) < 1e-6, `${got} is not ${want}`);

test('the video is the segments end to end, on whole frames for showing', () => {
  const lay = layout(changed(example('podcast-clip'), (d) => (d.video.segments.s1!.out = 12.21)));
  close(lay.segments[0]!.end, Math.round(8.21 * 30) / 30);
  close(lay.segments[1]!.start, lay.segments[0]!.end);
  close(lay.duration, Math.round((8.21 + 8.6) * 30) / 30);
  close(layout(changed(example('podcast-clip'), (d) => (d.video.segments.s1!.out = 12.21)), { frames: false }).duration, 16.81);
});

test('a moment of the source moves with its picture, and one that was cut out is not there', () => {
  // 15 to 18.1 plays first, then 4 to 12.2, then 18.2 to 23.6.
  const lay = moved();
  close(at(lay, { src: 16 }), 1);
  close(at(lay, { src: 5 }), 4.1);
  close(at(lay, { t: 2 }), 2);
  close(at(lay, { end: 1 }), lay.duration - 1);
  assert.equal(at(lay, { src: 13 }), null);
  assert.deepEqual(anchorAt(lay, 4.1), { src: 5 });
  assert.equal(range(lay, { src: 12.5 }, { src: 14 }), null);
  const clipped = range(lay, { src: 11 }, { src: 14 })!;
  close(clipped.end - clipped.start, 1.2);
});

test('a stretch of the source over moved parts is its first unbroken run', () => {
  const run = range(moved(), { src: 10 }, { src: 16 })!;
  close(run.start, 0);
  close(run.end, 1);
  assert.deepEqual(run.source, [{ start: 15, end: 16 }]);
});

test('pieces of the source are one stretch when nothing else that shows lies between them', () => {
  const lay = moved();
  assert.deepEqual(sourceSpans(lay, [{ start: 15, end: 18.1 }, { start: 4, end: 12.2 }, { start: 18.2, end: 23.6 }]), [{ start: 4, end: 23.6 }]);
  assert.deepEqual(sourceSpans(lay, [{ start: 16, end: 18.1 }, { start: 4, end: 6 }]), [{ start: 16, end: 18.1 }, { start: 4, end: 6 }]);
  assert.deepEqual(sourceSpans(lay, [{ start: 11, end: 12.2 }, { start: 18.2, end: 19 }]), [{ start: 11, end: 12.2 }, { start: 18.2, end: 19 }]);
  assert.deepEqual(sourceSpans(lay, []), []);
});

test('a zoom eases between its keys', () => {
  const keys = [{ at: 0, scale: 1 }, { at: 2, scale: 2, ease: 'linear' }, { at: 4, scale: 1, ease: 'hold' }];
  assert.deepEqual([0, 1, 3, 9].map((s) => zoomScale(keys, s)), [1, 1.5, 2, 1]);
});
