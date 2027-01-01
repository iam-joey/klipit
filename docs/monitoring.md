# Monitoring Clipkit Cloud: set-up and runbook

How we find out about a problem before a user tells us. What each service gives for free is in
`integrations/monitoring.md`.

## Set up once

1. **Alert address.** Set `ALERT_EMAIL` to an address both founders read (a variable; `env/<environment>.env` when
   deploying with the scripts). Without it alerts only reach the log. One address only: use a group or forwarding address
   for two people. `RESEND_API_KEY` and a verified sender must be in place.
2. **Sentry.** Make a free account and two projects (website, API).
   - API: `cd apps/api && npx wrangler secret put SENTRY_DSN` (with the deployed config, `-c <file>`, or `--name <worker>`).
   - Website: build with `VITE_SENTRY_DSN` (`SENTRY_DSN` in the deploy scripts' env file).
   - In Sentry, leave the default "email me on a new issue" alert on for both.
3. **Uptime checks** (UptimeRobot, free):
   - Monitor 1, type **Keyword**: URL `https://<domain>/api/health`, keyword `"status":"ok"`, alert when the keyword does
     **not** exist, every 5 minutes. This catches the API being gone, `down` and `degraded`.
   - Monitor 2, type **HTTP**: `https://<domain>/` (the website).
   - Add both founders as alert contacts.
   - If Cloudflare's bot rules challenge the monitor, make an exception for `/api/health`.
4. **Modal:** set a workspace budget and spend limit. If we have a Slack workspace, connect Modal's Slack notifications
   (crash-looping containers, budget nearly used).
5. **Admin secret** (optional but useful): `ADMIN_SECRET` opens the detailed health answer and the metrics.

Check after set-up: open `/api/health`; the next morning the daily summary arrives.

## Settings

All have defaults; set only to change them.

| Name | Default | What |
|---|---|---|
| `ALERT_EMAIL` | off | where alerts and the daily summary go |
| `SENTRY_DSN` (secret) | off | where the API's errors go |
| `STUCK_JOB_MINUTES` | 65 | a running job silent this long is failed (at least 5) |
| `QUEUE_ALERT_MINUTES` | 10 | a video waiting this long raises `queue_wait` |
| `DATABASE_LIMIT_BYTES` | 10000000000 | the database's size limit, for `database_size_*`; 500000000 on D1's free plan |
| `ENGINE_CHECK_MINUTES` | 15 | how often the engine's address is called; `0`: never |
| `SUMMARY_HOUR_UTC` | 3 | the daily summary is sent after this hour (08:30 in India) |
| `OVERRUN_ALERT_PERCENT` | 10 | cost above the quoted prices, in percent, that raises `charge_overrun` |
| `STORAGE_ALERT_BYTES` | 500000000000 | bytes of uploads that raise `upload_storage` |

With the deploy templates (`deploy/cloudflare/wrangler.api.toml`), a setting that is not in the template's `[vars]` can
be given as a secret (`wrangler secret put NAME`); it reaches the Worker the same way.

## Looking

```
curl https://<domain>/api/health
# {"ok":true,"status":"ok"}            503 and "ok":false when down

curl -H "Authorization: Bearer $ADMIN_SECRET" https://<domain>/api/health
# adds checks: d1, r2, queue {queued, running, waitingTooLong, oldestWaitSeconds}, engine {fails, probeFails},
# cron {secondsAgo}, admission {paused, capReached}

curl -H "Authorization: Bearer $ADMIN_SECRET" https://<domain>/api/admin/metrics
```

- **Logs:** Cloudflare dashboard → Workers → the API → Logs (kept 7 days). Each request is one line:
  `{"msg":"request","requestId":…,"method":…,"route":…,"status":…,"ms":…,"code":…}`. Alerts are lines starting `alert`,
  unexpected errors `{"msg":"unexpected",…}`.
- **A user quotes a "Reference"** from an error screen: search the logs for it (`requestId`), and Sentry for the tag
  `request_id`.
- **Engine logs:** Modal dashboard → the app. **Kept 1 day on the free plan**: look the same day.
- The public health answer is worked out at most every 30 seconds.

## The alerts and what to do

Each email alert comes at most once an hour (the cost cap: once a day per level) while the thing lasts.

### "jobs stopped answering" (`stuck_jobs`)

Running jobs sent no event for `STUCK_JOB_MINUTES`. They are already failed and their held credits given back; delivered
clips stay and stay charged. A job waiting for a machine is not one of them: the orchestrator sends a `heartbeat` every 5 minutes.
1. Modal dashboard: did the functions crash, time out or run out of memory? Is the budget used up?
2. Modal shows the step finished but we heard nothing: the events did not arrive. Look in the API's logs for
   `/internal/jobs/:id/events` with 400 or 401 (wrong `ENGINE_EVENTS_SECRET`, or a clock more than 5 minutes off), or a
   firewall rule blocking `/internal/*`.
3. Heartbeats stop only when the orchestrator stops: look at `run_job` in Modal.

### "videos are waiting too long" (`queue_wait`)

Queued jobs older than `QUEUE_ALERT_MINUTES` whose owners have room to run one.
1. `/api/health` with the secret: how many are running against `MAX_RUNNING_GLOBAL` (200)?
2. Running is near the cap: real load. Check Modal's container limit for our plan; raise the cap only if Modal has room.
3. Running is low: jobs are not being started. Look for `start_job` lines in the logs (Modal down, wrong
   `MODAL_START_TOKEN` or `MODAL_START_URL`), and whether `ADMISSION_PAUSED` is `1`.

### "many jobs are failing" (`failure_rate`)

In the last hour at least 3 jobs failed for reasons of ours, and they are 30% or more of the jobs that ended. Failures
that come from the video (private, not found, no speech, bad file, too long for the credits) are not counted, and
`no_picks` counts once for each account.
The email lists the reasons:
- `blocked`: YouTube refuses our servers. See `integrations/youtube-fetch.md` (proxy, yt-dlp update).
- `service_down`: the engine refused or did not answer, or an AI/speech service did not. Check Modal, Groq, Deepgram,
  OpenRouter status pages and balances.
- `took_too_long`: as `stuck_jobs` above.
- `no_transcript`, `no_picks`: the speech or picking service is answering badly. Check keys, balances, model names.
- `job_failed`: a reason we have no words for; read that job's log on Modal.

If it goes on: `npx wrangler secret put ADMISSION_PAUSED` (`1`) stops new videos; `wrangler secret delete
ADMISSION_PAUSED` resumes.

### "the engine is not answering" (`engine_down`)

Either Modal did not answer at `MODAL_START_URL` twice in a row, or in the last 15 minutes video checks (`probe`) got no
answer for 3 different videos from at least 2 people, with no answer to anybody since. People see "could not check that video" and no job starts.
1. Modal status page, then the dashboard: is `clipkit-engine` deployed, is the budget or spend limit reached?
2. Redeploy (`modal deploy deploy/modal/app.py`). Are the two URLs the ones the deploy printed?
3. The address check sends a `GET` with no token and starts no job; a 405 is the good answer.

### "80% / 100% of the daily cost cap is used" (`daily_cost_80`, `daily_cost_100`)

At 100% no new video is taken until the last 24 hours cost less.
1. `/api/admin/metrics`: how many jobs? A real rush, or a few expensive ones?
2. Abuse: look up the accounts (`tools/admin`), disable them.
3. A real rush: raise `DAILY_COST_CAP_USD` after checking the balances at Modal, OpenRouter, Deepgram and Groq.

### "the database is filling up" / "nearly full" (`database_size_60`, `database_size_80`)

The D1 database holds over 60% or 80% of its limit (10 GB). At the limit every write fails. Once a day while it lasts.
1. What is big: `wrangler d1 execute clipkit --remote --command "SELECT SUM(length(CAST(doc_json AS BLOB))) FROM edits"`,
   the same for `patch_json` and `inverse_json` of `edit_steps`, and row counts of `jobs`, `job_events`, `audit`.
2. Editor documents (each account may keep 50 MB): switch the editor off (`EDITOR_ENABLED=false`) to stop new ones.
   They go with their jobs after 30 days.
3. Many made-up accounts: close sign-up (`SIGNUPS=invite`) and disable them.

### "jobs are costing more than quoted" (`charge_overrun`)

Nobody is charged more than the price shown, so what a job costs above it is ours. Sent at most once a day, when the last
day's overrun is over `OVERRUN_ALERT_PERCENT` of what was quoted and at least 20 credits.
1. Which jobs: compare `job_events.cost_microusd` with `jobs.estimate_credits` for the last day.
2. Raise the estimate (`pricing.ts`) or lower what a step may spend.

### "a payment message could not be handled" (`payments_failing`)

Someone may have paid and got nothing. Check `DODO_API_KEY` (incident plan, "Rotating keys") and Dodo's status page. Dodo
sends each message again for a while; after that, resend it from Dodo's dashboard.

### "payment webhook signatures are being refused" (`payments_refused`)

If Dodo's dashboard shows failed deliveries, `DODO_WEBHOOK_SECRET` is out of date. If not, somebody is sending junk; it
changes nothing.

### "no payment webhook has arrived" (`payments_silent`)

Three or more checkouts in a day and no message from Dodo. Check the webhook's address in Dodo's dashboard, and whether
anyone there shows as paid.

### "uploads are taking much storage" (`upload_storage`)

Uploads kept or waiting are over `STORAGE_ALERT_BYTES` (500 GB). Find the accounts in `uploads` and disable what is
abuse; the files are removed after 7 days.

### "credits added from the admin page" (`admin_grant:…`)

Sent for every addition at `/admin`. If neither founder did it: change that account's password (reset link on the sign-in
page, which ends every session), take the address out of `ADMIN_EMAILS`, and take the credits back with
`admin.mjs credits grant`, a negative number.

