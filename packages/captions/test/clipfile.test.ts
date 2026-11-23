import assert from 'node:assert/strict';
import { test } from 'node:test';
import { readClipFile } from '../src/clipfile.ts';
import { fixture } from './helpers.ts';

test('a clip id that is a path is refused: it names the clip\'s caption folder', () => {
  const good = fixture('podcast');
  assert.equal(readClipFile(good).id, good.id);
  assert.equal(readClipFile({ ...good, id: '3-kai-waited-13-years-für-日本語' }).id, '3-kai-waited-13-years-für-日本語');
  for (const id of ['../../x', 'a/b', '..', '.', 'a\\b', 'x\0y', 'x\ny', 'a:b', 'x'.repeat(201)]) {
    assert.throws(() => readClipFile({ ...good, id }), /not a plain name/, JSON.stringify(id));
  }
});
