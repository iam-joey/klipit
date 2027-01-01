#!/usr/bin/env node
// Stands in for wrangler, npm, modal (and the test server's security, tailscale, launchctl, ffmpeg and uv): writes down what it was asked, keeps what was "created".
import { appendFileSync, existsSync, readFileSync, writeFileSync } from 'node:fs';
import { basename, dirname } from 'node:path';

const name = basename(process.argv[1]).replace(/^fake-/, '');
const args = process.argv.slice(2);
// The folder of the link that was started: the scripts hand a program only the variables it needs.
const dir = dirname(process.argv[1]);
const stateFile = `${dir}/state.json`;
const state = existsSync(stateFile) ? JSON.parse(readFileSync(stateFile, 'utf8')) : { databases: [], buckets: [], queues: [], worker: false, secrets: [] };

let input = '';
if ((args[0] === 'secret' && args[1] === 'bulk') || (name === 'security' && args[0] === '-i')) input = readFileSync(0, 'utf8');
const after = (flag) => (args.includes(flag) ? args[args.indexOf(flag) + 1] : undefined);
const given = after('--secrets-file') ?? after('--from-json');
const files = given ? { [given]: JSON.parse(readFileSync(given, 'utf8')) } : {};
const vite = Object.fromEntries(Object.entries(process.env).filter(([key]) => key.startsWith('VITE_')));
// The names of the variables that look like keys, to check who was given which.
const keys = Object.keys(process.env).filter((key) => !key.startsWith('VITE_') && /TOKEN|SECRET|KEY|PASSWORD|CLOUDFLARE/.test(key));
appendFileSync(`${dir}/calls.jsonl`, `${JSON.stringify({ name, args, input, files, keys, vite: name === 'npm' ? vite : undefined, faceless: process.env.CLIPKIT_FACELESS })}\n`);

const say = (text) => process.stdout.write(text);
const fail = () => process.exit(1);
if (name === 'wrangler') {
  const [a, b, c, d] = args;
  if (a === 'd1' && b === 'list') say(JSON.stringify(state.databases.map((db) => ({ name: db, uuid: `id-of-${db}` }))));
  if (a === 'd1' && b === 'create') state.databases.push(c);
  if (a === 'd1' && b === 'time-travel') say('{"bookmark":"00000001-0000"}');
  if (a === 'r2' && c === 'info' && !state.buckets.includes(d)) fail();
  if (a === 'r2' && c === 'create') state.buckets.push(d);
  if (a === 'queues' && b === 'info' && !state.queues.includes(c)) fail();
  if (a === 'queues' && b === 'create') state.queues.push(c);
  if (a === 'secret' && b === 'list') {
    if (!state.worker) {
      process.stderr.write(`Worker "${args[args.indexOf('--name') + 1]}" not found.\n`);
      fail();
    }
    say(JSON.stringify(state.secrets.map((secret) => ({ name: secret }))));
  }
  if (a === 'secret' && b === 'delete') state.secrets = state.secrets.filter((secret) => secret !== c);
  if (a === 'deploy' && after('--secrets-file')) {
    state.worker = true;
    state.secrets = [...new Set([...state.secrets, ...Object.keys(files[given])])];
  }
}
if (name === 'modal' && args[0] === 'deploy') say('Created web endpoint => https://acme--clipkit-engine-start-job.modal.run\nCreated web endpoint => https://acme--clipkit-engine-probe.modal.run\n');
if (name === 'security') {
  state.keychain ??= {};
  if (args[0] === '-i') {
    const [, service, account, value] = /^add-generic-password -U -s (\S+) -a (\S+) -w (\S+)$/m.exec(input);
    state.keychain[`${service}/${account}`] = value;
  } else {
    const found = state.keychain[`${after('-s')}/${after('-a')}`];
    if (found === undefined) process.exit(44);
    say(`${found}\n`);
  }
}
if (name === 'tailscale' && args[0] === 'status') say(JSON.stringify({ Self: { DNSName: 'macmini.fake.ts.net.' }, CertDomains: ['macmini.fake.ts.net'] }));
if (name === 'tailscale' && args[0] === 'serve' && args[1] === 'status') say(existsSync(`${dir}/serve-status.json`) ? readFileSync(`${dir}/serve-status.json`, 'utf8') : '{}');
if (name === 'launchctl' && args[0] === 'print' && !state.loaded) process.exit(113);
if (name === 'launchctl' && args[0] === 'bootstrap') state.loaded = true;
if (name === 'ffmpeg') writeFileSync(args.at(-1), 'a video');
writeFileSync(stateFile, JSON.stringify(state));
