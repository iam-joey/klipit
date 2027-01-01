#!/usr/bin/env node
// Puts the test server up once the keys are there: API, database, files and queue on Cloudflare, the engine on Modal, and
// the website on this Mac, shared with the tailnet only (no domain, no Pages, no funnel). The Worker's public address is
// for the engine's signed events: under /api it answers this Mac's front alone. Payments stay off. Safe to run again.
//   node scripts/golive.mjs --dry-run   the plan; nothing is asked of any service and nothing is changed
//   node scripts/golive.mjs keys        type the missing keys into the Keychain (or pipe NAME=value lines)
//   node scripts/golive.mjs             go live
// Which keys, and where to get them: deploy/cloudflare/GO-LIVE-CHECKLIST.md, "Test server".
import { spawnSync } from 'node:child_process';
import { chmodSync, cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { homedir, tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { createInterface } from 'node:readline';
import { Writable } from 'node:stream';
import { pathToFileURL } from 'node:url';
import { API_SECRETS, HERE, isMain, load, names, newSecret, parseEnv, renderAll, ROOT } from '../deploy/cloudflare/lib/config.mjs';
import { buildWeb, deployEngine, withSecretFile } from '../deploy/cloudflare/lib/deploy.mjs';
import { main, runner, Stop } from '../deploy/cloudflare/lib/run.mjs';
import { stores } from '../deploy/cloudflare/lib/setup.mjs';

const ENVIRONMENT = 'test';
const SERVICE = 'clipkit-golive'; // this script's keys in the Keychain
const APP_SERVICE = 'clipkit'; // the app's own, for the three AI keys
const LABEL = 'com.clipkit.test';
export const PUBLIC_PORT = 8443;
export const LOCAL_PORT = 47840;
const FLAGS_ON = ['EDITOR_ENABLED', 'EDIT_RENDERS', 'AI_EDIT_ENABLED', 'MOTION_ENABLED'];

/** What the founder gives, in the order the checklist asks for it. `app`: the account the app keeps the same key under. */
export const KEYS = [
  { name: 'CLOUDFLARE_API_TOKEN' },
  { name: 'CLOUDFLARE_ACCOUNT_ID', optional: true },
  { name: 'R2_ACCESS_KEY_ID' },
  { name: 'R2_SECRET_ACCESS_KEY' },
  { name: 'TURNSTILE_SITEKEY', shown: true },
  { name: 'TURNSTILE_SECRET_KEY' },
  { name: 'RESEND_API_KEY' },
  { name: 'GROQ_API_KEY', app: 'groq' },
  { name: 'DEEPGRAM_API_KEY', app: 'deepgram' },
  { name: 'OPENROUTER_API_KEY', app: 'openrouter' },
  { name: 'MODAL_TOKEN_ID', modal: true },
  { name: 'MODAL_TOKEN_SECRET', modal: true },
];
/** Made here and kept in the Keychain. SIGNUP_HASH_SECRET must never change while the database lives. */
const MADE = ['MODAL_START_TOKEN', 'ENGINE_EVENTS_SECRET', 'SIGNUP_HASH_SECRET', 'DELETION_NOTE_KEY', 'ADMIN_SECRET', 'FRONT_SECRET'];
/** Not keys; taken from the shell when given, and remembered. */
const REMEMBERED = ['MAIL_FROM', 'ALERT_EMAIL', 'ADMIN_EMAILS', 'DAILY_COST_CAP_USD', 'MODAL_MAX_CONTAINERS', 'LOCATION'];
const TEST_DEFAULTS = {
  MAIL_FROM: 'Clipkit <onboarding@resend.dev>', // Resend's test sender: it mails the account's owner only
  DAILY_COST_CAP_USD: '5',
  MAIL_DAILY_CAP: '90',
  MODAL_MAX_CONTAINERS: '250', // Modal's Starter plan
};

const hidden = new Set();
const redact = (text) => [...hidden].reduce((out, secret) => out.split(secret).join('[redacted]'), String(text));
const say = (line = '') => console.log(redact(line));

const tool = (variable, otherwise) => process.env[variable] ?? otherwise;
/** What the Keychain tool, tailscale and ffmpeg get of this shell: none of the keys that may be in it. */
const clean = () => Object.fromEntries(['PATH', 'HOME', 'USER', 'LOGNAME', 'TMPDIR', 'LANG'].filter((name) => process.env[name]).map((name) => [name, process.env[name]]));
const program = (file, args, options) => spawnSync(file, args, { encoding: 'utf8', env: clean(), ...options });
const home = () => tool('CLIPKIT_GOLIVE_HOME', join(homedir(), 'clipkit-test'));
const agents = () => tool('CLIPKIT_LAUNCH_AGENTS', join(homedir(), 'Library/LaunchAgents'));

/** The tests' stand-in for every service: one address on this machine, with the real host as the first part of the path. */
function outside(url) {
  const base = process.env.GOLIVE_TEST_BASE;
  if (!base) return url;
  if (!/^http:\/\/127\.0\.0\.1:\d+$/.test(base)) throw new Stop('GOLIVE_TEST_BASE is for the tests: an address of this machine');
  const real = new URL(url);
  return `${base}/${real.hostname}${real.pathname}${real.search}`;
}

async function ask(url, init = {}) {
  try {
    const response = await fetch(outside(url), { redirect: 'manual', signal: AbortSignal.timeout(30_000), ...init });
    const text = await response.text();
    let json = null;
    try {
      json = JSON.parse(text);
    } catch {
      // not JSON
    }
    return { status: response.status, headers: response.headers, text, json };
  } catch (error) {
    return { status: 0, headers: new Headers(), text: '', json: null, why: error.cause?.code ?? error.name };
  }
}

// --- the keys ------------------------------------------------------------------------------------------------------------

function kept(service, account) {
  const done = program(tool('SECURITY_BIN', '/usr/bin/security'), ['find-generic-password', '-s', service, '-a', account, '-w']);
  return done.status === 0 ? done.stdout.trim() : '';
}

function keep(name, value) {
  if (/[\s"'\\]/.test(value)) throw new Stop(`${name} has a space, a quote or a backslash: copy it again`);
  // Typed into the tool, so that it is on no command line.
  const done = program(tool('SECURITY_BIN', '/usr/bin/security'), ['-i'], { input: `add-generic-password -U -s ${SERVICE} -a ${name} -w ${value}\n` });
  if (done.status !== 0 || kept(SERVICE, name) !== value) throw new Stop(`the Keychain did not keep ${name}`);
}

const APPS_OWN = "the app's own key";

/** The value and where it was found: the shell first, then the Keychain. Never printed. */
function find({ name, app }) {
  const shell = process.env[name] || (app && process.env[`CLIPKIT_${name}`]);
  const found = shell
    ? { value: shell.trim(), from: 'the shell' }
    : kept(SERVICE, name)
      ? { value: kept(SERVICE, name), from: 'Keychain' }
      : app && kept(APP_SERVICE, app)
        ? { value: kept(APP_SERVICE, app), from: `Keychain, ${APPS_OWN}` }
        : { value: '', from: '' };
  if (found.value && !/^(TURNSTILE_SITEKEY|CLOUDFLARE_ACCOUNT_ID)$/.test(name)) hidden.add(found.value);
  return found;
}

const modalSignedIn = () => existsSync(tool('MODAL_CONFIG_PATH', join(homedir(), '.modal.toml')));

/** Asks for each key this script has none of yet. Typed keys are not shown. Piped in: `NAME=value` lines. */
async function enterKeys() {
  const wanted = KEYS.map((key) => ({ ...key, found: find(key) })).filter(({ found }) => !found.value || found.from.endsWith(APPS_OWN));
  if (!process.stdin.isTTY) {
    let text = '';
    for await (const chunk of process.stdin) text += chunk;
    for (const [name, value] of Object.entries(parseEnv(text))) {
      if (!KEYS.some((key) => key.name === name) || !value) continue;
      keep(name, value);
      say(`  kept ${name}`);
    }
    return 0;
  }
  if (!wanted.length) say('Every key is there. To change one: delete it in Keychain Access (clipkit-golive) and run this again.');
  for (const key of wanted) {
    let mute = false;
    const output = new Writable({
      write(chunk, encoding, done) {
        if (!mute) process.stdout.write(chunk, encoding);
        done();
      },
    });
    const line = createInterface({ input: process.stdin, output, terminal: true });
    const value = await new Promise((done) => {
      const enter = key.found.value ? ` (enter to use ${APPS_OWN})` : key.optional ? ' (enter to skip)' : '';
      line.question(`${key.name}${enter}: `, done);
      mute = !key.shown;
    });
    line.close();
    if (!key.shown) process.stdout.write('\n');
    if (value.trim()) keep(key.name, value.trim());
  }
  return 0;
}

// --- checks, each a call that costs nothing ------------------------------------------------------------------------------

const bearer = (token) => ({ headers: { authorization: `Bearer ${token}` } });
/** `ok` on 200; `refused` only when the service says the key is wrong; anything else is not held against it. */
function judged({ status, why }, refused = [401]) {
  if (status === 200) return { ok: true };
  if (refused.includes(status)) return { refused: `the service refused it (${status})` };
  return { ok: true, note: status ? `could not be checked (${status})` : `could not be checked (${why})` };
}

const CHECKS = [
  ['TURNSTILE_SECRET_KEY', 'POST challenges.cloudflare.com/turnstile/v0/siteverify with a made-up answer', async (v) => {
    if (/^[123]x0{20}/.test(v.TURNSTILE_SECRET_KEY) || /^[123]x0{20}/.test(v.TURNSTILE_SITEKEY)) return { refused: "it is one of Cloudflare's test keys" };
    const body = new URLSearchParams({ secret: v.TURNSTILE_SECRET_KEY, response: 'XXXX.DUMMY.TOKEN.XXXX' });
    const answer = await ask('https://challenges.cloudflare.com/turnstile/v0/siteverify', { method: 'POST', body });
    return answer.json?.['error-codes']?.includes('invalid-input-secret') ? { refused: 'Turnstile does not know this secret' } : { ok: true };
  }],
  ['RESEND_API_KEY', 'GET api.resend.com/domains', async (v) => {
    const answer = await ask('https://api.resend.com/domains', bearer(v.RESEND_API_KEY));
    // A key that may only send is refused this list, and is the right kind.
    if (answer.json?.name === 'restricted_api_key') return { ok: true };
    return judged(answer, [400, 401, 403]);
  }],
  ['GROQ_API_KEY', 'GET api.groq.com/openai/v1/models', async (v) => judged(await ask('https://api.groq.com/openai/v1/models', bearer(v.GROQ_API_KEY)))],
  ['DEEPGRAM_API_KEY', 'GET api.deepgram.com/v1/projects', async (v) =>
    judged(await ask('https://api.deepgram.com/v1/projects', { headers: { authorization: `Token ${v.DEEPGRAM_API_KEY}` } }))],
  ['OPENROUTER_API_KEY', 'GET openrouter.ai/api/v1/key', async (v) => {
    const answer = await ask('https://openrouter.ai/api/v1/key', bearer(v.OPENROUTER_API_KEY));
    if (answer.status === 200 && answer.json?.data?.limit === null) return { ok: true, note: 'has no credit limit: set one at openrouter.ai/settings/keys' };
    return judged(answer);
  }],
];

/** The token, the account it is for, what it may do, and the account's workers.dev name. */
async function checkCloudflare(values) {
  const api = 'https://api.cloudflare.com/client/v4';
  const get = (path) => ask(`${api}${path}`, bearer(values.CLOUDFLARE_API_TOKEN));
  if (!values.CLOUDFLARE_ACCOUNT_ID) {
    const accounts = await get('/accounts');
    if (accounts.json?.result?.length !== 1) throw new Stop(`the Cloudflare token does not name one account (${accounts.status}): give CLOUDFLARE_ACCOUNT_ID`);
    values.CLOUDFLARE_ACCOUNT_ID = accounts.json.result[0].id;
  }
  const account = `/accounts/${values.CLOUDFLARE_ACCOUNT_ID}`;
  for (const [what, path] of [
    ['D1', `${account}/d1/database`],
    ['Workers R2 Storage', `${account}/r2/buckets`],
    ['Queues', `${account}/queues`],
    ['Workers Scripts', `${account}/workers/scripts`],
  ]) {
    const answer = await get(path);
    if (answer.status !== 200) throw new Stop(`Cloudflare refused ${what} (${answer.status || answer.why}): check the token's permissions, the account id, and that R2 and Workers Paid are on`);
    say(`  ok: Cloudflare token, ${what}`);
  }
  const subdomain = (await get(`${account}/workers/subdomain`)).json?.result?.subdomain;
  if (!subdomain) throw new Stop('the account has no workers.dev name yet: open Workers & Pages in the Cloudflare dashboard once');
  return subdomain;
}

async function checkKeys(values) {
  const refused = [];
  for (const [name, , check] of CHECKS) {
    const result = await check(values);
    if (result.refused) refused.push(`${name}: ${result.refused}`);
    else say(`  ok: ${name}${result.note ? ` (${result.note})` : ''}`);
  }
  if (refused.length) throw new Stop(`these keys do not work:\n${refused.map((line) => `  - ${line}`).join('\n')}`);
}

// --- the tailnet ----------------------------------------------------------------------------------------------------------

function tailscale(args) {
  const done = program(tool('TAILSCALE_BIN', 'tailscale'), args);
  return { ok: done.status === 0, out: done.stdout ?? '', err: done.stderr ?? '' };
}
const json = (text) => {
  try {
    return JSON.parse(text || '{}');
  } catch {
    return {};
  }
};

/** This machine's name, and why the site could not be served on it (never with a funnel, never over another's port). */
export function tailnet() {
  const status = tailscale(['status', '--json']);
  const self = json(status.out);
  const name = self.Self?.DNSName?.replace(/\.$/, '');
  if (!status.ok || !name) return { name: null, problem: 'Tailscale is not running on this Mac' };
  if (!self.CertDomains?.length) return { name, problem: 'turn on HTTPS Certificates at login.tailscale.com/admin/dns (the sign-in cookie needs https)' };
  const serve = json(tailscale(['serve', 'status', '--json']).out);
  const at = `${name}:${PUBLIC_PORT}`;
  if (serve.AllowFunnel?.[at]) return { name, problem: `port ${PUBLIC_PORT} is open to the internet (tailscale funnel): turn that off` };
  const proxy = serve.Web?.[at]?.Handlers?.['/']?.Proxy;
  if (proxy && proxy !== `http://127.0.0.1:${LOCAL_PORT}`) return { name, problem: `tailscale serve already uses port ${PUBLIC_PORT} for ${proxy}` };
  return { name, problem: null };
}

// --- the steps -------------------------------------------------------------------------------------------------------------

/** The Worker's config for this server: the template's, with the workers.dev address in place of a site's routes. */
export function tailnetConfig(toml, api) {
  let out = toml;
  for (const [pattern, put] of [
    [/^workers_dev = false$/m, 'workers_dev = true'],
    [/^(?:#.*\n)*routes = \[\n(?:.*\n)*?\]\n/m, ''],
    [/^API_URL = ".*"$/m, `API_URL = "${api}"`],
  ]) {
    if (!pattern.test(out)) throw new Error(`wrangler.api.toml no longer has ${pattern}`);
    out = out.replace(pattern, put);
  }
  return out;
}

function installModal(tools) {
  if (process.env.MODAL_BIN) return;
  const venv = join(homedir(), 'clipkit-modal');
  process.env.MODAL_BIN = join(venv, 'bin/modal');
  if (existsSync(process.env.MODAL_BIN)) return;
  const uv = tool('UV_BIN', 'uv');
  tools.run(uv, ['venv', '--allow-existing', '--python', '3.12', venv]);
  tools.run(uv, ['pip', 'install', '--python', join(venv, 'bin/python'), '--require-hashes', '-r', join(ROOT, 'deploy/modal/requirements-deploy.txt')]);
}

/** The built site and its front in the home folder (so that it outlives the checkout), started at login, on the tailnet. */
function serveSite(tools, { dist, name, api }) {
  const folder = home();
  const plist = join(agents(), `${LABEL}.plist`);
  const xml = (text) => text.replaceAll('&', '&amp;').replaceAll('<', '&lt;');
  if (tools.apply) {
    rmSync(join(folder, 'web'), { recursive: true, force: true });
    cpSync(dist, join(folder, 'web'), { recursive: true });
    cpSync(join(ROOT, 'scripts/golive-serve.mjs'), join(folder, 'serve.mjs'));
    // The front's secret is not in it: it reads that from the Keychain.
    const config = { port: LOCAL_PORT, host: `${name}:${PUBLIC_PORT}`, api, web: join(folder, 'web'), keychain: SERVICE };
    writeFileSync(join(folder, 'config.json'), JSON.stringify(config, null, 2), { mode: 0o600 });
    chmodSync(join(folder, 'config.json'), 0o600);
    mkdirSync(agents(), { recursive: true });
    writeFileSync(
      plist,
      `<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>Label</key><string>${LABEL}</string>
<key>ProgramArguments</key><array><string>/usr/bin/env</string><string>node</string><string>${xml(join(folder, 'serve.mjs'))}</string></array>
<key>EnvironmentVariables</key><dict><key>PATH</key><string>${xml(`/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:${dirname(process.execPath)}`)}</string></dict>
<key>RunAtLoad</key><true/><key>KeepAlive</key><true/>
<key>StandardOutPath</key><string>${xml(join(folder, 'serve.log'))}</string>
<key>StandardErrorPath</key><string>${xml(join(folder, 'serve.log'))}</string>
</dict></plist>
`,
    );
  } else {
    say(`  would write: ${folder}/{web,serve.mjs,config.json} and ${plist}`);
  }
  const launchctl = tool('LAUNCHCTL_BIN', '/bin/launchctl');
  const domain = `gui/${process.getuid()}`;
  const loaded = tools.apply && tools.run(launchctl, ['print', `${domain}/${LABEL}`], { quiet: true, allowFail: true }).ok;
  if (loaded) tools.run(launchctl, ['kickstart', '-k', `${domain}/${LABEL}`]);
  else tools.run(launchctl, ['bootstrap', domain, plist]);
  tools.run(tool('TAILSCALE_BIN', 'tailscale'), ['serve', '--bg', `--https=${PUBLIC_PORT}`, `http://127.0.0.1:${LOCAL_PORT}`]);
}

// --- the look from outside ------------------------------------------------------------------------------------------------

const wait = () => new Promise((done) => setTimeout(done, Number(tool('GOLIVE_WAIT_MS', 10_000))));

async function until(what, look, tries = Number(tool('GOLIVE_TRIES', 12))) {
  let last = '';
  for (let attempt = 1; attempt <= tries; attempt++) {
    if (attempt > 1) await wait();
    const answer = await look();
    if (answer === true) {
      say(`  ok: ${what}`);
      return true;
    }
    last = answer;
  }
  say(`  NOT OK: ${what} (${last})`);
  return false;
}
const expect = (answer, good) => (good(answer) ? true : `answered ${answer.status || answer.why} ${answer.text.slice(0, 200)}`);

/** R2, signed with the bucket's own keys. */
async function r2(values, method, path, body) {
  const { AwsClient } = await import(pathToFileURL(join(ROOT, 'apps/api/node_modules/aws4fetch/dist/aws4fetch.esm.mjs')));
  const client = new AwsClient({ accessKeyId: values.R2_ACCESS_KEY_ID, secretAccessKey: values.R2_SECRET_ACCESS_KEY, service: 's3', region: 'auto', retries: 0 });
  const signed = await client.sign(`https://${values.CLOUDFLARE_ACCOUNT_ID}.r2.cloudflarestorage.com/${path}`, { method, body });
  return ask(signed.url, { method, headers: signed.headers, body });
}

/** The engine looks at a three second video put in the bucket for it: its image, its secrets and its way to R2. */
async function lookAtAVideo(values, bucket) {
  const folder = mkdtempSync(join(tmpdir(), 'clipkit-golive-smoke-'));
  const file = join(folder, 'smoke.mp4');
  const key = 'u/golive/uploads/golive/smoke.mp4';
  try {
    const made = program(tool('FFMPEG_BIN', 'ffmpeg'), ['-v', 'error', '-y', '-f', 'lavfi', '-i', 'testsrc=size=320x240:rate=30', '-f', 'lavfi', '-i', 'sine=frequency=440', '-t', '3', '-c:v', 'libx264', '-pix_fmt', 'yuv420p', '-c:a', 'aac', file]);
    if (made.status !== 0) {
      say('  skipped: the engine reading a video (no ffmpeg here to make one)');
      return true;
    }
    const put = await r2(values, 'PUT', `${bucket}/${key}`, readFileSync(file));
    if (put.status !== 200) {
      say(`  NOT OK: a file could not be put in ${bucket} (${put.status || put.why})`);
      return false;
    }
    // The first call starts the machines, and may take longer than the engine waits for itself.
    return await until('the engine reads a video from the bucket (Modal and R2)', async () =>
      expect(
        await ask(values.MODAL_PROBE_URL, { method: 'POST', headers: { authorization: `Bearer ${values.MODAL_START_TOKEN}`, 'content-type': 'application/json' }, body: JSON.stringify({ source: { type: 'upload', key } }) }),
        (a) => a.status === 200 && a.json?.durationSeconds > 2,
      ),
    );
  } finally {
    await r2(values, 'DELETE', `${bucket}/${key}`).catch(() => {});
    rmSync(folder, { recursive: true, force: true });
  }
}

async function smoke(values, { site, api, bucket }) {
  const admin = { headers: { authorization: `Bearer ${values.ADMIN_SECRET}` } };
  const results = [
    await until('the website answers on the tailnet, with its headers', async () =>
      expect(await ask(`${site}/`), (a) => a.status === 200 && a.text.includes('<div id="root">') && a.headers.has('content-security-policy') && !a.headers.has('strict-transport-security'))),
    await until('the API answers through it', async () => expect(await ask(`${site}/api/health`), (a) => a.status === 200 && a.json?.ok === true)),
    await until('the database and the files answer', async () => expect(await ask(`${site}/api/health`, admin), (a) => a.json?.checks?.d1?.ok === true && a.json.checks.r2?.ok === true)),
    await until('nobody is signed in without a session', async () => expect(await ask(`${site}/api/me`), (a) => a.status === 401)),
    await until('the public address serves no /api', async () => expect(await ask(`${api}/api/health`), (a) => a.status === 404)),
    await until('the admin routes are shut without the secret', async () => expect(await ask(`${api}/internal/admin/user`, { method: 'POST' }), (a) => a.status === 404)),
    await until('the engine is shut without its token', async () => expect(await ask(values.MODAL_PROBE_URL, { method: 'POST', body: '{}' }), (a) => a.status === 401)),
    await until('the bucket takes uploads from the website', async () =>
      expect(
        await ask(`https://${values.CLOUDFLARE_ACCOUNT_ID}.r2.cloudflarestorage.com/${bucket}/u/golive/uploads/golive/cors`, { method: 'OPTIONS', headers: { origin: site, 'access-control-request-method': 'PUT' } }),
        (a) => a.headers.get('access-control-allow-origin') === site,
      )),
    await lookAtAVideo(values, bucket),
  ];
  return results.every(Boolean);
}

/** The code of the run before while it can still be used; a new one otherwise. */
async function inviteCode(api, secret) {
  const admin = (action, body) =>
    ask(`${api}/internal/admin/${action}`, { method: 'POST', headers: { authorization: `Bearer ${secret}`, 'content-type': 'application/json' }, body: JSON.stringify(body) });
  const before = kept(SERVICE, 'INVITE_CODE');
  if (before) {
    const listed = await admin('invites', {});
    if (!listed.json?.invites) return { code: before, note: 'made before; it could not be looked up' };
    const row = listed.json.invites.find((invite) => invite.code === before);
    if (row && row.uses < row.max_uses && (row.expires_at === null || row.expires_at > Date.now() / 1000)) {
      return { code: before, note: `${row.max_uses - row.uses} of ${row.max_uses} sign-ups left` };
    }
  }
  const made = await admin('invite', { code: `clip-${newSecret().slice(0, 16)}`, maxUses: 5, days: 14, note: 'golive' });
  if (!made.json?.code) return { code: null, note: `${made.status || made.why}` };
  keep('INVITE_CODE', made.json.code);
  return { code: made.json.code, note: '5 sign-ups, 14 days' };
}

// --- going live ---------------------------------------------------------------------------------------------------------

export async function golive(argv) {
  if (argv[0] === 'keys') return enterKeys();
  const unknown = argv.find((word) => word !== '--dry-run');
  if (unknown) throw new Stop(`unknown argument ${unknown} (--dry-run, or keys)`);
  const apply = !argv.includes('--dry-run');
  const step = (title) => say(`\n${title}`);
  say(`Clipkit test server: ${apply ? 'going live' : 'dry run (nothing is asked of a service, nothing is changed)'}`);

  const stateFile = join(home(), 'state.json');
  const state = existsSync(stateFile) ? json(readFileSync(stateFile, 'utf8')) : {};
  const remember = (key, value) => {
    state[key] = value;
    if (!apply) return;
    mkdirSync(home(), { recursive: true });
    writeFileSync(stateFile, JSON.stringify(state, null, 2), { mode: 0o600 });
  };

  // Every setting there is, at its default; no env file is read here.
  const values = { ...load(''), ...TEST_DEFAULTS };
  const missing = [];
  step('Keys');
  for (const key of KEYS) {
    const { value, from } = find(key);
    values[key.name] = value;
    // A sign-in that `modal token new` left stands in for the token.
    const needed = !key.optional && !(key.modal && modalSignedIn());
    if (!value && needed) missing.push(key.name);
    say(`  ${value ? 'found  ' : needed ? 'MISSING' : 'none   '} ${key.name}${value ? ` (${from})` : ''}`);
  }
  // ADMIN_EMAILS given as empty means nobody, not "as before": it is remembered so, and the secret deleted.
  const given = (name) => (name === 'ADMIN_EMAILS' ? process.env[name] : process.env[name] || undefined);
  const chosen = (name) => given(name) ?? state[name];
  for (const name of REMEMBERED) {
    const value = chosen(name);
    if (value) values[name] = value;
  }
  for (const flag of FLAGS_ON) values[flag] = 'true';
  Object.assign(values, { PAYMENTS_ENABLED: 'false', SIGNUPS: 'invite', YOUTUBE_PROXY: 'false' });

  const net = tailnet();
  if (apply && (missing.length || net.problem)) {
    const lines = [...(missing.length ? [`missing: ${missing.join(', ')} (node scripts/golive.mjs keys)`] : []), ...(net.problem ? [net.problem] : [])];
    throw new Stop(`nothing was changed.\n${lines.map((line) => `  - ${line}`).join('\n')}`);
  }
  if (net.problem) say(`  to fix first: ${net.problem}`);
  for (const name of REMEMBERED) if (given(name) !== undefined) remember(name, given(name));
  if (values.MODAL_TOKEN_ID) Object.assign(process.env, { MODAL_TOKEN_ID: values.MODAL_TOKEN_ID, MODAL_TOKEN_SECRET: values.MODAL_TOKEN_SECRET });

  const n = names(ENVIRONMENT);
  const host = `${net.name ?? '<this-mac>.<tailnet>.ts.net'}:${PUBLIC_PORT}`;
  const site = `https://${host}`;
  values.DOMAIN = host; // the website's origin, for links in emails and who may upload
  values.ZONE_NAME = 'unused';
  const tools = runner({ apply, values, log: say });

  step('1. Tools');
  if (apply) tools.install('apps/api');
  else say('  would run: npm ci --ignore-scripts (in apps/api, when out of date)');
  installModal(tools);

  step('2. Check the keys (calls that cost nothing)');
  let subdomain = '<account>';
  if (apply) {
    subdomain = await checkCloudflare(values);
    await checkKeys(values);
    if (!tools.modal(['environment', 'list', '--json'], { quiet: true, allowFail: true }).ok) throw new Stop('Modal refused the token (or `modal token new` has run out)');
    say('  ok: Modal');
  } else {
    say('  would check: CLOUDFLARE_API_TOKEN (GET accounts, d1, r2, queues, workers)');
    for (const [name, what] of CHECKS) say(`  would check: ${name} (${what})`);
    say('  would check: Modal (modal environment list)');
  }
  values.CALLBACK_HOST = `${n.API_WORKER}.${subdomain}.workers.dev`;
  const api = `https://${values.CALLBACK_HOST}`;

  step('3. Build the website');
  if (apply) tools.install('apps/web');
  const dist = apply ? buildWeb(tools, values) : (say('  would run: npm run build:cloud, then scan-secrets.mjs'), null);

  step('4. Cloudflare: database, bucket, queue');
  const have = apply ? tools.secretsOn(n.API_WORKER) : [];
  const made = [];
  for (const name of MADE) {
    // From the Keychain alone: a value left in the shell would not be the one the front reads.
    values[name] = kept(SERVICE, name);
    // The ones the Worker holds are not made anew: addresses hashed and deletions signed with them would no longer count.
    if (!values[name] && !(['SIGNUP_HASH_SECRET', 'DELETION_NOTE_KEY'].includes(name) && have.includes(name))) {
      values[name] = apply ? newSecret() : `<made:${name}>`;
      made.push(name);
      if (apply) keep(name, values[name]);
    }
    if (values[name] && apply) hidden.add(values[name]);
  }
  if (made.length) say(`  ${apply ? 'made and kept' : 'would make and keep'} in the Keychain (${SERVICE}): ${made.join(', ')}`);

  const config = () => {
    const folder = join(HERE, '.generated', ENVIRONMENT);
    if (!apply) return { folder, file: join(folder, 'wrangler.api.toml') };
    renderAll(ENVIRONMENT, values, values.D1_ID ? { D1_ID: values.D1_ID } : {});
    const file = join(folder, 'wrangler.api.toml');
    writeFileSync(file, tailnetConfig(readFileSync(file, 'utf8'), api));
    return { folder, file };
  };
  // The config names them, and the engine's address is not known yet.
  values.MODAL_START_URL = state.MODAL_START_URL ?? '';
  values.MODAL_PROBE_URL = state.MODAL_PROBE_URL ?? '';
  const { folder } = config();
  stores(tools, { n, folder, location: values.LOCATION ? ['--location', values.LOCATION] : [], backups: false });
  if (apply) {
    const listed = await r2(values, 'GET', `${n.FILES_BUCKET}?list-type=2&max-keys=1`);
    if (listed.status !== 200) throw new Stop(`the R2 keys do not open ${n.FILES_BUCKET} (${listed.status || listed.why}): make them for this bucket, Object Read & Write`);
    say(`  ok: R2 keys open ${n.FILES_BUCKET}`);
  } else say(`  would check: the R2 keys list ${n.FILES_BUCKET}`);

  step(`5. Engine on Modal (environment ${ENVIRONMENT}, without videos from an idea)`);
  if (apply) say('  the first build of the engine takes 10 to 20 minutes and prints nothing until it is done');
  deployEngine(tools, { environment: ENVIRONMENT, values, envFile: 'the Keychain', keep: remember });

  step('6. Database migrations');
  values.D1_ID = tools.databaseId(n.D1_NAME);
  if (apply && !values.D1_ID) throw new Stop(`the database ${n.D1_NAME} was not made`);
  const { file } = config();
  tools.wrangler(['d1', 'migrations', 'apply', n.D1_NAME, '--remote', '-c', file], { cwd: folder });

  step(`7. API Worker ${n.API_WORKER} with its secrets`);
  say(`  on: ${FLAGS_ON.join(', ')}; off: payments, faceless, b-roll, hooks, posting; sign-up by invite`);
  const secrets = Object.fromEntries([...API_SECRETS, 'FRONT_SECRET'].filter((key) => values[key]).map((key) => [key, values[key]]));
  withSecretFile(apply, secrets, (secretFile) =>
    tools.wrangler(['deploy', '-c', file, '--secrets-file', secretFile], { cwd: folder, show: `wrangler deploy -c ${file} --secrets-file (${Object.keys(secrets).join(', ')})` }),
  );
  // A deploy keeps the secrets it is not given.
  if (chosen('ADMIN_EMAILS') === '' && have.includes('ADMIN_EMAILS')) tools.wrangler(['secret', 'delete', 'ADMIN_EMAILS', '--name', n.API_WORKER], { cwd: folder });

  step(`8. Website on this Mac, shared with the tailnet only: ${site}`);
  serveSite(tools, { dist, name: net.name, api });

  step('9. Smoke test');
  if (!apply) {
    say('  would check: the website and /api on the tailnet, database and files, that the public address serves no /api,');
    say('  that the admin routes and the engine are shut, uploads (CORS), and the engine reading a 3 second test video');
    say('  would make an invite code, or give the one from before while it can still be used');
    say('\nDry run done.');
    return 0;
  }
  const good = await smoke(values, { site, api, bucket: n.FILES_BUCKET });
  if (!good) {
    say('\nDeployed, but not everything passed. The first start can be slow: run this again.');
    return 1;
  }
  const invite = await inviteCode(api, values.ADMIN_SECRET);
  say(`\nLive, on your tailnet only: ${site}`);
  say(invite.code ? `Invite code: ${invite.code} (${invite.note})` : `No invite code was made (${invite.note}).`);
  if (values.MAIL_FROM.includes('@resend.dev')) say('Sign up with the email address of your Resend account: the test sender mails only that one.');
  return 0;
}

if (isMain(import.meta.url)) {
  await main(async () => {
    try {
      return await golive(process.argv.slice(2));
    } catch (error) {
      // What a program printed can be in the message.
      if (error.message) error.message = redact(error.message);
      throw error;
    }
  });
}
