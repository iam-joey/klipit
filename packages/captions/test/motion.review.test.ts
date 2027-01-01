// SECURITY-REVIEW-motion.md. Each test states what must hold; it fails until fixed.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { createScene, MOTION_KINDS, type Motion, type Rect } from '../src/index.ts';
import { loadStickers } from '../src/node.ts';
import { canvas, changed, fixture, styles } from './helpers.ts';
import type { ClipFile } from '../src/index.ts';

const art = await loadStickers(['fire']);
const apart = (a: Rect, b: Rect) => a.x + a.width <= b.x || b.x + b.width <= a.x || a.y + a.height <= b.y || b.y + b.height <= a.y;
const FILLED: Record<Motion['kind'], Partial<Motion>> = {
  side_text: { text: 'Keyword', sub: 'a small line under it' },
  count: { value: 99000, text: 'of lazy people' },
  gauge: { value: 88, text: 'Stress level' },
  quote: { text: 'What if the words you say were the timeline you edit on?' },
  pop: { emoji: 'fire' },
};
const moment = (kind: Motion['kind'], start: number) => ({ kind, start, end: start + 3, ...FILLED[kind] }) as Motion;

/** What is wrong with the moment of `clip`: captions it lies on, or a room too small to draw in. Nothing when it is left out. */
function faults(clip: ClipFile): string[] {
  const scene = createScene(clip, styles, { stickers: art });
  const drawn = scene.shown.find((item) => item.kind === 'motion');
  if (!drawn) return [];
  const box = drawn.box!;
  if (box.width < 100 || box.height < 60) return [`room of ${Math.round(box.width)}x${Math.round(box.height)}`];
  return scene.shown
    .filter((item) => item.kind === 'caption' && item.start < drawn.end && item.end > drawn.start && !apart(box, (item.box ?? item.zone)!))
    .slice(0, 1)
    .map((item) => `${JSON.stringify(box)} lies on captions at ${JSON.stringify(item.box ?? item.zone)}`);
}

// M1: the room is worked out for the part the moment starts in only.
test('a moment that runs on into another layout stays clear of the captions there', () => {
  const base = fixture('podcast');
  const other = fixture('hinglish');
  const layout = other.layout_settings.full_frame_on_dark!;
  const wrong = MOTION_KINDS.flatMap((kind) =>
    faults(changed(base, (clip) => {
      clip.layout_settings.full_frame_on_dark = { ...layout, safe_zones: { ...layout.safe_zones!, captions: { x: 60, y: 900, width: 960, height: 240 } } };
      clip.parts[2]!.layout = 'full_frame_on_dark';
      clip.parts[2]!.crop = other.parts[0]!.crop;
      clip.motion = [moment(kind, clip.parts[2]!.start - 1.5)];
    })).map((fault) => `${kind}: ${fault}`));
  assert.deepEqual(wrong, []);
});

// M2: with the captions "behind" the speaker the room is not the one the captions are drawn in.
for (const name of ['podcast', 'gaming']) {
  test(`with the captions behind the speaker a moment has room and stays clear of them (${name})`, () => {
    const base = fixture(name);
    const wrong = MOTION_KINDS.flatMap((kind) =>
      faults(changed(base, (clip) => {
        clip.recipe = { ...(clip.recipe ?? { name: 'x' }), captions: { ...clip.recipe?.captions, place: 'behind' } } as never;
        clip.motion = [moment(kind, clip.kept[0]!.start + 0.2)];
      })).map((fault) => `${kind}: ${fault}`));
    assert.deepEqual(wrong, []);
  });
}

// M2: a quote card or a count with no room darkens the whole video and shows nothing.
test('a moment with nowhere to be drawn does not darken the video', () => {
  const clip = changed(fixture('podcast'), (copy) => {
    copy.recipe = { name: 'x', captions: { place: 'behind' } } as never;
    copy.motion = [moment('quote', copy.kept[0]!.start + 0.2)];
  });
  const scene = createScene(clip, styles, { stickers: art });
  const drawn = scene.shown.find((item) => item.kind === 'motion');
  if (!drawn || drawn.box!.width >= 100) return;
  const { ctx } = canvas();
  scene.draw(ctx, drawn.start + 2.2);
  assert.equal(ctx.getImageData(100, 900, 1, 1).data[3], 0, 'the middle of the picture is darkened');
});
