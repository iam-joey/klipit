// The looks copied from the Hindi podcast reels: captions at the bottom of the picture and under the face, the small slanted glowing line with its last words
// bigger, and the plain headline (a small white line with one red word).
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { createScene, type ClipFile, type Place, type RecipeCaptions, type RecipeTitle } from '../src/index.ts';
import { TITLE_LOOKS } from '../src/animations.ts';
import { canvas, changed, fixture, inkBox, styles } from './helpers.ts';

const withRecipe = (clip: ClipFile, recipe: { captions?: RecipeCaptions; title?: RecipeTitle }, style?: string): ClipFile =>
  changed(clip, (copy) => {
    copy.recipe = { name: 'studio', ...recipe };
    if (style) copy.captions.style = style;
  });

const zoneAt = (clip: ClipFile, place: Place) => createScene(withRecipe(clip, { captions: { place }, title: { mode: 'off' } }), styles).shown.find((one) => one.kind === 'caption')!.zone;

/** The podcast clip with its picture in a tall window in the middle of the frame, as the window frames plan it. */
const windowed = (): ClipFile =>
  changed(fixture('podcast'), (copy) => {
    const settings = copy.layout_settings.speaker_focus!;
    settings.placement = { picture: { x: 0, y: 285, width: 1080, height: 1350 } };
    settings.safe_zones = { title: { x: 60, y: 60, width: 960, height: 201 }, captions: { x: 60, y: 1311, width: 960, height: 300 } };
    for (const part of copy.parts) part.faces = [{ x: 380, y: 520, width: 320, height: 420 }];
  });

test('captions at the bottom of the picture sit just inside its bottom edge, lower than captions over it', () => {
  const clip = windowed();
  const [low, over] = [zoneAt(clip, 'low'), zoneAt(clip, 'over')];
  assert.ok(low.y + low.height > 1311 + 300 - 20 && low.y + low.height <= 1311 + 300, `no lower than the room the layout planned: ${JSON.stringify(low)}`);
  assert.ok(low.height <= 130 && low.y > over.y, JSON.stringify(low));
  assert.ok(low.y + low.height <= 285 + 1350, 'inside the window');
});

test('captions under the face sit a little below the middle, and go under a face they would touch', () => {
  const clip = windowed();
  const chest = zoneAt(clip, 'chest');
  assert.equal(chest.y + chest.height / 2, 285 + 0.62 * 1350);
  const big = changed(clip, (copy) => {
    for (const part of copy.parts) part.faces = [{ x: 300, y: 500, width: 480, height: 640 }];
  });
  const under = zoneAt(big, 'chest');
  assert.ok(under.y >= 500 + 640, JSON.stringify(under));
});

test('the slanted glow look puts the last words of a group on a bigger line of their own, and leans', () => {
  const { caption } = styles.get('glow_slant');
  assert.ok(caption.tail && caption.tail.size > caption.size * 1.5 && caption.slant! > 0 && caption.glow?.colour);
  const clip = withRecipe(windowed(), { captions: { anim: 'buildup', place: 'over' }, title: { mode: 'off' } }, 'glow_slant');
  const scene = createScene(clip, styles, { fps: 30 });
  const group = scene.shown.find((one) => one.kind === 'caption' && one.words.length >= 4)!;
  const { ctx } = canvas();
  // Before its last words are said only the small line is there; once they are, the block is taller by the big line.
  scene.draw(ctx, group.start + 0.01);
  const first = inkBox(ctx, 200)!;
  scene.draw(ctx, group.end - 0.02);
  const whole = inkBox(ctx, 200)!;
  assert.ok(first.y1 - first.y0 < 60, `the small line alone: ${JSON.stringify(first)}`);
  assert.ok(whole.y1 - whole.y0 > (first.y1 - first.y0) + 40, `with the big line: ${JSON.stringify(whole)}`);
  // It is all over the picture, in its lower part.
  assert.ok(whole.y0 > 285 + 1350 / 2 && whole.y1 <= 285 + 1350, JSON.stringify(whole));
});

