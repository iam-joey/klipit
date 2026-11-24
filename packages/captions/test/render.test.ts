import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { existsSync, mkdtempSync, readFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
import { createCanvas, loadImage } from '@napi-rs/canvas';
import { renderClip, type Rendered } from '../src/node.ts';
import { fixture, root, styles } from './helpers.ts';

const folder = () => mkdtempSync(join(tmpdir(), 'captions-render-'));

test('a PNG for each change of the text, and a list of when each is on screen', async () => {
  const out = folder();
  const clip = fixture('podcast');
  const rendered = await renderClip(clip, styles, out);
  const list: Rendered = JSON.parse(readFileSync(join(out, 'list.json'), 'utf8'));
  assert.deepEqual(list, JSON.parse(JSON.stringify(rendered)));
  assert.equal(list.clip, clip.id);
  assert.equal(list.fps, 30);
  assert.equal(list.frames[0]!.start, 0);
  assert.ok(Math.abs(list.frames.at(-1)!.end - list.duration) < 1 / 30 + 1e-9);
  for (const [index, frame] of list.frames.entries()) {
    assert.ok(frame.end > frame.start);
    if (index > 0) assert.ok(Math.abs(frame.start - list.frames[index - 1]!.end) < 1e-9, 'no gaps');
    assert.ok(existsSync(join(out, frame.file)), frame.file);
  }
  const blank = list.frames.find((frame) => frame.file === 'blank.png');
  assert.ok(blank, 'nothing on screen has a transparent picture too');
  const picture = await loadImage(join(out, list.frames.find((frame) => frame.file !== 'blank.png')!.file));
  assert.deepEqual([picture.width, picture.height], [1080, 1920]);
});

test('the pictures are transparent where there is no text', async () => {
  const out = folder();
  const rendered = await renderClip(fixture('gaming'), styles, out, { style: 'bold' });
  const image = await loadImage(join(out, rendered.frames.find((frame) => frame.file !== 'blank.png')!.file));
  const surface = createCanvas(1080, 1920);
  const ctx = surface.getContext('2d');
  ctx.drawImage(image, 0, 0);
  const { data } = ctx.getImageData(0, 0, 1080, 1920);
  let opaque = 0;
  for (let i = 3; i < data.length; i += 4) if (data[i]! > 0) opaque++;
  assert.ok(opaque > 1000 && opaque < 1080 * 1920 * 0.2, `${opaque} pixels drawn`);
  assert.equal(data[3], 0, 'the corner is clear');
});

test('a smaller picture is the same pictures at the same times, drawn small and not shrunk afterwards', async () => {
  const [big, small] = [folder(), folder()];
  const clip = fixture('gaming');
  const whole = await renderClip(clip, styles, big);
  const half = await renderClip(clip, styles, small, { scale: 0.5 });
  assert.deepEqual([half.width, half.height], [540, 960]);
  assert.deepEqual(half.frames, whole.frames, 'the same files at the same times');
  const shown = half.frames.find((frame) => frame.file !== 'blank.png')!.file;
  const [a, b] = [await loadImage(join(big, shown)), await loadImage(join(small, shown))];
  assert.deepEqual([b.width, b.height], [540, 960]);
  // The text sits in the same place: its ink, scaled up, covers the same box to within a few pixels.
  const ink = (image: typeof a, scale: number) => {
    const surface = createCanvas(image.width, image.height);
    const ctx = surface.getContext('2d');
    ctx.drawImage(image, 0, 0);
    const { data } = ctx.getImageData(0, 0, image.width, image.height);
    let [x0, y0, x1, y1] = [Infinity, Infinity, -1, -1];
    for (let i = 0; i < data.length; i += 4) {
      if (data[i + 3]! < 128) continue;
      const [x, y] = [(i / 4) % image.width, Math.floor(i / 4 / image.width)];
      [x0, y0, x1, y1] = [Math.min(x0, x), Math.min(y0, y), Math.max(x1, x), Math.max(y1, y)];
    }
    return [x0, y0, x1, y1].map((value) => value / scale);
  };
  const [full, quick] = [ink(a, 1), ink(b, 0.5)];
  for (const [index, value] of full.entries()) assert.ok(Math.abs(value - quick[index]!) < 6, `${full} against ${quick}`);
});

test('the caption pictures of a 40 second clip are made in a few seconds', async () => {
  const clip = fixture('gaming');
  const seconds = clip.kept.reduce((sum, span) => sum + span.end - span.start, 0);
  assert.ok(seconds > 38 && seconds < 45, `${seconds} s`);
  const started = performance.now();
  const rendered = await renderClip(clip, styles, folder());
  const took = (performance.now() - started) / 1000;
  console.log(`# ${seconds.toFixed(1)} s clip: ${rendered.frames.filter((frame) => frame.file !== 'blank.png').length} pictures in ${took.toFixed(2)} s`);
  assert.ok(took < 8, `took ${took} s`);
});

test('the program prints one line about each clip, and a problem as JSON on stderr when it cannot', () => {
  const out = folder();
  const run = (...args: string[]) => spawnSync('node', [join(root, 'src/cli.ts'), ...args], { encoding: 'utf8' });
  const good = run('--out', out, join(root, 'test/fixtures/gaming.json'));
  assert.equal(good.status, 0, good.stderr);
  const line = JSON.parse(good.stdout.trim());
  assert.equal(line.style, 'bold');
  assert.ok(line.images > 50 && line.changes > line.images && existsSync(join(line.folder, 'list.json')));

  const bad = run('--out', out, '--style', 'house', join(root, 'test/fixtures/gaming.json'));
  assert.equal(bad.status, 1);
  const problem = JSON.parse(bad.stderr.trim().split('\n').at(-1)!);
  assert.equal(problem.code, 'bad_input');
  assert.match(problem.fix, /speaker_colour/);

  const missing = run('--out', out, '/no/such/clip.json');
  // The problem is the last line; the lines before it say where it failed, for the app's log.
  assert.equal(JSON.parse(missing.stderr.trim().split('\n').at(-1)!).code, 'bad_file');
});
