import assert from 'node:assert/strict';
import { test } from 'node:test';
import { MAX_BYTES, MOST_CUTS, MOST_LOOK_ITEMS, parseEditDoc, type EditDoc } from '../src/index.ts';
import { changed, example, lower, random, seeded } from './helpers.ts';

const errors = (value: unknown, options = { reorder: true }): string[] => {
  const parsed = parseEditDoc(value, options);
  return parsed.ok ? [] : parsed.errors.map((issue) => `${issue.path}: ${issue.message}`);
};

test('the examples are good, from an object or from text, and come back as a copy', () => {
  for (const name of ['podcast-clip', 'ai-hook-first'] as const) {
    const doc = example(name);
    assert.deepEqual(errors(doc), []);
    const parsed = parseEditDoc(JSON.stringify(doc), { reorder: true });
    assert.ok(parsed.ok);
    assert.deepEqual(parsed.doc, doc);
    assert.notEqual(parsed.doc, doc);
  }
});

test('moving a segment is only allowed when asked for', () => {
  const moved = example('ai-hook-first');
  assert.ok(parseEditDoc(moved, { reorder: true }).ok);
  assert.deepEqual(errors(moved, { reorder: false }), ['video.order: segments cannot be put in another order than the source has them']);
  assert.ok(!parseEditDoc(moved).ok, 'off unless asked for');
  assert.ok(parseEditDoc(example('podcast-clip')).ok);
});

test('everything wrong is refused, and says where', () => {
  const cases: [string, (doc: any) => void][] = [
    ['surprise: is not a known field', (d) => (d.surprise = 1)],
    ['video.segments.s1.path: is not a known field', (d) => (d.video.segments.s1.path = '/etc/passwd')],
    ['assets.main.url: is not a known field', (d) => (d.assets.main.url = 'https://example.com/x.mp4')],
    ['video.segments.s1.in: must be a number', (d) => (d.video.segments.s1.in = '4')],
    ['video.segments.s1.in: must be a number', (d) => (d.video.segments.s1.in = null)],
    ['video.segments.s1.out: must be a number', (d) => (d.video.segments.s1.out = Infinity)],
    ['video.segments.s1.out: must be a number', (d) => (d.video.segments.s1.out = NaN)],
    ['video.segments.s1.in: must be from 0', (d) => (d.video.segments.s1.in = -1)],
    ['captions.words.w1.text: must be at most 100', (d) => (d.captions.words.w1.text = 'a'.repeat(101))],
    ['captions.words.w1.text: has a character', (d) => (d.captions.words.w1.text = 'a\nb')],
    ['captions.words.w1.text: has a character', (d) => (d.captions.words.w1.text = 'a\ud800')],
    ['captions.words.w1.show: must not be empty', (d) => (d.captions.words.w1.show = '  ')],
    ['video.order: must have at most 500', (d) => (d.video.order = new Array(100_000).fill('s1'))],
    ['video.order: must have at least 1', (d) => (d.video.order = [])],
    ['video.order: names a segment twice', (d) => (d.video.order = ['s1', 's1', 's2'])],
    ['video.order: "s9" is not a segment', (d) => d.video.order.push('s9')],
    ['video.segments: two segments show the same moment', (d) => (d.video.segments.s2.in = 12)],
    ['video.segments.s2: must be at least', (d) => (d.video.segments.s2.out = 15.05)],
    ['video.segments.s2: reaches past the end', (d) => (d.video.segments.s2.out = 31)],
    ['video.segments.s2.asset: the video is cut from one source', (d) => (d.video.segments.s2.asset = 'broll1')],
    ['video.segments.s1.asset: "nothing" is not an asset', (d) => (d.video.segments.s1.asset = 'nothing')],
    ['framing.f1.layout: "gone" is not a layout', (d) => (d.framing.f1.layout = 'gone')],
    ['framing.f1.crop: reaches outside', (d) => (d.framing.f1.crop.picture.x = 1900)],
    ['framing.f1.faces.1: reaches outside the frame', (d) => (d.framing.f1.faces = [{ x: 0, y: 0, width: 200, height: 100 }, { x: 1000, y: 0, width: 200, height: 100 }])],
    ['framing.f1.faces.0: reaches outside the frame', (d) => (d.framing.f1.faces = [{ x: 0, y: d.canvas.height - 50, width: 200, height: 100 }])],
    ['framing.f1.crop.picture.x: must be a whole number', (d) => (d.framing.f1.crop.picture.x = 1.5)],
    ['framing.f2.at: another framing starts', (d) => (d.framing.f2.at = 0)],
    ['framing: must have at least 1', (d) => (d.framing = {})],
    ['captions.words.w1: ends before', (d) => (d.captions.words.w1.e = 0)],
    ['title.highlight: must name different words', (d) => (d.title.highlight = [40])],
    ['overlays.b1.asset: "gone" is not an asset', (d) => (d.overlays.b1.asset = 'gone')],
    ['overlays.b1.from.seg: "s9" is not a segment', (d) => (d.overlays.b1.from = { src: 3, seg: 's9' })],
    ['audio.music.asset: "main" is not audio', (d) => (d.audio.music.asset = 'main')],
    ['effects.e1.kind: must be one of', (d) => (d.effects.e1.kind = 'zoom')],
    ['effects.e1.params.filter: is not a known field', (d) => (d.effects.e1.params = { filter: 'movie=/etc/passwd' })],
    ['effects.e9.params: is missing', (d) => (d.effects.e9 = { kind: 'look', from: { t: 0 }, to: { t: 1 } })],
    ['effects.e9.params.emoji: is not in the right form', (d) => (d.effects.e9 = { kind: 'sticker', from: { t: 0 }, to: { t: 1 }, params: { emoji: '../x' } })],
    ['effects: a video has one progress bar', (d) => (d.effects.e9 = structuredClone(d.effects.e2))],
    ['effects: a video with a colour look over all of it', (d) => (d.effects.e9 = { kind: 'look', from: { t: 0 }, to: { t: 1 }, params: { name: 'bw' } })],
    ['zooms.z1.keys.0.scale: must be from 1 to 4', (d) => (d.zooms.z1.keys[0].scale = 40)],
    ['ending.card.image: is not a known field', (d) => (d.ending.card = { seconds: 2, image: '/etc/passwd' })],
    ['video.segments: "__proto__" is not an id', (d) => Object.defineProperty(d.video.segments, '__proto__', { value: d.video.segments.s1, enumerable: true })],
    ['captions.words: "constructor" is not an id', (d) => (d.captions.words.constructor = d.captions.words.w1)],
    ['id: is not in the right form', (d) => (d.id = '../up')],
    ['canvas.height: must be one of', (d) => (d.canvas.height = 4000)],
    ['version: was made by a newer version', (d) => (d.version = 2)],
    ['format: is not an edit document', (d) => (d.format = 'something')],
  ];
  const base = example('ai-hook-first');
  for (const [want, edit] of cases) {
    const found = errors(changed(base, edit as (doc: EditDoc) => void));
    assert.ok(found.some((line) => line.includes(want)), `${want} not in ${JSON.stringify(found)}`);
  }
});

