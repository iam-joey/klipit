// The test server (scripts/golive.mjs and its front) against stand-ins: no account, no network but this machine.
//   node --test deploy/cloudflare/test/testserver.test.mjs
import assert from 'node:assert/strict';
import { execFile, spawn } from 'node:child_process';
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, statSync, symlinkSync, writeFileSync } from 'node:fs';
import { createServer, request as httpRequest } from 'node:http';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { after, before, test } from 'node:test';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { promisify } from 'node:util';
import { front } from '../../../scripts/golive-serve.mjs';
import { KEYS, tailnetConfig } from '../../../scripts/golive.mjs';
import { render, ROOT } from '../lib/config.mjs';

const run = promisify(execFile);
const here = fileURLToPath(new URL('.', import.meta.url));
const dir = mkdtempSync(join(tmpdir(), 'clipkit-golive-test-'));
const account = 'a'.repeat(32);
const asked = [];
let refuse = null;
const invites = [];
let server;
let base;

const listen = (what) => new Promise((done) => what.listen(0, '127.0.0.1', () => done(what.address().port)));

before(async () => {
  chmodSync(join(here, 'fake-tool.mjs'), 0o755);
  for (const tool of ['wrangler', 'npm', 'modal', 'security', 'tailscale', 'launchctl', 'ffmpeg']) symlinkSync(join(here, 'fake-tool.mjs'), join(dir, `fake-${tool}`));
  mkdirSync(join(dir, 'dist'));
  writeFileSync(join(dir, 'dist/index.html'), '<div id="root"></div>');
  // Every service at once: the first part of the path says which one was meant.
  server = createServer(async (request, response) => {
    let sent = '';
    for await (const chunk of request) sent += chunk;
    const [, host, ...rest] = new URL(request.url, 'http://x').pathname.split('/');
    const path = `/${rest.join('/')}`;
    asked.push({ host, path, method: request.method, headers: request.headers });
    const send = (status, value, headers = {}) => {
      response.writeHead(status, headers);
      response.end(typeof value === 'string' ? value : JSON.stringify(value));
    };
    if (refuse === host) return send(401, { error: 'no' });
    if (host === 'api.cloudflare.com') {
      if (path === '/client/v4/accounts') return send(200, { result: [{ id: account }] });
      if (path.endsWith('/workers/subdomain')) return send(200, { result: { subdomain: 'acme' } });
      return send(200, { result: [] });
    }
    if (host === 'challenges.cloudflare.com') return send(200, { success: false, 'error-codes': ['invalid-input-response'] });
    if (host === 'api.resend.com') return send(401, { name: 'restricted_api_key' });
    if (host === 'openrouter.ai') return send(200, { data: { limit: null } });
    if (host === 'macmini.fake.ts.net') {
      if (path === '/') return send(200, '<div id="root"></div>', { 'content-security-policy': "default-src 'self'" });
      if (path === '/api/health') return send(200, { ok: true, checks: { d1: { ok: true }, r2: { ok: true } } });
      return send(401, {});
    }
    if (host === 'clipkit-api-test.acme.workers.dev') {
      if (!request.headers.authorization) return send(404, {});
      if (path === '/internal/admin/invites') return send(200, { invites });
      if (path !== '/internal/admin/invite') return send(404, {});
      const { code } = JSON.parse(sent);
      invites.push({ code, uses: 0, max_uses: 5, expires_at: Math.floor(Date.now() / 1000) + 86400 });
      return send(200, { code });
    }
    if (host.endsWith('.modal.run')) return request.headers.authorization ? send(200, { durationSeconds: 3 }) : send(401, {});
    if (host === `${account}.r2.cloudflarestorage.com`) {
      return request.method === 'OPTIONS' ? send(204, '', { 'access-control-allow-origin': request.headers.origin }) : send(200, '<ok/>');
    }
    return send(200, {});
  });
  base = `http://127.0.0.1:${await listen(server)}`;
});

after(() => {
  server.close();
  rmSync(dir, { recursive: true, force: true });
});

const keys = {
  CLOUDFLARE_API_TOKEN: 'cf-token-made-up',
  R2_ACCESS_KEY_ID: 'r2-id-made-up',
  R2_SECRET_ACCESS_KEY: 'r2-secret-made-up',
  TURNSTILE_SITEKEY: '0x4AAAAAAAsitekey',
  TURNSTILE_SECRET_KEY: '0x4AAAAAAAsecret',
  RESEND_API_KEY: 're_made_up',
  GROQ_API_KEY: 'gsk_made_up',
  DEEPGRAM_API_KEY: 'dg-made-up',
  OPENROUTER_API_KEY: 'or-made-up',
  MODAL_TOKEN_ID: 'ak-made-up',
  MODAL_TOKEN_SECRET: 'as-made-up',
};

