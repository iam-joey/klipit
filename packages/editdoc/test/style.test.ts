import assert from 'node:assert/strict';
import { test } from 'node:test';
import { applyPatch, parseStyle, stylePatch, styleOf, type EditDoc, type TemplateStyle } from '../src/index.ts';
import { changed, example } from './helpers.ts';

const clip = () =>
  changed(example('podcast-clip'), (doc) => {
    doc.captions.anim = 'popin';
    doc.ending = { fade_out: 0.5, follow: { text: 'Follow' } };
    doc.zooms = { z1: { from: { t: 1 }, to: { t: 3 }, keys: [{ at: 0, scale: 1.4 }] }, z2: { from: { t: 5 }, to: { t: 7 }, keys: [{ at: 0, scale: 1 }, { at: 1, scale: 1.2 }] } };
    delete doc.effects;
    delete doc.look;
  });

const applied = (doc: EditDoc, style: TemplateStyle): EditDoc => {
  const made = applyPatch(doc, stylePatch(doc, style), { reorder: true });
  assert.ok(made.ok, JSON.stringify(!made.ok && made.errors));
  return made.doc;
};

test('a template puts its captions, look, close-ups, ending and title on a clip and leaves the rest', () => {
  const doc = clip();
  const after = applied(doc, { captions: { style: 'big_word', place: 'middle' }, look: { name: 'warm', strength: 0.4 }, zoom: 1.2, ending: { fade_out: 1 }, title: 'off' });
  assert.equal(after.captions.style, 'big_word');
  assert.equal(after.captions.place, 'middle');
  assert.equal(after.captions.anim, undefined);
  assert.deepEqual(after.captions.words, doc.captions.words);
  assert.deepEqual(after.look, { name: 'warm', strength: 0.4 });
  assert.deepEqual(after.zooms!.z1!.keys, [{ at: 0, scale: 1.2 }]);
  assert.deepEqual(after.zooms!.z2!.keys, [{ at: 0, scale: 1 }, { at: 1, scale: 1.2 }]);
  assert.deepEqual(after.ending, { fade_out: 1 });
  assert.equal(after.title, undefined);
  assert.deepEqual(after.video, doc.video);
});

test('putting it on again changes nothing, and what it leaves unsaid stays', () => {
  const style: TemplateStyle = { captions: { style: 'big_word' }, look: { name: 'none' }, zoom: 1.6, ending: {} };
  const once = applied(clip(), style);
  assert.deepEqual(stylePatch(once, style), {});
  assert.equal(once.ending, undefined);
  assert.ok(once.title);
  const doc = clip();
  assert.deepEqual(applied(doc, { zoom: 1 }).zooms, {});
  assert.deepEqual(applied(doc, { zoom: 1 }).ending, doc.ending);
});

test('a look over the whole video takes the place of looks for stretches of it', () => {
  const doc = changed(clip(), (d) => {
    d.effects = { e1: { kind: 'look', from: { t: 0 }, to: { t: 2 }, params: { name: 'bw' } }, e2: { kind: 'shake', from: { t: 0 }, to: { t: 1 } } };
  });
  const after = applied(doc, { look: { name: 'teal' } });
  assert.deepEqual(Object.keys(after.effects!), ['e2']);
  assert.equal(after.look!.name, 'teal');
});

test("a clip's own style can be saved and put on another", () => {
  const style = styleOf(clip());
  assert.deepEqual(style, { captions: { style: clip().captions.style, anim: 'popin' }, zoom: 1.4, ending: { fade_out: 0.5, follow: { text: 'Follow' } } });
  assert.ok(parseStyle(style).ok);
});

test('only the listed settings, within their limits, are a template', () => {
  for (const bad of [
    {},
    null,
    { words: {} },
    { captions: { style: 'bold', words: {} } },
    { captions: { style: '../x' } },
    { look: { name: 'sepia' } },
    { zoom: 3 },
    { ending: { card: { seconds: 60 } } },
    { ending: { logo: { image: '/etc/passwd' } } },
    { title: 'My title' },
    JSON.parse('{"__proto__": {"a": 1}}'),
  ])
    assert.equal(parseStyle(bad).ok, false, JSON.stringify(bad));
  assert.ok(parseStyle({ captions: { style: 'bold', off: true } }).ok);
});
