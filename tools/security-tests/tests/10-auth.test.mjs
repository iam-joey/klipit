import assert from 'node:assert/strict';
import { before, describe, it } from 'node:test';
import { Client, DUMMY_TURNSTILE, fakeVideo, newEmail, newPassword, newUser } from '../lib/client.mjs';
import { accepted, refused } from './helpers.mjs';

const PROTECTED = [
  ['GET', '/api/me'],
  ['DELETE', '/api/me'],
  ['GET', '/api/credits'],
  ['GET', '/api/jobs'],
  ['POST', '/api/jobs'],
  ['POST', '/api/jobs/estimate'],
  ['GET', '/api/jobs/AAAAAAAAAAAAAAAAAAAAAA'],
  ['DELETE', '/api/jobs/AAAAAAAAAAAAAAAAAAAAAA'],
  ['POST', '/api/uploads'],
  ['GET', '/api/uploads/AAAAAAAAAAAAAAAAAAAAAA'],
  ['POST', '/api/uploads/AAAAAAAAAAAAAAAAAAAAAA/complete'],
  ['DELETE', '/api/uploads/AAAAAAAAAAAAAAAAAAAAAA'],
];

describe('sign-in is needed (A3)', () => {
  it('refuses a stranger on every protected endpoint', async () => {
    for (const cookie of ['', '__Host-clipkit_session=forged-0000000000000000000000000000000000000000']) {
      for (const [method, path] of PROTECTED) {
        const response = await new Client().request(method, path, { json: method === 'GET' ? undefined : {}, cookie });
        refused(response, `${method} ${path} with ${cookie ? 'a made-up cookie' : 'no cookie'}`, [401]);
      }
    }
  });
});

describe('sign-up, verification and passwords (A2, A8, A9, A11)', () => {
  it('refuses a password that is too short or absurdly long', async () => {
    for (const password of ['123456789', 'x'.repeat(10000)]) {
      refused(await new Client().signup(newEmail(), password), `a password of ${password.length} characters`, [400, 413, 422]);
    }
  });

  it('refuses sign-up and forgot without the Turnstile token', async () => {
    refused(await new Client().signup(newEmail(), newPassword(), { turnstile: undefined }), 'sign-up without turnstile');
    refused(await new Client().post('/api/auth/forgot', { email: newEmail() }), 'forgot without turnstile');
  });

  it('gives no credits and no jobs before the email is verified; the verify link works once', async () => {
    const client = new Client();
    client.email = newEmail();
    client.password = newPassword();
    accepted(await client.signup(), 'sign-up');
    // Signing in before the address is confirmed answers like a wrong password: there is no session to do anything with.
    const early = await client.signin();
    const wrong = await client.signin(client.email, newPassword());
    refused(early, 'sign-in before verifying', [401]);
    assert.deepEqual([early.status, early.body?.code, early.body?.message], [wrong.status, wrong.body?.code, wrong.body?.message], 'an unverified account must look like a wrong password');
    assert.equal(client.cookie, '', 'a session before the email is verified');
    const token = await client.mailToken('verify');
    const confirm = { token, password: client.password };
    accepted(await client.post('/api/auth/verify', confirm), 'verify');
    accepted(await client.signin(), 'sign-in after verifying');
    const first = (await client.credits()).balance;
    const again = await client.post('/api/auth/verify', confirm);
    assert.ok(again.status < 500, 'a used token must not crash');
    assert.equal((await client.credits()).balance, first, 'using the verify token twice must not grant twice');
  });

  it('cannot be set up in advance by a stranger who knows your address (A14)', async () => {
    const stranger = new Client();
    stranger.email = newEmail('owner');
    stranger.password = newPassword();
    accepted(await stranger.signup(), 'the stranger signs up with someone else\'s address');
    // The owner of the address opens the link: it must not confirm the stranger's password.
    const token = await stranger.mailToken('verify');
    for (const password of [undefined, newPassword()]) refused(await new Client().post('/api/auth/verify', { token, password }), `verify with ${password ? 'a password nobody chose' : 'the link alone'}`);
    refused(await stranger.signin(), 'the stranger signing in', [401]);
    const owner = new Client();
    owner.email = stranger.email;
    owner.password = newPassword();
    accepted(await owner.signup(), 'the owner signs up');
    accepted(await owner.verify(), 'the owner confirms');
    accepted(await owner.signin(), 'the owner signs in');
    refused(await stranger.signin(), 'the stranger\'s password afterwards', [401]);
  });

  it('keeps who has an account to itself (A7)', async () => {
    const user = await newUser('enum');
    const shape = (response) => ({ status: response.status, code: response.body?.code, message: response.body?.message });
    const wrong = await new Client().post('/api/auth/signin', { email: user.email, password: newPassword(), turnstile: DUMMY_TURNSTILE });
    const unknown = await new Client().post('/api/auth/signin', { email: newEmail(), password: newPassword(), turnstile: DUMMY_TURNSTILE });
    assert.deepEqual(shape(unknown), shape(wrong), 'sign-in: unknown email and wrong password must look the same');
    const known = await new Client().post('/api/auth/forgot', { email: user.email, turnstile: DUMMY_TURNSTILE });
    const nobody = await new Client().post('/api/auth/forgot', { email: newEmail(), turnstile: DUMMY_TURNSTILE });
    assert.deepEqual(shape(nobody), shape(known), 'forgot: must answer the same for an unknown email');
  });

  it('does not say at sign-up that an email is taken (A7, needed before sign-up opens)', async () => {
    const user = await newUser('taken');
    const shape = (response) => ({ status: response.status, code: response.body?.code, message: response.body?.message });
    const taken = await new Client().signup(user.email, newPassword());
    const fresh = await new Client().signup(newEmail(), newPassword());
    assert.deepEqual(shape(taken), shape(fresh), 'sign-up: a taken email must look like a new one');
    accepted(await user.signin(), 'the second sign-up must not have changed the password');
  });
});

