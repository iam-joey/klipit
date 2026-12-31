// A small, in-memory stand-in for apps/api that follows docs/phase1-plan.md and docs/security/phase1-requirements.md.
// It exists to prove the tests and the load test work. It is NOT the product and not code to copy: nothing is stored,
// passwords are hashed cheaply.
//
// MOCK_BUGS=idor,replay,...  switches protections off, to see that the tests notice (see BUGS below).
import { createHash, createHmac, randomBytes, scryptSync, timingSafeEqual } from 'node:crypto';
import { createServer } from 'node:http';
import { setTimeout as sleep } from 'node:timers/promises';
import { pathToFileURL } from 'node:url';

export const BUGS = ['idor', 'uploadkey', 'nolimit', 'xff', 'types', 'unsigned', 'replay', 'crossjob', 'race', 'presign', 'csrf', 'freeclips', 'enumeration', 'cookie', 'links', 'logs', 'nocap', 'regrant', 'nolength', 'loose', 'anylength', 'hijack', 'nochallenge'];

const TYPES = { 'video/mp4': 'mp4', 'video/quicktime': 'mov', 'video/webm': 'webm', 'video/x-matroska': 'mkv' };
const MAX_BYTES = 4 * 1024 ** 3;
const SIGNUP_CREDITS = 100;
const MARGIN = 3;

const rand = (n = 16) => randomBytes(n).toString('base64url');
const sha = (text) => createHash('sha256').update(text).digest('hex');
const now = () => Math.floor(Date.now() / 1000);
const same = (a, b) => a.length === b.length && timingSafeEqual(Buffer.from(a), Buffer.from(b));

class Problem extends Error {
  constructor(status, code, message, headers = {}) {
    super(message);
    Object.assign(this, { status, code, headers });
  }
}
const fail = (status, code, message, headers) => {
  throw new Problem(status, code, message, headers);
};
const notFound = () => fail(404, 'not_found', 'There is no such thing.');

