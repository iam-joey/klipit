import assert from 'node:assert/strict';
import { test } from 'node:test';
import { createScene, Problem } from '../src/index.ts';
import { canvas, changed, fixture, inkBox, styles } from './helpers.ts';

const names = styles.names();
const FRAME = 1 / 30;

/** The colour most of the opaque, light pixels of what is drawn are. */
function mainColour(ctx: ReturnType<typeof canvas>['ctx']): string {
  const { data } = ctx.getImageData(0, 0, 1080, 1920);
  const counts = new Map<string, number>();
  for (let i = 0; i < data.length; i += 4) {
    if (data[i + 3] === 255 && data[i]! + data[i + 1]! + data[i + 2]! > 200) {
      const key = [data[i], data[i + 1], data[i + 2]].join();
      counts.set(key, (counts.get(key) ?? 0) + 1);
    }
  }
  return [...counts.entries()].sort((a, b) => b[1] - a[1])[0]?.[0] ?? '';
}

test('a clip with no layouts planned is a plain problem, not a crash', () => {
  const clip = changed(fixture('podcast'), (copy) => {
    copy.layout_settings = {};
  });
  assert.throws(() => createScene(clip, styles), (error: unknown) => error instanceof Problem && error.code === 'no_layouts' && /safe zones/.test(error.message) && error.fix === 'Plan the layouts first.');
});

test('the clip file names the style, and one can be asked for instead', () => {
  const clip = fixture('podcast');
  assert.equal(createScene(clip, styles).style.name, 'speaker_colour');
  assert.equal(createScene(clip, styles, { style: 'glow' }).style.name, 'glow');
  assert.equal(createScene(clip, styles, { style: 'band_plain' }).style.name, 'plain');
  const old = changed(clip, (copy) => {
    copy.captions.style = 'house';
  });
  assert.throws(() => createScene(old, styles), /not a caption style/);
});

test('the hook title is on screen for its first seconds only, in the title zone', () => {
  for (const name of names) {
    const scene = createScene(fixture('podcast'), styles, { style: name });
    const titles = scene.shown.filter((shown) => shown.kind === 'title');
    assert.ok(titles.length >= 1, name);
    assert.ok(titles[0]!.start <= 0.2, `${name} starts at ${titles[0]!.start}`);
    assert.ok(Math.abs(titles.at(-1)!.end - 4) < 1 / 30, `${name} ends at ${titles.at(-1)!.end}`);
    assert.equal(scene.keyAt(4.2).includes('t0'), false);
  }
});

test("the title follows the layout of each part, so it is always in that layout's zone", () => {
  const clip = changed(fixture('podcast'), (copy) => {
    copy.parts = [copy.parts[0]!, { ...copy.parts[0]!, start: copy.parts[0]!.start + 2, layout: 'full_frame_on_blur' }];
    copy.layout_settings.full_frame_on_blur = { safe_zones: { title: { x: 60, y: 400, width: 960, height: 220 }, captions: { x: 60, y: 1300, width: 960, height: 300 } } };
  });
  const titles = createScene(clip, styles).shown.filter((shown) => shown.kind === 'title');
  assert.equal(titles.length, 2);
  assert.equal(titles[0]!.end, titles[1]!.start);
  assert.equal(titles[1]!.zone.y, 400);
  assert.notEqual(titles[0]!.zone.y, titles[1]!.zone.y);
});

test('what is drawn stays inside the safe zones, for every style, in both kinds of clip', async () => {
  const { ctx } = canvas();
  for (const clipName of ['podcast', 'gaming']) {
    for (const name of names) {
      const scene = createScene(fixture(clipName), styles, { style: name });
      for (const shown of scene.shown) {
        // the middle of the time it is on screen, once any pop and reveal is over
        const t = Math.min(shown.end - FRAME, shown.start + 0.5);
        if (scene.shown.some((other) => other !== shown && other.start <= t && t < other.end)) continue; // another thing is drawn with it
        scene.draw(ctx, t);
        const box = inkBox(ctx, 100);
        // The canvas gives a whole frame's memory back only once the loop lets go of the thread: without this it is tens of GB.
        await new Promise((done) => setImmediate(done));
        assert.ok(box, `${clipName} ${name} ${shown.text}`);
        const { x, y, width, height } = shown.zone;
        const inside = box.x0 >= x - 2 && box.x1 <= x + width + 2 && box.y0 >= y - 2 && box.y1 <= y + height + 2;
        assert.ok(inside, `${clipName}/${name} "${shown.text}" drew ${JSON.stringify(box)} outside ${JSON.stringify(shown.zone)}`);
      }
    }
  }
});