const golive = async (args, env = {}) => {
  const environment = {
    PATH: process.env.PATH,
    HOME: dir, // no ~/.modal.toml and no ~/clipkit-modal of whoever runs the tests
    CLIPKIT_GOLIVE_HOME: join(dir, 'home'),
    CLIPKIT_LAUNCH_AGENTS: join(dir, 'agents'),
    GOLIVE_TEST_BASE: base,
    GOLIVE_TRIES: '1',
    WRANGLER_BIN: join(dir, 'fake-wrangler'),
    NPM_BIN: join(dir, 'fake-npm'),
    MODAL_BIN: join(dir, 'fake-modal'),
    SECURITY_BIN: join(dir, 'fake-security'),
    TAILSCALE_BIN: join(dir, 'fake-tailscale'),
    LAUNCHCTL_BIN: join(dir, 'fake-launchctl'),
    FFMPEG_BIN: join(dir, 'fake-ffmpeg'),
    WEB_DIST: join(dir, 'dist'),
    // Left in the shell: the engine must not be deployed with videos from an idea.
    CLIPKIT_FACELESS: '1',
    ...env,
  };
  try {
    const { stdout, stderr } = await run(process.execPath, [join(ROOT, 'scripts/golive.mjs'), ...args], { env: environment });
    return { code: 0, out: stdout + stderr };
  } catch (error) {
    return { code: error.code, out: error.stdout + error.stderr };
  }
};

const calls = () => (existsSync(join(dir, 'calls.jsonl')) ? readFileSync(join(dir, 'calls.jsonl'), 'utf8').trim().split('\n').filter(Boolean).map(JSON.parse) : []);
const ran = (name, ...words) => calls().filter((call) => call.name === name && words.every((word, i) => call.args[i] === word));
const keychain = () => JSON.parse(readFileSync(join(dir, 'state.json'), 'utf8')).keychain ?? {};
const forget = () => {
  rmSync(join(dir, 'calls.jsonl'), { force: true });
  asked.length = 0;
};
const noSecretIn = (out, more = []) => {
  for (const [name, value] of [...Object.entries(keys), ...more]) {
    if (name !== 'TURNSTILE_SITEKEY') assert.ok(!out.includes(value), `${name} was printed`);
  }
};

test('a dry run prints the plan, asks no service and changes nothing', async () => {
  const { code, out } = await golive(['--dry-run'], keys);
  assert.equal(code, 0, out);
  for (const words of ['would check: Modal', 'wrangler d1 create clipkit-test', 'modal deploy --env test', 'FRONT_SECRET', 'tailscale serve --bg --https=8443', 'Dry run done']) assert.ok(out.includes(words), words);
  assert.equal(asked.length, 0);
  assert.deepEqual(calls().filter((call) => !['security', 'tailscale'].includes(call.name)), []);
  assert.ok(calls().every((call) => call.args[0] !== '-i' && !call.args.includes('--bg')));
  assert.ok(!existsSync(join(dir, 'home')) && !existsSync(join(dir, 'agents')));
  noSecretIn(out);
  forget();
});

test('with keys missing nothing is made, and they are named', async () => {
  const { code, out } = await golive([], { CLOUDFLARE_API_TOKEN: keys.CLOUDFLARE_API_TOKEN });
  assert.equal(code, 1, out);
  assert.match(out, /missing: .*R2_ACCESS_KEY_ID.*MODAL_TOKEN_SECRET/);
  assert.equal(asked.length, 0);
  assert.deepEqual(calls().filter((call) => !['security', 'tailscale'].includes(call.name)), []);
  forget();
});

test('a key the service refuses stops it before anything is made', async () => {
  refuse = 'api.groq.com';
  const { code, out } = await golive([], keys);
  refuse = null;
  assert.equal(code, 1, out);
  assert.match(out, /GROQ_API_KEY: the service refused it/);
  assert.equal(ran('wrangler', 'd1', 'create').length + ran('modal', 'deploy').length, 0);
  noSecretIn(out);
  forget();
});

