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
  addMotionPatch, applyPatch, layout, motionFrom, motionKindPatch, motionNudgePatch, MOST_MOTION, MOTION_KINDS, numberIn, parseEditDoc, range, removeAllMotionPatch, removeMotionPatch, STICKERS, wordsMotionPatch,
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

const made = (from: EditDoc, patch: Record<string, unknown> | null): EditDoc => {
  assert.ok(patch, 'there is a change');
  const result = applyPatch(from, patch, { reorder: true });
  assert.ok(result.ok, JSON.stringify(result.ok || result.errors));
  return result.doc;
};
const on = (from: EditDoc, id: string) => {
  const run = range(layout(from, { frames: false }), from.motion![id]!.from, from.motion![id]!.to)!;
  return [Math.round(run.start * 100) / 100, Math.round(run.end * 100) / 100];
};
const idsSaying = (from: EditDoc, count: number) => Object.entries(from.captions.words).sort(([, a], [, b]) => a.s - b.s).slice(0, count).map(([id]) => id);

test('a moment over chosen words says them, as a keyword, a quote or a number', () => {
  const plain = doc();
  const two = idsSaying(plain, 2);
  const keyword = made(plain, wordsMotionPatch(plain, two));
  assert.equal(keyword.motion!.m1!.kind, 'side_text');
  assert.ok(keyword.motion!.m1!.text!.length > 0);
  assert.equal(made(plain, wordsMotionPatch(plain, idsSaying(plain, 8))).motion!.m1!.kind, 'quote');
  const counted = changed(plain, (copy) => void (copy.captions.words[two[1]!]!.show = '$5,000'));
  assert.deepEqual([made(counted, wordsMotionPatch(counted, two)).motion!.m1!.kind, made(counted, wordsMotionPatch(counted, two)).motion!.m1!.value], ['count', 5000]);
  // Not over one that is there, and not for words that are not in the video.
  assert.equal(wordsMotionPatch(keyword, two), null);
  assert.equal(wordsMotionPatch(plain, ['nothing']), null);
});

test('a moment starts and ends earlier or later, within its shot and clear of the others; all come off at once', () => {
  const plain = doc();
  let now = made(plain, addMotionPatch(plain, 2, 'side_text'));
  assert.deepEqual(on(now, 'm1'), [2, 5]);
  now = made(now, motionNudgePatch(now, 'm1', 'from', 0.5));
  now = made(now, motionNudgePatch(now, 'm1', 'to', -0.5));
  assert.deepEqual(on(now, 'm1'), [2.5, 4.5]);
  now = made(now, motionNudgePatch(now, 'm1', 'from', -10));
  assert.deepEqual(on(now, 'm1'), [0, 4.5]);
  assert.equal(motionNudgePatch(now, 'm1', 'from', -0.5), null);
  now = made(now, addMotionPatch(now, 6, 'pop'));
  now = made(now, motionNudgePatch(now, 'm1', 'to', 10));
  assert.deepEqual(on(now, 'm1'), [0, 6]);
  assert.equal(motionNudgePatch(now, 'm1', 'to', 0.5), null);
  // Never so short that it is gone.
  assert.equal(on(made(now, motionNudgePatch(now, 'm1', 'to', -30)), 'm1')[1], 0.8);
  const none = made({ ...now, motionOff: true }, removeAllMotionPatch({ ...now, motionOff: true }));
  assert.deepEqual([none.motion ?? {}, none.motionOff], [{}, undefined]);
  assert.equal(removeAllMotionPatch(plain), null);
});

test('one design for the video colours the captions with its accent and writes them in its font, unless the brand kit says', () => {
  const styled = withMoments((copy) => (copy.motionStyle = { look: 'stage', accent: '#22cc88', fonts: 'editorial' }));
  const made = lower(styled).clip;
  assert.deepEqual(made.motion_style, { look: 'stage', accent: '#22cc88', fonts: 'editorial' });
  assert.deepEqual(made.recipe?.brand, { font: 'Gelasio Bold', accent: '#22cc88' });
  assert.deepEqual(lower(changed(styled, (copy) => (copy.brand = { accent: '#ff0000' }))).clip.recipe?.brand, { font: 'Gelasio Bold', accent: '#ff0000' });
  assert.equal(lower(withMoments()).clip.motion_style, undefined);
  for (const wrong of [{ accent: 'red' }, { fonts: 'comic' }, { look: 'loud' }]) {
    assert.equal(parseEditDoc({ ...styled, motionStyle: { ...styled.motionStyle, ...wrong } }).ok, false);
  }
  assert.doesNotThrow(() => createScene(made, styles, { stickers: new Map(stickerNames(made).map((sticker) => [sticker, {}])) }));
});
