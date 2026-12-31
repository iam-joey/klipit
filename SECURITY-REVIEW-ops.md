# Security review: deploy, backups, admin tools and CI (branch p1-ops), 2027-01-01

Reviewed: `git diff main...p1-ops` at 4c6d287, leaving out the engine code, which is lane 1's (see B1). Before the new
tests: API 84 tests and `npm run check`, deploy and admin tool 9, backup check and the local restore drill all passed.
Merged with p1-api2 (192b2f0) in a scratch copy: no conflicts, type check and 116 tests pass. Nothing was sent to a real
service; the pinned action commits and the gitleaks checksum were compared with their public releases.

**Merge gate: not passed.** No critical or high. 1 medium, 8 low. The branch also carries lane 1 without its fixes.

Tests, each failing until fixed: `deploy/cloudflare/test/review.test.mjs` (M1, L3, L5, L8; run with `node --test`, and add
it to the CI's `ops` job) and `apps/api/test/review/ops.test.ts` (L1, L2).

## Re-check, 2027-01-01 (head c7514db; fixes 3932946 and c63ae39, with p1-api2 merged)

**Merge gate: passed for this branch's own work. B1 still stands:** the branch carries lane 1 without its fixes, so it
merges only after lane 1 passes. M1 and L1-L8 are fixed. No new finding that blocks.

Run here: API type check and 119 tests; deploy, review and admin tool 13; backup check and restore drill; the new CI guard
step. All pass, and the review tests were not changed. `apps/` differs from p1-api2 only by the admin work, so the merge
dropped nothing. In a scratch copy, packages installed with `npm ci --ignore-scripts`, then the website built and both
Workers bundled (`wrangler deploy --dry-run`). gitleaks is not installed here, so that step was not run.

- **M1, fixed.** A program starts with a short list of the shell's variables; the Cloudflare token is added for `wrangler`
  only; `npm`, the build and the secret scan get no key; install scripts do not run; settings are not read from the shell.
  What is left, and is written down in `cloudflare-deploy.md`: the build still runs as the person deploying, so a bad Vite
  plugin written for this could read the env file, or change `wrangler` before it runs. Only building somewhere that has no
  settings file closes that.
- **L1, fixed.** No `Bearer`: 404, nothing counted. A web page cannot add that header from another site (the preflight
  allows `content-type` only).
- **L2, fixed.** Audited.
- **L3, fixed.** The key goes to the home folder; `keygen` and `decrypt` refuse a git checkout, also a worktree, a relative
  path or a link into one (tried); the files are ignored and CI fails on a committed one; the env file is set to 0600.
- **L4, fixed.** Sessions and links are deleted, old passwords ended (`'none'` matches no password; "forgot" still works).
  See R1.
- **L5, fixed.** Tried with wrangler 4.177.0 against a local stand-in: codes 10007 and 10090 give "no secrets"; 403 and 500
  stop.
- **L6, fixed.** File only. **L7, fixed.** One `requireAdmin`, always 404, refusals audited. **L8, fixed.**

Notes, not blocking:

- **R1.** `RESTORE.md` signs everyone out before it ends the old passwords (part A, steps 3 and 4), so whoever holds an old
  password and signs in between keeps a session. In part B the product is pointed at the new database before that step.
  Add `DELETE FROM sessions WHERE user_id = '$ID'` to the loop of step 4, and in part B delete sessions after the passwords.
- **R2.** `WEB_DIST` and `CLOUDFLARE_API_BASE` (there for the tests) are still read from the shell: a leftover one would
  publish another folder or send the token to another host. Better to honour them only in the tests.

## Before merging

- **B1. The branch contains lane 1 at 53e9412 (merge 1222d74).** `main` does not have lane 1, and its gate is not passed
  (`p1-ai/SECURITY-REVIEW-lane1.md`, M2). Fix: merge lane 1 once it passes, then this branch on top.

## Medium

### M1. Every package's install and build script is handed the Cloudflare token
- Where: `deploy/cloudflare/lib/run.mjs:10-18` puts `CLOUDFLARE_API_TOKEN` into the environment of every program;
  `:43` (`npm ci`, `npm run build:cloud`) and the `modal` calls get it too.
- What an attacker does: gets one bad version into any of the website's, the API's or the backup's packages. Its install
  script or Vite plugin reads the token during `setup.sh` or `deploy.sh` and can then replace the API Worker, read and
  write the database and the files, and change DNS. That is the whole product.
- Fix: give the token and account id to `wrangler` and the API calls only; take `CLOUDFLARE_*` out of what `npm` and
  `modal` inherit.

## Low

- **L1. Requests without a secret lock the founder out.** `apps/api/src/adminActions.ts:31-34` counts them. `/internal/` has
  no same-site check, so any web page the founder opens can send five from his address, again every 15 minutes. Fix: no
  `Bearer`, then 404 and nothing counted.
- **L2. Listing invite codes is not audited.** `adminActions.ts:89-92`; the README says every action is, and these codes
  open sign-up. Fix: `audit(env, "admin_invites", null)`.
- **L3. Secrets can end up in git or be readable by others.** `node backup/keygen.mjs` (as `env.example` and `RESTORE.md`
  write it) puts the private backup key into the checkout; the restore steps leave `restored.sql` (addresses, password
  hashes) in the repository's root; none is ignored. A copied `env.example` with every secret stays mode 0644, as only
  `save()` sets 0600. Fix: ignore `*.key`, `*.sql.gz.age`, `restored.sql`, `since-*.json`; default the key to the home
  folder; `chmod 600` the env file when it is read.
- **L4. A Time Travel restore brings back ended sessions and old passwords.** `RESTORE.md`, part A: sessions deleted after T
  (sign-out, password reset, disable) work again, and a password changed after T is the old one. Fix: in step 3 delete all
  rows of `sessions` and `email_tokens`, and for each `password_reset` since T set the password hash to `'!'` and ask the
  person to use "forgot".
- **L5. One failed `wrangler secret list` can replace the permanent secrets.** `lib/run.mjs:74-77` answers "none" for any
  failure. `setup.sh` on an env file without the generated values then makes new ones, and `deploy.sh` puts them over the
  old: `SIGNUP_HASH_SECRET` must never change (welcome credits are remembered by it). Fix: only "no such Worker" means
  none; anything else stops.
- **L6. The shell's variables win over the environment's file.** `lib/config.mjs:94`. After `RESTORE.md`'s `export`, or with
  `DOMAIN`, `D1_NAME` or a developer's `GROQ_API_KEY` exported, a staging deploy can use production's values, or the
  wrong key goes live. `tools/admin` refuses this on purpose; the deploy should too (file only, or say which keys came
  from the shell and stop without a flag).
- **L7. The two admin doors behave differently** (`adminActions.ts:26-40`, p1-api2's `admin.ts`). Wrong secret: 401, then 429,
  against 404 (so this route shows it exists). Limit 5 against 10, on one shared counter. The address list is looked at
  before the secret here, after it there, so a stolen secret tried from elsewhere leaves no trace here. Fix: one shared
  `requireAdmin` doing what `admin.ts` does, plus the audit row.
- **L8. `admin user` fails on every normal account.** `tools/admin/admin.mjs:94` reads `.reason` of `detail_json`, which is
  null on welcome and charge rows. Not an attack, but it is the tool for an incident. Fix: `?.reason`.

## Checked and found right

- **CI:** `pull_request` only (no `pull_request_target`), `contents: read`, no secrets, no credentials kept, actions pinned
  to the commits of the tags named, gitleaks checked against its release's checksum, only `main` writes the cache.
- **Scripts:** dry run unless `--apply`; programs are started with argument lists (no shell), `"$@"` quoted; secrets go by
  standard input or a 0600 file that is removed, never on a command line or in the output; templates refuse quotes and new
  lines. The documented token scopes are what the scripts need. The engine's secret names match lane 2's.
- **R2:** one CORS origin (`https://DOMAIN`), only the methods and header used; backups in their own private bucket.
- **Backups:** age (X25519, a new file key each time, ChaCha20-Poly1305 in authenticated chunks, so changes and cut-off
  files are caught); only the public key is in Cloudflare; sessions and links are left out; the drill passed here.
- **Admin actions:** off without a 32-character secret, constant-time compare, address list and rate limit, no SQL built
  from input, no way to more rights, grant capped and made once per reference, refund capped inside one statement, balance
  never below zero.

## Notes (no change needed to merge)

- **I1.** The bucket lock protects against a bug or the files key, not against a stolen Cloudflare login or deploy token:
  those can remove the lock and the copies. They can also put a file under a coming day's name, which makes that night's
  backup count as done, and age does not say who wrote a copy. Say so in `RESTORE.md:14-15`, and now and then keep a copy
  outside Cloudflare.
- **I2.** A grant is capped per call, not per day: whoever has the admin secret can grant any amount to himself. Real money
  is still held by `DAILY_COST_CAP_USD`.
- **I3.** By hand, outside the repository: branch protection with these checks required, an expiry on the Cloudflare token.