test('a port that tailscale opens to the internet is not used', async () => {
  writeFileSync(join(dir, 'serve-status.json'), JSON.stringify({ AllowFunnel: { 'macmini.fake.ts.net:8443': true } }));
  const { code, out } = await golive([], keys);
  rmSync(join(dir, 'serve-status.json'));
  assert.equal(code, 1, out);
  assert.match(out, /funnel/);
  assert.equal(asked.length, 0);
  forget();
});

test('keys can be piped into the Keychain', async () => {
  const child = execFile(process.execPath, [join(ROOT, 'scripts/golive.mjs'), 'keys'], { env: { PATH: process.env.PATH, HOME: dir, SECURITY_BIN: join(dir, 'fake-security') } });
  let out = '';
  child.stdout.on('data', (chunk) => (out += chunk));
  child.stderr.on('data', (chunk) => (out += chunk));
  child.stdin.end(`GROQ_API_KEY=${keys.GROQ_API_KEY}\nNOT_A_KEY=x\n`);
  assert.equal(await new Promise((done) => child.on('close', done)), 0, out);
  assert.equal(keychain()['clipkit-golive/GROQ_API_KEY'], keys.GROQ_API_KEY);
  assert.equal(keychain()['clipkit-golive/NOT_A_KEY'], undefined);
  assert.ok(!out.includes(keys.GROQ_API_KEY));
  assert.ok(calls().every((call) => !call.args.join(' ').includes(keys.GROQ_API_KEY)), 'a key was on a command line');
  forget();
});

