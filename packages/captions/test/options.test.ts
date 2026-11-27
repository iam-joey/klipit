// The options a person picks beside the caption style: how the words come, where the captions sit, the headline's second line.
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { test } from 'node:test';
import { captionWords } from '../src/timeline.ts';
import { CANVAS, createScene, parseStyle, Problem, type ClipFile, type Animation, type Place, type RecipeCaptions, type RecipeTitle } from '../src/index.ts';
import { canvas, changed, fixture, inkBox, root, styles } from './helpers.ts';

const withRecipe = (clip: ClipFile, captions: RecipeCaptions = {}, title?: RecipeTitle): ClipFile =>
  changed(clip, (copy) => {
    copy.recipe = { name: 'studio', captions, ...(title ? { title } : {}) };
  });

/** The ink of one colour (a keyword's yellow, the lit word's) at a moment: where it is, or null. */
function yellow(clip: ClipFile, style: string, t: number): { x0: number; x1: number; y0: number; y1: number } | null {
  const { ctx } = canvas();
  createScene(clip, styles, { style }).draw(ctx, t);
  const { data } = ctx.getImageData(0, 0, CANVAS.width, CANVAS.height);
  let box: { x0: number; x1: number; y0: number; y1: number } | null = null;
  for (let y = 0; y < CANVAS.height; y++) {
    for (let x = 0; x < CANVAS.width; x++) {
      const i = (y * CANVAS.width + x) * 4;
      if (data[i]! < 235 || data[i + 1]! < 200 || data[i + 2]! > 110 || data[i + 3]! < 250) continue;
      box = box ? { x0: Math.min(box.x0, x), x1: Math.max(box.x1, x), y0: Math.min(box.y0, y), y1: Math.max(box.y1, y) } : { x0: x, x1: x, y0: y, y1: y };
    }
  }
  return box;
}

/** What is drawn at a moment, on a canvas. */
function canvasAt(clip: ClipFile, t: number, style = 'bold') {
  const { ctx } = canvas();
  createScene(clip, styles, { style }).draw(ctx, t);
  return ctx;
}

const captionsOf = (clip: ClipFile, recipe: RecipeCaptions, style?: string) => createScene(withRecipe(clip, recipe), styles, { style }).shown.filter((one) => one.kind === 'caption');

test('what is drawn when no option is picked is exactly what it was before the options came', () => {
  // Digests (made with the code before the options) of what is on screen and when, for every style that was there, on both clips.
  const before: Record<string, string> = JSON.parse(readFileSync(join(root, 'test/golden/default-digests.json'), 'utf8'));
  for (const [key, digest] of Object.entries(before)) {
    const [clip, style] = key.split('/') as [string, string];
    const scene = createScene(fixture(clip), styles, { style });
    assert.equal(createHash('sha1').update(JSON.stringify(scene.changes())).update(JSON.stringify(scene.shown)).digest('hex'), digest, key);
  }
});

test('placing the captions where the layout planned them is the same as not saying', () => {
  for (const clipName of ['podcast', 'gaming', 'hinglish']) {
    const clip = fixture(clipName);
    for (const style of ['bold', 'glow', 'one_word']) {
      const plain = createScene(clip, styles, { style });
      const said = createScene(withRecipe(clip, { place: 'below' }), styles, { style });
      assert.deepEqual(said.changes(), plain.changes());
      assert.deepEqual(said.shown, plain.shown);
    }
  }
});

test('an animation or a place that is not one is a plain problem naming the ones there are', () => {
  assert.throws(() => createScene(withRecipe(fixture('podcast'), { anim: 'wobble' as Animation }), styles), (error: unknown) => error instanceof Problem && error.code === 'bad_input' && /popline/.test(error.fix ?? ''));
  assert.throws(() => createScene(withRecipe(fixture('podcast'), { place: 'sideways' as Place }), styles), (error: unknown) => error instanceof Problem && error.code === 'bad_input' && /middle/.test(error.fix ?? ''));
});

