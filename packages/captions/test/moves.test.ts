// The moves of the ending that are drawn over the picture: the follow badge and the logo watermark.
import assert from 'node:assert/strict';
import { join } from 'node:path';
import { test } from 'node:test';
import { loadImage } from '@napi-rs/canvas';
import { createScene, type ClipFile, type Recipe } from '../src/index.ts';
import { badgeHeight, badgeSpot } from '../src/moves.ts';
import { loadLogo, renderClip } from '../src/node.ts';
import { canvas, changed, fixture, inkBox, root, styles } from './helpers.ts';
import { mkdtempSync } from 'node:fs';
import { tmpdir } from 'node:os';

const LOGO = join(root, 'test/fixtures/logo.png');
const withEnding = (ending: NonNullable<Recipe['ending']>, name = 'podcast'): ClipFile => changed(fixture(name), (copy) => { copy.recipe = { name: 'x', ending }; });
const overlaps = (a: { x: number; y: number; width: number; height: number }, b: typeof a) => a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height;
const kinds = (clip: ClipFile, logo?: unknown) => createScene(clip, styles, { logo }).shown.map((s) => s.kind);

test('a clip with no follow badge or logo is drawn exactly as it was', () => {
  for (const name of ['podcast', 'gaming', 'hinglish']) {
    const plain = createScene(fixture(name), styles);
    const same = createScene(withEnding({}, name), styles);
    assert.deepEqual(same.shown, plain.shown);
    assert.equal(same.changes().length, plain.changes().length);
    assert.ok(!same.shown.some((s) => s.kind === 'badge' || s.kind === 'logo'));
  }
});

test('the follow badge is on screen for the last two seconds only, slides up, and rests above the captions', () => {
  const clip = withEnding({ follow: {} });
  const scene = createScene(clip, styles);
  const badge = scene.shown.find((s) => s.kind === 'badge')!;
  assert.equal(badge.text, 'Follow for more');
  assert.ok(Math.abs(badge.end - scene.duration) < 1e-6);
  assert.ok(Math.abs(badge.end - badge.start - 2) < 1 / 30 + 1e-6);
  const { ctx } = canvas();
  const ink = (t: number) => { scene.draw(ctx, t); return inkBox(ctx); };
  // Before it comes there is no badge (and the clip's own captions are unchanged): the same key as the plain clip's.
  const plain = createScene(fixture('podcast'), styles);
  const early = badge.start - 0.5;
  assert.equal(scene.keyAt(early), plain.keyAt(early));
  // It slides: the key changes over the slide and then holds.
  const keys = [0, 0.1, 0.2, 0.4, 0.8, 1.2].map((after) => scene.keyAt(badge.start + after));
  assert.equal(new Set(keys.map((k) => k.split(';').find((part) => part.startsWith('b|')))).size >= 4, true);
  const settled = scene.keyAt(badge.start + 0.6).split(';').find((part) => part.startsWith('b|'));
  assert.equal(scene.keyAt(badge.end - 0.1).split(';').find((part) => part.startsWith('b|')), settled);
  // Settled, the badge is a red pill over the picture, in the middle of the frame's width and clear of the captions' room.
  const only = createScene(changed(clip, (c) => { c.recipe!.title = { mode: 'off' }; c.words = c.words.map((w) => ({ ...w, fix: { change: 'removed' as const } })); }), styles);
  only.draw(ctx, badge.start + 1);
  const pill = inkBox(ctx)!;
  assert.ok(pill.y1 <= badge.zone.y, `the badge ends at ${pill.y1}, the captions begin at ${badge.zone.y}`);
  assert.ok(Math.abs((pill.x0 + pill.x1) / 2 - 540) < 2);
  assert.ok(pill.x1 - pill.x0 < 1080 * 0.84 + 1);
  assert.ok(ink(badge.start + 1) !== null);
});

