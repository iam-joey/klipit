# Whole-system security review, round 2, 2027-01-01

Reviewed `main` at d8f79a6 (API, website legal pages, deploy tools, and the engine where the API meets it). Branch
`p2-engine` is not merged and was only compared at that boundary. Nothing was deployed and no real service was called.
Everything about a live account (Dodo's retries, proxy bills, provider settings) is **not verified**.

Tests, all failing today: `apps/api/test/review/system2.test.ts` (M1, M2) and
`deploy/cloudflare/test/system2.test.mjs` (M3).

**Result: no critical, no high. 4 medium, 4 low.** With today's defaults M4 and the video half of M1 are reachable;
the rest need a setting that is off. Fix before: M1 before strangers are charged, M2 before `PAYMENTS_ENABLED`, M3 before
a paid proxy, L1 and L2 before the editor flags.

## Medium

### M1. A person can be charged many times the price shown
- Where: `apps/api/src/lifecycle.ts:56-74` (`chargeStatements`: `MIN(owed, held + free)`), `pricing.ts` `aiEditPrice`.
- What happens: an AI edit is quoted at 6 credits. At the cost the design allows one ($0.17) it takes 51 from the free
  balance (test). A video job has the same path: the hold is an estimate, the engine may spend up to
  `CLIPKIT_JOB_MAX_USD` ($3 of AI, 900 credits, plus machines). `GO-LIVE-CHECKLIST.md` step 13 says a charge above the
  quote stops the launch; nothing enforces or reports it.
- Fix: charge at most the job's hold (`MIN(owed, held)`), take the rest out of the margin, and alert when it happens.
  If charging above the quote is wanted instead, say so on the page and in the Terms. Founder's choice (round 1, M3).

### M2. When a payment cannot be turned into credits, nobody is told
- Where: `apps/api/src/payments.ts` `dodoWebhook`, `askDodo`; `watch.ts` has no payment check.
- What happens: a wrong or expired `DODO_API_KEY`, a webhook secret changed on one side, or Dodo's read API failing:
  every message gets 401 or 503. Both are `Problem`s, so nothing goes to Sentry, no notice is stored, health stays
  `ok`. Buyers pay and get nothing; after Dodo stops retrying, the same is true of refunds and disputes (credits are
  never taken back). The first sign is a complaint. (Two tests.)
- Fix: raise an alert when a signed message cannot be synced, and (at most hourly, anyone can send junk) when
  signatures are refused. Better still, the cron asks Dodo about checkouts older than an hour with no payment.

### M3. The proxy's price and on/off switch are not tied between API and engine
- Where: `deploy/cloudflare/lib/config.mjs` `check`, `lib/deploy.mjs:56-61`, `GO-LIVE-CHECKLIST.md` step 6,
  `docs/integrations/youtube-fetch.md:124`.
- What happens: (a) the checklist says to set `MODAL_PROXY_SECRET` and never mentions `YOUTUBE_PROXY=true`. Followed
  as written, links are quoted and held without the proxy while the engine reports it and `PROXY_COST_TO_USER=on`
  charges it, above the quote. (b) `PROXY_USD_PER_GB` changes only the API's quote. The engine reads
  `CLIPKIT_PROXY_USD_PER_GB` in `run_job`; the doc says to add it to `clipkit-api` by hand, and every `deploy.sh`
  replaces that secret (`--force`) without it, so charges and cost caps go back to $4 a GB.
- Fix: `check` refuses `MODAL_PROXY_SECRET` without `YOUTUBE_PROXY=true` (and the reverse); `deployEngine` puts
  `CLIPKIT_PROXY_USD_PER_GB` into `clipkit-api`; add the flag to the checklist step.

### M4. Work that is never charged renews every day
- Where: `apps/api/src/jobs.ts` `UNPAID_SQL` (24 hours), `costcap.ts` `userCapSql`.
- Attack: cancel each job before its first clip. The hold comes back, so no credit is ever used. 5 videos or renders
  and 10 AI edits a day, up to the account's cap: **$1 a day for ever from one free account** (about $30 a month), and
  **$10 a day from an account that once bought the $5 pack**. About 100 free or 12 paying accounts keep the $100 daily
  cap full, which closes the product to everyone each day. Free accounts accumulate (welcome credits never expire).
  Sign-up is invite-only by default, which is what bounds this now.
- Fix (founder): a ceiling on uncharged cost per account over 30 days (for example $2 for a free one, a part of what
  was paid for a paying one), after which holds are not given back on cancel, or jobs are refused. Keep
  `SIGNUPS=invite` until then. Set the providers' spend limits.

## Low

| | What | Where | Fix |
|---|---|---|---|
| L1 | `main`'s engine knows no `edit` or `ai_edit` job and drops `kind`: with `EDIT_RENDERS` or `AI_EDIT_ENABLED` on, it runs the source as a new video on that job's hold (a longer source is refused early; read, not run). No previews either. The settings check only asks for `true` or `false`. | `deploy/modal/orchestrator.py`, `config.mjs` | merge `p2-engine`, deploy the engine (not `--skip-modal`), then switch on. A checklist step for each flag. |
| L2 | The legal pages predate the editor. AI instructions go to OpenRouter and its providers and stay in `jobs.source_json` until the account is deleted (the 30-day purge does not remove them). A failed AI edit is charged, while the Terms say charges are for delivered clips. | `Privacy.tsx`, `Terms.tsx`, `maintenance.ts` "old results" | say both; or remove `$.ai.instruction` at purge |
| L3 | Probes and uploads need no credits: an account with 0 gets 100 probes a day (counted in the cap in all, not the account's) and 20 GiB kept for 7 days. No total for storage and no alert on it. Matters with `SIGNUPS=open`. | `jobs.ts` `readRequest`, `probe.ts`, `uploads.ts` | ask for a positive balance first; alert on total pending and kept bytes |
| L4 | After a refund or dispute, jobs already queued still start and use the disputed credits (`admit` does not look at what is owed). A second partial refund of one payment sends no new notice. The incident plan has no row for `DODO_API_KEY`. | `admission.ts` `claim`, `payments.ts` `tell`, `incident-plan.md` | skip or cancel queued jobs of an account that owes; put the refunded sum in the notice's name; add the row |

## Checked and holding

- **Flags:** `PAYMENTS_ENABLED`, `EDITOR_ENABLED`, `EDIT_RENDERS`, `AI_EDIT_ENABLED` and `YOUTUBE_PROXY` are off unless
  exactly `true`, in code, both Worker templates and the deploy defaults. Production refuses to sell against Dodo's
  test address; staging refuses to sell with open sign-up. `TEST_HOOKS`, `MAIL_MODE` and test override URLs are not in
  the production template.
- **Money:** a hold, job and ledger row are one transaction; a clip and the end are charged once; the balance never goes
  below zero; the ledger refuses delete and replace; failed and cancelled jobs release the hold; payments are read back
  from Dodo, matched to our checkout and price, and repeats or late messages change nothing.
- **Auth and CSRF:** every new route that changes something under `/api/` needs our `Origin` and a session; edit, AI and
  media routes go through `own()` (signed in, editor on, own edit, job not purged); checkout and export need a session;
  the webhook and events are signed over raw bytes. No new `GET` changes anything beyond rate counters.
- **Deletion and export:** every table with a `user_id` is in `deletion.ts` except the books (ledger, checkouts,
  payments, audit), which are meant to stay. Edits, steps and suggestions go with the account and the 30-day purge;
  previews, `edit.json` and `patch.json` are under `u/<id>/j/`. Export lacks payment disputes and the text of past edit
  steps (minor).
- **Alerts:** stuck jobs, failure rate (AI edits and renders included), queue, cost cap, mail, welcome credits, engine,
  database size. Missing: payments (M2), charge above quote (M1), storage (L3). The API's Sentry key is set by hand
  (checklist step 12); without it a failing cron step is only in the log.

## Secrets added since round 1

| Secret | Kept in | Who can read it | To change it |
|---|---|---|---|
| `DODO_API_KEY` | env file, Worker | Worker | new key in Dodo, `setup.sh --apply` |
| `DODO_WEBHOOK_SECRET` | env file, Worker | Worker | roll in Dodo, `wrangler secret put`; no previous value, so messages wait for Dodo's retry |

## What deletion leaves, added since round 1

| Where | What stays | How long |
|---|---|---|
| D1 | paid checkouts and payments (ids, amounts, user id), disputes, founder notices (payment ids); unpaid checkouts | for ever; 30 days |
| D1, while the account lives | the AI instruction on its job row (L2) | until the account is deleted |
| Dodo | the buyer's email and purchase | Dodo's retention |
| OpenRouter and its model providers | instruction and the clip's words | per the ZDR setting (not verified) |

## What an attacker can make us pay per day

| Who | At most, each | Stopped by |
|---|---|---|
| Free account (100 credits) | about $1; worst case about $7 if two running jobs each hit the engine's $3 ceiling | account cap, 5 unpaid videos, 10 unpaid AI edits |
| Account that bought once | about $10 (more in the same worst case) | the same |
| Account with 0 credits | $0.20 of probes, 20 GiB of storage (about $0.07 a week) | 100 probes, 20 uploads |
| All together | $100 plus what running jobs overrun their estimate (about $3,000 a month) | `DAILY_COST_CAP_USD`, provider limits |
| Sign-ups | 50 new accounts a day with credits, 500 mails | invite code (default), 5 an hour an address, daily totals |
| Database (editor on) | 50 MB an account, so about 200 full accounts fill 10 GB | alerts at 60% and 80% |

The dollar figures come from the code's limits and `pricing.ts` estimates; none was measured against a provider's bill.

## After the fixes (2027-01-01, branch `p2-sysreview`)

All four medium and four low are fixed; the findings above are as they were found.

- **M1:** every charge is at most the job's hold, never from the free balance. The AI edit hold went from 6 to 8 credits.
  `charge_overrun` tells the founder when the last day's cost passes the quotes by 10%.
- **M2:** alerts for signed messages that fail, repeated refused signatures, and checkouts with no webhook at all.
- **M3:** the settings check wants the proxy secret and flag together; `start_job` carries `proxy: {on, usdPerGb}`; an
  engine told `off` uses and bills none. An engine deployed before this change ignores the field.
- **M4:** uncharged cost of failed and cancelled jobs is counted without renewal (our own faults aside); since L5, from
  the last purchase or reset.
- **Lows:** the check refuses a flag the engine cannot serve; legal pages say what the AI gets, and the instruction is
  removed with the old files; no credits, no link look or upload, and a storage alert; a refund cancels what waits, is
  told of each time, and the incident plan has the `DODO_API_KEY` row.

What an attacker can make us pay now (from the code's limits, not measured):

| Who | Cancelled work, in all between purchases (not per day) | Each day besides |
|---|---|---|
| Free account | about $1, plus what the job that reaches it overruns its estimate | $0 |
| Account that bought the $5 pack | $1.50, plus the jobs already started or in line when it is reached (at most 7, within the $10 daily cap) | $0 |
| Paid work that costs over its quote | bounded by the account's daily cap ($10) and the cap in all ($100) | alert at 10% |

So the cap in all can no longer be kept full by cancelling: it takes new accounts, which the invite code (or the 50 a
day sign-up total) bounds.

## Re-check of the fixes (2027-01-01, `bee6d3b`)

**Verdict: pass, one new low.** No high or medium.

| Fix | Result |
|---|---|
| M1 charges capped at the hold | Holds. Clips arriving at once, a cancel racing the end and costs far over the quote take no more than the price shown. |
| M2 webhook alerts | Holds. |
| M3 proxy switch and price sent with each job | Holds, also for edit and AI edit jobs once merged with `main` (tried). |
| M4 lifetime limit on unpaid cost | Holds. Deleting the account and making it again (also with `+tag`) gives no credits, so no upload, no job. A refunded pack takes its share of the limit back. See L5. |
| L1 to L4, legal pages | Hold. |

**Merge:** `main` now has the Phase 2 engine, and `git merge` conflicts in `deploy/modal/orchestrator.py`. Keep both
sides (`check_proxy`, then `check_edit` and `check_ai`). Tried that way: 91 Modal tests pass (8 skipped), deploy tests
14 of 14.

### L5 (low): "Buy credits to go on" can take the money and still refuse

Where: `apps/api/src/jobs.ts`, `lostTooMuch` and the `unpaid_limit` message in `mayStartJob`.
What happens: the limit never renews, and a pack adds only a tenth of itself. After the $5 pack, one long video
cancelled late ($2) is refused; buying the pack again raises the limit to $2.00 and it is still refused. The credits
just bought cannot be used, and the terms say bought credits are not refunded. Failures that may be ours (`crashed`,
`unexpected`, `out_of_memory`, `took_too_long`) count the same, and so do jobs our own disabling cancels. "Write to us"
has no lever either: an admin grant counts only a tenth too, so lifting $2 takes a gift of $20.
Fix: count the loss since the last purchase (or keep a per-account baseline the founder can reset from the admin tool,
and set it on a purchase).
Test: `apps/api/test/review/system3.test.ts`, "L5" (fails today).

### Notes (no change needed to merge)

- One AI edit may spend up to $0.17 on the model (`crates/engine/src/aiedit/mod.rs`, `MOST_USD`) and is charged at most
  8 credits. The difference is ours, within the account's daily cap; `charge_overrun` reports it.
- Anyone can raise the `payments_refused` alert (at most hourly) by posting bad signatures, and each such post writes to
  the database.
- A charged-back pack leaves us with what its account cancelled before (up to the limit). Cancelling being free makes
  this unavoidable.

Checks run: API 317 pass and the L5 test fails; web 743 pass; deploy 14 pass; security suite against `wrangler dev` all
pass; secret scan clean.

**L5 fixed:** the count starts at the last purchase that still stands (one given back starts nothing), so buying always
lets the person go on; the allowance is $1 plus a tenth of that purchase, so each $5 pack buys at most $1.50 of unpaid
work. `admin.mjs <env> unpaid reset <email> --reason "..."` starts it again (a ledger row of 0 credits). Where the tables
above say "bought the $5 pack ... $1.50", read "for each purchase of it".
