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

test('the row of emoji over a white box stays inside the frame when the title is at its top, and inside the title\'s room when the title is over the picture', async () => {
  const stickers = await loadStickers(['crying']);
  // The topmost row of the frame's first `rows` that has something drawn in it.
  const first = (ctx: ReturnType<typeof canvas>['ctx'], rows: number) => {
    const { data } = ctx.getImageData(0, 0, 1080, rows);
    for (let at = 3; at < data.length; at += 4) if (data[at]! > 60) return Math.floor(at / 4 / 1080);
    return -1;
  };
  // A title whose room starts at the top of the frame: without the check the row would be drawn some 90 px above the box, off the frame.
  const high = changed(titled({ mode: 'bar', look: 'caps_box', emoji: 'crying' }), (copy) => {
    copy.layout_settings.speaker_focus!.safe_zones!.title = { x: 60, y: 10, width: 960, height: 200 };
  });
  const { ctx } = canvas();
  createScene(high, styles, { stickers }).draw(ctx, 1);
  const top = first(ctx, 400);
  assert.ok(top >= 20 && top <= 60, `the row starts at ${top}`);
  // The box is under the row, and still above the picture.
  assert.equal(count(ctx, 656, 1920, [255, 255, 255]), 0);
  assert.ok(count(ctx, 100, 656, [255, 255, 255]) > 20000);
  // A title moved over the picture: nothing of it or of its row is above the room it was given.
  const moved = changed(titled({ mode: 'bar', look: 'caps_box', emoji: 'crying', place: 'middle' }), (copy) => {
    copy.layout_settings.speaker_focus!.placement = { picture: { x: 0, y: 0, width: 1080, height: 1920 } };
  });
  const scene = createScene(moved, styles, { stickers });
  const zone = scene.shown.find((one) => one.kind === 'title')!.zone;
  const over = canvas();
  scene.draw(over.ctx, 1);
  const reach = first(over.ctx, 1920);
  assert.ok(reach >= zone.y - 1, `drawn from ${reach}, the room starts at ${zone.y}`);
});

test('the row of emoji over a white box on the seam stays inside the title\'s room, with the camera above it', async () => {
  const stickers = await loadStickers(['crying']);
  const clip = changed(fixture('gaming'), (copy) => {
    copy.captions.style = 'gaming';
    copy.recipe = { name: 'gaming_seam', captions: { off: true }, title: { mode: 'bar', look: 'caps_box', emoji: 'crying', text: 'Kai loses his car' } };
    // The room of the title is on the seam: the camera's panel (y 290 to 898) is above it.
    copy.layout_settings.facecam_above_gameplay!.safe_zones!.title = { x: 60, y: 760, width: 960, height: 206 };
  });
  const scene = createScene(clip, styles, { stickers });
  const zone = scene.shown.find((one) => one.kind === 'title')!.zone;
  const placement = clip.layout_settings[clip.parts[0]!.layout]!.placement!;
  assert.ok(Object.values(placement).some((piece) => piece.y < zone.y), 'the fixture has a picture above the title room');
  const { ctx } = canvas();
  scene.draw(ctx, 1);
  const { data } = ctx.getImageData(0, 0, 1080, Math.max(1, Math.floor(zone.y)));
  assert.ok(data.every((value, index) => index % 4 !== 3 || value === 0), `something is drawn above the room, which starts at ${zone.y}`);
});

/** A gaming clip with the white title box on its seam and `text` in it. */
const seam = (text: string): ClipFile =>
  changed(fixture('gaming'), (copy) => {
    copy.captions.style = 'gaming';
    copy.recipe = { name: 'gaming_seam', captions: { off: true }, title: { mode: 'bar', text } };
  });

/** How many rows of the frame's top the white box of a drawn title takes, and how wide its widest row is. */
function boxOf(clip: ClipFile): { rows: number; widest: number; zone: { width: number; height: number } } {
  const scene = createScene(clip, styles);
  const zone = scene.shown.find((one) => one.kind === 'title')!.zone;
  const { ctx } = canvas();
  scene.draw(ctx, 1);
  let [rows, widest] = [0, 0];
  for (let y = 0; y < 700; y++) {
    const white = count(ctx, y, y + 1, [255, 255, 255]);
    if (white > 300) rows++;
    widest = Math.max(widest, white);
  }
  return { rows, widest, zone };
}

test('the white title box of a gaming clip has two lines at most: a longer title is written smaller, never cut', () => {
  const long = seam('Speed loses his whole mind when the police car he just stole drives itself into the river and the mission fails for the ninth time tonight');
  assert.equal(styles.get('gaming').title.lines, 2);
  // Laid out on two lines it is as wide as its room and made smaller to fit it; on as many lines as the words take at their own size (seven) it would
  // be made smaller to fit the room's height instead, a narrow box of tiny letters.
  const { rows, widest, zone } = boxOf(long);
  assert.ok(widest > 0.85 * zone.width, `the box is ${widest} px wide in a room of ${zone.width}`);
  assert.ok(rows > 40 && rows <= zone.height + 2, `${rows} rows of box`);
});

test('a gaming title inside its length (eight words, 48 characters) is two lines at its full size, as tall as a short title of two lines', () => {
  // Two lines at the style's own size: a title that had to be made smaller, or that went onto one line, has a lower box.
  const two = boxOf(seam('Speed shocked after seeing the ending')).rows;
  const one = boxOf(seam('Kai gets lost')).rows;
  assert.ok(two > one * 1.5, `${two} rows for two lines, ${one} for one`);
  for (const text of [
    'Kai shocked after seeing Crying emotions in GTA',
    'Speed shocked after seeing emotions in GTA six',
    'Speed upset he got the bad GTA 6 ending',
    'Kai apologizes before shooting up the airport',
    'Mythpat ne galti se police ki gaadi uda di',
    'Since when do you need a key to STEAL',
  ]) {
    assert.ok(text.length <= 48, text);
    const { rows, widest, zone } = boxOf(seam(text));
    assert.ok(Math.abs(rows - two) <= 2, `"${text}" is not two lines at full size: ${rows} rows, not ${two}`);
    assert.ok(widest <= zone.width, text);
  }
});
