import { test } from 'node:test';
import assert from 'node:assert/strict';
import { inFlightFor } from '../src/node.ts';

test('the pictures in flight are limited by their bytes: all 8 for the usual and the quick look, 4 for 4K, never under 3', () => {
  assert.equal(inFlightFor(540, 960), 8);
  assert.equal(inFlightFor(1080, 1920), 8);
  assert.equal(inFlightFor(2160, 3840), 4);
  assert.equal(inFlightFor(4000, 8000), 3);
  assert.equal(inFlightFor(1, 1), 8);
});
