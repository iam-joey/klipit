// The go-live scripts against stand-ins: no account, no network but this machine.  node --test deploy/cloudflare/test/
import assert from 'node:assert/strict';
import { execFile } from 'node:child_process';
import { chmodSync, mkdirSync, mkdtempSync, readFileSync, rmSync, statSync, symlinkSync, writeFileSync, existsSync } from 'node:fs';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { after, before, test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { promisify } from 'node:util';
import { HERE, ROOT, parseEnv, render, save } from '../lib/config.mjs';

const run = promisify(execFile);
const here = fileURLToPath(new URL('.', import.meta.url));
const dir = mkdtempSync(join(tmpdir(), 'clipkit-golive-'));
const made = { projects: {}, domains: [], records: [] };
let base;
let server;

before(async () => {
  for (const tool of ['wrangler', 'npm', 'modal']) {
    symlinkSync(join(here, 'fake-tool.mjs'), join(dir, `fake-${tool}`));
  }
  chmodSync(join(here, 'fake-tool.mjs'), 0o755);
  mkdirSync(join(dir, 'dist'));
  writeFileSync(join(dir, 'dist/index.html'), '<div id="root"></div>');
  // A Cloudflare API and, on the same port, the site after its deploy.
  server = createServer(async (request, response) => {
    const chunks = [];
    for await (const chunk of request) chunks.push(chunk);
    const body = chunks.length ? JSON.parse(Buffer.concat(chunks)) : null;
    const url = new URL(request.url, 'http://x');
    const send = (status, value, headers = {}) => {
      response.writeHead(status, headers);
      response.end(typeof value === 'string' ? value : JSON.stringify(value));
    };
    const ok = (result) => send(200, { success: true, result });
    const project = /\/pages\/projects(?:\/([^/]+))?(\/domains)?$/.exec(url.pathname);
    if (project) {
      const [, name, domains] = project;
      if (domains) {
        if (request.method === 'POST') made.domains.push(body);
        return ok(made.domains);
      }
      if (request.method === 'POST') return ok((made.projects[body.name] = { ...body, subdomain: `${body.name}.pages.dev` }));
      return made.projects[name] ? ok(made.projects[name]) : send(404, { success: false });
    }
    if (url.pathname === '/zones') return ok([{ id: 'zone1' }]);
    if (url.pathname === '/zones/zone1/dns_records') {
      if (request.method === 'POST') made.records.push(body);
      return ok(made.records);
    }
    if (url.pathname === '/api/health') return send(200, { ok: true });
    if (url.pathname === '/api/me') return send(401, {});
    if (url.pathname.startsWith('/internal/')) return send(404, {});
    return send(200, '<div id="root"></div>', { 'content-security-policy': "default-src 'self'" });
  });
  await new Promise((done) => server.listen(0, '127.0.0.1', done));
  base = `http://127.0.0.1:${server.address().port}`;
});

after(() => {
  server.close();
  rmSync(dir, { recursive: true, force: true });
});

const script = async (file, args, env = {}) => {
  const environment = {
    PATH: process.env.PATH,
    HOME: process.env.HOME,
    WRANGLER_BIN: join(dir, 'fake-wrangler'),
    NPM_BIN: join(dir, 'fake-npm'),
    MODAL_BIN: join(dir, 'fake-modal'),
    // Any file that is there stands for lane 2's deploy/modal/app.py.
    MODAL_APP: join(here, 'fake-tool.mjs'),
    // Left in the shell by someone: no program may get these, and no setting is read from them.
    CLOUDFLARE_API_TOKEN: 'left-in-the-shell',
    GROQ_API_KEY: 'left-in-the-shell',
    DOMAIN: 'left.in.the.shell',
    WEB_DIST: join(dir, 'dist'),
    CLOUDFLARE_API_BASE: base,
    SMOKE_BASE: base,
    SMOKE_TRIES: '1',
    ...env,
  };
  try {
    const { stdout, stderr } = await run(process.execPath, [join(HERE, 'lib', file), ...args], { env: environment });
    return { code: 0, out: stdout + stderr };
  } catch (error) {
    return { code: error.code, out: error.stdout + error.stderr };
  }
};

const calls = () => (existsSync(join(dir, 'calls.jsonl')) ? readFileSync(join(dir, 'calls.jsonl'), 'utf8').trim().split('\n').filter(Boolean).map(JSON.parse) : []);
const asked = (...words) => calls().filter((call) => words.every((word, i) => call.args[i] === word));
const forget = () => rmSync(join(dir, 'calls.jsonl'), { force: true });

const filled = () => ({
  CLOUDFLARE_ACCOUNT_ID: 'a'.repeat(32),
  CLOUDFLARE_API_TOKEN: 'token-for-tests',
  DOMAIN: 'app.clipkit.test',
  ZONE_NAME: 'clipkit.test',
  R2_ACCESS_KEY_ID: 'r2-id-for-tests',
  R2_SECRET_ACCESS_KEY: 'r2-made-up-secret',
  TURNSTILE_SITEKEY: '0x4AAAAAAAtest',
  TURNSTILE_SECRET_KEY: '0x4AAAAAAAturnstile',
  RESEND_API_KEY: 're_made_up',
  MAIL_FROM: 'Clipkit <no-reply@clipkit.test>',
  BACKUP_AGE_RECIPIENT: 'age1made0up0for0tests',
  GROQ_API_KEY: 'groq-made-up',
  DEEPGRAM_API_KEY: 'deepgram-made-up',
  OPENROUTER_API_KEY: 'openrouter-made-up',
});

test('a dry run with nothing filled in says what is missing and runs nothing', async () => {
  const envFile = join(dir, 'empty.env');
  for (const file of ['setup.mjs', 'deploy.mjs']) {
    const { code, out } = await script(file, ['staging', '--settings', envFile]);
    assert.equal(code, 0, out);
    assert.match(out, /dry run/);
    for (const key of ['CLOUDFLARE_API_TOKEN', 'DOMAIN', 'TURNSTILE_SECRET_KEY', 'RESEND_API_KEY']) assert.match(out, new RegExp(`- ${key}`));
    assert.match(out, /would run:/);
  }
  assert.equal(calls().length, 0);
  assert.equal(existsSync(envFile), false, 'a dry run writes no env file');
});

test('--apply refuses while something is missing, before anything is made', async () => {
  const envFile = join(dir, 'half.env');
  save(envFile, { DOMAIN: 'app.clipkit.test', TURNSTILE_SECRET_KEY: '1x0000000000000000000000000000000AA' });
  const { code, out } = await script('setup.mjs', ['staging', '--apply', '--settings', envFile]);
  assert.equal(code, 1, out);
  assert.match(out, /test secrets/);
  assert.equal(calls().filter((call) => call.args.includes('create')).length, 0);
  forget();
});

test('setup runs before the R2 keys can exist; deploy then asks for them', async () => {
  const envFile = join(dir, 'early.env');
  save(envFile, { ...filled(), R2_ACCESS_KEY_ID: '', R2_SECRET_ACCESS_KEY: '' });
  const made_ = await script('setup.mjs', ['staging', '--apply', '--settings', envFile]);
  assert.equal(made_.code, 0, made_.out);
  assert.equal(asked('r2', 'bucket', 'create', 'clipkit-files-staging').length, 1);
  const stopped = await script('deploy.mjs', ['staging', '--apply', '--settings', envFile]);
  assert.equal(stopped.code, 1, stopped.out);
  assert.match(stopped.out, /- R2_ACCESS_KEY_ID/);
  assert.ok(!calls().some((call) => call.args[0] === 'deploy' || call.args[1] === 'migrations'));
  forget();
  rmSync(join(dir, 'state.json'));
  Object.assign(made, { projects: {}, domains: [], records: [] });
});

test('setup and deploy make everything once, in order, and print no secret', async () => {
  const envFile = join(dir, 'staging.env');
  save(envFile, filled());

  const first = await script('setup.mjs', ['staging', '--apply', '--settings', envFile]);
  assert.equal(first.code, 0, first.out);
  const values = parseEnv(readFileSync(envFile, 'utf8'));
  for (const key of ['MODAL_START_TOKEN', 'ENGINE_EVENTS_SECRET', 'SIGNUP_HASH_SECRET', 'ADMIN_SECRET']) {
    assert.match(values[key], /^[0-9a-f]{64}$/);
  }
  assert.equal(statSync(envFile).mode & 0o777, 0o600);
  assert.equal(asked('d1', 'create', 'clipkit-staging').length, 1);
  assert.equal(asked('r2', 'bucket', 'create', 'clipkit-files-staging').length, 1);
  assert.equal(asked('r2', 'bucket', 'cors', 'set', 'clipkit-files-staging').length, 1);
  assert.equal(asked('r2', 'bucket', 'lifecycle', 'set', 'clipkit-files-staging').length, 1);
  assert.equal(asked('queues', 'create', 'clipkit-admit-staging').length, 1);
  assert.equal(asked('r2', 'bucket', 'create', 'clipkit-backups-staging').length, 1);
  assert.equal(asked('r2', 'bucket', 'lock', 'set', 'clipkit-backups-staging').length, 1);
  assert.deepEqual(made.domains, [{ name: 'app.clipkit.test' }]);
  assert.deepEqual(made.records, [{ type: 'CNAME', name: 'app.clipkit.test', content: 'clipkit-web-staging.pages.dev', proxied: true }]);
  forget();

  const again = await script('setup.mjs', ['staging', '--apply', '--settings', envFile]);
  assert.equal(again.code, 0, again.out);
  assert.equal(calls().filter((call) => call.args.includes('create')).length, 0, 'nothing is made twice');
  assert.equal(parseEnv(readFileSync(envFile, 'utf8')).SIGNUP_HASH_SECRET, values.SIGNUP_HASH_SECRET);
  assert.equal(made.records.length, 1);
  forget();

  const deployed = await script('deploy.mjs', ['staging', '--apply', '--settings', envFile]);
  assert.equal(deployed.code, 0, deployed.out);
  const all = calls();
  const at = (test_) => all.findIndex(test_);
  const bookmark = at((c) => c.args[0] === 'd1' && c.args[1] === 'time-travel');
  const migrate = at((c) => c.args[1] === 'migrations');
  const worker = at((c) => c.name === 'wrangler' && c.args[0] === 'deploy');
  const pages = at((c) => c.args[0] === 'pages');
  assert.ok(bookmark >= 0 && bookmark < migrate && migrate < worker && worker < pages, JSON.stringify([bookmark, migrate, worker, pages]));
  assert.ok(all.some((c) => c.args[0] === 'deploy' && c.args[2].endsWith('wrangler.backup.toml')), 'the backup Worker is deployed');
  assert.match(readFileSync(join(HERE, '.generated/staging/wrangler.backup.toml'), 'utf8'), /bucket_name = "clipkit-backups-staging"/);
  const sent = Object.values(all[worker].files)[0];
  assert.equal(sent.ENGINE_EVENTS_SECRET, values.ENGINE_EVENTS_SECRET);
  assert.equal(sent.ADMIN_SECRET, values.ADMIN_SECRET);
  assert.equal(existsSync(Object.keys(all[worker].files)[0]), false, 'the secrets file is removed');

  // The engine was told the same secrets, and the API the engine's address.
  const engine = Object.fromEntries(all.filter((c) => c.name === 'modal' && c.args[1] === 'create' && c.args[0] === 'secret').map((c) => [c.args[2], Object.values(c.files)[0]]));
  assert.deepEqual(Object.keys(engine).sort(), ['clipkit-ai', 'clipkit-api', 'clipkit-stock', 'clipkit-store']);
  assert.equal(engine['clipkit-api'].CLIPKIT_CALLBACK_SECRET, values.ENGINE_EVENTS_SECRET);
  assert.equal(engine['clipkit-api'].MODAL_START_TOKEN, values.MODAL_START_TOKEN);
  assert.equal(engine['clipkit-api'].CLIPKIT_CALLBACK_HOSTS, 'app.clipkit.test');
  assert.match(all[worker].args.join(' '), /wrangler\.api\.toml/);
  assert.match(readFileSync(join(HERE, '.generated/staging/wrangler.api.toml'), 'utf8'), /MODAL_START_URL = "https:\/\/acme--clipkit-engine-start-job\.modal\.run"/);
  const config = readFileSync(join(HERE, '.generated/staging/wrangler.api.toml'), 'utf8');
  assert.doesNotMatch(config, /<missing|\$\{[A-Z0-9_]+\}/);
  assert.match(config, /database_id = "id-of-clipkit-staging"/);
  assert.match(config, /pattern = "app\.clipkit\.test\/api\/\*"/);
  assert.match(config, /^MAX_RUNNING_GLOBAL = "200"$/m);
  assert.match(config, /^DAILY_COST_CAP_USD = "100"$/m);
  assert.match(readFileSync(join(HERE, '.generated/staging/wrangler.api.toml'), 'utf8'), /MODAL_PROBE_URL = "https:\/\/acme--clipkit-engine-probe\.modal\.run"/);
  assert.equal(all.find((c) => c.name === 'npm' && c.args[1] === 'build:cloud').vite.VITE_FILES_ORIGIN, `https://${'a'.repeat(32)}.r2.cloudflarestorage.com`);

  // Only wrangler is given the Cloudflare token; the website is built before anything on the account changes.
  for (const call of all) {
    const expected = call.name === 'wrangler' ? ['CLOUDFLARE_ACCOUNT_ID', 'CLOUDFLARE_API_TOKEN'] : [];
    assert.deepEqual(call.keys.sort(), expected, `${call.name} ${call.args.join(' ')}`);
  }
  assert.ok(at((c) => c.args[1] === 'build:cloud') < bookmark);
  assert.ok(at((c) => c.args[1] === 'build:cloud') < at((c) => c.name === 'modal'));
  assert.equal(engine['clipkit-ai'].CLIPKIT_GROQ_API_KEY, 'groq-made-up');

  for (const out of [first.out, again.out, deployed.out]) {
    for (const key of ['ENGINE_EVENTS_SECRET', 'SIGNUP_HASH_SECRET', 'ADMIN_SECRET', 'MODAL_START_TOKEN', 'R2_SECRET_ACCESS_KEY', 'CLOUDFLARE_API_TOKEN', 'GROQ_API_KEY']) {
      const secret = values[key] || filled()[key];
      assert.ok(!out.includes(secret), `${key} was printed`);
    }
  }
  forget();

  // With the file's copy lost, what the Worker holds is not made anew.
  save(envFile, { SIGNUP_HASH_SECRET: '' });
  const lost = await script('setup.mjs', ['staging', '--apply', '--settings', envFile]);
  assert.equal(lost.code, 0, lost.out);
  assert.equal(parseEnv(readFileSync(envFile, 'utf8')).SIGNUP_HASH_SECRET, '');
  forget();
});

test('while a key is being changed the API goes first; the old one is deleted once the file drops it', async () => {
  const envFile = join(dir, 'staging.env');
  const old = parseEnv(readFileSync(envFile, 'utf8'));
  const workerAndEngine = () => {
    const all = calls();
    return [all.findIndex((c) => c.name === 'wrangler' && c.args[0] === 'deploy' && c.args.includes('--secrets-file')), all.findIndex((c) => c.name === 'modal'), all];
  };
  save(envFile, {
    MODAL_START_TOKEN: 'b'.repeat(64),
    MODAL_START_TOKEN_PREVIOUS: old.MODAL_START_TOKEN,
    ENGINE_EVENTS_SECRET: 'c'.repeat(64),
    ENGINE_EVENTS_SECRET_PREVIOUS: old.ENGINE_EVENTS_SECRET,
    SIGNUP_HASH_SECRET: 'd'.repeat(64),
  });
  const changing = await script('deploy.mjs', ['staging', '--apply', '--settings', envFile]);
  assert.equal(changing.code, 0, changing.out);
  let [worker, engine, all] = workerAndEngine();
  assert.ok(worker >= 0 && worker < engine, JSON.stringify([worker, engine]));
  const sent = Object.values(all[worker].files)[0];
  assert.equal(sent.ENGINE_EVENTS_SECRET_PREVIOUS, old.ENGINE_EVENTS_SECRET);
  assert.equal(sent.MODAL_START_TOKEN_PREVIOUS, old.MODAL_START_TOKEN);
  assert.equal(asked('secret', 'delete').length, 0);
  assert.ok(!changing.out.includes(old.ENGINE_EVENTS_SECRET));
  forget();

  save(envFile, { MODAL_START_TOKEN_PREVIOUS: '', ENGINE_EVENTS_SECRET_PREVIOUS: '' });
  const changed = await script('deploy.mjs', ['staging', '--apply', '--settings', envFile]);
  assert.equal(changed.code, 0, changed.out);
  [worker, engine] = workerAndEngine();
  assert.ok(engine >= 0 && engine < worker, JSON.stringify([worker, engine]));
  assert.deepEqual(asked('secret', 'delete').map((c) => c.args[2]).sort(), ['ENGINE_EVENTS_SECRET_PREVIOUS', 'MODAL_START_TOKEN_PREVIOUS']);
  forget();
});

test('production is not deployed without somebody to alert', async () => {
  const envFile = join(dir, 'production.env');
  save(envFile, filled());
  const { out } = await script('deploy.mjs', ['production', '--settings', envFile]);
  assert.match(out, /- ALERT_EMAIL/);
  forget();
});

test('the template keeps up with apps/api/wrangler.toml', () => {
  const local = readFileSync(join(ROOT, 'apps/api/wrangler.toml'), 'utf8');
  const template = readFileSync(join(HERE, 'wrangler.api.toml'), 'utf8');
  const all = (text, pattern) => [...text.matchAll(pattern)].map((match) => match[1]).sort();
  for (const [what, pattern] of [
    ['bindings', /^binding = "([A-Z_]+)"/gm],
    ['compatibility date', /^compatibility_date = "([^"]+)"/gm],
    ['compatibility flags', /^compatibility_flags = (\[.*\])/gm],
    ['crons', /^crons = (\[.*\])/gm],
    // Cloudflare's own request lines hold addresses: off in both.
    ['invocation logs', /^invocation_logs = (\w+)/gm],
  ]) {
    assert.deepEqual(all(template, pattern), all(local, pattern), what);
  }
  assert.match(template, /^\[observability\.logs\]\nenabled = true\ninvocation_logs = false$/m);
  const vars = (text) => all(text.split('[vars]')[1].split(/^\[/m)[0], /^([A-Z0-9_]+) =/gm);
  for (const name of vars(local)) assert.ok(vars(template).includes(name), `${name} is not in the template`);
});

test('the engine is given every secret the Modal app names (without videos from an idea)', () => {
  const sizes = readFileSync(join(ROOT, 'deploy/modal/sizes.py'), 'utf8');
  const named = new Set(sizes.slice(sizes.indexOf('SECRETS = {')).split('\n}')[0].match(/clipkit-[a-z]+/g));
  named.delete('clipkit-fal');
  const deploy = readFileSync(join(HERE, 'lib/deploy.mjs'), 'utf8');
  for (const name of named) assert.ok(deploy.includes(`'${name}': {`), `${name} is not made by deploy.mjs`);
});

test('rendered rules are the shapes wrangler takes, and a value cannot break a file', () => {
  const cors = JSON.parse(render(readFileSync(join(HERE, 'r2-cors.json'), 'utf8'), { DOMAIN: 'a.test' }));
  assert.deepEqual(cors.rules[0].allowed.origins, ['https://a.test']);
  assert.ok(cors.rules[0].exposeHeaders.includes('ETag'));
  const lifecycle = JSON.parse(readFileSync(join(HERE, 'r2-lifecycle.json'), 'utf8'));
  for (const rule of lifecycle.rules) assert.ok(rule.id && rule.enabled && typeof rule.conditions.prefix === 'string');
  assert.ok(lifecycle.rules.some((rule) => rule.abortMultipartUploadsTransition?.condition.maxAge === 86400));
  // A copy cannot be deleted before the lifecycle rule would, and is kept 30 days.
  const lock = JSON.parse(readFileSync(join(HERE, 'backup-lock.json'), 'utf8')).rules[0].condition.maxAgeSeconds;
  const keep = JSON.parse(readFileSync(join(HERE, 'backup-lifecycle.json'), 'utf8')).rules.find((rule) => rule.id === 'thirty-days');
  assert.equal(keep.deleteObjectsTransition.condition.maxAge, 30 * 86400);
  assert.ok(lock < 30 * 86400);
  assert.throws(() => render('x = "${A}"', { A: 'b"\n[vars]' }), /may not contain/);
});
