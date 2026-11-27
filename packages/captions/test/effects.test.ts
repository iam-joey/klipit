import assert from 'node:assert/strict';
import { test } from 'node:test';
import { createScene, Problem, stickerNames } from '../src/index.ts';
import { peakOf, popScale, stickerLook } from '../src/effects.ts';
import { loadStickers } from '../src/node.ts';
import { canvas, changed, fixture, inkBox, styles } from './helpers.ts';

const FRAME = 1 / 30;

/** A podcast clip with an effect added; times are seconds of the source video, as the clip file keeps them. */
const withEffect = (effect: { kind: string; start: number; end: number; strength?: number; params?: Record<string, unknown> }) =>
  changed(fixture('podcast'), (copy) => {
    copy.effects = [effect];
  });

test('a clip with no effects is drawn exactly as before: the same stretches, the same keys', () => {
  const clip = fixture('podcast');
  const plain = createScene(clip, styles).changes();
  const none = createScene(changed(clip, (copy) => { copy.effects = []; }), styles).changes();
  assert.deepEqual(none, plain);
  // Effects that are the render's, not the captions', change nothing here.
  const zoomed = createScene(withEffect({ kind: 'zoom', start: clip.kept[0]!.start + 1, end: clip.kept[0]!.start + 2 }), styles).changes();
  assert.deepEqual(zoomed, plain);
});

test('the pop of an emphasised word jumps up fast, eases back and stays a little big', () => {
  assert.equal(popScale(1.3, -0.1), 1);
  assert.equal(popScale(1.3, 0), 1);
  assert.ok(Math.abs(popScale(1.3, 0.07) - 1.3) < 1e-9);
  assert.ok(popScale(1.3, 0.03) > 1.15 && popScale(1.3, 0.03) < 1.3, 'most of the way up in under half the rise');
  const late = popScale(1.3, 2);
  assert.ok(Math.abs(late - 1.12) < 1e-9, `${late}`);
  for (let t = 0.07; t < 0.22; t += 0.01) assert.ok(popScale(1.3, t + 0.01) <= popScale(1.3, t) + 1e-9, 'it only comes back down');
  assert.equal(peakOf({ kind: 'emphasis', start: 0, end: 1 }), 1.25);
  assert.equal(peakOf({ kind: 'emphasis', start: 0, end: 1, params: { scale: 1.5 } }), 1.5);
});

test('words said inside an emphasis pop in a colour and on the frames of the pop only; other words and groups are untouched', () => {
  const clip = fixture('podcast');
  const plain = createScene(clip, styles);
  const word = clip.words.find((w) => w.start > clip.kept[0]!.start + 1)!;
  const marked = createScene(withEffect({ kind: 'emphasis', start: word.start - 0.01, end: word.end + 0.01, params: { colour: '#ff0066' } }), styles);
  const before = marked.changes();
  const base = plain.changes();
  assert.ok(before.length > base.length, 'the pop needs a few pictures of its own');
  assert.ok(before.length < base.length + 12, `only a few: ${before.length - base.length}`);
  // The words before the pop are as they were.
  assert.equal(before[0]!.key, base[0]!.key);
  // At the end of the clip nothing differs.
  assert.equal(before.at(-1)!.key, base.at(-1)!.key);
  // Drawn: the pop is bigger than the settled word, and the colour is the effect's.
  const at = marked.shown.find((s) => s.kind === 'caption' && s.words.some((w) => w.toLowerCase().startsWith(word.text.toLowerCase().replace(/\W/g, '').slice(0, 3))))!;
  const t0 = (at.start + at.end) / 2;
  const settled = canvas();
  marked.draw(settled.ctx, t0 + 0.2);
  const pop = canvas();
  const popAt = marked.changes().find((c) => c.key.includes('#ff0066') && c.key !== marked.keyAt(t0 + 0.4))!;
  marked.draw(pop.ctx, popAt.start);
  assert.ok(inkBox(pop.ctx)!.x1 > 0 && inkBox(settled.ctx)!.x1 > 0);
});

