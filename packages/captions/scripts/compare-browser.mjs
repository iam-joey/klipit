// Does the preview draw what the export draws? Draws the same moments in headless Chrome (what the editor's
// preview uses) and with @napi-rs/canvas (the export), and compares the pictures.
//
// Usage: node scripts/compare-browser.mjs [--json]      (after `npm run build`)
// Needs Chrome: set CHROME_PATH, or have one in ~/.cache/puppeteer (npx puppeteer browsers install chrome).
//
// Per picture it reports, on 0-255 per channel after premultiplying alpha (so a transparent pixel is just 0):
//   mean over the ink: the average difference over pixels where either picture has something drawn
//   share over 32:     the share of those pixels that differ by more than 32 (anti-aliasing at edges)
//   mean over frame:   the average over the whole 1080 x 1920 frame

import { existsSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { join } from 'node:path';
import { createCanvas, loadImage } from '@napi-rs/canvas';
import puppeteer from 'puppeteer-core';
import { createScene, readClipFile } from '../src/index.ts';
import { loadStyles, registerFonts, STYLES_DIR } from '../src/node.ts';
import { serve } from './serve.mjs';

const root = join(import.meta.dirname, '..');

export function findChrome() {
  if (process.env.CHROME_PATH) return process.env.CHROME_PATH;
  const base = join(homedir(), '.cache/puppeteer/chrome');
  if (!existsSync(base)) return null;
  for (const version of readdirSync(base)) {
    const path = join(base, version, 'chrome-mac-arm64/Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing');
    if (existsSync(path)) return path;
  }
  return null;
}

/** Pictures of `moments` ([clip file, style, seconds]) as Chrome draws them, as PNG data URLs. */
async function chromeFrames(chrome, moments) {
  const { server, port } = await serve();
  const browser = await puppeteer.launch({ executablePath: chrome, headless: true, args: ['--force-device-scale-factor=1'] });
  try {
    const page = await browser.newPage();
    await page.goto(`http://127.0.0.1:${port}/dev/blank.html`);
    return await page.evaluate(async (moments) => {
      const lib = await import('/dist/browser.js');
      await lib.loadFonts('/dist');
      const styles = await lib.loadStyles('/dist');
      const canvas = document.createElement('canvas');
      canvas.width = 1080; canvas.height = 1920;
      const ctx = canvas.getContext('2d');
      const out = [];
      for (const [file, style, seconds] of moments) {
        const clip = lib.readClipFile(await (await fetch(file)).json());
        const scene = lib.createScene(clip, styles, { style });
        scene.draw(ctx, seconds);
        out.push(canvas.toDataURL('image/png'));
      }
      return out;
    }, moments);
  } finally {
    await browser.close();
    server.close();
  }
}

function premultiplied(data) {
  const out = new Uint8ClampedArray(data.length);
  for (let i = 0; i < data.length; i += 4) {
    const a = data[i + 3];
    out[i] = Math.round((data[i] * a) / 255);
    out[i + 1] = Math.round((data[i + 1] * a) / 255);
    out[i + 2] = Math.round((data[i + 2] * a) / 255);
    out[i + 3] = a;
  }
  return out;
}

function difference(a, b) {
  let sum = 0, ink = 0, inkSum = 0, over = 0;
  for (let i = 0; i < a.length; i += 4) {
    const d = Math.max(Math.abs(a[i] - b[i]), Math.abs(a[i + 1] - b[i + 1]), Math.abs(a[i + 2] - b[i + 2]), Math.abs(a[i + 3] - b[i + 3]));
    sum += d;
    if (a[i + 3] > 0 || b[i + 3] > 0) {
      ink++;
      inkSum += d;
      if (d > 32) over++;
    }
  }
  return { meanInk: inkSum / (ink || 1), shareOver32: over / (ink || 1), meanFrame: sum / (a.length / 4), ink };
}

/** The moments to compare: every style on every fixture, at times that show the title and captions in different states. */
export function moments(styles) {
  const out = [];
  for (const file of readdirSync(join(root, 'test/fixtures')).filter((name) => name.endsWith('.json'))) {
    const clip = readClipFile(JSON.parse(readFileSync(join(root, 'test/fixtures', file), 'utf8')));
    for (const style of styles.names()) {
      const scene = createScene(clip, styles, { style });
      const captions = scene.shown.filter((s) => s.kind === 'caption');
      const times = [0.5, 2, 3.5, ...[0.15, 0.4, 0.65, 0.85].map((share) => captions[Math.floor(captions.length * share)].start + 0.5 * (captions[Math.floor(captions.length * share)].end - captions[Math.floor(captions.length * share)].start))];
      for (const t of times) out.push([`/test/fixtures/${file}`, style, Math.round(t * 30) / 30]);
    }
  }
  return out;
}

export async function compare() {
  const chrome = findChrome();
  if (!chrome) return null;
  registerFonts();
  const styles = loadStyles(STYLES_DIR);
  const list = moments(styles);
  const theirs = await chromeFrames(chrome, list);
  const mine = createCanvas(1080, 1920);
  const mctx = mine.getContext('2d');
  const scratch = createCanvas(1080, 1920);
  const sctx = scratch.getContext('2d');
  const rows = [];
  for (const [index, [file, style, seconds]] of list.entries()) {
    const clip = readClipFile(JSON.parse(readFileSync(join(root, file.slice(1)), 'utf8')));
    createScene(clip, styles, { style }).draw(mctx, seconds);
    sctx.clearRect(0, 0, 1080, 1920);
    sctx.drawImage(await loadImage(Buffer.from(theirs[index].split(',')[1], 'base64')), 0, 0);
    const a = premultiplied(mctx.getImageData(0, 0, 1080, 1920).data);
    const b = premultiplied(sctx.getImageData(0, 0, 1080, 1920).data);
    rows.push({ file: file.split('/').pop(), style, seconds, ...difference(a, b) });
    if (process.env.DUMP) {
      mkdirSync(process.env.DUMP, { recursive: true });
      writeFileSync(join(process.env.DUMP, `${index}-${style}-chrome.png`), Buffer.from(theirs[index].split(',')[1], 'base64'));
      writeFileSync(join(process.env.DUMP, `${index}-${style}-napi.png`), mine.toBuffer('image/png'));
    }
  }
  return rows;
}

if (import.meta.url === `file://${process.argv[1]}`) {
  const rows = await compare();
  if (!rows) {
    console.error('No Chrome found: set CHROME_PATH or run `npx puppeteer browsers install chrome`.');
    process.exit(1);
  }
  const f = (n, d = 2) => n.toFixed(d);
  const byStyle = new Map();
  for (const row of rows) {
    const key = `${row.file} ${row.style}`;
    byStyle.set(key, [...(byStyle.get(key) ?? []), row]);
  }
  for (const [key, group] of byStyle) {
    const mean = (name) => group.reduce((sum, row) => sum + row[name], 0) / group.length;
    console.log(`${key.padEnd(34)} mean over ink ${f(mean('meanInk'))}  share over 32 ${f(mean('shareOver32') * 100, 1)}%  mean over frame ${f(mean('meanFrame'), 3)}  (worst ink ${f(Math.max(...group.map((r) => r.meanInk)))})`);
  }
  const all = (name) => rows.reduce((sum, row) => sum + row[name], 0) / rows.length;
  console.log(`\nAll ${rows.length} pictures: mean over ink ${f(all('meanInk'))}, share over 32 ${f(all('shareOver32') * 100, 1)}%, mean over frame ${f(all('meanFrame'), 3)}; worst picture ${f(Math.max(...rows.map((r) => r.meanInk)))}`);
}
