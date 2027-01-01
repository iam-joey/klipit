import assert from 'node:assert/strict';
import { test } from 'node:test';
import { branded } from '../src/styles.ts';
import { styles } from './helpers.ts';

test('a brand look takes the place of the style font and colours, and nothing else', () => {
  const plain = styles.get('bold');
  const made = branded(plain, { font: 'Inter Bold', text: '#101010', accent: '#ff5500' });
  assert.deepEqual([made.caption.font, made.title.font, made.caption.colour, made.caption.keyword!.colour], ['Inter Bold', 'Inter Bold', '#101010', '#ff5500']);
  assert.equal(made.caption.size, plain.caption.size);
  // A title in a box keeps the colours that read on the box; one without takes the brand's. The style itself is not changed.
  assert.deepEqual([made.title.colour, made.title.highlight], [plain.title.colour, plain.title.highlight]);
  const bare = branded({ ...plain, title: { ...plain.title, box: null } }, { text: '#101010', accent: '#ff5500' }).title;
  assert.deepEqual([bare.colour, bare.highlight], ['#101010', '#ff5500']);
  assert.equal(styles.get('bold').caption.font, 'League Gothic');
  assert.equal(branded(plain, undefined), plain);
});