### "YouTube's uploads for the day are nearly used up" (`youtube_quota`)

At most 100 videos go to YouTube in 24 hours, everybody together (`YOUTUBE_A_DAY_IN_ALL`). Further posts wait and try
again. If one account is using them up, disable it; for more, ask YouTube for a larger quota before raising the number.

### Daily summary

Counts only: jobs new, done, failed (by reason), cancelled, running, waiting; clips delivered; spend against the cap;
sign-ups and confirmed. **If it stops arriving, something is wrong** (cron, Resend or the address).

### From UptimeRobot

- **Keyword missing, `/api/health` answers `down` (503):** D1 or R2 does not answer. Cloudflare status page; the detailed
  answer says which. (With D1 gone, wrong secrets cannot be counted, so the secret alone opens it.)
- **`degraded`:** ask with the admin secret; the check with `"ok":false` says what: `queue`, `engine` (above), `cron`
  (the once-a-minute trigger has not run for 5 minutes: look at Workers → Triggers and the logs, redeploy), `admission`
  (paused, or the cost cap).
- **No answer at all:** the Worker or the domain. Cloudflare status, the last deploy (`wrangler rollback`), DNS.

### From Sentry

An error nobody expected. `where: cron` or `queue` means background work failed, and it will be tried again the next
minute. Each event carries `request_id` to find its log line. The same error is sent once in 10 minutes by each running
copy of the Worker, so the counts in Sentry are lower than the real ones.

