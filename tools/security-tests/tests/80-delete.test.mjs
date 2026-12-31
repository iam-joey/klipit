import assert from 'node:assert/strict';
import { describe, it } from 'node:test';
import { Client, clip, newPassword, newUser, sendEvent, usage } from '../lib/client.mjs';
import { accepted, cfg, refused, START } from './helpers.mjs';

describe('delete my account (DEL1)', () => {
  it('asks for the right password, then removes the account, its sessions and files, and nothing of others', async () => {
    const [gone, stays] = await Promise.all([newUser('gone', { credits: START }), newUser('stays', { credits: START })]);
    const job = await gone.newJob();
    const kept = await stays.newJob();
    let links = [];
    if (cfg.eventsSecret) {
      await sendEvent(job.id, { seq: 1, type: 'clip_ready', clip: clip(1), usage: usage(0.01) });
      links = (await gone.job(job.id)).body.clips.map((one) => one.downloadUrl);
    }
    const second = new Client();
    accepted(await second.signin(gone.email, gone.password), 'a second session');

    refused(await gone.del('/api/me', { json: { password: newPassword() } }), 'deleting with a wrong password');
    accepted(await gone.get('/api/me'), 'the account is still there');
    accepted(await gone.del('/api/me', { json: { password: gone.password } }), 'deleting');

    refused(await gone.get('/api/me'), 'the session after deletion', [401]);
    refused(await second.get('/api/jobs'), 'the other session after deletion', [401]);
    refused(await new Client().signin(gone.email, gone.password), 'signing in again', [401]);
    for (const link of links) refused(await new Client().get(link, { cookie: '' }), 'a clip link of a deleted account', [401, 403, 404]);
    if (cfg.eventsSecret) refused(await sendEvent(job.id, { seq: 2, type: 'done' }), 'an event for a deleted account\'s job', [404, 409, 410]);

    accepted(await stays.job(kept.id), 'the other person\'s job');
    assert.equal((await stays.credits()).balance, START);
  });

  it('does not give the welcome credits again to an address that deleted its account (A12)', async () => {
    const user = await newUser('again');
    accepted(await user.del('/api/me', { json: { password: user.password } }), 'deleting');
    const back = new Client();
    back.email = user.email;
    back.password = newPassword();
    const signed = await back.signup();
    if (!signed.ok) return; // refusing the address altogether is fine too
    accepted(await back.post('/api/auth/verify', { token: await back.mailToken('verify') }), 'verify');
    back.cookie = '';
    accepted(await back.signin(), 'sign-in');
    assert.equal((await back.credits()).balance, 0, 'delete and sign up again gives new free credits, without end');
  });
});
