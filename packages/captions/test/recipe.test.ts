// What a style preset (a recipe on the clip file) does to the captions, the title and the end card.
import assert from 'node:assert/strict';
import { existsSync, mkdtempSync, readFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
import { createScene, type ClipFile, type Recipe } from '../src/index.ts';
import { loadImage } from '@napi-rs/canvas';
import { loadStickers, renderClip } from '../src/node.ts';
import { canvas, changed, fixture, inkBox, styles } from './helpers.ts';

const FRAME = 1 / 30;
const withRecipe = (recipe: Recipe, style = 'one_word'): ClipFile =>
  changed(fixture('podcast'), (copy) => {
    copy.recipe = recipe;
    copy.captions.style = style;
  });
const captions = (clip: ClipFile) => createScene(clip, styles).shown.filter((shown) => shown.kind === 'caption');

const overlaps = (a: { x: number; y: number; width: number; height: number }, b: typeof a) => a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height;

test('a clip without a recipe is drawn exactly as before: the style decides everything', () => {
  const plain = createScene(fixture('podcast'), styles, { style: 'speaker_colour' });
  const same = createScene(changed(fixture('podcast'), () => {}), styles, { style: 'speaker_colour' });
  assert.deepEqual(plain.shown, same.shown);
  assert.equal(plain.shown.filter((shown) => shown.kind === 'title').length, 1);
});

test('one word at a time: a group for each spoken word, shown at once, with no overlap and no pop', () => {
  const clip = withRecipe({ name: 'x', captions: { mode: 'word', words: 1 }, title: { mode: 'off' } });
  const shown = captions(clip);
  const spoken = clip.words.filter((word) => word.fix === undefined).length;
  assert.ok(shown.length >= spoken * 0.9, `${shown.length} groups for ${spoken} words`);
  assert.ok(shown.every((one) => one.words.length === 1));
  for (const [index, one] of shown.entries()) if (shown[index + 1]) assert.ok(one.end <= shown[index + 1]!.start + 1e-9);
  // Appearing instantly: the picture is the same at its first frame and at its last.
  const scene = createScene(clip, styles);
  const one = shown[10]!;
  assert.equal(scene.keyAt(one.start + 0.001), scene.keyAt(one.end - FRAME / 2));
});

test('the accent word is in the second colour, and the others are not', () => {
  const clip = changed(withRecipe({ name: 'x', captions: { mode: 'word', words: 1 }, title: { mode: 'off' } }), (copy) => {
    copy.captions.keywords = ['say'];
  });
  const scene = createScene(clip, styles);
  const { ctx } = canvas();
  const find = (word: string) => captions(clip).find((one) => one.text.toLowerCase().replace(/\W/g, '') === word)!;
  const colourOf = (one: ReturnType<typeof find>) => {
    scene.draw(ctx, one.start + 0.1);
    const { data } = ctx.getImageData(0, 0, 1080, 1920);
    let red = 0;
    let blue = 0;
    for (let i = 0; i < data.length; i += 4) if (data[i + 3]! > 250) {
      red += data[i]!;
      blue += data[i + 2]!;
    }
    return blue / red;
  };
  // The accent #ffd23f has little blue; white has as much blue as red.
  assert.ok(colourOf(find('say')) < 0.5);
  assert.ok(colourOf(find('or')) > 0.9);
});

test('captions sit where the layout planned them, whatever place an old recipe names', () => {
  const zone = (position: NonNullable<Recipe['captions']>['position'], extra: object = {}) => captions(withRecipe({ name: 'x', captions: { position, ...extra } }))[0]!.zone;
  const layout = fixture('podcast').layout_settings.speaker_focus!.safe_zones!.captions;
  for (const position of ['bottom', 'middle', 'top', 'beside', undefined] as const) assert.deepEqual(zone(position, { side: 'left', offset: 0.1 }), layout, `${position}`);
});

test('on a layout with a picture band, captions are on the empty canvas under it: no line of them touches the picture, faces or not', () => {
  const picture = { x: 0, y: 576, width: 1080, height: 608 };
  const band = changed(withRecipe({ name: 'x', captions: { position: 'middle' }, title: { mode: 'off' } }, 'neon_phrase'), (copy) => {
    copy.parts = [{ start: copy.parts[0]!.start, layout: 'band_on_black' }];
    copy.layout_settings.band_on_black = {
      placement: { picture },
      safe_zones: { title: { x: 60, y: 332, width: 960, height: 220 }, captions: { x: 60, y: 1208, width: 960, height: 300 } },
    };
  });
  const scene = createScene(band, styles);
  const groups = captions(band);
  assert.ok(groups.length > 5);
  const { ctx } = canvas();
  for (const one of groups.filter((_, index) => index % 4 === 0)) {
    assert.ok(one.zone.y >= picture.y + picture.height, `zone at ${one.zone.y}`);
    ctx.clearRect(0, 0, 1080, 1920);
    scene.draw(ctx, (one.start + one.end) / 2);
    const ink = inkBox(ctx, 16)!;
    assert.ok(ink.y0 >= picture.y + picture.height, `ink from ${ink.y0} is over the picture that ends at ${picture.y + picture.height}`);
    assert.ok(ink.y1 <= 1920 - 140, `ink to ${ink.y1} is in the platforms' buttons`);
  }
});

test('what is drawn in each position stays in its zone and never meets the title bar', () => {
  const { ctx } = canvas();
  for (const position of ['middle', 'top', 'beside'] as const) {
    const clip = withRecipe({ name: 'x', captions: { mode: 'word', words: 2, position }, title: { mode: 'bar' } });
    const alone = withRecipe({ name: 'x', captions: { mode: 'word', words: 2, position }, title: { mode: 'off' } });
    const scene = createScene(alone, styles);
    const bars = createScene(clip, styles).shown.filter((one) => one.kind === 'title');
    assert.ok(bars.length >= 1);
    for (const one of captions(clip)) {
      for (const bar of bars) if (bar.start < one.end && one.start < bar.end) assert.ok(!overlaps(one.zone, bar.zone), `${position}: caption zone ${JSON.stringify(one.zone)} meets the bar ${JSON.stringify(bar.zone)}`);
    }
    for (const one of captions(alone).filter((_, index) => index % 7 === 0)) {
      scene.draw(ctx, Math.min(one.end - FRAME, one.start + 0.1));
      const box = inkBox(ctx, 100)!;
      const { x, y, width, height } = one.zone;
      assert.ok(box.x0 >= x - 2 && box.x1 <= x + width + 2 && box.y0 >= y - 2 && box.y1 <= y + height + 2, `${position} "${one.text}" drew ${JSON.stringify(box)} outside ${JSON.stringify(one.zone)}`);
    }
  }
});

test('a title bar is on screen from the first frame to the last, with the hook as its text unless it has its own', () => {
  const clip = withRecipe({ name: 'x', title: { mode: 'bar' } }, 'neon_phrase');
  const scene = createScene(clip, styles);
  const bar = scene.shown.filter((one) => one.kind === 'title');
  assert.equal(bar[0]!.start, 0);
  assert.ok(Math.abs(bar.at(-1)!.end - scene.duration) < 1e-6);
  assert.equal(bar[0]!.text, '10 minutes of gratitude before bed rewires you');
  for (let i = 0; i < bar.length - 1; i++) assert.equal(bar[i]!.end, bar[i + 1]!.start, 'no gap where the layout changes');
  const own = createScene(withRecipe({ name: 'x', title: { mode: 'bar', text: 'The brutal truth' } }, 'neon_phrase'), styles).shown.find((one) => one.kind === 'title')!;
  assert.equal(own.text, 'The brutal truth');
  assert.match(scene.keyAt(scene.duration - 0.2), /(^|;)t\d+\|/);
});

test('one word of the bar is in the highlight colour: the hook\'s, or the longest when the clip has none', () => {
  const { ctx } = canvas();
  const reddish = (clip: ClipFile) => {
    const scene = createScene(clip, styles);
    scene.draw(ctx, 5);
    const { data } = ctx.getImageData(0, 0, 1080, 1920);
    let count = 0;
    for (let i = 0; i < data.length; i += 4) if (data[i + 3]! > 200 && data[i]! > 180 && data[i + 1]! < 80) count++;
    return count;
  };
  const marked = withRecipe({ name: 'x', title: { mode: 'bar' } }, 'neon_phrase');
  assert.ok(reddish(marked) > 100);
  const none = changed(marked, (copy) => {
    copy.hook.highlight = [];
  });
  assert.ok(reddish(none) > 100, 'the longest word takes the colour');
});

test('the title can be switched off, and a bar can end with an emoji', async () => {
  const off = createScene(withRecipe({ name: 'x', title: { mode: 'off' } }), styles);
  assert.equal(off.shown.filter((one) => one.kind === 'title').length, 0);
  const clip = withRecipe({ name: 'x', title: { mode: 'bar', emoji: 'skull' } }, 'neon_phrase');
  assert.throws(() => createScene(clip, styles), /no sticker called "skull"/);
  const stickers = await loadStickers(['skull']);
  const { ctx } = canvas();
  const short = (emoji?: string) => withRecipe({ name: 'x', title: { mode: 'bar', text: 'The brutal truth', emoji } }, 'neon_phrase');
  const withEmoji = createScene(short('skull'), styles, { stickers });
  withEmoji.draw(ctx, 0.1);
  const a = inkBox(ctx, 100)!;
  const without = createScene(short(), styles);
  without.draw(ctx, 0.1);
  const b = inkBox(ctx, 100)!;
  assert.ok(a.x1 - a.x0 > b.x1 - b.x0 + 20, 'the emoji adds width to the line');
});

test('the end card text is drawn into its own picture, and a card with a logo or nothing draws none', async () => {
  const out = mkdtempSync(join(tmpdir(), 'captions-endcard-'));
  const card = (extra: object) =>
    changed(withRecipe({ name: 'x', ending: { card: { seconds: 1.85, ...extra } } }), (copy) => {
      // A few seconds are enough to see that the picture is made.
      copy.kept = [{ start: 121.13, end: 126 }];
      copy.words = copy.words.filter((word) => word.end < 126);
    });
  const done = await renderClip(card({ text: '@clipkit' }), styles, out);
  assert.equal(done.endcard, 'endcard.png');
  assert.ok(existsSync(join(out, 'endcard.png')));
  assert.ok(JSON.parse(readFileSync(join(out, 'list.json'), 'utf8')).endcard);
  for (const [name, extra] of [['logo', { image: '/x/logo.png' }], ['empty', {}]] as const) {
    const folder = join(out, name);
    const none = await renderClip(card(extra), styles, folder);
    assert.equal(none.endcard, undefined);
    assert.ok(!existsSync(join(folder, 'endcard.png')));
  }
});

test('a style drawn small for the quick look is the same pictures at half size, end card included', async () => {
  const [big, small] = [mkdtempSync(join(tmpdir(), 'captions-big-')), mkdtempSync(join(tmpdir(), 'captions-small-'))];
  const clip = changed(withRecipe({ name: 'x', captions: { words: 1 }, ending: { card: { seconds: 1.85, text: '@clipkit' } } }), (copy) => {
    copy.kept = [{ start: 121.13, end: 126 }];
    copy.words = copy.words.filter((word) => word.end < 126);
  });
  const whole = await renderClip(clip, styles, big);
  const half = await renderClip(clip, styles, small, { scale: 0.5 });
  assert.deepEqual(half.frames, whole.frames, 'the same words at the same times');
  assert.equal(half.endcard, 'endcard.png');
  for (const file of ['endcard.png', half.frames.find((frame) => frame.file !== 'blank.png')!.file]) {
    const picture = await loadImage(join(small, file));
    assert.deepEqual([picture.width, picture.height], [540, 960], file);
  }
});

// ---- gaming: the white title box on the seam, for the whole clip, and no captions ----

const seamClip = () =>
  changed(withRecipe({ name: 'gaming_seam', captions: { off: true }, title: { mode: 'bar', text: 'Speed got EXCITED after finding out GTA 6 put him in the game' } }, 'gaming'), (copy) => {
    const settings = copy.layout_settings.speaker_focus!;
    // The seam is at 710: the title zone is centred on it.
    settings.safe_zones = { title: { x: 60, y: 580, width: 960, height: 260 }, captions: { x: 60, y: 1734, width: 960, height: 160 } };
  });

test('gaming: no captions at all, and the title is on screen from the first frame to the last', () => {
  const clip = seamClip();
  const scene = createScene(clip, styles);
  assert.equal(scene.shown.filter((shown) => shown.kind === 'caption').length, 0);
  // One piece for each part of the clip (a layout change starts a new one), end to end from the first frame to the last.
  const titles = scene.shown.filter((shown) => shown.kind === 'title').sort((a, b) => a.start - b.start);
  assert.ok(titles.length >= 1);
  assert.equal(titles[0]!.start, 0);
  assert.ok(Math.abs(titles[titles.length - 1]!.end - scene.duration) < 1e-6, `${titles[titles.length - 1]!.end} of ${scene.duration}`);
  for (const [index, title] of titles.entries()) if (titles[index + 1]) assert.ok(Math.abs(title.end - titles[index + 1]!.start) < 1e-6, 'no gap between the pieces');
  // Without the flag the same clip has its captions.
  const withCaptions = changed(clip, (copy) => {
    copy.recipe!.captions = {};
  });
  assert.ok(createScene(withCaptions, styles).shown.some((shown) => shown.kind === 'caption'));
});

test('gaming: one white rounded box round all the lines of the title, black text, centred on the seam', () => {
  const clip = seamClip();
  const scene = createScene(clip, styles);
  const { ctx } = canvas();
  scene.draw(ctx, 1);
  const box = inkBox(ctx)!;
  // Centred on the seam (y 710) and inside the zone; a box wider than the text's lines is one box, not one for each line.
  assert.ok(Math.abs((box.y0 + box.y1) / 2 - 710) < 8, `${box.y0}-${box.y1}`);
  assert.ok(box.y0 >= 580 && box.y1 <= 840);
  assert.ok(box.x0 >= 60 && box.x1 <= 1020);
  const { data } = ctx.getImageData(0, 0, 1080, 1920);
  const at = (x: number, y: number) => [...data.slice((y * 1080 + x) * 4, (y * 1080 + x) * 4 + 4)];
  // The corner is rounded (transparent) and the inside is white, all down the height of the box: no gap between lines.
  assert.equal(at(box.x0, box.y0)[3], 0, 'the corner is rounded off');
  const middle = Math.round((box.x0 + box.x1) / 2);
  const whites = Array.from({ length: box.y1 - box.y0 - 80 }, (_, i) => at(box.x0 + 12, box.y0 + 40 + i));
  assert.ok(whites.every((pixel) => pixel[0] === 255 && pixel[1] === 255 && pixel[2] === 255 && pixel[3] === 255), 'one white box with no gap between lines');
  // The text is dark: some pixel in the middle row of the upper line (the title has two) is nearly black.
  let dark = 0;
  for (let x = box.x0; x < box.x1; x++) if (at(x, Math.round(box.y0 + (box.y1 - box.y0) / 4 + 8))[0]! < 60) dark++;
  assert.ok(dark > 10, `${dark} dark pixels in the upper line of the box (x ${middle})`);
});

test('gaming: the title has two lines for a title of six to eight words, and an emoji sticker stays in the box', async () => {
  const clip = changed(seamClip(), (copy) => {
    copy.recipe!.title = { mode: 'bar', text: 'Speed shocked after seeing the ending', emoji: 'crying' };
  });
  const scene = createScene(clip, styles, { stickers: await loadStickers(['crying']) });
  const { ctx } = canvas();
  scene.draw(ctx, 0.5);
  const box = inkBox(ctx)!;
  assert.ok(box.y1 - box.y0 < 260 && box.y1 - box.y0 > 60, `height ${box.y1 - box.y0}`);
  assert.ok(box.x1 - box.x0 <= 960);
});
