import assert from 'node:assert/strict';
import { test } from 'node:test';
import { captionWords, timeline } from '../src/timeline.ts';
import { changed, fixture } from './helpers.ts';

test('the clip runs on its own clock: the kept parts end to end', () => {
  const time = timeline([{ start: 10, end: 14 }, { start: 20, end: 26 }]);
  assert.equal(time.duration, 10);
  assert.deepEqual(time.spans, [{ start: 0, end: 4 }, { start: 4, end: 10 }]);
  assert.equal(time.outTime(12), 2);
  assert.equal(time.outTime(22), 6);
  assert.equal(time.outTime(17), 4, 'a moment that was cut out lands where the cut closes');
  assert.equal(time.outTime(5), 0);
  assert.equal(time.outTime(99), 10);
  assert.equal(time.spanAt(12), 0);
  assert.equal(time.spanAt(17), -1);
});

test('a stretch that a cut runs into is clamped to what is kept, unless too little is left', () => {
  const time = timeline([{ start: 10, end: 14 }, { start: 20, end: 26 }]);
  const kept = (start: number, end: number, expected: [number, number] | null) => {
    const span = time.keptSpan(start, end);
    if (expected === null) return assert.equal(span, null, `${start} to ${end}`);
    assert.ok(span && Math.abs(span.start - expected[0]) < 1e-9 && Math.abs(span.end - expected[1]) < 1e-9, `${start} to ${end}: ${JSON.stringify(span)}`);
  };
  kept(11, 13, [1, 3]);
  kept(12, 22, [2, 6]); // across a cut it runs through
  kept(12, 18, [2, 4]); // an end inside the cut ends where the picture before it ends
  kept(16, 23, [4, 7]); // a start inside the cut starts where the picture after it starts
  kept(13.8, 18, null); // 0.2 seconds are left: cut out
  kept(15, 18, null); // cut out altogether
  kept(11, 11.2, [1, 1.2]); // a short one that no cut touched stays
  kept(25.8, 26.02, [9.8, 10]); // a hair past the end is not a cut
});

test('only the words inside the kept parts are captioned, with their fixes', () => {
  const clip = changed(fixture('podcast'), (copy) => {
    copy.kept = [{ start: 121.13, end: 130 }, { start: 135, end: 140 }];
    const second = copy.words.find((word) => word.start > 122)!;
    second.fix = { change: 'text', text: 'f***' };
    const third = copy.words.find((word) => word.start > second.start)!;
    third.fix = { change: 'removed' };
  });
  const words = captionWords(clip);
  assert.ok(words.every((word, index) => index === 0 || word.start >= words[index - 1]!.start), 'in order');
  assert.ok(words.every((word) => word.end <= 9 + 5 + 1e-9 && word.start >= 0));
  assert.ok(words.some((word) => word.text === 'f***'));
  const said = clip.words.filter((word) => (word.start >= 121.13 - 0.02 && word.start < 130) || (word.start >= 135 - 0.02 && word.start < 140));
  assert.equal(words.length, said.length - 1, 'the removed word is left out, the cut-out ones too');
  assert.ok(words.some((word) => word.span === 1) && words.some((word) => word.span === 0));
});

test('a word takes who is talking from the part it falls in', () => {
  const words = captionWords(fixture('podcast'));
  const speakers = new Set(words.map((word) => word.speaker));
  assert.deepEqual([...speakers].sort(), [null, 'right']);
  const right = words.find((word) => word.speaker === 'right')!;
  assert.ok(right.start > 131.69 - 121.13 - 0.1);
});
