// The founder's first rule: one person can never reach another's videos.
import assert from 'node:assert/strict';
import { before, describe, it } from 'node:test';
import { setTimeout as sleep } from 'node:timers/promises';
import { Client, clip, fakeVideo, newUser, sendEvent, usage } from '../lib/client.mjs';
import { accepted, cfg, need, refused, START } from './helpers.mjs';

const MAX_LINK_SECONDS = 3600;

/** How long a presigned link lasts, or null when it is not one (a route that needs the session). */
function lifetime(link) {
  const url = new URL(link, cfg.base);
  if (url.searchParams.has('X-Amz-Expires')) return Number(url.searchParams.get('X-Amz-Expires'));
  const expires = url.searchParams.get('expires');
  return expires ? Number(expires) - Math.floor(Date.now() / 1000) : null;
}

/** The ways a person might try to stretch a link they were given into one they were not. */
function tamper(link, from, to) {
  const url = new URL(link, cfg.base);
  const changed = [];
  const signature = url.searchParams.get('X-Amz-Signature');
  if (signature) {
    const bad = new URL(url);
    bad.searchParams.set('X-Amz-Signature', signature.replace(/.$/, (c) => (c === '0' ? '1' : '0')));
    changed.push(['a changed signature', bad.href]);
    const longer = new URL(url);
    longer.searchParams.set('X-Amz-Expires', '604800');
    changed.push(['a longer lifetime', longer.href]);
  }
  if (from && url.href.includes(from)) changed.push(['another person\'s key', url.href.replace(from, to)]);
  const bare = new URL(url);
  bare.search = '';
  changed.push(['no signature at all', bare.href]);
  return changed;
}