test('the pop: a group appears a little small, goes a little big, then settles', () => {
  const scene = createScene(fixture('podcast'), styles, { style: 'speaker_colour', fps: 30 });
  const first = scene.shown.find((shown) => shown.kind === 'caption')!;
  const scales = [0, 1, 2, 3].map((frame) => scene.keyAt(first.start + frame / 30).split(';').find((key) => key.startsWith('c'))!.split('|')[1]);
  assert.deepEqual(scales, ['0.86', '1.04', '1', '1']);
});

test('glow reveals a group word by word, each word coming in dim first', () => {
  const scene = createScene(fixture('podcast'), styles, { style: 'glow', fps: 30 });
  const group = scene.shown.find((shown) => shown.kind === 'caption' && shown.words.length >= 3)!;
  const states: string[] = [];
  for (let t = group.start; t < group.end - 1e-6; t += FRAME) states.push(scene.keyAt(t).split(';').find((key) => key.startsWith('c'))!.split('|')[2]!);
  assert.notEqual(states[0]![0], '0', 'the first word is there from the start');
  const filled = states.map((state) => [...state].filter((step) => step !== '0').length);
  assert.ok(filled.every((count, index) => index === 0 || count >= filled[index - 1]!), 'words only ever come in');
  assert.equal(filled.at(-1), group.words.length);
  assert.ok(states.some((state) => state.includes('1')), 'a word is dim for a moment as it comes in');
});

test('the changes tile the clip with no gaps, and the same picture is not listed twice in a row', () => {
  for (const clipName of ['podcast', 'gaming']) {
    const scene = createScene(fixture(clipName), styles);
    const changes = scene.changes();
    assert.equal(changes[0]!.start, 0);
    for (const [index, change] of changes.entries()) {
      if (index === 0) continue;
      assert.ok(Math.abs(change.start - changes[index - 1]!.end) < 1e-9);
      assert.notEqual(change.key, changes[index - 1]!.key);
    }
    assert.ok(Math.abs(changes.at(-1)!.end - scene.duration) < FRAME + 1e-9);
  }
});

test('speaker colours: left is white, right yellow, a single speaker all white', () => {
  const { ctx } = canvas();
  const draw = (scene: ReturnType<typeof createScene>) =>
    scene.shown
      .filter((shown) => shown.kind === 'caption' && shown.start > 5)
      .map((shown) => {
        scene.draw(ctx, shown.end - FRAME);
        return mainColour(ctx);
      });
  assert.deepEqual([...new Set(draw(createScene(fixture('podcast'), styles, { style: 'speaker_colour' })))].sort(), ['255,226,61', '255,255,255']);
  const single = changed(fixture('podcast'), (copy) => copy.parts.forEach((part) => delete part.speaker));
  assert.deepEqual([...new Set(draw(createScene(single, styles, { style: 'speaker_colour' })))], ['255,255,255']);
});

test('keywords: one word of a group in the keyword colour, and only when the group has one', () => {
  const { ctx } = canvas();
  const clip = fixture('gaming');
  const scene = createScene(clip, styles, { style: 'bold' });
  const yellowPixels = (shown: (typeof scene.shown)[number]) => {
    scene.draw(ctx, shown.end - FRAME);
    const { data } = ctx.getImageData(0, 0, 1080, 1920);
    let count = 0;
    for (let i = 0; i < data.length; i += 4) if (data[i + 3] === 255 && data[i] === 255 && data[i + 1] === 226 && data[i + 2] === 61) count++;
    return count;
  };
  const captions = scene.shown.filter((shown) => shown.kind === 'caption' && shown.start > 6);
  const has = (shown: (typeof captions)[number]) => clip.captions.keywords.some((keyword) => shown.text.toLowerCase().includes(keyword));
  assert.ok(yellowPixels(captions.find(has)!) > 300);
  assert.equal(yellowPixels(captions.find((shown) => !has(shown))!), 0);
});
