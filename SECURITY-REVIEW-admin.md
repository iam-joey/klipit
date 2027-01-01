# Security review: the admin page (`p1-adminweb`, `10055fa` against `main`)

**Now PASS at `484a043` (re-check at the end).** At `10055fa`: FAIL, 1 medium, 4 low. API 455 and web 895 passed, both type checks clean (before the added test).

## M1 (medium). Credits can be created with any session, up to 30 days old

`requireAdminAccount` (`apps/api/src/adminWeb.ts`) asks only for a signed-in session. A grant on a session 29 days old
passes, with no password, second factor or daily total (six grants of 100,000 in a row all pass), and this way in skips
the tool's `ADMIN_SECRET` and `ADMIN_ALLOWED_IPS`. Deleting an account already asks for the password or a session under
10 minutes old. A taken session (shared or infected machine) is enough to mint credits; spend is then held only by the
daily cost caps. Failing test: `apps/api/test/adminweb.test.ts`, "is refused on a session that is days old".
Fix: for `grant` and `unpaid` (and best `lookup`) require a recent sign-in or the password again.

## Low

- **L1. No total on grants.** The limit is per call. Fix: a daily total for web grants, and a mail to `ALERT_EMAIL`.
- **L2. The audit log.** `audit` rows can be updated and deleted (no triggers as the ledger has; no route of this page
  does it), and a lookup does not record which admin looked. Grants and resets do record the admin, in the ledger.
- **L3. Same `ref` sent at once** moves the money once, but the others answer 500 `unexpected`, not `already`.
- **L4. `golive.mjs` cannot empty the list.** With `ADMIN_EMAILS` empty it takes the remembered value
  (`process.env[name] || state[name]`) and never deletes the secret. `deploy.mjs` does. Fix: treat a set, empty value as
  empty and delete the secret.

## Checked and fine

- All four routes check the account on the server before reading the body. Signed out, another account, unconfirmed,
  disabled, a made-up cookie, the admin secret alone: the same 404 as an unknown address (status, headers, body).
- `ADMIN_EMAILS`: case and spaces ignored; empty, blanks, commas alone, partial, longer, quoted, `;`-joined and wildcard
  entries match nobody.
- CSRF: another origin and no origin get 403, a plain form 415; GET changes nothing. `__Host-`, `HttpOnly`, `Lax` cookie.
- `FRONT_SECRET` covers `/api/admin/*`.
- Grants: whole numbers of at most 100,000 either way; text, fractions and huge values refused; never below zero; `ref`
  is required and unique. The web keeps one `ref` across retries of the same grant.
- Lists mask addresses; no password hash, token, upload key or link in any answer; `no-store`. Reasons are scrubbed.
- Only an admin can reach the lookup, so its timing tells others nothing. Text is shown as React text.
- The admin tool's own routes are unchanged and cannot be made to record an account.

## Re-check, `484a043`: PASS (1 low)

API 461, web 896 and test-server 10 passed, both type checks clean. The M1 test is unchanged and passes.

- **M1 fixed.** Lookup, grant and reset need a session of the last 15 minutes (403 `password_needed`, the page asks for
  the password). A 3-day session is refused by age alone, also where the admin list is older than it. A session begun
  before `ADMIN_EMAILS` last changed gets nothing, the overview included; others still get the same 404.
- **L1 fixed.** 20,000 added credits in 24 hours over all web admins, counted inside the insert: eight grants at once
  pass one. Taking back makes no room. Each addition is mailed to `ALERT_EMAIL`, ids and amounts only.
- **L2 fixed.** `audit.by_account` names the admin, lookups included. No row can be updated or replaced and no admin row
  deleted; failed sign-ins are still cleared.
- **L3 fixed.** The same `ref` sent at once: every answer 200, one row.
- **L4 fixed.** `ADMIN_EMAILS=` is remembered as empty by `golive.mjs` and the secret is deleted.
- **Migration.** `0018_admin.sql` applies once locally (a second run has nothing to do). `0017` is on another branch and
  does not touch these tables. Both deploy scripts migrate before the Worker, which every sign-in now needs.

### Low. The password box has no bot check

After three failed sign-ins for the admin's address (anyone can cause them), `signin` wants Turnstile, which the box
does not send. The admin then signs in on the sign-in page instead.
