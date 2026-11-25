import assert from 'node:assert/strict';
import { mkdtempSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
import { createCanvas, loadImage } from '@napi-rs/canvas';
import { COVER, drawCover, keyWord, wrap } from '../src/cover.ts';
import './helpers.ts'; // registers the fonts

const folder = () => mkdtempSync(join(tmpdir(), 'captions-cover-'));
/** A flat grey picture the size of the cover's lower part, as the engine would hand over. */
function picture(dir: string): string {
  const canvas = createCanvas(1080, 1120);
  const ctx = canvas.getContext('2d');
  ctx.fillStyle = '#808080';
  ctx.fillRect(0, 0, 1080, 1120);
  const file = join(dir, 'picture.png');
  writeFileSync(file, canvas.toBuffer('image/png'));
  return file;
}

test('the key word is the longest content word: never a filler, a stop word or a contraction', () => {
  assert.equal(keyWord('WALKING LIKE YOU\'RE LATE WORKS AS WELL AS ZOLOFT'.split(' ')), 'WALKING');
  assert.equal(keyWord('EVERYONE ACTUALLY KNOWS: DISCIPLINE!'.split(' ')), 'DISCIPLINE');
  assert.equal(keyWord(['DON\'T']), 'DON\'T'.replace(/'/g, "'"), 'the last word when there is no other');
});

test('a hook is wrapped into at most three lines, as even as they can be, and a word wider than the room is refused', () => {
  const width = (text: string) => text.length * 10;
  const lines = wrap('ONE TWO THREE FOUR FIVE SIX SEVEN EIGHT'.split(' '), width, 140, 3)!;
  assert.ok(lines.length <= 3 && lines.every((line) => width(line.join(' ')) <= 140), JSON.stringify(lines));
  const spread = Math.max(...lines.map((line) => width(line.join(' ')))) - Math.min(...lines.map((line) => width(line.join(' '))));
  assert.ok(spread <= 70, `even lines: ${JSON.stringify(lines)}`);
  assert.equal(wrap('A B C D E F G H I J K L'.split(' '), width, 30, 3), null, 'does not fit in three lines');
  assert.equal(wrap(['WAYTOOLONGWORD'], width, 50, 3), null);
});

test('the cover is a 1080 x 1920 JPEG: black above the picture, the hook inside the profile grid crop, the key word yellow', async () => {
  const dir = folder();
  const out = join(dir, 'cover.jpg');
  const set = await drawCover({ picture: picture(dir), hook: "Walking like you're late works as well as Zoloft", out });
  assert.equal(set.accent, 'WALKING');
  assert.ok(set.lines.length <= 3);
  const cover = await loadImage(out);
  assert.deepEqual([cover.width, cover.height], [1080, 1920]);
  const canvas = createCanvas(1080, 1920);
  const ctx = canvas.getContext('2d');
  ctx.drawImage(cover, 0, 0);
  const { data } = ctx.getImageData(0, 0, 1080, 1920);
  const at = (x: number, y: number): [number, number, number] => [data[(y * 1080 + x) * 4]!, data[(y * 1080 + x) * 4 + 1]!, data[(y * 1080 + x) * 4 + 2]!];
  // The text is the only bright thing above the picture; it stays between the top of the grid crop and the picture.
  let [top, bottom, yellow] = [1920, 0, 0];
  for (let y = 0; y < COVER.pictureTop; y++) {
    for (let x = 0; x < 1080; x++) {
      const [r, g, b] = at(x, y);
      if (r + g + b > 600) {
        top = Math.min(top, y);
        bottom = Math.max(bottom, y);
      }
      if (r > 200 && g > 170 && b < 90) yellow++;
    }
  }
  assert.ok(top >= 300 && bottom <= 800, `text from ${top} to ${bottom}`);
  assert.ok(yellow > 2000, 'the key word is yellow');
  // The picture fades in from black at its top and shows grey below; the very top of the frame is black.
  assert.deepEqual(at(10, 10), [0, 0, 0]);
  const [r] = at(540, 1500);
  assert.ok(r > 100 && r < 160, `the picture shows at the middle: ${r}`);
  assert.ok(at(540, COVER.pictureTop + 5)[0]! < 20, 'faded at its top');
});

test('a long hook is made smaller until it fits in the three lines; a highlighted word of the clip is the one in yellow', async () => {
  const dir = folder();
  const hook = 'Nobody tells you how lonely starting a business really gets'; // a title is at most 70 characters
  const long = await drawCover({ picture: picture(dir), hook, accent: ['lonely'], out: join(dir, 'long.jpg') });
  const short = await drawCover({ picture: picture(dir), hook: 'Stop scrolling', out: join(dir, 'short.jpg') });
  assert.equal(long.accent, 'LONELY');
  assert.ok(long.lines.length <= 3 && long.size < short.size, `${long.size} vs ${short.size}`);
});

test('the comma beside the key word is white, not yellow', async () => {
  const dir = folder();
  const out = join(dir, 'comma.jpg');
  // The hook is that one word and its comma: the comma is the only white ink, after the yellow letters.
  const set = await drawCover({ picture: picture(dir), hook: 'Insecurities,', accent: ['insecurities'], out });
  assert.equal(set.accent, 'INSECURITIES');
  const cover = await loadImage(out);
  const canvas = createCanvas(1080, 1920);
  const ctx = canvas.getContext('2d');
  ctx.drawImage(cover, 0, 0);
  const { data } = ctx.getImageData(0, COVER.textTop, 1080, COVER.textBottom - COVER.textTop);
  let yellowRight = 0;
  let whiteRight = 0;
  for (let at = 0; at < data.length; at += 4) {
    const [r, g, b] = [data[at]!, data[at + 1]!, data[at + 2]!];
    const x = (at / 4) % 1080;
    if (r > 200 && g > 170 && b < 90) yellowRight = Math.max(yellowRight, x);
    if (r > 235 && g > 235 && b > 235 && x > yellowRight) whiteRight = Math.max(whiteRight, x);
  }
  assert.ok(whiteRight > yellowRight, 'white ink follows the last yellow ink on the line');
});
