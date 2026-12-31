#!/usr/bin/env node
// A pretend Modal: takes `start_job`, spends about as long as the real steps would, and posts signed events back. Its
// `probe` says every video runs an hour, after a moment.
// Every step needs one of a limited number of containers, so that waiting shows up the way it would.
// No AI, no speech service, no video work, nothing leaves the machine.
//
//   ENGINE_EVENTS_SECRET=... node engine-sim.mjs            (listens on 8799; MODAL_START_URL=http://127.0.0.1:8799/start_job
//                                                            and MODAL_PROBE_URL=http://127.0.0.1:8799/probe)
//
// With SIM_S3_ENDPOINT (and the local bucket's made-up keys) it also writes small clip and thumbnail files, so that the
// download links work against `wrangler dev`.
import { createHash, createHmac } from 'node:crypto';
import { createServer } from 'node:http';
import { setTimeout as sleep } from 'node:timers/promises';
import { pathToFileURL } from 'node:url';

/** Seconds per step on one small machine, for about an hour of podcast. Guesses until the real engine is measured. */
export const STEP_SECONDS = { coldStart: 5, probe: 3, fetch: 20, transcript: 30, pick: 45, render: 60, finish: 3 };

const sha = (text) => createHash('sha256').update(text).digest('hex');
const mac = (key, text) => createHmac('sha256', key).update(text).digest();
const uri = (text) => encodeURIComponent(text).replace(/[!'()*]/g, (c) => `%${c.charCodeAt(0).toString(16).toUpperCase()}`);

/** A presigned S3 PUT (SigV4), enough for the local bucket. */
function presignPut({ endpoint, bucket, accessKey, secretKey }, key) {
  const url = new URL(`${endpoint.replace(/\/$/, '')}/${bucket}/${key.split('/').map(uri).join('/')}`);
  const stamp = new Date().toISOString().replace(/[-:]|\.\d{3}/g, '');
  const scope = `${stamp.slice(0, 8)}/auto/s3/aws4_request`;
  const query = Object.entries({ 'X-Amz-Algorithm': 'AWS4-HMAC-SHA256', 'X-Amz-Credential': `${accessKey}/${scope}`, 'X-Amz-Date': stamp, 'X-Amz-Expires': '600', 'X-Amz-SignedHeaders': 'host' })
    .map(([name, value]) => `${uri(name)}=${uri(value)}`)
    .sort()
    .join('&');
  const request = ['PUT', url.pathname, query, `host:${url.host}\n`, 'host', 'UNSIGNED-PAYLOAD'].join('\n');
  const signing = [stamp.slice(0, 8), 'auto', 's3', 'aws4_request'].reduce((key, part) => mac(key, part), `AWS4${secretKey}`);
  const signature = mac(signing, ['AWS4-HMAC-SHA256', stamp, scope, sha(request)].join('\n')).toString('hex');
  return `${url.origin}${url.pathname}?${query}&X-Amz-Signature=${signature}`;
}

/** At most `size` things at once, first come first served. */
function pool(size) {
  let free = size;
  const waiting = [];
  return {
    peakWaiting: 0,
    async use(work) {
      if (free > 0) free -= 1;
      else {
        await new Promise((resolve) => {
          waiting.push(resolve);
          this.peakWaiting = Math.max(this.peakWaiting, waiting.length);
        });
      }
      try {
        return await work();
      } finally {
        const next = waiting.shift();
        if (next) next();
        else free += 1;
      }
    },
  };
}

export async function startEngine({
  port = 0,
  secret,
  token = '',
  containers = 100,
  clips = 10,
  timeScale = 1,
  failRate = 0,
  jobCostUsd = 0.3,
  s3 = null,
  log = () => {},
} = {}) {
  if (!secret) throw new Error('the events secret is needed');
  const machines = pool(containers);
  const stats = { started: 0, finished: 0, running: 0, peakRunning: 0, eventsRefused: 0, objectsFailed: 0 };
  const jitter = () => 0.8 + Math.random() * 0.4;
  const step = (name) => machines.use(() => sleep((STEP_SECONDS.coldStart + STEP_SECONDS[name] * jitter()) * timeScale * 1000));

  async function run(job) {
    stats.started += 1;
    stats.running += 1;
    stats.peakRunning = Math.max(stats.peakRunning, stats.running);
    let seq = 0;
    let stopped = false;
    const send = async (event) => {
      if (stopped) return;
      const body = JSON.stringify({ jobId: job.jobId, ts: Math.floor(Date.now() / 1000), seq: seq++, ...event });
      for (let tries = 1; tries <= 6; tries++) {
        try {
          const response = await fetch(job.callbackUrl, { method: 'POST', headers: { 'content-type': 'application/json', 'x-clipkit-signature': createHmac('sha256', secret).update(body).digest('hex') }, body, signal: AbortSignal.timeout(30000) });
          const answer = await response.json().catch(() => ({}));
          if (answer.cancel) stopped = true;
          if (response.ok) return;
          if (response.status < 500 && response.status !== 429) break;
        } catch (error) {
          log(`event ${job.jobId}: ${error.cause?.code ?? error.name}`);
        }
        await sleep(200 * 2 ** tries);
      }
      stats.eventsRefused += 1;
      log(`event ${job.jobId} ${event.type} was not accepted`);
    };
    const usage = (kind, share) => [{ kind, provider: 'sim', units: 1, costUsd: Number((jobCostUsd * share).toFixed(6)) }];
    const count = Math.max(1, Math.min(clips, job.options?.maxClips ?? clips));
    const whole = async (name, extra = {}) => {
      if (stopped) return;
      await send({ type: 'step_started', step: name });
      await step(name);
      await send({ type: 'step_done', step: name, ...extra });
    };
    try {
      await whole('fetch');
      if (Math.random() < failRate) return await send({ type: 'failed', step: 'fetch', error: { code: 'service_down' } });
      await whole('transcript', { usage: usage('speech', 0.15) });
      await whole('pick', { usage: usage('ai', 0.55) });
      if (!stopped) await send({ type: 'step_started', step: 'render' });
      await Promise.all(
        Array.from({ length: count }, async (_, at) => {
          if (stopped) return;
          await step('render');
          if (s3 && !stopped) {
            for (const [ending, size] of [['mp4', 2048], ['jpg', 512]]) {
              const response = await fetch(presignPut(s3, `${job.r2Prefix}clips/${at + 1}.${ending}`), { method: 'PUT', body: Buffer.alloc(size, at) }).catch(() => null);
              if (!response?.ok) stats.objectsFailed += 1;
            }
          }
          await send({ type: 'clip_ready', clip: { n: at + 1, title: `Clip ${at + 1}`, seconds: 30 }, usage: usage('render', 0.3 / count) });
        }),
      );
      await whole('finish');
      await send({ type: 'done' });
    } finally {
      stats.running -= 1;
      stats.finished += 1;
    }
  }

  const seen = new Set();
  const server = createServer((request, response) => {
    let body = '';
    request.on('data', (chunk) => (body += chunk));
    request.on('end', () => {
      const answer = (status, value) => {
        response.writeHead(status, { 'content-type': 'application/json' });
        response.end(JSON.stringify(value));
      };
      // As on Modal, only POST is served; the API's watchdog reads a 404 as the engine not being there.
      if (request.method !== 'POST') return answer(405, {});
      if (request.url !== '/start_job' && request.url !== '/probe') return answer(404, {});
      if (token && request.headers.authorization !== `Bearer ${token}`) return answer(401, {});
      // Not one of the job machines: a probe is small and quick.
      if (request.url === '/probe') return void sleep(STEP_SECONDS.probe * timeScale * 1000).then(() => answer(200, { durationSeconds: 3600, title: 'A simulated video', width: 1920, height: 1080 }));
      let job;
      try {
        job = JSON.parse(body);
      } catch {
        return answer(400, {});
      }
      answer(200, { ok: true });
      if (seen.has(job.jobId)) return;
      seen.add(job.jobId);
      run(job).catch((error) => log(`job ${job.jobId}: ${error.message}`));
    });
  });
  await new Promise((resolve, reject) => {
    server.once('error', reject);
    server.listen(port, '127.0.0.1', 4096, resolve);
  });
  return { url: `http://127.0.0.1:${server.address().port}`, stats, machines, close: () => (server.closeAllConnections(), server.close()) };
}

export function s3FromEnv(env = process.env) {
  if (!env.SIM_S3_ENDPOINT) return null;
  return { endpoint: env.SIM_S3_ENDPOINT, bucket: env.SIM_S3_BUCKET || 'clipkit-files', accessKey: env.SIM_S3_ACCESS_KEY_ID || 'local-access-key-id', secretKey: env.SIM_S3_SECRET_ACCESS_KEY || 'local-secret-access-key' };
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const env = process.env;
  const engine = await startEngine({
    port: Number(env.PORT || 8799),
    secret: env.ENGINE_EVENTS_SECRET || env.SEC_EVENTS_SECRET,
    token: env.MODAL_START_TOKEN || '',
    containers: Number(env.SIM_CONTAINERS || 100),
    clips: Number(env.SIM_CLIPS || 10),
    timeScale: Number(env.SIM_TIME_SCALE || 1),
    failRate: Number(env.SIM_FAIL_RATE || 0),
    s3: s3FromEnv(),
    log: console.log,
  });
  console.log(`pretend engine on ${engine.url}/start_job`);
}
