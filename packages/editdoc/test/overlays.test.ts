import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import {
  applyPatch, FONTS, insertBrollPatch, layout, logoPatch, MOST_OVERLAY_PIECES, parseEditDoc, removeOverlayPatch, swapBrollPatch, toClipFile, type EditDoc, type Patch,
} from '../src/index.ts';
import { example, source } from './helpers.ts';

const holding = { ...source, file: (asset: string) => asset.startsWith('broll') || asset === 'brand_logo' };
const overlaysOf = (doc: EditDoc) => {
  const made = toClipFile(doc, holding);
  return { overlays: made.clip.overlays ?? [], unsupported: made.unsupported.filter((one) => one.startsWith('overlays')) };
};
const applied = (doc: EditDoc, patch: Patch): EditDoc => {
  const made = applyPatch(doc, patch, { reorder: true });
  assert.ok(made.ok, JSON.stringify(!made.ok && made.errors));
  return made.doc;
};

test('an overlay whose file the server holds is lowered to the source, and any other is said to be unsupported', () => {
  const doc = example('podcast-clip');
  const { overlays, unsupported } = overlaysOf(doc);
  assert.deepEqual(unsupported, []);
  assert.deepEqual(overlays, [{ asset: 'broll1', kind: 'video', start: 9.9, end: 11.9, fit: 'cover', rect: { x: 90, y: 260, width: 900, height: 506 } }]);
  assert.deepEqual(toClipFile(doc, source).unsupported.filter((one) => one.startsWith('overlays')), ['overlays.b1']);
  doc.overlays!.b1!.volume = 1;
  assert.deepEqual(overlaysOf(doc).unsupported, ['overlays.b1.volume']);
});

test('over moved segments each part carries on in the asset where the last one stopped', () => {
  const doc = example('podcast-clip');
  doc.video.order = ['s2', 's1'];
  doc.overlays = { b1: { asset: 'broll1', in: 1, from: { t: 7 }, to: { t: 11 } } };
  const { overlays } = overlaysOf(doc);
  assert.equal(overlays.length, 2);
  const first = overlays[0]!;
  assert.deepEqual([first.start, first.end, first.from], [22, 23.6, 1]);
  assert.ok(Math.abs(overlays[1]!.from! - (1 + first.end - first.start)) < 1e-9 && overlays[1]!.start === 4, JSON.stringify(overlays));
});

test('the brand logo goes over the whole video, in a corner, at the size and opacity asked', () => {
  const doc = applied(example('podcast-clip'), logoPatch(example('podcast-clip'), { width: 400, height: 200 }, { place: 'bottom_left', size: 0.2, opacity: 0.8 }));
  assert.deepEqual(doc.overlays!.brand_logo, { asset: 'brand_logo', from: { t: 0 }, to: { end: 0 }, fit: 'contain', rect: { x: 48, y: 1764, width: 216, height: 108 }, opacity: 0.8 });
  const logo = overlaysOf(doc).overlays.filter((one) => one.asset === 'brand_logo');
  assert.deepEqual(logo.map((one) => [one.kind, one.start, one.end, one.from]), [['image', 4, 23.6, undefined]]);
  // A tall one is held to a quarter of the frame's height.
  const tall = logoPatch(doc, { width: 100, height: 4000 }) as { overlays: { brand_logo: { rect: { width: number; height: number } } } };
  assert.equal(tall.overlays.brand_logo.rect.height, 480);
});

