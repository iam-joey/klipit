#!/usr/bin/env node
// Opens a backup:   node decrypt.mjs <key file> <backup.sql.gz.age> <out.sql>      (out.sql outside any git checkout)
import { createReadStream, createWriteStream, readFileSync } from 'node:fs';
import { Readable, Writable } from 'node:stream';
import { Decrypter } from 'age-encryption';
import { outsideGit } from './outside-git.mjs';

const [keyFile, input, output] = process.argv.slice(2);
if (!output) throw new Error('give the key file, the backup and the .sql file to write');
outsideGit(output);
const decrypter = new Decrypter();
decrypter.addIdentity(readFileSync(keyFile, 'utf8').split('\n').find((line) => line.startsWith('AGE-SECRET-KEY-')));
const opened = await decrypter.decrypt(Readable.toWeb(createReadStream(input)));
// The dump holds addresses and password hashes: only its owner may read it, and delete it after the restore.
await opened.pipeThrough(new DecompressionStream('gzip')).pipeTo(Writable.toWeb(createWriteStream(output, { mode: 0o600 })));
console.log(`written: ${output}`);
