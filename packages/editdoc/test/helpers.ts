import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseEditDoc, toClipFile, type EditDoc, type Source } from '../src/index.ts';

export const fixtures = join(fileURLToPath(new URL('.', import.meta.url)), 'fixtures');

/** One of the two example documents (the second plays a later moment first). */
export const example = (name: 'podcast-clip' | 'ai-hook-first'): EditDoc => JSON.parse(readFileSync(join(fixtures, `${name}.json`), 'utf8'));

export const changed = (doc: EditDoc, edit: (copy: EditDoc) => void): EditDoc => {
  const copy = structuredClone(doc);
  edit(copy);
  return copy;
};

export const source: Source = { key: 'a-video-1', origin: 'video.mp4', title: 'A video', language: 'en', transcript: 'test-model', width: 1920, height: 1080, duration: 60, track: (asset) => `track-of-${asset}` };

export const lower = (doc: EditDoc) => {
  const parsed = parseEditDoc(doc, { reorder: true });
  if (!parsed.ok) throw new Error(JSON.stringify(parsed.errors));
  return toClipFile(parsed.doc, source);
};

/** Numbers from 0 to 1 that are the same on every run. */
export const seeded = (seed: number) => () => {
  seed = (seed + 0x6d2b79f5) | 0;
  let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
  t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
  return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
};

/** A made-up edit of a minute of video: cut into pieces, some dropped, sometimes moved, with things anchored all over it. Some break a rule. */
export function random(seed: number): EditDoc {
  const next = seeded(seed);
  const int = (n: number) => Math.floor(next() * n);
  const pick = <T>(list: T[]): T => list[int(list.length)]!;
  const round = (n: number) => Math.round(n * 100) / 100;
  const edges = [0, ...Array.from({ length: 1 + int(6) }, () => round(1 + next() * 58)), 60].sort((a, b) => a - b);
  let pieces = edges.slice(1).map((end, i) => ({ in: edges[i]!, out: end })).filter((p) => p.out - p.in >= 0.2 && next() < 0.8);
  if (!pieces.length) pieces = [{ in: 2, out: 20 }];
  if (next() < 0.5) pieces.sort(() => next() - 0.5);
  const segments = Object.fromEntries(pieces.map((p, i) => [`s${i}`, { asset: 'main', ...p, ...(next() < 0.15 ? { transition: { kind: pick(['dissolve', 'leak'] as const) } } : {}) }]));
  const anchor = () => (next() < 0.7 ? { src: round(next() * 60) } : next() < 0.5 ? { t: round(next() * 30) } : { end: round(next() * 10) });
  const items = <T>(prefix: string, n: number, make: () => T) => Object.fromEntries(Array.from({ length: n }, (_, i) => [`${prefix}${i}`, make()]));
  const params: Record<string, Record<string, string | number>> = { look: { name: 'warm' }, sticker: { emoji: 'fire' } };
  return {
    format: 'clipkit.edit',
    version: 1,
    id: `random-${seed}`,
    rev: 0,
    canvas: { width: 1080, height: pick([1920, 1920, 1080, 1350]), fps: pick([25, 30]) },
    assets: { main: { kind: 'video', width: 1920, height: 1080, duration: 60, fps: 30 }, song: { kind: 'audio', duration: 100 } },
    video: { order: Object.keys(segments), segments },
    framing: items('f', 1 + int(4), () => ({ asset: 'main', at: round(next() * 59), layout: 'speaker_focus', crop: { picture: { x: int(1300), y: 0, width: 608, height: 1080 } } })),
    layouts: { speaker_focus: { placement: { picture: { x: 0, y: 0, width: 1080, height: 1920 } }, safe_zones: { title: { x: 60, y: 1189, width: 960, height: 221 }, captions: { x: 60, y: 1433, width: 960, height: 301 } } } },
    captions: { style: 'bold', keywords: ['word3'], words: Object.fromEntries(Array.from({ length: 100 }, (_, i) => [`w${i}`, { s: round(i * 0.6 + 0.05), e: round(i * 0.6 + 0.45), text: `word${i}` }])) },
    ...(next() < 0.5 ? { title: { lines: ['a title'], highlight: [1] } } : {}),
    effects: items('e', int(5), () => {
      const kind = pick(['shake', 'flash', 'whip', 'emphasis', 'sticker', 'progress_bar', 'look'] as const);
      return { kind, from: anchor(), to: anchor(), ...(params[kind] ? { params: params[kind] } : {}) };
    }),
    zooms: items('z', int(4), () => ({ from: anchor(), to: anchor(), keys: [{ at: 0, scale: 1 + round(next()) }] })),
    ...(next() < 0.2 ? { look: { name: 'film' } } : {}),
    ...(next() < 0.5 ? { audio: { music: { asset: 'song', level: -12 }, sfx: items('x', int(3), () => ({ name: 'pop', at: anchor() })) } } : {}),
  };
}
