import assert from 'node:assert/strict';
import { describe, it } from 'node:test';
import { newUser } from '../lib/client.mjs';
import { accepted, refused } from './helpers.mjs';

async function funded(times) {
  const user = await newUser('credit');
  const upload = await user.upload();
  const request = user.jobRequest({ type: 'upload', key: upload.key });
  const estimate = await user.post('/api/jobs/estimate', request);
  accepted(estimate, 'estimate');
  const price = estimate.body.credits;
  assert.ok(Number.isInteger(price) && price > 0, `the estimate is not a positive whole number: ${price}`);
  await user.setCredits(Math.ceil(price * times));
  return { user, request, price };
}

describe('credits (M1, M2, M4, U5)', () => {
  it('refuses a job when there is not enough', async () => {
    const { user, request } = await funded(0);
    refused(await user.post('/api/jobs', request), 'a job with no credits', [402, 403]);
    assert.equal((await user.credits()).balance, 0);
  });

  it('holds no more than the balance when many jobs start at once', async () => {
    const { user, request, price } = await funded(2);
    const answers = await Promise.all(Array.from({ length: 15 }, () => user.post('/api/jobs', request)));
    const started = answers.filter((one) => one.ok);
    assert.ok(started.length <= 2, `credits for 2 jobs started ${started.length}`);
    for (const one of answers) assert.ok(one.ok || [402, 403, 409, 429].includes(one.status), `unexpected answer ${one.status} ${one.text.slice(0, 100)}`);
    const credits = await user.credits();
    assert.ok(credits.balance >= 0, `negative balance ${credits.balance}`);
    assert.ok((credits.held ?? 0) <= price * 2, `more held than there is: ${credits.held}`);
    await Promise.all(started.map((one) => user.del(`/api/jobs/${one.body.jobId}`)));
  });

  it('gives a hold back once on cancel, however often cancel is asked', async () => {
    const { user, request, price } = await funded(1);
    const job = await user.post('/api/jobs', request);
    accepted(job, 'a job');
    refused(await user.post('/api/jobs', request), 'a second job on the same credits', [402, 403, 409, 429]);
    await Promise.all(Array.from({ length: 8 }, () => user.del(`/api/jobs/${job.body.jobId}`)));
    const credits = await user.credits();
    assert.equal(credits.balance, price, 'cancel before any work changes the balance');
    assert.equal(credits.held ?? 0, 0, 'the hold was not released');
    accepted(await user.post('/api/jobs', request), 'the credits can be used again');
  });

  it('has a limit on waiting jobs', async (t) => {
    const { user, request } = await funded(100);
    const answers = await Promise.all(Array.from({ length: 30 }, () => user.post('/api/jobs', request)));
    const started = answers.filter((one) => one.ok);
    await Promise.all(started.map((one) => user.del(`/api/jobs/${one.body.jobId}`)));
    t.diagnostic(`${started.length} of 30 accepted`);
    assert.ok(started.length < 30, 'one person can queue 30 jobs at once (no per-user cap)');
  });
});