export async function startMock(options = {}) {
  const {
    port = 0,
    bugs = [],
    eventsSecret = 'mock-events-secret-0123456789abcdef',
    modalUrl = '',
    modalToken = 'mock-modal-token',
    invite = 'test-invite',
    urlTtl = 3600,
    hooks = true,
    log = () => {},
  } = options;
  const bug = (name) => bugs.includes(name);

  const users = new Map(); // email -> user
  const welcomed = new Set(); // hashes of addresses that had the welcome credits, kept after deletion
  const byId = new Map();
  const sessions = new Map(); // sha(token) -> userId
  const tokens = new Map(); // token -> {userId, kind, expires}
  const outbox = [];
  const uploads = new Map();
  const objects = new Map();
  const jobs = new Map();
  const attempts = new Map();
  const urlKey = randomBytes(32);
  let base = '';

  // ---- limits ----
  function limit(key, max, seconds) {
    if (bug('nolimit')) return;
    const times = (attempts.get(key) ?? []).filter((at) => now() - at < seconds);
    if (times.length >= max) fail(429, 'busy', 'Too many attempts. Try again later.', { 'retry-after': String(seconds) });
    times.push(now());
    attempts.set(key, times);
  }
  const clientIp = (request) => (bug('xff') && request.headers['x-forwarded-for']) || (hooks && request.headers['x-test-client-ip']) || request.socket.remoteAddress;
  const exempt = (ip) => hooks && /^198\.(18|19)\./.test(ip);
  const limitIp = (request, what, max, seconds) => {
    const ip = clientIp(request);
    if (!exempt(ip)) limit(`${what}:ip:${ip}`, max, seconds);
  };

  // ---- credits ----
  const balanceOf = (user) => user.ledger.reduce((sum, line) => sum + line.delta, 0);
  const heldBy = (user, except) => [...jobs.values()].filter((job) => job.userId === user.id && job !== except && active(job)).reduce((sum, job) => sum + job.hold, 0);
  const active = (job) => job.status === 'queued' || job.status === 'running';
  const estimate = (source) => (source.type === 'youtube' ? 20 : 10);

  function settle(job) {
    const user = byId.get(job.userId);
    const wanted = Math.ceil(job.costUsd * MARGIN * 100 - 1e-9);
    const charge = Math.max(0, Math.min(wanted, job.hold, balanceOf(user) - heldBy(user, job)));
    if (charge > 0) user.ledger.push({ delta: -charge, kind: 'job', job: job.id });
  }

  function end(job, status) {
    if (!active(job)) return;
    // X3: once a clip was delivered, what was used is paid for.
    if (status === 'done' || (job.clips.length > 0 && !bug('freeclips'))) settle(job);
    job.status = status;
  }

  // ---- presigned links ----
  const signUrl = (method, key, date, ttl, extra) => createHmac('sha256', urlKey).update([method, key, date, ttl, extra].join('\n')).digest('hex');
  function presign(method, key, extra = '') {
    const date = now();
    const query = new URLSearchParams({ 'X-Amz-Date': date, 'X-Amz-Expires': urlTtl, 'X-Amz-Signature': signUrl(method, key, date, urlTtl, extra) });
    if (extra) query.set('part', extra);
    return `${base}/_r2/${key}?${query}`;
  }

  async function r2(request, url, body) {
    const key = decodeURIComponent(url.pathname.slice('/_r2/'.length));
    const q = url.searchParams;
    const date = Number(q.get('X-Amz-Date'));
    const ttl = Number(q.get('X-Amz-Expires'));
    const extra = q.get('part') ?? '';
    if (!bug('presign')) {
      const good = signUrl(request.method, key, date, ttl, extra);
      if (!same(good, q.get('X-Amz-Signature') ?? '') || now() >= date + ttl) fail(403, 'forbidden', 'This link does not work.');
    }
    if (request.method === 'PUT') {
      const [uploadId, n] = extra.split(':');
      const upload = uploads.get(uploadId);
      if (!upload) notFound();
      if (body.length > upload.size && !bug('types')) fail(400, 'bad_input', 'That is more than was declared.');
      upload.received.set(Number(n), body);
      return { headers: { etag: `"${sha(body).slice(0, 32)}"` }, body: {} };
    }
    const object = objects.get(key);
    if (!object) notFound();
    return { headers: { 'content-type': 'application/octet-stream' }, raw: object };
  }

  // ---- events (the engine's, or the pretend engine's) ----
  function applyEvent(job, event) {
    if (!active(job)) return { ignored: true };
    if (job.seen.has(event.seq) && !bug('replay')) return { duplicate: true };
    job.seen.add(event.seq);
    for (const line of event.usage ?? []) job.costUsd += line.costUsd;
    if (job.status === 'queued') job.status = 'running';
    if (event.type === 'clip_ready') {
      const n = event.clip.n;
      const key = `u/${job.userId}/j/${job.id}/clips/${n}.mp4`;
      objects.set(key, Buffer.from(`clip ${n} of ${job.id}`));
      if (!job.clips.some((clip) => clip.n === n)) job.clips.push({ n, title: event.clip.title, seconds: event.clip.seconds, key });
    }
    if (bug('replay') && event.type === 'done') {
      settle(job);
      return { ok: true };
    }
    if (event.type === 'done') end(job, 'done');
    if (event.type === 'failed') {
      job.error = 'The video could not be processed.';
      end(job, 'failed');
    }
    return { ok: true };
  }

  function events(request, path, raw) {
    const signature = request.headers['x-clipkit-signature'] ?? '';
    if (!bug('unsigned') && !same(createHmac('sha256', eventsSecret).update(raw).digest('hex'), signature)) fail(401, 'not_signed_in', 'Bad signature.');
    let event;
    try {
      event = JSON.parse(raw.toString('utf8'));
    } catch {
      fail(400, 'bad_input', 'Not JSON.');
    }
    if (!bug('crossjob')) {
      if (event.jobId !== path && !(bug('loose') && event.jobId === undefined)) fail(400, 'bad_input', 'That event is for another job.');
      if (!(Math.abs(now() - event.ts) <= 300) && !(bug('loose') && event.ts === undefined)) fail(400, 'bad_input', 'That event is too old.');
    }
    const job = jobs.get(path);
    if (!job) notFound();
    const types = ['step_started', 'step_done', 'clip_ready', 'failed', 'done'];
    const number = (value, max) => typeof value === 'number' && value >= 0 && value <= max;
    if (raw.length > 65536 || !types.includes(event.type) || !Number.isInteger(event.seq) || event.seq < 0) fail(400, 'bad_input', 'Bad event.');
    if (!(event.usage ?? []).every((line) => number(line.costUsd, 50) && number(line.units, 1e9))) fail(400, 'bad_input', 'Bad usage.');
    if (event.type === 'clip_ready' && !(Number.isInteger(event.clip?.n) && event.clip.n >= 1 && event.clip.n <= 200 && String(event.clip.title).length <= 100)) fail(400, 'bad_input', 'Bad clip.');
    return { body: applyEvent(job, event) };
  }

  async function start(job) {
    // Without a Modal to call, the job simply waits.
    if (!modalUrl) return;
    await fetch(modalUrl, {
      method: 'POST',
      headers: { authorization: `Bearer ${modalToken}`, 'content-type': 'application/json' },
      body: JSON.stringify({ jobId: job.id, userId: job.userId, source: job.source, options: job.options, maxSeconds: bug('nolength') ? undefined : bug('anylength') ? 4 * 3600 : Math.max(60, job.hold * 60), r2Prefix: `u/${job.userId}/j/${job.id}/`, callbackUrl: `${base}/internal/jobs/${job.id}/events` }),
    }).catch(() => end(job, 'failed'));
  }

  // ---- links ----
  function youtubeId(text) {
    let url;
    try {
      url = new URL(text);
    } catch {
      return null;
    }
    if (url.protocol !== 'https:' || url.username || url.password || url.port) return null;
    let id = null;
    if (url.hostname === 'youtu.be') id = url.pathname.slice(1);
    else if (['youtube.com', 'www.youtube.com', 'm.youtube.com'].includes(url.hostname) && url.pathname === '/watch') id = url.searchParams.get('v');
    return /^[A-Za-z0-9_-]{11}$/.test(id ?? '') ? id : null;
  }

  function sourceFor(user, source) {
    if (source?.type === 'youtube') {
      if (bug('links')) return { type: 'youtube', url: String(source.url) };
      const id = youtubeId(source.url);
      if (!id) fail(400, 'bad_input', 'Paste a YouTube link.');
      return { type: 'youtube', url: `https://www.youtube.com/watch?v=${id}` };
    }
    if (source?.type === 'upload') {
      const upload = [...uploads.values()].find((one) => one.key === source.key);
      if (!upload || !upload.complete || (upload.userId !== user.id && !bug('uploadkey'))) notFound();
      return { type: 'upload', key: upload.key };
    }
    return fail(400, 'bad_input', 'Say what to make clips from.');
  }

  // ---- the website's routes ----
  function sessionUser(request) {
    const token = /(?:^|;\s*)__Host-clipkit_session=([^;]+)/.exec(request.headers.cookie ?? '')?.[1];
    const user = token && byId.get(sessions.get(sha(token)));
    return user || fail(401, 'not_signed_in', 'Sign in first.');
  }
  const cookie = (value, maxAge) => `__Host-clipkit_session=${value}; Path=/; ${bug('cookie') ? '' : 'HttpOnly; '}Secure; SameSite=Lax; Max-Age=${maxAge}`;
  const hash = (password, salt) => scryptSync(password, salt, 32, { N: 1024 }).toString('hex');
  const turnstile = (data) => data.turnstile || fail(400, 'bad_input', 'Please complete the check.');
  const password = (text) => {
    if (typeof text !== 'string' || text.length < 10 || text.length > 128) fail(400, 'bad_input', 'Use 10 to 128 characters.');
    return text;
  };
  const email = (text) => {
    const clean = String(text ?? '').trim().toLowerCase();
    return /^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(clean) && clean.length <= 254 ? clean : fail(400, 'bad_input', 'That is not an email address.');
  };
  /** `chosen` is the password typed at the sign-up this link belongs to (hashed). */
  function mail(user, kind, chosen) {
    if (kind === 'reset') for (const [token, entry] of tokens) if (entry.userId === user.id && entry.kind === kind) tokens.delete(token);
    const token = rand(32);
    tokens.set(token, { userId: user.id, kind, chosen, expires: now() + (kind === 'reset' ? 1800 : 86400) });
    outbox.push({ to: user.email, kind, token });
  }
  function takeToken(token, kind) {
    const entry = tokens.get(token);
    if (!entry || entry.kind !== kind || entry.expires < now()) fail(400, 'bad_input', 'This link no longer works.');
    tokens.delete(token);
    return byId.get(entry.userId);
  }
  const endSessions = (user) => {
    for (const [key, id] of sessions) if (id === user.id) sessions.delete(key);
  };
  const myJob = (user, id) => {
    const job = jobs.get(id);
    return job && (job.userId === user.id || bug('idor')) ? job : notFound();
  };
  const view = (job) => ({
    jobId: job.id,
    status: job.status,
    queuePosition: job.status === 'queued' ? 1 : 0,
    etaSeconds: 0,
    steps: [],
    error: job.error ?? null,
    clips: job.clips.map(({ key, ...clip }) => ({ ...clip, previewUrl: presign('GET', key), downloadUrl: presign('GET', key) })),
  });

  async function api(request, url, data) {
    const route = `${request.method} ${url.pathname}`;
    if (route === 'POST /api/auth/signup') {
      limitIp(request, 'signup', 5, 3600);
      turnstile(data);
      const address = email(data.email);
      const secret = password(data.password);
      if (data.invite !== invite) fail(403, 'invite_required', 'Enter your invite code.');
      const known = users.get(address);
      if (known) {
        if (bug('enumeration')) fail(409, 'bad_input', 'There is an account with that email already.');
        if (!known.verified) mail(known, 'verify', hash(secret, known.salt));
        return { body: { ok: true } };
      }
      const salt = rand();
      // No password until the one typed here is typed again with the mailed link.
      const user = { id: rand(), email: address, salt, hash: '', verified: false, ledger: [] };
      users.set(address, user);
      byId.set(user.id, user);
      mail(user, 'verify', hash(secret, salt));
      return { body: { ok: true } };
    }
    if (route === 'POST /api/auth/verify') {
      limitIp(request, 'token', 10, 600);
      const link = tokens.get(data.token);
      const owner = link?.kind === 'verify' ? byId.get(link.userId) : null;
      let chosen = link?.chosen;
      if (owner && !owner.verified && !bug('hijack')) {
        const typed = hash(String(data.password), owner.salt);
        const match = [...tokens.values()].find((one) => one.userId === owner.id && one.kind === 'verify' && one.chosen === typed);
        if (!match) fail(403, 'bad_input', 'That is not the password chosen at sign-up.');
        chosen = typed;
      }
      const user = takeToken(data.token, 'verify');
      if (!user.verified) user.hash = chosen;
      if (!user.verified && (bug('regrant') || !welcomed.has(sha(user.email)))) user.ledger.push({ delta: SIGNUP_CREDITS, kind: 'signup' });
      welcomed.add(sha(user.email));
      user.verified = true;
      return { body: { ok: true } };
    }
    if (route === 'POST /api/auth/signin') {
      const address = String(data.email ?? '').trim().toLowerCase();
      if (bug('logs')) log(`signin ${address} ${data.password}`);
      const failures = `signin:email:${address}`;
      if (!bug('nolimit') && (attempts.get(failures) ?? []).filter((at) => now() - at < 900).length >= 10) fail(429, 'busy', 'Too many attempts. Try again later.', { 'retry-after': '900' });
      const ip = clientIp(request);
      const byIp = `signin:ip:${ip}`;
      if (!exempt(ip) && !bug('nolimit') && (attempts.get(byIp) ?? []).filter((at) => now() - at < 900).length >= 30) fail(429, 'busy', 'Too many attempts. Try again later.', { 'retry-after': '900' });
      if (!bug('nochallenge') && !data.turnstile && (attempts.get(failures) ?? []).filter((at) => now() - at < 900).length >= 3) fail(400, 'turnstile_failed', 'Please complete the check.');
      const user = users.get(address);
      const good = hash(String(data.password), user?.salt ?? 'none') === user?.hash;
      if (!good || !user?.verified) {
        for (const key of [failures, byIp]) attempts.set(key, [...(attempts.get(key) ?? []), now()]);
        if (bug('enumeration') && !user) fail(401, 'not_signed_in', 'There is no account with that email.');
        fail(401, 'not_signed_in', 'The email or the password is not right.');
      }
      const token = rand(32);
      sessions.set(sha(token), user.id);
      return { headers: { 'set-cookie': cookie(token, 30 * 86400) }, body: { id: user.id, email: user.email } };
    }
    if (route === 'POST /api/auth/forgot') {
      limitIp(request, 'forgot', 10, 3600);
      turnstile(data);
      const address = email(data.email);
      limit(`forgot:email:${address}`, 3, 3600);
      const user = users.get(address);
      if (!user && bug('enumeration')) notFound();
      if (user) mail(user, 'reset');
      return { body: { ok: true } };
    }
    if (route === 'POST /api/auth/reset') {
      limitIp(request, 'token', 10, 600);
      const secret = password(data.password);
      const user = takeToken(data.token, 'reset');
      user.hash = hash(secret, user.salt);
      user.verified = true;
      endSessions(user);
      return { body: { ok: true } };
    }

    const user = sessionUser(request);
    if (route === 'POST /api/auth/signout') {
      const token = /__Host-clipkit_session=([^;]+)/.exec(request.headers.cookie)[1];
      sessions.delete(sha(token));
      return { headers: { 'set-cookie': cookie('', 0) }, body: { ok: true } };
    }
    if (route === 'GET /api/me') return { body: { id: user.id, email: user.email } };
    if (route === 'DELETE /api/me') {
      if (data.password !== undefined && hash(String(data.password), user.salt) !== user.hash) fail(403, 'bad_input', 'That password is not right.');
      endSessions(user);
      for (const [id, job] of jobs) if (job.userId === user.id) jobs.delete(id);
      for (const [id, upload] of uploads) if (upload.userId === user.id) uploads.delete(id);
      for (const key of objects.keys()) if (key.startsWith(`u/${user.id}/`)) objects.delete(key);
      users.delete(user.email);
      byId.delete(user.id);
      return { body: { ok: true } };
    }
    if (route === 'GET /api/credits') return { body: { balance: balanceOf(user), held: heldBy(user), history: [] } };

    if (route === 'POST /api/uploads') {
      const { name, size, type } = data;
      const extension = TYPES[type];
      if (!bug('types') && (!extension || typeof name !== 'string' || !name.toLowerCase().endsWith(`.${extension}`) || !Number.isInteger(size) || size < 1 || size > MAX_BYTES)) fail(400, 'bad_input', 'Upload an MP4, MOV, WebM or MKV video of at most 4 GB.');
      const id = rand();
      const key = bug('types') ? `u/${user.id}/uploads/${id}/${name}` : `u/${user.id}/uploads/${id}/source.${extension}`;
      const partSize = 8 * 1024 * 1024;
      uploads.set(id, { id, userId: user.id, key, size, received: new Map(), complete: false });
      const count = Math.max(1, Math.min(10000, Math.ceil(size / partSize) || 1));
      return { body: { uploadId: id, key, partSize, parts: Array.from({ length: count }, (_, i) => ({ n: i + 1, url: presign('PUT', key, `${id}:${i + 1}`) })) } };
    }
    const upload = /^\/api\/uploads\/([^/]+)(\/complete)?$/.exec(url.pathname);
    if (upload) {
      const one = uploads.get(upload[1]);
      if (!one || (one.userId !== user.id && !bug('idor'))) notFound();
      if (request.method === 'GET' && !upload[2]) {
        const count = Math.max(1, Math.ceil(one.size / (8 * 1024 * 1024)));
        return { body: { uploadId: one.id, key: one.key, partSize: 8 * 1024 * 1024, parts: Array.from({ length: count }, (_, i) => ({ n: i + 1, url: presign('PUT', one.key, `${one.id}:${i + 1}`) })) } };
      }
      if (request.method === 'DELETE') {
        uploads.delete(one.id);
        objects.delete(one.key);
        return { body: { ok: true } };
      }
      const bytes = Buffer.concat([...one.received.entries()].sort((a, b) => a[0] - b[0]).map(([, part]) => part));
      const video = bytes.subarray(4, 8).toString() === 'ftyp' || bytes.subarray(0, 4).toString('hex') === '1a45dfa3';
      if (!bug('types') && (bytes.length !== one.size || !video)) {
        uploads.delete(one.id);
        fail(400, 'bad_input', 'That file is not the video it was said to be.');
      }
      objects.set(one.key, bytes);
      one.complete = true;
      return { body: { ok: true } };
    }

    if (route === 'POST /api/jobs/estimate') return { body: { credits: estimate(sourceFor(user, data.source)), etaSeconds: 180 } };
    if (route === 'POST /api/jobs') {
      const source = sourceFor(user, data.source);
      const need = estimate(source);
      const waiting = [...jobs.values()].filter((job) => job.userId === user.id && active(job)).length;
      if (waiting >= 7 && !bug('nocap')) fail(429, 'busy', 'You have too many videos waiting. Try again when one is done.');
      const free = balanceOf(user) - heldBy(user);
      if (bug('race')) await sleep(30);
      if (free < need) fail(402, 'out_of_credits', 'Not enough credits.');
      const maxClips = Math.min(50, Math.max(1, Number(data.options?.maxClips) || 3));
      const job = { id: rand(), userId: user.id, source, options: { ...data.options, maxClips }, status: 'queued', hold: need, costUsd: 0, clips: [], seen: new Set() };
      jobs.set(job.id, job);
      await start(job);
      return { body: { jobId: job.id } };
    }
    if (route === 'GET /api/jobs') return { body: { jobs: [...jobs.values()].filter((job) => job.userId === user.id).map(view) } };
    const jobPath = /^\/api\/jobs\/([^/]+)$/.exec(url.pathname);
    if (jobPath) {
      const job = myJob(user, decodeURIComponent(jobPath[1]));
      if (request.method === 'GET') return { body: view(job) };
      if (request.method === 'DELETE') {
        end(job, 'cancelled');
        return { body: { ok: true } };
      }
    }
    return notFound();
  }

  async function hook(request, url, data) {
    if (!hooks) notFound();
    if (url.pathname === '/__test/outbox') return { body: { messages: outbox.filter((mail) => mail.to === url.searchParams.get('to')) } };
    if (url.pathname === '/__test/credits' && request.method === 'POST') {
      const user = users.get(data.email) ?? notFound();
      user.ledger.push({ delta: data.balance - balanceOf(user), kind: 'grant' });
      return { body: { ok: true } };
    }
    return notFound();
  }

  const server = createServer(async (request, response) => {
    const url = new URL(request.url, base);
    let out;
    try {
      const chunks = [];
      let size = 0;
      for await (const chunk of request) {
        size += chunk.length;
        if (size > (url.pathname.startsWith('/_r2/') ? 64 * 1024 * 1024 : 1024 * 1024)) fail(413, 'bad_input', 'Too large.');
        chunks.push(chunk);
      }
      const raw = Buffer.concat(chunks);
      const internal = /^\/internal\/jobs\/([^/]+)\/events$/.exec(url.pathname);
      if (url.pathname.startsWith('/_r2/')) out = await r2(request, url, raw);
      else if (internal && request.method === 'POST') out = events(request, decodeURIComponent(internal[1]), raw);
      else {
        const changes = !['GET', 'HEAD', 'OPTIONS'].includes(request.method);
        const origin = request.headers.origin;
        if (changes && origin && origin !== base && !bug('csrf')) fail(403, 'bad_input', 'Another site may not ask this.');
        if (raw.length && !bug('csrf') && !/^application\/json/.test(request.headers['content-type'] ?? '')) fail(415, 'bad_input', 'Send JSON.');
        let data = {};
        if (raw.length) {
          try {
            data = JSON.parse(raw.toString('utf8')) ?? {};
          } catch {
            fail(400, 'bad_input', 'Send JSON.');
          }
        }
        out = url.pathname.startsWith('/__test/') ? await hook(request, url, data) : await api(request, url, data);
      }
    } catch (error) {
      if (!(error instanceof Problem)) log(`error ${error.stack}`);
      out = { status: error.status ?? 500, headers: error.headers, body: { code: error.code ?? 'unexpected', message: error instanceof Problem ? error.message : 'Something went wrong.', fix: null } };
    }
    if (request.method !== 'PUT') log(`${request.method} ${url.pathname} ${out.status ?? 200}`);
    response.writeHead(out.status ?? 200, {
      'content-type': 'application/json',
      'x-content-type-options': 'nosniff',
      'cache-control': 'no-store',
      'referrer-policy': 'no-referrer',
      'strict-transport-security': 'max-age=31536000',
      ...(bug('csrf') && request.headers.origin ? { 'access-control-allow-origin': request.headers.origin, 'access-control-allow-credentials': 'true' } : {}),
      ...out.headers,
    });
    response.end(out.raw ?? JSON.stringify(out.body));
  });
  server.requestTimeout = 60000;
  await new Promise((resolve, reject) => {
    server.once('error', reject);
    server.listen(port, '127.0.0.1', 4096, resolve);
  });
  base = `http://127.0.0.1:${server.address().port}`;
  return {
    url: base,
    eventsSecret,
    modalToken,
    close: () => {
      server.closeAllConnections();
      server.close();
    },
  };
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const env = process.env;
  const mock = await startMock({
    port: Number(env.PORT || 8787),
    bugs: (env.MOCK_BUGS || '').split(',').filter(Boolean),
    modalUrl: env.MODAL_START_URL || '',
  });
  console.log(`mock API on ${mock.url} (events secret: ${mock.eventsSecret})`);
}
