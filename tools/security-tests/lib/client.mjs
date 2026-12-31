// A small client of the website API (docs/phase1-plan.md), shared by the security tests and the load test. It behaves like
// the browser: one cookie jar per person, an Origin header on everything that changes something.
import { createHmac, randomBytes } from 'node:crypto';
import { appendFileSync } from 'node:fs';
import { setTimeout as sleep } from 'node:timers/promises';

export const DUMMY_TURNSTILE = 'XXXX.DUMMY.TOKEN.XXXX';

export function config(env = process.env) {
  const base = (env.API_BASE_URL || 'http://127.0.0.1:8787').replace(/\/$/, '');
  return {
    base,
    origin: env.SEC_ORIGIN || new URL(base).origin,
    invite: env.SEC_INVITE || 'test-invite',
    eventsSecret: env.SEC_EVENTS_SECRET || '',
    modalToken: env.SEC_MODAL_TOKEN || '',
    fakeModal: env.SEC_FAKE_MODAL_URL || '',
    canaryFile: env.SEC_CANARY_FILE || '',
    allowSkips: env.SEC_ALLOW_SKIPS === '1',
  };
}

/** A value that must never show up in the server's log (checked by the log test). */
export function canary(value) {
  if (config().canaryFile) appendFileSync(config().canaryFile, `${value}\n`);
  return value;
}

/** An address from 198.18.0.0/15 (reserved for benchmarks): the local test hooks lift the per-address limits for these. */
export function testIp() {
  const [a, b, c] = randomBytes(3);
  return `198.${18 + (a & 1)}.${b}.${1 + (c % 254)}`;
}

/** An ordinary pretend address, for which the per-address limits apply. */
export function limitedIp() {
  const [a, b, c] = randomBytes(3);
  return `100.${64 + (a & 63)}.${b}.${1 + (c % 254)}`;
}

export const newEmail = (tag = 'u') => canary(`sectest-${tag}-${randomBytes(6).toString('hex')}@example.com`);
export const newPassword = () => canary(`CANARY-PW-${randomBytes(9).toString('hex')}`);

export class Client {
  constructor({ ip = testIp(), cfg = config() } = {}) {
    this.cfg = cfg;
    this.ip = ip;
    this.cookie = '';
  }

  url(path) {
    return new URL(path, `${this.cfg.base}/`).href;
  }

  /** `json` is sent as JSON; `raw` as it is. `ip: null` leaves out the test address, so that real limits apply. */
  async request(method, path, { json, raw, headers = {}, cookie = this.cookie, origin, ip = this.ip } = {}) {
    const url = this.url(path);
    const ours = new URL(url).origin === new URL(this.cfg.base).origin;
    const send = {};
    if (ours) {
      if (cookie) send.cookie = cookie;
      if (ip) send['x-test-client-ip'] = ip;
      const from = origin === undefined ? this.cfg.origin : origin;
      if (method !== 'GET' && method !== 'HEAD' && from) send.origin = from;
      if (json !== undefined) send['content-type'] = 'application/json';
    }
    const response = await fetch(url, {
      method,
      redirect: 'manual',
      headers: { ...send, ...headers },
      body: json !== undefined ? JSON.stringify(json) : raw,
      signal: AbortSignal.timeout(Number(process.env.SEC_TIMEOUT_MS || 30000)),
    });
    const bytes = Buffer.from(await response.arrayBuffer());
    let body = null;
    try {
      body = JSON.parse(bytes.toString('utf8'));
    } catch {}
    return { status: response.status, ok: response.ok, headers: response.headers, body, bytes, text: bytes.toString('utf8') };
  }

  get = (path, options) => this.request('GET', path, options);
  post = (path, json = {}, options) => this.request('POST', path, { json, ...options });
  del = (path, options) => this.request('DELETE', path, options);

  keepCookie(response) {
    const set = response.headers.getSetCookie().find((line) => line.startsWith('__Host-clipkit_session='));
    if (set) {
      this.cookie = set.split(';')[0];
      canary(this.cookie.slice('__Host-clipkit_session='.length) || 'CANARY-EMPTY');
    }
    return set;
  }

  signup(email = this.email, password = this.password, extra = {}) {
    return this.post('/api/auth/signup', { email, password, invite: this.cfg.invite, turnstile: DUMMY_TURNSTILE, ...extra });
  }

  async signin(email = this.email, password = this.password, options) {
    const response = await this.post('/api/auth/signin', { email, password, turnstile: DUMMY_TURNSTILE }, options);
    if (response.ok) this.keepCookie(response);
    return response;
  }

  /** Mails the local test hook caught for this address. */
  async mails(email = this.email, kind) {
    const response = await this.get(`/__test/outbox?to=${encodeURIComponent(email)}`);
    if (!response.ok) throw new Error(`no test mail hook (GET /__test/outbox answered ${response.status}); see section 13 of docs/security/phase1-requirements.md`);
    return response.body.messages.filter((mail) => !kind || mail.kind === kind);
  }

