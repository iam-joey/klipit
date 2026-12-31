// Running programs and calling Cloudflare's API, or only saying what would be done. Secrets never go on a command line,
// and each program gets only the keys its own job needs: npm and every package script it starts get none.
import { spawnSync } from 'node:child_process';
import { existsSync, statSync } from 'node:fs';
import { join } from 'node:path';
import { ROOT } from './config.mjs';

export class Stop extends Error {}

/**
 * What a program gets of this shell's variables: enough to find things and reach the network. Everything else, any
 * exported token or key among it, stays here.
 */
const PASSED = /^(PATH|HOME|USER|LOGNAME|SHELL|TMPDIR|TMP|TEMP|TERM|LANG|LC_[A-Z_]+|TZ|SSL_CERT_FILE|SSL_CERT_DIR|NODE_EXTRA_CA_CERTS|HTTPS?_PROXY|NO_PROXY|XDG_[A-Z_]+|SYSTEMROOT)$/i;
/** Modal's own sign-in, when it is in the shell and not in ~/.modal.toml; and the image lane 2's app.py may be given. */
const MODAL_OWN = ['MODAL_TOKEN_ID', 'MODAL_TOKEN_SECRET', 'MODAL_PROFILE', 'MODAL_CONFIG_PATH', 'CLIPKIT_ENGINE_IMAGE'];

const fromShell = (wanted) => Object.fromEntries(Object.entries(process.env).filter(([name]) => wanted(name)));

export function runner({ apply, values, log = console.log }) {
  // No questions, no telemetry.
  const environment = { ...fromShell((name) => PASSED.test(name)), CI: 'true' };

  /** Runs a program. Dry: says what it would run. `quiet`: keeps the output and gives it back. */
  function run(program, args, { cwd = ROOT, env = {}, quiet = false, allowFail = false, input, show } = {}) {
    const said = show ?? `${program.split('/').pop()} ${args.join(' ')}`;
    if (!apply) {
      log(`  would run: ${said}`);
      return { ok: true, out: '' };
    }
    log(`  $ ${said}`);
    const done = spawnSync(program, args, {
      cwd,
      env: { ...environment, ...env },
      encoding: 'utf8',
      input,
      maxBuffer: 64 * 1024 * 1024,
      stdio: [input === undefined ? 'ignore' : 'pipe', quiet ? 'pipe' : 'inherit', quiet ? 'pipe' : 'inherit'],
    });
    const out = `${done.stdout ?? ''}${done.stderr ?? ''}`;
    const ok = done.status === 0;
    if (!ok && !allowFail) throw new Stop(`${said} failed${done.error ? `: ${done.error.message}` : ''}\n${out}`);
    return { ok, out, stdout: done.stdout ?? '' };
  }

  /** The one program that is given the Cloudflare token. */
  const wrangler = (args, { env, ...options } = {}) =>
    run(process.env.WRANGLER_BIN ?? join(ROOT, 'apps/api/node_modules/.bin/wrangler'), args, {
      ...options,
      env: {
        CLOUDFLARE_API_TOKEN: values.CLOUDFLARE_API_TOKEN,
        CLOUDFLARE_ACCOUNT_ID: values.CLOUDFLARE_ACCOUNT_ID,
        WRANGLER_SEND_METRICS: 'false',
        WRANGLER_HIDE_BANNER: 'true',
        ...env,
      },
    });
  const npm = (args, options) => run(process.env.NPM_BIN ?? 'npm', args, options);
  const modal = (args, { env, ...options } = {}) =>
    run(process.env.MODAL_BIN ?? 'modal', args, { ...options, env: { ...fromShell((name) => MODAL_OWN.includes(name)), ...env } });

  /**
   * `npm ci` when the folder's packages are not those of its lock file. No package's install script is run: nothing here
   * needs one, and it would run as whoever deploys, who can read the settings file.
   */
  function install(folder) {
    const lock = join(ROOT, folder, 'package-lock.json');
    const done = join(ROOT, folder, 'node_modules/.package-lock.json');
    if (existsSync(done) && statSync(done).mtimeMs >= statSync(lock).mtimeMs) return;
    npm(['ci', '--ignore-scripts', '--no-audit', '--no-fund'], { cwd: join(ROOT, folder), show: `npm ci --ignore-scripts (in ${folder})` });
  }

  /** One call of Cloudflare's API. Gives `result`; with `allow`, null for those statuses. */
  async function api(method, path, body, { allow = [] } = {}) {
    if (!apply) {
      log(`  would call: ${method} ${path}`);
      return null;
    }
    log(`  ${method} ${path}`);
    const response = await fetch(`${process.env.CLOUDFLARE_API_BASE ?? 'https://api.cloudflare.com/client/v4'}${path}`, {
      method,
      headers: { authorization: `Bearer ${values.CLOUDFLARE_API_TOKEN}`, 'content-type': 'application/json' },
      body: body && JSON.stringify(body),
    });
    const answer = await response.json().catch(() => null);
    if (allow.includes(response.status)) return null;
    if (!response.ok || answer?.success === false) {
      throw new Stop(`${method} ${path}: ${response.status} ${JSON.stringify(answer?.errors ?? [])}`);
    }
    return answer.result;
  }

  /**
   * The secrets the Worker already has (names only), or [] when there is no such Worker yet. Any other failure stops:
   * taken for "it has none", new secrets would be made and put over the ones that must never change.
   */
  function secretsOn(worker) {
    if (!apply) return [];
    const listed = wrangler(['secret', 'list', '--name', worker, '--format', 'json'], { quiet: true, allowFail: true });
    if (!listed.ok) {
      // Wrangler's words for it (Cloudflare's codes 10007 and 10090).
      if (listed.out.includes(`Worker "${worker}" not found`)) return [];
      throw new Stop(`could not list the secrets of ${worker}\n${listed.out}`);
    }
    try {
      return JSON.parse(listed.stdout).map((secret) => secret.name);
    } catch {
      throw new Stop(`could not read the list of the secrets of ${worker}\n${listed.out}`);
    }
  }

  function databaseId(name) {
    const listed = wrangler(['d1', 'list', '--json'], { quiet: true });
    if (!apply) return null;
    return JSON.parse(listed.stdout).find((database) => database.name === name)?.uuid ?? null;
  }

  return { apply, log, run, wrangler, npm, modal, install, api, secretsOn, databaseId };
}

/** Prints what is missing or wrong; true when nothing stands in the way. */
export function report(log, envFile, { missing, problems }) {
  if (missing.length) log(`\nMissing from ${envFile}:\n${missing.map((key) => `  - ${key}`).join('\n')}`);
  if (problems.length) log(`\nWrong in ${envFile}:\n${problems.map((text) => `  - ${text}`).join('\n')}`);
  return !missing.length && !problems.length;
}

export async function main(work) {
  try {
    process.exitCode = (await work()) ?? 0;
  } catch (error) {
    console.error(error instanceof Stop ? `\nStopped: ${error.message}` : error);
    process.exitCode = 1;
  }
}
