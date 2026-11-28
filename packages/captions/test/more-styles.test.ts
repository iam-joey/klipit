// The options added from the reel study: captions near the top of the picture, the light leak over cuts, and the story and glow phrase looks.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { CANVAS, createScene, type ClipFile, type Place, type RecipeCaptions } from '../src/index.ts';
import { LEAK_LEAD, LEAK_SECONDS, leakLevel, leakStarts } from '../src/leak.ts';
import { timeline } from '../src/timeline.ts';
import { canvas, changed, fixture, inkBox, styles } from './helpers.ts';

const withRecipe = (clip: ClipFile, recipe: { captions?: RecipeCaptions; cuts?: 'leak'; title?: { mode: 'off' } }): ClipFile =>
  changed(clip, (copy) => {
    copy.recipe = { name: 'studio', ...recipe };
  });

const captionZone = (clip: ClipFile, place: Place) => createScene(withRecipe(clip, { captions: { place }, title: { mode: 'off' } }), styles).shown.find((one) => one.kind === 'caption')!.zone;

test('captions at the top sit above the middle of the picture and below where the layout planned them', () => {
  // The hinglish clip: a picture 1080 x 608 from 576 down, captions planned from 1207 (under it).
  const clip = fixture('hinglish');
  const top = captionZone(clip, 'top');
  const middle = captionZone(clip, 'middle');
  assert.equal(top.y + top.height / 2, 576 + 0.2 * 608);
  assert.ok(top.y < middle.y && top.y >= 576 - top.height, JSON.stringify(top));
  assert.equal(top.width, middle.width);
});

test('captions at the top keep clear of the title the clip has', () => {
  const clip = fixture('podcast');
  const title = clip.layout_settings.speaker_focus!.safe_zones!.title;
  const scene = createScene(withRecipe(clip, { captions: { place: 'top' } }), styles);
  const zone = scene.shown.find((one) => one.kind === 'caption')!.zone;
  assert.ok(zone.y >= title.y + title.height || zone.y + zone.height <= title.y, `${JSON.stringify(zone)} overlaps the title ${JSON.stringify(title)}`);
});

test('captions at the top keep off the faces: above the highest when there is room, under the lowest when there is not', () => {
  const clip = (face: { x: number; y: number; width: number; height: number }) =>
    changed(fixture('podcast'), (copy) => {
      for (const part of copy.parts) part.faces = [face];
    });
  const zone = (face: { x: number; y: number; width: number; height: number }) => {
    const scene = createScene(withRecipe(clip(face), { captions: { place: 'top' }, title: { mode: 'off' } }), styles);
    return scene.shown.find((one) => one.kind === 'caption')!.zone;
  };
  const roomAbove = zone({ x: 300, y: 600, width: 400, height: 500 });
  assert.ok(roomAbove.y + roomAbove.height <= 600, JSON.stringify(roomAbove));
  const none = zone({ x: 300, y: 60, width: 400, height: 500 });
  assert.ok(none.y >= 560, JSON.stringify(none));
  // Zones that were not asked to keep off faces are as they were.
  const middle = (face: { x: number; y: number; width: number; height: number }) => createScene(withRecipe(clip(face), { captions: { place: 'middle' }, title: { mode: 'off' } }), styles).shown.find((one) => one.kind === 'caption')!.zone;
  assert.deepEqual(middle({ x: 300, y: 600, width: 400, height: 500 }), middle({ x: 300, y: 60, width: 400, height: 500 }));
});

test('a clip whose style does not ask for the light leak has none, and one that does keeps its captions as they were', () => {
  const clip = fixture('podcast');
  const plain = createScene(clip, styles);
  assert.ok(!plain.shown.some((one) => one.kind === 'leak'));
  const leaky = createScene(withRecipe(clip, { cuts: 'leak' }), styles);
  const [kept, same] = [leaky.shown.filter((one) => one.kind !== 'leak'), plain.shown];
  assert.deepEqual(kept, same);
});

