// A place of its own for the title (top, middle, bottom) and for the watermark (four corners and the bottom middle), and the logo of an end card.
import assert from 'node:assert/strict';
import { join } from 'node:path';
import { test } from 'node:test';
import { loadImage } from '@napi-rs/canvas';
import { createScene, type ClipFile, type Recipe, type Rect } from '../src/index.ts';
import { cardLogoBox, drawEndCard } from '../src/endcard.ts';
import { markBox, markSpot } from '../src/moves.ts';
import { canvas, changed, fixture, inkBox, root, styles } from './helpers.ts';

const LOGO = join(root, 'test/fixtures/logo.png');
const overlaps = (a: Rect, b: Rect) => a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height;
const FRAME = { width: 1080, height: 1920 };
/** A face in the upper middle of the full-screen picture of the fixture, in every part. */
const FACE: Rect = { x: 380, y: 420, width: 320, height: 420 };
const withRecipe = (recipe: Partial<Recipe>, faces: Rect[] = [FACE], name = 'podcast'): ClipFile =>
  changed(fixture(name), (copy) => {
    copy.recipe = { name: 'x', ...recipe };
    for (const part of copy.parts) part.faces = faces;
  });
const titles = (clip: ClipFile) => createScene(clip, styles).shown.filter((shown) => shown.kind === 'title');
const captions = (clip: ClipFile) => createScene(clip, styles).shown.filter((shown) => shown.kind === 'caption');

test('a title with no place of its own is where it always was, whatever else the recipe says', () => {
  for (const title of [{ mode: 'bar' }, { mode: 'bar', look: 'plain' }, { mode: 'bar', look: 'serif_two' }, { mode: 'sub', text: 'From the full episode' }] as Recipe['title'][]) {
    const plain = createScene(changed(fixture('podcast'), (copy) => { copy.recipe = { name: 'x', title }; }), styles);
    const same = createScene(changed(fixture('podcast'), (copy) => { copy.recipe = { name: 'x', title, ending: {} }; }), styles);
    assert.deepEqual(same.shown, plain.shown);
  }
  // On the full-screen picture of the fixture the layout's room for the title is low, under the face: that is where a title with no place is.
  const usual = titles(withRecipe({ title: { mode: 'bar' } }))[0]!;
  assert.deepEqual(usual.zone, fixture('podcast').layout_settings.speaker_focus!.safe_zones!.title);
});

test('the title goes to the top, the middle or the lower part of the picture, and never on a face', () => {
  const zone = (place: 'top' | 'middle' | 'bottom', faces?: Rect[]) => titles(withRecipe({ title: { mode: 'bar', place }, captions: { off: true } }, faces))[0]!.zone;
  const [top, middle, bottom] = [zone('top'), zone('middle'), zone('bottom')];
  // In its third of the picture, in that order down the frame.
  assert.ok(top.y + top.height <= 1920 / 3 + 1, `top ends at ${top.y + top.height}`);
  assert.ok(middle.y >= 1920 / 3 - 1 && middle.y + middle.height <= (1920 * 2) / 3 + 1, `middle is ${middle.y} to ${middle.y + middle.height}`);
  assert.ok(bottom.y >= 1920 / 2 - 1, `bottom starts at ${bottom.y}`);
  assert.ok(top.y < middle.y && middle.y < bottom.y);
  for (const one of [top, middle, bottom]) assert.ok(!overlaps(one, { ...FACE, y: FACE.y - 12, height: FACE.height + 24 }), JSON.stringify(one));
  // With no face it is round the place's own height; a face there moves it inside its band, not onto the face.
  assert.ok(Math.abs(zone('middle', []).y + zone('middle', []).height / 2 - 960) < 1);
  const low: Rect = { x: 380, y: 800, width: 320, height: 330 };
  const moved = zone('middle', [low]);
  assert.ok(!overlaps(moved, { ...low, y: low.y - 12, height: low.height + 24 }) && moved.y >= 1920 / 3 - 1 && moved.y + moved.height <= 1280 + 1, JSON.stringify(moved));
  assert.ok(moved.height >= 120 && moved.height < 230, 'written smaller, in what the band has free');
  // A face that fills the middle band sends the title to the nearest free room of the picture.
  const filling: Rect = { x: 300, y: 600, width: 480, height: 720 };
  const out = zone('middle', [filling]);
  assert.ok(!overlaps(out, { ...filling, y: filling.y - 12, height: filling.height + 24 }), JSON.stringify(out));
  // Where the layout's room for the title is at the top of the frame already, the top is that room.
  const banded = changed(withRecipe({ title: { mode: 'bar', place: 'top' } }), (copy) => { copy.layout_settings.speaker_focus!.safe_zones!.title = { x: 60, y: 300, width: 960, height: 220 }; });
  assert.deepEqual(titles(banded)[0]!.zone, { x: 60, y: 300, width: 960, height: 220 });
});