describe('sessions (A3, A4, A5)', () => {
  let user;
  before(async () => {
    user = await newUser('session');
  });

  it('sets a cookie that script cannot read and other sites do not send', async () => {
    const client = new Client();
    const response = await client.signin(user.email, user.password);
    accepted(response, 'sign-in');
    const set = response.headers.getSetCookie().find((line) => line.startsWith('__Host-clipkit_session='));
    assert.ok(set, 'no __Host-clipkit_session cookie');
    const attributes = set.split(';').slice(1).map((one) => one.trim().toLowerCase());
    for (const wanted of ['httponly', 'secure', 'samesite=lax', 'path=/']) assert.ok(attributes.includes(wanted), `the cookie lacks ${wanted}: ${attributes.join('; ')}`);
    assert.ok(!attributes.some((one) => one.startsWith('domain=')), 'the cookie must have no Domain');
    const age = attributes.find((one) => one.startsWith('max-age='));
    if (age) assert.ok(Number(age.slice(8)) <= 30 * 86400, 'the session lasts more than 30 days');
    assert.ok(client.cookie.length - '__Host-clipkit_session='.length >= 32, 'the session token is short');
    assert.notEqual(client.cookie, user.cookie, 'two sign-ins must give different tokens');
    assert.ok(!response.text.includes(client.cookie.split('=')[1]), 'the token must not also be in the body');
  });

  it('ends the session on the server at sign-out', async () => {
    const client = new Client();
    accepted(await client.signin(user.email, user.password), 'sign-in');
    const old = client.cookie;
    accepted(await client.post('/api/auth/signout'), 'sign-out');
    refused(await client.get('/api/me', { cookie: old }), 'the old cookie after sign-out', [401]);
  });

  it('a password reset works once and ends every session (A9)', async () => {
    const other = await newUser('reset');
    accepted(await other.post('/api/auth/forgot', { email: other.email, turnstile: DUMMY_TURNSTILE }), 'forgot');
    const token = await other.mailToken('reset');
    const next = newPassword();
    accepted(await new Client().post('/api/auth/reset', { token, password: next }), 'reset');
    refused(await new Client().post('/api/auth/reset', { token, password: newPassword() }), 'the reset token a second time');
    refused(await other.get('/api/me'), 'a session from before the reset', [401]);
    refused(await new Client().signin(other.email, other.password), 'the old password', [401]);
    accepted(await new Client().signin(other.email, next), 'the new password');
    refused(await new Client().post('/api/auth/reset', { token: 'A'.repeat(43), password: newPassword() }), 'a made-up token');
  });

  it('refuses an upload made with a stolen-looking but signed-out cookie', async () => {
    const client = new Client();
    accepted(await client.signin(user.email, user.password), 'sign-in');
    const old = client.cookie;
    await client.post('/api/auth/signout');
    refused(await client.startUpload({ size: fakeVideo().length }).then((r) => r), 'upload after sign-out', [401]);
    refused(await client.get('/api/jobs', { cookie: old }), 'jobs after sign-out', [401]);
  });
});
