// Guessing and flooding are slowed down (A6). Each test has its own made-up address, so reruns start clean.
import assert from 'node:assert/strict';
import { describe, it } from 'node:test';
import { Client, DUMMY_TURNSTILE, limitedIp, newEmail, newPassword, newUser } from '../lib/client.mjs';

/** Headers anyone can write; none of them may count as the address. */
const spoofed = (n) => ({ headers: { 'x-forwarded-for': `203.0.113.${n % 250}`, 'x-real-ip': `203.0.113.${n % 250}`, 'true-client-ip': `203.0.113.${n % 250}` } });

async function untilLimited(tries, attempt) {
  for (let n = 1; n <= tries; n++) {
    const response = await attempt(n);
    assert.ok(response.status < 500, `attempt ${n} answered ${response.status}`);
    if (response.status === 429) return { n, response };
  }
  return null;
}

const guess = (client, email, options) => client.post('/api/auth/signin', { email, password: newPassword(), turnstile: DUMMY_TURNSTILE }, options);

describe('rate limits (A6)', () => {
  it('stops password guessing on one account, from any address', async () => {
    const user = await newUser('brute');
    // Each guess from another address, so that only the per-account limit can stop it.
    const limited = await untilLimited(25, (n) => guess(new Client(), user.email, spoofed(n)));
    assert.ok(limited, '25 wrong passwords and never a 429');
    assert.ok(limited.n <= 16, `limited only at attempt ${limited.n}`);
    assert.ok(limited.response.headers.get('retry-after'), 'no Retry-After');
    const right = await new Client().signin(user.email, user.password);
    assert.equal(right.status, 429, 'the right password gets in while guessing is blocked: guessing can go on');
  });

  it('asks for the bot check after three wrong passwords (A11)', async () => {
    const user = await newUser('challenge');
    for (let n = 0; n < 3; n++) await guess(new Client(), user.email);
    const bare = (password) => new Client().post('/api/auth/signin', { email: user.email, password });
    for (const password of [newPassword(), user.password]) {
      const response = await bare(password);
      assert.ok([400, 403, 429].includes(response.status), `no bot check after three failures: ${response.status}`);
    }
    assert.ok((await new Client().signin(user.email, user.password)).ok, 'with the check done, the right password must get in');
  });

  it('stops one address trying many accounts, whatever X-Forwarded-For says', async () => {
    const one = new Client({ ip: limitedIp() });
    const limited = await untilLimited(60, (n) => guess(one, newEmail('spray'), spoofed(n)));
    assert.ok(limited, '60 sign-ins from one address and never a 429 (or X-Forwarded-For is believed)');
  });

  it('limits reset mails to one person', async () => {
    const user = await newUser('mailbomb');
    for (let n = 0; n < 10; n++) await new Client().post('/api/auth/forgot', { email: user.email, turnstile: DUMMY_TURNSTILE });
    const sent = (await user.mails(user.email, 'reset')).length;
    assert.ok(sent <= 5, `${sent} reset mails sent for 10 requests`);
  });

  it('limits sign-ups from one address', async () => {
    // A wrong invite code, so that nothing is made; the attempts count all the same.
    const one = new Client({ ip: limitedIp() });
    const signup = (n) => one.post('/api/auth/signup', { email: newEmail('flood'), password: newPassword(), invite: 'x', turnstile: DUMMY_TURNSTILE }, spoofed(n));
    const limited = await untilLimited(40, signup);
    assert.ok(limited, '40 sign-ups from one address in an hour and never a 429');
  });
});