test('the title and the captions are never on top of each other, wherever each is put', () => {
  for (const place of ['top', 'middle', 'bottom'] as const) {
    for (const where of ['below', 'over', 'middle', 'top', 'low', 'chest', 'banner'] as const) {
      const clip = withRecipe({ title: { mode: 'bar', place }, captions: { place: where } });
      const title = titles(clip)[0]!.zone;
      for (const caption of captions(clip)) assert.ok(!overlaps(title, caption.zone), `title ${place} ${JSON.stringify(title)} and captions ${where} ${JSON.stringify(caption.zone)}`);
    }
  }
});

test('a title in its place is drawn inside its room', () => {
  const { ctx } = canvas();
  for (const place of ['top', 'middle', 'bottom'] as const) {
    for (const title of [{ mode: 'bar', place }, { mode: 'bar', look: 'plain', place }, { mode: 'bar', look: 'serif_two', place }, { mode: 'sub', text: 'From the full episode', place }] as Recipe['title'][]) {
      const clip = withRecipe({ title, captions: { off: true } });
      const scene = createScene(clip, styles);
      const zone = scene.shown.find((shown) => shown.kind === 'title')!.zone;
      scene.draw(ctx, 1);
      const ink = inkBox(ctx)!;
      // (A glow and a box's corners reach a little past the letters.)
      assert.ok(ink.y0 >= zone.y - 30 && ink.y1 <= zone.y + zone.height + 30, `${JSON.stringify(title)}: ink ${ink.y0}..${ink.y1}, room ${zone.y}..${zone.y + zone.height}`);
    }
  }
});

test('a watermark with no place is in the top right corner as it always was; with a place it is there', async () => {
  const logo = await loadImage(LOGO);
  const at = (ending: NonNullable<Recipe['ending']>, recipe: Partial<Recipe> = {}) => createScene(withRecipe({ ...recipe, ending }, []), styles, { logo }).shown.find((shown) => shown.kind === 'logo')!.box!;
  const usual = at({ logo: { image: LOGO } }, { title: { mode: 'off' }, captions: { off: true } });
  assert.ok(Math.abs(usual.x + usual.width - (1080 - 54)) < 1 && Math.abs(usual.y - 54) < 1, JSON.stringify(usual));
  assert.deepEqual(at({ logo: { image: LOGO, place: 'top_right' } }, { title: { mode: 'off' }, captions: { off: true } }), usual);
  const bare = { title: { mode: 'off' as const }, captions: { off: true } };
  const corners = { top_left: [54, 54], bottom_left: [54, 1920 - 54], bottom_right: [1080 - 54, 1920 - 54] } as const;
  const tl = at({ logo: { image: LOGO, place: 'top_left' } }, bare);
  assert.ok(Math.abs(tl.x - corners.top_left[0]) < 1 && Math.abs(tl.y - corners.top_left[1]) < 1);
  const bl = at({ logo: { image: LOGO, place: 'bottom_left' } }, bare);
  assert.ok(Math.abs(bl.x - 54) < 1 && Math.abs(bl.y + bl.height - corners.bottom_left[1]) < 1);
  const br = at({ logo: { image: LOGO, place: 'bottom_right' } }, bare);
  assert.ok(Math.abs(br.x + br.width - corners.bottom_right[0]) < 1 && Math.abs(br.y + br.height - corners.bottom_right[1]) < 1);
  const bc = at({ logo: { image: LOGO, place: 'bottom_centre' } }, bare);
  assert.ok(Math.abs(bc.x + bc.width / 2 - 540) < 1 && Math.abs(bc.y + bc.height - (1920 - 54)) < 1);
});