for (const clipName of ['podcast', 'hinglish']) {
  test(`how many words each animation puts on screen at once, on the ${clipName} clip`, () => {
    const clip = fixture(clipName);
    const most = (anim: Animation) => Math.max(...captionsOf(clip, { anim }).map((one) => one.words.length));
    assert.equal(most('onebyone'), 1);
    assert.equal(most('popin'), 3);
    assert.equal(most('popline'), 3);
    assert.equal(most('highlight'), 3);
    assert.equal(most('buildup'), 6);
    assert.equal(most('fullline'), 6);
    // A longer line has room for its characters: bold holds 16 in a group of its own.
    assert.ok(captionsOf(clip, { anim: 'fullline' }).some((one) => one.text.length > 16));
    // An animation sets the words on screen itself, over what a preset said.
    assert.equal(Math.max(...captionsOf(clip, { anim: 'popline', mode: 'word', words: 1 }).map((one) => one.words.length)), 3);
  });

}

/** A group of `count` words (three) shown the way `anim` shows them, with when its first three words are said. */
function threeWords(clip: ClipFile, anim: Animation = 'popline', count = 3): { start: number; end: number; words: string[]; said: number[] } {
  const spoken = captionWords(clip);
  const group = captionsOf(clip, { anim }, 'bold').find((one) => one.words.length === count && one.start > 5)!;
  const first = spoken.findIndex((word) => word.start >= group.start - 0.001);
  const three = spoken.slice(first, first + 3);
  assert.deepEqual(three.map((word) => word.text.toUpperCase()), group.words.slice(0, 3).map((word) => word.toUpperCase()));
  return { start: group.start, end: group.end, words: group.words, said: three.map((word) => word.start) };
}

for (const clipName of ['podcast', 'hinglish']) {
  test(`which words are on screen as each is said: one by one, all at once, or lit, on the ${clipName} clip`, () => {
    const clip = fixture(clipName);
    // The keys of the moments just after each of the first three words of a group are said.
    const keys = (anim: Animation, count: number) => {
      const { said, end } = threeWords(clip, anim, count);
      return new Set(said.map((at) => createScene(withRecipe(clip, { anim }), styles, { style: 'bold' }).keyAt(Math.min(at + 0.1, end - 0.02))));
    };
    // Whole at once: nothing changes between the words (the pop is over by then).
    assert.equal(keys('popline', 3).size, 1);
    assert.equal(keys('fullline', 6).size, 1);
    // The others change with each word said.
    for (const [anim, count] of [['popin', 3], ['buildup', 6], ['highlight', 3]] as const) assert.equal(keys(anim, count).size, 3, `${anim} changes with each word`);
  });
}

test('popin and buildup hide the words not yet said, popline and fullline do not', () => {
  const clip = fixture('podcast');
  const { said, end } = threeWords(clip);
  const width = (anim: Animation, t: number) => {
    const box = inkBox(canvasAt(withRecipe(clip, { anim }), t))!;
    return box.x1 - box.x0;
  };
  const whole = width('popline', said[0]! + 0.3);
  assert.ok(width('popin', said[0]! + 0.1) < whole * 0.9, 'only the first word shows when the group starts');
  assert.ok(width('popin', said[1]! + 0.1) > width('popin', said[0]! + 0.1), 'and the second comes next');
  // (A word that pops keeps a little room to grow, so the line is a little wider than one that does not.)
  assert.ok(Math.abs(width('popin', end - 0.05) - whole) < whole * 0.08, 'all three are there by the end');
});

for (const clipName of ['podcast', 'hinglish']) {
  test(`highlight lights the word being said, moving along the line, on the ${clipName} clip`, () => {
    const clip = fixture(clipName);
    const lit = withRecipe(clip, { anim: 'highlight' });
    const { said } = threeWords(clip);
    const spots = said.map((at) => yellow(lit, 'bold', at + 0.1));
    assert.ok(spots.every(Boolean), 'a word is lit at each of the three');
    const centres = spots.map((box) => (box!.x0 + box!.x1) / 2);
    assert.ok(centres[0]! < centres[1]! && centres[1]! < centres[2]!, `the light moves along: ${centres.join(', ')}`);
    // One word is lit at a time: the light is as wide as a word, not as the line.
    const line = inkBox(canvasAt(lit, said[0]! + 0.1))!;
    for (const spot of spots) assert.ok(spot!.x1 - spot!.x0 < (line.x1 - line.x0) * 0.7);
  });
}

