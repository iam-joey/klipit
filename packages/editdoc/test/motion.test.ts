// Motion moments: what is taken, what is lowered, what is drawn, and the changes the editor makes of them.

import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { createScene, MOTION_KINDS as DRAWN, safeArea } from '../../captions/src/index.ts';
import { stickerNames } from '../../captions/src/effects.ts';
import { styles } from '../../captions/test/helpers.ts';
import {
  addMotionPatch, applyPatch, motionFrom, motionKindPatch, MOST_MOTION, MOTION_KINDS, numberIn, parseEditDoc, removeMotionPatch, STICKERS,
  type EditDoc, type MotionMoment,
} from '../src/index.ts';
import { changed, example, lower } from './helpers.ts';

const doc = () => example('podcast-clip');
const first = doc().video.segments[doc().video.order[0]!]!;
const at = (from: number, to: number) => ({ from: { src: first.in + from }, to: { src: first.in + to } });
const moments: Record<string, MotionMoment> = {
  a: { kind: 'side_text', ...at(0, 2), text: 'Take your advice', sub: 'what you think is best' },
  b: { kind: 'count', ...at(2, 4), value: 99000, prefix: '$', text: 'a year' },
  c: { kind: 'gauge', ...at(4, 6), value: 90, text: 'Cortisol level' },
  d: { kind: 'quote', ...at(6, 8), text: 'Win or die trying.' },
  e: { kind: 'pop', ...at(8, 9), emoji: 'skull' },
};
const withMoments = (edit?: (doc: EditDoc) => void) => changed(doc(), (copy) => {
  copy.motion = structuredClone(moments);
  edit?.(copy);
});
const faults = (made: EditDoc) => {
  const parsed = parseEditDoc(made);
  return parsed.ok ? [] : parsed.errors.map((error) => error.path);
};

test('the stickers a pop may be are the ones the captions draw, and the kinds are the ones it knows', () => {
  const index = JSON.parse(readFileSync(join(fileURLToPath(new URL('.', import.meta.url)), '../../captions/stickers/index.json'), 'utf8'));
  assert.deepEqual([...STICKERS].sort(), Object.keys(index).sort());
  assert.deepEqual([...MOTION_KINDS], [...DRAWN]);
});

test('a moment holds what its kind says and nothing else, within limits', () => {
  assert.deepEqual(faults(withMoments()), []);
  const bad = (id: string, change: object) => faults(withMoments((d) => Object.assign(d.motion![id]!, change)));
  assert.deepEqual(bad('a', { text: undefined }), ['motion.a.text']);
  assert.deepEqual(bad('a', { text: 'x'.repeat(41) }), ['motion.a.text']);
  assert.deepEqual(bad('a', { value: 2 }), ['motion.a.value']);
  assert.deepEqual(bad('b', { value: -1 }), ['motion.b.value']);
  assert.deepEqual(bad('b', { prefix: 'http://' }), ['motion.b.prefix']);
  assert.deepEqual(bad('c', { value: 101 }), ['motion.c.value']);
  assert.deepEqual(bad('d', { text: 'line\nbreak' }), ['motion.d.text']);
  assert.deepEqual(bad('e', { emoji: 'unicorn' }), ['motion.e.emoji']);
  assert.deepEqual(bad('e', { kind: 'video' }), ['motion.e.kind']);
  assert.deepEqual(bad('e', { src: 'https://example.com' }), ['motion.e.src']);
  // One at a time, and only so many.
  assert.deepEqual(bad('b', at(1, 3)), ['motion']);
  const many = withMoments((d) => {
    d.motion = Object.fromEntries(Array.from({ length: MOST_MOTION + 1 }, (_, n) => [`m${n}`, { kind: 'pop', emoji: 'fire', ...at(n, n + 0.5) }]));
  });
  assert.deepEqual(faults(many), ['motion']);
});

test('moments are lowered to the clip file in order of time, and not at all when they are off', () => {
  const { clip, unsupported } = lower(withMoments());
  assert.deepEqual(unsupported.filter((one) => one.startsWith('motion')), []);
  assert.deepEqual(clip.motion!.map((one) => one.kind), ['side_text', 'count', 'gauge', 'quote', 'pop']);
  assert.deepEqual(clip.motion![1], { kind: 'count', start: first.in + 2, end: first.in + 4, value: 99000, prefix: '$', text: 'a year' });
  assert.equal(lower(withMoments((d) => void (d.motionOff = true))).clip.motion, undefined);
  assert.equal(lower(doc()).clip.motion, undefined);
  // A moment is never drawn for longer than its most, and one that was cut out is not there.
  const long = lower(withMoments((d) => void (d.motion = { a: { ...moments.a!, ...at(0, 25) } }))).clip.motion!;
  assert.ok(long[0]!.end - long[0]!.start <= 10 + 1e-9);
  assert.equal(lower(withMoments((d) => void (d.motion = { a: { ...moments.a!, from: { src: 0 }, to: { src: 0.01 } } }))).clip.motion, undefined);
});

