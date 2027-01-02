// The hook's words at the start of a video, and the thumbnails.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { createCanvas } from '@napi-rs/canvas';
import * as block from '../src/block.ts';
import { createScene, drawThumbnail, THUMBNAILS, type Canvas2D, type ClipFile } from '../src/index.ts';
import { loadStyles, readClipFileAt, registerFonts, STYLES_DIR } from '../src/node.ts';
import { cropFor } from '../src/thumbnail.ts';

registerFonts();
const styles = loadStyles(STYLES_DIR);
const clip = readClipFileAt(new URL('./fixtures/podcast.json', import.meta.url).pathname);

test('the hook words are on the first seconds, and the title comes after them', () => {
  const plain = createScene(clip, styles);
  const title = plain.shown.find((one) => one.kind === 'title');
  const opened: ClipFile = { ...clip, hook_words: { text: 'Nobody tells you this', seconds: 2 } };
  const scene = createScene(opened, styles);
  const [hook, after] = scene.shown.filter((one) => one.kind === 'title').sort((a, b) => a.start - b.start);
  assert.equal(hook!.start, 0);
  assert.ok(Math.abs(hook!.end - 2) < 0.05);
  assert.deepEqual(hook!.words, ['Nobody', 'tells', 'you', 'this']);
  if (title) assert.ok(after!.start >= hook!.end - 1e-6);
  // It draws something.
  const drawn = createCanvas(1080, 1920).getContext('2d');
  scene.draw(drawn, 0.5);
  assert.ok(drawn.getImageData(0, 0, 1080, 1920).data.some((value, at) => at % 4 === 3 && value > 0));
});

test('a thumbnail is cut round the face, in both sizes, with its words low on it', () => {
  const picture = createCanvas(1920, 1080);
  const paint = picture.getContext('2d');
  paint.fillStyle = '#208040';
  paint.fillRect(0, 0, 1920, 1080);
  for (const shape of ['16:9', '9:16'] as const) {
    const { width, height } = THUMBNAILS[shape];
    const crop = cropFor(shape, 1920, 1080, { across: 0.9, top: 0.2 });
    assert.ok(crop.x >= 0 && crop.x + crop.width <= 1920 && crop.y + crop.height <= 1080);
    assert.ok(Math.abs(crop.width / crop.height - width / height) < 1e-6);
    const canvas = createCanvas(width, height);
    const ctx = canvas.getContext('2d');
    drawThumbnail(ctx, { shape, picture, width: 1920, height: 1080, words: 'stop doing this', accent: '#ff0000' });
    const data = ctx.getImageData(0, Math.floor(height / 2), width, Math.floor(height / 2)).data;
    let [white, red] = [0, 0];
    for (let at = 0; at < data.length; at += 4) {
      if (data[at]! > 240 && data[at + 1]! > 240 && data[at + 2]! > 240) white++;
      if (data[at]! > 240 && data[at + 1]! < 20 && data[at + 2]! < 20) red++;
    }
    assert.ok(white > 100 && red > 100, `${shape}: ${white} ${red}`);
  }
});

const words = (text: string) => text.split(' ').map((word) => ({ text: word, font: 'Inter Bold', size: 60, colour: '#fff', glows: false }));
const look = { outline: null, shadow: null, box: null, glow: null, lineGap: 0 };

test('balanced lines leave no word by itself for want of room, and take no more lines', () => {
  const ctx = createCanvas(1080, 1920).getContext('2d') as unknown as Canvas2D;
  const line = words('SHOULD YOU START A VLOG CHANNEL?');
  ctx.font = '60px "Inter Bold"';
  // Room for all but the last word.
  const room = ctx.measureText('SHOULD YOU START A VLOG').width + 20;
  const lines = (balance: boolean) => block.layout(ctx, [line], { ...look, balance }, room).lines.map((one) => one.placed.length);
  assert.deepEqual(lines(false), [5, 1]);
  assert.deepEqual(lines(true), [3, 3]);
  // One that fits on a line stays on it.
  assert.equal(block.layout(ctx, [words('SHORT ONE')], { ...look, balance: true }, room).lines.length, 1);
});

test('the hook words stay where they are when a camera cut moves the face a little', () => {
  const opened: ClipFile = { ...clip, hook_words: { text: 'Nobody tells you this', seconds: 3 }, captions: { ...clip.captions, style: 'clean' }, recipe: { name: 'edit', title: { mode: 'off' }, captions: { place: 'chest' } }, motion_style: { look: 'clean', accent: '#ffe23d', fonts: 'bold' } };
  const first = opened.parts[0]!;
  const face = (y: number) => [{ x: 300, y, width: 400, height: 500 }];
  const cut = (second: number): ClipFile => ({ ...opened, parts: [{ ...first, faces: face(400) }, { ...first, start: first.start + 1.5, faces: face(second) }] });
  const places = (one: ClipFile) => createScene(one, styles).shown.filter((item) => item.kind === 'title').map((item) => item.zone.y);
  const near = places(cut(420));
  assert.equal(near.length, 2);
  assert.equal(near[0], near[1]);
  const far = places(cut(600));
  assert.notEqual(far[0], far[1]);
});
