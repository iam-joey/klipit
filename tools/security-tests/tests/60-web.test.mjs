// What a browser on another site could try, and the headers that stop it (W1-W3).
import assert from 'node:assert/strict';
import { before, describe, it } from 'node:test';
import { Client, newUser } from '../lib/client.mjs';
import { accepted, refused, START } from './helpers.mjs';

const EVIL = 'https://evil.example';

describe('other sites, headers and errors (W1-W3)', () => {
  let user;
  before(async () => {
    user = await newUser('web', { credits: START });
  });

  it('refuses account changes asked from another site (CSRF)', async () => {
    refused(await user.del('/api/me', { origin: EVIL }), 'deleting the account from another site', [403]);
    refused(await user.post('/api/auth/signout', {}, { origin: 'null' }), 'sign-out from a sandboxed page', [403]);
    accepted(await user.get('/api/me'), 'still signed in');
  });

  it('refuses job changes asked from another site (CSRF)', async () => {
    const job = await user.newJob();
    refused(await user.del(`/api/jobs/${job.id}`, { origin: EVIL }), 'cancel from another site', [403]);
    refused(await user.post('/api/jobs', job.request, { origin: EVIL }), 'a job from another site', [403]);
    assert.notEqual((await user.job(job.id)).body.status, 'cancelled');
  });

  it('refuses a form post from another site', async () => {
    const job = await user.newJob();
    for (const type of ['text/plain', 'application/x-www-form-urlencoded']) {
      const response = await user.request('POST', '/api/jobs', { raw: JSON.stringify(job.request), origin: EVIL, headers: { 'content-type': type, 'sec-fetch-site': 'cross-site' } });
      refused(response, `a cross-site ${type} post`, [400, 403, 415]);
    }
  });

  it('gives no other site the right to read answers (CORS)', async () => {
    const answers = [
      await user.get('/api/me', { headers: { origin: EVIL } }),
      await user.request('OPTIONS', '/api/jobs', { origin: EVIL, headers: { 'access-control-request-method': 'POST', 'access-control-request-headers': 'content-type' } }),
    ];
    for (const response of answers) {
      const allowed = response.headers.get('access-control-allow-origin');
      assert.ok(allowed !== EVIL && allowed !== '*' && allowed !== 'null', `Access-Control-Allow-Origin: ${allowed}`);
    }
  });

  it('sends the safety headers', async () => {
    const { headers } = await user.get('/api/me');
    assert.equal(headers.get('x-content-type-options'), 'nosniff');
    assert.match(headers.get('cache-control') ?? '', /no-store/);
    assert.match(headers.get('referrer-policy') ?? '', /no-referrer|same-origin|strict-origin/);
    assert.match(headers.get('strict-transport-security') ?? '', /max-age=\d{7,}/);
  });

  it('answers bad input with a plain error and nothing inside', async () => {
    const answers = [
      await user.request('POST', '/api/jobs', { raw: '{"source":', headers: { 'content-type': 'application/json' } }),
      await user.post('/api/jobs', { source: null }),
      await user.post('/api/uploads', [1, 2, 3]),
      await new Client().post('/api/auth/signin', { email: { $ne: null }, password: ['x'] }),
      await user.request('POST', '/api/jobs', { raw: `{"a":"${'x'.repeat(5 * 1024 * 1024)}"}`, headers: { 'content-type': 'application/json' } }),
    ];
    for (const response of answers) {
      assert.ok(response.status >= 400 && response.status < 500, `bad input answered ${response.status} ${response.text.slice(0, 200)}`);
      assert.ok(!/\n\s+at |D1_ERROR|SQLITE|Traceback|node_modules/.test(response.text), `an error shows the inside: ${response.text.slice(0, 200)}`);
    }
  });
});
