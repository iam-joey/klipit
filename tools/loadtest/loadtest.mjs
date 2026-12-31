#!/usr/bin/env node
// Many people at once: each signs in, sends a video (or a link), waits for the clips and downloads them.
// See README.md. `node loadtest.mjs --help` lists the options.
import { execFileSync } from 'node:child_process';
import { readFileSync, writeFileSync } from 'node:fs';
import { setTimeout as sleep } from 'node:timers/promises';
import { parseArgs } from 'node:util';
import { Client, config, fakeVideo, newEmail, newPassword } from '../security-tests/lib/client.mjs';
import { startMock } from '../security-tests/mock/server.mjs';
import { s3FromEnv, startEngine } from './engine-sim.mjs';

const { values: args } = parseArgs({
  options: {
    users: { type: 'string', default: '100' },
    ramp: { type: 'string', default: '30' }, // seconds over which people arrive
    mix: { type: 'string', default: '0.5' }, // share that uploads; the rest paste a link
    clips: { type: 'string', default: '10' },
    containers: { type: 'string', default: '100' },
    'time-scale': { type: 'string', default: '1' }, // 0.02 = the pretend engine runs 50 times faster
    'max-wait': { type: 'string', default: '600' }, // seconds, in real-engine time
    'fail-rate': { type: 'string', default: '0' },
    credits: { type: 'string', default: '5000' },
    file: { type: 'string' },
    'size-kb': { type: 'string', default: '64' },
    'engine-port': { type: 'string', default: '8799' },
    'external-engine': { type: 'boolean', default: false },
    mock: { type: 'boolean', default: false },
    json: { type: 'string' },
    help: { type: 'boolean', default: false },
  },
});
if (args.help) {
  console.log(readFileSync(new URL('./README.md', import.meta.url), 'utf8'));
  process.exit(0);
}

const users = Number(args.users);
const scale = Number(args['time-scale']);
const clipsPerJob = Number(args.clips);
const maxWait = Number(args['max-wait']);
if (!(users >= 1 && users <= 1000) || !(scale > 0 && scale <= 1)) throw new Error('--users is 1 to 1000, --time-scale above 0 and at most 1');
const pollMs = Math.max(50, 2000 * scale);
const video = args.file ? readFileSync(args.file) : fakeVideo(Number(args['size-kb']) * 1024);
const fileName = args.file?.endsWith('.mov') ? { name: 'talk.mov', type: 'video/quicktime' } : { name: 'talk.mp4', type: 'video/mp4' };

// ---- the servers ----
let engine = null;
let mock = null;
let cfg = config();
if (args.mock) {
  const secret = 'loadtest-made-up-events-secret-0123456789';
  engine = await startEngine({ secret, containers: Number(args.containers), clips: clipsPerJob, timeScale: scale, failRate: Number(args['fail-rate']) });
  mock = await startMock({ eventsSecret: secret, modalUrl: `${engine.url}/start_job` });
  cfg = { ...cfg, base: mock.url, origin: mock.url, invite: 'test-invite' };
  process.env.API_BASE_URL = mock.url;
} else {
  if (!args['external-engine']) {
    engine = await startEngine({
      port: Number(args['engine-port']),
      secret: process.env.SEC_EVENTS_SECRET || process.env.ENGINE_EVENTS_SECRET,
      containers: Number(args.containers),
      clips: clipsPerJob,
      timeScale: scale,
      failRate: Number(args['fail-rate']),
      s3: s3FromEnv(),
      log: (line) => process.env.SIM_VERBOSE && console.log(line),
    });
    console.log(`pretend engine on ${engine.url}/start_job: the API's MODAL_START_URL must point here`);
  }
  if (process.env.SEC_API_DIR) {
    if (!/^[A-Za-z0-9-]{1,100}$/.test(cfg.invite)) throw new Error('SEC_INVITE: letters, digits and dashes only');
    execFileSync('npx', ['wrangler', 'd1', 'execute', process.env.SEC_D1_NAME || 'clipkit', '--local', '--command', `INSERT OR REPLACE INTO invites (code, max_uses, uses) VALUES ('${cfg.invite}', 1000000, 0)`], { cwd: process.env.SEC_API_DIR, stdio: ['ignore', 'ignore', 'inherit'] });
  }
}

