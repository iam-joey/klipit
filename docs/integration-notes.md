# Phase 1 integration notes

Branch `p1-integrate`: main (website, API, security tools, monitoring) with `p1-ai`, `p1-engine`, `p1-api2`,
`p1-ytfetch` and `p1-ops`. Nothing here reaches a real service: speech, picker, yt-dlp, mail, Turnstile and Sentry are
stand-ins.

## Run the whole stack on this computer

```
(cd apps/api && npm ci) && (cd apps/web && npm ci) && (cd packages/captions && npm ci)
cargo build --release -p clipkit-step
node scripts/dev-stack.mjs                 # website on http://localhost:8930, invite code local-invite
(cd apps/web && npm run test:e2e:stack)    # the browser test through it (6 tests, about 4 minutes)
```

`node scripts/dev-stack.mjs --help` lists the options. Emails are caught: `<site>/__mail?to=<address>`.

Monitoring is on: the dev stack applies migration 0004, runs the cron once a minute (`wrangler dev` does not), mails
alerts to `alerts@example.com` and takes the API's Sentry reports at `<site>/__sentry`. The website's own Sentry is
left off (no `VITE_SENTRY_DSN`).

The bucket is wrangler's local R2 and its S3 endpoint, not rustfs: the Worker reads and completes uploads through its
R2 binding, so the presigned links (browser and engine) must write into that same bucket. A separate S3 server cannot be
used with `wrangler dev`.

Not covered locally: R2 ignores `response-content-disposition` here, so whether Download saves the file (not plays it)
is still to be seen on real R2 (apps/api/README.md, step 7). Turnstile's widget and Modal itself are not run.

## Bugs found and fixed here

| Owner | What | Fix |
|---|---|---|
| 1 AI x engine fakes | With the spending limit on (every server run), a question the test model refused or answered unreadably was counted as a lost, billed request at the dearest price. `pick` failed with "reached the most that may be spent": no job finished on the local runner with fake AI. | `picks/usage.rs`: the test model is never counted as paid while `CLIPKIT_FAKE_PICKER` is on. |
| Engine x monitoring | `deploy/modal/local.py` answered the watchdog's GET with Python's 501, read as the engine being down: an alert and "degraded" on every local run. | It answers 405, as Modal does. |
| Load tool x monitoring | `tools/loadtest/engine-sim.mjs` answered that GET with 404: the same false alarm in a load test. | 405 for anything but POST. |
| API x engine security fixes | The engine checks that an upload is the asker's only when `probe` carries `userId`; the API did not send it. | `probe.ts` sends it with uploads. Test and README updated. |
| API x ops (merge) | Two admin checks sharing one rate-limit key. | Ended by `p1-ops`'s own single `requireAdmin`. |

## Open, for the owning lane

| Owner | What |
|---|---|
| 1 AI | A real model's unreadable or lost replies are counted at 8,000 output tokens each against the 3 USD job limit. A model with no known price is counted as the dearest one, where 8 of them end the job. |
| 1 AI | When the job limit is reached the code is `refused`, which the website shows as "This video could not be processed. Try again": trying again costs the same again. |
| API | The engine's `too_long` and `no_space` have no words in `failures.ts`, so they count as our faults in the failure-rate alert. `too_long` cannot happen in practice: the API refuses over 4 hours first. |
| 1 AI | The fake speech script's sentences are alike enough to be taken for a show's cold open: in videos over 15 minutes the first window's clip is dropped. Test data only. |
| Monitoring | Its "for the engine" list (`docs/monitoring.md`: one log line per step, events during long steps, Sentry, spend limit) was not checked here. |

## End-to-end run

`apps/web/e2e-stack`, 6 of 6 pass on the merged branch: sign up by the emailed link, upload (25 min, priced 63 credits),
2 clips made by the real steps with captions burned in, downloaded, charged per clip; a YouTube link through the fake
yt-dlp; a private link refused with nothing held; monitoring; account deletion removing the files.

The monitoring test checks public and detailed health, `x-request-id`, the daily summary's counts, an injected database
fault (the screen shows the Reference, "Sentry" gets the same id without the email or a secret), and the engine stopped
and resumed (degraded, banner, alert mail, back to ok).

Also on the merged branch: API 159 tests, web 684, deploy and admin tools 13, `clipkit-step` 34, Modal Python 46
(4 skipped). Engine crate unit tests were not run here.

## Security suite against the local stack

`tools/security-tests` against the real `apps/api` in `wrangler dev` (`dev-stack.mjs --no-engine --test-hooks`, its own
pretend Modal): **60 passed, 0 failed, 1 skipped** (the no-test-hooks check, which is for a preview or production address), run again
after monitoring and the engine security fixes were merged.

```
node scripts/dev-stack.mjs --port-base 8950 --state /tmp/sec --no-engine --test-hooks \
  --var APP_URL=http://127.0.0.1:8951 --var MAX_RUNNING_GLOBAL=1000 --var DAILY_COST_CAP_USD=100000
# then, with the two secrets of /tmp/sec/stack.json:
API_BASE_URL=http://127.0.0.1:8951 SEC_INVITE=local-invite SEC_FAKE_MODAL_PORT=8952 SEC_LOG_FILE=/tmp/sec/api.log \
  SEC_EVENTS_SECRET=... SEC_MODAL_TOKEN=... node tools/security-tests/run.mjs
```

## Load
