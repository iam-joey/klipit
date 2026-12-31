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

The security suite (`tools/security-tests`) needs `TEST_HOOKS=1`, `CHARGE_DELIVERED_ON_FAILURE=1`,
`MAX_RUNNING_GLOBAL=1000` (its fake engine never finishes a job), `DAILY_COST_CAP_USD=1000`, `APP_URL` set to the API's
own address, and `MODAL_START_TOKEN` and `ENGINE_EVENTS_SECRET` of at least 32 characters. Its README has the command.
`TEST_HOOKS` works only for requests to `127.0.0.1` or `localhost`.

## Routes

`/api/auth/{signup,verify,signin,signout,forgot,reset}`, `GET|DELETE /api/me`, `GET /api/credits`,
`POST /api/uploads`, `GET /api/uploads/:id` (fresh part links, to resume), `POST /api/uploads/:id/complete`,
`DELETE /api/uploads/:id`, `POST /api/jobs/estimate`, `POST|GET /api/jobs`, `GET|DELETE /api/jobs/:id`,
`POST /internal/jobs/:id/events`, `GET /api/health`.

For the website: `verify` and `reset` do not sign in; `signup` answers the same for a taken address; upload links last one
hour; a job's `source` may carry `durationSeconds`, which makes the estimate better; a clip also has `thumbnailUrl`.

For the engine:

- `start_job` also carries `maxSeconds`, the longest video the person can pay for. Probe first; if longer, send `failed`
  with `error.code` `too_long_for_credits`.
- Every event carries `jobId` and `ts` (unix seconds) beside `seq` and `type`. `error` is `{code}`; only the code is used.
- An answer of `{"cancel":true}` or a 404 means stop. There is no cancel call to Modal.
- Clips go to `<r2Prefix>clips/<n>.mp4` and `<n>.jpg`.

## Settings

Variables (`wrangler.toml`, `[vars]`; the values there are for this machine):

| Name | Default | What |
|---|---|---|
| `APP_URL`, `API_URL` | local | the website (links in emails, allowed origin) and this API (the engine's callback) |
| `SIGNUPS` | `invite` | `invite` or `open` |
| `MAIL_FROM`, `MAIL_MODE` | | sender; `MAIL_MODE=log` prints mail instead of sending |
| `MODAL_START_URL` | | the engine's `start_job` |
| `R2_BUCKET_NAME`, `R2_S3_ENDPOINT` | | for presigned links: `https://<account id>.r2.cloudflarestorage.com` |
| `SIGNUP_CREDITS`, `CREDIT_MARGIN` | 100, 3 | welcome credits (1 credit = 1 US cent); price over cost |
| `DAILY_CREDIT_CAP` | off | most credits one person may use in 24 hours |
| `MAX_RUNNING_GLOBAL`, `MAX_RUNNING_PER_USER`, `MAX_QUEUED_PER_USER` | 10, 2, 5 | fair share |
| `MAX_UPLOAD_BYTES`, `UPLOAD_URL_SECONDS` | 5 GiB, 3600 | |
| `DAILY_COST_CAP_USD`, `ADMISSION_PAUSED` | 25, off | stop taking jobs: at this reported cost in 24 hours, or at `1` |
| `CHARGE_DELIVERED_ON_FAILURE` | off | `1`: a failed or cancelled job that delivered a clip pays what it used, at most its hold |

Secrets (`npx wrangler secret put NAME`):

| Name | What |
|---|---|
| `R2_ACCESS_KEY_ID`, `R2_SECRET_ACCESS_KEY` | R2 API token, Object Read and Write, this bucket only |
| `MODAL_START_TOKEN` | at least 32 characters (`openssl rand -hex 32`), the same in Modal |
| `ENGINE_EVENTS_SECRET` | the same, another value; `ENGINE_EVENTS_SECRET_PREVIOUS` while rotating |
| `SIGNUP_HASH_SECRET` | the same, another value; set once, never change (welcome credits are remembered by it) |
| `TURNSTILE_SECRET_KEY` | from the Turnstile widget |
| `RESEND_API_KEY` | sending key |

## Putting it on Cloudflare (needs the founder's account)

1. Workers Paid plan. `npx wrangler d1 create clipkit` and put the id in `wrangler.toml`;
   `npx wrangler r2 bucket create clipkit-files`; `npx wrangler queues create clipkit-admit`.
2. Set the production values of `[vars]`, and every secret above. Never set `TEST_HOOKS` there. Remove
   `local_dev` from the R2 binding if wrangler complains.
3. `npx wrangler d1 migrations apply clipkit --remote`, then `npx wrangler deploy`.
4. One domain for both (the cookie needs it): the website at `https://<domain>`, routes `<domain>/api/*` and
   `<domain>/internal/*` to this Worker, `workers_dev = false`.
5. R2 CORS on the bucket:
   `[{"AllowedOrigins":["https://<domain>"],"AllowedMethods":["PUT","GET","HEAD"],"AllowedHeaders":["content-type"],"ExposeHeaders":["ETag"],"MaxAgeSeconds":3600}]`
6. R2 lifecycle: abort unfinished multipart uploads after 1 day, delete `u/` after 31 days. The cron already deletes
   uploads after 7 days and results after 30.
7. Check once by hand, as it cannot be seen locally: a clip's `downloadUrl` saves the file (`response-content-disposition`
   is not in R2's S3 documentation and the local bucket ignores it); a sign-in works (scrypt inside the CPU limit).

Invites and credits, with `--remote`:

```
INSERT INTO invites (code, max_uses) VALUES ('friend-1', 5);
INSERT INTO credit_ledger (user_id, delta, kind, key, created_at)
  SELECT id, 500, 'grant', 'grant:2027-01-01:' || id, unixepoch() FROM users WHERE email = 'person@example.com';
```

D1 keeps 30 days of history on the paid plan: `npx wrangler d1 time-travel restore clipkit --timestamp=<time>`.
