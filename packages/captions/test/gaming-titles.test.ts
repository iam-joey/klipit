// The title looks of the gaming reels: a yellow box, plain white lines, outlined capitals, and a white box with the title's emoji in a row above it.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { createScene, type ClipFile, type RecipeTitle } from '../src/index.ts';
import { TITLE_LOOKS } from '../src/animations.ts';
import { loadStickers } from '../src/node.ts';
import { canvas, changed, fixture, styles } from './helpers.ts';

/** A clip with one picture in a band, the title's room on the black above it, no captions, and a title with the look. */
const titled = (title: RecipeTitle): ClipFile =>
  changed(fixture('podcast'), (copy) => {
    const settings = copy.layout_settings.speaker_focus!;
    settings.placement = { picture: { x: 0, y: 656, width: 1080, height: 608 } };
    settings.safe_zones = { title: { x: 60, y: 296, width: 960, height: 340 }, captions: { x: 60, y: 1300, width: 960, height: 300 } };
    copy.hook = { lines: ['Speed got arrested for the first time'], highlight: [] };
    copy.recipe = { name: 'studio', captions: { off: true }, title };
  });

/** How many pixels of the frame's rows `from` to `to` are nearly the colour. */
function count(ctx: ReturnType<typeof canvas>['ctx'], from: number, to: number, [r, g, b]: [number, number, number]): number {
  const { data } = ctx.getImageData(0, from, 1080, to - from);
  let found = 0;
  for (let at = 0; at < data.length; at += 4) if (data[at + 3]! > 200 && Math.abs(data[at]! - r) < 24 && Math.abs(data[at + 1]! - g) < 24 && Math.abs(data[at + 2]! - b) < 24) found++;
  return found;
}

test('the gaming title looks are the whole title for the whole clip, each in its own colours, in the room above the picture', () => {
  for (const name of ['yellow_box', 'white_plain', 'outline_caps', 'caps_box'] as const) {
    const look = TITLE_LOOKS[name];
    assert.equal(look.short, false, name);
    const scene = createScene(titled({ mode: 'bar', look: name }), styles);
    const titles = scene.shown.filter((one) => one.kind === 'title');
    assert.deepEqual([titles[0]!.start, titles.at(-1)!.end, titles[0]!.text], [0, scene.duration, 'Speed got arrested for the first time'], name);
    const { ctx } = canvas();
    scene.draw(ctx, 1);
    // Nothing of it is on the picture or under it, and it is drawn in its colours.
    assert.equal(count(ctx, 660, 1920, [255, 255, 255]) + count(ctx, 660, 1920, [255, 232, 18]), 0, name);
    const [yellow, white] = [count(ctx, 200, 656, [255, 232, 18]), count(ctx, 200, 656, [255, 255, 255])];
    if (name === 'yellow_box') assert.ok(yellow > 40000 && white === 0, `${name}: ${yellow} yellow`);
    if (name === 'caps_box') assert.ok(white > 40000 && yellow === 0, `${name}: ${white} white`);
    if (name === 'white_plain' || name === 'outline_caps') assert.ok(white > 3000 && white < 40000 && yellow === 0, `${name}: ${white} white`);
  }
});

test('the emoji of a title in a white box is a row above the box, and at the end of the last line in the other looks', async () => {
  const stickers = await loadStickers(['crying']);
  const draw = (look: 'caps_box' | 'yellow_box', emoji?: string) => {
    const { ctx } = canvas();
    createScene(titled({ mode: 'bar', look, ...(emoji ? { emoji } : {}) }), styles, { stickers }).draw(ctx, 1);
    return ctx;
  };
  assert.equal(TITLE_LOOKS.caps_box.crown, 3);
  // The box is where it is with no emoji; the row is above it, on the black.
  const top = (ctx: ReturnType<typeof canvas>['ctx']) => {
    for (let y = 0; y < 656; y++) if (count(ctx, y, y + 1, [255, 255, 255]) > 300) return y;
    return -1;
  };
  const [plain, crowned] = [draw('caps_box'), draw('caps_box', 'crying')];
  assert.equal(top(plain), top(crowned));
  const above = (ctx: ReturnType<typeof canvas>['ctx']) => {
    const { data } = ctx.getImageData(0, top(plain) - 110, 1080, 100);
    let inked = 0;
    for (let at = 3; at < data.length; at += 4) if (data[at]! > 200) inked++;
    return inked;
  };
  assert.equal(above(plain), 0);
  assert.ok(above(crowned) > 6000, `${above(crowned)} pixels of emoji above the box`);
  // The yellow box has its emoji inside, at the end: nothing above the box.
  const yellow = draw('yellow_box', 'crying');
  let first = -1;
  for (let y = 0; y < 656 && first < 0; y++) if (count(yellow, y, y + 1, [255, 232, 18]) > 300) first = y;
  const { data } = yellow.getImageData(0, 0, 1080, first - 4);
  assert.ok(first > 0 && data.every((value, index) => index % 4 !== 3 || value === 0));
});
