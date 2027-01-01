#!/usr/bin/env node
// The founder's tools. They talk to the API's /internal/admin routes (apps/api/src/adminActions.ts), which check the
// secret, move money only through the ledger and write an audit row for everything.
//   node tools/admin/admin.mjs production <command> ...     address and secret from deploy/cloudflare/env/production.env
//   CLIPKIT_ADMIN_URL=... CLIPKIT_ADMIN_SECRET=... node tools/admin/admin.mjs - <command> ...
import { randomBytes } from 'node:crypto';
import { chmodSync, existsSync, readFileSync, realpathSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';

const HELP = `usage: node tools/admin/admin.mjs <staging|production|-> <command>

  invite create [--code X] [--uses 5] [--days 14] [--note "..."]
  invite list
  user <email|id>                                  balance, jobs and what they cost, last credit rows
  credits grant <email|id> <credits> --reason "..." [--ref X]     1 credit = 1 US cent; negative takes back
  credits refund <job id> [credits] --reason "..." [--ref X]      all of what was charged when no number
  unpaid reset <email|id> --reason "..." [--ref X]  lets an account refused for cancelled jobs make jobs again
  disable <email|id> --reason "..."                signs out, cancels their jobs
  enable <email|id>
  delete <email|id> --confirm <their address>      the account, its rows and files; cannot be undone
  deletions apply                                  after a restore: delete again what was deleted since
  metrics                                          jobs and spend of the last 24 hours
  --json    print the answer as it came

A reference (--ref) makes a grant or refund happen once however often it is sent; one is made and printed when not given.`;

export class Usage extends Error {}

function settings(environment, processEnv) {
  let url = processEnv.CLIPKIT_ADMIN_URL;
  let secret = processEnv.CLIPKIT_ADMIN_SECRET;
  if (environment !== '-') {
    if (!['staging', 'production'].includes(environment)) throw new Usage(HELP);
    const file = join(dirname(fileURLToPath(import.meta.url)), '../../deploy/cloudflare/env', `${environment}.env`);
    if (existsSync(file)) chmodSync(file, 0o600);
    const read = existsSync(file) ? readFileSync(file, 'utf8') : '';
    const value = (key) => new RegExp(`^${key}=(.*)$`, 'm').exec(read)?.[1].trim();
    // The environment's own file, never a leftover variable: a command for staging must not reach production.
    url = value('DOMAIN') && `https://${value('DOMAIN')}`;
    secret = value('ADMIN_SECRET');
    if (!url || !secret) throw new Usage(`DOMAIN and ADMIN_SECRET are needed in ${file}`);
  }
  if (!url || !secret) throw new Usage('set CLIPKIT_ADMIN_URL and CLIPKIT_ADMIN_SECRET');
  const { protocol, hostname } = new URL(url);
  // The secret is not sent in the clear.
  if (protocol !== 'https:' && !['127.0.0.1', 'localhost'].includes(hostname)) throw new Usage(`${url} is not https`);
  return { url: url.replace(/\/$/, ''), secret };
}

const number = (text, name) => {
  if (text === undefined) return undefined;
  if (!/^-?\d+$/.test(text)) throw new Usage(`${name} is a whole number`);
  return Number(text);
};

/** The command line as one call: `{ action, body }`. */
export function command(words, options) {
  const [first, second, third, fourth] = words;
  const need = (value, what) => {
    if (value === undefined || value === '') throw new Usage(`${what} is needed\n\n${HELP}`);
    return value;
  };
  const ref = () => options.ref ?? `${new Date().toISOString().slice(0, 10)}-${randomBytes(4).toString('hex')}`;
  if (first === 'invite' && second === 'create') {
    return { action: 'invite', body: { code: options.code, maxUses: number(options.uses, '--uses'), days: number(options.days, '--days'), note: options.note } };
  }
  if (first === 'invite' && second === 'list') return { action: 'invites', body: {} };
  if (first === 'user') return { action: 'user', body: { user: need(second, 'an address or id') } };
  if (first === 'credits' && second === 'grant') {
    return { action: 'grant', body: { user: need(third, 'an address or id'), credits: number(need(fourth, 'how many credits'), 'credits'), reason: need(options.reason, '--reason'), ref: ref() } };
  }
  if (first === 'credits' && second === 'refund') {
    return { action: 'refund', body: { jobId: need(third, 'the job id'), credits: number(fourth, 'credits'), reason: need(options.reason, '--reason'), ref: ref() } };
  }
  if (first === 'unpaid' && second === 'reset') {
    return { action: 'unpaid', body: { user: need(third, 'an address or id'), reason: need(options.reason, '--reason'), ref: ref() } };
  }
  if (first === 'disable') return { action: 'disable', body: { user: need(second, 'an address or id'), reason: need(options.reason, '--reason') } };
  if (first === 'enable') return { action: 'enable', body: { user: need(second, 'an address or id') } };
  if (first === 'delete') return { action: 'delete', body: { user: need(second, 'an address or id'), confirm: need(options.confirm, '--confirm') } };
  if (first === 'deletions' && second === 'apply') return { action: 'deletions', body: {} };
  if (first === 'metrics') return { action: 'metrics' };
  throw new Usage(HELP);
}

const when = (seconds) => (seconds ? new Date(seconds * 1000).toISOString().slice(0, 16).replace('T', ' ') : '-');

/** Text from people and videos: no control characters reach the terminal. */
const plain = (value) => String(value ?? '-').replace(/[\p{Cc}\p{Cf}]+/gu, ' ');

export function show(action, answer) {
  const rows = (list, columns) => list.map((row) => columns.map(([name, of]) => `${name}=${plain(of(row))}`).join('  ')).join('\n') || '(none)';
  if (action === 'user') {
    const { user, jobs, ledger } = answer;
    return [
      `${plain(user.email)}  id=${user.id}  made=${when(user.created_at)}  confirmed=${when(user.verified_at)}  disabled=${user.disabled ? 'YES' : 'no'}  invite=${plain(user.invite_code)}`,
      `credits: ${answer.balance} (${answer.held} held for running jobs)${answer.owed ? `, OWES ${answer.owed} after a refund or dispute` : ''}`,
      '\njobs, newest first:',
      rows(jobs, [['id', (j) => j.id], ['at', (j) => when(j.created_at)], ['status', (j) => j.status], ['error', (j) => j.error], ['clips', (j) => j.clips], ['charged', (j) => j.charged], ['refunded', (j) => j.refunded], ['cost_usd', (j) => j.cost_usd], ['video', (j) => j.title]]),
      '\nlast credit rows:',
      rows(ledger, [['at', (l) => when(l.created_at)], ['credits', (l) => l.delta], ['kind', (l) => l.kind], ['job', (l) => l.job_id], ['why', (l) => JSON.parse(l.detail_json ?? '{}').reason]]),
      '\npayments:',
      rows(answer.payments ?? [], [['id', (p) => p.id], ['at', (p) => when(p.created_at)], ['credits', (p) => p.credits], ['paid', (p) => `${(p.total_cents / 100).toFixed(2)} ${p.currency}`], ['refunded', (p) => (p.refunded_cents / 100).toFixed(2)]]),
    ].join('\n');
  }
  if (action === 'invites') {
    return rows(answer.invites, [['code', (i) => i.code], ['used', (i) => `${i.uses}/${i.max_uses}`], ['expires', (i) => when(i.expires_at)], ['note', (i) => i.note]]);
  }
  return Object.entries(answer).map(([name, value]) => `${name}: ${plain(value)}`).join('\n');
}

export async function run(argv, { processEnv = process.env, log = console.log, fetch_ = fetch } = {}) {
  const { values, positionals } = parseArgs({
    args: argv,
    allowPositionals: true,
    options: {
      code: { type: 'string' }, uses: { type: 'string' }, days: { type: 'string' }, note: { type: 'string' },
      reason: { type: 'string' }, confirm: { type: 'string' }, ref: { type: 'string' }, json: { type: 'boolean' }, help: { type: 'boolean' },
    },
  });
  if (values.help || positionals.length < 2) throw new Usage(HELP);
  const [environment, ...words] = positionals;
  const { action, body } = command(words, values);
  const { url, secret } = settings(environment, processEnv);
  const again = body?.ref ? ` It is safe to run again with --ref ${body.ref}.` : '';
  let response;
  try {
    response = await fetch_(action === 'metrics' ? `${url}/api/admin/metrics` : `${url}/internal/admin/${action}`, {
      method: action === 'metrics' ? 'GET' : 'POST',
      headers: { authorization: `Bearer ${secret}`, 'content-type': 'application/json' },
      body: body && JSON.stringify(body),
      signal: AbortSignal.timeout(30_000),
      // The secret does not follow a redirect to somewhere else.
      redirect: 'error',
    });
  } catch (error) {
    throw new Error(`no answer from ${url} (${error.message}).${again}`);
  }
  const answer = await response.json().catch(() => null);
  if (!response.ok || !answer) {
    // Everything the door refuses looks the same, so that it shows nothing to a stranger.
    const hint = answer?.message === 'There is nothing here.' ? ' (is ADMIN_SECRET the one on the Worker, and your address allowed? After ten wrong tries, wait 15 minutes.)' : '';
    throw new Error(`${response.status}: ${answer?.message ?? 'no readable answer'}${hint}`);
  }
  log(values.json ? JSON.stringify(answer, null, 2) : show(action, answer));
  if (body?.ref) log(`reference: ${body.ref}`);
}

// The entry point, also when its path goes through a link.
if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) {
  run(process.argv.slice(2)).catch((error) => {
    console.error(error instanceof Usage ? error.message : `Failed: ${error.message}`);
    process.exitCode = 1;
  });
}