test('the badge does not sit on the title when the title is on screen right above the captions', () => {
  for (const name of ['podcast', 'hinglish']) {
    const clip = changed(withEnding({ follow: {} }, name), (c) => { c.recipe!.title = { mode: 'bar' }; c.captions.style = 'bold'; });
    const scene = createScene(clip, styles);
    const badge = scene.shown.find((s) => s.kind === 'badge')!;
    const title = scene.shown.find((s) => s.kind === 'title' && s.end > badge.start)!;
    const { ctx } = canvas();
    // Where the badge is: what differs from the same clip without it.
    const t = badge.start + 1;
    const { ctx: withIt } = canvas();
    const { ctx: without } = canvas();
    scene.draw(withIt, t);
    createScene(changed(clip, (c) => { delete c.recipe!.ending; }), styles).draw(without, t);
    const a = withIt.getImageData(0, 0, 1080, 1920).data;
    const b = without.getImageData(0, 0, 1080, 1920).data;
    let x0 = 1e9, y0 = 1e9, x1 = -1, y1 = -1;
    for (let i = 0; i < a.length; i += 4) if (a[i] !== b[i] || a[i + 1] !== b[i + 1] || a[i + 2] !== b[i + 2] || a[i + 3] !== b[i + 3]) { const p = i / 4; x0 = Math.min(x0, p % 1080); x1 = Math.max(x1, p % 1080); y0 = Math.min(y0, Math.floor(p / 1080)); y1 = Math.max(y1, Math.floor(p / 1080)); }
    const rect = { x: x0, y: y0, width: x1 - x0, height: y1 - y0 };
    assert.ok(!overlaps(rect, title.zone), `${name}: the badge ${JSON.stringify(rect)} is on the title ${JSON.stringify(title.zone)}`);
    const words = scene.shown.filter((s) => s.kind === 'caption');
    assert.ok(words.every((w) => !overlaps(rect, w.zone)), `${name}: the badge is on the captions`);
  }
});

test('a long badge text is made smaller to fit the frame, and its own text and length can be set', () => {
  const clip = withEnding({ follow: { text: 'Follow for the full episode and many more clips like this one', seconds: 3 } });
  const scene = createScene(clip, styles);
  const badge = scene.shown.find((s) => s.kind === 'badge')!;
  assert.ok(Math.abs(badge.end - badge.start - 3) < 1 / 30 + 1e-6);
  const { ctx } = canvas();
  createScene(changed(clip, (c) => { c.recipe!.title = { mode: 'off' }; c.words = []; }), styles).draw(ctx, badge.start + 1.5);
  const pill = inkBox(ctx)!;
  assert.ok(pill.x0 >= 1080 * 0.08 - 1 && pill.x1 <= 1080 * 0.92 + 1, JSON.stringify(pill));
});

test('the logo is drawn small in the top right corner for the whole clip, at every frame size', async () => {
  const clip = withEnding({ logo: { image: LOGO } });
  const art = await loadLogo(LOGO);
  for (const frame of [{ width: 1080, height: 1920 }, { width: 1080, height: 1080 }, { width: 1080, height: 1350 }]) {
    const scene = createScene(clip, styles, { logo: art, frame });
    const logo = scene.shown.find((s) => s.kind === 'logo')!;
    assert.equal(logo.start, 0);
    assert.ok(Math.abs(logo.end - scene.duration) < 1e-6);
    const { ctx } = canvas();
    for (const t of [0, scene.duration / 2, scene.duration - 0.05]) {
      createScene(changed(clip, (c) => { c.recipe!.title = { mode: 'off' }; c.words = []; }), styles, { logo: art, frame }).draw(ctx, t);
      const box = inkBox(ctx)!;
      // The corner: a margin (5% of the width) from the top and the right edge, and no wider than 20% of the width, no taller than 10%.
      assert.ok(Math.abs(frame.width - box.x1 - 54) <= 2 && Math.abs(box.y0 - 54) <= 2, `${frame.height}: ${JSON.stringify(box)}`);
      assert.ok(box.x1 - box.x0 <= 1080 * 0.2 + 1 && box.y1 - box.y0 <= 1080 * 0.1 + 1);
      assert.ok(box.x1 - box.x0 >= 1080 * 0.18);
    }
  }
});

test('a clip with a logo but no loaded picture is a plain problem, and a missing file is one too', async () => {
  assert.throws(() => createScene(withEnding({ logo: { image: LOGO } }), styles), /logo of the clip .* has not been loaded/);
  await assert.rejects(loadLogo('/nowhere/logo.png'), /could not be read as a picture/);
});

