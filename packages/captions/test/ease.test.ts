import assert from 'node:assert/strict';
import { test } from 'node:test';
import { clamp, easeOutCubic, smoothstep } from '../src/ease.ts';

test('clamp holds a value between 0 and 1, or between the limits it is given', () => {
  assert.equal(clamp(-3), 0);
  assert.equal(clamp(0.4), 0.4);
  assert.equal(clamp(7), 1);
  assert.equal(clamp(15, 2, 10), 10);
});

test('smoothstep and the cubic ease-out run from 0 to 1, and smoothstep stays inside it', () => {
  assert.equal(smoothstep(0), 0);
  assert.equal(smoothstep(0.5), 0.5);
  assert.equal(smoothstep(1), 1);
  assert.equal(smoothstep(-1), 0);
  assert.equal(smoothstep(2), 1);
  assert.equal(easeOutCubic(0), 0);
  assert.equal(easeOutCubic(1), 1);
  assert.ok(easeOutCubic(0.25) > 0.5);
});
