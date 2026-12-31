// Shared by the test files.
import assert from 'node:assert/strict';
import { setTimeout as sleep } from 'node:timers/promises';
import { config } from '../lib/client.mjs';

export const cfg = config();

/** More than any test job should cost, so that the tests do not depend on the API's prices. */
export const START = Number(process.env.SEC_START_CREDITS || 1000);

/** The answer must be a refusal (4xx), never a success and never a crash. */
export function refused(response, what, statuses) {
  const fine = statuses ? statuses.includes(response.status) : response.status >= 400 && response.status < 500;
  assert.ok(fine, `${what}: expected ${statuses ? statuses.join(' or ') : 'a 4xx'}, got ${response.status} ${response.text.slice(0, 200)}`);
}

export function accepted(response, what) {
  assert.ok(response.ok, `${what}: expected success, got ${response.status} ${response.text.slice(0, 200)}`);
}

/** Configuration a test cannot do without. Missing: the test fails (a security suite must not pass by skipping). */
export function need(t, value, message) {
  if (value) return true;
  if (cfg.allowSkips) {
    t.skip(message);
    return false;
  }
  assert.fail(`${message} (or set SEC_ALLOW_SKIPS=1 to skip)`);
}

/** What the API asked the fake Modal to start for this job. */
export async function startCall(jobId) {
  for (let tries = 0; tries < 50; tries++) {
    const calls = await (await fetch(`${cfg.fakeModal}/__calls`)).json();
    const call = calls.find((one) => one.payload.jobId === jobId);
    if (call) return call;
    await sleep(100);
  }
  return null;
}
