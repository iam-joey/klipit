// The engine's signed events: forged, replayed, moved to another job, out of order.
import assert from 'node:assert/strict';
import { before, describe, it } from 'node:test';
import { Client, clip, newUser, sendEvent, sign, usage } from '../lib/client.mjs';
import { accepted, cfg, need, refused, START, startCall } from './helpers.mjs';

describe('engine events (H1-H5, M2, M3, M5)', () => {
  let user, victim;

  before(async () => {
    [user, victim] = await Promise.all([newUser('events'), newUser('victim', { credits: START })]);
  });

  /** Ends what an earlier (failed) test left behind, so that its hold does not fail the next one. */
  async function cancelAll(who) {
    const list = await who.get('/api/jobs');
    const open = (list.body?.jobs ?? []).filter((job) => job.status === 'queued' || job.status === 'running');
    for (const job of open) {
      await who.del(`/api/jobs/${job.jobId ?? job.id}`);
      // As the engine would: its next event learns of the cancel, which frees the person's place among the running.
      if (cfg.eventsSecret) await sendEvent(job.jobId ?? job.id, { seq: 999999, type: 'step_started', step: 'fetch' });
    }
  }

  async function freshJob(who = user, credits = START) {
    await cancelAll(who);
    await who.setCredits(credits);
    return (await who.newJob()).id;
  }

  /** A job for someone who has exactly what it is estimated to cost. */
  async function tightJob() {
    await cancelAll(user);
    await user.setCredits(START);
    const upload = await user.upload();
    const estimate = await user.post('/api/jobs/estimate', user.jobRequest({ type: 'upload', key: upload.key }));
    accepted(estimate, 'estimate');
    await user.setCredits(estimate.body.credits);
    return (await user.newJob(upload)).id;
  }

  async function state(id, who = user) {
    const [job, credits] = await Promise.all([who.job(id), who.credits()]);
    accepted(job, 'reading the job');
    return { status: job.body.status, clips: job.body.clips?.length ?? 0, balance: credits.balance, held: credits.held ?? 0, links: (job.body.clips ?? []).map((one) => one.downloadUrl ?? '') };
  }

  const ready = (t) => need(t, cfg.eventsSecret, 'set SEC_EVENTS_SECRET to the API\'s events secret');

  it('tells the engine the right things (E7)', async (t) => {
    if (!cfg.fakeModal) return t.skip('no fake Modal: the start call cannot be seen');
    const id = await freshJob();
    const call = await startCall(id);
    assert.ok(call, 'the fake Modal got no start call: is MODAL_START_URL pointing at it?');
    if (cfg.modalToken) assert.equal(call.authorization, `Bearer ${cfg.modalToken}`);
    else assert.match(call.authorization, /^Bearer .{16,}$/, 'no bearer token on the start call');
    assert.equal(call.payload.userId && String(call.payload.userId), user.id);
    assert.equal(call.payload.r2Prefix, `u/${user.id}/j/${id}/`);
    assert.ok(call.payload.callbackUrl.endsWith(`/internal/jobs/${id}/events`), call.payload.callbackUrl);
    await user.del(`/api/jobs/${id}`);
  });

  it('tells the engine how long a video the hold pays for (X6, M8)', async (t) => {
    if (!cfg.fakeModal) return t.skip('no fake Modal: the start call cannot be seen');
    const id = await freshJob();
    const call = await startCall(id);
    assert.ok(call, 'the fake Modal got no start call');
    const { maxSeconds } = call.payload;
    assert.ok(Number.isInteger(maxSeconds) && maxSeconds > 0 && maxSeconds <= 5 * 3600, `start_job has no usable maxSeconds (${maxSeconds}): a long video can be made on a small hold`);
    await user.del(`/api/jobs/${id}`);

    // Someone who says the video is ten minutes, and holds only that much, must not get hours processed.
    // A new person: a cancelled job keeps its place on a machine until the engine has heard of it.
    const short = await newUser('short', { credits: START });
    const upload = await short.upload();
    const request = short.jobRequest({ type: 'upload', key: upload.key, durationSeconds: 600 });
    const estimate = await short.post('/api/jobs/estimate', request);
    accepted(estimate, 'estimate');
    await short.setCredits(estimate.body.credits);
    const job = await short.post('/api/jobs', request);
    accepted(job, 'a job on exactly its price');
    const started = await startCall(job.body.jobId);
    assert.ok(started, 'the fake Modal got no start call');
    const small = started.payload.maxSeconds;
    assert.ok(small > 0 && small <= 3600, `a hold for ten minutes lets the engine take ${small} s of video`);
    await short.del(`/api/jobs/${job.body.jobId}`);
  });

  it('refuses an unsigned or wrongly signed event (H1)', async (t) => {
    if (!ready(t)) return;
    const id = await freshJob();
    const done = { seq: 1, type: 'done', usage: usage(0.1) };
    const before = await state(id);
    refused(await sendEvent(id, done, { signature: null }), 'no signature', [401, 403]);
    refused(await sendEvent(id, done, { secret: 'not-the-secret-not-the-secret-123456' }), 'another secret', [401, 403]);
    refused(await sendEvent(id, done, { signature: 'zz' }), 'a signature that is not hex', [400, 401, 403]);
    refused(await sendEvent(id, done, { signature: sign(cfg.eventsSecret, '{"seq":1,"type":"step_started"}') }), 'the signature of another body', [401, 403]);
    refused(await sendEvent(id, done, { signature: null, cookie: user.cookie }), 'the owner\'s session instead of a signature', [401, 403]);
    assert.deepEqual(await state(id), before, 'a refused event changed something');
    await user.del(`/api/jobs/${id}`);
  });

  it('refuses an event signed for another job (X1)', async (t) => {
    if (!ready(t)) return;
    const mine = await freshJob();
    const theirs = await freshJob(victim);
    const body = JSON.stringify({ jobId: mine, ts: Math.floor(Date.now() / 1000), seq: 1, type: 'done', usage: usage(0.2) });
    accepted(await sendEvent(mine, null, { body }), 'the event on its own job');
    const before = await state(theirs, victim);
    refused(await sendEvent(theirs, null, { body }), 'the same signed event on another job', [400, 401, 403, 409]);
    assert.deepEqual(await state(theirs, victim), before, 'another person was charged or their job changed');
    // Signed, but saying neither which job nor when: it would fit any job, for ever.
    const loose = JSON.stringify({ seq: 2, type: 'done', usage: usage(0.2) });
    refused(await sendEvent(theirs, null, { body: loose }), 'a signed event without jobId and ts', [400, 401, 403]);
    assert.deepEqual(await state(theirs, victim), before, 'an event without jobId and ts was applied');
    await victim.del(`/api/jobs/${theirs}`);
  });

  it('refuses an old event (X1)', async (t) => {
    if (!ready(t)) return;
    const id = await freshJob();
    const before = await state(id);
    refused(await sendEvent(id, { ts: Math.floor(Date.now() / 1000) - 3600, seq: 1, type: 'done', usage: usage(0.1) }), 'an hour-old event', [400, 401, 403, 409]);
    assert.deepEqual(await state(id), before);
    await user.del(`/api/jobs/${id}`);
  });

  it('charges once however often the same event comes (H3, M3)', async (t) => {
    if (!ready(t)) return;
    const id = await freshJob();
    const body = JSON.stringify({ jobId: id, ts: Math.floor(Date.now() / 1000), seq: 7, type: 'done', usage: usage(0.1) });
    const answers = await Promise.all(Array.from({ length: 10 }, () => sendEvent(id, null, { body })));
    for (const one of answers) assert.ok(one.status < 500, `a repeated event answered ${one.status}`);
    const after = await state(id);
    assert.equal(after.status, 'done');
    // 0.10 USD at cost, margin 3, one credit a cent: 30 credits. The estimate may cap it lower.
    assert.ok(after.balance >= START - 30 && after.balance < START, `one charge of at most 30 expected, balance is ${after.balance}`);
    assert.equal(after.held, 0, 'the hold was not released');
    accepted(await sendEvent(id, null, { body }), 'the same event later');
    assert.equal((await state(id)).balance, after.balance);
  });

  it('never goes negative, whatever the engine says (H5, M2)', async (t) => {
    if (!ready(t)) return;
    const id = await tightJob();
    for (const [seq, cost] of [[1, -5], [2, 1e12]]) {
      refused(await sendEvent(id, { seq, type: 'step_done', step: 'pick', usage: usage(cost) }), `a cost of ${cost}`, [400, 422]);
    }
    const sends = await Promise.all([3, 4, 5, 6, 7].map((seq) => sendEvent(id, { seq, type: seq === 7 ? 'done' : 'step_done', usage: usage(2) })));
    for (const one of sends) assert.ok(one.status < 500, `${one.status} ${one.text}`);
    await sendEvent(id, { seq: 8, type: 'done', usage: usage(2) });
    const after = await state(id);
    assert.ok(after.balance >= 0, `negative balance: ${after.balance}`);
  });

  it('refuses events that make no sense (H5)', async (t) => {
    if (!ready(t)) return;
    const id = await freshJob();
    const bad = {
      'an unknown type': { seq: 1, type: 'grant_credits' },
      'a negative seq': { seq: -1, type: 'step_started' },
      'a seq that is text': { seq: '1', type: 'step_started' },
      'a clip with no number': { seq: 2, type: 'clip_ready', clip: { title: 'x' } },
      'a clip number that is a path': { seq: 3, type: 'clip_ready', clip: clip('../../x') },
      'an enormous title': { seq: 4, type: 'clip_ready', clip: clip(1, { title: 'x'.repeat(100000) }) },
    };
    for (const [what, event] of Object.entries(bad)) refused(await sendEvent(id, event), what, [400, 413, 422]);
    refused(await sendEvent(id, null, { body: 'not json' }), 'not JSON', [400]);
    refused(await sendEvent('A'.repeat(22), { seq: 1, type: 'done' }), 'a job that does not exist', [404]);
    await user.del(`/api/jobs/${id}`);
  });

  it('does not take clip keys from the event (H5)', async (t) => {
    if (!ready(t)) return;
    const id = await freshJob();
    const stolen = `u/${victim.id}/j/x/clips/1.mp4`;
    const response = await sendEvent(id, { seq: 1, type: 'clip_ready', clip: clip(1, { key: stolen, url: stolen, downloadUrl: stolen, previewUrl: stolen }) });
    assert.ok(response.status < 500);
    const after = await state(id);
    for (const link of after.links) assert.ok(!link.includes(victim.id), 'a link was made from a key in the event');
    await user.del(`/api/jobs/${id}`);
  });

  it('cannot undo a finished job (H4)', async (t) => {
    if (!ready(t)) return;
    const id = await freshJob();
    accepted(await sendEvent(id, { seq: 1, type: 'done', usage: usage(0.1) }), 'done');
    const done = await state(id);
    assert.ok((await sendEvent(id, { seq: 2, type: 'failed', error: 'late' })).status < 500);
    await user.del(`/api/jobs/${id}`);
    const after = await state(id).catch(() => null);
    assert.equal((await user.credits()).balance, done.balance, 'a late failure or cancel refunded a finished job');
    if (after) assert.equal(after.status, 'done');
  });

  it('a failure with nothing delivered costs nothing (M4)', async (t) => {
    if (!ready(t)) return;
    const id = await freshJob();
    accepted(await sendEvent(id, { seq: 1, type: 'step_done', step: 'transcript', usage: usage(0.05) }), 'a step');
    accepted(await sendEvent(id, { seq: 2, type: 'failed', error: 'x' }), 'failed');
    const after = await state(id);
    assert.deepEqual([after.status, after.balance, after.held], ['failed', START, 0]);
  });

  for (const how of ['failed', 'cancel']) {
    it(`clips already delivered are paid for, also after ${how} (X3, M5)`, async (t) => {
      if (!ready(t)) return;
      const id = await freshJob();
      accepted(await sendEvent(id, { seq: 1, type: 'clip_ready', clip: clip(1), usage: usage(0.05) }), 'clip_ready');
      if (how === 'failed') accepted(await sendEvent(id, { seq: 2, type: 'failed', error: 'x' }), 'failed');
      else accepted(await user.del(`/api/jobs/${id}`), 'cancel');
      const credits = await user.credits();
      assert.ok(credits.balance < START, 'the clip was free: everything was released');
      assert.ok(credits.balance >= 0);
      assert.equal(credits.held ?? 0, 0);
      // Nothing that comes afterwards counts.
      assert.ok((await sendEvent(id, { seq: 3, type: 'done', usage: usage(1) })).status < 500);
      assert.equal((await user.credits()).balance, credits.balance);
    });
  }

  it('shows the person no raw engine error (H5)', async (t) => {
    if (!ready(t)) return;
    const id = await freshJob();
    const secret = 'sk-or-v1-CANARY-ENGINE-ERROR';
    await sendEvent(id, { seq: 1, type: 'failed', error: { code: secret, message: `Traceback: /root/step.py key=${secret}` } });
    assert.ok(!(await new Client().get(`/api/jobs/${id}`, { cookie: user.cookie })).text.includes(secret), 'the engine\'s raw error reaches the browser');
  });
});
