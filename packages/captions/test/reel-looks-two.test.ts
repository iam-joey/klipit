// The looks of the second reel study: words in the free space by the faces, a tall room for giant words, the soft fade-in and the dim-then-lit arrival,
// the big light word, the two-line serif title over the picture, and a big moment written as one glowing line.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { createScene, type ClipFile, type Place, type RecipeCaptions, type RecipeTitle } from '../src/index.ts';
import { ANIMATIONS, BESIDE, fadeLook, LINE_PLACE, PLACES, PUNCH_LINE, TITLE_LOOKS } from '../src/animations.ts';
import { cased } from '../src/styles.ts';
import { existsSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { createCanvas, loadImage } from '@napi-rs/canvas';
import { canvas, changed, fixture, inkBox, root, styles } from './helpers.ts';

const withRecipe = (clip: ClipFile, recipe: { captions?: RecipeCaptions; title?: RecipeTitle }, style?: string): ClipFile =>
  changed(clip, (copy) => {
    copy.recipe = { name: 'studio', ...recipe };
    if (style) copy.captions.style = style;
  });

/** The podcast clip with the whole wide picture in a band, and one face in it. */
const band = (faces = [{ x: 600, y: 760, width: 200, height: 240 }]): ClipFile =>
  changed(fixture('podcast'), (copy) => {
    const settings = copy.layout_settings.speaker_focus!;
    settings.placement = { picture: { x: 0, y: 656, width: 1080, height: 608 } };
    settings.safe_zones = { title: { x: 60, y: 400, width: 960, height: 201 }, captions: { x: 60, y: 1300, width: 960, height: 300 } };
    for (const part of copy.parts) part.faces = faces;
  });

const zoneAt = (clip: ClipFile, place: Place) => createScene(withRecipe(clip, { captions: { place }, title: { mode: 'off' } }), styles).shown.find((one) => one.kind === 'caption')!.zone;

test('captions in the free space by the faces go to the wider side of one face, between two faces, and under the face when there is no room', () => {
  const left = zoneAt(band(), 'beside');
  assert.deepEqual([left.x, left.x + left.width], [BESIDE.edge, 600 - BESIDE.gap]);
  // Level with the face, inside the picture.
  assert.ok(left.y >= 656 && left.y + left.height <= 656 + 608 && left.y < 880 && left.y + left.height > 880, JSON.stringify(left));
  const between = zoneAt(band([{ x: 120, y: 760, width: 200, height: 240 }, { x: 760, y: 760, width: 200, height: 240 }]), 'beside');
  assert.deepEqual([between.x, between.x + between.width], [320 + BESIDE.gap, 760 - BESIDE.gap]);
  // A close-up leaves no room at either side: the place is then under the face, as wide as the layout planned.
  const close = zoneAt(band([{ x: 190, y: 700, width: 700, height: 300 }]), 'beside');
  assert.ok(close.width === 960 && close.y >= 700 + 300, JSON.stringify(close));
  // A clip whose faces were not kept has the usual room too.
  assert.equal(zoneAt(band([]), 'beside').width, 960);
});

test('the tall room for giant words is as tall as it says whatever the layout planned, and clear of the face', () => {
  const zone = zoneAt(band(), 'banner');
  assert.equal(zone.height, PLACES.banner.fixed);
  assert.ok(zone.y + zone.height <= 760 || zone.y >= 1000, JSON.stringify(zone));
});

test('giant capitals are made as wide as their room and the big word is in small letters with a blend of two colours', () => {
  const giant = styles.get('giant_caps').caption;
  assert.ok(giant.fill && giant.case === 'upper');
  const drawn = (style: string, place: Place) => {
    const scene = createScene(withRecipe(band([]), { captions: { anim: 'onebyone', place }, title: { mode: 'off' } }, style), styles, { fps: 30 });
    const word = scene.shown.filter((one) => one.kind === 'caption').find((one) => one.text.length >= 7)!;
    const { ctx } = canvas();
    scene.draw(ctx, word.end - 0.02);
    return { word, box: inkBox(ctx, 200)!, ctx };
  };
  const wall = drawn('giant_caps', 'banner');
  assert.ok(wall.box.x1 - wall.box.x0 > 700 && wall.word.text === wall.word.text.toUpperCase(), JSON.stringify(wall.box));
  const big = drawn('big_word', 'middle');
  assert.equal(big.word.text, big.word.text.toLowerCase());
  // The left of the word is the first colour (blue more than red), the right is white.
  const tint = (from: number, to: number) => {
    const { data } = big.ctx.getImageData(from, big.box.y0, to - from, big.box.y1 - big.box.y0);
    let [sum, count] = [0, 0];
    for (let at = 0; at < data.length; at += 4) if (data[at + 3]! > 250) (sum += data[at + 2]! - data[at]!), count++;
    return count ? sum / count : 0;
  };
  assert.ok(tint(big.box.x0, big.box.x0 + 120) > tint(big.box.x1 - 120, big.box.x1) + 40, 'the blend runs from pale blue to white');
  assert.deepEqual([cased("Don't", 'lower'), cased('aaj ka', 'title'), cased('x', 'upper'), cased('Ab', 'none')], ["don't", 'Aaj ka', 'X', 'Ab']);
});

test('the soft fade-in is one word at a time that comes in faint and a little big, and is whole within a few frames', () => {
  assert.deepEqual([ANIMATIONS.softin.mode, ANIMATIONS.softin.words], ['word', 1]);
  const [first, later] = [fadeLook(0, 0.13), fadeLook(0.2, 0.13)];
  assert.ok(first.opacity < 0.5 && first.scale > 1 && later.opacity === 1 && later.scale === 1);
  const scene = createScene(withRecipe(band(), { captions: { anim: 'softin', place: 'middle' }, title: { mode: 'off' } }, 'big_word'), styles, { fps: 30 });
  const word = scene.shown.find((one) => one.kind === 'caption' && one.end - one.start > 0.25)!;
  assert.equal(word.words.length, 1);
  assert.notEqual(scene.keyAt(word.start), scene.keyAt(word.start + 0.2));
  const ink = (t: number) => {
    const { ctx } = canvas();
    scene.draw(ctx, t);
    return [inkBox(ctx, 4) !== null, inkBox(ctx, 250) !== null];
  };
  assert.deepEqual([ink(word.start), ink(word.start + 0.2)], [[true, false], [true, true]]);
});

test('dim then lit: a word is there faint when it is said and whole a moment later, in a narrow stack', () => {
  const { reveal } = ANIMATIONS.lightup;
  assert.ok(reveal && reveal.dim > 0 && reveal.dim < 0.5 && reveal.seconds > 0);
  const stack = styles.get('stack_glow').caption;
  assert.ok(stack.column && stack.glow && stack.case === 'upper');
  const scene = createScene(withRecipe(band(), { captions: { anim: 'lightup', place: 'beside' }, title: { mode: 'off' } }, 'stack_glow'), styles, { fps: 30 });
  const group = scene.shown.find((one) => one.kind === 'caption' && one.words.length >= 3)!;
  const { ctx } = canvas();
  scene.draw(ctx, group.end - 0.02);
  const box = inkBox(ctx, 200)!;
  // No wider than its column (and the glow round it), in the room left of the face, on more than one line.
  assert.ok(box.x1 - box.x0 <= stack.column + 60 && box.x1 <= 600 && box.y1 - box.y0 > stack.size * 1.4, JSON.stringify(box));
});

test('the two-line serif title sits over the lower middle of the picture for the whole clip, under the face, white and then blue', () => {
  const look = TITLE_LOOKS.serif_two;
  assert.ok(look.over && look.split && look.last?.mark === '>>' && look.style.case === 'title');
  const clip = changed(band([{ x: 440, y: 700, width: 200, height: 300 }]), (copy) => void (copy.hook = { lines: ['yeh meri type ki cheez hai'], highlight: [] }));
  const scene = createScene(withRecipe(clip, { captions: { off: true }, title: { mode: 'bar', look: 'serif_two' } }, 'bold'), styles);
  const titles = scene.shown.filter((one) => one.kind === 'title');
  assert.deepEqual([titles[0]!.start, titles.at(-1)!.end], [0, scene.duration]);
  assert.ok(titles[0]!.zone.y >= 700 + 300 && scene.shown.every((one) => one.kind !== 'caption'), JSON.stringify(titles[0]!.zone));
  const { ctx } = canvas();
  scene.draw(ctx, 1);
  const box = inkBox(ctx, 250)!;
  const { data } = ctx.getImageData(0, box.y0, 1080, box.y1 - box.y0);
  const rows = box.y1 - box.y0;
  let [whiteTop, blueBottom] = [0, 0];
  for (let y = 0; y < rows; y++) {
    for (let x = 0; x < 1080; x++) {
      const at = (y * 1080 + x) * 4;
      if (data[at + 3]! < 250) continue;
      const [r, g, b] = [data[at]!, data[at + 1]!, data[at + 2]!];
      if (y < rows / 2 && r > 240 && g > 240 && b > 240) whiteTop++;
      if (y > rows / 2 && b > 220 && r < 120) blueBottom++;
    }
  }
  assert.ok(whiteTop > 500 && blueBottom > 500, `${whiteTop} white above, ${blueBottom} blue below`);
});

test('a big moment that says so is written as one glowing line low on the picture in its colour, and the captions round it stay where they are', () => {
  const plain = withRecipe(band(), { captions: { anim: 'lightup', place: 'beside' }, title: { mode: 'off' } }, 'stack_glow');
  const usual = createScene(plain, styles, { fps: 30 }).shown.filter((one) => one.kind === 'caption');
  const words = plain.words.filter((word) => word.start >= plain.kept[0]!.start && word.end <= plain.kept[0]!.end);
  const [from, to] = [words[6]!.start, words[9]!.end];
  const lined = changed(plain, (copy) => void (copy.effects = [...(copy.effects ?? []), { kind: 'emphasis', start: from, end: to, params: { colour: '#ffd21f', line: true, scale: 1 } }]));
  const scene = createScene(lined, styles, { fps: 30 });
  const shown = scene.shown.filter((one) => one.kind === 'caption');
  const line = shown.filter((one) => one.zone.width === 960);
  assert.ok(line.length >= 1 && usual.every((one) => one.zone.width < 960), 'the moment has a group of its own');
  // Its room is the usual one over the picture, not the narrow one beside the face, and its letters are yellow.
  assert.ok(line[0]!.zone.y > 656 + 608 / 2 && shown.some((one) => one.zone.width < 960));
  const { ctx } = canvas();
  scene.draw(ctx, line.at(-1)!.end - 0.02);
  const { data } = ctx.getImageData(0, 0, 1080, 1920);
  let yellow = 0;
  for (let at = 0; at < data.length; at += 4) if (data[at + 3]! > 250 && data[at]! > 240 && data[at + 1]! > 190 && data[at + 2]! < 90) yellow++;
  assert.ok(yellow > 800, `${yellow} yellow`);
  assert.ok(PUNCH_LINE.size > styles.get('stack_glow').caption.size * 0.8);
  // On a card the captions are on its page: the moment is not a line there, and nothing fails.
  createScene(changed(lined, (copy) => void (copy.recipe!.template = { kind: 'news' })), styles);
});

test('a starred swear is drawn whole in the handwritten word of the floating look', async () => {
  // The clip's first two kept words, the second starred as the engine stars a swear (`fix`).
  const clip = changed(withRecipe(band(), { captions: { anim: 'popline', place: 'chest' }, title: { mode: 'off' } }, 'floating'), (copy) => {
    const kept = copy.words.filter((word) => word.start >= copy.kept[0]!.start);
    kept[0]!.fix = { change: 'text', text: 'what the' };
    kept[1]!.fix = { change: 'text', text: 'f***' };
  });
  const scene = createScene(clip, styles, { fps: 30 });
  const group = scene.shown.find((one) => one.kind === 'caption')!;
  assert.equal(group.words.at(-1), 'f***');
  const { ctx, surface } = canvas();
  scene.draw(ctx, group.end - 0.02);
  // The three stars are there: the handwritten word is wider than its one letter would be.
  const box = inkBox(ctx, 200)!;
  assert.ok(box.x1 - box.x0 > 300, JSON.stringify(box));
  const file = join(root, 'test/golden/extra-floating-starred.png');
  if (process.env.UPDATE_GOLDEN || !existsSync(file)) return void writeFileSync(file, surface.toBuffer('image/png'));
  const stored = createCanvas(1080, 1920);
  const sctx = stored.getContext('2d');
  sctx.drawImage(await loadImage(readFileSync(file)), 0, 0);
  const [a, b] = [ctx.getImageData(0, 0, 1080, 1920).data, sctx.getImageData(0, 0, 1080, 1920).data];
  let sum = 0;
  for (let at = 3; at < a.length; at += 4) sum += Math.abs(a[at]! - b[at]!);
  assert.ok(sum / (a.length / 4) < 0.05, `differs from ${file}`);
});

/** A square clip whose picture fills the frame, with a big face in the middle of it: no room of the usual height above the face or under it. */
const squareCloseUp = (): ClipFile =>
  changed(fixture('podcast'), (copy) => {
    const settings = copy.layout_settings.speaker_focus!;
    settings.placement = { picture: { x: 0, y: 0, width: 1080, height: 1080 } };
    settings.safe_zones = { title: { x: 60, y: 40, width: 960, height: 150 }, captions: { x: 60, y: 840, width: 960, height: 190 } };
    for (const part of copy.parts) part.faces = [{ x: 300, y: 250, width: 480, height: 450 }];
  });
const touches = (zone: { y: number; height: number }, face: { y: number; height: number }) => zone.y < face.y + face.height && face.y < zone.y + zone.height;

test('on a square close-up nothing is put on the face: the tall room shrinks to the bigger free band, the serif title to what is left, the line goes under', () => {
  const face = { y: 250, height: 450 };
  const square = (recipe: { captions?: RecipeCaptions; title?: RecipeTitle }, style?: string) => changed(withRecipe(squareCloseUp(), recipe, style), (copy) => void (copy.recipe!.size = '1:1'));
  const banner = createScene(square({ captions: { place: 'banner', anim: 'onebyone' }, title: { mode: 'off' } }, 'giant_caps'), styles).shown.find((one) => one.kind === 'caption')!.zone;
  assert.ok(!touches(banner, face) && banner.height > 100 && banner.height < PLACES.banner.fixed!, JSON.stringify(banner));
  const titled = createScene(square({ captions: { place: 'over' }, title: { mode: 'bar', look: 'serif_two' } }, 'soft'), styles);
  const title = titled.shown.find((one) => one.kind === 'title')!.zone;
  assert.ok(!touches(title, face) && title.height > 80, JSON.stringify(title));
  // The captions keep off the title where it really is, over the picture.
  for (const caption of titled.shown.filter((one) => one.kind === 'caption')) assert.ok(!touches(caption.zone, title), `${JSON.stringify(caption.zone)} on ${JSON.stringify(title)}`);
  assert.ok(LINE_PLACE.underFaces && LINE_PLACE.room);
  const plain = square({ captions: { place: 'beside', anim: 'lightup' }, title: { mode: 'off' } }, 'stack_glow');
  const words = plain.words.filter((word) => word.start >= plain.kept[0]!.start && word.end <= plain.kept[0]!.end);
  const lined = changed(plain, (copy) => void (copy.effects = [{ kind: 'emphasis', start: words[6]!.start, end: words[9]!.end, params: { colour: '#ffd21f', line: true } }]));
  for (const caption of createScene(lined, styles).shown.filter((one) => one.kind === 'caption')) assert.ok(!touches(caption.zone, face) || caption.zone.width < 400, JSON.stringify(caption.zone));
});
