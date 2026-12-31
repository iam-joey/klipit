#!/usr/bin/env node
// Makes the key pair of the backups. The private key goes into a file (keep it off every server: password manager and
// one offline copy); the public key, printed, goes into BACKUP_AGE_RECIPIENT.   node keygen.mjs [key file]
import { writeFileSync } from 'node:fs';
import { generateIdentity, identityToRecipient } from 'age-encryption';

const file = process.argv[2] ?? 'clipkit-backup.key';
const identity = await generateIdentity();
// `wx`: never over an existing key, or the backups made with it can no longer be read.
writeFileSync(file, `${identity}\n`, { mode: 0o600, flag: 'wx' });
console.log(`private key: ${file}\n\nBACKUP_AGE_RECIPIENT=${await identityToRecipient(identity)}`);
