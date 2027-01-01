# apps/api: the Clipkit Cloud API

One Cloudflare Worker: accounts, credits, uploads to R2, jobs with fair share, and the engine's events.
The contract is `docs/phase1-plan.md`; what Cloudflare gives and costs is `docs/integrations/cloudflare.md`.

## Run it on this machine (no accounts needed)

```
cd apps/api
npm install
cp .dev.vars.example .dev.vars
npm run migrate:local          # local D1, in .wrangler/
npm run fake                   # terminal 1: stands in for Modal, Turnstile and Resend; prints the emails
npm run dev                    # terminal 2: http://127.0.0.1:8787, with a local R2 bucket and its S3 endpoint
npx wrangler d1 execute clipkit --local --command "INSERT INTO invites (code, max_uses) VALUES ('friend-1', 5)"
```

The website (`apps/web`) runs on `http://localhost:5173`; its Turnstile test site key is `1x00000000000000000000AA`.
The fake engine writes placeholder clips (they are not playable video) and reports 0.05 USD of usage.
The once-a-minute cron can be run by hand: `curl "http://127.0.0.1:8787/__scheduled"`.

## Checks

```
npm run check      # types
npm test           # in Cloudflare's local runtime; every outside service faked
npm run e2e        # over HTTP with wrangler dev: sign up, upload, make clips, download, delete
```

The attack tests of the security review are in `test/review/` and run with `npm test`.

The security suite (`tools/security-tests`) needs `TEST_HOOKS=1`,
`MAX_RUNNING_GLOBAL=1000` (its fake engine never finishes a job), the cost caps and `SIGNUP_CREDITS_DAILY_CAP` set very
high (its event tests report made-up costs), `APP_URL` set to the API's own address, and `MODAL_START_TOKEN` and `ENGINE_EVENTS_SECRET` of at least 32 characters. Its README has the command.
`TEST_HOOKS` works only for requests to `127.0.0.1` or `localhost`.

## Routes