test('a keyword is coloured as before with the other animations, and gives way to the lit word with highlight', () => {
  // The hinglish clip says "bhaag" (a keyword) at the end of "dar gaya bechara yaar bhaag.".
  const clip = fixture('hinglish');
  const keyword = captionWords(clip).find((word) => word.text.toLowerCase().startsWith('bhaag'))!;
  const light = (anim: Animation, t: number) => yellow(withRecipe(clip, { anim }), 'bold', t);
  // Just before the keyword is said, its group is on screen with it in colour (popline, fullline)...
  const before = keyword.start - 0.1;
  const keyed = light('popline', before)!;
  assert.ok(keyed, 'a keyword is coloured with popline');
  assert.ok(light('fullline', before), 'and with fullline');
  assert.ok(light('buildup', keyword.start + 0.1), 'and with buildup once it is said');
  // ...but with highlight the word being said is the one lit, not the keyword before it is said.
  const mark = light('highlight', before)!;
  assert.ok(mark.x0 < keyed.x0, 'the lit word is left of the keyword');
});

test('a style with a box lights the spoken word on a box, and puts its keyword on one', () => {
  const clip = fixture('podcast');
  const lit = withRecipe(clip, { anim: 'highlight' });
  const group = createScene(lit, styles, { style: 'box' }).shown.find((one) => one.kind === 'caption' && one.start > 6 && one.words.length === 3)!;
  const { ctx } = canvas();
  createScene(lit, styles, { style: 'box' }).draw(ctx, group.start + 0.1);
  const { data } = ctx.getImageData(0, 0, CANVAS.width, CANVAS.height);
  let boxed = 0;
  for (let i = 0; i < data.length; i += 4) if (data[i]! > 240 && data[i + 1]! > 215 && data[i + 2]! < 90 && data[i + 3]! === 255) boxed++;
  assert.ok(boxed > 3000, `a filled yellow box (${boxed} pixels)`);
});

test('the lit word and the box keep their room: the words do not move when the light moves', () => {
  const clip = withRecipe(fixture('podcast'), { anim: 'highlight' });
  const group = createScene(clip, styles, { style: 'box' }).shown.find((one) => one.kind === 'caption' && one.start > 6 && one.words.length === 3)!;
  const inks = [0.1, 0.4, 0.7].map((share) => {
    const { ctx } = canvas();
    createScene(clip, styles, { style: 'box' }).draw(ctx, group.start + share * (group.end - group.start - 0.4));
    return inkBox(ctx)!;
  });
  // The block is the same width, and so in the same place, whichever word is lit.
  for (const ink of inks) assert.ok(Math.abs(ink.x0 - inks[0]!.x0) < 40, JSON.stringify(inks));
});

test('the captions sit where the layout planned them, over the picture, or in the middle of it', () => {
  // The hinglish clip: a picture 1080 x 608 from 576 down, captions planned from 1207 (under it), title at 332.
  const clip = fixture('hinglish');
  const zone = (place: Place) => captionsOf(clip, { place })[0]!.zone;
  const planned = clip.layout_settings.full_frame_on_dark!.safe_zones!.captions;
  assert.deepEqual(zone('below'), planned);
  const middle = zone('middle');
  assert.equal(middle.y + middle.height / 2, 576 + 608 / 2);
  assert.equal(middle.x, planned.x);
  assert.equal(middle.width, planned.width);
  const over = zone('over');
  assert.ok(over.y > 576 && over.y + over.height / 2 < 576 + 608, 'over the lower part of the picture');
  assert.ok(over.y + over.height <= planned.y + planned.height, 'no lower than planned');
});