test('it goes live, on the tailnet only, and again without making anything twice', async () => {
  // The Groq key is the one piped in above; the rest come from the shell.
  const given = { ...keys, GROQ_API_KEY: '' };
  const { code, out } = await golive([], given);
  assert.equal(code, 0, out);
  assert.match(out, /Live, on your tailnet only: https:\/\/macmini\.fake\.ts\.net:8443/);
  assert.equal(invites.length, 1);
  assert.ok(out.includes(`Invite code: ${invites[0].code} (5 sign-ups, 14 days)`), out);
  assert.match(out, /no credit limit/);
  assert.doesNotMatch(out, /NOT OK/);

  const made = Object.fromEntries(Object.entries(keychain()).map(([key, value]) => [key.split('/')[1], value]));
  const secrets = ['MODAL_START_TOKEN', 'ENGINE_EVENTS_SECRET', 'SIGNUP_HASH_SECRET', 'ADMIN_SECRET', 'FRONT_SECRET'];
  for (const name of secrets) assert.match(made[name], /^[0-9a-f]{64}$/, name);
  noSecretIn(out, secrets.map((name) => [name, made[name]]));

  assert.equal(ran('wrangler', 'd1', 'create', 'clipkit-test').length, 1);
  assert.equal(ran('wrangler', 'r2', 'bucket', 'create', 'clipkit-files-test').length, 1);
  assert.equal(ran('wrangler', 'queues', 'create', 'clipkit-admit-test').length, 1);
  assert.equal(calls().filter((call) => call.args.join(' ').includes('backup')).length, 0);
  assert.equal(ran('wrangler', 'pages').length, 0, 'nothing goes to Pages');

  const config = readFileSync(join(ROOT, 'deploy/cloudflare/.generated/test/wrangler.api.toml'), 'utf8');
  for (const flag of ['EDITOR_ENABLED', 'EDIT_RENDERS', 'AI_EDIT_ENABLED', 'MOTION_ENABLED']) assert.match(config, new RegExp(`^${flag} = "true"$`, 'm'));
  for (const flag of ['PAYMENTS_ENABLED', 'CLEAN_ENABLED', 'FACELESS_ENABLED', 'BROLL_ENABLED', 'HOOKS_ENABLED', 'YOUTUBE_POST_ENABLED']) assert.match(config, new RegExp(`^${flag} = "false"$`, 'm'));
  assert.match(config, /^SIGNUPS = "invite"$/m);
  assert.match(config, /^workers_dev = true$/m);
  assert.doesNotMatch(config, /routes|pattern =|<missing/);
  assert.match(config, /^APP_URL = "https:\/\/macmini\.fake\.ts\.net:8443"$/m);
  assert.match(config, /^API_URL = "https:\/\/clipkit-api-test\.acme\.workers\.dev"$/m);
  assert.match(config, /^DAILY_COST_CAP_USD = "5"$/m);

  const worker = ran('wrangler', 'deploy')[0];
  const sent = Object.values(worker.files)[0];
  assert.equal(sent.FRONT_SECRET, made.FRONT_SECRET);
  assert.equal(sent.SIGNUP_HASH_SECRET, made.SIGNUP_HASH_SECRET);
  assert.equal(existsSync(Object.keys(worker.files)[0]), false, 'the secrets file is removed');

  const engine = Object.fromEntries(ran('modal', 'secret', 'create').map((call) => [call.args[2], Object.values(call.files)[0]]));
  assert.deepEqual(Object.keys(engine).sort(), ['clipkit-ai', 'clipkit-api', 'clipkit-stock', 'clipkit-store']);
  assert.equal(engine['clipkit-api'].CLIPKIT_CALLBACK_HOSTS, 'clipkit-api-test.acme.workers.dev');
  assert.equal(engine['clipkit-ai'].CLIPKIT_GROQ_API_KEY, keys.GROQ_API_KEY);
  assert.ok(ran('modal', 'deploy', '--env', 'test').length === 1);
  for (const call of calls()) {
    if (call.name === 'modal') assert.equal(call.faceless, undefined, 'CLIPKIT_FACELESS reached modal');
    const may = { wrangler: ['CLOUDFLARE_ACCOUNT_ID', 'CLOUDFLARE_API_TOKEN'], modal: ['MODAL_TOKEN_ID', 'MODAL_TOKEN_SECRET'] }[call.name] ?? [];
    assert.deepEqual(call.keys.sort(), may, `${call.name} ${call.args.join(' ')}`);
  }

  const order = calls().map((call) => `${call.name} ${call.args[0]} ${call.args[1]}`);
  const at = (start) => order.findIndex((line) => line.startsWith(start));
  assert.ok(at('npm run build:cloud') < at('wrangler d1 create'));
  assert.ok(at('modal deploy') < at('wrangler d1 migrations'));
  assert.ok(at('wrangler d1 migrations') < at('wrangler deploy'));
  assert.ok(at('wrangler deploy') < at('tailscale serve --bg'));

  const served = JSON.parse(readFileSync(join(dir, 'home/config.json'), 'utf8'));
  assert.deepEqual([served.host, served.api, served.keychain], ['macmini.fake.ts.net:8443', 'https://clipkit-api-test.acme.workers.dev', 'clipkit-golive']);
  assert.ok(!JSON.stringify(served).includes(made.FRONT_SECRET), 'the front secret is in no file');
  assert.equal(statSync(join(dir, 'home/config.json')).mode & 0o777, 0o600);
  assert.ok(existsSync(join(dir, 'home/web/index.html')) && existsSync(join(dir, 'home/serve.mjs')));
  assert.match(readFileSync(join(dir, 'agents/com.clipkit.test.plist'), 'utf8'), /home\/serve\.mjs<\/string>/);
  assert.deepEqual(ran('tailscale', 'serve', '--bg')[0].args, ['serve', '--bg', '--https=8443', 'http://127.0.0.1:47840']);
  assert.equal(ran('tailscale', 'funnel').length, 0);
  assert.equal(ran('launchctl', 'bootstrap').length, 1);
  assert.ok(!readFileSync(join(dir, 'home/state.json'), 'utf8').includes('made-up'), 'the state file holds no key');
  forget();

  // A secret left in the shell does not take the Keychain's place.
  const again = await golive([], { ...given, FRONT_SECRET: 'x'.repeat(64) });
  assert.equal(again.code, 0, again.out);
  assert.equal(ran('wrangler', 'd1', 'create').length + ran('wrangler', 'queues', 'create').length + ran('wrangler', 'r2', 'bucket', 'create').length, 0);
  assert.equal(ran('launchctl', 'kickstart').length, 1);
  assert.equal(keychain()['clipkit-golive/SIGNUP_HASH_SECRET'], made.SIGNUP_HASH_SECRET);
  noSecretIn(again.out);
  assert.equal(Object.values(ran('wrangler', 'deploy')[0].files)[0].FRONT_SECRET, made.FRONT_SECRET);
  assert.equal(invites.length, 1, 'no second code');
  assert.ok(again.out.includes(`Invite code: ${invites[0].code} (5 of 5 sign-ups left)`), again.out);
  forget();

  invites[0].uses = 5;
  const usedUp = await golive([], given);
  assert.equal(usedUp.code, 0, usedUp.out);
  assert.equal(invites.length, 2);
  assert.ok(usedUp.out.includes(invites[1].code));
  assert.equal(keychain()['clipkit-golive/INVITE_CODE'], invites[1].code);
  forget();
  forget();

  // The admin list is remembered from the run that gave it, and given as empty it is taken off the Worker.
  const listed = () => Object.values(ran('wrangler', 'deploy')[0].files)[0].ADMIN_EMAILS;
  await golive([], { ...given, ADMIN_EMAILS: 'founder@example.com' });
  assert.equal(listed(), 'founder@example.com');
  forget();
  await golive([], given);
  assert.equal(listed(), 'founder@example.com');
  assert.equal(ran('wrangler', 'secret', 'delete').length, 0);
  forget();
  const emptied = await golive([], { ...given, ADMIN_EMAILS: '' });
  assert.equal(emptied.code, 0, emptied.out);
  assert.equal(listed(), undefined);
  assert.deepEqual(ran('wrangler', 'secret', 'delete').map((call) => call.args[2]), ['ADMIN_EMAILS']);
  forget();
  await golive([], given);
  assert.equal(listed(), undefined, 'still empty on the next run');
  forget();
});