test('a watermark with a place keeps clear of the title, the captions, the faces and the follow badge', async () => {
  const logo = await loadImage(LOGO);
  for (const place of ['top_left', 'top_right', 'bottom_left', 'bottom_right', 'bottom_centre'] as const) {
    for (const where of ['below', 'top', 'low'] as const) {
      for (const title of ['top', 'bottom'] as const) {
        const clip = withRecipe({ title: { mode: 'bar', place: title }, captions: { place: where }, ending: { follow: {}, logo: { image: LOGO, place } } });
        const scene = createScene(clip, styles, { logo });
        const box = scene.shown.find((shown) => shown.kind === 'logo')!.box!;
        for (const other of scene.shown.filter((shown) => shown.kind === 'title' || shown.kind === 'caption')) assert.ok(!overlaps(box, other.zone), `${place}, captions ${where}, title ${title}: ${JSON.stringify(box)} is on ${other.kind} ${JSON.stringify(other.zone)}`);
        assert.ok(!overlaps(box, FACE), `${place}: on the face`);
        assert.ok(box.x >= 0 && box.x + box.width <= 1080 && box.y >= 0 && box.y + box.height <= 1920);
      }
    }
  }
  // It stays on its side of the frame, and at its place when nothing is there.
  assert.deepEqual(markSpot({ width: 100, height: 50 }, FRAME, 'bottom_left', []), markBox({ width: 100, height: 50 }, FRAME, 'bottom_left'));
  const pushed = markSpot({ width: 100, height: 50 }, FRAME, 'bottom_left', [{ x: 0, y: 1700, width: 1080, height: 220 }]);
  assert.ok(pushed.x === 54 && pushed.y + pushed.height <= 1700);
});

test('a handle as a watermark is a small line of text at its place, and needs no logo', () => {
  const clip = withRecipe({ title: { mode: 'off' }, captions: { off: true }, ending: { logo: { text: '@samrivera', place: 'bottom_left' } } }, []);
  const scene = createScene(clip, styles);
  const mark = scene.shown.find((shown) => shown.kind === 'logo')!;
  assert.equal(mark.text, '@samrivera');
  const { ctx } = canvas();
  scene.draw(ctx, 3);
  const ink = inkBox(ctx, 120)!;
  assert.ok(ink.x0 >= 40 && ink.x1 < 600 && ink.y0 > 1750 && ink.y1 <= 1920 - 30, JSON.stringify(ink));
  // In the top right corner when it has no place, like the logo.
  const corner = createScene(withRecipe({ title: { mode: 'off' }, captions: { off: true }, ending: { logo: { text: '@samrivera' } } }, []), styles);
  corner.draw(ctx, 3);
  const top = inkBox(ctx, 120)!;
  assert.ok(top.x1 <= 1080 - 40 && top.x0 > 540 && top.y0 >= 40 && top.y1 < 160, JSON.stringify(top));
});

test('the logo of an end card is in the middle of the frame, its own size or smaller to fit', async () => {
  const logo = await loadImage(LOGO);
  const box = cardLogoBox(logo, FRAME);
  assert.ok(Math.abs(box.x + box.width / 2 - 540) < 1 && Math.abs(box.y + box.height / 2 - 960) < 1);
  assert.ok(box.width <= Math.min(logo.width, 1080 * 0.7) + 1 && box.height <= Math.min(logo.height, 1920 * 0.4) + 1);
  const big = cardLogoBox({ width: 4000, height: 1000 }, FRAME);
  assert.ok(Math.abs(big.width - 756) < 1 && Math.abs(big.height - 189) < 1);
  const { ctx } = canvas();
  const clip = withRecipe({ ending: { card: { seconds: 1.85, image: LOGO } } });
  drawEndCard(ctx, clip, styles.get('bold'), logo);
  const ink = inkBox(ctx)!;
  assert.ok(Math.abs((ink.x0 + ink.x1) / 2 - 540) < 8 && Math.abs((ink.y0 + ink.y1) / 2 - 960) < 8, JSON.stringify(ink));
  // Without the picture (the export reads it itself) nothing is drawn for such a card.
  drawEndCard(ctx, clip, styles.get('bold'));
  assert.equal(inkBox(ctx), null);
});

