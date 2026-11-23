// How close are our captions to the prototype's? Numbers and side-by-side pictures.
//
// Usage: node scripts/compare-prototype.mjs [clip.json] [out folder]
// Needs the prototype's own frames first: from prototype/, run
//   uv run python ../packages/captions/reference/prototype_frames.py <clip.json> <out folder>/prototype
// (this script does that itself when they are missing).
//
// For each style it compares, group by group: the words, when they are on screen, the size of the picture
// (the box around the ink), the main colour, and the title. Fonts are look-alikes, so sizes are compared as
// ratios of ours to the prototype's. The pictures put the prototype's block (left) beside ours (right).

import { execFileSync } from 'node:child_process';
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { createCanvas, loadImage } from '@napi-rs/canvas';
import { createScene, readClipFile } from '../src/index.ts';
import { loadStyles, registerFonts, STYLES_DIR } from '../src/node.ts';

const root = resolve(import.meta.dirname, '..');
const clipFile = resolve(process.argv[2] ?? join(root, 'test/fixtures/podcast.json'));
const out = resolve(process.argv[3] ?? join(root, 'reference/out'));
const FPS = 25; // the prototype's

const proto = join(out, 'prototype');
if (!existsSync(join(proto, 'glow', 'glow', 'groups.json'))) {
  execFileSync('uv', ['run', 'python', join(root, 'reference/prototype_frames.py'), clipFile, proto], { cwd: join(root, '../../prototype'), stdio: 'inherit' });
}
registerFonts();
const styles = loadStyles(STYLES_DIR);
const clip = readClipFile(JSON.parse(readFileSync(clipFile, 'utf8')));
const PROTOTYPE_STYLES = { speaker_colour: ['speaker_colour'], plain: ['band_plain'], bold: ['bold_keyword', 'gaming_bold'], minimal: ['minimal'], glow: ['glow'] };

const layer = createCanvas(1080, 1920);
const lctx = layer.getContext('2d');

/** The box around what is drawn, and its main colour (the most common opaque colour that is not black). */
function inkOf(width, height, data) {
  let [x0, y0, x1, y1] = [width, height, 0, 0];
  const counts = new Map();
  for (let y = 0; y < height; y++)
    for (let x = 0; x < width; x++) {
      const i = (y * width + x) * 4;
      if (data[i + 3] <= 16) continue;
      x0 = Math.min(x0, x); y0 = Math.min(y0, y); x1 = Math.max(x1, x + 1); y1 = Math.max(y1, y + 1);
      if (data[i + 3] === 255 && data[i] + data[i + 1] + data[i + 2] > 60) {
        const key = `${data[i] >> 4},${data[i + 1] >> 4},${data[i + 2] >> 4}`;
        counts.set(key, (counts.get(key) ?? 0) + 1);
      }
    }
  const best = [...counts.entries()].sort((a, b) => b[1] - a[1])[0]?.[0] ?? '0,0,0';
  return { box: [x0, y0, x1, y1], colour: best.split(',').map((v) => +v * 16 + 8) };
}
const dist = (a, b) => Math.hypot(...a.map((v, i) => v - b[i]));

async function protoBlock(folder, file) {
  const img = await loadImage(join(folder, file));
  const c = createCanvas(img.width, img.height);
  c.getContext('2d').drawImage(img, 0, 0);
  const data = c.getContext('2d').getImageData(0, 0, img.width, img.height).data;
  return { img, ...inkOf(img.width, img.height, data) };
}

function ourBlock(scene, t) {
  scene.draw(lctx, t);
  const data = lctx.getImageData(0, 0, 1080, 1920).data;
  return inkOf(1080, 1920, data);
}

const stats = (values) => {
  const sorted = [...values].sort((a, b) => a - b);
  return { median: sorted[Math.floor(sorted.length / 2)], p10: sorted[Math.floor(sorted.length * 0.1)], p90: sorted[Math.floor(sorted.length * 0.9)], max: sorted[sorted.length - 1] };
};
const f = (n, d = 2) => (Number.isFinite(n) ? n.toFixed(d) : 'n/a');
const report = {};
const sheetRows = [];