test('the installed front reads its secret from the Keychain', async () => {
  let header;
  const api = createServer((request, response) => {
    header = request.headers['x-clipkit-front'];
    response.end('{}');
  });
  const apiPort = await listen(api);
  const probe = createServer();
  const port = await listen(probe);
  probe.close();
  mkdirSync(join(dir, 'installed'));
  writeFileSync(join(dir, 'installed/config.json'), JSON.stringify({ port, host: 'x:8443', api: `http://127.0.0.1:${apiPort}`, web: join(dir, 'dist'), keychain: 'clipkit-golive' }));
  const child = execFile(process.execPath, [join(ROOT, 'scripts/golive-serve.mjs'), join(dir, 'installed/config.json')], { env: { PATH: process.env.PATH, SECURITY_BIN: join(dir, 'fake-security') } });
  try {
    await new Promise((done, failed) => {
      child.stdout.once('data', done);
      child.once('exit', (code) => failed(new Error(`the front ended with ${code}`)));
    });
    await (await fetch(`http://127.0.0.1:${port}/api/health`)).text();
    assert.equal(header, keychain()['clipkit-golive/FRONT_SECRET']);
  } finally {
    child.removeAllListeners('exit');
    child.kill();
    api.close();
    api.closeAllConnections();
  }
  forget();
});

test('Ctrl-C or kill while a program reads the secrets file leaves no file', async () => {
  // The program writes the file's name, then waits in another program, as a deploy does.
  const script = `
    import { spawnSync } from 'node:child_process';
    import { writeSync } from 'node:fs';
    import { withSecretFile } from ${JSON.stringify(pathToFileURL(join(ROOT, 'deploy/cloudflare/lib/deploy.mjs')).href)};
    withSecretFile(true, { A: 'b' }, (file) => {
      writeSync(1, file);
      spawnSync('sleep', [process.env.HOLD], { stdio: 'ignore' });
    });`;
  // Ctrl-C reaches the program and the one it waits for; `kill` the program alone, which then ends after the other.
  for (const [signal, group, seconds] of [['SIGINT', true, '30'], ['SIGHUP', true, '30'], ['SIGTERM', false, '2']]) {
    const child = spawn(process.execPath, ['--input-type=module', '-e', script], { detached: true, stdio: ['ignore', 'pipe', 'inherit'], env: { ...process.env, HOLD: seconds } });
    const closed = new Promise((done) => child.once('close', (code) => done(code)));
    const file = await new Promise((done, failed) => {
      child.stdout.once('data', (chunk) => done(String(chunk)));
      child.once('close', (code) => failed(new Error(`ended with ${code} before writing the file`)));
    });
    assert.ok(existsSync(file));
    await new Promise((done) => setTimeout(done, 300));
    process.kill(group ? -child.pid : child.pid, signal);
    assert.notEqual(await closed, 0, signal);
    assert.ok(!existsSync(file), `${signal} left ${file}`);
  }
});