test('the light leak flares over the cuts: the first few, far enough apart, a little before each', () => {
  const clip = fixture('podcast');
  const time = timeline(clip.kept);
  const starts = leakStarts(clip, time);
  // Three of the four jumps of the picture are far enough apart (127.53 s, 131.69 s and 141.13 s of the video).
  assert.deepEqual(starts.map((at) => Math.round((at + LEAK_LEAD) * 100) / 100), [6.4, 10.56, 20]);
  const scene = createScene(withRecipe(clip, { cuts: 'leak' }), styles, { fps: 30 });
  const leaks = scene.shown.filter((one) => one.kind === 'leak');
  assert.equal(leaks.length, 3);
  for (const leak of leaks) assert.ok(Math.abs(leak.end - leak.start - LEAK_SECONDS) < 1e-9);
});

test('a clip with no cut at all gets one flare, at its start', () => {
  const clip = fixture('hinglish');
  assert.deepEqual(leakStarts(clip, timeline(clip.kept)), [0]);
  const leaks = createScene(withRecipe(clip, { cuts: 'leak' }), styles).shown.filter((one) => one.kind === 'leak');
  assert.deepEqual(leaks.map((one) => [one.start, one.end]), [[0, LEAK_SECONDS]]);
});

test('a stretch cut out of the video is a cut, and the flare comes before it', () => {
  const clip = changed(fixture('hinglish'), (copy) => {
    copy.kept = [{ start: 108.6, end: 112.6 }, { start: 115.6, end: 122.6 }];
  });
  const time = timeline(clip.kept);
  assert.deepEqual(leakStarts(clip, time).map((at) => Math.round((at + LEAK_LEAD) * 100) / 100), [4]);
});

test('the flare is orange, never fully opaque, brightest at the cut and gone after a third of a second', () => {
  assert.equal(leakLevel(-0.1), 0);
  assert.equal(leakLevel(LEAK_SECONDS), 0);
  assert.ok(leakLevel(LEAK_LEAD) > leakLevel(0.02) && leakLevel(LEAK_LEAD) > leakLevel(0.25));
  // No captions and no title, so that only the flare is drawn.
  const clip = withRecipe(fixture('hinglish'), { cuts: 'leak', captions: { off: true }, title: { mode: 'off' } });
  const scene = createScene(clip, styles, { fps: 30 });
  const { ctx } = canvas();
  scene.draw(ctx, LEAK_LEAD);
  const { data } = ctx.getImageData(0, 0, CANVAS.width, CANVAS.height);
  let [reddest, alpha] = [0, 0];
  for (let i = 0; i < data.length; i += 4 * 997) {
    if (data[i + 3]! === 0) continue;
    alpha = Math.max(alpha, data[i + 3]!);
    reddest = Math.max(reddest, data[i]! - data[i + 2]!);
  }
  assert.ok(reddest > 60, 'warm: more red than blue');
  assert.ok(alpha > 100 && alpha < 235, `an opacity between 0.4 and 0.9, not ${alpha / 255}`);
  const later = canvas();
  scene.draw(later.ctx, LEAK_SECONDS + 0.02);
  assert.equal(inkBox(later.ctx, 0), null, 'nothing is left of it afterwards');
});

test('the story lines look is small and the glow phrase look glows every word, in white and warm yellow, not green', () => {
  const story = styles.get('story').caption;
  assert.ok(story.size <= 48 && story.case === 'none' && story.mode === 'phrase');
  const glow = styles.get('glow_phrase').caption;
  assert.equal(glow.glow?.words, 'all');
  for (const colour of [glow.colour, glow.keyword?.colour ?? '', styles.get('glow_phrase').title.highlight ?? '']) {
    const [r, g, b] = [1, 3, 5].map((at) => parseInt(colour.slice(at, at + 2), 16));
    assert.ok(r! >= 240 && g! >= 200 && b! < 256 && !(g! > r! + 20), `${colour} is white or warm yellow`);
  }
});

test('the light leak adds a few dozen overlay pictures to a clip at most, so that a later change cannot multiply them', () => {
  // The pictures the export writes are one for each stretch of the clip in which what is on screen does not change.
  const pictures = (clip: ClipFile) => createScene(clip, styles, { fps: 30 }).changes().filter((stretch) => stretch.key !== '').length;
  for (const name of ['podcast', 'hinglish']) {
    const clip = fixture(name);
    const [plain, leaky] = [pictures(clip), pictures(withRecipe(clip, { cuts: 'leak' }))];
    // Three flares of a third of a second at 30 frames a second: about ten pictures each.
    assert.ok(leaky - plain > 0 && leaky - plain <= 30, `${name}: ${plain} pictures, ${leaky} with the leak`);
  }
});
