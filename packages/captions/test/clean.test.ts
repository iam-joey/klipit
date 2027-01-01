// The clean look of "Edit my video": one highlighted word on every line without anyone choosing it.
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