test('an emphasis can be given its own size; a bigger one draws a bigger word', () => {
  const clip = fixture('podcast');
  const word = clip.words.find((w) => w.start > clip.kept[0]!.start + 1)!;
  const draw = (scale: number) => {
    const scene = createScene(withEffect({ kind: 'emphasis', start: word.start - 0.01, end: word.end + 0.01, params: { scale } }), styles);
    const when = scene.changes().filter((c) => c.key.includes('|') && /\d\.\d+#/.test(c.key));
    const c = canvas();
    scene.draw(c.ctx, when[0]!.start + 0.05);
    return inkBox(c.ctx)!;
  };
  const small = draw(1.05);
  const big = draw(1.6);
  assert.ok(big.y1 - big.y0 > small.y1 - small.y0, `${JSON.stringify(big)} against ${JSON.stringify(small)}`);
});

test('a sticker pops up over the captions, wobbles upright, holds, and goes', async () => {
  const clip = fixture('podcast');
  // After the hook title has gone, so that only the captions and the sticker are on screen.
  const start = clip.kept[0]!.start + 4.5;
  const art = await loadStickers(['fire']);
  const scene = createScene(withEffect({ kind: 'sticker', start, end: start + 1.4, params: { emoji: 'fire' } }), styles, { stickers: art });
  const stickers = scene.shown.filter((s) => s.kind === 'sticker');
  assert.equal(stickers.length, 1);
  assert.ok(Math.abs(stickers[0]!.start - 4.5) < FRAME && Math.abs(stickers[0]!.end - 5.9) < FRAME);
  // Nothing before it and nothing after it that was not there already.
  const bare = createScene(clip, styles);
  const same = (t: number) => scene.keyAt(t) === bare.keyAt(t);
  assert.ok(same(4.0) && same(6.1));
  assert.ok(!same(4.6) && !same(5.4));
  // Fully grown it is a 260 pixel picture just over the captions zone, in the middle: look at the rows between the title and the captions.
  const between = (ctx: ReturnType<typeof canvas>['ctx'], from: number, to: number) => {
    const { data } = ctx.getImageData(0, from, 1080, to - from);
    let box: { x0: number; x1: number; y0: number; y1: number } | null = null;
    for (let y = 0; y < to - from; y++) {
      for (let x = 0; x < 1080; x++) {
        if (data[(y * 1080 + x) * 4 + 3]! <= 40) continue;
        box = box ? { x0: Math.min(box.x0, x), x1: Math.max(box.x1, x + 1), y0: Math.min(box.y0, y + from), y1: Math.max(box.y1, y + from + 1) } : { x0: x, x1: x + 1, y0: y + from, y1: y + from + 1 };
      }
    }
    return box;
  };
  const captions = stickers[0]!.zone;
  const drawn = canvas();
  scene.draw(drawn.ctx, 5.4);
  const held = between(drawn.ctx, 700, captions.y)!;
  assert.ok(held.x1 - held.x0 > 200 && held.x1 - held.x0 < 300, JSON.stringify(held));
  assert.ok(Math.abs((held.x0 + held.x1) / 2 - 540) < 20 && held.y1 <= captions.y, JSON.stringify(held));
  assert.equal(between(canvas().ctx, 700, captions.y), null);
  // It can be put where the effect says.
  const placed = createScene(changed(clip, (copy) => { copy.effects = [{ kind: 'sticker', start, end: start + 1.4, params: { emoji: 'fire', at: [0.25, 0.5], size: 0.1 } }]; }), styles, { stickers: art });
  const moved = canvas();
  placed.draw(moved.ctx, 5.4);
  const small = between(moved.ctx, 700, captions.y)!;
  assert.ok(Math.abs((small.x0 + small.x1) / 2 - 270) < 15 && Math.abs((small.y0 + small.y1) / 2 - 960) < 15 && small.x1 - small.x0 < 120, JSON.stringify(small));
  // The pop-up is small at first and overshoots.
  assert.ok(stickerLook(0.02, 1.4).scale < 0.4);
  assert.ok(Math.max(...[0.1, 0.15, 0.2].map((t) => stickerLook(t, 1.4).scale)) > 1.02);
  assert.equal(stickerLook(0.8, 1.4).scale, 1);
  assert.ok(stickerLook(1.399, 1.4).scale < 0.05);
});

test('a sticker whose end is inside a cut is shown for the kept time that is left, and dropped when too little is', async () => {
  const art = await loadStickers(['fire']);
  const sticker = (start: number, end: number) =>
    createScene(
      changed(fixture('podcast'), (copy) => {
        copy.kept = [{ start: 121.13, end: 130 }, { start: 135, end: 140 }];
        copy.effects = [{ kind: 'sticker', start, end, params: { emoji: 'fire' } }];
      }),
      styles,
      { stickers: art },
    ).shown.filter((s) => s.kind === 'sticker');
  // 128 to 133: the cut starts at 130, which is 8.87 seconds into the clip.
  const clamped = sticker(128, 133);
  assert.equal(clamped.length, 1);
  assert.ok(Math.abs(clamped[0]!.start - 6.87) < FRAME && Math.abs(clamped[0]!.end - 8.87) < FRAME, JSON.stringify(clamped[0]));
  // 129.8 to 133: 0.2 seconds are kept, which is not worth a sticker.
  assert.equal(sticker(129.8, 133).length, 0);
  assert.equal(sticker(131, 134).length, 0);
});

test('a sticker that does not exist is a plain problem that names the ones that do', async () => {
  const clip = withEffect({ kind: 'sticker', start: 11, end: 12, params: { emoji: 'dragon' } });
  assert.deepEqual(stickerNames(clip), ['dragon']);
  await assert.rejects(loadStickers(['dragon']), (error: unknown) => error instanceof Problem && /dragon/.test(error.message) && /fire/.test(error.fix ?? ''));
  assert.throws(() => createScene(clip, styles), (error: unknown) => error instanceof Problem && error.code === 'bad_input');
});

/** The columns of the picture that hold the pop's colour (#ff0066), and those that hold the light fill of the other words (white, in this style). */
function columns(ctx: ReturnType<typeof canvas>['ctx'], rows: [number, number]) {
  const { data } = ctx.getImageData(0, rows[0], 1080, rows[1] - rows[0]);
  const pop = new Set<number>();
  const other = new Set<number>();
  for (let i = 0; i < data.length; i += 4) {
    const [r, g, b, a] = [data[i]!, data[i + 1]!, data[i + 2]!, data[i + 3]!];
    if (a < 250) continue;
    const x = (i / 4) % 1080;
    if (r > 235 && g < 40 && b > 80 && b < 125) pop.add(x);
    else if (g > 150) other.add(x);
  }
  return { pop, other };
}

test('an emphasised word keeps its room on both sides through the whole pop: it never runs into the words round it', () => {
  const clip = fixture('podcast');
  const word = clip.words.find((w) => w.text === 'going')!;
  const scene = createScene(withEffect({ kind: 'emphasis', start: word.start - 0.01, end: word.end + 0.01, params: { scale: 1.6, colour: '#ff0066' } }), styles);
  const group = scene.shown.find((s) => s.kind === 'caption' && s.words.join(' ') === "I'm going to teach")!;
  const rows: [number, number] = [group.zone.y, group.zone.y + group.zone.height];
  let popped = 0;
  for (let t = group.start; t < group.end; t += FRAME / 2) {
    const drawn = canvas();
    scene.draw(drawn.ctx, t);
    const { pop, other } = columns(drawn.ctx, rows);
    if (pop.size === 0) continue;
    popped++;
    const [left, right] = [Math.min(...pop), Math.max(...pop)];
    // Not one pixel of another word's fill between the ends of the pop, and a clear gap either side of it.
    const inside = [...other].filter((x) => x >= left && x <= right);
    assert.equal(inside.length, 0, `t=${t.toFixed(3)}: ${inside.length} columns of other words inside the pop`);
    const before = Math.max(-Infinity, ...[...other].filter((x) => x < left));
    const after = Math.min(Infinity, ...[...other].filter((x) => x > right));
    assert.ok(left - before >= 6 && after - right >= 6, `t=${t.toFixed(3)}: gaps ${left - before} and ${after - right}`);
  }
  assert.ok(popped > 10, 'the word was on screen coloured');
});

test('a pop puts one to four words in capitals in the caption font where the effect says, slaps on and goes, and is drawn by the captions library', () => {
  const clip = fixture('gaming');
  const start = clip.kept[0]!.start + 3;
  const pop = (params: Record<string, unknown>) => changed(clip, (copy) => { copy.effects = [{ kind: 'pop', start, end: start + 0.9, params }]; });
  const scene = createScene(pop({ text: 'hits wall', at: [0.5, 0.55] }), styles);
  const pops = scene.shown.filter((s) => s.kind === 'pop');
  assert.equal(pops.length, 1);
  assert.deepEqual(pops[0]!.words, ['HITS', 'WALL']);
  assert.ok(Math.abs(pops[0]!.start - 3) < FRAME && Math.abs(pops[0]!.end - 3.9) < FRAME);
  // Nothing before it and nothing after it that was not there already.
  const bare = createScene(clip, styles);
  assert.ok(scene.keyAt(2.5) === bare.keyAt(2.5) && scene.keyAt(4.2) === bare.keyAt(4.2));
  assert.ok(scene.keyAt(3.4) !== bare.keyAt(3.4));
  // The box round what the pop adds to what the clip draws at that moment.
  const added = (made: ReturnType<typeof createScene>, t: number) => {
    const [a, b] = [canvas(), canvas()];
    made.draw(a.ctx, t);
    bare.draw(b.ctx, t);
    const [x, y] = [a.ctx.getImageData(0, 0, 1080, 1920).data, b.ctx.getImageData(0, 0, 1080, 1920).data];
    let box: { x0: number; y0: number; x1: number; y1: number } | null = null;
    for (let i = 0; i < 1080 * 1920; i++) {
      if (Math.abs(x[i * 4 + 3]! - y[i * 4 + 3]!) <= 40) continue;
      const [px, py] = [i % 1080, Math.floor(i / 1080)];
      box = box ? { x0: Math.min(box.x0, px), y0: Math.min(box.y0, py), x1: Math.max(box.x1, px + 1), y1: Math.max(box.y1, py + 1) } : { x0: px, y0: py, x1: px + 1, y1: py + 1 };
    }
    return box;
  };
  // Held, it is centred where it was put and no wider than 84% of the frame.
  const box = added(scene, 3.45)!;
  assert.ok(Math.abs((box.x0 + box.x1) / 2 - 540) < 30 && Math.abs((box.y0 + box.y1) / 2 - 0.55 * 1920) < 60, JSON.stringify(box));
  assert.ok(box.x1 - box.x0 < 0.84 * 1080 + 4, JSON.stringify(box));
  // Four long words wrap to fit; they stay inside the width.
  const long = createScene(pop({ text: 'bhai yeh kya hua tha', at: [0.5, 0.5], size: 0.7 }), styles);
  const wrapped = added(long, 3.45)!;
  assert.ok(wrapped.x1 - wrapped.x0 <= 0.7 * 1080 + 4, JSON.stringify(wrapped));
  // It is not drawn for text that is empty.
  assert.equal(createScene(pop({ text: '  ' }), styles).shown.filter((s) => s.kind === 'pop').length, 0);
});
