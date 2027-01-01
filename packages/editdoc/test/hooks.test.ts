import assert from 'node:assert/strict';
import { test } from 'node:test';
import { applyPatch, hookPatch, hookText, openingPatch, parseEditDoc, toClipFile, type EditDoc } from '../src/index.ts';
import { example, source } from './helpers.ts';

const base = () => example('podcast-clip');

const after = (doc: EditDoc, patch: object): EditDoc => {
  const made = applyPatch(doc, patch);
  assert.ok(made.ok, made.ok ? '' : JSON.stringify(made.errors));
  return made.doc;
};

test('the hook words are a few words on the first seconds, drawn by the export', () => {
  const doc = after(base(), hookPatch(base(), '  Nobody tells\u202e you this '));
  assert.deepEqual(doc.texts!.hook!.text, 'Nobody tells you this');
  const lowered = toClipFile(doc, source);
  assert.deepEqual(lowered.clip.hook_words, { text: 'Nobody tells you this', seconds: 2 });
  assert.deepEqual(lowered.unsupported, toClipFile(base(), source).unsupported);
  assert.deepEqual(after(doc, hookPatch(doc, '')).texts ?? {}, {});
  assert.equal(hookText('one two three four five six seven eight nine ten'), 'one two three four five six seven eight');
  assert.ok([...hookText('a'.repeat(200))].length === 60);
});

test('hook words longer, later or elsewhere than allowed are refused', () => {
  const item = { kind: 'text', text: 'Wait for it', from: { t: 0 }, to: { t: 2 }, x: 0.5, y: 0.2 };
  const bad = [{ ...item, to: { t: 4 } }, { ...item, from: { t: 1 } }, { ...item, text: 'a b c d e f g h i' }, { ...item, text: '   ' }, { ...item, to: { end: 0 } }, { ...item, kind: 'image', asset: 'main' }];
  for (const hook of bad) assert.equal(parseEditDoc({ ...base(), texts: { hook } }).ok, false, JSON.stringify(hook));
  assert.equal(parseEditDoc({ ...base(), texts: { hook: item } }).ok, true);
});

test('opening with the best moment names it for the engine only when it is switched on', () => {
  const doc: EditDoc = { ...base(), opening: { start: 12, end: 18 } };
  assert.equal(toClipFile(doc, source).clip.best_moment, undefined);
  const on = after(doc, openingPatch(doc, true));
  const { clip } = toClipFile(on, source);
  assert.deepEqual(clip.best_moment, { start: 12, end: 18, by: 'manual' });
  assert.equal(clip.recipe!.best_first, true);
  assert.equal(after(on, openingPatch(on, false)).opening!.first, undefined);
  assert.deepEqual(openingPatch(base(), true), {});
  for (const opening of [{ start: 5, end: 5 }, { start: 1, end: 40 }]) assert.equal(parseEditDoc({ ...base(), opening }).ok, false);
});
