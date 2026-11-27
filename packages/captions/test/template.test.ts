// The Style Studio's templates (cards and stickers), no captions, and "two at a time".
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { createScene, type ClipFile, type RecipeTemplate } from '../src/index.ts';
import { initials } from '../src/template.ts';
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

test('the news ticker moves a whole step each frame and the other templates do not move', () => {
  const news = createScene(carded({ kind: 'news' }, { captions: { off: true } }), styles);
  const [a, b, c] = [news.keyAt(1), news.keyAt(1 + 1 / 30), news.keyAt(1 + 2 / 30)];
  assert.ok(a !== b && b !== c);
  const post = createScene(carded(POST, { captions: { off: true } }), styles);
  assert.equal(post.keyAt(1), post.keyAt(2));
  const { ctx } = canvas();
  news.draw(ctx, 1);
  const first = ctx.getImageData(0, 1530, 1080, 50).data.slice();
  news.draw(ctx, 1 + 1 / 30);
  const second = ctx.getImageData(0, 1530, 1080, 50).data;
  assert.notDeepEqual(first, second);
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
  // The ticker still measures its own text each time (two calls); the headline's fit (a call for each word at each size tried) is not repeated.
  assert.ok(later < first, `${later} measurements for the second picture, ${first} for the first`);
});
