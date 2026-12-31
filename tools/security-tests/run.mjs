#!/usr/bin/env node
// One command for the whole suite.
//   node run.mjs                against API_BASE_URL (default http://127.0.0.1:8787, `wrangler dev`)
//   node run.mjs --mock         against the built-in mock: proves the suite itself runs
//   node run.mjs --self-test    against the mock with one protection at a time switched off: proves the suite notices
import { execFileSync, spawn } from 'node:child_process';
import { mkdtempSync, readdirSync, rmSync, writeFileSync, appendFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { startFakeModal } from './lib/fake-modal.mjs';
import { startMock } from './mock/server.mjs';

const here = fileURLToPath(new URL('.', import.meta.url));
const files = readdirSync(join(here, 'tests')).filter((name) => name.endsWith('.test.mjs')).sort();
const args = process.argv.slice(2);
const only = args.filter((arg) => !arg.startsWith('--'));
const chosen = only.length ? files.filter((name) => only.some((part) => name.includes(part))) : files;

/** Writes the invite code into the local D1 of `wrangler dev` (SEC_API_DIR = .../apps/api). There is no remote option. */
function addInvite(env) {
  const code = env.SEC_INVITE || 'test-invite';
  if (!/^[A-Za-z0-9-]{1,100}$/.test(code)) throw new Error('SEC_INVITE: letters, digits and dashes only');
  const sql = `INSERT OR REPLACE INTO invites (code, max_uses, uses) VALUES ('${code}', 1000000, 0)`;
  execFileSync('npx', ['wrangler', 'd1', 'execute', env.SEC_D1_NAME || 'clipkit', '--local', '--command', sql], { cwd: env.SEC_API_DIR, stdio: ['ignore', 'ignore', 'inherit'] });
}

/** Runs one test file in its own process. */
function runFile(file, env, quiet) {
  return new Promise((resolve) => {
    const child = spawn(process.execPath, ['--test', ...(quiet ? ['--test-reporter=dot'] : ['--test-reporter=spec']), join(here, 'tests', file)], { env, stdio: quiet ? 'ignore' : 'inherit' });
    child.on('exit', (code) => resolve(code === 0));
  });
}

async function suite({ mockBugs, quiet = false, files: list }) {
  const work = mkdtempSync(join(tmpdir(), 'clipkit-sec-'));
  const env = { ...process.env, SEC_CANARY_FILE: join(work, 'canaries') };
  writeFileSync(env.SEC_CANARY_FILE, '');
  let fake = null;
  let mock = null;
  if (env.SEC_FAKE_MODAL !== 'off') {
    fake = await startFakeModal(Number(env.SEC_FAKE_MODAL_PORT || (mockBugs ? 0 : 8799)));
    env.SEC_FAKE_MODAL_URL = fake.url;
  }
  if (mockBugs) {
    const log = join(work, 'mock.log');
    writeFileSync(log, '');
    mock = await startMock({ bugs: mockBugs, modalUrl: `${fake.url}/start_job`, urlTtl: 4, log: (line) => appendFileSync(log, `${line}\n`) });
    Object.assign(env, { API_BASE_URL: mock.url, SEC_ORIGIN: mock.url, SEC_EVENTS_SECRET: mock.eventsSecret, SEC_MODAL_TOKEN: mock.modalToken, SEC_INVITE: 'test-invite', SEC_LOG_FILE: log });
  }
  if (!mockBugs && env.SEC_API_DIR) addInvite(env);
  const failed = [];
  for (const file of list) if (!(await runFile(file, env, quiet))) failed.push(file);
  mock?.close();
  fake?.close();
  rmSync(work, { recursive: true, force: true });
  return failed;
}

// Which file must go red when a protection is missing.
const EXPECTED = {
  idor: '20-isolation',
  uploadkey: '20-isolation',
  presign: '20-isolation',
  links: '30-uploads',
  types: '30-uploads',
  race: '40-credits',
  nocap: '40-credits',
  regrant: '80-delete',
  nolength: '50-events',
  anylength: '50-events',
  hijack: '10-auth',
  nochallenge: '90-ratelimit',
  loose: '50-events',
  unsigned: '50-events',
  replay: '50-events',
  crossjob: '50-events',
  freeclips: '50-events',
  csrf: '60-web',
  nolimit: '90-ratelimit',
  xff: '90-ratelimit',
  enumeration: '10-auth',
  cookie: '10-auth',
  logs: '95-logs',
};

if (args.includes('--self-test')) {
  console.log('clean mock: every test must pass');
  const clean = await suite({ mockBugs: [], quiet: true, files });
  console.log(clean.length ? `  FAIL  ${clean.join(', ')}` : '  ok');
  let wrong = clean.length;
  for (const [bug, expected] of Object.entries(EXPECTED)) {
    const list = files.filter((name) => name.startsWith(expected));
    // The log check needs something in the log: run the sign-ins first.
    const run = bug === 'logs' ? [...files.filter((name) => name.startsWith('10-auth')), ...list] : list;
    const failed = await suite({ mockBugs: [bug], quiet: true, files: run });
    const caught = failed.some((name) => name.startsWith(expected));
    console.log(`  ${caught ? 'ok  ' : 'FAIL'}  without "${bug}" protection, ${expected} ${caught ? 'fails as it should' : 'still passes'}`);
    if (!caught) wrong += 1;
  }
  console.log(wrong ? `${wrong} problem(s) with the suite` : 'the suite passes a good API and catches every planted hole');
  process.exit(wrong ? 1 : 0);
} else {
  const mockBugs = args.includes('--mock') ? (process.env.MOCK_BUGS || '').split(',').filter(Boolean) : null;
  if (!mockBugs && process.env.SEC_FAKE_MODAL !== 'off') console.log(`fake Modal on port ${process.env.SEC_FAKE_MODAL_PORT || 8799}: the API needs MODAL_START_URL=http://127.0.0.1:${process.env.SEC_FAKE_MODAL_PORT || 8799}/start_job`);
  const failed = await suite({ mockBugs, files: chosen });
  console.log(failed.length ? `\nFAILED: ${failed.join(', ')}` : '\nall security tests passed');
  process.exit(failed.length ? 1 : 0);
}
