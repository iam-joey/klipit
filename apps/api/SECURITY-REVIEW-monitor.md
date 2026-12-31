# Security review: monitoring (branch p1-monitor), 2027-01-01

Reviewed: `git diff p1-api2...p1-monitor` at 4d15ef3: `apps/api` (scrubbing, Sentry sender, request log, request id, deep
health, watchdog, alert emails, migration 0004), the website's request id and status banner, `docs/monitoring.md`.
Attack tests: `test/review/monitor.test.ts`; all 10 fail until fixed. The other 138 tests and `npm run check` pass. Nothing
was sent to a real service; how Cloudflare itself logs was not tried.

**Merge gate: not passed until M1 is fixed.** No critical or high; 1 medium, 8 low.

## Before merging

- **B1. `main` has moved and three files conflict** (`src/admin.ts`, `src/index.ts`, `.dev.vars.example`). In `admin.ts`
  keep main's `audit(env, "admin_denied")` on a refused secret; in `index.ts` keep its `/internal/admin/:action` route.
  The health check then writes those audit rows too (at most 10 per address in 15 minutes). Run `test/review` after.

## Medium

- **M1. Production would still log every caller's address.** `apps/api/wrangler.toml:10-14` switches Cloudflare's
  invocation logs off, but production is deployed from `deploy/cloudflare/wrangler.api.toml` (on `main`, line 17), which
  has only `[observability] enabled = true`. Its logs would hold each request's URL and headers, the caller's IP among
  them (rule L1; `docs/integrations/monitoring.md:45` says they are off). The template test does not compare this.
  Fix in the merge: the same `[observability.logs]` block in the template, and add it to `golive.test.mjs`. No test here:
  the template is not on this branch.

## Low

- **L1. Scrubbing has three gaps.** (a) `src/scrub.ts:62-70` reads frames from the whole stack, the message included, so a
  line of the message shaped like `at x:1:1` reaches the log and Sentry unscrubbed. Fix: parse only what follows the
  message. (b) `:21` a file name with `(1)`, `[x]` or an apostrophe stays, whole or in part. (c) `:43` the text is cut to
  2,000 characters before secrets are replaced, so half a secret can survive (contrived). Fix: replace secrets first.
  Tests S1a-c.
- **L2. Cron and queue errors are thrown on as they were.** `src/index.ts:132-139` logs a scrubbed line and then rethrows
  the original, which Cloudflare records with its message. Fix: throw a new `Error(info.message)`. Test S2.
- **L3. The 30-second cache does not hold back a burst.** `src/health.ts:72` stores the answer only after the check, so 25
  requests at once make 25 checks, each summing the last day's `job_events` (`spentToday`). Anybody can ask. Fix: keep the
  promise, not the result; better, let the cron work out the status and read one row. Test H1.
- **L4. The detailed answer fails just when it is wanted.** `src/health.ts:68`, `src/admin.ts:37`: the secret's rate limit
  is kept in D1, so with D1 down the founder gets 500. Fix: compare the secret first here, or answer `down` when the limit
  cannot be read. Test H2.
- **L5. One person can turn the site "degraded" and email the founders.** `src/probe.ts:46`, `src/watch.ts:76`: three
  unanswered probes in a row count as an engine fault, even the same video asked three times by one account. If some video
  makes the engine fail or time out, every visitor then sees the banner and `engine_down` goes out hourly. Fix: count only
  failures of different videos by different people. Test W1.
- **L6. A lost answer from Resend can mean an email a minute.** `src/alerts.ts:25`: the key holds the second, so each retry
  is a new email to Resend, also when the earlier one was in fact accepted. Fix: key by the window (name and
  `floor(at / window)`). Test W2.
- **L7. Users' videos can raise the failure alert.** `src/failures.ts:23`: `no_picks` is not in `NOT_OUR_FAULT`, so three
  dull videos in a quiet hour say "many jobs are failing" (at most once an hour). Fix: add it, or ask for several
  accounts. Test W3.
- **L8. A job can be failed just after it spoke** (older than this branch). `src/maintenance.ts:25`, `src/lifecycle.ts`:
  the silent jobs are listed first and failed one by one without looking at `updated_at` again. Credits come out right
  (released once, delivered clips stay paid). Fix: put the time condition in the update. Test W4.

## Checked and found sound

- Request id: made by the Worker (8 random bytes), never taken from the request; the log line is one `JSON.stringify` with
  the route's pattern, not the address, and no body or query. No log or header injection found.
- Website: the id is accepted only as `[\w-]{1,64}` and shown as React text; the banner shows fixed words. No XSS.
- Sentry: off without a DSN; the DSN comes only from settings and is not logged; no address, header, body, user or query
  is sent; the envelope is JSON lines; a 3-second limit and it never throws.
- Public health answer: one word and `ok`. The detail needs the admin secret. The R2 and engine checks send nothing secret.
- Watchdog: runs only from the cron, no route reaches it. Release and charge stay once each under repeats and late events;
  a late event is counted for cost and answered `cancel`. Alert claims are one statement, so runs side by side send once.
- Alert and summary emails: counts, money and our own failure codes; the engine's codes are mapped to a fixed list.
- Migration 0004: a new table and two indexes; the number is free on all branches.
