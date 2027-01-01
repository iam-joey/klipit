// deploy.sh: the engine on Modal (when deploy/modal is there), the database migrations, the API Worker with its secrets,
// the daily backup and the website, then a look from outside. A dry run unless --apply. While a key is being changed (a
// *_PREVIOUS is set) the API goes before the engine, so that it takes both keys before the engine uses the new one.
import { execFileSync } from 'node:child_process';
import { appendFileSync, existsSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { API_SECRETS, arguments_, check, isMain, load, names, PREVIOUS, renderAll, ROOT, save } from './config.mjs';
import { main, report, runner, Stop } from './run.mjs';

/** The folders of secrets files that are there now. */
const secretFolders = new Set();
let guarded = false;
const removeFolder = (folder) => {
  rmSync(folder, { recursive: true, force: true });
  secretFolders.delete(folder);
};

/**
 * Ctrl-C, a closed terminal or `kill` end the script without its `finally`: with a listener they do not end it at once.
 * The program that was stopped returns (this script waits for it with nothing else running), the file is removed, and then
 * the listener ends the script.
 */
function removeOnSignals() {
  if (guarded) return;
  guarded = true;
  for (const [signal, number] of [['SIGHUP', 1], ['SIGINT', 2], ['SIGTERM', 15]]) {
    process.on(signal, () => {
      secretFolders.forEach(removeFolder);
      process.exit(128 + number);
    });
  }
}

/** Secret values go to programs in a file only this user can read, gone right after. A dry run writes nothing. */
export function withSecretFile(apply, values, work) {
  if (!apply) return work('<secrets file>');
  removeOnSignals();
  const folder = mkdtempSync(join(tmpdir(), 'clipkit-deploy-'));
  secretFolders.add(folder);
  const file = join(folder, 'secrets.json');
  try {
    writeFileSync(file, JSON.stringify(values), { mode: 0o600 });
    return work(file);
  } finally {
    removeFolder(folder);
    // A signal that came to this script alone is still unread: one more turn of the event loop, and its listener runs.
    setImmediate(() => {});
  }
}

/** Lane 2's Modal app; the tests point elsewhere. */
const modalApp = () => process.env.MODAL_APP ?? 'deploy/modal/app.py';

/** The engine: its three secrets, then `modal deploy`, whose start_job and probe addresses the API is told. */
export function deployEngine(tools, { environment, values, envFile, keep = (key, url) => save(envFile, { [key]: url }) }) {
  const n = names(environment, values);
  const modalEnv = environment === 'production' ? 'main' : environment;
  const need = ['MODAL_START_TOKEN', 'ENGINE_EVENTS_SECRET', 'GROQ_API_KEY', 'DEEPGRAM_API_KEY', 'OPENROUTER_API_KEY'];
  const missing = need.filter((key) => !values[key]);
  if (missing.length) {
    if (tools.apply) throw new Stop(`the engine needs ${missing.join(', ')} in ${envFile} (or --skip-modal)`);
    tools.log(`  missing for the engine: ${missing.join(', ')}`);
  }
  if (modalEnv !== 'main') tools.modal(['environment', 'create', modalEnv], { quiet: true, allowFail: true });
  const secrets = {
    'clipkit-store': {
      CLIPKIT_STORAGE: 's3',
      CLIPKIT_S3_ENDPOINT: `https://${values.CLOUDFLARE_ACCOUNT_ID}.r2.cloudflarestorage.com`,
      CLIPKIT_S3_BUCKET: n.FILES_BUCKET,
      CLIPKIT_S3_ACCESS_KEY_ID: values.MODAL_R2_ACCESS_KEY_ID || values.R2_ACCESS_KEY_ID,
      CLIPKIT_S3_SECRET_ACCESS_KEY: values.MODAL_R2_SECRET_ACCESS_KEY || values.R2_SECRET_ACCESS_KEY,
    },
    'clipkit-ai': {
      CLIPKIT_GROQ_API_KEY: values.GROQ_API_KEY,
      CLIPKIT_DEEPGRAM_API_KEY: values.DEEPGRAM_API_KEY,
      CLIPKIT_OPENROUTER_API_KEY: values.OPENROUTER_API_KEY,
    },
    // `broll` names it, so the app does not deploy without it; empty, b-roll finds only gallery footage.
    'clipkit-stock': {
      CLIPKIT_PIXABAY_KEY: values.PIXABAY_KEY ?? '',
      CLIPKIT_PEXELS_KEY: values.PEXELS_KEY ?? '',
    },
    'clipkit-api': {
      // Only the new one: the API still tries the one before until this is up.
      MODAL_START_TOKEN: values.MODAL_START_TOKEN,
      CLIPKIT_CALLBACK_SECRET: values.ENGINE_EVENTS_SECRET,
      CLIPKIT_CALLBACK_HOSTS: values.CALLBACK_HOST || values.DOMAIN,
      // For a run that does not say (the API's start_job does): the same price as the API quotes with.
      CLIPKIT_PROXY_USD_PER_GB: values.PROXY_USD_PER_GB,
    },
  };
  for (const [name, content] of Object.entries(secrets)) {
    withSecretFile(tools.apply, content, (file) =>
      tools.modal(['secret', 'create', name, '--from-json', file, '--force', '--env', modalEnv], {
        show: `modal secret create ${name} (${Object.keys(content).join(', ')}) --env ${modalEnv}`,
      }),
    );
  }
  const done = tools.modal(['deploy', '--env', modalEnv, modalApp()], {
    quiet: true,
    env: {
      // Wide, so that the addresses it prints are not broken over lines.
      COLUMNS: '200',
      ...(values.MODAL_MAX_CONTAINERS && { CLIPKIT_MAX_CONTAINERS: values.MODAL_MAX_CONTAINERS }),
      ...(values.MODAL_PROXY_SECRET && { CLIPKIT_PROXY_SECRET: values.MODAL_PROXY_SECRET }),
    },
  });
  if (!tools.apply) return;
  tools.log(done.out);
  for (const [key, word] of [['MODAL_START_URL', 'start-job'], ['MODAL_PROBE_URL', 'probe']]) {
    const url = new RegExp(`https://[\\w.-]*-${word}[\\w.-]*\\.modal\\.run`).exec(done.out)?.[0];
    if (url && url !== values[key]) {
      values[key] = url;
      keep(key, url);
      tools.log(`  ${key} saved: ${url}`);
    }
    if (!values[key]) throw new Stop(`modal deploy printed no ${word} address: set ${key} in ${envFile}`);
  }
}

/** Installs and builds the website, by programs that are given no key, and looks the build over for secrets. Its folder. */
export function buildWeb(tools, values) {
  tools.install('apps/web');
  const web = join(ROOT, 'apps/web');
  tools.npm(['run', 'build:cloud'], {
    cwd: web,
    // Every setting the build reads, so that nothing of this shell's or of a local .env file gets into the bundle.
    env: {
      VITE_TURNSTILE_SITEKEY: values.TURNSTILE_SITEKEY,
      VITE_FILES_ORIGIN: `https://${values.CLOUDFLARE_ACCOUNT_ID}.r2.cloudflarestorage.com`,
      VITE_API_BASE: '',
      VITE_POSTHOG_KEY: values.POSTHOG_KEY ?? '',
      VITE_POSTHOG_HOST: values.POSTHOG_HOST ?? '',
      VITE_SENTRY_DSN: values.SENTRY_DSN ?? '',
      CLIPKIT_TEST_BUILD: '',
    },
  });
  // WEB_DIST: the tests, whose stand-in for npm builds nothing.
  const dist = process.env.WEB_DIST ?? join(web, 'dist-cloud');
  tools.run(process.execPath, [join(ROOT, 'tools/security-tests/scan-secrets.mjs'), dist], { show: 'scan-secrets.mjs apps/web/dist-cloud' });
  return dist;
}

/** From outside, as a visitor would. A new domain can take some minutes to answer. */
async function smoke(tools, domain) {
  const base = process.env.SMOKE_BASE ?? `https://${domain}`;
  const tries = Number(process.env.SMOKE_TRIES ?? 18);
  const checks = [
    ['the API answers on the site’s host', '/api/health', 'GET', (r, body) => r.status === 200 && body.includes('"ok":true')],
    ['nobody is signed in without a session', '/api/me', 'GET', (r) => r.status === 401],
    ['the website answers, with its headers', '/', 'GET', (r, body) => r.status === 200 && body.includes('<div id="root">') && r.headers.has('content-security-policy')],
    ['the admin routes are shut without the secret', '/internal/admin/user', 'POST', (r) => r.status === 404],
  ];
  if (!tools.apply) {
    for (const [what, path, method] of checks) tools.log(`  would check: ${what} (${method} ${base}${path})`);
    return true;
  }
  let failed = checks;
  for (let attempt = 1; attempt <= tries && failed.length; attempt++) {
    if (attempt > 1) await new Promise((done) => setTimeout(done, 10_000));
    const still = [];
    for (const check_ of failed) {
      const [what, path, method, good] = check_;
      try {
        const response = await fetch(`${base}${path}`, { method, signal: AbortSignal.timeout(15_000) });
        if (good(response, await response.text())) {
          tools.log(`  ok: ${what}`);
          continue;
        }
      } catch {
        // not there yet
      }
      still.push(check_);
    }
    failed = still;
  }
  for (const [what, path] of failed) tools.log(`  NOT OK: ${what} (${base}${path})`);
  return failed.length === 0;
}

export async function deploy(argv, log = console.log) {
  const { environment, apply, envFile, skipModal, allowDirty } = arguments_(argv);
  const values = load(envFile);
  const n = names(environment, values);
  const tools = runner({ apply, values, log });
  log(`Clipkit Cloud, ${environment}: ${apply ? 'deploying' : 'dry run (nothing is changed; add --apply)'}`);

  if (apply) tools.install('apps/api');
  const have = values.CLOUDFLARE_API_TOKEN ? tools.secretsOn(n.API_WORKER) : [];
  const engine = !skipModal && existsSync(resolve(ROOT, modalApp()));
  const state = check(values, environment, have);
  if (!engine) state.missing.push(...['MODAL_START_URL', 'MODAL_PROBE_URL'].filter((key) => !values[key]));
  state.missing.push(...['MODAL_START_TOKEN', 'ENGINE_EVENTS_SECRET', 'SIGNUP_HASH_SECRET', 'DELETION_NOTE_KEY', 'ADMIN_SECRET'].filter((key) => !values[key] && !have.includes(key)).map((key) => `${key} (setup.sh makes it)`));
  const complete = report(log, envFile, state);
  if (apply && !complete) return 1;
  if (apply && environment === 'production' && !allowDirty && execFileSync('git', ['status', '--porcelain'], { cwd: ROOT, encoding: 'utf8' }).trim()) {
    throw new Stop('production is deployed from a clean checkout (commit first, or --allow-dirty)');
  }

  // Every package is installed and the website built before anything on the account is touched, and by programs that are
  // given no key.
  log('\nInstall and build');
  tools.install('deploy/cloudflare/backup');
  const dist = buildWeb(tools, values);

  const deployTheEngine = () => {
    log('\nThe engine (Modal)');
    if (engine) deployEngine(tools, { environment, values, envFile });
    else log(skipModal ? '  skipped' : '  deploy/modal is not in this checkout: deploy the engine where it is, and set MODAL_START_URL and MODAL_PROBE_URL');
  };
  // The first deploy of all needs the engine first, for its addresses; so does every deploy without a key being changed.
  const apiFirst = PREVIOUS.some((key) => values[key]) && Boolean(values.MODAL_START_URL && values.MODAL_PROBE_URL);
  if (!apiFirst) deployTheEngine();

  const d1 = tools.databaseId(n.D1_NAME);
  if (apply && !d1) throw new Stop(`the database ${n.D1_NAME} does not exist: run setup.sh ${environment} --apply first`);
  const render = () => renderAll(environment, values, d1 ? { D1_ID: d1 } : {});
  const folder = render();
  const config = join(folder, 'wrangler.api.toml');

  log('\nDatabase migrations');
  // Where the database was just before, to go back to if a migration goes wrong (RESTORE.md).
  const bookmark = tools.wrangler(['d1', 'time-travel', 'info', n.D1_NAME, '--json', '-c', config], { cwd: folder, quiet: true });
  if (apply) appendFileSync(join(folder, 'deploy-log.txt'), `${new Date().toISOString()} before migrations: ${bookmark.stdout.replace(/\s+/g, ' ').trim()}\n`);
  tools.wrangler(['d1', 'migrations', 'apply', n.D1_NAME, '--remote', '-c', config], { cwd: folder });

  const deployTheApi = () => {
    log('\nAPI (Worker)');
    const secrets = Object.fromEntries(API_SECRETS.filter((key) => values[key]).map((key) => [key, values[key]]));
    withSecretFile(tools.apply, secrets, (file) =>
      tools.wrangler(['deploy', '-c', config, '--secrets-file', file], {
        cwd: folder,
        show: `wrangler deploy -c ${config} --secrets-file (${Object.keys(secrets).join(', ')})`,
      }),
    );
  };
  deployTheApi();
  if (apiFirst) {
    const addresses = () => `${values.MODAL_START_URL} ${values.MODAL_PROBE_URL}`;
    const before = addresses();
    deployTheEngine();
    if (addresses() !== before) {
      render();
      deployTheApi();
    }
  }
  // A deploy keeps the secrets it is not given: one that the settings no longer name is deleted by itself.
  // So is the admin list: emptied, nobody is an admin.
  for (const key of [...PREVIOUS, 'ADMIN_EMAILS'].filter((key) => !values[key] && have.includes(key))) {
    tools.wrangler(['secret', 'delete', key, '--name', n.API_WORKER], { cwd: folder });
  }

  log('\nDaily backup (Worker)');
  tools.wrangler(['deploy', '-c', join(folder, 'wrangler.backup.toml')], { cwd: folder });

  log('\nWebsite (Pages)');
  tools.wrangler(['pages', 'deploy', dist, '--project-name', n.PAGES_PROJECT, '--branch', 'main', '--commit-dirty=true'], { cwd: folder });

  log('\nFrom outside');
  const good = await smoke(tools, values.DOMAIN || '<domain>');
  if (!good) {
    log('\nDeployed, but not everything answers yet. A new domain can take a while; run the checks again with deploy.sh.');
    return 1;
  }
  log(apply ? `\nLive: https://${values.DOMAIN}` : complete ? '\nDry run done.' : '\nDry run done; fill in what is missing above.');
  return 0;
}

if (isMain(import.meta.url)) await main(() => deploy(process.argv.slice(2)));
