// The clean look of "Edit my video": its highlighted words, its caption style and the band of its opening words.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { createCanvas } from '@napi-rs/canvas';
import { createScene, type ClipFile } from '../src/index.ts';
import { loadStyles, readClipFileAt, registerFonts, STYLES_DIR } from '../src/node.ts';

registerFonts();
const styles = loadStyles(STYLES_DIR);
const base = readClipFileAt(new URL('./fixtures/podcast.json', import.meta.url).pathname);
const plain: ClipFile = { ...base, recipe: { name: 'edit', title: { mode: 'off' } }, captions: { ...base.captions, style: 'bold', keywords: [] } };
const clean: ClipFile = { ...plain, motion_style: { look: 'clean', accent: '#ffe23d', fonts: 'bold' } };

/** Whether the keyword's yellow is drawn at `t`. */
function highlighted(clip: ClipFile, t: number): boolean {
  const ctx = createCanvas(1080, 1920).getContext('2d');
  createScene(clip, styles).draw(ctx, t);
  const { data } = ctx.getImageData(0, 0, 1080, 1920);
  let found = 0;
  for (let at = 0; at < data.length; at += 4) if (data[at + 3]! > 250 && data[at]! > 250 && Math.abs(data[at + 1]! - 0xe2) < 4 && Math.abs(data[at + 2]! - 0x3d) < 6) found++;
  return found > 200;
}

test('a clean video highlights a word on its lines; the same words in another video have none', () => {
  const captions = createScene(clean, styles).shown.filter((one) => one.kind === 'caption');
  assert.ok(captions.length > 2);
  const lit = captions.filter((one) => highlighted(clean, (one.start + one.end) / 2));
  assert.ok(lit.length >= captions.length / 2, `${lit.length} of ${captions.length}`);
  assert.ok(captions.every((one) => !highlighted(plain, (one.start + one.end) / 2)));
});

// The clean look's own caption style, as the app makes it: its words low in the middle of a picture that fills the frame.
const own: ClipFile = { ...clean, captions: { ...clean.captions, style: 'clean' }, recipe: { ...clean.recipe!, captions: { place: 'chest' } }, hook_words: { text: 'Nobody tells you this', seconds: 3 } };

/** The pixels of pure white at `t`: the line of a hollow word (the other words are a pale blue). */
function white(clip: ClipFile, t: number): number {
  const ctx = createCanvas(1080, 1920).getContext('2d');
  createScene({ ...clip, hook_words: undefined }, styles).draw(ctx, t);
  const { data } = ctx.getImageData(0, 0, 1080, 1920);
  let found = 0;
  for (let at = 0; at < data.length; at += 4) if (data[at + 3]! > 250 && data[at]! > 250 && data[at + 1]! > 250 && data[at + 2]! > 250) found++;
  return found;
}

test('the clean style outlines only the words chosen for the clip, and writes no full stops or commas', () => {
  const captions = createScene(own, styles).shown.filter((one) => one.kind === 'caption');
  assert.ok(captions.length > 2);
  assert.ok(captions.every((one) => one.words.every((word) => !/[.,;:]$/.test(word))));
  const first = captions[0]!;
  const t = (first.start + first.end) / 2;
  assert.ok(white(own, t) < 50);
  const chosen = { ...own, captions: { ...own.captions, keywords: [first.words[0]!.toLowerCase().replace(/[^\p{L}\p{N}']+/gu, '')] } };
  assert.ok(white(chosen, t) > 200);
});

test('the opening words are on a band across the whole frame, under the captions and clear of what Instagram writes', () => {
  const scene = createScene(own, styles);
  const band = scene.shown.find((one) => one.kind === 'title')!;
  const caption = scene.shown.find((one) => one.kind === 'caption')!;
  assert.deepEqual([band.zone.x, band.zone.width, band.start], [0, 1080, 0]);
  assert.ok(band.zone.y > caption.zone.y + caption.zone.height / 2 && band.zone.y + band.zone.height <= 0.84 * 1920, JSON.stringify(band.zone));
  const ctx = createCanvas(1080, 1920).getContext('2d');
  scene.draw(ctx, 1);
  const edge = ctx.getImageData(2, band.zone.y + 2, 1, 1).data;
  assert.ok(edge[3] === 255 && edge[2]! > 150 && edge[0]! < 60, [...edge].join(','));
});

test('"Edit my video" leaves no caption word by itself that its sentence can take within the style\'s limits', () => {
  const spoken: ClipFile = { ...base, captions: { ...base.captions, style: 'speaker_colour' } };
  const said = (one: ClipFile) => createScene(one, styles).shown.filter((item) => item.kind === 'caption').map((item) => item.words);
  const lone = (one: ClipFile) => said(one).filter((words) => words.length === 1).map((words) => words[0]);
  // The same words as clips have them: sentences that end with a word on its own.
  assert.ok(lone(spoken).includes('like.'));
  const ours = { ...spoken, recipe: { name: 'edit', tightened: true, title: { mode: 'off' as const } } };
  // The one left is "this" at a camera cut: with the words before it, "mediated condition, this", is over the 22 characters.
  assert.deepEqual(lone(ours), ['this']);
  assert.ok(lone(spoken).length > 1);
  for (const words of said(ours)) assert.ok(words.length <= 4 && words.join(' ').length <= 22, words.join(' '));
});
