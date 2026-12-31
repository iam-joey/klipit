// Run last: what the whole run sent must not be in the server's log, and test hooks must not exist outside development.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { describe, it } from 'node:test';
import { Client } from '../lib/client.mjs';
import { cfg, refused } from './helpers.mjs';

describe('logs and test hooks (L1, S3, T1)', () => {
  it('has no password, email or session token in the log', (t) => {
    const log = process.env.SEC_LOG_FILE;
    if (!log) return t.skip('set SEC_LOG_FILE to the API\'s log (wrangler dev > api.log) to check it');
    const text = readFileSync(log, 'utf8');
    assert.ok(text.length > 0, 'the log is empty: wrong file?');
    const values = [...new Set(readFileSync(cfg.canaryFile, 'utf8').split('\n').filter((line) => line.length > 8))];
    const found = values.filter((value) => text.includes(value));
    assert.equal(found.length, 0, `${found.length} secrets or emails in the log, first: ${found[0]?.slice(0, 16)}...`);
    assert.ok(!text.includes('X-Amz-Signature='), 'presigned links are logged');
    assert.ok(!text.includes(cfg.eventsSecret || '\u0000'), 'the events secret is logged');
  });

  it('has no test hooks outside development', async (t) => {
    if (process.env.SEC_EXPECT_NO_HOOKS !== '1') return t.skip('local run: hooks are expected (set SEC_EXPECT_NO_HOOKS=1 on a preview or production address)');
    refused(await new Client().get('/__test/outbox?to=a@example.com'), 'the mail hook', [404]);
    refused(await new Client().post('/__test/credits', { email: 'a@example.com', balance: 1 }), 'the credits hook', [403, 404]);
    refused(await new Client().get('/cdn-cgi/local/r2/s3'), 'the local bucket route', [403, 404]);
  });
});