test('rendering a clip with a logo writes its picture into every caption image and the plain clip needs none of it', async () => {
  const out = mkdtempSync(join(tmpdir(), 'moves-'));
  const plain = await renderClip(fixture('podcast'), styles, join(out, 'plain'));
  const clip = withEnding({ logo: { image: LOGO }, follow: {} });
  const drawn = await renderClip(clip, styles, join(out, 'drawn'));
  assert.ok(plain.frames.some((frame) => frame.file === 'blank.png'));
  assert.ok(drawn.frames.every((frame) => frame.file !== 'blank.png'), 'the logo is on the picture for the whole clip');
  const picture = await loadImage(join(out, 'drawn', drawn.frames[0]!.file));
  assert.equal(picture.width, 1080);
});

test('the badge and logo kinds are drawn in the browser the same way (see compare:browser)', () => {
  assert.deepEqual(kinds(withEnding({ follow: {} })).filter((k) => k === 'badge'), ['badge']);
});

test('on a post card or the news the badge rests on the lower edge of the picture window, clear of the icon row and the ticker', () => {
  const area = (x: number, y: number, width: number, height: number) => ({ x, y, width, height });
  const cards = {
    post: ['post_card', { placement: { picture: area(98, 466, 884, 498) }, corners: { picture: 30 }, safe_zones: { title: area(98, 204, 884, 262), captions: area(60, 1130, 960, 300) } }],
    news: ['news_card', { placement: { picture: area(54, 456, 972, 546) }, corners: { picture: 0 }, safe_zones: { title: area(54, 264, 972, 170), captions: area(60, 1110, 960, 300) } }],
  } as const;
  for (const [kind, [layout, settings]] of Object.entries(cards)) {
    const clip = changed(fixture('podcast'), (c) => {
      c.recipe = { name: 'x', template: { kind: kind as 'post' | 'news' } as never, ending: { follow: {} } };
      c.parts = c.parts.map((part) => ({ ...part, layout }));
      c.layout_settings = { ...c.layout_settings, [layout]: settings as never };
    });
    const badge = createScene(clip, styles).shown.find((s) => s.kind === 'badge')!;
    assert.equal(badge.zone.y, settings.placement.picture.y + settings.placement.picture.height, kind);
  }
});

test('the badge goes low in the frame when that is clear, else just above the captions, and never on a face', () => {
  const frame = { width: 1080, height: 1920 };
  const around = (faces: { x: number; y: number; width: number; height: number }[], captions = { x: 60, y: 1480, width: 960, height: 300 }) => ({ captions, title: null, faces, picture: null, card: false });
  const height = badgeHeight(frame);
  // The captions leave no room at the mock-up's place (80% of the way down), so it rests above them.
  assert.equal(badgeSpot(frame, 'Follow for more', around([])), 1480 - 0.03 * 1080);
  // Captions higher up (over the picture): the badge goes low, as the mock-up has it.
  assert.equal(badgeSpot(frame, 'Follow for more', around([], { x: 60, y: 900, width: 960, height: 300 })), (1540 / 1920) * 1920);
  // A face where the badge would rest: it moves up to the first place clear of it, and never overlaps the face.
  const face = { x: 400, y: 1250, width: 280, height: 260 };
  const bottom = badgeSpot(frame, 'Follow for more', around([face]));
  assert.ok(bottom <= face.y - 0.03 * 1080 || bottom - height >= face.y + face.height, `${bottom}`);
  assert.ok(bottom !== 1480 - 0.03 * 1080);
  // Faces above and beside the captions' room, and the captions in the way of the low place: the badge goes just under the captions, not up over the picture.
  const wide = [{ x: 200, y: 1100, width: 120, height: 100 }, { x: 700, y: 1100, width: 120, height: 100 }];
  assert.equal(badgeSpot(frame, 'Follow for more', { ...around(wide, { x: 60, y: 1250, width: 960, height: 250 }), picture: { x: 0, y: 576, width: 1080, height: 608 } }), 1250 + 250 + 0.03 * 1080 + height);
});
