// The contrast guard: a caption that is close in lightness to the picture behind it gets a dark outline.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { backdropBehind, contrast, guard, parseColour } from '../src/contrast.ts';
import { createScene, type ClipFile } from '../src/index.ts';
import { canvas, changed, fixture, styles } from './helpers.ts';

/** A backdrop of one colour in every band of the frame, for the whole clip. */
const backdrop = (hex: string) => ({ from: 0, step: 0.5, slices: Array.from({ length: 200 }, () => hex.repeat(16)) });

const withBackdrop = (hex: string | null, style = 'neon_phrase'): ClipFile =>
  changed(fixture('podcast'), (copy) => {
    copy.captions.style = style;
    copy.recipe = { name: 'x', captions: { position: 'middle' }, title: { mode: 'off' } };
    if (hex) copy.parts[0]!.backdrop = backdrop(hex);
  });

test('colours are read as red, green and blue, and contrast is the WCAG ratio', () => {
  assert.deepEqual(parseColour('#c6ff3d'), [198, 255, 61]);
  assert.deepEqual(parseColour('#fff'), [255, 255, 255]);
  assert.equal(parseColour('rgba(0,0,0,0.5)'), null);
  assert.ok(Math.abs(contrast([0, 0, 0], [255, 255, 255]) - 21) < 1e-9);
  assert.equal(contrast([10, 20, 30], [10, 20, 30]), 1);
});

test('the colour behind a line is the mean of the bands under it, over the slices it is on screen for, leaving out where there is no picture', () => {
  const clip = changed(fixture('podcast'), (copy) => {
    // Band 8 (960 to 1080) is red, band 9 is blue; the second slice has band 8 empty.
    const slice = (eight: string) => '------'.repeat(8) + eight + '0000ff' + '------'.repeat(6);
    copy.parts[0]!.backdrop = { from: 10, step: 0.5, slices: [slice('ff0000'), slice('------')] };
  });
  assert.deepEqual(backdropBehind(clip, 0, 10, 10.4, 960, 1079), [255, 0, 0]);
  assert.deepEqual(backdropBehind(clip, 0, 10, 10.4, 960, 1200), [127.5, 0, 127.5]);
  assert.deepEqual(backdropBehind(clip, 0, 10.5, 10.9, 960, 1100), [0, 0, 255]);
  assert.equal(backdropBehind(clip, 0, 10, 10.4, 0, 100), null);
  assert.equal(backdropBehind(fixture('podcast'), 0, 10, 11, 0, 1900), null, 'a part with no backdrop');
});

test('neon green over yellow-green plants is hard to read and gets an outline; over a dark room it does not', () => {
  const plants = parseColour('#8fb23a')!;
  assert.ok(contrast(parseColour('#c6ff3d')!, plants) < 3);
  assert.ok(guard(['#c6ff3d', '#ffffff'], 44, plants)!.width >= 3);
  const room: [number, number, number] = [20, 20, 25];
  assert.equal(guard(['#c6ff3d', '#ffffff'], 44, room), null);
  assert.equal(guard(['#c6ff3d'], 44, null), null, 'nothing known, nothing changed');
  // White over a bright wall is just as hard.
  assert.ok(guard(['#ffffff'], 92, [235, 235, 225]));
});

test('a caption group drawn over a bright background has a heavier look than over a dark one, and the rest of the clip is unchanged', () => {
  const ink = (clip: ClipFile) => {
    const scene = createScene(clip, styles);
    const one = scene.shown.find((shown) => shown.kind === 'caption')!;
    const { ctx } = canvas();
    scene.draw(ctx, one.start + 0.1);
    const { data } = ctx.getImageData(0, 0, 1080, 1920);
    let dark = 0;
    for (let i = 0; i < data.length; i += 4) if (data[i + 3]! > 200 && data[i]! < 40 && data[i + 1]! < 40 && data[i + 2]! < 40) dark++;
    return dark;
  };
  // The neon style has no outline of its own: pixels that are solid black are only there when the guard draws one.
  const none = ink(withBackdrop(null));
  const bright = ink(withBackdrop('8fb23a'));
  const dim = ink(withBackdrop('141419'));
  assert.ok(bright > none + 200, `bright ${bright} vs none ${none}`);
  assert.equal(dim, none);
});

test('the picture behind a caption is looked up at the moment of the source it plays, not at the clip\'s own seconds', () => {
  // The clip starts at second 121 of its video. There the picture is dark for two seconds and then bright.
  const clip = changed(withBackdrop(null), (copy) => {
    const from = copy.kept[0]!.start;
    const slice = (hex: string) => hex.repeat(16);
    copy.parts = [{ ...copy.parts[0]!, backdrop: { from, step: 0.5, slices: Array.from({ length: 120 }, (_, i) => slice(i < 4 ? '141419' : '8fb23a')) } }];
  });
  const scene = createScene(clip, styles);
  const captions = scene.shown.filter((shown) => shown.kind === 'caption');
  const dark = (start: number) => {
    const { ctx } = canvas();
    scene.draw(ctx, start + 0.1);
    const { data } = ctx.getImageData(0, 0, 1080, 1920);
    let count = 0;
    for (let i = 0; i < data.length; i += 4) if (data[i + 3]! > 200 && data[i]! < 40 && data[i + 1]! < 40 && data[i + 2]! < 40) count++;
    return count;
  };
  assert.equal(dark(captions.find((shown) => shown.end < 2)!.start), 0, 'over the dark seconds there is no outline');
  assert.ok(dark(captions.find((shown) => shown.start > 4)!.start) > 200, 'over the bright ones there is');
});