test('the plain headline is a small white line with one red word, whatever the caption style, and the usual bar is as it was', () => {
  const clip = windowed();
  const usual = createScene(withRecipe(clip, { title: { mode: 'bar' } }, 'bold'), styles);
  const plain = createScene(withRecipe(clip, { title: { mode: 'bar', look: 'plain' } }, 'bold'), styles);
  const titles = (scene: ReturnType<typeof createScene>) => scene.shown.filter((one) => one.kind === 'title');
  // Both are on screen for the whole clip (a piece for each part of it), in the room above the window.
  for (const scene of [usual, plain]) assert.deepEqual([titles(scene)[0]!.start, titles(scene).at(-1)!.end, titles(scene)[0]!.zone.y], [0, scene.duration, 60]);
  const colours = (scene: ReturnType<typeof createScene>) => {
    const { ctx } = canvas();
    scene.draw(ctx, 1);
    const { data } = ctx.getImageData(0, 60, 1080, 201);
    let [white, red, yellow] = [0, 0, 0];
    for (let at = 0; at < data.length; at += 4) {
      if (data[at + 3]! < 250) continue;
      const [r, g, b] = [data[at]!, data[at + 1]!, data[at + 2]!];
      if (r > 240 && g > 240 && b > 240) white++;
      else if (r > 230 && g < 80 && b < 80) red++;
      else if (r > 230 && g > 200 && b < 120) yellow++;
    }
    return { white, red, yellow };
  };
  const [box, line] = [colours(usual), colours(plain)];
  assert.ok(box.yellow > 5000, `the yellow box of Bold Caps: ${JSON.stringify(box)}`);
  assert.ok(line.yellow === 0 && line.white > 1000 && line.red > 100, `white with a red word: ${JSON.stringify(line)}`);
  const { plain: small, plain_caps: caps } = TITLE_LOOKS;
  assert.ok(caps.style.case === 'upper' && caps.style.size < small.style.size && small.lines === 2 && small.short);
  // A look that is not one is a plain problem that names the ones there are.
  assert.throws(() => createScene(withRecipe(clip, { title: { mode: 'bar', look: 'fancy' as 'plain' } }, 'bold'), styles), (error: unknown) => error instanceof Error && /not a look for the title/.test(error.message) && /plain, plain_caps/.test((error as { fix?: string }).fix ?? ''));
});

test('the plain headline is the short title of the clip on one line, and the full title on at most two lines when the clip has none', () => {
  const lines = (clip: ClipFile) => {
    const scene = createScene(withRecipe(clip, { title: { mode: 'bar', look: 'plain' } }, 'bold'), styles);
    const { ctx } = canvas();
    scene.draw(ctx, 1);
    const { data } = ctx.getImageData(0, 60, 1080, 201);
    // Rows of the headline's room that have ink, as runs: one run for each line of text.
    let [runs, inside] = [0, false];
    for (let y = 0; y < 201; y++) {
      let ink = false;
      for (let x = 0; x < 1080 && !ink; x++) ink = data[(y * 1080 + x) * 4 + 3]! > 200;
      if (ink && !inside) runs++;
      inside = ink;
    }
    return { runs, words: scene.shown.find((one) => one.kind === 'title')!.words };
  };
  const long = changed(windowed(), (copy) => {
    copy.hook = { lines: ['Aadmi ne AI se ghar par banayi dawai aur uska kutta bilkul theek ho gaya'], highlight: [6] };
  });
  const full = lines(long);
  assert.equal(full.words.length, 15);
  assert.ok(full.runs <= 2, `the full title has ${full.runs} lines`);
  const short = lines(changed(long, (copy) => void (copy.hook.short = 'AI ne kutta bachaya')));
  assert.deepEqual(short.words, ['AI', 'ne', 'kutta', 'bachaya']);
  assert.equal(short.runs, 1);
  // The style's own bar keeps the full title, whatever the clip's short one is.
  const usual = createScene(withRecipe(changed(long, (copy) => void (copy.hook.short = 'AI ne kutta bachaya')), { title: { mode: 'bar' } }, 'bold'), styles);
  assert.equal(usual.shown.find((one) => one.kind === 'title')!.words.length, 15);
});

test('the yellow box title is 62 on a podcast clip and keeps 86 on the seam of a gaming clip', () => {
  const { title } = styles.get('bold');
  assert.deepEqual([title.size, title.sizeIn], [62, { facecam_above_gameplay: 86 }]);
  // The height of the box of a one-line title, drawn: it follows the size of the part's layout.
  const boxHeight = (name: string) => {
    const clip = changed(fixture(name), (copy) => {
      copy.hook = { lines: ['One line'], highlight: [] };
      copy.captions.style = 'bold';
    });
    const { ctx } = canvas();
    createScene(withRecipe(clip, { title: { mode: 'bar' }, captions: { off: true } }), styles).draw(ctx, 1);
    const box = inkBox(ctx, 250)!;
    return box.y1 - box.y0;
  };
  const [podcast, gaming] = [boxHeight('podcast'), boxHeight('gaming')];
  assert.ok(Math.abs(gaming / podcast - 86 / 62) < 0.12, `${podcast} and ${gaming}`);
});
