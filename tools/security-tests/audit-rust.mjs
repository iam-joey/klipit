#!/usr/bin/env node
// Checks a Cargo.lock against RustSec's advisories without cargo-audit and without sending anything anywhere.
//   git clone --depth 1 https://github.com/rustsec/advisory-db.git /some/folder/advisory-db
//   node tools/security-tests/audit-rust.mjs /some/folder/advisory-db [Cargo.lock]
// Says for each hit which of this workspace's crates pull it in. Exit code 1 when a vulnerability (not just a notice) is found.
import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';

const [database, lockfile = 'Cargo.lock'] = process.argv.slice(2);
if (!database) throw new Error('give the folder of a clone of rustsec/advisory-db');

const version = (text) => {
  const [core, pre = ''] = text.split('+')[0].split(/-(.*)/s);
  const parts = core.split('.').map(Number);
  return { parts: [parts[0] || 0, parts[1] || 0, parts[2] || 0], given: parts.length, pre };
};
function compare(a, b) {
  for (let i = 0; i < 3; i++) if (a.parts[i] !== b.parts[i]) return a.parts[i] - b.parts[i];
  if (a.pre === b.pre) return 0;
  if (!a.pre) return 1;
  if (!b.pre) return -1;
  return a.pre.localeCompare(b.pre, undefined, { numeric: true });
}
/** One requirement such as ">= 1.2.3, < 2" or "^0.9". */
function satisfies(have, requirement) {
  return requirement.split(',').every((one) => {
    const [, op = '^', text] = /^\s*(>=|<=|>|<|=|\^|~)?\s*([0-9][^\s]*)\s*$/.exec(one) ?? [];
    if (!text) throw new Error(`cannot read the requirement ${requirement}`);
    const want = version(text);
    const order = compare(have, want);
    if (op === '>=') return order >= 0;
    if (op === '<=') return order <= 0;
    if (op === '>') return order > 0;
    if (op === '<') return order < 0;
    if (op === '=') return want.parts.slice(0, want.given).every((part, i) => part === have.parts[i]);
    if (order < 0) return false;
    const fixed = op === '~' ? Math.min(2, want.given) : want.parts[0] ? 1 : want.parts[1] ? 2 : 3;
    return want.parts.slice(0, fixed).every((part, i) => part === have.parts[i]);
  });
}

const list = (text, name) => {
  const found = new RegExp(`^${name}\\s*=\\s*\\[([^\\]]*)\\]`, 'm').exec(text);
  return found ? [...found[1].matchAll(/"([^"]*)"/g)].map((match) => match[1]) : [];
};
const field = (text, name) => new RegExp(`^${name}\\s*=\\s*"([^"]*)"`, 'm').exec(text)?.[1];

// ---- the lock file ----
const packages = readFileSync(lockfile, 'utf8')
  .split('[[package]]')
  .slice(1)
  .map((block) => ({ name: field(block, 'name'), version: field(block, 'version'), source: field(block, 'source'), needs: list(block, 'dependencies').map((line) => line.split(' ')) }));
const parents = new Map();
for (const parent of packages) {
  for (const [name, wanted] of parent.needs) {
    const child = packages.find((one) => one.name === name && (!wanted || one.version === wanted));
    if (child) parents.set(child, [...(parents.get(child) ?? []), parent]);
  }
}
/** The workspace's own crates that end up with this package in them. */
function users(start) {
  const seen = new Set([start]);
  const roots = new Set();
  const queue = [start];
  while (queue.length) {
    const one = queue.shift();
    if (!one.source) roots.add(one.name);
    for (const parent of parents.get(one) ?? []) if (!seen.has(parent)) (seen.add(parent), queue.push(parent));
  }
  return [...roots];
}

// ---- the advisories ----
const hits = [];
for (const item of packages.filter((one) => one.source?.startsWith('registry+'))) {
  const folder = join(database, 'crates', item.name);
  if (!existsSync(folder)) continue;
  for (const file of readdirSync(folder)) {
    const text = readFileSync(join(folder, file), 'utf8');
    if (field(text, 'withdrawn') || /^withdrawn\s*=/m.test(text)) continue;
    const have = version(item.version);
    if ([...list(text, 'patched'), ...list(text, 'unaffected')].some((requirement) => satisfies(have, requirement))) continue;
    hits.push({
      id: field(text, 'id'),
      package: `${item.name} ${item.version}`,
      kind: field(text, 'informational') ?? 'VULNERABILITY',
      title: /^# (.*)$/m.exec(text)?.[1] ?? '',
      cvss: field(text, 'cvss') ?? '',
      fixed: list(text, 'patched').join(' or ') || 'none',
      usedBy: users(item).join(', '),
    });
  }
}
console.log(`${packages.length} packages in ${lockfile}; ${hits.length} advisories apply`);
for (const hit of hits.sort((a, b) => a.kind.localeCompare(b.kind))) console.log(`\n${hit.kind}  ${hit.id}  ${hit.package}\n  ${hit.title}\n  fixed in: ${hit.fixed}${hit.cvss ? `\n  cvss: ${hit.cvss}` : ''}\n  used by: ${hit.usedBy}`);
process.exit(hits.some((hit) => hit.kind === 'VULNERABILITY') ? 1 : 0);
