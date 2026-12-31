// Whole-system review, round 2 (docs/security/system-review-round2.md). Fails today.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { check } from '../lib/config.mjs';

test('M3: an engine deployed with a paid proxy cannot go with an API that quotes without it', () => {
  const { problems } = check({ DOMAIN: 'app.clipkit.test', MODAL_PROXY_SECRET: 'clipkit-proxy', YOUTUBE_PROXY: 'false', PROXY_COST_TO_USER: 'on' }, 'staging');
  assert.ok(problems.some((line) => line.includes('YOUTUBE_PROXY')), `not said: ${JSON.stringify(problems)}`);
});

// deploy.sh makes the engine's secrets anew with --force, so a price added to them by hand is gone at the next deploy.
test('M3: the proxy price the API quotes with is the one the engine charges with', () => {
  assert.match(readFileSync(new URL('../lib/deploy.mjs', import.meta.url), 'utf8'), /CLIPKIT_PROXY_USD_PER_GB/);
});