## What is not watched

- The alerts need the Worker's cron, D1 and Resend. With any of them gone, UptimeRobot (cron, D1) and Sentry (cron
  errors) are what is left; keep both set up.
- Resend's free plan stops at 100 emails a day, shared with sign-up mail: a busy launch day can block an alert. The alert
  is retried every minute until it goes.
- The browser check of a video's download and the look of a clip are not monitored: try one video after each deploy.

## For the engine (Modal): still to do

The engine's code is not changed by this work. It should:

1. **Log one JSON line per step** with `jobId`, step, attempt, seconds, outcome, error code and cost. Never video links,
   titles, transcripts, signed URLs, keys or provider error bodies (rule L1).
2. **Say something during long steps** (an event at least every few minutes, for example per audio piece transcribed), so
   that `STUCK_JOB_MINUTES` can be lowered without failing long videos.
3. **Send `failed` with a known code whenever it gives up**, including when a container is killed, so that the failure
   reason is not `took_too_long`.
4. **Report errors of `run_job`, `start_job` and `probe` to Sentry** (`sentry-sdk`, off without a DSN, with
   `send_default_pii=False`, no local variables, and the same scrubbing as `apps/api/src/scrub.ts`). Only the functions
   with network access and no untrusted files.
5. **Alert on events that cannot be delivered** (after the retries): that line in Modal's log is the only trace.
6. Set the spend limit (above) and keep in mind that logs last 1 day on the free plan.
