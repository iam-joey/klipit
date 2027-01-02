import assert from 'node:assert/strict';
import { test } from 'node:test';
import { createScene, MOTION_KINDS, safeArea, type ClipFile, type Motion, type Rect } from '../src/index.ts';
import { loadStickers } from '../src/node.ts';
import { scaled } from '../src/styles.ts';
import { canvas, changed, fixture, inkBox, styles } from './helpers.ts';

const base = fixture('podcast');
const from = base.kept[0]!.start + 1;
const frame = { width: 1080, height: 608 };
const HEAD: Rect = { x: 432, y: 122, width: 216, height: 213 };

/** The clip made wide, as the engine's `tighten::wide` plans it. */
const wide = (motion: Motion[] = []): ClipFile =>
  changed(base, (copy) => {
    copy.recipe = { name: 'edit', title: { mode: 'off' }, size: '16:9' };
    copy.hook_words = { text: 'Nobody tells you this', seconds: 3 };
    copy.motion = motion;
    for (const part of copy.parts) part.faces = [HEAD];
    for (const settings of Object.values(copy.layout_settings)) {
      settings!.placement = { picture: { x: 0, y: 0, ...frame } };
      settings!.safe_zones = { title: { x: 90, y: 30, width: 900, height: 110 }, captions: { x: 90, y: 440, width: 900, height: 130 } };
    }
  });

const apart = (a: Rect, b: Rect) => a.x + a.width <= b.x || b.x + b.width <= a.x || a.y + a.height <= b.y || b.y + b.height <= a.y;

test('the words of a wide video are written smaller: a line of captions and the opening words take a small part of its height', () => {
  const scene = createScene(wide(), styles, { style: 'bold' });
  for (const kind of ['caption', 'title'] as const) {
    const shown = scene.shown.find((item) => item.kind === kind)!;
    // Each alone on the canvas: the other is not on at the same time, or is cut out of what is measured by its zone.
    const { ctx } = canvas();
    scene.draw(ctx, shown.start + 0.3);
    ctx.clearRect(0, kind === 'title' ? shown.zone.y + shown.zone.height + 40 : 0, 1080, kind === 'title' ? 1920 : shown.zone.y - 40);
    const ink = inkBox(ctx)!;
    assert.ok(ink, kind);
    assert.ok(ink.y1 - ink.y0 <= 0.17 * frame.height, `${kind} is ${ink.y1 - ink.y0} tall`);
    assert.ok(ink.y1 <= frame.height, `${kind} is on the picture`);
  }
});

test('a tall video is drawn as before', () => {
  assert.equal(scaled(styles.get('bold'), 1), styles.get('bold'));
});

test('every length of a style is scaled, and nothing that counts', () => {
  const own = styles.get('bold');
  const small = scaled(own, 0.5);
  assert.equal(small.caption.size, own.caption.size / 2);
  assert.equal(small.caption.outline!.width, own.caption.outline!.width / 2);
  assert.equal(small.title.box!.padX, own.title.box!.padX / 2);
  assert.equal(small.title.sizeIn!.facecam_above_gameplay, own.title.sizeIn!.facecam_above_gameplay! / 2);
  assert.deepEqual([small.caption.words, small.caption.chars, small.caption.pause, small.title.until], [own.caption.words, own.caption.chars, own.caption.pause, own.title.until]);
});

test('motion moments of a wide video are inside the frame and clear of the words; the ones that stand by a speaker stay off them', async () => {
  const moments: Motion[] = [
    { kind: 'side_text', start: from, end: from + 3, text: 'Keyword', sub: 'a small line under it' },
    { kind: 'count', start: from, end: from + 3, value: 99000, prefix: '$', text: 'of lazy people' },
    { kind: 'gauge', start: from, end: from + 3, value: 88, text: 'Stress level' },
    { kind: 'pop', start: from, end: from + 3, emoji: 'fire' },
  ];
  assert.ok(moments.every((motion) => MOTION_KINDS.includes(motion.kind)));
  const art = await loadStickers(['fire']);
  for (const motion of moments) {
    const scene = createScene(wide([motion]), styles, { stickers: art });
    const shown = scene.shown.find((item) => item.kind === 'motion');
    // A kind with no room on a wide picture is left out, and said to be.
    if (!shown) {
      assert.deepEqual(scene.crowded, [0], motion.kind);
      continue;
    }
    const safe = safeArea(frame);
    const box = shown.box!;
    assert.ok(box.x >= safe.x - 1 && box.y >= safe.y - 1 && box.x + box.width <= safe.x + safe.width + 1 && box.y + box.height <= safe.y + safe.height + 1, `${motion.kind}: ${JSON.stringify(box)}`);
    // (A count is written across the dimmed picture, on a tall video as on a wide one.)
    if (motion.kind === 'side_text' || motion.kind === 'pop') assert.ok(apart(box, HEAD), `${motion.kind} is off the speaker: ${JSON.stringify(box)}`);
    for (const words of scene.shown.filter((item) => item.kind === 'caption' && item.start < shown.end && item.end > shown.start)) assert.ok(apart(box, words.zone), `${motion.kind} is clear of the captions`);
    const { ctx } = canvas();
    scene.draw(ctx, shown.start + 2);
    assert.ok(inkBox(ctx)!.y1 <= frame.height, `${motion.kind} is drawn on the picture`);
  }
});

test('the band of the opening words keeps off the words of the captions on a wide video', () => {
  const scene = createScene(changed(wide(), (copy) => { copy.captions.style = 'clean'; copy.motion_style = { look: 'clean', accent: '#ffe23d', fonts: 'bold' }; }), styles);
  const band = scene.shown.find((item) => item.kind === 'title')!;
  const words = scene.shown.find((item) => item.kind === 'caption' && item.start < band.end)!;
  // The line of words is in the middle of its room, as tall as its letters.
  const half = (styles.get('clean').caption.size * 0.6) / 2;
  const middle = words.zone.y + words.zone.height / 2;
  assert.ok(band.zone.y + band.zone.height <= middle - half - 8 || band.zone.y >= middle + half + 8, `${JSON.stringify(band.zone)} and words round ${middle}`);
  assert.ok(band.zone.y >= 0 && band.zone.y + band.zone.height <= frame.height);
});
