# Phase 1 integration notes

Branch `p1-integrate`: main (website, API, security tools) with `p1-ai`, `p1-engine`, `p1-api2`, `p1-ytfetch` and
`p1-ops`. Nothing here reaches a real service: speech, picker, yt-dlp, mail and Turnstile are stand-ins.

## Run the whole stack on this computer

```
(cd apps/api && npm ci) && (cd apps/web && npm ci) && (cd packages/captions && npm ci)
cargo build --release -p clipkit-step
node scripts/dev-stack.mjs                 # website on http://localhost:8930, invite code local-invite
(cd apps/web && npm run test:e2e:stack)    # the browser test through it (5 tests, about 2 minutes)
```

`node scripts/dev-stack.mjs --help` lists the options. Emails are caught: `<site>/__mail?to=<address>`.

The bucket is wrangler's local R2 and its S3 endpoint, not rustfs: the Worker reads and completes uploads through its
R2 binding, so the presigned links (browser and engine) must write into that same bucket. A separate S3 server cannot be
used with `wrangler dev`.

Not covered locally: R2 ignores `response-content-disposition` here, so whether Download saves the file (not plays it)
is still to be seen on real R2 (apps/api/README.md, step 7). Turnstile's widget and Modal itself are not run.

## Bugs found and fixed here

| Owner | What | Fix |
|---|---|---|
| 1 AI (`p1-ai` x engine fakes) | With the spending limit on (every server run), a question the test model refused or answered unreadably was counted as a lost, billed request at the dearest price. Proofreading used up the 3 USD limit and `pick` failed with "reached the most that may be spent": no job finished on the local runner with fake AI. | `picks/usage.rs`: the test model is never counted as paid while `CLIPKIT_FAKE_PICKER` is on. |
| 3 API x ops (merge) | Two admin checks (`admin.ts` 10 tries, 404; `adminActions.ts` 5 tries, 401/429) sharing one rate-limit key. | One `requireAdmin` in `admin.ts` (p1-api2's), used by both. A wrong secret on `/internal/admin/*` is now 404, is logged, and no longer leaves an `admin_denied` audit row. Test, README and `tools/admin` hint updated. |

## Open, for the owning lane

| Owner | What |
|---|---|
| ops | `apps/api/test/review/ops.test.ts` L2 fails (listing invites leaves no audit row), so `npm test` and CI's API job are red until it is fixed. |
| ops | `deploy/cloudflare/test/review.test.mjs`: M1, L3, L5, L8 still fail (not in CI). |
| 1 AI | A real model's unreadable or lost replies are counted at 8,000 output tokens each against the 3 USD job limit. With the OpenRouter models' prices that is far below the limit, but a model with no known price is counted as the dearest one, where 8 of them end the job. |
| 1 AI | The fake speech script's sentences are alike enough to be taken for a show's cold open: in videos over 15 minutes the first window's clip is dropped. Test data only. |

## Security suite against the local stack

`tools/security-tests` against the real `apps/api` in `wrangler dev` (`dev-stack.mjs --no-engine --test-hooks`, its own
pretend Modal): **60 passed, 0 failed, 1 skipped** (the no-test-hooks check, which is for a preview or production address).

```
node scripts/dev-stack.mjs --port-base 8950 --state /tmp/sec --no-engine --test-hooks \
  --var APP_URL=http://127.0.0.1:8951 --var MAX_RUNNING_GLOBAL=1000 --var DAILY_COST_CAP_USD=100000
# then, with the two secrets of /tmp/sec/stack.json:
API_BASE_URL=http://127.0.0.1:8951 SEC_INVITE=local-invite SEC_FAKE_MODAL_PORT=8952 SEC_LOG_FILE=/tmp/sec/api.log \
  SEC_EVENTS_SECRET=... SEC_MODAL_TOKEN=... node tools/security-tests/run.mjs
```

## Load