  async mailToken(kind, email = this.email) {
    for (let tries = 0; tries < 20; tries++) {
      const mail = (await this.mails(email, kind)).at(-1);
      if (mail) return canary(mail.token);
      await sleep(100);
    }
    throw new Error(`no ${kind} mail arrived`);
  }

  /** Confirms the address: the mailed link and the password typed at sign-up. */
  async verify() {
    return this.post('/api/auth/verify', { token: await this.mailToken('verify'), password: this.password });
  }

  async setCredits(balance) {
    const response = await this.post('/__test/credits', { email: this.email, balance });
    if (!response.ok) throw new Error(`no credits test hook (POST /__test/credits answered ${response.status})`);
  }

  async me() {
    const response = await this.get('/api/me');
    if (!response.ok) throw new Error(`GET /api/me answered ${response.status}`);
    return response.body.user ?? response.body;
  }

  async credits() {
    const response = await this.get('/api/credits');
    if (!response.ok) throw new Error(`GET /api/credits answered ${response.status}`);
    return response.body;
  }

  /** Starts an upload; `uploadParts` and `completeUpload` finish it. */
  startUpload({ name = 'talk.mp4', type = 'video/mp4', size }) {
    return this.post('/api/uploads', { name, type, size });
  }

  async uploadParts(upload, bytes) {
    const done = [];
    for (const part of upload.parts) {
      const from = (part.n - 1) * upload.partSize;
      const response = await this.request('PUT', part.url, { raw: bytes.subarray(from, from + upload.partSize) });
      if (!response.ok) return { failed: response };
      done.push({ n: part.n, etag: response.headers.get('etag') });
    }
    return { parts: done };
  }

  /** The whole upload of a small file that passes for a video. Returns `{uploadId, key, ...}`. */
  async upload(bytes = fakeVideo(), meta = {}) {
    const started = await this.startUpload({ size: bytes.length, ...meta });
    if (!started.ok) throw new Error(`POST /api/uploads answered ${started.status} ${started.text}`);
    const { parts, failed } = await this.uploadParts(started.body, bytes);
    if (failed) throw new Error(`uploading a part answered ${failed.status}`);
    const complete = await this.post(`/api/uploads/${started.body.uploadId}/complete`, { parts });
    if (!complete.ok) throw new Error(`completing the upload answered ${complete.status} ${complete.text}`);
    return started.body;
  }

  jobRequest(source, maxClips = 3) {
    return { source, options: { contentType: 'auto', language: 'auto', maxClips } };
  }

  /** An upload and a job for it. Returns `{id, key, uploadId, request}`. */
  async newJob(upload) {
    const up = upload ?? (await this.upload());
    const request = this.jobRequest({ type: 'upload', key: up.key });
    const response = await this.post('/api/jobs', request);
    if (!response.ok) throw new Error(`POST /api/jobs answered ${response.status} ${response.text}`);
    return { id: response.body.jobId, key: up.key, uploadId: up.uploadId, request };
  }

  job(id) {
    return this.get(`/api/jobs/${encodeURIComponent(id)}`);
  }
}

/** Bytes that begin like an MP4. A real engine will refuse them; the API must let them in. */
export function fakeVideo(size = 4096) {
  const bytes = Buffer.alloc(size);
  bytes.writeUInt32BE(24, 0);
  bytes.write('ftypisom', 4, 'ascii');
  bytes.write('isomiso2', 16, 'ascii');
  return bytes;
}

/** A new account, verified by its mail token and signed in. */
export async function newUser(tag = 'u', { credits } = {}) {
  const client = new Client();
  client.email = newEmail(tag);
  client.password = newPassword();
  const signed = await client.signup();
  if (!signed.ok) throw new Error(`sign-up answered ${signed.status} ${signed.text}`);
  const verified = await client.verify();
  if (!verified.ok) throw new Error(`verify answered ${verified.status} ${verified.text}`);
  client.cookie = '';
  const signedIn = await client.signin();
  if (!signedIn.ok) throw new Error(`sign-in answered ${signedIn.status} ${signedIn.text}`);
  client.id = String((await client.me()).id);
  if (credits !== undefined) await client.setCredits(credits);
  return client;
}

export const sign = (secret, body) => createHmac('sha256', secret).update(body).digest('hex');

/**
 * Sends an engine event as the engine would. `event` is `{seq, type, ...}`; `jobId` and `ts` are added (requirement X1).
 * `override` changes what a forger would change.
 */
export function sendEvent(jobId, event, { secret = config().eventsSecret, path = jobId, signature, body, cookie = '' } = {}) {
  const text = body ?? JSON.stringify({ jobId, ts: Math.floor(Date.now() / 1000), ...event });
  const headers = { 'content-type': 'application/json' };
  const made = signature === undefined ? sign(secret, text) : signature;
  if (made !== null) headers['x-clipkit-signature'] = made;
  return new Client().request('POST', `/internal/jobs/${encodeURIComponent(path)}/events`, { raw: text, headers, cookie, origin: null });
}

export const usage = (costUsd) => [{ kind: 'ai', provider: 'test', units: 1, costUsd }];

export const clip = (n = 1, extra = {}) => ({ n, title: `Clip ${n}`, seconds: 30, ...extra });
