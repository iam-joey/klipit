// Security review of the edit document (SECURITY-REVIEW-editdoc.md). Each test states what must hold.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { commit, history, parseEditDoc, toClipFile, undo, type Source } from '../src/index.ts';
import { example, source } from './helpers.ts';

/** A small document with `n` half-second segments, one for each second of the source, played in `order` of their numbers. */
const many = (n: number, order: (numbers: number[]) => number[]): any => {
  const d: any = example('podcast-clip');
  d.assets.main.duration = 600;
  const numbers = Array.from({ length: n }, (_, i) => i);
  d.video = { order: order(numbers).map((i) => `s${i}`), segments: Object.fromEntries(numbers.map((i) => [`s${i}`, { asset: 'main', in: i, out: i + 0.5 }])) };
  d.framing = { f1: { asset: 'main', at: 0, layout: Object.keys(d.layouts)[0] } };
  d.captions.words = {};
  for (const key of ['title', 'overlays', 'texts', 'audio', 'look', 'effects', 'zooms']) delete d[key];
  return d;
};

test('M1: a small document does not lower to a clip file many times its size', () => {
  const doc = many(500, (numbers) => [...numbers.filter((i) => i % 2 === 0), ...numbers.filter((i) => i % 2 === 1)]);
  doc.effects = Object.fromEntries(Array.from({ length: 500 }, (_, i) => [`e${i}`, { kind: 'shake', from: { t: 0 }, to: { t: 125 } }]));
  const parsed = parseEditDoc(doc, { reorder: true });
  if (!parsed.ok) return; // refusing it is as good
  const { clip } = toClipFile(parsed.doc, source);
  assert.ok((clip.effects?.length ?? 0) <= 2000, `${JSON.stringify(doc).length} bytes became ${clip.effects?.length} effects`);
});

test('M2: a document cannot make the render open the source hundreds of times', () => {
  // Every step back in the source is another reading of the picture file in the export, about 28 MB each at 1080p.
  const doc = many(500, (numbers) => [...numbers].reverse());
  assert.equal(parseEditDoc(doc, { reorder: true }).ok, false);
});

test('M3: the server, not the document, says how long and how big the source is', () => {
  const doc: any = many(1, (numbers) => numbers);
  Object.assign(doc.assets.main, { duration: 86_400, width: 16_384, height: 16_384 });
  doc.video.segments.s0 = { asset: 'main', in: 40, out: 90 };
  // What the server measured: 30 seconds of 1920 x 1080. (`Source` has no such fields yet.)
  const measured = { ...source, duration: 30, width: 1920, height: 1080 } as Source;
  const parsed = parseEditDoc(doc);
  if (!parsed.ok) return;
  let lowered;
  try {
    lowered = toClipFile(parsed.doc, measured);
  } catch {
    return; // refusing it is as good
  }
  const { video, kept } = lowered.clip;
  assert.ok(video.duration <= 30 && video.width <= 1920 && video.height <= 1080, `the clip file says ${video.duration} s, ${video.width} x ${video.height}`);
  assert.ok(kept.every((part) => part.end <= 30), 'a kept part reaches past the end of the source');
});

test('M4: a day of video is not a clip', () => {
  const doc: any = many(1, (numbers) => numbers);
  doc.assets.main.duration = 86_400;
  doc.video.segments.s0 = { asset: 'main', in: 0, out: 86_400 };
  assert.equal(parseEditDoc(doc).ok, false);
});

test('M4: a picture cannot be placed far larger than the frame', () => {
  const doc: any = many(1, (numbers) => numbers);
  doc.layouts = { [doc.framing.f1.layout]: { placement: { face: { x: 0, y: 0, width: 16_384, height: 16_384 }, game: { x: 0, y: 0, width: 16_384, height: 16_384 } } } };
  assert.equal(parseEditDoc(doc).ok, false);
});

test('L1: after undo the document lowers to the same clip file', () => {
  const doc = example('ai-hook-first');
  const first = Object.keys(doc.effects!)[0]!;
  const changed = commit(history(doc), { effects: { [first]: null } }, 'remove', 'person', { reorder: true });
  assert.ok(changed.ok);
  const back = undo(changed.history).doc;
  assert.deepEqual(toClipFile(back, source).clip.effects, toClipFile(doc, source).clip.effects);
});
