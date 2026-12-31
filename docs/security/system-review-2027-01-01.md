# Whole-system security review, 2027-01-01

Reviewed `main` at 3697a2e (website, API, lane 1, deploy and admin tools). The engine on Modal is not merged: it was read
only at the boundary, from `p1-engine` at 7e45ce4 plus its uncommitted work, so anything said about it may already have
changed. Its own review is `SECURITY-REVIEW-lane2.md`. Nothing was deployed and no real service was called; what depends
on a live account (bucket public access, what Cloudflare and Modal log) is marked "not verified".

Tests: `apps/api/test/review/system.test.ts`, S1 to S5, all failing today. The other 119 API tests and the type check pass.

**Result: no critical. 1 high, 5 medium, 11 low.** Fix before strangers can sign up: H1, M1, M3, M4, M5. M2 before the
first key change.

## High

### H1. Jobs that fail after costing money are not limited (test S1)
- Where: `apps/api/src/jobs.ts:132-163` counts only `cancelled` jobs.
- Attack: one account with its 100 free credits sends videos that end `no_speech` or `no_picks`. We pay speech and AI,
  nothing is charged, the hold comes back, again: 20 an hour, 50 a day. A video of about 40 minutes is roughly $0.3 of
  speech and AI (an estimate from `pricing.ts`, not measured); the engine allows up to $3 of AI a job
  (`CLIPKIT_JOB_MAX_USD`). So a handful of accounts, at the worst case one, reaches the $100 daily cap, and the product is
  then closed to everyone for a day. It costs the attacker nothing and can be repeated daily.
- Fix: count `failed` jobs that cost something and charged nothing together with the cancelled ones (leave out
  `service_down` and `unexpected`, which are ours). Also a per-account cap on uncharged cost a day.
- Owner: API.

## Medium

### M1. The daily cost cap is only looked at when a job is made (test S2)
- Where: `apps/api/src/admission.ts:89` (`admit`) never calls `spentToday`; `jobs.ts:155` sees only what has been
  reported.
- Attack: many accounts fill the queue while the day's spend is still small (each may have 2 running and 5 waiting). Every
  waiting job is started however much has been spent since.
- Fix: `admit` starts nothing at the cap, and both places count what running jobs hold (held credits / margin) as spent.
  Set spend limits at Groq, Deepgram, OpenRouter and Modal as the last wall (S4 of the requirements).
- Owner: API; founder for the provider limits.

### M2. Changing a shared key with `deploy.sh` loses jobs (test S3 is the first half)
- Where: `deploy/cloudflare/lib/deploy.mjs:161-183` deploys the engine first and the API second;
  `admission.ts` treats 401 from `start_job` as a final refusal; `deploy/modal/events.py` stops a job on 401.
- What happens: `MODAL_START_TOKEN`: from the engine's deploy to the API's, every job that is admitted fails for good with
  `service_down`, and pricing answers 503. `ENGINE_EVENTS_SECRET`: the engine signs with the new key before the API knows
  it, is refused, and stops the job; the person sees it "running" for 30 minutes. `incident-plan.md` gives the right order
  (Worker first) but the script does the opposite. Also, taking `ENGINE_EVENTS_SECRET_PREVIOUS` out of the env file does not
  take it off the Worker (secrets not named in a deploy are kept), so the old key stays accepted until
  `wrangler secret delete ENGINE_EVENTS_SECRET_PREVIOUS`.
- Fix: API: 401 and 403 from `start_job` mean "try again later". Script: when a previous key is set, deploy the API
  (old and new accepted) before the engine; delete the previous secret when the file no longer names it. Give the start
  token a previous value on the engine's side, or write down that admission is paused while it is changed.
- Owner: API and ops.

### M3. A video can be charged many times the price that was shown
- Where: `apps/api/src/pricing.ts:13-19` prices speech and AI only; the engine's events also carry machine time and proxy
  traffic (`deploy/modal/orchestrator.py`, `usage_of`); `lifecycle.ts:33-46` takes what the hold does not cover from the free
  balance (as M2 of the requirements allows).
