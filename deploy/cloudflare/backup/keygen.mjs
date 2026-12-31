#!/usr/bin/env node
// Makes the key pair of the backups. The private key goes into a file (keep it off every server: password manager and
// one offline copy); the public key, printed, goes into BACKUP_AGE_RECIPIENT.   node keygen.mjs [key file]
// Without a name: ~/clipkit-backup.key. Never inside a git checkout.
import { writeFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { join } from 'node:path';
import { generateIdentity, identityToRecipient } from 'age-encryption';
import { outsideGit } from './outside-git.mjs';

const file = outsideGit(process.argv[2] ?? join(homedir(), 'clipkit-backup.key'));
const identity = await generateIdentity();
// `wx`: never over an existing key, or the backups made with it can no longer be read.
writeFileSync(file, `${identity}\n`, { mode: 0o600, flag: 'wx' });
console.log(`private key: ${file}\n\nBACKUP_AGE_RECIPIENT=${await identityToRecipient(identity)}`);