// ---- measuring ----
const requests = [];
const problems = new Map();
const note = (what) => problems.set(what, (problems.get(what) ?? 0) + 1);

/** One API request, timed; 429, 5xx and dropped connections are counted and tried again. */
async function call(what, make) {
  for (let tries = 1; ; tries++) {
    const at = performance.now();
    try {
      const response = await make();
      requests.push({ what, ms: performance.now() - at });
      if (response.status !== 429 && response.status < 500) return response;
      note(`${what}: ${response.status} ${response.body?.code ?? ''}`);
      if (tries >= 5) return response;
    } catch (error) {
      note(`${what}: ${error.cause?.code ?? error.name}`);
      if (tries >= 5) throw error;
    }
    await sleep(250 * 2 ** tries);
  }
}

async function expect(what, make) {
  const response = await call(what, make);
  if (!response.ok) throw new Error(`${what}: ${response.status} ${response.body?.code ?? ''} ${response.body?.message ?? response.text.slice(0, 80)}`);
  return response;
}

// Accounts are made through the website's routes plus the local test hooks (mail outbox, set credits).
async function account() {
  const client = new Client({ cfg });
  client.email = newEmail('load');
  client.password = newPassword();
  await expect('sign up', () => client.signup());
  const token = await client.mailToken('verify');
  await expect('verify', () => client.post('/api/auth/verify', { token }));
  client.cookie = '';
  await expect('sign in', () => client.signin());
  await expect('set credits', () => client.post('/__test/credits', { email: client.email, balance: Number(args.credits) }));
  client.cookie = '';
  return client;
}

async function upload(client) {
  const started = (await expect('start upload', () => client.startUpload({ size: video.length, ...fileName }))).body;
  const parts = [];
  for (const part of started.parts) {
    const from = (part.n - 1) * started.partSize;
    const response = await expect('upload part', () => client.request('PUT', part.url, { raw: video.subarray(from, from + started.partSize) }));
    parts.push({ n: part.n, etag: response.headers.get('etag') });
  }
  await expect('complete upload', () => client.post(`/api/uploads/${started.uploadId}/complete`, { parts }));
  return { type: 'upload', key: started.key };
}

/** A real-engine second, whatever the scale. */
const since = (at) => (performance.now() - at) / 1000 / scale;

async function journey(client, index) {
  const result = { index, outcome: 'error', clips: 0, downloaded: 0 };
  const began = performance.now();
  try {
    await expect('sign in', () => client.signin());
    // Spread uploads and links evenly through the arrivals.
    const share = Number(args.mix);
    const uploads = Math.floor((index + 1) * share) > Math.floor(index * share);
    const source = uploads ? await upload(client) : { type: 'youtube', url: `https://youtu.be/${String(index).padStart(11, 'v')}` };
    result.source = source.type;
    const created = await expect('create job', () => client.post('/api/jobs', client.jobRequest(source, clipsPerJob)));
    const asked = performance.now();
    const id = created.body.jobId;
    let job;
    // Give up well after the target, so that the report says by how much it was missed.
    while (since(asked) < maxWait * 3) {
      await sleep(pollMs);
      const response = await call('poll job', () => client.job(id));
      if (!response.ok) continue;
      job = response.body;
      if (job.status !== 'queued') result.queueWait ??= since(asked);
      if (job.clips?.length) result.firstClip ??= since(asked);
      if (['done', 'failed', 'cancelled'].includes(job.status)) break;
    }
    result.outcome = job && ['done', 'failed', 'cancelled'].includes(job.status) ? job.status : 'timed out';
    if (result.outcome !== 'done') {
      note(`job ${result.outcome}: ${job?.error?.code ?? job?.status ?? 'no answer'}`);
      return result;
    }
    result.allClips = since(asked);
    result.journey = since(began);
    result.clips = job.clips.length;
    for (const clip of job.clips) {
      const response = await call('download', () => client.get(clip.downloadUrl));
      if (response.ok && response.bytes.length) result.downloaded += 1;
      else note(`download: ${response.status}`);
    }
  } catch (error) {
    note(error.message.slice(0, 120));
  }
  return result;
}