test('the front: the site with its headers, /api passed on with the secret, nothing else', async () => {
  const web = join(dir, 'front');
  mkdirSync(join(web, 'assets'), { recursive: true });
  writeFileSync(join(web, 'index.html'), 'the page');
  writeFileSync(join(web, 'assets/a.js'), 'code');
  writeFileSync(join(web, '_headers'), "/*\n  Strict-Transport-Security: max-age=1\n  Content-Security-Policy: default-src 'self'\n  Referrer-Policy: origin\n\n/verify\n  ! Referrer-Policy\n  Referrer-Policy: no-referrer\n");
  writeFileSync(join(dir, 'outside.txt'), 'not to be served');
  let seen;
  const api = createServer(async (request, response) => {
    let body = '';
    for await (const chunk of request) body += chunk;
    seen = { method: request.method, url: request.url, headers: request.headers, body };
    response.writeHead(201, { 'set-cookie': ['a=1', 'b=2'], 'strict-transport-security': 'max-age=1', 'content-type': 'application/json' });
    response.end('{"ok":true}');
  });
  const apiPort = await listen(api);
  const probe = createServer();
  const port = await listen(probe);
  probe.close();
  const site = front({ port, host: 'macmini.fake.ts.net:8443', api: `http://127.0.0.1:${apiPort}`, secret: 'the-front-secret', web });
  await new Promise((done) => site.listen(port, '127.0.0.1', done));
  const get = (path, { method = 'GET', headers = {}, body } = {}) =>
    new Promise((done, failed) => {
      const sent = httpRequest({ host: '127.0.0.1', port, path, method, headers: { host: 'macmini.fake.ts.net:8443', ...headers } }, (response) => {
        let text = '';
        response.on('data', (chunk) => (text += chunk));
        response.on('end', () => done({ status: response.statusCode, headers: response.headers, text }));
      });
      sent.on('error', failed);
      sent.end(body);
    });

  const page = await get('/videos/abc');
  assert.equal(page.text, 'the page');
  assert.equal(page.headers['content-security-policy'], "default-src 'self'");
  assert.equal(page.headers['referrer-policy'], 'origin');
  assert.equal(page.headers['strict-transport-security'], undefined);
  assert.equal((await get('/verify')).headers['referrer-policy'], 'no-referrer');
  assert.equal((await get('/assets/a.js')).headers['content-type'], 'text/javascript; charset=utf-8');
  for (const path of ['/..%2foutside.txt', '/%2e%2e/outside.txt', '/assets/..%2f..%2foutside.txt', '/_headers', '/%E0%A4%A']) assert.equal((await get(path)).text, 'the page', path);
  assert.equal((await get('/videos', { method: 'POST' })).status, 405);
  assert.equal((await get('/', { headers: { host: 'other.example' } })).status, 421);
  assert.equal(seen, undefined);

  const passed = await get('/api/auth/signin?x=1', {
    method: 'POST',
    headers: { origin: 'https://macmini.fake.ts.net:8443', cookie: 's=1', 'content-type': 'application/json', 'x-clipkit-front': 'forged', 'tailscale-user-login': 'someone', 'x-forwarded-for': '100.1.1.1', 'content-length': '2' },
    body: '{}',
  });
  assert.equal(passed.status, 201);
  assert.deepEqual(passed.headers['set-cookie'], ['a=1', 'b=2']);
  assert.equal(passed.headers['strict-transport-security'], undefined);
  assert.deepEqual([seen.method, seen.url, seen.body], ['POST', '/api/auth/signin?x=1', '{}']);
  assert.equal(seen.headers['x-clipkit-front'], 'the-front-secret');
  assert.equal(seen.headers.origin, 'https://macmini.fake.ts.net:8443');
  assert.equal(seen.headers.cookie, 's=1');
  assert.equal(seen.headers['tailscale-user-login'], undefined);
  assert.equal(seen.headers['x-forwarded-for'], undefined);
  assert.equal(seen.headers.host, `127.0.0.1:${apiPort}`);

  api.close();
  api.closeAllConnections();
  assert.equal((await get('/api/health')).status, 502);
  site.close();
});

test("the test server's config is the template's with the workers.dev address in place of routes", () => {
  const template = render(readFileSync(join(ROOT, 'deploy/cloudflare/wrangler.api.toml'), 'utf8'), { DOMAIN: 'm.t.ts.net:8443' });
  const config = tailnetConfig(template, 'https://api.acme.workers.dev');
  assert.match(config, /^workers_dev = true$/m);
  assert.match(config, /^preview_urls = false$/m);
  assert.doesNotMatch(config, /^routes|zone_name/m);
  assert.match(config, /^invocation_logs = false$/m);
  assert.throws(() => tailnetConfig(config, 'https://x'), /no longer has/);
  assert.equal(KEYS.length, 12);
});