test('b-roll is swapped over the same words, and taken off, each in one patch', () => {
  let doc = example('podcast-clip');
  doc.assets.broll_pexels_1 = { kind: 'video', width: 1080, height: 1920, duration: 9, fps: 30 };
  doc.overlays!.b1 = { asset: 'broll_pexels_1', from: { src: 9.9 }, to: { src: 11.9 }, in: 2 };
  const asset = { kind: 'video' as const, width: 1080, height: 1920, duration: 5, fps: 25 };
  assert.equal(swapBrollPatch(doc, 'b1', 'broll_pixabay_2', asset, 6), null);
  assert.equal(swapBrollPatch(doc, 'b1', 'main', asset, 2), null);
  doc = applied(doc, swapBrollPatch(doc, 'b1', 'broll_pixabay_2', asset, 2)!);
  assert.deepEqual(doc.overlays!.b1, { asset: 'broll_pixabay_2', from: { src: 9.9 }, to: { src: 11.9 }, in: 0 });
  assert.deepEqual(removeOverlayPatch(doc), { overlays: { b1: null } });
  assert.deepEqual(removeOverlayPatch(applied(doc, removeOverlayPatch(doc, 'b1'))), {});
});

test('overlays are held to what one export can read', () => {
  const doc = example('podcast-clip');
  const with_ = (count: number) => {
    doc.overlays = Object.fromEntries(Array.from({ length: count }, (_, i) => [`o${i}`, { asset: 'broll1', from: { t: i * 0.3 }, to: { t: i * 0.3 + 0.2 } }]));
    return parseEditDoc(doc);
  };
  assert.ok(with_(MOST_OVERLAY_PIECES).ok);
  const over = with_(MOST_OVERLAY_PIECES + 1);
  assert.ok(!over.ok && over.errors.some((e) => e.path === 'overlays'), JSON.stringify(over));
});

test('a brand look names only fonts that come with the captions, and colours', () => {
  assert.deepEqual(FONTS, Object.keys(JSON.parse(readFileSync(new URL('../../captions/fonts/fonts.json', import.meta.url), 'utf8'))));
  const doc = example('podcast-clip');
  doc.brand = { font: 'League Gothic', accent: '#ff5500', text: '#fff' };
  assert.deepEqual(toClipFile(applied(example('podcast-clip'), { brand: doc.brand }), source).clip.recipe!.brand, doc.brand);
  for (const brand of [{ font: 'Comic Sans' }, { accent: 'red' }, { accent: 'url(https://example.com)' }, { image: 'x' }]) {
    assert.ok(!applyPatch(example('podcast-clip'), { brand }).ok, JSON.stringify(brand));
  }
});

test('b-roll added by hand starts on the asked moment, stays with its words, and ends with the shot at the latest', () => {
  const doc = example('podcast-clip');
  const asset = { kind: 'video' as const, width: 1080, height: 1920, duration: 9, fps: 30 };
  const lay = layout(doc, { frames: false });
  const [first] = lay.segments;
  const added = applied(doc, insertBrollPatch(doc, 'broll_up_1', asset, 1)!);
  assert.deepEqual(added.overlays!.ins1, { asset: 'broll_up_1', from: { src: first!.in + 1, seg: first!.id }, to: { src: first!.in + 3.5, seg: first!.id }, in: 0, fit: 'cover', volume: 0 });
  assert.deepEqual(overlaysOf(added).unsupported, []);
  assert.ok(overlaysOf(added).overlays.some((one) => one.asset === 'broll_up_1'));
  // A second one takes the next name; near the end of a shot it is cut short, and with no room there is none.
  const again = applied(added, insertBrollPatch(added, 'broll_up_1', asset, first!.end - 1, { corner: true })!);
  const small = again.overlays!.ins2!;
  assert.ok((small.to as { src: number }).src <= first!.out && small.rect!.width < 540, JSON.stringify(small));
  assert.equal(insertBrollPatch(doc, 'broll_up_1', asset, first!.end - 0.2), null);
  assert.equal(insertBrollPatch(doc, 'broll_up_1', asset, lay.duration), null);
  assert.equal(insertBrollPatch(doc, 'broll_up_1', asset, -1), null);
  assert.equal(insertBrollPatch(doc, 'main', asset, 1), null);
  assert.equal(insertBrollPatch(doc, 'broll_up_1', { ...asset, kind: 'image' }, 1), null);
});