/** Runs `work(i)` for every i, at most `width` at a time. */
async function inBatches(count, width, work) {
  const out = new Array(count);
  let next = 0;
  await Promise.all(Array.from({ length: Math.min(width, count) }, async () => {
    while (next < count) {
      const i = next++;
      out[i] = await work(i);
    }
  }));
  return out;
}

const at = (numbers, share) => (numbers.length ? numbers[Math.min(numbers.length - 1, Math.ceil(share * numbers.length) - 1)] : NaN);
function spread(numbers, digits = 0) {
  const sorted = numbers.filter((n) => n !== undefined).sort((a, b) => a - b);
  if (!sorted.length) return { n: 0 };
  const fix = (n) => Number(n.toFixed(digits));
  return { n: sorted.length, p50: fix(at(sorted, 0.5)), p95: fix(at(sorted, 0.95)), max: fix(sorted.at(-1)) };
}

// ---- the run ----
console.log(`making ${users} accounts on ${cfg.base} ...`);
const accountsAt = performance.now();
const people = await inBatches(users, 10, () => account());
console.log(`  ${((performance.now() - accountsAt) / 1000).toFixed(1)} s. Now ${users} people arrive over ${args.ramp} s (times below are in real-engine seconds, scale ${scale}).`);
requests.length = 0;
problems.clear();

const startedAt = performance.now();
const progress = setInterval(() => console.log(`  ${since(startedAt).toFixed(0)} s: engine running ${engine?.stats.running ?? '?'}, finished ${engine?.stats.finished ?? '?'}`), 10000);
const results = await Promise.all(people.map(async (client, index) => {
  await sleep((Number(args.ramp) * 1000 * scale * index) / users);
  return journey(client, index);
}));
clearInterval(progress);

const done = results.filter((r) => r.outcome === 'done');
const clips = done.reduce((sum, r) => sum + r.clips, 0);
const downloaded = done.reduce((sum, r) => sum + r.downloaded, 0);
const report = {
  users,
  timeScale: scale,
  jobs: { done: done.length, failed: results.filter((r) => r.outcome === 'failed').length, other: results.filter((r) => !['done', 'failed'].includes(r.outcome)).length },
  clips: { made: clips, downloaded },
  seconds: {
    queueWait: spread(results.map((r) => r.queueWait)),
    firstClip: spread(results.map((r) => r.firstClip)),
    allClips: spread(done.map((r) => r.allClips)),
    signInToAllClips: spread(done.map((r) => r.journey)),
  },
  api: Object.fromEntries([...new Set(requests.map((r) => r.what))].map((what) => [what, spread(requests.filter((r) => r.what === what).map((r) => r.ms), 0)])),
  problems: Object.fromEntries([...problems].sort((a, b) => b[1] - a[1])),
  engine: engine ? { peakRunning: engine.stats.peakRunning, peakWaitingForAContainer: engine.machines.peakWaiting, eventsRefused: engine.stats.eventsRefused } : null,
};
const targets = [
  [`nobody waits more than ${maxWait} s for all clips`, done.length > 0 && done.every((r) => r.allClips <= maxWait) && results.every((r) => r.outcome !== 'timed out')],
  ['no job fails or gets stuck', done.length === users],
  ['every clip downloads', clips > 0 && downloaded === clips],
  ['no event is refused', !engine || engine.stats.eventsRefused === 0],
];
report.targets = Object.fromEntries(targets);
report.pass = targets.every(([, ok]) => ok);

console.log(`\njobs: ${report.jobs.done} done, ${report.jobs.failed} failed, ${report.jobs.other} other, of ${users}. Clips downloaded: ${downloaded} of ${clips}.`);
console.log('\nseconds (real-engine time)');
console.table(report.seconds);
console.log('API requests (milliseconds as measured)');
console.table(report.api);
if (problems.size) {
  console.log('problems (retried ones too)');
  console.table(report.problems);
}
if (report.engine) console.log(`engine: at most ${report.engine.peakRunning} jobs at once, ${report.engine.peakWaitingForAContainer} steps waiting for a container, ${report.engine.eventsRefused} events refused`);
for (const [name, ok] of targets) console.log(`${ok ? 'PASS' : 'FAIL'}  ${name}`);
if (args.json) writeFileSync(args.json, `${JSON.stringify(report, null, 2)}\n`);
mock?.close();
engine?.close();
process.exit(report.pass ? 0 : 1);
