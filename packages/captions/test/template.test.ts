// The Style Studio's templates (cards and stickers), no captions, and "two at a time".
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { createCanvas } from '@napi-rs/canvas';
import { createScene, type Canvas2D, type ClipFile, type RecipeTemplate } from '../src/index.ts';
import { initials, NEWS } from '../src/template.ts';
import { canvas, changed, fixture, inkBox, styles } from './helpers.ts';

const area = (x: number, y: number, width: number, height: number) => ({ x, y, width, height });

/** The podcast clip planned the way the card layouts plan it (`layouts/kinds/cards.rs`) for a 16:9 picture. */
function carded(template: RecipeTemplate, extra: Partial<NonNullable<ClipFile['recipe']>> = {}): ClipFile {
  return changed(fixture('podcast'), (copy) => {
    copy.hook.lines = ['Why most people quit before it works'];
    copy.recipe = { name: 'x', template, ...extra };
    if (template.kind === 'post') {
      for (const part of copy.parts) part.layout = 'post_card';
      copy.layout_settings.post_card = { placement: { picture: area(98, 466, 884, 498) }, corners: { picture: 30 }, safe_zones: { title: area(98, 204, 884, 262), captions: area(60, 1130, 960, 300) } };
    } else if (template.kind === 'news') {
      for (const part of copy.parts) part.layout = 'news_card';
      copy.layout_settings.news_card = { placement: { picture: area(54, 456, 972, 546) }, corners: { picture: 0 }, safe_zones: { title: area(54, 264, 972, 170), captions: area(60, 1110, 960, 300) } };
    }
  });
}
/** The red, as the three bytes of a colour written `#rrggbb`. */
const hexOf = (colour: string): number[] => [1, 3, 5].map((at) => parseInt(colour.slice(at, at + 2), 16));
const POST: RecipeTemplate = { kind: 'post', dark: false, name: 'Sam Rivera', handle: 'samrivera' };

test('Two at a time is what Podcast Punch always drew: the same pictures as mode word with two words', () => {
  const old = changed(fixture('podcast'), (copy) => (copy.recipe = { name: 'x', captions: { mode: 'word', words: 2 } }));
  const now = changed(fixture('podcast'), (copy) => (copy.recipe = { name: 'x', captions: { anim: 'twoatatime', place: 'below' } }));
  const [a, b] = [createScene(old, styles), createScene(now, styles)];
  assert.deepEqual(a.shown, b.shown);
  assert.deepEqual(a.changes(), b.changes());
  assert.ok(a.shown.some((shown) => shown.kind === 'caption' && shown.words.length === 2));
  // One by one stays one word.
  const one = changed(fixture('podcast'), (copy) => (copy.recipe = { name: 'x', captions: { anim: 'onebyone' } }));
  assert.ok(createScene(one, styles).shown.filter((shown) => shown.kind === 'caption').every((shown) => shown.words.length === 1));
});

test('no captions: nothing is drawn for the words, and the headline stays', () => {
  const clip = changed(fixture('podcast'), (copy) => (copy.recipe = { name: 'x', captions: { off: true } }));
  const shown = createScene(clip, styles).shown;
  assert.equal(shown.filter((one) => one.kind === 'caption').length, 0);
  assert.equal(shown.filter((one) => one.kind === 'title').length, 1);
  const off = changed(clip, (copy) => (copy.recipe = { name: 'x', captions: { off: true }, title: { mode: 'off' } }));
  assert.equal(createScene(off, styles).shown.length, 0);
});

test('a card is the whole frame but for a hole where the picture is; the captions sit below it and never touch it', () => {
  const clip = carded(POST);
  const scene = createScene(clip, styles);
  const { ctx } = canvas();
  const caption = scene.shown.find((one) => one.kind === 'caption')!;
  scene.draw(ctx, caption.start + 0.05);
  const { data } = ctx.getImageData(0, 0, 1080, 1920);
  const alpha = (x: number, y: number) => data[(y * 1080 + x) * 4 + 3]!;
  // Opaque page and card round the window, clear in the middle of it (the video shows through), and not at its rounded corner.
  assert.equal(alpha(10, 10), 255);
  assert.equal(alpha(540, 700), 0);
  assert.equal(alpha(540, 467), 0);
  assert.equal(alpha(98, 466), 255, 'the corner of the window is rounded');
  assert.equal(alpha(540, 1900), 255);
  // The captions are in the room under the card, and the title is not drawn a second time.
  assert.ok(caption.zone.y >= 1130);
  assert.ok(scene.shown.filter((one) => one.kind === 'title').every((one) => one.zone.y === 204), 'the only title is the card\'s own');
});

test('the window of a card is as round as the layout wrote it', () => {
  const alphaAtCorner = (radius: number) => {
    const clip = changed(carded(POST), (copy) => (copy.layout_settings.post_card!.corners = { picture: radius }));
    const scene = createScene(clip, styles);
    const { ctx } = canvas();
    scene.draw(ctx, scene.shown.find((one) => one.kind === 'caption')!.start + 0.05);
    return ctx.getImageData(98 + 4, 466 + 4, 1, 1).data[3]!;
  };
  // Square, the corner pixel is in the hole; rounder, it is on the page.
  assert.equal(alphaAtCorner(0), 0);
  assert.equal(alphaAtCorner(60), 255);
});

