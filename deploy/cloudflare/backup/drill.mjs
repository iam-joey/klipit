#!/usr/bin/env node
// The restore drill, on this machine only (local D1 and R2, no account): fill a database, run the backup Worker's cron,
// fetch the copy, decrypt it, load it into an empty database and compare. The commands are those of ../RESTORE.md.
//   (cd ../../../apps/api && npm ci) && npm ci && node drill.mjs
import { execFileSync, spawn } from 'node:child_process';
import { randomBytes } from 'node:crypto';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:net';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import assert from 'node:assert/strict';
import { generateIdentity, identityToRecipient } from 'age-encryption';

const here = fileURLToPath(new URL('.', import.meta.url));
const wranglerBin = join(here, '../../../apps/api/node_modules/.bin/wrangler');
const dir = mkdtempSync(join(tmpdir(), 'clipkit-drill-'));
const source = join(dir, 'source');
const restored = join(dir, 'restored');
const config = join(dir, 'wrangler.toml');
const env = { ...process.env, CI: 'true', WRANGLER_SEND_METRICS: 'false', WRANGLER_HIDE_BANNER: 'true' };

const wrangler = (...args) => execFileSync(wranglerBin, [...args, '-c', config], { cwd: dir, env, encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'], maxBuffer: 256 * 1024 * 1024 });
const sql = (state, command) => JSON.parse(wrangler('d1', 'execute', 'clipkit', '--local', '--persist-to', state, '--json', '--command', command))[0].results;

const freePort = () =>
  new Promise((done) => {
    const server = createServer().listen(0, '127.0.0.1', () => {
      const { port } = server.address();
      server.close(() => done(port));
    });
  });

async function runCron(state) {
  const port = await freePort();
  const inspector = await freePort();
  const dev = spawn(wranglerBin, ['dev', '-c', config, '--local', '--persist-to', state, '--test-scheduled', '--ip', '127.0.0.1', '--port', String(port), '--inspector-port', String(inspector)], { cwd: dir, env, detached: true });
  let log = '';
  dev.stdout.on('data', (chunk) => (log += chunk));
  dev.stderr.on('data', (chunk) => (log += chunk));
  try {
    for (let i = 0; ; i++) {
      try {
        const answer = await fetch(`http://127.0.0.1:${port}/__scheduled`);
        assert.equal(answer.status, 200, `${await answer.text()}\n${log}`);
        break;
      } catch (error) {
        if (error.code === 'ERR_ASSERTION' || i > 120 || dev.exitCode !== null) throw new Error(`${error.message}\n${log}`);
        await new Promise((done) => setTimeout(done, 500));
      }
    }
    for (let i = 0; !/backup \{|rror/.test(log) && i < 100; i++) await new Promise((done) => setTimeout(done, 100));
    assert.match(log, /backup \{"key"/, log);
  } finally {
    process.kill(-dev.pid, 'SIGTERM');
  }
}

/** Text that would break a careless dump. */
const awkward = `O'Brien; -- "x" \\ first line\nsecond ; line 'quoted' é 中 🎬`;
const q = (text) => `'${text.replaceAll("'", "''")}'`;

function fixtures() {
  const lines = [
    `INSERT INTO invites (code, max_uses, uses, note) VALUES ('friend', 5, 2, ${q(awkward)});`,
    `INSERT INTO users (id, email, password_hash, created_at, verified_at, invite_code) VALUES ('u1', 'one@example.com', 'scrypt$x', 100, 101, 'friend'), ('u2', 'two@example.com', '!', 200, NULL, NULL);`,
    `INSERT INTO sessions (id_hash, user_id, created_at, expires_at) VALUES ('s1', 'u1', 1, 9999999999);`,
    `INSERT INTO rate_events (key, at) VALUES ('k', 1);`,
    `INSERT INTO jobs (id, user_id, source_json, options_json, status, lane, created_at, updated_at, estimate_credits, estimate_seconds) VALUES ('j1', 'u1', ${q(JSON.stringify({ type: 'upload', title: awkward }))}, '{}', 'done', 0, 110, 120, 40, 180);`,
    `INSERT INTO clips (job_id, user_id, n, title, seconds, video_key, thumb_key) VALUES ('j1', 'u1', 1, ${q(awkward)}, 42.5, 'u/u1/j/j1/clips/1.mp4', 'u/u1/j/j1/clips/1.jpg'), ('j1', 'u1', 2, CAST(X'610062' AS TEXT), 30, 'k2', 't2');`,
    `INSERT INTO uploads (id, user_id, key, r2_upload_id, name, size, type, part_size, status, created_at) VALUES ('up1', 'u1', 'u/u1/uploads/up1/source.mp4', 'r2', ${q(awkward)}, 5368709120, 'video/mp4', 8388608, 'complete', 105);`,
    `INSERT INTO credit_ledger (user_id, delta, kind, job_id, key, created_at) VALUES ('u1', 100, 'signup', NULL, 'signup:a', 101), ('u1', -40, 'hold', 'j1', 'job:j1:hold', 110), ('u1', 25, 'release', 'j1', 'job:j1:release:1', 115), ('u1', -25, 'charge', 'j1', 'job:j1:charge:1', 115), ('u1', 15, 'release', 'j1', 'job:j1:release', 120), ('gone', 100, 'signup', NULL, 'signup:b', 90);`,
    `INSERT INTO audit (at, action, user_id) VALUES (101, 'verify', 'u1'), (130, 'account_delete', 'gone');`,
    `INSERT INTO alerts (name, at) VALUES ('daily_cost_80', 1);`,
  ];
  // Enough that the copy is bigger than one 8 MiB part, so the multipart path is used.
  for (let seq = 0; seq < 220; seq++) {
    lines.push(`INSERT INTO job_events (job_id, seq, type, usage_json, cost_microusd, created_at) VALUES ('j1', ${seq}, 'step_done', '${randomBytes(45_000).toString('base64')}', ${seq}, 111);`);
  }
  return lines.join('\n');
}

const everything = (state) => {
  const objects = sql(state, "SELECT type, name, sql FROM sqlite_master WHERE sql IS NOT NULL AND name NOT LIKE '\\_cf\\_%' ESCAPE '\\' AND name NOT LIKE 'sqlite\\_%' ESCAPE '\\' ORDER BY type, name");
  const rows = {};
  for (const { type, name } of objects) if (type === 'table') rows[name] = sql(state, `SELECT * FROM "${name}" ORDER BY rowid`);
  return { objects, rows };
};

try {
  const identity = await generateIdentity();
  writeFileSync(join(dir, 'backup.key'), `${identity}\n`, { mode: 0o600 });
  writeFileSync(
    config,
    `name = "clipkit-backup-drill"
main = ${JSON.stringify(join(here, 'src/index.ts'))}
compatibility_date = "2026-12-01"
[vars]
BACKUP_AGE_RECIPIENT = "${await identityToRecipient(identity)}"
[[d1_databases]]
binding = "DB"
database_name = "clipkit"
database_id = "00000000-0000-0000-0000-000000000000"
migrations_dir = ${JSON.stringify(join(here, '../../../apps/api/migrations'))}
[[r2_buckets]]
binding = "BACKUPS"
bucket_name = "clipkit-backups"
[triggers]
crons = ["17 21 * * *"]
`,
  );
  wrangler('d1', 'migrations', 'apply', 'clipkit', '--local', '--persist-to', source);
  writeFileSync(join(dir, 'fixtures.sql'), fixtures());
  wrangler('d1', 'execute', 'clipkit', '--local', '--persist-to', source, '--file', join(dir, 'fixtures.sql'));

  console.log('backing up (the cron of the backup Worker)');
  await runCron(source);

  console.log('restoring into an empty database');
  const started = Date.now();
  const object = `clipkit-backups/d1/clipkit-${new Date().toISOString().slice(0, 10)}.sql.gz.age`;
  wrangler('r2', 'object', 'get', object, '--local', '--persist-to', source, '--file', join(dir, 'copy.sql.gz.age'));
  execFileSync(process.execPath, [join(here, 'decrypt.mjs'), join(dir, 'backup.key'), join(dir, 'copy.sql.gz.age'), join(dir, 'restored.sql')], { stdio: 'pipe' });
  wrangler('d1', 'execute', 'clipkit', '--local', '--persist-to', restored, '--file', join(dir, 'restored.sql'));
  const seconds = (Date.now() - started) / 1000;

  const before = everything(source);
  const after = everything(restored);
  assert.deepEqual(after.objects, before.objects, 'the same tables, indexes and triggers');
  for (const [table, rows] of Object.entries(before.rows)) {
    const kept = ['sessions', 'email_tokens', 'rate_events', 'test_outbox'].includes(table) ? [] : rows;
    assert.deepEqual(after.rows[table], kept, `the rows of ${table}`);
  }
  assert.equal(sql(restored, "SELECT hex(title) AS h FROM clips WHERE n = 2")[0].h, '610062');
  // The ledger's rules are back.
  assert.throws(() => sql(restored, "INSERT INTO credit_ledger (user_id, delta, kind, key, created_at) VALUES ('u1', -1000, 'charge', 'x', 1)"), (error) => /insufficient_credits/.test(error.stdout));
  assert.match(wrangler('d1', 'migrations', 'apply', 'clipkit', '--local', '--persist-to', restored), /No migrations to apply/);

  // The checks and the repair of RESTORE.md: clean as restored; a hold left on an ended job is found and given back.
  const rows = (file) => JSON.parse(wrangler('d1', 'execute', 'clipkit', '--local', '--persist-to', restored, '--json', '--file', join(here, file))).flatMap((result) => result.results);
  assert.deepEqual(rows('check.sql'), []);
  sql(restored, "INSERT INTO credit_ledger (user_id, delta, kind, job_id, key, created_at) VALUES ('u1', -5, 'hold', 'j1', 'job:j1:hold:more', 1)");
  assert.deepEqual(rows('check.sql'), [{ job_still_holding: 'j1', held: 5 }]);
  rows('release-holds.sql');
  assert.deepEqual(rows('check.sql'), []);

  const bytes = readFileSync(join(dir, 'copy.sql.gz.age')).byteLength;
  assert.ok(bytes > 8 * 1024 * 1024, 'the multipart path was taken');
  assert.ok(!readFileSync(join(dir, 'copy.sql.gz.age')).includes('one@example.com'), 'the copy is encrypted');
  console.log(`drill passed: ${(bytes / 1e6).toFixed(1)} MB copy, restored in ${seconds.toFixed(1)} s, ${Object.values(before.rows).reduce((n, rows) => n + rows.length, 0)} rows compared`);
} finally {
  rmSync(dir, { recursive: true, force: true });
}
