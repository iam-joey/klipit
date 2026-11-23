import assert from 'node:assert/strict';
import { test } from 'node:test';
import { groupWords } from '../src/group.ts';
import type { CaptionWord } from '../src/timeline.ts';

const style = { words: 3, chars: 18, pause: 0.5 };
const snap = (seconds: number) => Math.round(seconds * 100) / 100;
const bounds = { parts: [{ start: 0, end: 10 }, { start: 10, end: 20 }], spans: [{ start: 0, end: 20 }] };
let clock = 0;
const word = (text: string, extra: Partial<CaptionWord> = {}): CaptionWord => {
  const start = (clock += 0.3);
  return { text, start, end: start + 0.2, speaker: null, part: 0, span: 0, ...extra };
};
const texts = (groups: ReturnType<typeof groupWords>) => groups.map((group) => group.words.map((one) => one.text).join(' '));
const group = (words: CaptionWord[], b = bounds) => groupWords(words, style, b, snap);

test('a group holds at most the words and characters the style allows', () => {
  clock = 0;
  assert.deepEqual(texts(group(['a', 'b', 'c', 'd', 'e'].map((text) => word(text)))), ['a b c', 'd e']);
  clock = 0;
  assert.deepEqual(texts(group(['international', 'cooperation', 'works'].map((text) => word(text)))), ['international', 'cooperation works']);
});

test('a group ends after punctuation, at a pause and when the speaker changes', () => {
  clock = 0;
  assert.deepEqual(texts(group([word('Well,'), word('that'), word('was.'), word('Then')])), ['Well,', 'that was.', 'Then']);
  clock = 0;
  const first = word('one');
  clock += 0.8;
  assert.deepEqual(texts(group([first, word('two')])), ['one', 'two']);
  clock = 0;
  assert.deepEqual(texts(group([word('a', { speaker: 'left' }), word('b', { speaker: 'right' }), word('c', { speaker: 'right' })])), ['a', 'b c']);
});

test('a group ends where the picture changes: at a new part and at a jump cut', () => {
  clock = 9.5;
  const words = [word('before'), word('the', { part: 1 }), word('cut', { part: 1 })];
  assert.deepEqual(texts(group(words)), ['before', 'the cut']);
  clock = 0;
  const jump = [word('x'), word('y', { span: 1 })];
  assert.deepEqual(texts(group(jump, { ...bounds, spans: [{ start: 0, end: 0.7 }, { start: 0.7, end: 20 }] })), ['x', 'y']);
});

test('a group appears just before its first word and stays a little after its last, but never past the next group or the picture changing', () => {
  clock = 1;
  const [a, b] = group([word('one.'), word('two')]);
  assert.equal(a!.start, snap(1.3 - 0.04));
  assert.ok(a!.end <= b!.start + 1e-9, 'does not run into the next one');
  clock = 9.4;
  const [last] = group([word('end')]);
  assert.equal(last!.end, 10, 'cut at the end of its part, which is a new picture');
  clock = 0;
  const [alone] = group([word('solo')]);
  assert.equal(alone!.end, snap(0.3 + 0.2 + 0.4));
});
