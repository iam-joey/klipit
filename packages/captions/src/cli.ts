// The headless program: clip files in, caption pictures and times out.
//
//   node src/cli.ts --out <folder> [--style <name>] [--fps <n>] [--styles <folder>]... <clip file>...
//
// For each clip file it writes <folder>/<clip id>/ with a transparent PNG for each time the text on screen
// changes and `list.json` with when each is on screen, and prints one line of JSON about it on stdout.
// When something is wrong it prints one line of JSON on stderr, the same fields as the engine's `Problem`,
// and exits with 1.

import { join, resolve } from 'node:path';
import { parseArgs } from 'node:util';
import { loadStyles, readClipFileAt, registerFonts, renderClip, STYLES_DIR } from './node.ts';
import { Problem } from './problem.ts';

async function main(): Promise<void> {
  const { values, positionals } = parseArgs({
    allowPositionals: true,
    options: {
      out: { type: 'string' },
      style: { type: 'string' },
      fps: { type: 'string' },
      styles: { type: 'string', multiple: true },
    },
  });
  if (!values.out || positionals.length === 0) {
    throw new Problem('bad_input', 'Usage: cli.ts --out <folder> [--style <name>] [--fps <n>] [--styles <folder>]... <clip file>...');
  }
  const fps = values.fps === undefined ? undefined : Number(values.fps);
  if (fps !== undefined && !(fps >= 1 && fps <= 120)) throw new Problem('bad_input', `"${values.fps}" is not a number of frames per second.`);
  registerFonts();
  const styles = loadStyles(STYLES_DIR, ...(values.styles ?? []));
  for (const file of positionals) {
    const clip = readClipFileAt(file);
    const started = performance.now();
    const folder = join(resolve(values.out), clip.id);
    const rendered = await renderClip(clip, styles, folder, { style: values.style, fps });
    console.log(JSON.stringify({ clip: clip.id, folder, style: rendered.style, seconds: rendered.duration, images: rendered.images, changes: rendered.frames.length, ms: Math.round(performance.now() - started) }));
  }
}

main().catch((error) => {
  console.error(JSON.stringify(Problem.of(error)));
  process.exit(1);
});
