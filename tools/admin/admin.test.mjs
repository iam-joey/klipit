// The command line against a stand-in API; the routes themselves are tested in apps/api/test/adminActions.test.ts.
import assert from 'node:assert/strict';
import { createServer } from 'node:http';
import { after, before, test } from 'node:test';
import { run } from './admin.mjs';

const calls = [];
let answer = [200, { ok: true }];
let server;
let processEnv;

before(async () => {
  server = createServer(async (request, response) => {
    let body = '';
    for await (const chunk of request) body += chunk;
    calls.push({ method: request.method, path: request.url, authorization: request.headers.authorization, body: body && JSON.parse(body) });
    response.writeHead(answer[0], { 'content-type': 'application/json' });
    response.end(JSON.stringify(answer[1]));
  });
  await new Promise((done) => server.listen(0, '127.0.0.1', done));
  processEnv = { CLIPKIT_ADMIN_URL: `http://127.0.0.1:${server.address().port}`, CLIPKIT_ADMIN_SECRET: 'made-up-admin-secret' };
});
after(() => server.close());

const admin = async (...argv) => {
  const out = [];
  await run(['-', ...argv], { processEnv, log: (line) => out.push(line) });
  return out.join('\n');
};

test('each command is the call the API expects, with the secret', async () => {
  answer = [200, { already: false, balance: 600 }];
  const out = await admin('credits', 'grant', 'a@b.test', '500', '--reason', 'gift');
  const call = calls.at(-1);
  assert.equal(call.path, '/internal/admin/grant');
  assert.equal(call.authorization, 'Bearer made-up-admin-secret');
  assert.deepEqual({ ...call.body, ref: undefined }, { user: 'a@b.test', credits: 500, reason: 'gift', ref: undefined });
  assert.match(out, new RegExp(`reference: ${call.body.ref}`));

  await admin('credits', 'refund', 'job1', '--reason', 'bad', '--ref', 'r1');
  assert.deepEqual(calls.at(-1).body, { jobId: 'job1', reason: 'bad', ref: 'r1' });
  await admin('invite', 'create', '--uses', '5', '--note', 'friends');
  assert.deepEqual(calls.at(-1).body, { maxUses: 5, note: 'friends' });
  await admin('credits', 'grant', 'a@b.test', '--reason', 'undo', '--', '-5');
  assert.equal(calls.at(-1).body.credits, -5);
  await admin('unpaid', 'reset', 'u1', '--reason', 'one late cancel', '--ref', 'r2');
  assert.deepEqual([calls.at(-1).path, calls.at(-1).body], ['/internal/admin/unpaid', { user: 'u1', reason: 'one late cancel', ref: 'r2' }]);
  await admin('delete', 'u1', '--confirm', 'a@b.test');
  assert.deepEqual([calls.at(-1).path, calls.at(-1).body], ['/internal/admin/delete', { user: 'u1', confirm: 'a@b.test' }]);
  await assert.rejects(admin('delete', 'a@b.test'), /--confirm is needed/);
  answer = [200, { jobsToday: 3, running: 1 }];
  await admin('deletions', 'apply');
  assert.deepEqual([calls.at(-1).path, calls.at(-1).body], ['/internal/admin/deletions', {}]);
  assert.match(await admin('metrics'), /jobsToday: 3/);
  assert.deepEqual([calls.at(-1).method, calls.at(-1).path, calls.at(-1).body], ['GET', '/api/admin/metrics', '']);
});

test("a person's jobs are printed without control characters", async () => {
  answer = [200, {
    user: { id: 'u1', email: 'a@b.test', created_at: 1, verified_at: 1, disabled: 0 }, balance: 5, held: 0,
    jobs: [{ id: 'j1', status: 'done', created_at: 1, clips: 2, charged: 3, refunded: 0, cost_usd: 0.01, title: 'evil\u001b[2Jtitle' }], ledger: [],
  }];
  const out = await admin('user', 'a@b.test');
  assert.match(out, /credits: 5/);
  assert.match(out, /video=evil \[2Jtitle/);
  assert.ok(!out.includes('\u001b'));
});

test('a refusal, a missing argument and a plain-text address are errors', async () => {
  answer = [409, { code: 'bad_input', message: 'That reference was used for something else.' }];
  await assert.rejects(admin('enable', 'a@b.test'), /409: That reference/);
  const before_ = calls.length;
  await assert.rejects(admin('credits', 'grant', 'a@b.test', '500'), /--reason is needed/);
  await assert.rejects(admin('disable', 'a@b.test'), /--reason is needed/);
  await assert.rejects(run(['-', 'invite', 'list'], { processEnv: { ...processEnv, CLIPKIT_ADMIN_URL: 'http://api.example.com' } }), /not https/);
  await assert.rejects(run(['prod', 'invite', 'list'], { processEnv }), /usage/);
  assert.equal(calls.length, before_);
});