test('each moment is drawn clear of the captions and of what Instagram draws over a reel', () => {
  for (const name of ['podcast-clip', 'ai-hook-first'] as const) {
    const made = changed(example(name), (copy) => {
      const segment = copy.video.segments[copy.video.order[0]!]!;
      const per = (segment.out - segment.in) / 5;
      copy.motion = Object.fromEntries(Object.values(moments).map((moment, n) => [`m${n}`, { ...moment, from: { src: segment.in + n * per }, to: { src: segment.in + (n + 1) * per } }]));
    });
    const { clip } = lower(made);
    const scene = createScene(clip, styles, { stickers: new Map(stickerNames(clip).map((sticker) => [sticker, {}])) });
    const drawn = scene.shown.filter((one) => one.kind === 'motion');
    assert.equal(drawn.length, 5, name);
    const safe = safeArea({ width: 1080, height: 1920 });
    for (const one of drawn) {
      const box = one.box!;
      assert.ok(box.x >= safe.x - 1 && box.x + box.width <= safe.x + safe.width + 1 && box.y >= safe.y - 1 && box.y + box.height <= safe.y + safe.height + 1, `${name} ${one.text}: ${JSON.stringify(box)}`);
      // Right of the buttons' line only above where the buttons are.
      assert.ok(box.x + box.width <= 0.86 * 1080 + 1 || box.y + box.height <= 0.5 * 1920 + 1, `${name}: ${JSON.stringify(box)}`);
      for (const other of scene.shown) {
        if ((other.kind !== 'caption' && other.kind !== 'title') || other.end <= one.start || other.start >= one.end) continue;
        const zone = other.zone;
        const over = box.x < zone.x + zone.width && zone.x < box.x + box.width && box.y < zone.y + zone.height && zone.y < box.y + box.height;
        assert.ok(!over, `${name}: ${one.text || 'pop'} ${JSON.stringify(box)} is on the ${other.kind} ${JSON.stringify(zone)}`);
      }
    }
  }
});

test('a moment added at the player says what is said there, and never covers another', () => {
  assert.deepEqual(numberIn('$40,000.'), { value: 40000, prefix: '$' });
  assert.deepEqual(numberIn('75%'), { value: 75, suffix: '%' });
  assert.equal(numberIn('one'), null);
  assert.equal(numberIn('1e99'), null);
  assert.deepEqual(motionFrom('count', ['we', 'made', '10X', 'more', 'money,', 'fast']), { value: 10, suffix: 'x', text: 'more money fast' });
  assert.deepEqual(motionFrom('quote', ['Win', 'or', 'die.', 'Then']), { text: 'Win or die.' });

  let made = doc();
  for (const [n, kind] of MOTION_KINDS.entries()) {
    const patch = addMotionPatch(made, [0.5, 3.6, 8.3, 12.4, 6.7][n]!, kind);
    assert.ok(patch, kind);
    const applied = applyPatch(made, patch);
    assert.ok(applied.ok, `${kind}: ${JSON.stringify(applied.ok || applied.errors)}`);
    made = applied.doc;
  }
  assert.equal(Object.keys(made.motion!).length, 5);
  assert.equal(addMotionPatch(made, 0.6, 'pop'), null, 'another is there');
  assert.equal(addMotionPatch(made, 1e6, 'pop'), null);

  for (const kind of MOTION_KINDS) {
    const patch = motionKindPatch(made, 'm1', kind);
    if (!patch) continue;
    const applied = applyPatch(made, patch);
    assert.ok(applied.ok, `to ${kind}: ${JSON.stringify(applied.ok || applied.errors)}`);
    made = applied.doc;
    assert.equal(made.motion!.m1!.kind, kind);
  }
  const gone = applyPatch(made, removeMotionPatch(made, 'm1')!);
  assert.ok(gone.ok && !gone.doc.motion!.m1);
});