for (const [ours, theirs] of Object.entries(PROTOTYPE_STYLES)) {
  for (const name of theirs) {
    const folder = join(proto, ours, name);
    const ref = JSON.parse(readFileSync(join(folder, 'groups.json'), 'utf8'));
    const captionsOnly = createScene({ ...clip, hook: { lines: [], highlight: [] } }, styles, { style: ours, fps: FPS });
    const titleOnly = createScene({ ...clip, words: [] }, styles, { style: ours, fps: FPS });
    const mine = captionsOnly.shown.filter((s) => s.kind === 'caption');

    const rows = { same: 0, starts: [], ends: [], width: [], height: [], colour: 0, compared: 0, samples: [] };
    for (const [i, group] of ref.groups.entries()) {
      const found = mine.find((s) => s.words.join(' ').toLowerCase() === group.words.join(' ').toLowerCase() && Math.abs(s.start - group.t0) < 0.6);
      if (!found) continue;
      rows.same++;
      rows.starts.push(Math.abs(found.start - group.t0) * 1000);
      rows.ends.push(Math.abs(found.end - group.t1) * 1000);
      const theirBlock = await protoBlock(folder, group.png);
      const myBlock = ourBlock(captionsOnly, found.end - 1 / FPS);
      const [tw, th] = [theirBlock.box[2] - theirBlock.box[0], theirBlock.box[3] - theirBlock.box[1]];
      const [mw, mh] = [myBlock.box[2] - myBlock.box[0], myBlock.box[3] - myBlock.box[1]];
      rows.width.push(mw / tw);
      rows.height.push(mh / th);
      rows.compared++;
      if (dist(theirBlock.colour, myBlock.colour) < 60) rows.colour++;
      if (rows.samples.length < 3 && group.words.length >= 3 && i % 5 === 2) rows.samples.push({ theirBlock, myBlock, text: group.words.join(' ') });
    }

    const titleRef = await protoBlock(folder, ref.title.png);
    const myTitle = ourBlock(titleOnly, 1.0);
    const tw = titleRef.box[2] - titleRef.box[0];
    const th = titleRef.box[3] - titleRef.box[1];
    const result = {
      ours, prototype: name,
      groups: { prototype: ref.groups.length, ours: mine.length, sameWordsAndTime: rows.same },
      startMs: stats(rows.starts), endMs: stats(rows.ends),
      width: stats(rows.width), height: stats(rows.height),
      colourMatch: rows.colour / (rows.compared || 1),
      title: { width: (myTitle.box[2] - myTitle.box[0]) / tw, height: (myTitle.box[3] - myTitle.box[1]) / th, colourDistance: dist(myTitle.colour, titleRef.colour) },
    };
    report[`${ours} vs ${name}`] = result;
    console.log(
      `${ours.padEnd(15)} vs ${name.padEnd(13)} groups ${result.groups.sameWordsAndTime}/${result.groups.prototype} same (ours ${result.groups.ours})` +
        ` | start Δ median ${f(result.startMs.median, 0)} p90 ${f(result.startMs.p90, 0)} ms, end Δ median ${f(result.endMs.median, 0)} p90 ${f(result.endMs.p90, 0)} ms` +
        ` | size ours/proto: width ${f(result.width.median)} (p10-p90 ${f(result.width.p10)}-${f(result.width.p90)}) height ${f(result.height.median)}` +
        ` | colour ${f(result.colourMatch * 100, 0)}% | title w ${f(result.title.width)} h ${f(result.title.height)}`,
    );
    sheetRows.push({ label: `${ours} (prototype: ${name})`, title: { theirs: titleRef, mine: myTitle, scene: titleOnly }, samples: rows.samples, scene: captionsOnly });
  }
}

// side-by-side picture: for each style a row of caption blocks, prototype on top, ours below
const rowsOut = sheetRows.map((row) => ({ label: row.label, items: [row.title, ...row.samples.map((sample) => ({ ...sample, scene: row.scene }))] }));
const width = 1500;
const lineHeight = 330;
const sheet = createCanvas(width, rowsOut.length * lineHeight + 20);
const sctx = sheet.getContext('2d');
sctx.fillStyle = '#3a4a5a';
sctx.fillRect(0, 0, width, sheet.height);
sctx.fillStyle = '#fff';
sctx.font = '20px sans-serif';
let y = 10;
function blit(box, source, x, y0, scale) {
  const [x0, yy0, x1, yy1] = box;
  sctx.drawImage(source, x0, yy0, x1 - x0, yy1 - yy0, x, y0, (x1 - x0) * scale, (yy1 - yy0) * scale);
}
for (const row of rowsOut) {
  sctx.fillStyle = '#fff';
  sctx.fillText(row.label, 10, y + 20);
  let x = 10;
  for (const item of row.items) {
    const theirs = item.theirBlock ?? item.theirs;
    const mine = item.myBlock ?? item.mine;
    const scene = item.scene;
    const when = item.text ? scene.shown.find((s) => s.kind === 'caption' && s.words.join(' ').toLowerCase() === item.text.toLowerCase())?.end - 1 / FPS : 1.0;
    scene.draw(lctx, when);
    const k = Math.min(1, 420 / Math.max(theirs.box[2] - theirs.box[0], mine.box[2] - mine.box[0]));
    blit(theirs.box, theirs.img, x, y + 40, k);
    blit(mine.box, layer, x, y + 40 + 150, k);
    x += 480;
    if (x > width - 400) break;
  }
  y += lineHeight;
}
mkdirSync(out, { recursive: true });
writeFileSync(join(out, 'side-by-side.png'), sheet.toBuffer('image/png'));
writeFileSync(join(out, 'report.json'), JSON.stringify(report, null, 2));
console.log(`\nPictures: ${join(out, 'side-by-side.png')} (prototype on top of each pair, ours below)`);
