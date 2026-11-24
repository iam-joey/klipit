import { test } from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdtempSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { root } from './helpers.ts';

const run = (...args: string[]) => spawnSync(process.execPath, [join(root, 'src/cli.ts'), ...args], { encoding: 'utf8' });

test('a failure says where it happened in plain lines, and ends with the one line of JSON the app reads', () => {
  const folder = mkdtempSync(join(tmpdir(), 'captions-cli-'));
  const broken = join(folder, 'broken.json');
  writeFileSync(broken, 'this is not a clip file');
  const { status, stderr } = run('--out', join(folder, 'out'), broken);
  assert.equal(status, 1);
  const lines = stderr.trim().split('\n');
  assert.match(lines[0]!, /^captions failed while reading the clip file broken\.json/);
  const problem = JSON.parse(lines.at(-1)!);
  assert.ok(problem.code && problem.message, 'the last line is the problem');
});