test('hostile input is answered, never thrown at, and the answer is small', () => {
  for (const input of [null, undefined, 1, 'x', '[]', '{"format":"clipkit.edit"}', '{', [], {}, () => 1, '['.repeat(100_000), 'x'.repeat(MAX_BYTES + 1)]) assert.ok(errors(input).length >= 1);
  assert.ok(errors(' '.repeat(MAX_BYTES + 1))[0]!.includes('too big'));
  const many = changed(example('podcast-clip'), (d) => {
    for (let i = 0; i < 5000; i++) (d as unknown as Record<string, unknown>)[`k${i}`] = 'x'.repeat(100);
  });
  assert.equal(errors(many).length, 30);
  // A document whose words alone are over the size of a database row.
  const long = changed(example('podcast-clip'), (d) => {
    for (let i = 0; i < 25_000; i++) d.captions.words[`n${i}`] = { s: 1, e: 2, text: 'a'.repeat(90) };
  });
  assert.deepEqual(errors(long), [': the document is too big']);
  const trap = { format: 'clipkit.edit', get version(): number { throw new Error('boom'); } };
  assert.ok(errors(trap)[0]!.includes('boom'));
});

test('random damage to a document never makes the check throw', () => {
  const next = seeded(7);
  const junk: unknown[] = [null, -1, 0, 1e308, NaN, '', 'x', '__proto__', true, [], {}, [1, 2], { src: 1 }, { t: -5 }, 'a'.repeat(5000), 's1', 59.99];
  let refused = 0;
  for (let round = 0; round < 3000; round++) {
    const doc = structuredClone(random(round % 50)) as unknown as Record<string, any>;
    for (let hit = 0; hit <= next() * 3; hit++) {
      let at = doc;
      let keys = Object.keys(at);
      for (;;) {
        const key = keys[Math.floor(next() * keys.length)]!;
        const inner = at[key];
        if (typeof inner === 'object' && inner !== null && Object.keys(inner).length && next() < 0.7) {
          at = inner;
          keys = Object.keys(at);
          continue;
        }
        if (next() < 0.2) delete at[key];
        else at[next() < 0.1 ? 'extra' : key] = junk[Math.floor(next() * junk.length)];
        break;
      }
    }
    const parsed = parseEditDoc(doc, { reorder: next() < 0.5 });
    if (!parsed.ok) refused++;
    else assert.deepEqual(errors(parsed.doc), []);
  }
  assert.ok(refused > 1500, String(refused));
});