test('a card without a card layout is refused in plain words', () => {
  const clip = changed(carded(POST), (copy) => copy.parts.forEach((part) => (part.layout = 'speaker_focus')));
  assert.throws(() => createScene(clip, styles).draw(canvas().ctx, 1), /no room planned for it/);
});

test('the captions read on every card page at every caption look', () => {
  for (const template of [POST, { ...POST, dark: true }, { kind: 'news' } as RecipeTemplate]) {
    for (const look of ['bold', 'box', 'serif', 'plain', 'minimal', 'neon_phrase']) {
      const clip = changed(carded(template), (copy) => (copy.captions.style = look));
      const scene = createScene(clip, styles);
      const { ctx } = canvas();
      const caption = scene.shown.find((one) => one.kind === 'caption')!;
      scene.draw(ctx, caption.start + 0.15);
      const { data } = ctx.getImageData(caption.zone.x, caption.zone.y, caption.zone.width, caption.zone.height);
      // The page colour is the most common one in the captions' room; the ink must be well away from it somewhere.
      const page = [data[0]!, data[1]!, data[2]!];
      let far = 0;
      for (let i = 0; i < data.length; i += 4) if (data[i + 3]! > 200 && Math.abs(data[i]! - page[0]!) + Math.abs(data[i + 1]! - page[1]!) + Math.abs(data[i + 2]! - page[2]!) > 200) far++;
      assert.ok(far > 200, `${template.kind} ${look}: the words stand out from the page (${far})`);
      // And the captions' room is clear of the card.
      assert.ok(caption.zone.y >= 1100);
    }
  }
});

test('the news ticker is drawn apart: the card is the same picture at every frame, and the strip under it moves a whole step each frame', () => {
  const news = createScene(carded({ kind: 'news' }, { captions: { off: true } }), styles);
  // One picture for the whole card (the ticker was a different picture at each frame before: over a thousand for a clip).
  assert.equal(news.keyAt(1), news.keyAt(1 + 1 / 30));
  assert.ok(news.changes().length < news.duration, `${news.changes().length} pictures for ${news.duration} seconds`);
  const ticker = news.ticker!;
  const { surface, ctx } = canvas();
  const size = ticker.measure(ctx);
  const { width, period } = size;
  assert.ok(period > 100 && width >= period + 1080, `${width} wide for a text that repeats after ${period}`);
  // Whole pixels, the same step each frame, and round to the start when the text has gone by once.
  const at = (frame: number) => ticker.offset(frame / 30, period);
  assert.deepEqual([0, 1, 2, 3].map(at), [0, 6, 12, 18]);
  assert.ok(Number.isInteger(at(77)) && at(77) < period);
  assert.ok(at(Math.ceil((period / 6) * 3)) < period);
  // The card has a hole where the bar goes (the strip shows through it), and nothing else of the card moves.
  const bar = { y: ticker.y, height: ticker.height };
  assert.deepEqual(bar, { y: 1524, height: 66 });
  news.draw(ctx, 1);
  const { data } = ctx.getImageData(0, 0, 1080, 1920);
  const alpha = (x: number, y: number) => data[(y * 1080 + x) * 4 + 3]!;
  assert.equal(alpha(500, bar.y + 30), 0);
  assert.equal(alpha(500, bar.y - 4), 255);
  assert.equal(alpha(500, bar.y + bar.height + 4), 255);
  // The strip is the red bar with the title in white along it.
  const strip = createCanvas(width, ticker.height);
  const stripCtx = strip.getContext('2d') as unknown as Canvas2D & { getImageData(x: number, y: number, w: number, h: number): { data: Uint8ClampedArray } };
  ticker.draw(stripCtx, size);
  const pixels = stripCtx.getImageData(0, 0, width, ticker.height).data;
  assert.equal(pixels[3], 255);
  assert.deepEqual([...pixels.slice(0, 3)], hexOf(NEWS.red));
  let white = 0;
  for (let at = 0; at < pixels.length; at += 4) if (pixels[at] === 255 && pixels[at + 1] === 255 && pixels[at + 2] === 255) white++;
  assert.ok(white > 500, 'the text is in the strip');
  assert.ok(surface.width === 1080);
  // The other templates have none, and do not move.
  const post = createScene(carded(POST, { captions: { off: true } }), styles);
  assert.equal(post.ticker, undefined);
  assert.equal(post.keyAt(1), post.keyAt(2));
});

test('stickers go in the title zone, smaller when it cannot hold them, and carry only the person\'s own words', () => {
  for (const template of [{ kind: 'hook' }, { kind: 'poll', question: 'Do you agree with this?', a: 'Yes', b: 'No way' }, { kind: 'comment', text: 'Is this actually true?' }] as RecipeTemplate[]) {
    const clip = changed(fixture('podcast'), (copy) => {
      copy.recipe = { name: 'x', template, captions: { off: true } };
      copy.hook.lines = ['A long hook that has quite a few words in it to set'];
    });
    const scene = createScene(clip, styles);
    const { ctx } = canvas();
    scene.draw(ctx, 2);
    const box = inkBox(ctx)!;
    const zone = scene.shown.find((one) => one.kind === 'title')!.zone;
    assert.ok(box.y0 >= zone.y - 40 && box.y1 <= zone.y + zone.height + 40, `${template.kind} in its zone ${JSON.stringify([box, zone])}`);
  }
});

