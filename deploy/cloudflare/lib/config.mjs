// The settings of one environment: env/<environment>.env, what is missing from it, the names of its resources and the
// files rendered from the templates. Settings come from the file only: a variable left in the shell (production's, or a
// developer's own key) never reaches a deploy. tools/admin does the same.
import { randomBytes } from 'node:crypto';
import { chmodSync, existsSync, mkdirSync, readFileSync, realpathSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

export const HERE = resolve(dirname(fileURLToPath(import.meta.url)), '..');
export const ROOT = resolve(HERE, '../..');
export const ENVIRONMENTS = ['staging', 'production'];

/** Whether this module is the program that was started, also when its path goes through a link. */
export const isMain = (url) => Boolean(process.argv[1]) && realpathSync(process.argv[1]) === fileURLToPath(url);

export function names(environment, values = {}) {
  const end = environment === 'production' ? '' : `-${environment}`;
  return {
    API_WORKER: `clipkit-api${end}`,
    // Another name only after a restore into a new database (RESTORE.md).
    D1_NAME: values.D1_NAME || `clipkit${end}`,
    FILES_BUCKET: `clipkit-files${end}`,
    QUEUE: `clipkit-admit${end}`,
    PAGES_PROJECT: `clipkit-web${end}`,
    BACKUP_WORKER: `clipkit-backup${end}`,
    BACKUP_BUCKET: `clipkit-backups${end}`,
  };
}

const REQUIRED = [
  'CLOUDFLARE_ACCOUNT_ID',
  'CLOUDFLARE_API_TOKEN',
  'DOMAIN',
  'ZONE_NAME',
  'R2_ACCESS_KEY_ID',
  'R2_SECRET_ACCESS_KEY',
  'TURNSTILE_SITEKEY',
  'TURNSTILE_SECRET_KEY',
  'RESEND_API_KEY',
  'MAIL_FROM',
  'BACKUP_AGE_RECIPIENT',
];
/** What setup.sh cannot do without. The rest is needed by deploy.sh (the R2 keys can only be made once the bucket is there). */
export const SETUP_NEEDS = ['CLOUDFLARE_ACCOUNT_ID', 'CLOUDFLARE_API_TOKEN', 'DOMAIN', 'ZONE_NAME'];
export const GENERATED = ['MODAL_START_TOKEN', 'ENGINE_EVENTS_SECRET', 'SIGNUP_HASH_SECRET', 'DELETION_NOTE_KEY', 'ADMIN_SECRET'];
/** The API Worker's secrets. */
export const API_SECRETS = [
  'R2_ACCESS_KEY_ID',
  'R2_SECRET_ACCESS_KEY',
  'MODAL_START_TOKEN',
  'MODAL_START_TOKEN_PREVIOUS',
  'ENGINE_EVENTS_SECRET',
  'ENGINE_EVENTS_SECRET_PREVIOUS',
  'SIGNUP_HASH_SECRET',
  'DELETION_NOTE_KEY',
  'DELETION_NOTE_KEY_PREVIOUS',
  'TURNSTILE_SECRET_KEY',
  'RESEND_API_KEY',
  'ADMIN_SECRET',
  'DODO_API_KEY',
  'DODO_WEBHOOK_SECRET',
  'ADMIN_EMAILS',
];
/** Set only while a key is being changed: the value before the new one (docs/security/incident-plan.md). */
export const PREVIOUS = ['MODAL_START_TOKEN_PREVIOUS', 'ENGINE_EVENTS_SECRET_PREVIOUS'];
export const DEFAULTS = {
  SIGNUPS: 'invite',
  SIGNUP_CREDITS: '100',
  CREDIT_MARGIN: '3',
  YOUTUBE_PROXY: 'false',
  PROXY_USD_PER_GB: '4',
  PROXY_COST_TO_USER: 'on',
  DAILY_COST_CAP_USD: '100',
  USER_DAILY_COST_CAP_USD: '10',
  NEW_USER_DAILY_COST_CAP_USD: '1',
  UNPAID_BUDGET_USD: '1',
  MAIL_DAILY_CAP: '500',
  SIGNUP_CREDITS_DAILY_CAP: '5000',
  MAX_RUNNING_GLOBAL: '200',
  PAYMENTS_ENABLED: 'false',
  EDIT_RENDERS: 'false',
  EDITOR_ENABLED: 'false',
  AI_EDIT_ENABLED: 'false',
  MOTION_ENABLED: 'false',
  CLEAN_ENABLED: 'false',
};
/** What `deploy/modal/orchestrator.py` holds once the engine does what a flag offers. */
const ENGINE_DOES = { EDIT_RENDERS: 'def check_edit', EDITOR_ENABLED: 'def check_edit', AI_EDIT_ENABLED: 'def check_ai', MOTION_ENABLED: 'def check_edit', CLEAN_ENABLED: '("clean",)' };
const DODO_LIVE = 'https://live.dodopayments.com';
const DODO_SETTINGS = ['DODO_API_URL', 'DODO_API_KEY', 'DODO_WEBHOOK_SECRET', 'DODO_PRODUCT_SMALL', 'DODO_PRODUCT_MEDIUM', 'DODO_PRODUCT_LARGE'];

export function parseEnv(text) {
  const values = {};
  for (const line of text.split(/\r?\n/)) {
    const found = /^\s*([A-Z0-9_]+)\s*=(.*)$/.exec(line);
    if (!found) continue;
    values[found[1]] = found[2].trim().replace(/^(["'])(.*)\1$/, '$2');
  }
  return values;
}

/** `[environment] [--apply] [--settings f] ...flags` */
export function arguments_(argv) {
  const [environment, ...rest] = argv;
  if (!ENVIRONMENTS.includes(environment)) throw new Error(`say which environment: ${ENVIRONMENTS.join(' or ')}`);
  const options = { environment, apply: false, envFile: join(HERE, 'env', `${environment}.env`), skipModal: false, allowDirty: false };
  for (let i = 0; i < rest.length; i++) {
    if (rest[i] === '--apply') options.apply = true;
    else if (rest[i] === '--skip-modal') options.skipModal = true;
    else if (rest[i] === '--allow-dirty') options.allowDirty = true;
    else if (rest[i] === '--settings' && rest[i + 1]) options.envFile = resolve(rest[++i]);
    else throw new Error(`unknown argument ${rest[i]}`);
  }
  return options;
}

export function load(envFile) {
  // The file holds every secret: a copy of env.example is readable by others until this.
  if (existsSync(envFile)) chmodSync(envFile, 0o600);
  const file = existsSync(envFile) ? parseEnv(readFileSync(envFile, 'utf8')) : {};
  const keys = new Set(Object.keys(parseEnv(readFileSync(join(HERE, 'env.example'), 'utf8'))).concat(Object.keys(file)));
  const values = {};
  for (const key of keys) values[key] = file[key] || DEFAULTS[key] || '';
  return values;
}

/** What still has to be filled in (`missing`) and what is filled in wrongly (`problems`). `have`: secrets already on the Worker. */
export function check(values, environment, have = []) {
  const missing = REQUIRED.filter((key) => !values[key] && !have.includes(key));
  // Without it nobody is told that the day's limits are nearly used.
  if (environment === 'production' && !values.ALERT_EMAIL) missing.push('ALERT_EMAIL');
  const problems = [];
  const bad = (key, test, why) => values[key] && !test(values[key]) && problems.push(`${key} ${why}`);
  bad('CLOUDFLARE_ACCOUNT_ID', (v) => /^[0-9a-f]{32}$/.test(v), 'is 32 hex characters');
  bad('DOMAIN', (v) => /^([a-z0-9-]+\.)+[a-z]{2,}$/.test(v), 'is a host name only, such as app.example.com');
  bad('ZONE_NAME', (v) => values.DOMAIN === v || values.DOMAIN.endsWith(`.${v}`), 'is the zone DOMAIN belongs to');
  bad('SIGNUPS', (v) => ['invite', 'open', 'closed'].includes(v), 'is invite, open or closed');
  bad('TURNSTILE_SECRET_KEY', (v) => !/^[123]x0{20}/.test(v), "is one of Cloudflare's test secrets, which check nothing");
  bad('TURNSTILE_SITEKEY', (v) => !/^[123]x0{20}/.test(v), "is one of Cloudflare's test keys");
  bad('MAIL_FROM', (v) => v.includes('@') && !v.includes('@example.com'), 'needs a sender on your own verified domain');
  for (const key of ['MODAL_START_URL', 'MODAL_PROBE_URL']) bad(key, (v) => v.startsWith('https://'), 'must be https');
  bad('BACKUP_AGE_RECIPIENT', (v) => /^age1[0-9a-z]+$/.test(v), 'is a public key starting with age1 (node backup/keygen.mjs)');
  for (const key of [...GENERATED, ...PREVIOUS]) bad(key, (v) => v.length >= 32, 'must be at least 32 characters');
  bad('DELETION_NOTE_KEY_PREVIOUS', (v) => v.split(',').every((key) => key.trim().length >= 32), 'is the earlier keys, comma-separated, each at least 32 characters');
  bad('EDIT_RENDERS', (v) => ['true', 'false'].includes(v), 'is true or false');
  bad('EDITOR_ENABLED', (v) => ['true', 'false'].includes(v), 'is true or false');
  bad('AI_EDIT_ENABLED', (v) => ['true', 'false'].includes(v), 'is true or false');
  bad('MOTION_ENABLED', (v) => ['true', 'false'].includes(v), 'is true or false');
  bad('CLEAN_ENABLED', (v) => ['true', 'false'].includes(v), 'is true or false');
  bad('PAYMENTS_ENABLED', (v) => ['true', 'false'].includes(v), 'is true or false');
  if (values.PAYMENTS_ENABLED === 'true') missing.push(...DODO_SETTINGS.filter((key) => !values[key] && !have.includes(key)));
  bad('DODO_API_URL', (v) => [DODO_LIVE, 'https://test.dodopayments.com'].includes(v), `is ${DODO_LIVE} or https://test.dodopayments.com`);
  // Test cards cost nothing: production selling in test mode would give credits away.
  if (environment === 'production' && values.PAYMENTS_ENABLED === 'true') bad('DODO_API_URL', (v) => v === DODO_LIVE, `is ${DODO_LIVE} in production`);
  // Staging pays with free test cards, and what they buy is made with real engine money.
  if (environment === 'staging' && values.PAYMENTS_ENABLED === 'true') bad('SIGNUPS', (v) => v !== 'open', 'is invite or closed while staging sells credits');
  bad('DODO_WEBHOOK_SECRET', (v) => v.startsWith('whsec_') && v.length >= 32, "is the webhook's signing secret, starting with whsec_");
  bad('YOUTUBE_PROXY', (v) => ['true', 'false'].includes(v), 'is true or false');
  bad('PROXY_COST_TO_USER', (v) => ['on', 'off'].includes(v), 'is on or off');
  // The engine's proxy and the API's quotes go together: a link fetched through one is priced with it.
  if (values.MODAL_PROXY_SECRET && values.YOUTUBE_PROXY !== 'true') problems.push('YOUTUBE_PROXY must be true when MODAL_PROXY_SECRET is set');
  if (values.YOUTUBE_PROXY === 'true' && !values.MODAL_PROXY_SECRET) problems.push('MODAL_PROXY_SECRET is needed when YOUTUBE_PROXY is true');
  // An engine that does not know a kind of job would run it as a whole new video.
  const on = Object.keys(ENGINE_DOES).filter((key) => values[key] === 'true');
  const engine = on.length ? readFileSync(join(ROOT, 'deploy/modal/orchestrator.py'), 'utf8') : '';
  for (const key of on) {
    if (!engine.includes(ENGINE_DOES[key])) problems.push(`${key} may not be true: the engine in deploy/modal does not do it yet (merge it, deploy the engine, then switch on)`);
  }
  const numbers = [
    'SIGNUP_CREDITS',
    'CREDIT_MARGIN',
    'PROXY_USD_PER_GB',
    'DAILY_CREDIT_CAP',
    'DAILY_COST_CAP_USD',
    'USER_DAILY_COST_CAP_USD',
    'NEW_USER_DAILY_COST_CAP_USD',
    'MAIL_DAILY_CAP',
    'SIGNUP_CREDITS_DAILY_CAP',
    'MAX_RUNNING_GLOBAL',
    'UNPAID_BUDGET_USD',
  ];
  for (const key of numbers) bad(key, (v) => Number(v) >= 0, 'is a number');
  return { missing, problems };
}

export const newSecret = () => randomBytes(32).toString('hex');

/** Writes values into the env file, keeping everything else in it; the file is readable by its owner only. */
export function save(envFile, updates) {
  mkdirSync(dirname(envFile), { recursive: true });
  let text = existsSync(envFile) ? readFileSync(envFile, 'utf8') : '';
  for (const [key, value] of Object.entries(updates)) {
    const line = new RegExp(`^\\s*${key}\\s*=.*$`, 'm');
    if (line.test(text)) text = text.replace(line, () => `${key}=${value}`);
    else text += `${text && !text.endsWith('\n') ? '\n' : ''}${key}=${value}\n`;
  }
  writeFileSync(envFile, text, { mode: 0o600 });
  chmodSync(envFile, 0o600);
}

/** Fills `${NAME}`. A value that is not there shows as `<missing:NAME>` (dry runs); one that would break the file is refused. */
export function render(template, vars) {
  return template.replace(/\$\{([A-Z0-9_]+)\}/g, (_, name) => {
    if (!(name in vars)) return `<missing:${name}>`;
    const value = String(vars[name]);
    if (/["\\\n\r]/.test(value)) {
      // A sender such as `Clipkit <a@b>` is fine; quotes and backslashes are not.
      throw new Error(`${name} may not contain quotes, backslashes or new lines`);
    }
    return value;
  });
}

/** Renders every template into .generated/<environment>/ and gives that folder. */
export function renderAll(environment, values, extra = {}) {
  const folder = join(HERE, '.generated', environment);
  mkdirSync(folder, { recursive: true });
  const vars = { ...names(environment, values), ...extra };
  const mayBeEmpty = ['ALERT_EMAIL', 'ADMIN_ALLOWED_IPS', 'DAILY_CREDIT_CAP', ...DODO_SETTINGS];
  for (const [key, value] of Object.entries(values)) if (value || mayBeEmpty.includes(key)) vars[key] ??= value;
  const files = {
    'wrangler.api.toml': 'wrangler.api.toml',
    'backup/wrangler.template.toml': 'wrangler.backup.toml',
    'r2-cors.json': 'r2-cors.json',
    'r2-lifecycle.json': 'r2-lifecycle.json',
    'backup-lifecycle.json': 'backup-lifecycle.json',
    'backup-lock.json': 'backup-lock.json',
  };
  for (const [template, file] of Object.entries(files)) {
    writeFileSync(join(folder, file), render(readFileSync(join(HERE, template), 'utf8'), vars));
  }
  return folder;
}
