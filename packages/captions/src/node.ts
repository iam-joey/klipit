// The headless side, for export: fonts and styles from disk, and one transparent PNG for each time
// the text on screen changes. Runs on @napi-rs/canvas (Skia), which draws closest to a browser.

import { mkdirSync, readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { writeFile } from 'node:fs/promises';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { createCanvas, GlobalFonts, loadImage } from '@napi-rs/canvas';
import { CANVAS, canvasOf, readClipFile, type ClipFile } from './clipfile.ts';
import { Problem } from './problem.ts';
import { missingSticker, stickerNames, type StickerIndex, type Stickers } from './effects.ts';
import { drawEndCard, endCardText } from './endcard.ts';
import { createScene, type Layer, type SceneOptions } from './scene.ts';
import { parseStyle, StyleSet } from './styles.ts';

const here = join(fileURLToPath(import.meta.url), '..', '..');
export const FONTS_DIR = join(here, 'fonts');
export const STYLES_DIR = join(here, 'styles');
export const STICKERS_DIR = join(here, 'stickers');

/** Makes the bundled fonts known to the canvas, under the names style files use. */
export function registerFonts(dir = FONTS_DIR): void {
  const fonts: Record<string, string> = JSON.parse(readFileSync(join(dir, 'fonts.json'), 'utf8'));
  for (const [family, file] of Object.entries(fonts)) {
    if (!GlobalFonts.registerFromPath(join(dir, file), family)) {
      throw new Problem('bad_file', `The font file ${join(dir, file)} could not be loaded.`, { fix: 'Put back the font from a fresh copy of Clipkit.' });
    }
  }
}

/** The styles in `dirs`, one JSON file each. A later folder adds styles to the earlier ones, or replaces those of the same name. */
export function loadStyles(...dirs: string[]): StyleSet {
  const set = new StyleSet([]);
  for (const dir of dirs) {
    let files: string[];
    try {
      files = readdirSync(dir).filter((file) => file.endsWith('.json')).sort();
    } catch {
      continue; // a folder of one's own styles need not exist
    }
    for (const file of files) {
      const path = join(dir, file);
      let json: unknown;
      try {
        json = JSON.parse(readFileSync(path, 'utf8'));
      } catch (error) {
        throw new Problem('bad_input', `The caption style ${path} could not be read.`, { fix: 'Fix the file, or delete it to use the built-in styles.', detail: String(error) });
      }
      set.add(parseStyle(json, path));
    }
  }
  return set;
}

/** The pictures of the stickers `names` from the stickers folder (Twemoji, CC BY 4.0: see its NOTICE). A name that is not there is a plain problem. */
export async function loadStickers(names: string[], dir = STICKERS_DIR): Promise<Stickers> {
  const index: StickerIndex = JSON.parse(readFileSync(join(dir, 'index.json'), 'utf8'));
  const found = new Map<string, unknown>();
  for (const name of names) {
    const entry = Object.hasOwn(index, name) ? index[name] : undefined;
    if (!entry) throw missingSticker(name, Object.keys(index));
    found.set(name, await loadImage(join(dir, entry.file)));
  }
  return found;
}

/** The picture of the person's logo (a PNG, JPEG or WebP file); one that cannot be read is a plain problem. */
export async function loadLogo(path: string): Promise<unknown> {
  try {
    return await loadImage(path);
  } catch (error) {
    throw new Problem('bad_input', `The logo ${path} could not be read as a picture.`, { fix: 'Pick the logo again (a PNG with a see-through background works best).', detail: String(error) });
  }
}

/** The clip file at `path`, checked; a file that cannot be read or is not JSON is a plain problem. */
export function readClipFileAt(path: string): ClipFile {
  const where = `The clip file ${resolve(path)}`;
  let json: unknown;
  try {
    json = JSON.parse(readFileSync(path, 'utf8'));
  } catch (error) {
    const unreadable = !(error instanceof SyntaxError);
    throw new Problem('bad_file', `${where} ${unreadable ? 'could not be read' : 'is not valid JSON'}.`, { detail: String(error) });
  }
  return readClipFile(json, where);
}

export interface Frame {
  /** On screen from `start` to `end`, seconds of the clip. */
  start: number;
  end: number;
  /** The image, or the shared transparent one when nothing is on screen. */
  file: string;
}

export interface Rendered {
  clip: string;
  style: string;
  width: number;
  height: number;
  fps: number;
  duration: number;
  /** Pictures with text in them (the transparent one is not counted). */
  images: number;
  frames: Frame[];
  /** The picture of the end card's text, when the clip has one (laid over black after the last line). */
  endcard?: string;
  /** The pictures that go behind the speaker, when the clip has any: a list like `frames`, for the whole clip (`frames` then has only the rest). */
  behind?: Frame[];
  /** The news ticker, when the clip has one: a strip, drawn once, to be slid to the left under the pictures above (see `Ticker`). Sizes are those of the 1080-wide frame; the strip itself is drawn at the pictures' own width. */
  ticker?: { file: string; y: number; height: number; speed: number; period: number; fps: number };
}

const BLANK = 'blank.png';
const END_CARD = 'endcard.png';
const TICKER = 'ticker.png';
/** How many images are being encoded and written at once: encoding is the slow part and runs off the main thread. */
const IN_FLIGHT = 8;

export interface RenderOptions extends SceneOptions {
  /** The pictures are this share of the usual 1080 x 1920: 0.5 for a quick look at 540 x 960 (drawn small, not scaled down afterwards, which makes
   * them several times cheaper to draw and encode), 2 for a 4K export at 2160 x 3840 (drawn big, not scaled up, so the text is sharp). */
  scale?: number;
}

/** Writes the captions of a clip into `folder`: a PNG for each time they change, and `list.json` saying when. */
export async function renderClip(clip: ClipFile, styles: StyleSet, folder: string, options: RenderOptions = {}): Promise<Rendered> {
  const { scale = 1, ...sceneOptions } = options;
  const names = stickerNames(clip).filter(Boolean);
  const stickers = sceneOptions.stickers ?? (names.length ? await loadStickers(names) : undefined);
  const logoFile = clip.recipe?.ending?.logo?.image;
  const logo = sceneOptions.logo ?? (logoFile ? await loadLogo(logoFile) : undefined);
  const scene = createScene(clip, styles, { ...sceneOptions, stickers, logo });
  const width = Math.round(CANVAS.width * scale);
  const height = Math.round(canvasOf(clip).height * scale);
  const canvas = createCanvas(width, height);
  const ctx = canvas.getContext('2d');
  // Everything is laid out in the 1080 x 1920 frame; a smaller picture is that frame drawn smaller.
  if (scale !== 1) ctx.scale(scale, scale);
  mkdirSync(folder, { recursive: true });
  writeFileSync(join(folder, BLANK), canvas.toBuffer('image/png'));
  const writing = new Set<Promise<void>>();
  let images = 0;
  // A clip with something behind the speaker is drawn as two lists of pictures: what goes behind, and the rest. Any other clip is one list, as it always was.
  const layers: [Layer, string][] = scene.layered ? [['front', ''], ['behind', 'b']] : [['all', '']];
  const drawn: Frame[][] = [];
  for (const [layer, prefix] of layers) {
    const frames: Frame[] = [];
    drawn.push(frames);
    let count = 0;
    for (const { start, end, key } of scene.changes(layer)) {
      let file = BLANK;
      if (key !== '') {
        file = `${prefix}${String(count++).padStart(4, '0')}.png`;
        images++;
        scene.draw(ctx, start, layer);
        // The canvas is drawn on again straight away: encoding works from a snapshot of what it held now.
        const path = join(folder, file);
        const job: Promise<void> = canvas
          .encode('png', { compressionLevel: 1 })
          .then((png) => writeFile(path, png))
          .finally(() => writing.delete(job));
        writing.add(job);
        if (writing.size >= IN_FLIGHT) await Promise.race(writing);
      }
      frames.push({ start, end: Math.min(end, scene.duration), file });
    }
  }
  const [frames, behind] = [drawn[0]!, drawn[1]];
  await Promise.all(writing);
  const endcard = endCardText(clip) === null ? undefined : END_CARD;
  if (endcard) {
    drawEndCard(ctx, clip, scene.style);
    await writeFile(join(folder, endcard), await canvas.encode('png', { compressionLevel: 1 }));
  }
  let ticker: Rendered['ticker'];
  if (scene.ticker) {
    const size = scene.ticker.measure(ctx);
    const { width: across, period } = size;
    const strip = createCanvas(Math.round(across * scale), Math.round(scene.ticker.height * scale));
    const stripCtx = strip.getContext('2d');
    if (scale !== 1) stripCtx.scale(scale, scale);
    scene.ticker.draw(stripCtx, size);
    await writeFile(join(folder, TICKER), await strip.encode('png', { compressionLevel: 1 }));
    ticker = { file: TICKER, y: scene.ticker.y, height: scene.ticker.height, speed: scene.ticker.speed, period, fps: scene.ticker.fps };
  }
  const rendered: Rendered = { clip: clip.id, style: scene.style.name, width, height, fps: scene.fps, duration: scene.duration, images, frames, ...(behind ? { behind } : {}), ...(endcard ? { endcard } : {}), ...(ticker ? { ticker } : {}) };
  writeFileSync(join(folder, 'list.json'), JSON.stringify(rendered, null, 1) + '\n');
  return rendered;
}