test('moved captions keep clear of the room the title has', () => {
  // The podcast clip's picture fills the frame: 0.8 of it is where the title is.
  const clip = fixture('podcast');
  const zones = clip.layout_settings.speaker_focus!.safe_zones!;
  for (const place of ['over', 'middle'] as const) {
    const zone = captionsOf(clip, { place })[0]!.zone;
    const apart = zone.y >= zones.title.y + zones.title.height || zone.y + zone.height <= zones.title.y;
    assert.ok(apart, `${place}: ${JSON.stringify(zone)} against ${JSON.stringify(zones.title)}`);
    assert.ok(zone.y >= 0 && zone.y + zone.height <= CANVAS.height);
  }
  // With no title there is nothing to keep clear of.
  const bare = withRecipe(clip, { place: 'over' }, { mode: 'off' });
  const over = createScene(bare, styles).shown.find((one) => one.kind === 'caption')!.zone;
  assert.equal(over.y, Math.min(0.8 * 1920 - zones.captions.height / 2, zones.captions.y));
  // A clip whose layout does not say where its picture is keeps its planned captions.
  const unplaced = changed(clip, (copy) => {
    delete copy.layout_settings.speaker_focus!.placement;
    copy.recipe = { name: 'studio', captions: { place: 'middle' } };
  });
  assert.deepEqual(createScene(unplaced, styles).shown.find((one) => one.kind === 'caption')!.zone, zones.captions);
});

test('the headline can have a smaller second line', () => {
  const clip = changed(fixture('hinglish'), (copy) => {
    copy.hook = { lines: ['Short hook'], highlight: [] };
  });
  const rows = (title: RecipeTitle | undefined, style: string) => {
    const { data } = canvasAt(withRecipe(clip, {}, title), 1.5, style).getImageData(0, 0, CANVAS.width, 700);
    let first = 700;
    let last = 0;
    for (let y = 0; y < 700; y++) {
      for (let x = 0; x < CANVAS.width; x++) {
        if (data[(y * CANVAS.width + x) * 4 + 3]! <= 16) continue;
        first = Math.min(first, y);
        last = y;
      }
    }
    return { first, last };
  };
  for (const style of ['bold', 'serif', 'box']) {
    const plain = rows(undefined, style);
    const sub = rows({ mode: 'sub', text: 'From the full episode' }, style);
    // The title sits at the foot of its room: a line more goes above it, and the foot stays.
    assert.ok(sub.first < plain.first - 20, `${style}: ${JSON.stringify(sub)} against ${JSON.stringify(plain)}`);
    assert.ok(Math.abs(sub.last - plain.last) < 24, style);
  }
  const titles = (title: RecipeTitle) => createScene(withRecipe(clip, {}, title), styles).shown.filter((one) => one.kind === 'title').length;
  assert.equal(titles({ mode: 'sub', text: 'From the full episode' }), 1);
  assert.equal(titles({ mode: 'off' }), 0);
});

test('the serif style is an italic serif that carries the options', () => {
  const style = styles.get('serif');
  assert.match(style.caption.font, /Italic/);
  const clip = fixture('podcast');
  for (const anim of ['onebyone', 'popin', 'popline', 'buildup', 'highlight', 'fullline'] as const) {
    const { ctx } = canvas();
    const scene = createScene(withRecipe(clip, { anim }, { mode: 'sub', text: 'From the full episode' }), styles, { style: 'serif' });
    const group = scene.shown.find((one) => one.kind === 'caption' && one.start > 6)!;
    scene.draw(ctx, group.end - 0.1);
    assert.ok(inkBox(ctx), anim);
  }
});

test('a style file may say how it lights a word and how its second headline line looks, and is told when that is wrong', () => {
  const base = JSON.parse(readFileSync(join(root, 'styles/serif.json'), 'utf8'));
  const withIt = structuredClone(base);
  withIt.caption.highlight = { colour: '#ffe23d', ink: '#000000', box: { padX: 10, padY: 2, radius: 8 } };
  assert.equal(parseStyle(withIt, 'ok.json').caption.highlight?.box?.padX, 10);
  withIt.caption.highlight = { colour: '#ffe23d', ink: '#000000', box: null };
  assert.equal(parseStyle(withIt, 'ok.json').caption.highlight?.box, null);
  withIt.caption.highlight = { colour: 'yellow', ink: '#000000', box: null };
  assert.throws(() => parseStyle(withIt, 'bad.json'), /caption\.highlight\.colour/);
  const sub = structuredClone(base);
  sub.title.sub = { size: 3, colour: null };
  assert.throws(() => parseStyle(sub, 'bad.json'), /title\.sub\.size/);
  // Both may be left out (the styles people made before have neither).
  delete base.title.sub;
  assert.equal(parseStyle(base, 'old.json').title.sub, undefined);
});
