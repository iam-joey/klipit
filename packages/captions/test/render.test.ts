import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { existsSync, mkdtempSync, readFileSync } from 'node:fs';
import { tmpdir, availableParallelism, loadavg } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
import { createCanvas, loadImage } from '@napi-rs/canvas';
import { renderClip, type Rendered } from '../src/node.ts';
import { changed, fixture, root, styles } from './helpers.ts';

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

test('a news card is a handful of pictures and one strip for the ticker, not a picture for each frame', async () => {
  const out = folder();
  const clip = changed(fixture('podcast'), (copy) => {
    copy.recipe = { name: 'x', template: { kind: 'news' }, captions: { off: true } };
    for (const part of copy.parts) part.layout = 'news_card';
    copy.layout_settings.news_card = { placement: { picture: { x: 54, y: 456, width: 972, height: 546 } }, corners: { picture: 0 }, safe_zones: { title: { x: 54, y: 264, width: 972, height: 170 }, captions: { x: 60, y: 1110, width: 960, height: 300 } } };
  });
  const rendered = await renderClip(clip, styles, out);
  assert.ok(rendered.images < 20, `${rendered.images} pictures for ${rendered.duration} seconds`);
  const ticker = rendered.ticker!;
  assert.deepEqual([ticker.file, ticker.y, ticker.height, ticker.speed, ticker.fps], ['ticker.png', 1524, 66, 180, 30]);
  const strip = await loadImage(join(out, ticker.file));
  assert.equal(strip.height, 66);
  assert.ok(strip.width >= ticker.period + 1080 && strip.width < ticker.period + 1082, `${strip.width} wide, the text repeats after ${ticker.period}`);
  assert.deepEqual(JSON.parse(readFileSync(join(out, 'list.json'), 'utf8')).ticker, ticker);
  // Drawn small, the strip is small too and says its sizes at the usual width.
  const small = folder();
  const half = await renderClip(clip, styles, small, { scale: 0.5 });
  assert.deepEqual(half.ticker, ticker);
  const little = await loadImage(join(small, ticker.file));
  assert.ok(Math.abs(little.width * 2 - strip.width) <= 2 && little.height === 33);
  // A clip with no ticker has none.
  assert.equal((await renderClip(fixture('podcast'), styles, folder())).ticker, undefined);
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

test('a 4K picture is the same pictures at the same times, drawn at twice the size and not scaled up afterwards', async () => {
  const [usual, big] = [folder(), folder()];
  const clip = fixture('gaming');
  const whole = await renderClip(clip, styles, usual);
  const double = await renderClip(clip, styles, big, { scale: 2 });
  assert.deepEqual([double.width, double.height], [2160, 3840]);
  assert.deepEqual(double.frames, whole.frames, 'the same files at the same times');
  const shown = double.frames.find((frame) => frame.file !== 'blank.png')!.file;
  const [a, b] = [await loadImage(join(usual, shown)), await loadImage(join(big, shown))];
  assert.deepEqual([b.width, b.height], [2160, 3840]);
  // Drawn at the bigger size the text has more detail than the small one enlarged: the ink covers the same box, and has finer edges.
  const read = (image: typeof a) => {
    const surface = createCanvas(image.width, image.height);
    const ctx = surface.getContext('2d');
    ctx.drawImage(image, 0, 0);
    return ctx.getImageData(0, 0, image.width, image.height).data;
  };
  const box = (data: Uint8ClampedArray, width: number, scale: number) => {
    let [x0, y0, x1, y1] = [Infinity, Infinity, -1, -1];
    for (let i = 3; i < data.length; i += 4) {
      if (data[i]! < 128) continue;
      const [x, y] = [((i - 3) / 4) % width, Math.floor((i - 3) / 4 / width)];
      [x0, y0, x1, y1] = [Math.min(x0, x), Math.min(y0, y), Math.max(x1, x), Math.max(y1, y)];
    }
    return [x0, y0, x1, y1].map((value) => value / scale);
  };
  const [small, large] = [box(read(a), 1080, 1), box(read(b), 2160, 2)];
  for (const [index, value] of small.entries()) assert.ok(Math.abs(value - large[index]!) < 3, `${small} against ${large}`);
});

test('the caption pictures of a 40 second clip are made in a few seconds', async () => {
  const clip = fixture('gaming');
  const seconds = clip.kept.reduce((sum, span) => sum + span.end - span.start, 0);
  assert.ok(seconds > 38 && seconds < 45, `${seconds} s`);
  const [started, used] = [performance.now(), process.cpuUsage()];
  const rendered = await renderClip(clip, styles, folder());
  const took = (performance.now() - started) / 1000;
  const spent = process.cpuUsage(used);
  const cpu = (spent.user + spent.system) / 1e6;
  console.log(`# ${seconds.toFixed(1)} s clip: ${rendered.frames.filter((frame) => frame.file !== 'blank.png').length} pictures in ${took.toFixed(2)} s, ${cpu.toFixed(1)} s of processor`);
  // The work itself, whatever else the machine is doing: about 12 s of processor time over all its threads, so twice that is real slowness.
  assert.ok(cpu < 25, `took ${cpu} s of processor time`);
  // The time on the clock says something only when there are processors free: it would fail a busy machine, not slow code.
  if (loadavg()[0]! < availableParallelism()) assert.ok(took < 8, `took ${took} s`);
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
