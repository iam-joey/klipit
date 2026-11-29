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

/** Pictures of `moments` ([clip file, style, seconds, recipe, whole clip with a template]) as Chrome draws them, as PNG data URLs. */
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
      const logo = new Image();
      logo.src = '/test/fixtures/logo.png';
      await logo.decode();
      for (const [file, style, seconds, recipe, whole] of moments) {
        const clip = whole ? lib.readClipFile(whole) : lib.readClipFile(await (await fetch(file)).json());
        if (recipe) clip.recipe = { name: 'compare', ...recipe };
        const scene = lib.createScene(clip, styles, { style, logo });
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

/** What a person picks beside the style (`recipe.captions`, `recipe.title`), compared on the styles that show it best. */
const OPTIONS = [
  { captions: { anim: 'onebyone' } },
  { captions: { anim: 'popin' } },
  { captions: { anim: 'popline' } },
  { captions: { anim: 'buildup' } },
  { captions: { anim: 'highlight' } },
  { captions: { anim: 'fullline', place: 'over' } },
  { captions: { anim: 'highlight', place: 'middle' } },
  { captions: {}, title: { mode: 'sub', text: 'From the full episode' } },
  { captions: { anim: 'twoatatime' } },
  { captions: { off: true } },
];

/** The templates: a card needs its layout planned (as `layouts/kinds/cards.rs` does for a 16:9 picture), a sticker is over the picture. */
const area = (x, y, width, height) => ({ x, y, width, height });
const TEMPLATES = [
  { kind: 'post', dark: false, name: 'Sam Rivera', handle: '@samrivera' },
  { kind: 'post', dark: true, name: 'Sam Rivera', handle: '@samrivera' },
  { kind: 'news' },
  { kind: 'hook' },
  { kind: 'poll', question: 'Do you agree with this?', a: 'Yes', b: 'No way' },
  { kind: 'comment', text: 'Is this actually true?' },
];
const cardLayouts = {
  post: ['post_card', { placement: { picture: area(98, 466, 884, 498) }, safe_zones: { title: area(98, 204, 884, 262), captions: area(60, 1130, 960, 300) } }],
  news: ['news_card', { placement: { picture: area(54, 456, 972, 546) }, safe_zones: { title: area(54, 264, 972, 170), captions: area(60, 1110, 960, 300) } }],
};
/** The clip with a template on it (a card also gets its layout). */
function withTemplate(clip, template, ending) {
  const card = cardLayouts[template.kind];
  const out = { ...withRecipe(clip, { captions: { anim: 'highlight' }, template, ...(ending ? { ending } : {}) }), hook: { ...clip.hook, lines: ['Why most people quit before it works'] } };
  if (!card) return out;
  return { ...out, parts: clip.parts.map((part) => ({ ...part, layout: card[0] })), layout_settings: { ...clip.layout_settings, [card[0]]: card[1] } };
}
const OPTION_STYLES = ['bold', 'serif', 'box'];
/** The moves over the picture (`recipe.ending`): the follow badge sliding up and settled, the logo, both. Times are from the end of the clip. */
const MOVES = [
  [{ ending: { follow: {} } }, [-1.9, -1.7, -1.2, -0.3]],
  [{ ending: { follow: { text: 'Follow for the full episode and more' } } }, [-0.8]],
  [{ ending: { logo: { image: 'logo.png' } } }, [0.2, 3, -0.1]],
  [{ captions: { anim: 'fullline', place: 'over' }, ending: { follow: {}, logo: { image: 'logo.png' } } }, [-0.9]],
];

/** The moments to compare: every style on every fixture, at times that show the title and captions in different states, then the options. */
const withRecipe = (clip, recipe) => ({ ...clip, recipe: { name: 'compare', ...recipe } });

const LOGO_ART = await loadImage(join(root, 'test/fixtures/logo.png'));

/** The one file of the fixtures that is not a clip: the cases of whether a clip opens with its best moment (`test/played.test.ts`, and the engine's). */
const LEAD_CASES = 'lead.json';

export function moments(styles) {
  const out = [];
  for (const file of readdirSync(join(root, 'test/fixtures')).filter((name) => name.endsWith('.json') && name !== LEAD_CASES)) {
    const clip = readClipFile(JSON.parse(readFileSync(join(root, 'test/fixtures', file), 'utf8')));
    for (const style of styles.names()) {
      const scene = createScene(clip, styles, { style });
      const captions = scene.shown.filter((s) => s.kind === 'caption');
      const times = [0.5, 2, 3.5, ...[0.15, 0.4, 0.65, 0.85].map((share) => captions[Math.floor(captions.length * share)].start + 0.5 * (captions[Math.floor(captions.length * share)].end - captions[Math.floor(captions.length * share)].start))];
      for (const t of times) out.push([`/test/fixtures/${file}`, style, Math.round(t * 30) / 30]);
    }
    for (const style of OPTION_STYLES) {
      for (const recipe of OPTIONS) {
        const scene = createScene(withRecipe(clip, recipe), styles, { style });
        const captions = scene.shown.filter((s) => s.kind === 'caption');
        for (const share of recipe.captions.off ? [] : [0.3, 0.6]) {
          const one = captions[Math.floor(captions.length * share)];
          out.push([`/test/fixtures/${file}`, style, Math.round((one.start + 0.35 * (one.end - one.start)) * 30) / 30, recipe]);
        }
        out.push([`/test/fixtures/${file}`, style, 1.5, recipe]);
      }
    }
    for (const style of OPTION_STYLES) {
      for (const [recipe, times] of MOVES) {
        const { duration } = createScene(withRecipe(clip, recipe), styles, { style, logo: LOGO_ART });
        for (const t of times) out.push([`/test/fixtures/${file}`, style, Math.round((t < 0 ? duration + t : t) * 30) / 30, recipe]);
      }
    }
    for (const [number, template] of TEMPLATES.entries()) out.push([`/test/fixtures/${file}`, 'bold', 2 + (number % 3) * 0.37, null, withTemplate(clip, template)]);
    // The follow badge and the logo over each card or sticker.
    for (const template of TEMPLATES) {
      const whole = withTemplate(clip, template, { follow: {}, logo: { image: 'logo.png' } });
      out.push([`/test/fixtures/${file}`, 'bold', Math.round((createScene(whole, styles, { style: 'bold', logo: LOGO_ART }).duration - 0.9) * 30) / 30, null, whole]);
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
  for (const [index, [file, style, seconds, recipe, whole]] of list.entries()) {
    const clip = readClipFile(JSON.parse(readFileSync(join(root, file.slice(1)), 'utf8')));
    createScene(whole ?? (recipe ? withRecipe(clip, recipe) : clip), styles, { style, logo: LOGO_ART }).draw(mctx, seconds);
    sctx.clearRect(0, 0, 1080, 1920);
    sctx.drawImage(await loadImage(Buffer.from(theirs[index].split(',')[1], 'base64')), 0, 0);
    const a = premultiplied(mctx.getImageData(0, 0, 1080, 1920).data);
    const b = premultiplied(sctx.getImageData(0, 0, 1080, 1920).data);
    rows.push({ file: file.split('/').pop(), style, seconds, ...(recipe || whole ? { options: JSON.stringify(recipe ?? whole.recipe.template) } : {}), ...difference(a, b) });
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
    const key = `${row.file} ${row.style}${row.options ? ' + options' : ''}`;
    byStyle.set(key, [...(byStyle.get(key) ?? []), row]);
  }
  for (const [key, group] of byStyle) {
    const mean = (name) => group.reduce((sum, row) => sum + row[name], 0) / group.length;
    console.log(`${key.padEnd(34)} mean over ink ${f(mean('meanInk'))}  share over 32 ${f(mean('shareOver32') * 100, 1)}%  mean over frame ${f(mean('meanFrame'), 3)}  (worst ink ${f(Math.max(...group.map((r) => r.meanInk)))})`);
  }
  const all = (name) => rows.reduce((sum, row) => sum + row[name], 0) / rows.length;
  console.log(`\nAll ${rows.length} pictures: mean over ink ${f(all('meanInk'))}, share over 32 ${f(all('shareOver32') * 100, 1)}%, mean over frame ${f(all('meanFrame'), 3)}; worst picture ${f(Math.max(...rows.map((r) => r.meanInk)))}`);
}
