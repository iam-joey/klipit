// The headless program: clip files in, caption pictures and times out.
//
//   node src/cli.ts --out <folder> [--style <name>] [--fps <n>] [--scale <share>] [--styles <folder>]... <clip file>...
//   node src/cli.ts cover --picture <file> --hook <text> [--accent <word>]... --out <file.jpg>
//
// For each clip file it writes <folder>/<clip id>/ with a transparent PNG for each time the text on screen
// changes and `list.json` with when each is on screen, and prints one line of JSON about it on stdout.
// When something is wrong it prints one line of JSON on stderr, the same fields as the engine's `Problem`,
// and exits with 1. Before that line it prints a few plain lines about where it failed (the clip file being drawn and
// the places in the code it got to), which the app keeps in its log: the JSON line stays the last one, because that is
// the one the app reads.

import { basename, join, resolve } from 'node:path';
import { parseArgs } from 'node:util';
import { CANVAS, type Shape } from './clipfile.ts';
import { drawCover } from './cover.ts';
import { loadStyles, readClipFileAt, registerFonts, renderClip, STYLES_DIR } from './node.ts';
import { Problem } from './problem.ts';

/** The pictures are drawn at a share of the usual 1080 wide: from a quick look (the engine draws 540 wide, half) to the widest export, 4K (2160 wide, twice). */
const SCALE_RANGE = { min: 0.25, max: 2160 / CANVAS.width } as const;

/** What is being drawn, for the lines printed when it fails. */
let drawing = 'starting up';

/** Plain lines for the log: where it failed and the first places in the code. Never the clip's words. */
function whereItFailed(error: unknown): string[] {
  const places = error instanceof Error ? (error.stack ?? '').split('\n').filter((line) => line.trim().startsWith('at ')).slice(0, 6) : [];
  const kind = error instanceof Error ? error.name : typeof error;
  return [`captions failed while ${drawing} (${kind})`, ...places.map((line) => line.trim())];
}

/** `cover`: the Instagram cover of a clip, from the picture the engine made (see cover.ts). */
async function cover(args: string[]): Promise<void> {
  const { values } = parseArgs({ args, options: { picture: { type: 'string' }, hook: { type: 'string' }, accent: { type: 'string', multiple: true }, size: { type: 'string' }, out: { type: 'string' } } });
  if (!values.picture || !values.hook || !values.out) throw new Problem('bad_input', 'Usage: cli.ts cover --picture <file> --hook <text> [--accent <word>]... --out <file.jpg>');
  registerFonts();
  drawing = 'drawing a cover';
  const size: Shape = values.size === '1:1' || values.size === '4:5' || values.size === '16:9' ? values.size : '9:16';
  const set = await drawCover({ picture: values.picture, hook: values.hook, accent: values.accent, size, out: values.out });
  console.log(JSON.stringify({ cover: values.out, size: set.size, lines: set.lines.length }));
}

async function main(): Promise<void> {
  if (process.argv[2] === 'cover') return cover(process.argv.slice(3));
  const { values, positionals } = parseArgs({
    allowPositionals: true,
    options: {
      out: { type: 'string' },
      style: { type: 'string' },
      fps: { type: 'string' },
      scale: { type: 'string' },
      styles: { type: 'string', multiple: true },
    },
  });
  if (!values.out || positionals.length === 0) {
    throw new Problem('bad_input', 'Usage: cli.ts --out <folder> [--style <name>] [--fps <n>] [--scale <share>] [--styles <folder>]... <clip file>...');
  }
  const fps = values.fps === undefined ? undefined : Number(values.fps);
  if (fps !== undefined && !(fps >= 1 && fps <= 120)) throw new Problem('bad_input', `"${values.fps}" is not a number of frames per second.`);
  const scale = values.scale === undefined ? undefined : Number(values.scale);
  if (scale !== undefined && !(scale >= SCALE_RANGE.min && scale <= SCALE_RANGE.max)) throw new Problem('bad_input', `"${values.scale}" is not a size for the pictures: use a share of the usual from ${SCALE_RANGE.min} (a quick look) to ${SCALE_RANGE.max} (4K).`);
  registerFonts();
  const styles = loadStyles(STYLES_DIR, ...(values.styles ?? []));
  for (const file of positionals) {
    drawing = `reading the clip file ${basename(file)}`;
    const clip = readClipFileAt(file);
    drawing = `drawing the clip ${clip.id}`;
    const started = performance.now();
    const folder = join(resolve(values.out), clip.id);
    const rendered = await renderClip(clip, styles, folder, { style: values.style, fps, scale });
    console.log(JSON.stringify({ clip: clip.id, folder, style: rendered.style, seconds: rendered.duration, images: rendered.images, changes: rendered.frames.length, ms: Math.round(performance.now() - started) }));
  }
}

main().catch((error) => {
  for (const line of whereItFailed(error)) console.error(line);
  console.error(JSON.stringify(Problem.of(error)));
  process.exit(1);
});
