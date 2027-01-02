import assert from 'node:assert/strict';
import { test } from 'node:test';
import { groupWords, pointOf } from '../src/group.ts';
import type { CaptionWord } from '../src/timeline.ts';

const style = { words: 3, chars: 18, pause: 0.5 };
const snap = (seconds: number) => Math.round(seconds * 100) / 100;
const bounds = { parts: [{ part: 0, start: 0, end: 10 }, { part: 1, start: 10, end: 20 }], spans: [{ start: 0, end: 20 }] };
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

test('in word mode each spoken word has its own group, with the words before it, and two groups are never on screen together', () => {
  const words = (n: number) => {
    clock = 0;
    return Array.from({ length: n }, (_, i) => word(`w${i}`));
  };
  const run = (n: number, size: number) => groupWords(words(n), { ...style, words: size, mode: 'word' }, bounds, snap);
  assert.deepEqual(texts(run(4, 1)), ['w0', 'w1', 'w2', 'w3']);
  assert.deepEqual(texts(run(4, 2)), ['w0', 'w0 w1', 'w1 w2', 'w2 w3']);
  assert.deepEqual(texts(run(5, 3)), ['w0', 'w0 w1', 'w0 w1 w2', 'w1 w2 w3', 'w2 w3 w4']);
  const groups = run(12, 3);
  for (const [index, one] of groups.entries()) {
    assert.equal(one.at.text, `w${index}`);
    if (groups[index + 1]) assert.ok(one.end <= groups[index + 1]!.start + 1e-9, `group ${index} ends before the next starts`);
  }
});

test('in word mode a sentence is not cut by its length, but still by punctuation, pauses and the picture changing', () => {
  clock = 0;
  const groups = groupWords([word('so'), word('long,'), word('then'), word('more')], { words: 2, chars: 4, pause: 0.5, mode: 'word' }, bounds, snap);
  assert.deepEqual(texts(groups), ['so', 'so long,', 'then', 'then more']);
});

test('a word that is said very quickly after the last still gets no overlap', () => {
  clock = 0;
  const quick = [0, 0.1, 0.15, 0.4].map((start, index) => ({ text: `q${index}`, start, end: start + 0.05, speaker: null, part: 0, span: 0 }));
  const groups = groupWords(quick, { words: 1, chars: 20, pause: 0.5, mode: 'word' }, bounds, snap);
  for (const [index, one] of groups.entries()) if (groups[index + 1]) assert.ok(one.end <= groups[index + 1]!.start + 1e-9);
});

test('in pairs no word is left by itself where its sentence can keep it company', () => {
  const paired = (words: CaptionWord[]) => texts(groupWords(words, { ...style, pairs: true }, bounds, snap));
  const said = (line: string, extra: Partial<CaptionWord> = {}) => line.split(' ').map((text) => word(text, extra));
  clock = 0;
  // Four words in threes would leave one: a full group gives it company.
  assert.deepEqual(paired(said('we start it now')), ['we start', 'it now']);
  // A short group takes it; a sentence's end is never crossed.
  clock = 0;
  assert.deepEqual(paired(said('Well, that was. Then we left.')), ['Well, that was.', 'Then we left.']);
  clock = 0;
  assert.deepEqual(paired(said('Stop. Now go.')), ['Stop.', 'Now go.']);
  // Over a jump cut the joined group stays until its last word's part is over.
  clock = 0;
  const jump = [word('so'), word('here', { span: 1 })];
  const [joined, ...rest] = groupWords(jump, { ...style, pairs: true }, { ...bounds, spans: [{ start: 0, end: 0.55 }, { start: 0.55, end: 20 }] }, snap);
  assert.equal(rest.length, 0);
  assert.ok(joined!.end >= jump[1]!.end);
});

test('in pairs of two at a time a long word may stand alone, and a short one may not', () => {
  const two = (line: string) => texts(groupWords(line.split(' ').map((text) => word(text)), { words: 2, chars: 16, pause: 0.5, pairs: true }, bounds, snap));
  clock = 0;
  assert.deepEqual(two('the wrong audience'), ['the wrong', 'audience']);
  clock = 0;
  assert.deepEqual(two('tell them now'), ['tell them', 'now']);
  clock = 0;
  assert.deepEqual(texts(groupWords([word('tell'), word('them'), word('now')], { words: 2, chars: 16, pause: 0.5, pairs: true, over: true }, bounds, snap)), ['tell them now']);
});

test('a word joins another group only within the words and characters of the style, but for the clean look', () => {
  const grouped = (line: string, extra: { chars?: number; over?: boolean } = {}) => {
    clock = 0;
    return texts(groupWords(line.split(' ').map((text) => word(text)), { ...style, pairs: true, ...extra }, bounds, snap));
  };
  // The three before leave no room for it, so it takes one of theirs.
  assert.deepEqual(grouped('we start it now'), ['we start', 'it now']);
  // Three with no room before it and three after: a fourth is never shown.
  assert.deepEqual(grouped('one two three. so we go on'), ['one two three.', 'so we', 'go on']);
  // Too many characters together: the word stays by itself.
  assert.deepEqual(grouped('international cooperation', { chars: 18 }), ['international', 'cooperation']);
  assert.deepEqual(grouped('international cooperation', { chars: 18, over: true }), ['international cooperation']);
});

test('the word a line is about is a number, else its longest word that says something', () => {
  assert.equal(pointOf(['I', 'studied', '9', 'years']), 2);
  assert.equal(pointOf(['three', 'big', 'exams']), 0);
  assert.equal(pointOf(['your', 'comfort', 'zone']), 1);
  assert.equal(pointOf(['aap', 'apne', 'career']), 2);
  assert.equal(pointOf(['and', 'you', "don't"]), -1);
});
