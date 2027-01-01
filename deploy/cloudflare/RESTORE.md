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

The lock guards against a bug or the files' R2 key, **not** against a stolen Cloudflare login or deploy token: those can
remove the lock and the copies, or put a file under a coming day's name so that that night counts as done (age does not
say who wrote a file). Now and then keep a copy outside Cloudflare.

## Before either

```sh
cd <the repository>
REPO=$PWD
setting() { sed -n "s/^$1=//p" "$REPO/deploy/cloudflare/env/production.env"; }
# The token goes to wrangler alone. Do not `export` it: npm and everything else started from this shell would get it.
wrangler() { CLOUDFLARE_ACCOUNT_ID="$(setting CLOUDFLARE_ACCOUNT_ID)" CLOUDFLARE_API_TOKEN="$(setting CLOUDFLARE_API_TOKEN)" "$REPO/apps/api/node_modules/.bin/wrangler" "$@"; }
R=$HOME/clipkit-restore; mkdir -p -m 700 "$R"                   # outside the checkout: what lands here holds people's data
wrangler secret put ADMISSION_PAUSED --name clipkit-api        # type 1: no new jobs
wrangler secret put POSTING_PAUSED --name clipkit-api          # type 1: nothing queued is posted
```

Note the time, and keep a log of what you run. When all is done, `rm -r "$R"`.

## A. Time Travel (same database)

`T` is the moment to go back to, in Unix seconds (`date -u -j -f "%Y-%m-%d %H:%M" "2027-01-05 14:00" +%s` on a Mac).

1. **Save what a restore would undo** (the restore overwrites the database):
   ```sh
   wrangler d1 execute clipkit --remote --json --command "SELECT action, user_id, at FROM audit WHERE at > T AND action IN ('account_delete', 'admin_disable', 'admin_enable', 'password_reset', 'social_disconnect')" > "$R/since-audit.json"
   wrangler d1 execute clipkit --remote --json --command "SELECT id FROM users WHERE email_ready = 0" > "$R/unsubscribed.json"
   wrangler d1 execute clipkit --remote --json --command "SELECT * FROM credit_ledger WHERE created_at > T" > "$R/since-ledger.json"
   wrangler d1 export clipkit --remote --table checkouts --no-schema --output "$R/checkouts.sql"   # if credits are sold
   ```
2. Look, then restore. The command prints a bookmark of the state before: keep it, it undoes the restore.
   ```sh
   wrangler d1 time-travel info clipkit --timestamp=T
   wrangler d1 time-travel restore clipkit --timestamp=T
   ```
3. **Sign everyone out and hold what was queued, at once.** The restore brought back sessions and emailed links that
   had been ended (sign-out, password reset, disabling), posts that may since have gone up or been cancelled, and jobs that
   may already have been written about:
   ```sh
   wrangler d1 execute clipkit --remote --command "DELETE FROM sessions; DELETE FROM email_tokens"
   wrangler d1 execute clipkit --remote --command "UPDATE social_posts SET state = 'unsure', progress = NULL, lease_until = 0, finished_at = unixepoch(), note = 'Paused: the service was put back from a backup. Look whether it is already there before you post it again.' WHERE state IN ('waiting', 'sending', 'processing')"
   wrangler d1 execute clipkit --remote --command "UPDATE jobs SET told_at = 0 WHERE told_at IS NULL"
   ```
   Each held post shows its owner the note, and goes up only when they say it is not there yet.
4. **End the old passwords.** Who changed a password after T has the old one back, perhaps the one they changed it to be
   rid of. For each `password_reset` id in `since-audit.json`, then ask that person to use "Forgot password":
   ```sh
   for ID in ...; do wrangler d1 execute clipkit --remote --command "UPDATE users SET password_hash = 'none' WHERE id = '$ID'"; done
   ```