- What happens: with a YouTube proxy the engine may report up to 1 GB for the fetch and 0.5 GB a clip, 4 GB a job, at $4 a
  GB: up to $16, or 4800 credits, for a 10-minute video quoted at 29. Real downloads will be far below that ceiling (not
  measured), but even 0.5 GB is about 600 credits. A person with no more than the quote pays the quote and we pay the rest.
- Fix (founder's choice): put machine and proxy in the estimate, or never charge a job more than its hold and take the
  difference out of the margin. Measure one real proxied job first.
- Owner: founder, then API with the engine.

### M4. The speech and AI services may keep people's audio and words
- Where: `crates/engine/src/speech/deepgram.rs` sends no `mip_opt_out=true`, which Deepgram's documentation gives as the
  way to keep a request out of its Model Improvement Program (read today). The OpenRouter requests set no
  `provider.data_collection: "deny"`; whether the account setting covers it was not checked.
- What happens: a person's upload is kept and used by a third party, and deleting the account cannot undo it.
- Fix: send both settings in cloud mode; check the account settings at all three providers; name them in the privacy text.
- Owner: engine (lane 1); founder for the accounts.

### M5. The Cloud website has no privacy policy or terms
- Where: `apps/web/src/cloud/` has no such page or link.
- What happens: accounts, uploads and analytics without saying what is kept, for how long and by whom (see "What deletion
  leaves" below, which is what the text has to say). The requirements also ask for the retention times to be stated.
- Owner: founder (text), website.

## Low

| | What | Where | Fix | Owner |
|---|---|---|---|---|
| L1 | No other host of the zone should be able to set the session cookie (test S4). One that can (a taken-over subdomain) signs a visitor into the attacker's account, where their uploads land. | `session.ts:5,23` | name it `__Host-clipkit_session`; try local sign-in in Safari | API |
| L2 | Free credits (A12, test S5): throwaway mail domains get them, there is no daily total, and `a+1@`, `a+2@` each count as new. Small while sign-up is by invite, money when it is open. | `accounts.ts` `signup`, `credits.ts` `signupGrant` | block list, a daily grant cap, hash the address without `+tag` | API |
| L3 | No total limit on emails. Open sign-up and many addresses can use up the Resend allowance, and then nobody can confirm or reset. | `email.ts` | a daily total with an alert | API |
| L4 | Probes cost money (machine, proxy) that the daily cap never sees: 100 a day an account. | `probe.ts`, `costcap.ts` | count each call, and put the number in admin metrics | API |
| L5 | The proxy's secret is documented as holding `HTTPS_PROXY`, but the engine hands its steps only `CLIPKIT_YTDLP_*` and reads `CLIPKIT_YTDLP_PROXY`. Following the docs, the proxy is silently not used. | `env.example`, `deploy/modal/README.md`, `runner.py` | say `CLIPKIT_YTDLP_PROXY` | engine, ops |
| L6 | A long fetch or transcript sends nothing for up to 60 minutes (first try plus big machine); the API gives up on a job after 30 silent minutes. The person gets their credits back and we pay for the work. | `maintenance.ts`, `sizes.py` | a heartbeat event, or raise the limit to the longest step | engine, API |
| L7 | One folder that cannot be purged stops all later cleanup (uploads, old clips, sessions) every minute. A cost alert whose email fails is not sent again that day, and `ALERT_EMAIL` is empty by default. | `maintenance.ts`, `costcap.ts` | catch each step; record the alert after sending; require `ALERT_EMAIL` in production | API, ops |
| L8 | There is no admin action to delete an account, for a request by mail or from a disabled person. | `adminActions.ts` | `delete`, calling `deleteAccount` | API |
| L9 | Accounts never confirmed (possibly with someone else's address) and the audit rows of failed sign-ins are kept for ever. | `maintenance.ts` | remove after 30 days and a year, or as the founder decides | API |
| L10 | The engine sums usage lines before sending, and the API rejects a whole event with a line over $20: the event and its costs are lost. Only a taken-over step can cause it. | `orchestrator.py` `summed`, `events.ts:53` | cap each line in the engine after summing | engine |
| L11 | The rotation table has no row for `ADMIN_SECRET`, `SIGNUP_HASH_SECRET`, the Modal account token, the proxy secret or the backup key. The default daily cap is $100; the requirements say $25. | `incident-plan.md`, `env.example` | add the rows; founder picks the cap | ops, founder |

Smaller, for when someone is there anyway: send `userId` with an upload's probe (the engine already checks it, the API
never gives it); the site is also served on the project's `pages.dev` address (no API there); a WAF rate rule in front of
`/api/auth/*` would stop refused requests from costing D1 writes.

## Boundaries checked and found right

- **Browser and API:** one host; cookie HttpOnly, Secure, SameSite=Lax; changing requests need our own `Origin` and a
  JSON body; CORS names one origin and allows no `Authorization` header, so no other page can reach the admin door; test
  hooks need `TEST_HOOKS=1` and a local host; API answers carry nosniff, HSTS and no-store; Pages sends a CSP with no
  inline or foreign script but Turnstile, and `frame-ancestors 'none'`.
- **API and engine:** the start token is compared before anything is read; events are signed over the raw bytes with job
  id and time inside, repeats do nothing; clip file names are made by the API, never taken from an event; a clip is
  charged once and never below zero; the callback host is pinned by `CLIPKIT_CALLBACK_HOSTS`; a leaked start token starts
  jobs that stop at their first event, because the API does not know them.
- **API and R2:** upload links are one method, one part, a signed length, one hour; downloads one hour, signed after the
  ownership check; keys begin `u/<userId>/`; CORS allows only the site; lifecycle removes uploads and results, and the
  shared cache after 30 days. The bucket is never made public by the scripts (the live setting is not verified).
- **Configuration:** the names the API reads match the Worker template and `env.example`, and the three Modal secrets
  match what `app.py` and the engine read (except L5). `DAILY_CREDIT_CAP` is the one variable the template leaves out, so
  there is no daily cap per person in production.

## Secrets

| Secret | Kept in | Who can read it | To change it |
|---|---|---|---|
| Cloudflare API token | env file, password manager | the founder's computer and anything run there as him | roll in the dashboard, update the file |
| R2 keys (API; a second pair for the engine if set) | env file, Worker secret, Modal `clipkit-store` | Worker; `run_job` and `probe` on Modal | new pair, deploy, delete old. Make the second pair: by default the engine shares the API's |
| `MODAL_START_TOKEN` | env file, Worker, Modal `clipkit-api` | Worker; engine's web and orchestrator functions | see M2 |
| `ENGINE_EVENTS_SECRET` (+ previous) | env file, Worker, Modal `clipkit-api` | the same | see M2 |
| `SIGNUP_HASH_SECRET` | env file, Worker | Worker | never: welcome credits are remembered by it |
| `ADMIN_SECRET` | env file, Worker | whoever has the env file | new value, `setup.sh --apply` |
| Turnstile secret, Resend key | env file, Worker | Worker | roll at the service, `setup.sh --apply` |
| Groq, Deepgram, OpenRouter keys | env file, Modal `clipkit-ai` | `transcript` and `pick` | new key, deploy, delete old |
| Proxy address with password | Modal secret made by hand | `fetch`, `render`, `probe_video` | at the proxy service, then Modal |
| Modal account token | `~/.modal.toml` | the founder's computer; it can deploy code that reads every Modal secret | Modal dashboard |
| Backup private key | `~/clipkit-backup.key`, one offline copy | the founder | new pair; old copies stay readable with the old key for 30 days |

None is in the repository, the website bundle or CI. PostHog and Sentry values are public by design.

## What deletion leaves

| Where | What stays after "delete account" | How long |
|---|---|---|
| D1 | credit rows (user id, amounts; a founder's typed reason on grants), job events (ids, costs), audit (ids), the keyed hash of the address | for ever |
| D1 Time Travel and daily backups | everything, encrypted in the backups | 30 days |
| R2 `u/<id>/` | nothing: deleted at once, swept for a day | |
| R2 `cache/yt/` | sound and words of public videos, not tied to a person | 30 days |
| Resend | the address and mail text | the service's retention (not checked) |
| Deepgram, OpenRouter, Groq | audio and words | see M4 |
| Modal, Cloudflare logs | ids, errors, IP addresses at Cloudflare | days (not verified) |
| PostHog, Sentry | events without name or address; the services see the IP unless told to drop it in the project settings | their retention |

The browser keeps upload progress under a hash and forgets it on sign-out and deletion.

## What an attacker can make us pay, and what stops it

| Action | Needed | Limit today | Gap |
|---|---|---|---|
| Jobs that are charged | credits | balance, 2 running, 5 waiting, 200 machines | M3 |
| Jobs that fail | one account | 20 an hour, 50 a day | H1 |
| Many jobs at once | many accounts | $100 a day, at creation only | M1 |
| Probes | one account | 30 an hour, 100 a day | L4 |
| Uploads | one account | 20 a day, 20 GiB kept, 7 days | small |
| Accounts | invite, Turnstile | 5 sign-ups an hour an address | L2 |
| Emails | Turnstile | 3 an hour an address mailed | L3 |
| Refused requests | nothing | per-address limits in D1 | WAF rule |

## What was done (API and ops, 2027-01-01)

S1 to S5 pass unchanged. New tests: `apps/api/test/limits.test.ts`, two in `deploy/cloudflare/test/golive.test.mjs`.

| | Done |
|---|---|
| H1 | Failed jobs count with cancelled ones (5 a day, our own faults aside). A daily cost cap per account, over everything its jobs cost: 1 USD with only welcome credits, 10 USD once given more. |
| M1 | Both caps are checked when a job is started as well as when it is made, and count what running jobs may still cost. Provider spend limits: founder. |
| M2 | 401 and 403 from `start_job` mean "later". `MODAL_START_TOKEN_PREVIOUS` is tried when the new token is not known; with a `_PREVIOUS` set, `deploy.sh` deploys the API first; an emptied one is deleted from the Worker. Steps in `incident-plan.md`. |
| L1 | `__Host-clipkit_session`; contract and security suite updated. Local sign-in in Safari was not tried (the cookie was already `Secure`). |
| L2 | Throwaway domains refused, one welcome per mailbox (`+tag`), a daily total (`SIGNUP_CREDITS_DAILY_CAP`). |
| L3, L4 | `MAIL_DAILY_CAP` with an alert; probes counted in the cap and the metrics. |
| L5 | `env.example` says `CLIPKIT_YTDLP_PROXY`. `deploy/modal/README.md` and `runner.py`: engine. |
| L6 | A job is given up after 65 silent minutes. A heartbeat event: engine. |
| L7, L8, L9 | Each cleanup step on its own; an alert is recorded once sent; production needs `ALERT_EMAIL`; admin `delete`; unconfirmed accounts go after 30 days, failed sign-ins after a year. |
| L11 | Rows added. The cap stays 100 until the founder picks. |
| Smaller | An upload's probe carries `userId`; `DAILY_CREDIT_CAP` is in the template (empty). WAF rule: already in `cloudflare-deploy.md`. |

Left: M3 (founder: proxy overcharge and pricing), M4 and L10 (engine: provider data settings, usage lines), M5 (founder:
privacy and terms), an engine-side previous start token (not needed with the fallback).