test('moving segments about is fine up to what an export can have open at once', () => {
  // `n` seconds of the source, played last first.
  const backwards = (n: number) =>
    changed(example('podcast-clip'), (d) => {
      const names = Array.from({ length: n }, (_, i) => `s${i}`);
      d.video = { order: [...names].reverse(), segments: Object.fromEntries(names.map((name, i) => [name, { asset: 'main', in: i * 2, out: i * 2 + 1 }])) };
      delete d.overlays;
      delete d.effects;
      delete d.zooms;
      delete d.audio;
    });
  assert.deepEqual(errors(backwards(8)), []);
  assert.deepEqual(errors(backwards(9)), ['video.order: segments are moved about too much']);
});

test('stickers and overlays are limited by what they cost to draw', () => {
  const stickers = (n: number, from: number, to: number) =>
    changed(example('podcast-clip'), (d) => {
      d.effects = Object.fromEntries(Array.from({ length: n }, (_, i) => [`k${i}`, { kind: 'sticker', from: { t: from }, to: { t: to }, params: { emoji: 'fire' } }]));
      delete d.look;
    });
  assert.deepEqual(errors(stickers(4, 0, 10)), []);
  assert.deepEqual(errors(stickers(5, 0, 1)), ['effects: at most 4 stickers can be on at once']);
  // Thirty pictures a second: a minute of sticker in all.
  assert.deepEqual(errors(stickers(4, 0, 15)), []);
  assert.deepEqual(errors(stickers(4, 0, 16)), ['effects: stickers can be on screen for 60 seconds in all']);
});

test('only so many colour looks, each on a part of the video', () => {
  const looks = (count: number) => {
    const d = example('podcast-clip');
    delete d.look;
    d.effects = Object.fromEntries(Array.from({ length: count }, (_, i) => [`l${i}`, { kind: 'look', from: { t: i }, to: { t: i + 0.5 }, params: { name: 'mono' } }]));
    return parseEditDoc(d);
  };
  assert.equal(looks(MOST_LOOK_ITEMS).ok, true);
  const over = looks(MOST_LOOK_ITEMS + 1);
  assert.ok(!over.ok && over.errors.some((e) => e.message.includes('colour looks')), JSON.stringify(over));
});

test('records of cuts have a reason, a stretch of their video and a limit', () => {
  const cut = { in: 12.2, out: 15, reason: 'pause' as const };
  const good = changed(example('podcast-clip'), (d) => {
    d.cuts = { c1: { ...cut, level: 'light' }, c2: { asset: 'main', in: 5, out: 5.4, reason: 'retake', level: 'strong', keep: true }, c3: { in: 16, out: 17, reason: 'hand' } };
    d.cutStrength = 'strong';
  });
  const parsed = parseEditDoc(good);
  assert.ok(parsed.ok, JSON.stringify(parsed));
  assert.deepEqual(parsed.doc.cuts, good.cuts);

  const bad = (doc: unknown) => {
    const answer = parseEditDoc(changed(example('podcast-clip'), (d) => Object.assign(d, doc)));
    assert.ok(!answer.ok, JSON.stringify(doc));
    return answer.errors[0]!.path;
  };
  assert.equal(bad({ cuts: { c1: { ...cut, reason: 'boring' } } }), 'cuts.c1.reason');
  assert.equal(bad({ cuts: { c1: { ...cut, level: 'hard' } } }), 'cuts.c1.level');
  assert.equal(bad({ cuts: { c1: { ...cut, out: 12.2 } } }), 'cuts.c1');
  assert.equal(bad({ cuts: { c1: { ...cut, out: 31 } } }), 'cuts.c1.out');
  assert.equal(bad({ cuts: { c1: { ...cut, asset: 'song' } } }), 'cuts.c1.asset');
  assert.equal(bad({ cuts: { c1: { ...cut, text: 'um' } } }), 'cuts.c1.text');
  assert.equal(bad({ cutStrength: 'off' }), 'cutStrength');
  assert.equal(bad({ cuts: Object.fromEntries(Array.from({ length: MOST_CUTS + 1 }, (_, i) => [`c${i}`, cut])) }), 'cuts');
});

test('cut records change nothing in what is drawn', () => {
  const plain = example('podcast-clip');
  const recorded = changed(plain, (d) => {
    d.cuts = { c1: { in: 12.2, out: 15, reason: 'pause', level: 'light' } };
    d.cutStrength = 'light';
  });
  assert.deepEqual(lower(recorded), lower(plain));
});

test('the starts of the files a video was joined from start at 0 and go forward', () => {
  const joined = changed(example('podcast-clip'), (d) => {
    d.takes = [0, 8, 20.5];
  });
  assert.ok(parseEditDoc(joined).ok);
  const bad = (takes: unknown) => {
    const answer = parseEditDoc(changed(example('podcast-clip'), (d) => Object.assign(d, { takes })));
    return answer.ok ? 'taken' : answer.errors[0]!.path;
  };
  for (const takes of [[0], [1, 2], [0, 5, 5], [0, 9, 4], [0, 1e6], [0, -1], 'one', Array.from({ length: 11 }, (_, i) => i)]) assert.match(String(bad(takes)), /^takes/, JSON.stringify(takes));
});