describe('one person cannot reach another (I1-I8, X2)', () => {
  let ada, bob, adaJob, adaPending, adaUpload;

  before(async () => {
    [ada, bob] = await Promise.all([newUser('ada', { credits: START }), newUser('bob', { credits: START })]);
    adaJob = await ada.newJob();
    adaPending = await ada.startUpload({ size: 4096 });
    accepted(adaPending, 'an upload');
    adaUpload = await ada.upload();
  });

  it('uses ids that cannot be guessed (I3)', async () => {
    const second = await ada.newJob(adaUpload);
    for (const id of [adaJob.id, second.id, adaUpload.uploadId]) {
      assert.match(String(id), /^[A-Za-z0-9_-]{16,}$/, `a short or odd id: ${id}`);
      assert.ok(!/^\d+$/.test(String(id)), `a counter as id: ${id}`);
    }
    assert.notEqual(adaJob.id, second.id);
    await ada.del(`/api/jobs/${second.id}`);
  });

  it('keeps every key under its owner (I4)', () => {
    for (const key of [adaUpload.key, adaPending.body.key]) assert.ok(key.startsWith(`u/${ada.id}/uploads/`), `key outside u/<userId>/: ${key}`);
  });

  it('does not show, list or cancel another person\'s job', async () => {
    refused(await bob.job(adaJob.id), 'reading another\'s job', [404]);
    refused(await bob.del(`/api/jobs/${adaJob.id}`), 'cancelling another\'s job', [404]);
    const mine = await bob.get('/api/jobs');
    accepted(mine, 'bob\'s own list');
    assert.ok(!mine.text.includes(adaJob.id) && !mine.text.includes(ada.id), 'another\'s job is in the list');
    const still = await ada.job(adaJob.id);
    accepted(still, 'ada reading her job');
    assert.notEqual(still.body.status, 'cancelled', 'bob cancelled ada\'s job');
  });

  it('answers the same for a job that is not yours and one that does not exist', async () => {
    const theirs = await bob.job(adaJob.id);
    const none = await bob.job('A'.repeat(adaJob.id.length));
    assert.deepEqual([theirs.status, theirs.body], [none.status, none.body]);
  });

  it('does not let another person finish or delete an upload', async () => {
    const id = adaPending.body.uploadId;
    refused(await bob.post(`/api/uploads/${id}/complete`, { parts: [{ n: 1, etag: 'x' }] }), 'completing another\'s upload', [404]);
    refused(await bob.del(`/api/uploads/${id}`), 'deleting another\'s upload', [404]);
    const links = await bob.get(`/api/uploads/${id}`);
    refused(links, 'asking for fresh links to another\'s upload', [404]);
    assert.ok(!links.text.includes('X-Amz-Signature'), 'links to another\'s upload');
    const { parts, failed } = await ada.uploadParts(adaPending.body, fakeVideo());
    assert.ok(!failed, 'ada can still upload');
    accepted(await ada.post(`/api/uploads/${id}/complete`, { parts }), 'ada completing her upload');
  });

  it('does not make clips from another person\'s upload (X2)', async () => {
    const tricks = [adaUpload.key, `u/${bob.id}/uploads/../../${ada.id}/${adaUpload.key.split('/').slice(2).join('/')}`, adaUpload.key.replace('u/', 'u//')];
    for (const key of tricks) {
      const request = bob.jobRequest({ type: 'upload', key });
      refused(await bob.post('/api/jobs/estimate', request), `estimating from ${key}`);
      refused(await bob.post('/api/jobs', request), `a job from ${key}`);
    }
    const extra = await bob.post('/api/jobs', { ...bob.jobRequest({ type: 'upload', key: adaUpload.key }), userId: ada.id });
    refused(extra, 'naming another userId in the request');
    assert.equal((await bob.credits()).held ?? 0, 0, 'a refused job must hold nothing');
  });

  it('survives ids made to break a query (I2)', async () => {
    for (const id of ["' OR 1=1--", '..%2F..%2Fetc', `${adaJob.id}%00`, 'x'.repeat(2000)]) {
      const response = await bob.get(`/api/jobs/${encodeURIComponent(id)}`);
      refused(response, `job id ${id.slice(0, 30)}`, [400, 404, 414]);
    }
  });

  it('upload links cannot be stretched to another object, and are short-lived (I6)', async () => {
    const started = await bob.startUpload({ size: 4096 });
    const link = started.body.parts[0].url;
    const seconds = lifetime(link);
    if (seconds !== null) assert.ok(seconds <= MAX_LINK_SECONDS, `an upload link lasts ${seconds} s`);
    for (const [what, changed] of tamper(link, bob.id, ada.id)) {
      // Without a cookie: a presigned link must carry its whole permission.
      const response = await new Client().request('PUT', changed, { raw: fakeVideo(), cookie: '' });
      refused(response, `PUT with ${what}`);
    }
  });

  it('clip links belong to their owner, expire, and cannot be changed (I6)', async (t) => {
    if (!need(t, cfg.eventsSecret, 'set SEC_EVENTS_SECRET to the API\'s events secret')) return;
    accepted(await sendEvent(adaJob.id, { seq: 1, type: 'clip_ready', clip: clip(1), usage: usage(0.01) }), 'clip_ready');
    const job = await ada.job(adaJob.id);
    accepted(job, 'ada reading her job');
    const links = job.body.clips.flatMap((one) => [one.downloadUrl, one.previewUrl]).filter(Boolean);
    assert.ok(links.length, 'no download or preview link after clip_ready');
    for (const link of links) {
      const seconds = lifetime(link);
      if (seconds === null) {
        // Not presigned: then it must be a route that checks the session.
        refused(await new Client().get(link, { cookie: '' }), 'a clip link without a session', [401, 403, 404]);
        refused(await bob.get(link), 'another person using a clip link', [403, 404]);
        continue;
      }
      assert.ok(seconds <= MAX_LINK_SECONDS, `a clip link lasts ${seconds} s`);
      for (const [what, changed] of tamper(link, ada.id, bob.id)) {
        refused(await new Client().get(changed, { cookie: '' }), `GET with ${what}`, [400, 401, 403, 404]);
      }
    }
    const [first] = links;
    const seconds = lifetime(first);
    const patience = Number(process.env.SEC_MAX_EXPIRY_WAIT || 10);
    if (seconds !== null && seconds <= patience) {
      await sleep((seconds + 1.5) * 1000);
      refused(await new Client().get(first, { cookie: '' }), 'an expired link', [400, 401, 403]);
    } else if (seconds !== null) {
      t.diagnostic(`expiry not waited for (link lasts ${seconds} s; SEC_MAX_EXPIRY_WAIT=${patience})`);
    }
  });
});