test('a sticker goes to the top of the frame when the layout says there is room there clear of the faces, and stays below the faces when it says none', () => {
  const sticker = (room: ReturnType<typeof area> | undefined) => {
    const clip = changed(fixture('podcast'), (copy) => {
      copy.recipe = { name: 'x', template: { kind: 'poll', question: 'Do you agree with this?', a: 'Yes', b: 'No way' }, captions: { off: true } };
      copy.layout_settings.speaker_focus!.safe_zones!.sticker = room;
    });
    const scene = createScene(clip, styles);
    const { ctx } = canvas();
    scene.draw(ctx, 2);
    return { box: inkBox(ctx)!, zone: scene.shown.find((one) => one.kind === 'title')!.zone };
  };
  const top = sticker(area(60, 140, 960, 520));
  assert.ok(top.box.y0 >= 140 - 40 && top.box.y1 <= 140 + 520 + 40, JSON.stringify(top.box));
  assert.deepEqual(top.zone, area(60, 140, 960, 520));
  const below = sticker(undefined);
  assert.ok(below.box.y0 >= 1189 - 40, JSON.stringify(below.box));
  // Too little room at the top: the sticker is made smaller to fit it, not pushed down over what is below.
  const small = sticker(area(60, 140, 960, 240));
  assert.ok(small.box.y1 <= 140 + 240 + 40 && small.box.y1 - small.box.y0 < top.box.y1 - top.box.y0, JSON.stringify([small.box, top.box]));
});

test('the avatar shows the first letters of the first and last word of the name', () => {
  assert.equal(initials('Sam Rivera'), 'SR');
  assert.equal(initials('sam'), 'S');
  assert.equal(initials('  Asha  Kumari  Rao '), 'AR');
  assert.equal(initials('@@'), '?');
});

test('a card sets its headline once: a later picture of the same card measures no text to fit it again', () => {
  const clip = carded({ kind: 'news' });
  const scene = createScene(clip, styles);
  const { ctx } = canvas();
  let measured = 0;
  const measure = ctx.measureText.bind(ctx);
  ctx.measureText = (text: string) => (measured++, measure(text));
  const counts: number[] = [];
  for (const t of [0.5, 1.5]) {
    measured = 0;
    scene.draw(ctx, t);
    counts.push(measured);
  }
  const [first, later] = counts as [number, number];
  // The headline's fit (a call for each word at each size tried) is not repeated.
  assert.ok(later < first, `${later} measurements for the second picture, ${first} for the first`);
});

test('a card is drawn with the measures its layout wrote into the clip file, and with the old numbers when the file has none', () => {
  const drawnBytes = (clip: ClipFile): Buffer => {
    const scene = createScene(clip, styles);
    const { ctx } = canvas();
    scene.draw(ctx, scene.shown.find((one) => one.kind === 'caption')!.start + 0.05);
    return Buffer.from(ctx.getImageData(0, 0, 1080, 1920).data.buffer);
  };
  const withMeasures = (clip: ClipFile, layout: 'post_card' | 'news_card', measures: Record<string, number>): ClipFile => changed(clip, (copy) => (copy.layout_settings[layout]!.measures = measures));
  const [post, news] = [carded(POST), carded({ kind: 'news' })];
  // What the layouts wrote when they were first written is what a file with none is drawn with: the same picture.
  const first = { pad: 44, gap: 28, avatar: 104, icons: 40, banner: 84, news_gap: 22, ticker: 66, safe_bottom: 330 };
  assert.ok(drawnBytes(post).equals(drawnBytes(withMeasures(post, 'post_card', first))));
  assert.ok(drawnBytes(news).equals(drawnBytes(withMeasures(news, 'news_card', first))));
  // Another number is drawn: a bigger avatar, a taller ticker (and the strip says so, sitting higher).
  assert.ok(!drawnBytes(post).equals(drawnBytes(withMeasures(post, 'post_card', { avatar: 120 }))));
  assert.ok(!drawnBytes(news).equals(drawnBytes(withMeasures(news, 'news_card', { ticker: 80 }))));
  const strip = (clip: ClipFile) => createScene(clip, styles).ticker!;
  assert.deepEqual([strip(news).y, strip(news).height], [1920 - 330 - 66, 66]);
  assert.deepEqual([strip(withMeasures(news, 'news_card', { ticker: 80, safe_bottom: 300 })).y, strip(withMeasures(news, 'news_card', { ticker: 80, safe_bottom: 300 })).height], [1920 - 300 - 80, 80]);
  // A number that is not one is ignored.
  assert.ok(drawnBytes(post).equals(drawnBytes(withMeasures(post, 'post_card', { avatar: Number.NaN }))));
});
