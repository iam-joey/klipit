#!/usr/bin/env node
// Looks for keys that should never be in the repository or in the website's build (S1, W6).
//   node scan-secrets.mjs                 the files git tracks
//   node scan-secrets.mjs <folder> ...    every file under these folders (e.g. apps/web/dist)
import { execFileSync } from 'node:child_process';
import { readdirSync, readFileSync, statSync } from 'node:fs';
import { join } from 'node:path';

const PATTERNS = {
  'private key': /-----BEGIN (?:RSA |EC |OPENSSH |ENCRYPTED )?PRIVATE KEY-----\s*[A-Za-z0-9+/=]{40}/,
  'Anthropic key': /sk-ant-[a-zA-Z0-9]{2,}-[A-Za-z0-9_-]{40,}/,
  'OpenRouter key': /sk-or-v1-[a-f0-9]{40,}/,
  'OpenAI key': /sk-(?:proj-)?[A-Za-z0-9_-]{40,}/,
  'Groq key': /gsk_[A-Za-z0-9]{40,}/,
  'Google key': /AIza[A-Za-z0-9_-]{35}/,
  'AWS access key': /\bAKIA[A-Z0-9]{16}\b/,
  'GitHub token': /\bgh[pousr]_[A-Za-z0-9]{36,}\b|github_pat_[A-Za-z0-9_]{60,}/,
  'webhook secret': /\bwhsec_[A-Za-z0-9+/=]{24,}/,
  'Modal token': /\ba[ks]-[A-Za-z0-9]{22}\b/,
  'Slack token': /xox[baprs]-[A-Za-z0-9-]{20,}/,
  'secret written into a config': /(?:SECRET|TOKEN|API_KEY|SECRET_ACCESS_KEY)\s*=\s*["']?[A-Za-z0-9+/_-]{32,}["']?\s*$/m,
};

function walk(path) {
  if (!statSync(path).isDirectory()) return [path];
  return readdirSync(path).flatMap((name) => (name === 'node_modules' || name === '.git' ? [] : walk(join(path, name))));
}

const folders = process.argv.slice(2);
const root = execFileSync('git', ['rev-parse', '--show-toplevel'], { encoding: 'utf8' }).trim();
const files = folders.length
  ? folders.flatMap(walk)
  : execFileSync('git', ['ls-files', '-z'], { cwd: root, encoding: 'utf8' }).split('\0').filter(Boolean).map((name) => join(root, name));

let found = 0;
for (const file of files) {
  let text;
  try {
    if (statSync(file).size > 5 * 1024 * 1024) continue;
    text = readFileSync(file, 'latin1');
  } catch {
    continue;
  }
  for (const [what, pattern] of Object.entries(PATTERNS)) {
    const match = pattern.exec(text);
    // Made-up values say so, or (in the redaction tests) spell out the alphabet; a real key does neither.
    if (!match || /abcdefghijklmnop|made-up/i.test(match[0])) continue;
    found += 1;
    const line = text.slice(0, match.index).split('\n').length;
    console.log(`${file}:${line}: looks like a ${what}`);
  }
}
console.log(found ? `${found} possible secret(s) in ${files.length} files` : `no secrets found in ${files.length} files`);
process.exit(found ? 1 : 0);
