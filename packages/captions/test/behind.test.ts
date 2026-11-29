// Words behind the speaker: the place, the two layers of pictures the export is given, and what is done where the clip's matte is poor.
import assert from 'node:assert/strict';
import { mkdtempSync, readFileSync, existsSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
import { createScene, type ClipFile, type Recipe, type Rect } from '../src/index.ts';
import { renderClip } from '../src/node.ts';
import { canvas, changed, fixture, inkBox, styles } from './helpers.ts';

const FACE: Rect = { x: 380, y: 420, width: 320, height: 420 };
const behind = (matte: ClipFile['matte'], recipe: Partial<Recipe> = {}): ClipFile =>
  changed(fixture('podcast'), (copy) => {
    copy.recipe = { name: 'x', captions: { place: 'behind', anim: 'onebyone' }, title: { mode: 'bar' }, ...recipe };
    copy.captions.style = 'giant_caps';
    for (const part of copy.parts) part.faces = [FACE];
    if (matte) copy.matte = matte;
  });
const captions = (clip: ClipFile) => createScene(clip, styles).shown.filter((shown) => shown.kind === 'caption');

test('with a matte the words go across the picture at the height of the head, behind the speaker, and the title stays in front', () => {
  const scene = createScene(behind({ poor: [] }), styles);
  assert.equal(scene.layered, true);
  const words = scene.shown.filter((shown) => shown.kind === 'caption');
  assert.ok(words.length > 0 && words.every((shown) => shown.behind === true));
  assert.ok(scene.shown.filter((shown) => shown.kind === 'title').every((shown) => shown.behind === undefined));
  // The room is the picture's width less a margin and is not moved off the face: the face is inside it.
  const zone = words[0]!.zone;
  assert.ok(zone.width > 1000 && zone.x > 0 && zone.y <= FACE.y && zone.y + zone.height >= FACE.y + FACE.height, JSON.stringify(zone));
  // The two layers are told apart: a moment with a caption has a picture behind, and the title is in the front picture only.
  const at = words[0]!.start + 0.01;
  assert.notEqual(scene.keyAt(at, 'behind'), '');
  assert.ok(!scene.keyAt(at, 'front').includes(scene.keyAt(at, 'behind')));
  assert.deepEqual(scene.keyAt(at).split(';').sort(), [...scene.keyAt(at, 'front').split(';'), ...scene.keyAt(at, 'behind').split(';')].filter(Boolean).sort());
  const { ctx } = canvas();
  scene.draw(ctx, at, 'behind');
  const ink = inkBox(ctx)!;
  assert.ok(ink.x1 - ink.x0 > 400, `the word is ${ink.x1 - ink.x0} wide`);
});

test('with no matte, or where it is poor, the words keep clear of the face and nothing is behind', () => {
  const none = createScene(behind(undefined), styles);
  assert.equal(none.layered, false);
  const overlaps = (a: Rect, b: Rect) => a.y < b.y + b.height && b.y < a.y + a.height;
  for (const shown of none.shown.filter((one) => one.kind === 'caption')) assert.ok(!overlaps(shown.zone, FACE), JSON.stringify(shown.zone));
  // Poor for the first seconds only: the words said then are placed clear of the face, the later ones go behind.
  const some = captions(behind({ poor: [[0, 3]] }));
  const [early, late] = [some.filter((shown) => shown.start < 3), some.filter((shown) => shown.start >= 3)];
  assert.ok(early.length > 0 && late.length > 0);
  assert.ok(early.every((shown) => shown.behind === undefined && !overlaps(shown.zone, FACE)));
  assert.ok(late.every((shown) => shown.behind === true));
});

test('the export is given the pictures behind the speaker as a list of their own, and a clip with none is one list as it always was', async () => {
  const out = mkdtempSync(join(tmpdir(), 'captions-behind-'));
  const made = await renderClip(behind({ poor: [] }), styles, join(out, 'a'), { fps: 30 });
  assert.ok(made.behind && made.behind.length > 0);
  const total = (frames: { start: number; end: number }[]) => frames.reduce((sum, frame) => sum + frame.end - frame.start, 0);
  assert.ok(Math.abs(total(made.behind) - total(made.frames)) < 1e-6, 'both lists cover the clip');
  const named = made.behind.find((frame) => frame.file !== 'blank.png')!;
  assert.match(named.file, /^b\d{4}\.png$/);
  assert.ok(existsSync(join(out, 'a', named.file)));
  assert.deepEqual(JSON.parse(readFileSync(join(out, 'a', 'list.json'), 'utf8')).behind, made.behind);
  const plain = await renderClip(behind(undefined), styles, join(out, 'b'), { fps: 30 });
  assert.equal(plain.behind, undefined);
  assert.equal('behind' in JSON.parse(readFileSync(join(out, 'b', 'list.json'), 'utf8')), false);
});

test('the red wall starts at the top of the picture behind the speaker, and is where it always was in every other place', () => {
  const wall = (place: 'behind' | 'banner', matte: ClipFile['matte']) =>
    changed(behind(matte, { captions: { place, anim: 'fullline' } }), (copy) => {
      copy.captions.style = 'red_wall';
    });
  const { ctx } = canvas();
  const inkOf = (clip: ClipFile) => {
    const scene = createScene(clip, styles);
    const shown = scene.shown.find((one) => one.kind === 'caption')!;
    scene.draw(ctx, shown.start + 0.01);
    return { ink: inkBox(ctx)!, zone: shown.zone };
  };
  // Behind the speaker: the block hangs from the top of its room (the picture), not from its middle.
  const top = inkOf(wall('behind', { poor: [] }));
  assert.ok(top.ink.y0 - top.zone.y < 0.2 * top.zone.height, `the wall starts ${top.ink.y0 - top.zone.y} into a room ${top.zone.height} tall`);
  // The style file itself still says the middle, which is what every other place draws with: a clip made in it before looks as it did.
  assert.equal(styles.get('red_wall').caption.anchor, 0.5);
  // (And with no matte the words are in the banner's room, clear of the face, as they were before there was a place behind the speaker.)
  const banner = inkOf(wall('banner', undefined));
  assert.deepEqual(banner.zone, inkOf(wall('behind', undefined)).zone);
});
