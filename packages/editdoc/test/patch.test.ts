import assert from 'node:assert/strict';
import { test } from 'node:test';
import { applyPatch, commit, history, merge, redo, undo, type History } from '../src/index.ts';
import { example, seeded } from './helpers.ts';

const doc = () => example('podcast-clip');
const body = (h: History) => ({ ...h.doc, rev: 0 });
const must = (changed: ReturnType<typeof commit>): History => {
  assert.ok(changed.ok, JSON.stringify(!changed.ok && changed.errors));
  return changed.history;
};

test('a patch changes what it names, and undo and redo are exact', () => {
  const start = history(doc());
  const split = { video: { segments: { s1: { out: 7 }, s3: { asset: 'main', in: 7, out: 12.2 } }, order: ['s1', 's3', 's2'] } };
  const one = must(commit(start, split, 'split'));
  assert.equal(one.doc.rev, 1);
  assert.deepEqual(one.doc.video.order, ['s1', 's3', 's2']);
  assert.equal(start.doc.video.segments.s1!.out, 12.2, 'the old document is not changed');
  const two = must(commit(one, { title: null, captions: { words: { w1: { show: 'MOST' } } } }, 'words', 'ai'));
  assert.equal(two.doc.title, undefined);
  const back = undo(undo(two));
  assert.deepEqual(body(back), body(start));
  assert.equal(back.doc.rev, 4, 'undo is a new revision');
  assert.deepEqual(body(redo(redo(back))), body(two));
  assert.equal(undo(start), start);
  assert.equal(redo(two), two);
});

test('a change that would break the document is refused and leaves no trace', () => {
  const start = history(doc());
  const bad: unknown[] = [
    null,
    [],
    'x',
    { rev: 9 },
    { id: 'other' },
    { version: 1 },
    { format: null },
    { video: null },
    { video: { segments: { s1: null } } },
    { video: { order: ['s2', 's1'] } },
    { extra: 1 },
    JSON.parse('{"video":{"segments":{"__proto__":{"asset":"main","in":0,"out":1}}}}'),
    { a: { b: { c: { d: { e: { f: { g: { h: { i: { j: 1 } } } } } } } } } },
    JSON.parse(`${'{"a":'.repeat(20_000)}1${'}'.repeat(20_000)}`),
    { captions: { words: Object.fromEntries(Array.from({ length: 300_000 }, (_, i) => [`k${i}`, 1])) } },
  ];
  for (const patch of bad) {
    const changed = commit(start, patch, 'bad');
    assert.ok(!changed.ok, JSON.stringify(patch)?.slice(0, 100));
  }
  assert.ok(applyPatch(start.doc, { video: { order: ['s2', 's1'] } }, { reorder: true }).ok);
  assert.equal(({} as Record<string, unknown>).asset, undefined);
});

test('the inverse of any merge patch takes it back', () => {
  const next = seeded(3);
  const value = (depth: number): unknown => (depth < 3 && next() < 0.4 ? object(depth + 1) : [1, 'a', true, [1, 2]][Math.floor(next() * 4)]);
  const object = (depth: number): Record<string, unknown> => Object.fromEntries(Array.from({ length: 1 + Math.floor(next() * 3) }, () => [`k${Math.floor(next() * 5)}`, value(depth)]));
  const holes = (from: Record<string, unknown>): Record<string, unknown> =>
    Object.fromEntries(Object.entries(from).map(([key, v]) => [key, next() < 0.3 ? null : typeof v === 'object' && !Array.isArray(v) ? holes(v as Record<string, unknown>) : v]));
  for (let round = 0; round < 2000; round++) {
    const before = object(0);
    const copy = structuredClone(before);
    const patch = holes(object(0));
    const { doc: after, inverse } = merge(before, patch);
    assert.deepEqual(merge(after, inverse).doc, before, JSON.stringify({ before, patch }));
    assert.deepEqual(before, copy);
  }
});
