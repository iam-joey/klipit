// The preview and the export draw the same frame: headless Chrome (what the editor's preview draws with)
// against @napi-rs/canvas (what the export draws with). Skipped when there is no Chrome or the browser
// module is not built (`npm run build`). `npm run compare:browser` prints the numbers.
import assert from 'node:assert/strict';
import { existsSync } from 'node:fs';
import { join } from 'node:path';
import { test } from 'node:test';
import { compare, findChrome } from '../scripts/compare-browser.mjs';

const built = existsSync(join(import.meta.dirname, '../dist/browser.js'));

/** Differences are on 0-255 per channel after premultiplying alpha. Fonts and shapes are the same; the edges differ a little. */
const MOST = { meanFrame: 1.0, meanInk: 25, shareOver32: 0.2 };
/** One very small word is nearly all edge, so a larger share of its few pixels differs a little; over the whole frame it is the smallest difference of all. */
const SMALL = { tiny_word: { meanInk: 30, shareOver32: 0.3 } };

test('Chrome and the export draw the same frame within a small tolerance', { skip: !findChrome() ? 'no Chrome' : !built ? 'run npm run build first' : false, timeout: 120000 }, async () => {
  const rows = await compare();
  assert.ok(rows.length >= 10);
  for (const row of rows) {
    const most = { ...MOST, ...SMALL[row.style] };
    assert.ok(row.meanFrame <= most.meanFrame && row.meanInk <= most.meanInk && row.shareOver32 <= most.shareOver32, `${row.file} ${row.style} at ${row.seconds}: ${JSON.stringify(row)}`);
  }
});