`/api/auth/{signup,verify,signin,signout,forgot,reset}`, `GET|DELETE /api/me`, `POST /api/me/export`, `GET /api/credits`,
`POST /api/uploads`, `GET /api/uploads/:id` (fresh part links, to resume), `POST /api/uploads/:id/complete`,
`DELETE /api/uploads/:id`, `POST /api/jobs/estimate`, `POST|GET /api/jobs`, `GET|DELETE /api/jobs/:id`,
`POST /internal/jobs/:id/events`, `GET /api/health`, `GET /api/admin/metrics`, `POST /api/payments/checkout`,
`POST /internal/payments/dodo` (the last two answer 404 until set up: `docs/integrations/dodo.md`),
`POST /api/edits`, `GET|PATCH|DELETE /api/edits/:id`, `POST /api/edits/:id/{undo,redo,render}` (`docs/phase2-editing.md`;
`render` answers 503 until `EDIT_RENDERS = "true"`, which needs the engine's part first), `GET /api/edits/:id/media`;
editing is offered and documents are made only with `EDITOR_ENABLED = "true"`.
With it too: `GET|PATCH /api/brand`, `POST|DELETE /api/brand/logo`, `POST /api/brand/logo/complete`, `GET|POST /api/templates`,
`PATCH|DELETE /api/templates/:id` (`docs/phase2-editing.md`, "Templates and brand kit").
With it too, `POST /api/jobs` takes `kind: "edit_full"` ("Edit my video": an upload cut tight as one video;
`docs/phase2-editing.md`), which needs the engine and the Modal app deployed with it.
Changes by instruction (`POST /api/edits/:id/ai`, then `GET` or `DELETE /api/edits/:id/ai/:jobId`) also need
`AI_EDIT_ENABLED = "true"`.

The session cookie is `__Host-clipkit_session`: the browser takes it from this host only, over https (or on
`localhost` in Chrome and Firefox; Safari keeps no `Secure` cookie over plain http).

For the website:

- `verify` takes `{token, password}`: the password typed at sign-up. Without it: `password_needed`. The emailed links are
  `/verify#token=` and `/reset#token=`. Neither `verify` nor `reset` signs in.
- `signin` takes `turnstile` too and needs it after 3 failures for an address (`turnstile_failed`). An unconfirmed account
  answers like a wrong password. `signup` answers the same for a taken address.
- A link is one video: `watch?v=`, `youtu.be/` or `shorts/` (`/live/` and `/embed/` are refused).
- How long a video is, a link or an upload, is asked of the engine; what a client says is ignored. So `estimate` and a new
  job can answer 422 with why the video cannot be had (`private`, `not_found`, ...), 503 `service_down`, or 429 after 30
  new videos an hour (100 a day). A balance too small is 402 `out_of_credits` with `needed` and `balance`, before anything
  is started. Completing an upload asks too, and answers 400 (`bad_file`, `not_a_video`, `no_speech`) for a file the engine
  cannot use.
- Upload links last one hour. A clip also has `thumbnailUrl`.

For the engine:

- A 401 or 403 from `start_job` means "not yet": the job waits and is tried again once a minute for half an hour.
- `probe` (`MODAL_PROBE_URL`, same bearer token): `{source}` in (`youtube` with `url`, or `upload` with `key` and the
  `userId` it must belong to),
  `{durationSeconds, title, width, height}` out, or 422 `{code}`. `docs/phase1-plan.md`, "API and engine". A link's answer
  is kept for an hour (table `probes`), an upload's with the upload.
- For a link, `start_job` also carries `videoId`, the name of its folder in the shared cache. Uploads have none.
- `start_job` also carries `maxSeconds`, the longest video the person can pay for. Probe first; if longer, send `failed`
  with `error.code` `too_long_for_credits`.
- Every event carries `jobId` and `ts` (unix seconds) beside `seq` and `type`. `error` is `{code}`; only the code is used.
- An answer of `{"cancel":true}` or a 404 means stop. There is no cancel call to Modal.
- Clips go to `<r2Prefix>clips/<n>.mp4` and `<n>.jpg`.
- Report `usage` on each step and each clip: a clip is charged for when `clip_ready` arrives.

## Money

1 credit = 1 US cent. A new job holds the most it may cost, and `maxSeconds` is the video that hold pays for. Each
delivered clip is charged at once: all the job has cost so far, times the margin, out of its hold and never more than it
(the price shown is the most; what a job costs above it is ours, and `charge_overrun` tells of it). A job that ends well
pays the rest of its cost and gets the rest of the hold back; one that fails or is cancelled gets back all it has not been
charged, so with no clip delivered it costs nothing.

Limits on one person: 20 jobs an hour and 50 a day, 5 waiting, 2 on a machine (a cancelled one counts until the engine
has heard, at most 15 minutes), 20 uploads a day, 20 GiB of uploads kept. After 5 jobs in a day cancelled or failed with
work done and nothing charged (our own faults aside), no new job until the next day. And without renewal: what failed and
cancelled jobs have cost us beyond what was charged, since the last purchase, may come to `UNPAID_BUDGET_USD` plus a tenth
of that purchase; at that, no new job (`unpaid_limit`) until credits are bought again or the founder resets it
(`node tools/admin/admin.mjs <env> unpaid reset <email> --reason "..."`). An account with no credits gets no link look and
no upload.

**Cost caps.** What counts is what the engine reported in the last 24 hours, plus what the jobs that may still be
spending can cost (their hold without the margin), plus 0.002 USD a probe. A cancelled job may still be spending until
the engine has been heard from, at most `STUCK_JOB_MINUTES`. In all: `DAILY_COST_CAP_USD`. For one account:
`NEW_USER_DAILY_COST_CAP_USD` while it has only its welcome credits, `USER_DAILY_COST_CAP_USD` once credits were paid
for or added by hand (`credits grant`), less what is taken back; a refund of a job does not count. Both are checked when a job is made and again when it is started: a waiting job stays waiting at a cap.

**For the founder, before `SIGNUPS = "open"`:** a job that fails or is cancelled before its first clip costs us and not
the person. The caps stop one account; many together are stopped only by the cap in all (`SECURITY-REVIEW-lane3.md`,
N1). Set spend limits at Groq, Deepgram, OpenRouter and Modal as the last wall.

## Admin actions

`POST /internal/admin/{invite,invites,user,grant,refund,disable,enable,delete,deletions}` (`src/adminActions.ts`), for
`tools/admin`: invite codes, credits, looking a person up, disabling or deleting an account. It is behind the same door as `GET /api/admin/metrics`
(`requireAdmin`, `src/admin.ts`): `Authorization: Bearer <ADMIN_SECRET>`, and everything refused is a 404. That is so
while the secret is not set, without a secret (not counted), with a wrong one (ten from an address stop it for 15
minutes) and from an address outside `ADMIN_ALLOWED_IPS` (comma-separated) when that is set. Every action and every
refused secret is in the `audit` table. A grant is capped per call, not per day.

A deleted account stays deleted through a restore of the database (`src/tombstones.ts`): the deletion leaves
`deleted/<id>` in the files bucket, nothing is done for an account that has one, and the cron deletes it again
(`deletions` does so at once). `POSTING_PAUSED=1` (a secret) posts nothing; `deploy/cloudflare/RESTORE.md` uses it.

### The admin page (`/admin` on the website)

`GET /api/admin/overview` and `POST /api/admin/{lookup,grant,unpaid}` (`src/adminWeb.ts`): today's and the week's numbers,
one account looked up by address, and the same `grant` and `unpaid reset` as the tool, each with a reason. It is for a
signed-in, confirmed account whose address is in `ADMIN_EMAILS`; everyone else, and everyone while that is empty, gets a
404. No secret opens it and `ADMIN_ALLOWED_IPS` does not apply to it, so a session is not enough by itself:

- the session must have begun since `ADMIN_EMAILS` last changed (a change is noted by the next request or the minute's
  cron, so sign in again after one);
- one account's details and any change need a session of the last 15 minutes; the page asks for the password again;
- it adds at most 20,000 credits in 24 hours, all admins together (`WEB_GRANTS_A_DAY`; the tool has no such limit), and
  every addition is emailed to `ALERT_EMAIL`.

Lookups and changes are in `audit` with the admin's account id (`by_account`); rows of admins cannot be changed or
deleted.

## Settings

Variables (`wrangler.toml`, `[vars]`; the values there are for this machine):

| Name | Default | What |
|---|---|---|
| `APP_URL`, `API_URL` | local | the website (links in emails, allowed origin) and this API (the engine's callback) |
| `SIGNUPS` | `invite` | `invite` or `open` |
| `MAIL_FROM`, `MAIL_MODE` | | sender; `MAIL_MODE=log` prints mail instead of sending |
| `MODAL_START_URL` | | the engine's `start_job` |
| `MODAL_PROBE_URL` | | the engine's `probe`; without it no video is priced |
| `R2_BUCKET_NAME`, `R2_S3_ENDPOINT` | | for presigned links: `https://<account id>.r2.cloudflarestorage.com` |
| `SIGNUP_CREDITS`, `CREDIT_MARGIN` | 100, 3 | welcome credits (1 credit = 1 US cent); price over cost |
| `YOUTUBE_PROXY`, `PROXY_USD_PER_GB` | off, 4 | `true` when the engine fetches YouTube through a paid proxy: links are quoted and held with what they download (`docs/integrations/youtube-fetch.md`, "In the quote") |
| `PROXY_COST_TO_USER` | on | `off`: we absorb the proxy's cost, which is then in no quote and no charge (the cost caps still count it) |
| `UNPAID_BUDGET_USD` | 1 | uncharged cost one account may cause between purchases (plus 10% of the last one), see Money |
| `DAILY_CREDIT_CAP` | off | most credits one person may use in 24 hours |
| `EDITOR_ENABLED` | `false` | the website's editor; only once the engine makes previews (`docs/phase2-editing.md`) |
| `AI_EDIT_ENABLED` | `false` | changes by instruction; only once the engine can (`docs/phase2-editing.md`, "AI edit") |
| `EDIT_RENDERS` | `false` | export of edited clips; only once the engine can (`docs/phase2-editing.md`) |
| `NEW_USER_DAILY_COST_CAP_USD`, `USER_DAILY_COST_CAP_USD` | 1, 10 | cost cap of one account, see Money |
| `SIGNUP_CREDITS_DAILY_CAP` | 5000 | welcome credits handed out in 24 hours; over it an account gets none |
| `MAIL_DAILY_CAP` | 500 | emails in 24 hours (alerts aside); keep it under Resend's allowance |
| `MAX_RUNNING_GLOBAL`, `MAX_RUNNING_PER_USER`, `MAX_QUEUED_PER_USER` | 200, 2, 5 | fair share; 200 so that a launch crowd is not left waiting (Modal queues what its plan cannot run at once) |
| `MAX_UPLOAD_BYTES`, `UPLOAD_URL_SECONDS` | 5 GiB, 3600 | |
| `DAILY_COST_CAP_USD`, `ADMISSION_PAUSED` | 100, off | stop taking and starting jobs: at this cost in 24 hours (about 300 videos), or at `1` |
| `ADMIN_ALLOWED_IPS` | any | comma-separated addresses that may read the metrics |
| `ALERT_EMAIL` | off | gets the alerts (the cost cap at 80% and 100%, the other daily limits) and the daily summary; the log gets `alert {"alert":...}` either way (`docs/monitoring.md`). Needed in production |
| `STUCK_JOB_MINUTES`, `QUEUE_ALERT_MINUTES`, `ENGINE_CHECK_MINUTES`, `SUMMARY_HOUR_UTC` | 65, 10, 15, 3 | the watchdog (`docs/monitoring.md`) |

Secrets (`npx wrangler secret put NAME`):

| Name | What |
|---|---|
| `R2_ACCESS_KEY_ID`, `R2_SECRET_ACCESS_KEY` | R2 API token, Object Read and Write, this bucket only |
| `MODAL_START_TOKEN` | at least 32 characters (`openssl rand -hex 32`), the same in Modal; `MODAL_START_TOKEN_PREVIOUS` while rotating |
| `ENGINE_EVENTS_SECRET` | the same, another value; `ENGINE_EVENTS_SECRET_PREVIOUS` while rotating |
| `SIGNUP_HASH_SECRET` | the same, another value; without it no address is confirmed. Set once, never change (welcome credits are remembered by it) |
| `DELETION_NOTE_KEY`, `DELETION_NOTE_KEY_PREVIOUS` | the same, another value; signs the notes that keep deleted accounts deleted through a restore, and without it no account can be deleted. A key that is changed goes into `_PREVIOUS` (comma-separated) and stays there |
| `TURNSTILE_SECRET_KEY` | from the Turnstile widget |
| `RESEND_API_KEY` | sending key |
| `ADMIN_SECRET` | optional, another `openssl rand -hex 32`; opens the metrics and the detailed health answer (after 10 wrong ones in 15 minutes an address is refused) |
| `ADMIN_EMAILS` | optional; comma-separated account addresses that see the website's admin page (a secret so that they are in no file of the repository) |
| `SENTRY_DSN` | optional; unexpected errors go to this Sentry project, personal data taken out |

## Putting it on Cloudflare (needs the founder's account)

1. Workers Paid plan. `npx wrangler d1 create clipkit` and put the id in `wrangler.toml`;
   `npx wrangler r2 bucket create clipkit-files`; `npx wrangler queues create clipkit-admit`.
2. Set the production values of `[vars]`, and every secret above. Never set `TEST_HOOKS` there. A request to any host
   but this machine is refused while `APP_URL` is not https, `MAIL_MODE=log`, or the Turnstile secret is a test one.
   Remove `local_dev` from the R2 binding if wrangler complains.
3. `npx wrangler d1 migrations apply clipkit --remote`, then `npx wrangler deploy`.
4. One domain for both (the cookie needs it): the website at `https://<domain>`, routes `<domain>/api/*` and
   `<domain>/internal/*` to this Worker, `workers_dev = false`.
5. R2 CORS on the bucket:
   `[{"AllowedOrigins":["https://<domain>"],"AllowedMethods":["PUT","GET","HEAD"],"AllowedHeaders":["content-type"],"ExposeHeaders":["ETag"],"MaxAgeSeconds":3600}]`
6. R2 lifecycle: abort unfinished multipart uploads after 1 day, delete `u/` after 31 days. The cron already deletes
   uploads after 7 days and results after 30.
7. Check once by hand, as it cannot be seen locally: a clip's `downloadUrl` saves the file (`response-content-disposition`
   is not in R2's S3 documentation and the local bucket ignores it); a sign-in works (scrypt inside the CPU limit).

The cron also removes accounts never confirmed after 30 days, and failed sign-ins from the audit after a year.

The emails are in `src/emails.ts` (confirm, reset, "somebody tried to sign up", account deleted, the alerts), as text
and HTML. In Resend, leave open and click tracking off for the sending domain: they add a picture that reports opening,
and send the links through another address.

Alerts, the uptime check and the runbook: `docs/monitoring.md`. Every answer carries `X-Request-Id`, and each request is
one JSON line in the log (`requestId`, `route`, `status`, `ms`); Cloudflare's own request lines are off, as they hold
addresses.

Invites and credits, with `--remote`:

```
INSERT INTO invites (code, max_uses) VALUES ('friend-1', 5);
INSERT INTO credit_ledger (user_id, delta, kind, key, created_at)
  SELECT id, 500, 'grant', 'grant:2027-01-01:' || id, unixepoch() FROM users WHERE email = 'person@example.com';
```

Numbers for whoever runs it (counts and money only; "today" is the last 24 hours; a deleted account's jobs are not
counted, what they cost is):

```
curl -H "Authorization: Bearer $ADMIN_SECRET" https://<domain>/api/admin/metrics
# {"jobsToday":12,"running":2,"queued":0,"failedToday":1,"spendTodayUsd":4.1,"capUsd":100,"probesToday":30,"mailsToday":8}
```

D1 keeps 30 days of history on the paid plan: `npx wrangler d1 time-travel restore clipkit --timestamp=<time>`.
