# Phase 1 integration notes

Branch `p1-integrate`: main at `4b08454` (every Phase 1 lane, security-passed) plus the stack, its tests and the fixes
below, which main does not have yet. Nothing here reaches a real service: speech, picker, yt-dlp, mail, Turnstile and
Sentry are stand-ins.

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

Found here and since fixed on main by their own lanes: the API did not send `userId` with an upload's `probe`; two admin
checks shared one rate-limit key.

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

Type checks pass on the merge of `4b08454`. Unit tests, last run before that merge: API 159, web 684, deploy and admin
tools 13, `clipkit-step` 34, Modal Python 46 (4 skipped). Engine crate unit tests were not run here.

## Security suite against the local stack

`tools/security-tests` against the real `apps/api` in `wrangler dev` (`dev-stack.mjs --no-engine --test-hooks`, its own
pretend Modal): **60 passed, 0 failed, 1 skipped** (the no-test-hooks check, which is for a preview or production address), run again
on the merge of `4b08454`.

```
node scripts/dev-stack.mjs --port-base 8950 --state /tmp/sec --no-engine --test-hooks \
  --var APP_URL=http://127.0.0.1:8951 --var MAX_RUNNING_GLOBAL=1000 --var DAILY_COST_CAP_USD=100000 \
  --var USER_DAILY_COST_CAP_USD=100000 --var NEW_USER_DAILY_COST_CAP_USD=100000 --var SIGNUP_CREDITS_DAILY_CAP=1000000
# then, with the two secrets of /tmp/sec/stack.json:
API_BASE_URL=http://127.0.0.1:8951 SEC_INVITE=local-invite SEC_FAKE_MODAL_PORT=8952 SEC_LOG_FILE=/tmp/sec/api.log \
  SEC_EVENTS_SECRET=... SEC_MODAL_TOKEN=... node tools/security-tests/run.mjs
```

## Load

On the merge of `4b08454`, on an 8-core 8 GB Mac that other work kept at load 27 to 75. Times are seconds from creating
the job. No job failed, every clip downloaded, no event was refused.

| Run | First clip p50 / p95 | All clips p50 / p95 / max |
|---|---|---|
| 20 people, real engine steps, 90 s video (1 clip each), over 30 s | 100 / 247 | 102 / 247 / 253 |
| 100 people, real API, pretend engine (10 clips each, run 5x fast) | 240 / 347 | 333 / 372 / 383 |

API p95 (ms): with 20 people, poll 60, sign in 900, create job 297. With 100, poll 1,034, sign in 12,076, create job
11,542: password hashing on this one busy machine, not a figure for Cloudflare.

100 people on the real engine was tried before that merge (`MAX_RUNNING_GLOBAL=8`, 2 renders at once): stopped at about
33 minutes with 84 of 100 done and none failed. The `queue_wait` alert was raised as it should be.

A new sign-up gets no welcome credits past `SIGNUP_CREDITS_DAILY_CAP` (5,000 a day, so 50 people): raise it for a
load test, and check it before a launch.

## Time per job

| Video | First clip | Done | fetch / transcript / pick / render | When |
|---|---|---|---|---|
| 25 min 720p upload, 2 clips | 31 s | 32 s | 4 / 1 / 1 / 26 | on `4b08454` |
| The same as a YouTube link (fake yt-dlp) | 57 s | 58 s | 22 / 1 / 2 / 32 | on `4b08454` |
| 30 min 1080p30 upload, 2 clips | 65 s | 65 s | 13 / 1 / 2 / 48 | before that merge |

Speech and picking are fakes, so their real time (network and model) is missing, as are Modal's cold starts and R2
transfers. Against the 2 to 5 minute target that leaves at least a minute for them; it is not shown that they fit.
Renders run side by side on Modal, so more clips add little while there are containers. `deploy/modal/README.md` has a
75 minute, 7 clip measurement.