test('a watermark with no place keeps clear too once the title has a place: only a clip from before either had one is drawn as it was', async () => {
  const logo = await loadImage(LOGO);
  // The title at the top of a full-screen picture is where the top right corner is.
  const clip = withRecipe({ title: { mode: 'bar', place: 'top' }, captions: { off: true }, ending: { logo: { image: LOGO } } }, [{ x: 380, y: 620, width: 320, height: 420 }]);
  const scene = createScene(clip, styles, { logo });
  const title = scene.shown.find((shown) => shown.kind === 'title')!.zone;
  const box = scene.shown.find((shown) => shown.kind === 'logo')!.box!;
  assert.ok(title.y < 200, JSON.stringify(title));
  assert.ok(!overlaps(box, title), `${JSON.stringify(box)} is on the title ${JSON.stringify(title)}`);
  // With no place for either, it is just in the corner, whatever is there.
  const old = createScene(changed(clip, (copy) => { copy.recipe!.title = { mode: 'bar' }; copy.layout_settings.speaker_focus!.safe_zones!.title = { x: 60, y: 40, width: 960, height: 220 }; }), styles, { logo });
  const corner = old.shown.find((shown) => shown.kind === 'logo')!.box!;
  assert.ok(Math.abs(corner.y - 54) < 1 && Math.abs(corner.x + corner.width - 1026) < 1, JSON.stringify(corner));
});

test('captions are never squeezed to less than a line by a title that was placed: the title goes back to its planned room', () => {
  // A face above where a title at the bottom would be, on a full-screen picture.
  const face: Rect = { x: 380, y: 760, width: 320, height: 520 };
  for (const [place, where, at] of ['top', 'middle', 'bottom'].flatMap((place) => ['below', 'over', 'middle', 'top', 'low', 'chest', 'beside'].flatMap((where) => [face, { ...face, y: 800, height: 640 }, { ...face, y: 300 }].map((at) => [place, where, at] as const)))) {
    {
      const clip = withRecipe({ title: { mode: 'bar', place: place as 'top' }, captions: { place: where as 'over' } }, [at]);
      const title = titles(clip)[0]!.zone;
      for (const caption of captions(clip)) {
        assert.ok(caption.zone.height >= 130, `title ${place}, captions ${where}: the captions have ${caption.zone.height} px`);
        assert.ok(!overlaps(title, caption.zone), `title ${place} ${JSON.stringify(title)} and captions ${where} ${JSON.stringify(caption.zone)}`);
      }
    }
  }
  // The case the title gives way in: at the bottom, with captions low on the picture and no room left between the face and the title.
  const tight = withRecipe({ title: { mode: 'bar', place: 'bottom' }, captions: { place: 'chest' } }, [{ x: 380, y: 800, width: 320, height: 640 }]);
  assert.deepEqual(titles(tight)[0]!.zone, fixture('podcast').layout_settings.speaker_focus!.safe_zones!.title);
});

test('a watermark with nowhere clear goes to the other side, then where it covers least, and never on a face', () => {
  const size = { width: 216, height: 86 };
  const on = (box: Rect, others: Rect[]) => others.some((other) => overlaps(box, other));
  // Its own side is taken all the way down to the middle: the other side of the frame, at the same edge.
  const left: Rect = { x: 0, y: 0, width: 500, height: 1000 };
  const across = markSpot(size, FRAME, 'top_left', [left]);
  assert.ok(across.x > 540 && Math.abs(across.y - 54) < 1, JSON.stringify(across));
  // From the middle of the bottom it goes to a side.
  const sideways = markSpot(size, FRAME, 'bottom_centre', [{ x: 300, y: 900, width: 480, height: 1020 }]);
  assert.ok(Math.abs(sideways.x - 54) < 1 && Math.abs(sideways.y + sideways.height - 1866) < 1, JSON.stringify(sideways));
  // A grid of four faces that fill the corners, and the captions' room across the middle: nothing is clear. It is put off every face.
  const faces: Rect[] = [{ x: 0, y: 0, width: 520, height: 760 }, { x: 560, y: 0, width: 520, height: 760 }, { x: 0, y: 1160, width: 520, height: 760 }, { x: 560, y: 1160, width: 520, height: 760 }];
  const captionsRoom: Rect = { x: 0, y: 760, width: 1080, height: 400 };
  for (const place of ['top_left', 'top_right', 'bottom_left', 'bottom_right', 'bottom_centre'] as const) {
    const box = markSpot(size, FRAME, place, [captionsRoom], faces);
    assert.ok(!on(box, faces), `${place}: ${JSON.stringify(box)} is on a face`);
  }
  // With part of the middle free of captions, that part is where it goes rather than onto them.
  const narrow: Rect = { x: 0, y: 900, width: 1080, height: 260 };
  const free = markSpot(size, FRAME, 'top_right', [narrow], faces);
  assert.ok(!on(free, [...faces, narrow]), JSON.stringify(free));
});
