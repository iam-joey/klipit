// Draws a clip's captions at some moments over a dark picture with the safe zones outlined, side by side, for looking at.
// Usage: node scripts/sheet.mjs <clip.json> <out.png> <style> <seconds> [<seconds> ...]
import { readFileSync, writeFileSync } from 'node:fs';
import { createCanvas } from '@napi-rs/canvas';
import { createScene, readClipFile } from '../src/index.ts';
import { loadStyles, registerFonts, STYLES_DIR } from '../src/node.ts';

registerFonts();
const [file, out, style, ...times] = process.argv.slice(2);
const clip = readClipFile(JSON.parse(readFileSync(file, 'utf8')));
const scene = createScene(clip, loadStyles(STYLES_DIR), { style });
const layer = createCanvas(1080, 1920);
const lctx = layer.getContext('2d');
const k = 0.4;
const sheet = createCanvas(Math.round(1080 * k * times.length), Math.round(1920 * k));
const ctx = sheet.getContext('2d');
times.forEach((t, i) => {
  ctx.save();
  ctx.translate(i * 1080 * k, 0);
  ctx.scale(k, k);
  ctx.fillStyle = '#3a4a5a';
  ctx.fillRect(0, 0, 1080, 1920);
  for (const shown of scene.shown) {
    if (shown.start <= +t && +t < shown.end) {
      ctx.strokeStyle = shown.kind === 'title' ? '#ff00aa' : '#00ccff';
      ctx.lineWidth = 3;
      ctx.strokeRect(shown.zone.x, shown.zone.y, shown.zone.width, shown.zone.height);
    }
  }
  scene.draw(lctx, +t);
  ctx.drawImage(layer, 0, 0);
  ctx.restore();
});
writeFileSync(out, sheet.toBuffer('image/png'));
console.log(out, scene.shown.filter((s) => times.some((t) => s.start <= +t && +t < s.end)).map((s) => `${s.kind}: ${s.text}`));
