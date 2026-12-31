# Restoring Clipkit Cloud's database

D1 holds accounts, jobs and the credit ledger. Two ways back:

| | Time Travel | The daily copy |
|---|---|---|
| Use it when | a bad migration, a bug or a mistake wrote wrong data | the database was deleted, or the account was broken into |
| Goes back to | any minute of the last 30 days | one a day (21:17 UTC), 30 days |
| Loses | what was written after that minute | what was written after that night, and everyone is signed out |

Uploads and clips in R2 are **not** backed up (short-lived copies of the person's own videos).

The daily copy is made by the `clipkit-backup` Worker: SQL, gzipped, encrypted with age to `BACKUP_AGE_RECIPIENT`, at
`clipkit-backups/d1/clipkit-YYYY-MM-DD.sql.gz.age` (staging: `clipkit-backups-staging`). It cannot be deleted or
overwritten for 29 days. **Without the private key (`node backup/keygen.mjs`) the copies are useless: keep it in the
password manager and one offline place.** Rows of sessions, one-time links and rate limits are left out.

## Before either

```sh
cd <the repository>
export CLOUDFLARE_ACCOUNT_ID=... CLOUDFLARE_API_TOKEN=...      # as in deploy/cloudflare/env/production.env
alias wrangler=$PWD/apps/api/node_modules/.bin/wrangler
wrangler secret put ADMISSION_PAUSED --name clipkit-api        # type 1: no new jobs
```

Note the time, and keep a log of what you run.

## A. Time Travel (same database)

`T` is the moment to go back to, in Unix seconds (`date -u -j -f "%Y-%m-%d %H:%M" "2027-01-05 14:00" +%s` on a Mac).

1. **Save what a restore would undo** (the restore overwrites the database):
   ```sh
   wrangler d1 execute clipkit --remote --json --command "SELECT action, user_id, at FROM audit WHERE at > T AND action IN ('account_delete', 'admin_disable', 'password_reset')" > since-audit.json
   wrangler d1 execute clipkit --remote --json --command "SELECT * FROM credit_ledger WHERE created_at > T" > since-ledger.json
   ```
2. Look, then restore. The command prints a bookmark of the state before: keep it, it undoes the restore.
   ```sh
   wrangler d1 time-travel info clipkit --timestamp=T
   wrangler d1 time-travel restore clipkit --timestamp=T
   ```
3. **Delete again the accounts deleted since T** (the law, and the privacy text, say they are gone). For each
   `account_delete` id in `since-audit.json`:
   ```sh
   ID=...; for table in clips jobs uploads email_tokens sessions; do
     wrangler d1 execute clipkit --remote --command "DELETE FROM $table WHERE user_id = '$ID'"; done
   wrangler d1 execute clipkit --remote --command "DELETE FROM users WHERE id = '$ID'"
   ```
   Disable again those disabled since T (`node tools/admin/admin.mjs production disable <id> --reason restore`), and give again the
   grants and refunds listed in `since-ledger.json`, if they were right.
4. Check and resume (below).

## B. From the daily copy (into a new database)

1. Fetch, decrypt and load. `npm ci` in `deploy/cloudflare/backup` once.
   ```sh
   wrangler r2 object get clipkit-backups/d1/clipkit-2027-01-05.sql.gz.age --remote --file copy.sql.gz.age
   node deploy/cloudflare/backup/decrypt.mjs ~/clipkit-backup.key copy.sql.gz.age restored.sql
   wrangler d1 create clipkit-restored
   wrangler d1 execute clipkit-restored --remote --file restored.sql
   ```
2. Point the product at it: in `deploy/cloudflare/env/production.env` set `D1_NAME=clipkit-restored`, then
   `./deploy/cloudflare/deploy.sh production --apply` (both Workers are deployed with the new database).
3. If the old database can still be read, do step 3 of A against the new one for what happened after the copy.
   If it cannot, the deletions made after the copy are lost with it: look for the requests in mail and repeat them.
4. **Delete `restored.sql` and `copy.sql.gz.age`** (addresses and password hashes).
5. Check and resume.

## Check and resume

```sh
wrangler d1 execute clipkit --remote --file deploy/cloudflare/backup/check.sql          # every result empty
wrangler d1 execute clipkit --remote --file deploy/cloudflare/backup/release-holds.sql  # only if a job still holds credits
wrangler secret delete ADMISSION_PAUSED --name clipkit-api
```

(Use the new name after B.) Jobs that were running are failed by the minute cron after 30 minutes of silence, and their
holds given back. Sign in once, and look at a balance and a job.

## The drill

`node deploy/cloudflare/backup/drill.mjs` does B on this computer (local D1 and R2, no account): fills a database with
awkward data, runs the backup Worker's cron, decrypts, loads into an empty database, compares every row, index and
trigger, and runs the checks. CI runs it. **Last run: 2027-01-01, passed (about 10 MB, restored in 3 s).**

On the real account, once before launch and every six months, on staging: restore with Time Travel, and load last night's
copy into a new database (B up to the check). Time both and write them here. A backup not restored is not a backup.
