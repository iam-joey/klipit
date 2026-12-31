# Re-check of the whole-system fixes, 2027-01-01

Checked `p1-sysfix` at 09103bf against `system-review-2027-01-01.md`. Nothing was deployed, no real service was called.

**Result: passed. No critical, high or medium. 3 new low findings.** Their tests (`apps/api/test/review/sysfix.test.ts`,
R1 to R3) fail until they are fixed, so fix them before merging or `main` goes red.

## Run

| Check | Result |
|---|---|
| `apps/api`: `npm test` (before R1 to R3 were added), `npm run check`, `npm run e2e` | 176 passed, clean, passed |
| `apps/web`: vitest, `tsc --noEmit` | 684 passed, clean |
| `deploy/cloudflare` and `tools/admin` tests | 12 and 3 passed |
| `tools/security-tests` against `wrangler dev`, and `--self-test` | all passed |
| `__Host-` cookie over plain http on `localhost` and `127.0.0.1` | Chromium keeps it. WebKit not tried |

## The fixes asked about

| | Verdict |
|---|---|
| H1 | Closed for one or a few accounts. See "Left over" for many |
| M1 | Closed. `claim` is one `UPDATE`, so two admissions cannot both read the same total. A cap can be passed by at most the one job that crosses it |
| M2 | Closed. New then previous token, 401 and 403 wait, API deployed first while a `_PREVIOUS` is set, emptied ones deleted |
| S1 to S5 | Pass |
| Cookie | `Path=/`, `Secure`, `HttpOnly`, `SameSite=Lax`, no `Domain`, also when cleared. Website and API are one host (Worker routes) |
| 65 minutes | Same in `env.ts`, `docs/monitoring.md` and the README; longer than the 60 a step may be silent |
| Jobs waiting at a cap | Left out of the queue alert; at the cap in all, the cost alerts and the queue alert both speak |
| `ALERT_EMAIL` | `deploy.sh --apply` refuses production without it |
| Bad amounts | Negative, NaN and infinite costs are refused per usage line; a job counts at most 20 USD; bad settings fall back to defaults |
| Day boundaries | All caps are rolling 24 hours, so there is no midnight or timezone reset |

## Findings

### R1. Low: a refund lifts a welcome-only account to the 10 USD cap (test R1)
- Where: `apps/api/src/costcap.ts:52` (`userCapSql`); refunds are `grant` rows (`apps/api/src/adminActions.ts:148`).
- Issue: any positive `grant` row counts as "given more", for ever. Giving back one broken clip's charge raises that
  account's daily cost cap tenfold. A grant taken back with a negative one keeps the lift too.
- Fix: leave out rows with `detail_json.refund`; better, ask for `SUM(delta) > 0` over the grants that are not refunds.

### R2. Low: a job the API gave up on stops counting while it may still be spending (test R2)
- Where: `apps/api/src/costcap.ts:17,26-28`, `apps/api/src/lifecycle.ts:12,60`.
- Issue: a cancel reaches the engine only with its next event, and a step may be silent for 60 minutes. After 15 the job's
  expected cost leaves both caps, so more jobs are taken against the same money. What the engine reports later is counted,
  so the caps catch up, after the fact. Bounded by 20 jobs an hour and 50 a day.
- Same kind, not tested: a job failed as `took_too_long` also drops its expected cost, and with no cost event it is not
  one of the 5 unpaid jobs a day either (`apps/api/src/jobs.ts:136`).
- Fix: in `stillToComeSql`, also count cancelled jobs whose `stopping_until` is still set (the engine has not been heard)
  and that ended less than `STUCK_JOB_MINUTES` ago. The running slot can still be freed after 15 minutes.

### R3. Low: one Gmail mailbox can take many welcomes (test R3)
- Where: `apps/api/src/disposable.ts:25` (`mailbox`).
- Issue: `+tag` is removed, dots are not. `a.bc@`, `ab.c@` and `@googlemail.com` all reach one Gmail mailbox and each gets
  100 credits and its own cost cap. The daily total (5,000 credits) is the only limit.
- Fix: for `gmail.com` and `googlemail.com`, drop the dots and use one domain. Do it before launch: the welcome is
  remembered by a hash of this form, so a later change gives old addresses a second one.

The fixes above were tried on a scratch copy of the code and then removed: all 179 API tests passed with them.

## Left over (known trade-offs, for the founder)

- **Many accounts can still close the product for a day.** A welcome-only account costs at most about 1.33 USD a day at
  quoted prices (the 1 USD cap plus the job that crosses it), so about 75 accounts reach 100 USD. 50 can be confirmed a
  day, failed jobs give the credits back, and the same accounts work again the next day. Fewer are needed while M3 (real
  cost far above the quote) is open. Possible fix before open sign-up: a shared daily cap for all welcome-only accounts,
  well under the cap in all.
- **The daily totals can be used up on purpose.** 50 welcomes a day, or 500 emails, and then real people get no credits, or
  no confirmation and reset mail. The founder is alerted; he can raise the settings.
- **A job waiting at its account's cap looks ordinary.** It may wait up to 24 hours with its credits held, while the site
  shows a queue place and a short wait (`apps/api/src/jobs.ts:235-236`).

## Notes

- `apps/web/e2e-phase1/server.ts:64,80` still uses the old cookie name. It is a mock and works, but should say
  `__Host-clipkit_session`. The Rust self-host gateway keeps `clipkit_session`; it is a different server.
- The API's vitest reads `.dev.vars`: with the file the security suite's README asks for, 19 unit tests fail. Move it away
  before `npm test`, or give the test runtime its own values.

## Fixed (2027-01-01)

R1: the tier counts grants that are not refunds, net of what was taken back. R2: a cancelled job counts until the engine
is heard from or `STUCK_JOB_MINUTES`; its running slot is still freed after 15. R3: Gmail dots and `googlemail.com` count
as one mailbox. A job failed as `took_too_long` has been silent that long already and is left as it was.

