// Security review of the deploy scripts and the admin tool (SECURITY-REVIEW-ops.md). Each test fails until the finding it
// names is fixed. Nothing leaves this computer.   node --test deploy/cloudflare/test/review.test.mjs
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { chmodSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
import { show } from '../../../tools/admin/admin.mjs';
import { ROOT } from '../lib/config.mjs';
import { runner } from '../lib/run.mjs';

const tools = () => runner({ apply: true, values: { CLOUDFLARE_API_TOKEN: 'made-up-token', CLOUDFLARE_ACCOUNT_ID: 'a'.repeat(32) }, log: () => {} });

test('M1: npm, and every package script it runs, is not handed the Cloudflare token', () => {
  delete process.env.CLOUDFLARE_API_TOKEN;
  process.env.NPM_BIN = process.execPath;
  const { stdout } = tools().npm(['-e', 'process.stdout.write(process.env.CLOUDFLARE_API_TOKEN ?? "")'], { quiet: true });
  delete process.env.NPM_BIN;
  assert.equal(stdout, '');
});

test('L3: the backup key and the opened backup cannot be committed by mistake', () => {
  const ignored = (path) => {
    try {
      execFileSync('git', ['check-ignore', '-q', path], { cwd: ROOT });
      return true;
    } catch {
      return false;
    }
  };
  // Where the documented commands put them: keygen.mjs from deploy/cloudflare, the restore from the repository's root.
  for (const path of ['deploy/cloudflare/clipkit-backup.key', 'deploy/cloudflare/backup/clipkit-backup.key', 'restored.sql', 'copy.sql.gz.age', 'since-ledger.json']) {
    assert.ok(ignored(path), `${path} is not ignored by git`);
  }
});

test('L5: a failed look at the Worker’s secrets stops, and is not taken for "it has none"', () => {
  const dir = mkdtempSync(join(tmpdir(), 'clipkit-review-'));
  const wrangler = join(dir, 'wrangler');
  writeFileSync(wrangler, '#!/bin/sh\necho "A request to the Cloudflare API failed: fetch failed" >&2\nexit 1\n');
  chmodSync(wrangler, 0o755);
  process.env.WRANGLER_BIN = wrangler;
  try {
    // With "none", setup.sh makes a new SIGNUP_HASH_SECRET and the next deploy puts it over the old one.
    assert.throws(() => tools().secretsOn('clipkit-api'));
  } finally {
    delete process.env.WRANGLER_BIN;
    rmSync(dir, { recursive: true, force: true });
  }
});

test('L8: looking a person up works when a credit row has no reason (every welcome and charge row)', () => {
  const user = { id: 'u1', email: 'a@b.test', created_at: 1, verified_at: 1, disabled: 0, invite_code: null };
  const ledger = [{ delta: 100, kind: 'signup', job_id: null, detail_json: null, created_at: 1 }];
  assert.match(show('user', { user, balance: 100, held: 0, jobs: [], ledger }), /signup/);
});
