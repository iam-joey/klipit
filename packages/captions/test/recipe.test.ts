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

test('captions go where the recipe says: the middle, the top, beside the face, or where the layout had them', () => {
  const zone = (position: NonNullable<Recipe['captions']>['position'], extra: object = {}) => captions(withRecipe({ name: 'x', captions: { position, ...extra } }))[0]!.zone;
  const layout = fixture('podcast').layout_settings.speaker_focus!.safe_zones!.captions;
  assert.deepEqual(zone('bottom'), layout);
  assert.deepEqual(zone(undefined), layout);
  const middle = zone('middle');
  assert.ok(Math.abs(middle.y + middle.height / 2 - 960) < 1, 'the middle of the frame, for a picture that fills it');
  const lower = zone('middle', { offset: 0.1 });
  assert.ok(Math.abs(lower.y + lower.height / 2 - (960 + 192)) < 1);
  assert.ok(zone('top').y < 300);
  const left = zone('beside', { side: 'left' });
  const right = zone('beside', { side: 'right' });
  assert.ok(left.x + left.width < 540 && right.x > 540);
});

test('captions in the middle of a letterboxed picture are centred on that picture, not on the frame', () => {
  const clip = changed(withRecipe({ name: 'x', captions: { position: 'middle' } }), (copy) => {
    copy.parts = [{ start: copy.parts[0]!.start, layout: 'band_on_black' }];
    copy.layout_settings.band_on_black = { placement: { picture: { x: 0, y: 200, width: 1080, height: 607 } }, safe_zones: copy.layout_settings.speaker_focus!.safe_zones };
  });
  const zone = captions(clip)[0]!.zone;
  assert.ok(Math.abs(zone.y + zone.height / 2 - (200 + 607 / 2)) < 1);
});

test('captions in the middle keep off the faces of the part: just under the chin, or over the head when there is no room below', () => {
  const band = (faces: { x: number; y: number; width: number; height: number }[]) =>
    changed(withRecipe({ name: 'x', captions: { position: 'middle' } }), (copy) => {
      copy.parts = [{ start: copy.parts[0]!.start, layout: 'band_on_black', faces }];
      copy.layout_settings.band_on_black = { placement: { picture: { x: 0, y: 656, width: 1080, height: 608 } }, safe_zones: copy.layout_settings.speaker_focus!.safe_zones };
    });
  const middleOf = (clip: ClipFile) => {
    const zone = captions(clip)[0]!.zone;
    return zone.y + zone.height / 2;
  };
  // Without faces: the middle of the band (960). With a head and shoulders across it: under the chin (the face ends at 947).
  assert.ok(Math.abs(middleOf(band([])) - 960) < 1);
  const face = { x: 380, y: 768, width: 150, height: 179 };
  const under = middleOf(band([face]));
  assert.ok(under - 85 >= face.y + face.height, `a line from ${under - 85} runs into the face that ends at ${face.y + face.height}`);
  assert.ok(under < 656 + 608, 'still inside the band');
  // Two people, the second lower: the line clears both.
  const second = { x: 700, y: 840, width: 150, height: 190 };
  const both = middleOf(band([face, second]));
  assert.ok(both - 85 >= second.y + second.height);
  // A face so low that there is no room under it: over the head instead, as near as it can.
  const low = { x: 380, y: 1100, width: 150, height: 600 };
  const above = middleOf(band([low]));
  assert.ok(above + 85 <= low.y, `${above}`);
  // A face off to the side of where the captions run is not in their way.
  assert.ok(Math.abs(middleOf(band([{ x: 0, y: 700, width: 150, height: 500 }])) - 960) < 1);
  // Faces that fill the frame leave no place: the line stays where it was.
  assert.ok(Math.abs(middleOf(band([{ x: 0, y: 200, width: 1080, height: 1500 }])) - 960) < 1);
});

test('captions in the middle keep clear of text that is part of the picture, and are left out when there is no room beside it', () => {
  const band = (burned: { x: number; y: number; width: number; height: number }[]) =>
    changed(withRecipe({ name: 'x', captions: { position: 'middle' } }), (copy) => {
      copy.parts = [{ start: copy.parts[0]!.start, layout: 'band_on_black', burned }];
      copy.layout_settings.band_on_black = { placement: { picture: { x: 0, y: 656, width: 1080, height: 608 } }, safe_zones: copy.layout_settings.speaker_focus!.safe_zones };
    });
  // The show's own captions across the lower third of the band (1100 to 1180).
  const own = { x: 200, y: 1100, width: 700, height: 80 };
  const groups = captions(band([own]));
  assert.ok(groups.length > 5);
  for (const one of groups) assert.ok(one.zone.y + one.zone.height / 2 + 85 <= own.y || one.zone.y + one.zone.height / 2 - 85 >= own.y + own.height, `a line at ${one.zone.y + one.zone.height / 2} meets the text at 1100`);
  // Text everywhere from the top to the bottom of the frame leaves no room: our captions are left out.
  assert.equal(captions(band([{ x: 0, y: 200, width: 1080, height: 1500 }])).length, 0);
  // A logo in the corner is not in the way: all of the captions are still there.
  assert.equal(captions(band([{ x: 1018, y: 900, width: 58, height: 23 }])).length, captions(band([])).length);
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
  const short = (emoji?: string) => withRecipe({ name: 'x', captions: { position: 'top' }, title: { mode: 'bar', text: 'The brutal truth', emoji } }, 'neon_phrase');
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
