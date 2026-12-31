// Kept parts in an order that is not the source's: every word, title, sticker and card must still be drawn, where its moment now plays.

import assert from 'node:assert/strict';
import { test } from 'node:test';
import { createScene, leadOf, played, type ClipFile } from '../src/index.ts';
import { captionWords, partRuns, timeline } from '../src/timeline.ts';
import { changed, fixture, styles } from './helpers.ts';

const close = (got: number, want: number, what = '') => assert.ok(Math.abs(got - want) < 1e-6, `${what} ${got} is not ${want}`);

test('the clock follows the order of the list, not of the source', () => {
  // 20 to 26 plays first, then 10 to 14.
  const time = timeline([{ start: 20, end: 26 }, { start: 10, end: 14 }]);
  assert.equal(time.duration, 10);
  close(time.outTime(22), 2);
  close(time.outTime(12), 8);
  close(time.outTime(20), 0);
  close(time.outTime(26), 6, 'the last moment of a part is in it');
  close(time.outTime(14), 10);
  close(time.outTime(17), 0, 'cut out: where the next moment of the source plays');
  close(time.outTime(5), 6);
  close(time.outTime(99), 6, 'after everything: where the last moment of the source ends');
  assert.equal(time.spanAt(12), 1);
});

test('a stretch plays as its first unbroken run', () => {
  const time = timeline([{ start: 20, end: 26 }, { start: 10, end: 14 }]);
  assert.deepEqual(time.keptSpan(11, 13), { start: 7, end: 9 });
  // Over both parts and the whole clip: the two runs touch on the clip's clock, so it is one.
  assert.deepEqual(time.keptSpan(10, 26), { start: 0, end: 10 });
  // Across the cut in the source the two halves are far apart on the clock: only the first is given.
  assert.deepEqual(time.keptSpan(13, 22), { start: 0, end: 2 });
  assert.equal(time.run(13, 22)!.from, 20);
  assert.equal(time.run(13, 22)!.whole, false);
  assert.equal(time.keptSpan(15, 18), null);
});

test('a part plays wherever its moments are', () => {
  const clip = changed(fixture('podcast'), (copy) => {
    copy.parts = [{ ...copy.parts[0]!, start: 0 }, { ...copy.parts[0]!, start: 15 }, { ...copy.parts[0]!, start: 40 }];
    copy.kept = [{ start: 20, end: 26 }, { start: 10, end: 18 }];
  });
  assert.deepEqual(partRuns(clip, timeline(clip.kept)), [{ part: 1, start: 0, end: 6 }, { part: 0, start: 6, end: 11 }, { part: 1, start: 11, end: 14 }]);
});

/** The podcast clip cut in three at pauses between words, and played last part first. */
const source = fixture('podcast');
const edges = (() => {
  const { start, end } = source.kept[0]!;
  const last = source.kept[source.kept.length - 1]!.end;
  const near = (at: number) => source.words.find((word, index) => word.end > at && (source.words[index + 1]?.start ?? last) >= word.end)!.end;
  const [a, b] = [near(start + (end - start) / 3), near(start + (2 * (last - start)) / 3)];
  return [start, a, b, last];
})();
const cutInThree = (order: number[]): ClipFile =>
  changed(source, (copy) => {
    copy.kept = order.map((n) => ({ start: edges[n]!, end: edges[n + 1]! }));
    delete copy.recipe;
    copy.effects = [];
  });

test('no caption is lost when parts are moved, and each is where its words now play', () => {
  const straight = cutInThree([0, 1, 2]);
  const moved = cutInThree([2, 0, 1]);
  const words = captionWords(moved);
  assert.deepEqual(words.map((word) => word.text).sort(), captionWords(straight).map((word) => word.text).sort());
  assert.ok(words.every((word, index) => index === 0 || word.start >= words[index - 1]!.start - 1e-9), 'in the order they play');

  const shown = (clip: ClipFile) => createScene(clip, styles).shown.filter((item) => item.kind === 'caption');
  const said = (clip: ClipFile) => shown(clip).flatMap((item) => item.words.map((word) => word.toLowerCase()));
  assert.deepEqual(said(moved).sort(), said(straight).sort());
  // Every caption is the same as before, on screen as long (to a frame or two), and only its place on the clip's clock has moved; those next to the
  // two cuts may differ.
  const before = shown(straight);
  const changed = shown(moved).filter((item) => !before.some((one) => one.words.join(' ') === item.words.join(' ') && Math.abs(one.end - one.start - (item.end - item.start)) < 0.07));
  assert.ok(changed.length <= 4, JSON.stringify(changed.map((item) => [item.words.join(' '), item.start, item.end])));
  const captions = shown(moved).sort((a, b) => a.start - b.start);
  // The first words on screen are the first words of the part that plays first.
  const first = moved.words.find((word) => word.start >= edges[2]!)!;
  assert.ok(captions[0]!.start < 0.5 && captions[0]!.words.join(' ').toLowerCase().includes(first.text.toLowerCase().replace(/[.,!?]$/, '')), JSON.stringify(captions[0]));
});

test('a sticker and the title are still drawn when their moments moved', () => {
  const moved = changed(cutInThree([2, 0, 1]), (copy) => {
    copy.effects = [{ kind: 'emphasis', start: edges[0]! + 1, end: edges[0]! + 2, strength: 1, params: {} } as never];
  });
  const scene = createScene(moved, styles);
  assert.ok(scene.shown.some((item) => item.kind === 'title' && item.start < 0.5));
  assert.ok(scene.shown.some((item) => item.kind === 'caption' && item.start > edges[3]! - edges[2]!));
});

test('a clip that opens with its best moment still does when its parts were moved', () => {
  const clip = changed(cutInThree([2, 0, 1]), (copy) => {
    copy.recipe = { name: 'studio', best_first: true };
    copy.best_moment = { start: edges[1]! + 1, end: edges[1]! + 6, by: 'rules' } as never;
  });
  assert.ok(leadOf(clip), 'there is a lead');
  const out = played(clip);
  assert.ok(out.kept[0]!.end < edges[0]!, 'the made-up seconds of the lead lie before all of the source the clip uses');
  assert.equal(captionWords(out).length, captionWords(clip).length + captionWords(out).filter((word) => word.span === 0).length);
});