5. **Delete again the accounts deleted since T** (the law, and the privacy text, say they are gone). Each deletion left a
   note in the files bucket, which is not restored (`deleted/<id>`): the Worker does nothing for an account that has one,
   and its minute cron deletes it again. Run it now, and again until it says `deleted: 0`:
   ```sh
   node tools/admin/admin.mjs production deletions apply
   ```
   Only if the files bucket was lost too, do it by hand for each `account_delete` id in `since-audit.json`:
   ```sh
   ID=...; for table in social_posts social_uploads social_accounts social_states templates brand_kits broll_clips upload_links edit_steps edits clips jobs uploads email_tokens sessions probe_failures; do
     wrangler d1 execute clipkit --remote --command "DELETE FROM $table WHERE user_id = '$ID'"; done
   # What staff wrote about them, on their credits and on an invite that was theirs alone, came back too.
   wrangler d1 execute clipkit --remote --command "UPDATE credit_ledger SET detail_json = json_remove(detail_json, '\$.reason') WHERE user_id = '$ID' AND json_type(detail_json, '\$.reason') IS NOT NULL"
   wrangler d1 execute clipkit --remote --command "UPDATE invites SET note = NULL WHERE max_uses = 1 AND code = (SELECT invite_code FROM users WHERE id = '$ID')"
   wrangler d1 execute clipkit --remote --command "DELETE FROM users WHERE id = '$ID'"
   ```
   For each `social_disconnect` id, take the connected channels away again (they can be connected anew), and stop the
   emails again for each id in `unsubscribed.json`:
   ```sh
   for ID in ...; do wrangler d1 execute clipkit --remote --command "DELETE FROM social_posts WHERE user_id = '$ID'; DELETE FROM social_accounts WHERE user_id = '$ID'"; done
   for ID in ...; do wrangler d1 execute clipkit --remote --command "UPDATE users SET email_ready = 0 WHERE id = '$ID'"; done
   ```
   Disable again those disabled since T (`node tools/admin/admin.mjs production disable <id> --reason restore`), enable
   those enabled since, and give again the grants and refunds listed in `since-ledger.json`, if they were right.
   **Payments** (`"by":"dodo"` rows) are not given by hand, or they would count twice. Put the checkouts back, then in
   Dodo's dashboard send again every `payment.succeeded`, `refund.succeeded` and `dispute.*` message since T:
   ```sh
   sed 's/^INSERT INTO/INSERT OR IGNORE INTO/' "$R/checkouts.sql" > "$R/checkouts-back.sql"
   wrangler d1 execute clipkit --remote --file "$R/checkouts-back.sql"
   ```
6. Check and resume (below).

## B. From the daily copy (into a new database)

1. Fetch, decrypt and load. `npm ci --ignore-scripts` in `deploy/cloudflare/backup` once.
   ```sh
   wrangler r2 object get clipkit-backups/d1/clipkit-2027-01-05.sql.gz.age --remote --file "$R/copy.sql.gz.age"
   node deploy/cloudflare/backup/decrypt.mjs ~/clipkit-backup.key "$R/copy.sql.gz.age" "$R/restored.sql"
   wrangler d1 create clipkit-restored
   wrangler d1 execute clipkit-restored --remote --file "$R/restored.sql"
   ```
2. Point the product at it: in `deploy/cloudflare/env/production.env` set `D1_NAME=clipkit-restored`, then
   `./deploy/cloudflare/deploy.sh production --apply` (both Workers are deployed with the new database).
3. Everyone is signed out already (the copy holds no sessions or links). **Queued posts and emails:** run the last two
   commands of step 3 of A against `clipkit-restored`. **Deleted accounts:** the notes in the files bucket delete them
   again by themselves (`deletions apply`, step 5 of A). **Old passwords:** if the old database can
   still be read, take step 1 of A from it (`T` is the time of the copy) and do steps 4 and 5 of A against the new one.
   If it cannot, or this follows a break-in, end every password and ask everyone to use "Forgot password":
   ```sh
   wrangler d1 execute clipkit-restored --remote --command "UPDATE users SET password_hash = 'none'"
   ```
   If the files bucket was lost as well, so were its notes: look for deletion requests in mail and repeat them.
4. **Delete `$R`** (addresses and password hashes).
5. Check and resume.

## Check and resume

```sh
wrangler d1 execute clipkit --remote --file deploy/cloudflare/backup/check.sql          # every result empty
wrangler d1 execute clipkit --remote --file deploy/cloudflare/backup/release-holds.sql  # only if a job still holds credits
wrangler secret delete POSTING_PAUSED --name clipkit-api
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
