import assert from 'node:assert/strict';
import { test } from 'node:test';
import { CANVAS, createScene, MOTION_KINDS, safeArea, type Motion, type Rect } from '../src/index.ts';
import { counted, written } from '../src/motion.ts';
import { loadStickers } from '../src/node.ts';
import { canvas, changed, fixture, inkBox, styles } from './helpers.ts';

const clip = fixture('podcast');
const from = clip.kept[0]!.start + 1;
const MOMENTS: Motion[] = [
  { kind: 'side_text', start: from, end: from + 3, text: 'Keyword', sub: 'a small line under it' },
  { kind: 'count', start: from, end: from + 3, value: 99000, prefix: '$', text: 'of lazy people' },
  { kind: 'gauge', start: from, end: from + 3, value: 88, text: 'Stress level' },
  { kind: 'quote', start: from, end: from + 3, text: 'What if the words you say were the timeline you edit on, and nothing else was?' },
  { kind: 'pop', start: from, end: from + 3, emoji: 'fire' },
];
const art = await loadStickers(['fire']);
const sceneOf = (motion: Motion[]) => createScene(changed(clip, (copy) => { copy.motion = motion; }), styles, { stickers: art });

const inside = (box: Rect, area: Rect) => box.x >= area.x - 1 && box.y >= area.y - 1 && box.x + box.width <= area.x + area.width + 1 && box.y + box.height <= area.y + area.height + 1;
const apart = (a: Rect, b: Rect) => a.x + a.width <= b.x || b.x + b.width <= a.x || a.y + a.height <= b.y || b.y + b.height <= a.y;

test('every kind of motion moment is drawn where Instagram draws nothing, clear of the captions, and for its own seconds only', () => {
  assert.deepEqual(MOMENTS.map((motion) => motion.kind), [...MOTION_KINDS]);
  const plain = sceneOf([]);
  for (const motion of MOMENTS) {
    const scene = sceneOf([motion]);
    const shown = scene.shown.find((item) => item.kind === 'motion')!;
    assert.ok(shown, motion.kind);
    assert.ok(inside(shown.box!, safeArea({ width: 1080, height: 1920 })), `${motion.kind} is in the safe area: ${JSON.stringify(shown.box)}`);
    for (const words of scene.shown.filter((item) => item.kind === 'caption' && item.start < shown.end && item.end > shown.start)) {
      assert.ok(apart(shown.box!, words.zone!), `${motion.kind} is clear of the captions`);
    }
    // Before it and after it the picture is as it was without it.
    for (const t of [shown.start - 0.1, shown.end + 0.1]) assert.equal(scene.keyAt(t), plain.keyAt(t), `${motion.kind} at ${t}`);
    const { ctx } = canvas();
    scene.draw(ctx, shown.start + 2);
    assert.ok(inkBox(ctx), `${motion.kind} draws something`);
  }
});

test('a moment over the first seconds keeps clear of the hook words, also when there is no title', () => {
  const opening = clip.kept[0]!.start;
  const scene = createScene(changed(clip, (copy) => {
    copy.motion = [{ ...MOMENTS[3]!, start: opening, end: opening + 3 }];
    copy.hook_words = { text: 'Watch this one now', seconds: 2 };
    copy.recipe = { ...copy.recipe!, title: { ...copy.recipe?.title, mode: 'off' } };
  }), styles);
  const motion = scene.shown.find((item) => item.kind === 'motion')!;
  const hook = scene.shown.find((item) => item.kind === 'title')!;
  assert.ok(hook.start < motion.end && apart(motion.box!, hook.zone!), `${JSON.stringify(motion.box)} is clear of ${JSON.stringify(hook.zone)}`);
});

test('a count climbs to its value and is written with its signs and commas', () => {
  assert.equal(counted(99000, 0), 34650);
  assert.equal(counted(99000, 1), 99000);
  assert.equal(counted(7, 0), 0);
  assert.ok(counted(99000, 0.5) > counted(99000, 0.25));
  assert.equal(written({ value: 99000, prefix: '$' }, 99000), '$99,000');
  assert.equal(written({ value: 2.5, suffix: 'x' }, 2.5), '2.5x');
  assert.equal(written({ value: 1998 }, 1998), '1998');
});

test('the words of a moment come one after another, and one cut out of the clip is not drawn', () => {
  const scene = sceneOf([MOMENTS[3]!]);
  const { start } = scene.shown.find((item) => item.kind === 'motion')!;
  const keys = new Set([0.05, 0.6, 1.2, 2].map((after) => scene.keyAt(start + after)));
  assert.equal(keys.size, 4);
  const gone = createScene(changed(clip, (copy) => { copy.motion = [{ ...MOMENTS[0]!, start: clip.kept[0]!.start - 20, end: clip.kept[0]!.start - 18 }]; }), styles);
  assert.equal(gone.shown.some((item) => item.kind === 'motion'), false);
});

test('a moment with no room is named, by its place in the list', () => {
  assert.deepEqual(sceneOf(MOMENTS).crowded, []);
  const scene = createScene(changed(fixture('hinglish'), (copy) => {
    copy.recipe = { name: 'x', captions: { place: 'over' } };
    const at = copy.kept[0]!.start + 0.2;
    copy.motion = [{ ...MOMENTS[4]!, start: at, end: at + 2 }, { ...MOMENTS[3]!, start: at, end: at + 3 }];
  }), styles, { stickers: art });
  assert.deepEqual(scene.crowded, [1]);
  assert.equal(scene.shown.filter((item) => item.kind === 'motion').length, 1);
});

test('an accent written in three digits is drawn as the same one in six, on the meter too', () => {
  const drawn = (accent: string) => {
    const scene = createScene(changed(clip, (copy) => {
      copy.motion = [MOMENTS[2]!];
      copy.motion_style = { look: 'stage', accent, fonts: 'bold' };
    }), styles);
    const { ctx } = canvas();
    scene.draw(ctx, scene.shown.find((item) => item.kind === 'motion')!.start + 2);
    return ctx.getImageData(0, 0, CANVAS.width, CANVAS.height).data;
  };
  assert.ok(Buffer.from(drawn('#0a8')).equals(Buffer.from(drawn('#00aa88'))));
});
