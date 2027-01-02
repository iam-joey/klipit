// The lowering. `fixtures/lowered.json` is what it gives for the two examples and a dozen made-up documents; the engine reads that file in its own tests
// (`crates/engine/src/clips/check.rs`), which is what holds the two to each other. After a change meant to change it: UPDATE=1 npm test.

import assert from 'node:assert/strict';
import { readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { test } from 'node:test';
import { fromClipFile } from '../../../apps/api/src/seed.ts';
import { createScene, type ClipFile } from '../../captions/src/index.ts';
import { readClipFileAt } from '../../captions/src/node.ts';
import { captionWords } from '../../captions/src/timeline.ts';
import { styles } from '../../captions/test/helpers.ts';
import { applyPatch, parseEditDoc, toClipFile, type EditDoc, type EngineClip } from '../src/index.ts';
import { changed, example, fixtures, lower, random, source } from './helpers.ts';

const good: EditDoc[] = [];
for (let seed = 0; good.length < 400; seed++) {
  const parsed = parseEditDoc(random(seed), { reorder: true });
  if (parsed.ok) good.push(parsed.doc);
}

/** What the engine's own check asks of a clip file (the rules a lowering could break). */
function holds(clip: EngineClip, name: string): void {
  const inside = (t: number) => t >= 0 && t <= clip.video.duration;
  const sorted = [...clip.kept].sort((a, b) => a.start - b.start);
  assert.ok(sorted.every((k, i) => k.end > k.start && inside(k.start) && inside(k.end) && (i === 0 || k.start >= sorted[i - 1]!.end)), `${name}: kept`);
  assert.equal(clip.cuts.length, clip.kept.length - 1, name);
  assert.ok(clip.cuts.every((cut, i) => cut.earliest <= clip.kept[i]!.end && cut.latest >= clip.kept[i + 1]!.start), `${name}: cuts`);
  assert.ok(clip.words.every((w, i) => w.end >= w.start && (i === 0 || w.start >= clip.words[i - 1]!.start)), `${name}: words`);
  assert.ok(clip.parts.every((p, i) => i === 0 || p.start > clip.parts[i - 1]!.start) && clip.parts[0]!.start <= sorted[0]!.start, `${name}: parts`);
  const effects = clip.effects ?? [];
  assert.ok(effects.every((e) => e.end > e.start && inside(e.start) && inside(e.end)), `${name}: effects`);
  assert.ok(effects.filter((e) => e.kind === 'progress_bar').length <= 1, `${name}: bars`);
  const looks = effects.filter((e) => e.kind === 'look');
  assert.ok(looks.every((a, i) => looks.every((b, j) => i === j || !(a.start < b.end - 1e-9 && b.start < a.end - 1e-9))), `${name}: looks ${JSON.stringify(looks)}`);
  assert.ok(clip.zooms.every((z) => z.zoom > 0 && inside(z.at)) && clip.sounds.cues.every((c) => inside(c.at)), `${name}: zooms and sounds`);
}

test('whatever good document is lowered, the clip file keeps the engine rules and every word is drawn', () => {
  let drawn = 0;
  for (const doc of good) {
    const { clip } = toClipFile(doc, source);
    holds(clip, doc.id);
    if (Number(doc.id.split('-')[1]) % 4) continue;
    // Every word that is inside a kept part is captioned, once.
    const said = clip.words.filter((w) => clip.kept.some((k) => w.start >= k.start - 0.02 && w.start < k.end)).map((w) => w.text);
    assert.deepEqual(captionWords(clip).map((w) => w.text).sort(), said.sort(), doc.id);
    createScene({ ...clip, effects: [] }, styles);
    drawn++;
  }
  assert.ok(drawn > 50);
});

test('a split alone changes nothing, and a removed stretch is a cut', () => {
  const plain = lower(example('podcast-clip')).clip;
  const split = changed(example('podcast-clip'), (d) => {
    d.video.segments.s1!.out = 7;
    d.video.segments.s3 = { asset: 'main', in: 7, out: 12.2 };
    d.video.order = ['s1', 's3', 's2'];
  });
  assert.deepEqual(lower(split).clip, plain);
  split.video.segments.s3!.in = 7.5;
  assert.equal(lower(split).clip.kept.length, 3);
});

test('what the engine cannot draw yet is said, not dropped in silence', () => {
  assert.deepEqual(lower(example('podcast-clip')).unsupported, ['zooms.z1: a moving zoom', 'overlays.b1']);
  assert.deepEqual(lower(example('ai-hook-first')).unsupported, ['video.segments: the cuts do not all move the same way', 'zooms.z1: a moving zoom', 'overlays.b1', 'texts.t1']);
  const parsed = parseEditDoc(example('podcast-clip'));
  assert.ok(parsed.ok);
  assert.ok(toClipFile(parsed.doc, { ...source, track: undefined }).unsupported.includes('audio.music: no track is known for it'));
});

test('an item over moved segments is drawn over all of them, and happens once', () => {
  // The video is 15 to 18.1, then 4 to 12.2, then 18.2 to 23.6: from its first second to its fifth is two stretches of the source.
  const doc = changed(example('ai-hook-first'), (d) => {
    const item = { from: { t: 1 }, to: { t: 5 } };
    d.effects = { a: { kind: 'flash', ...item }, b: { kind: 'emphasis', ...item, params: { sfx: 'pop', sfx_volume: 1, scale: 2 } } };
    delete d.look;
  });
  const effects = lower(doc).clip.effects!;
  assert.equal(effects.filter((e) => e.kind === 'flash').length, 1);
  const marks = effects.filter((e) => e.kind === 'emphasis');
  assert.equal(marks.length, 2);
  assert.deepEqual(marks.map((e) => e.params), [{ sfx: 'pop', sfx_volume: 1, scale: 2 }, { scale: 2 }]);
  assert.ok(marks[0]!.start > marks[1]!.start, 'the one that shows first is the later moment of the source');
});

test('close-ups that lie over each other end where they should', () => {
  const doc = changed(example('podcast-clip'), (d) => {
    d.zooms = { a: { from: { src: 5 }, to: { src: 11 }, keys: [{ at: 0, scale: 1.2 }] }, b: { from: { src: 6 }, to: { src: 8 }, keys: [{ at: 0, scale: 1.5 }] } };
  });
  assert.deepEqual(lower(doc).clip.zooms, [{ at: 5, zoom: 1.2 }, { at: 6, zoom: 1.5 }, { at: 8, zoom: 1.2 }, { at: 11, zoom: 1 }]);
});

/** A document that asks for everything the engine can draw, at the ends of what is allowed. */
const everything = changed(example('podcast-clip'), (d) => {
  d.id = 'everything';
  d.canvas.height = 1080;
  for (const settings of Object.values(d.layouts)) {
    settings.placement = { picture: { x: 0, y: 0, width: 1080, height: 1080 } };
    delete settings.safe_zones;
  }
  delete d.title;
  delete d.overlays;
  Object.assign(d.captions, { off: false, anim: 'popin', place: 'banner', swears: 'star_bleep' });
  d.captions.words.w1!.show = 'MOST';
  d.captions.words.w2!.hidden = true;
  const over = { from: { t: 0 }, to: { end: 0 } };
  d.effects = {
    a: { kind: 'flash', ...over, strength: 0.05, params: { mode: 'cut', frames: 4, sfx: 'pop', sfx_volume: 2 } },
    b: { kind: 'whip', ...over, params: { direction: 'left' } },
    c: { kind: 'shake', ...over, strength: 1 },
    d: { kind: 'emphasis', ...over, params: { colour: '#fff', scale: 3, line: true } },
    e: { kind: 'sticker', ...over, params: { emoji: 'fire', at: [0, 1], size: 0.05, on: 'chest', glow: '#ffe23d' } },
    f: { kind: 'progress_bar', ...over, params: { colour: '#ffffff', position: 'bottom' } },
    g: { kind: 'look', from: { t: 0 }, to: { t: 1 }, params: { name: 'teal' } },
    h: { kind: 'look', from: { t: 1 }, to: { t: 2 }, params: { name: 'bw' } },
  };
  d.zooms = { z: { from: { t: 1 }, to: { t: 3 }, keys: [{ at: 0, scale: 4 }] } };
  d.audio = {
    music: { asset: 'song', offset: 0, level: -40, duck: 18, swell: 12, fadeInMs: 0, fadeOutMs: 10_000 },
    sfx: { x: { name: 'pop', at: { end: 0 }, volume: 0 } },
  };
  d.assets.song = { kind: 'audio', duration: 100 };
  d.ending = {
    fade_out: 3,
    audio_fade: 0.6,
    card: { seconds: 0.5, text: 'c'.repeat(80), colour: '#000' },
    follow: { text: 'f'.repeat(40), seconds: 6 },
    logo: { text: 'l'.repeat(30), place: 'bottom_centre' },
  };
});

test('the lowering is what the engine reads', () => {
  const file = join(fixtures, 'lowered.json');
  // A few small ones for the engine: some with their parts moved.
  const some = good.filter((doc) => doc.effects && Object.keys(doc.effects).length > 1).slice(0, 12);
  const made = [example('podcast-clip'), example('ai-hook-first'), everything, ...some].map((doc) => {
    const small = changed(doc, (d) => (d.captions.words = Object.fromEntries(Object.entries(d.captions.words).slice(0, 6))));
    return lower(small).clip;
  });
  const text = `[\n${made.map((clip) => JSON.stringify(clip)).join(',\n')}\n]\n`;
  if (process.env.UPDATE) writeFileSync(file, text);
  assert.deepEqual(made, JSON.parse(readFileSync(file, 'utf8')));
});

test('clean voice is lowered as it was chosen, and nothing is said when it is off', () => {
  const heard = (voice: EditDoc['audio']) => {
    const d = structuredClone(good[0]!);
    d.audio = voice;
    const parsed = parseEditDoc(d);
    assert.ok(parsed.ok);
    return toClipFile(parsed.doc, source).clip.voice;
  };
  assert.deepEqual(heard({ voice: { clean: 'strong' } }), { clean: 'strong', level: false });
  assert.deepEqual(heard({ voice: { level: true } }), { clean: 'off', level: true });
  assert.equal(heard({ voice: { clean: 'off', level: false } }), undefined);
  assert.equal(heard(undefined), undefined);
  const d = structuredClone(good[0]!);
  d.audio = { voice: { clean: 'loud' as 'light' } };
  assert.equal(parseEditDoc(d).ok, false);
});

test('where the faces are on the frame goes with its framing, so that the preview keeps off them as the export does', () => {
  const face = { x: 432, y: 121, width: 216, height: 212 };
  const doc = changed(example('podcast-clip'), (d) => {
    Object.values(d.framing)[0]!.faces = [face];
  });
  assert.deepEqual(lower(doc).clip.parts[0]!.faces, [face]);
  assert.equal('faces' in lower(example('podcast-clip')).clip.parts[0]!, false);
  const off = changed(doc, (d) => {
    Object.values(d.framing)[0]!.faces = [{ ...face, x: 2000 }];
  });
  assert.equal(parseEditDoc(off, { reorder: true }).ok, false);
});

test('what a person typed, wherever it lands in the clip file, is in a field the render takes as words and not as a path', () => {
  const checked = readFileSync(new URL('../../../crates/step/src/checked.rs', import.meta.url), 'utf8');
  const words = [...checked.match(/PROSE: \[&str; \d+\] = \[([^\]]*)\]/)![1]!.matchAll(/"(\w+)"/g)].map((found) => found[1]!);
  for (const typed of ['~2x faster', '/etc/passwd']) {
    // Every field of a document that takes any text.
    const doc = changed(example('podcast-clip'), (d) => {
      const [from, to] = [{ t: 1 }, { t: 3 }];
      d.motion = { m1: { kind: 'side_text', from, to, text: typed, sub: typed } };
      for (const framing of Object.values(d.framing)) framing.speaker = typed;
      const [first, second] = Object.values(d.captions.words);
      first!.text = typed;
      second!.show = typed;
      d.captions.keywords = [typed];
      d.title = { lines: [typed], highlight: [], short: typed };
      d.texts = { hook: { kind: 'text', from: { t: 0 }, to: { t: 2 }, x: 0.5, y: 0.2, text: typed } };
      d.ending = { card: { seconds: 2, text: typed }, follow: { text: typed }, logo: { text: typed } };
    });
    const found = new Set<string>();
    const walk = (value: unknown, field: string) => {
      if (value === typed) found.add(field);
      else if (value && typeof value === 'object') for (const [name, item] of Object.entries(value)) walk(item, Array.isArray(value) ? field : name);
    };
    walk(lower(doc).clip, '');
    assert.deepEqual([...found].sort(), ['keywords', 'lines', 'short', 'speaker', 'sub', 'text']);
    assert.deepEqual([...found].filter((field) => !words.includes(field)), []);
  }
});

test('a clip opened in the editor groups its words as its first render did, unless "Edit my video" made it', () => {
  const first = readClipFileAt(new URL('../../captions/test/fixtures/podcast.json', import.meta.url).pathname);
  const captions = (clip: ClipFile) => createScene(clip, styles).shown.filter((one) => one.kind === 'caption').map((one) => one.text);
  const doc = fromClipFile(first, 'e1', { duration: 3600, width: 1920, height: 1080, fps: 25 })!;
  const opened = toClipFile(doc, { ...source, duration: 3600 }).clip;
  assert.equal(opened.recipe!.name, 'edit');
  assert.deepEqual(captions(opened), captions(first));
  // The mark of "Edit my video" goes from its document to what is drawn, and no change can put it there or take it away.
  const ours = toClipFile({ ...doc, tightened: true }, { ...source, duration: 3600 }).clip;
  assert.equal(ours.recipe!.tightened, true);
  assert.notDeepEqual(captions(ours), captions(first));
  assert.equal(applyPatch(doc, { tightened: true }, { reorder: true }).ok, false);
});
