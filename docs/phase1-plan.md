# Phase 1 plan — shared contract for all lanes

Decided by the founder on 2026-12-31. Closed source. Web app first, iPhone app last. This file is the contract
between the five lanes; change it only through the coordinator.

## Target

- Paste a YouTube link or upload a video → clips with captions → download. Account, credits, security.
- Clips in 2–5 minutes (10 minutes hard max, even with 100 users at once); first clips in about 1 minute.
- Baseline to beat (Mac mini log): 2 h 06 min podcast → 26 clips in 15.4 min (download 21 s, transcript 118 s,
  picking 183 s, framing 305 s, cutting 63 s, captions 42 s, export 192 s; peak memory 1.2 GB).
- AI + speech under $0.50 per hour of podcast. No GPU in Phase 1.

## Architecture (Option A)

```
apps/web  (React, Cloudflare Pages)
   │  HTTPS, cookie session
   ▼
apps/api  (TypeScript, Cloudflare Worker, $5 Workers Paid plan)
   │  D1 database · Queues · R2 presigned links · Turnstile
   │  POST start_job (bearer token)              ▲ POST /internal/jobs/:id/events (HMAC)
   ▼                                             │
deploy/modal  (Modal app, Python glue)  ──calls──►  clipkit-step (Rust binary, our engine)
   reads/writes R2 (S3 API) · calls Groq / Deepgram / OpenRouter
```

- Website and API only talk to each other; outside AI/speech services are called only by the engine.
- The engine is one codebase (Rust) split into small steps, each run on its own small Modal machine.
- Existing local/self-hosted mode (`clipkit-server`, `crates/cloud`) keeps working; do not delete it in Phase 1.
- Phase 1 Cloud covers only the core clip flow. Studio, chat editor, Instagram etc. move to Cloud in later phases.

## Ownership (one lane per folder; touch another lane's folder only via the coordinator)

| Lane | Owns |
|---|---|
| 1 AI + speech | `crates/engine/src/speech`, `crates/engine/src/model`, `crates/engine/src/picks`, cost tracking |
| 2 Engine on Modal | new `crates/step` (binary `clipkit-step`), `deploy/modal/`, a local runner, engine pipeline glue (`make.rs`, `parallel.rs`, `layouts`, `export` speed work) |
| 3 API on Cloudflare | new `apps/api/` (Worker, wrangler, D1 migrations, tests) |
| 4 Website | `apps/web/` (new cloud bridge, account screens, upload, job screen, analytics) |
| 5 Security + load | `docs/security/`, `tools/loadtest/`, `tools/security-tests/`, reviews; fixes in other folders go through the coordinator |

## Job model

Job: `{ id, userId, kind: "clips", source: { type: "youtube", url } | { type: "upload", key }, options: { contentType: "auto", language: "auto", maxClips } }`.

Steps (each one Modal function call; JSON in, JSON out; files only through R2):

1. `fetch` — audio only first (for the transcript); probe duration/resolution. Upload: already in R2.
2. `transcript` — audio cut into pieces, sent in parallel. English → Groq, Hindi/Hinglish → Deepgram (auto by language).
3. `pick` — cheap fast model first pass over transcript pieces in parallel, strong model for the final picks (OpenRouter). Answers cached by content hash.
4. `render` × N — fetch only that clip's part of the video, framing (fewer frames), cut, captions, export. One small machine per clip, all at once.
5. `finish` — write the job result, previews.

R2 keys: `u/<userId>/uploads/<uploadId>/video.<ext>` (never the file's name: it would reach the AI services as the title), `u/<userId>/j/<jobId>/{audio,transcript.json,picks.json,clips/<n>.mp4,clips/<n>.jpg}`, and for a link `parts/<n>.{mp4,json}` (the clip's part of the video, kept so that it is downloaded once).
Shared cache (same YouTube video for many users): `cache/yt/<videoId>/{audio,video.json,transcript.json,speakers.json}`.
- Only what is the same for everyone: the sound, the video's public facts, and the transcript and speakers when the
  language was left to be found (`auto`). Never picks, clips, titles or anything made with one person's options or
  upload: those stay under `u/<userId>/j/<jobId>/`. No browser is given a link into `cache/`.
- For a link, `start_job` carries `videoId` (11 characters, `A-Z a-z 0-9 _ -`) beside `source`, as a hint; uploads have
  none. The engine may rely on the id in `source.url` instead; it uses no other id, and what it writes to the cache must
  be what the download of that id really returned (security I7).
- Each person is charged for what their own job cost, so a job that finds the cache costs less.

## API ↔ engine

- How long a video is comes from Modal `probe`, never from the browser: `POST <MODAL_PROBE_URL>` `{ source }` with
  `Authorization: Bearer <MODAL_START_TOKEN>`. `source` is one of
  - `{ type: "youtube", url }`: asked before a link is priced. `url` is always `https://www.youtube.com/watch?v=<id>`.
  - `{ type: "upload", key }`: asked when an upload is completed. `key` is `u/<userId>/uploads/<uploadId>/video.<ext>`; the
    engine refuses any other shape, and reads the file as it does in `fetch` (security E1, U4). The request names no
    user, so the Worker only ever sends the key of the signed-in person's own finished upload.
  - `200` `{ durationSeconds, title, width, height }`. `durationSeconds` is above 0; the rest may be left out (the title
    of an upload is not used). A video over 4 hours is answered with its length too: the Worker refuses it.
  - `422` `{ code }` when the video cannot be had. Link: `blocked`, `private`, `subscribers_only`, `age_restricted`,
    `geo_blocked`, `live_stream` (never a length of 0), `not_found`, `not_a_video`. Upload: `bad_file`, `not_a_video`,
    `no_speech`, for which the Worker throws the file away, so send them only when the file itself cannot be used.
  - `503` `{ code: "service_down" }` when the engine could not look (it gives up after 22 s). That, anything else, or no
    answer in 25 s is 503 `service_down` with `retry-after: 60` to the person: nothing is held and no job is made.
  - It reads what is known of the video and downloads nothing of a link. The rules for `yt-dlp` (no cookies, the URL
    after `--`) and for the token are those of `fetch` and `start_job`. `fetch` still enforces `maxSeconds`.
  - The Worker keeps the answer for a link for an hour by video id, and for an upload with the upload (D1). An upload the
    engine could not be asked about is asked again when it is priced. One person gets 30 answers that were not kept an
    hour, 100 a day. While `ADMISSION_PAUSED` is `1` the engine is not asked (503 `busy`; a kept answer still counts).
- Worker admits a job (fair share: max running jobs per user; global cap) and calls Modal `start_job`
  `{ jobId, userId, source, options, videoId?, maxSeconds, r2Prefix, callbackUrl }` with
  `Authorization: Bearer <MODAL_START_TOKEN>`. `source` is `{ type: "youtube", url }` or `{ type: "upload", key }`.
- Modal orchestrates the steps (fan-out with `.map` for renders), sizes each machine per step, retries a step on a
  bigger machine if it runs out of memory, and posts events to `callbackUrl`:
  `POST /internal/jobs/:id/events`, header `X-Clipkit-Signature: hex(HMAC-SHA256(secret, body))`, body
  `{ jobId, ts, seq, type: "step_started"|"step_done"|"clip_ready"|"failed"|"done", step?, clip?, usage?: [{ kind, provider, units, costUsd }], error?: { code } }`.
  `ts` is unix seconds, at most 5 minutes off; `clip_ready` has `clip: { n, title, seconds, reason? }` (`reason`: in a line, why the moment was picked) and its files are already at
  `<r2Prefix>clips/<n>.mp4` and `<n>.jpg`. Events are idempotent by `(jobId, seq)`. An answer of `{"cancel":true}` or a 404
  means stop; there is no cancel call.
- Credits: when the job is created, hold the estimate (from the probed length), and tell the engine the longest video that
  hold pays for (`maxSeconds`). Each clip is charged when it becomes ready and downloadable: the real cost so far × margin (3) not yet
  charged, out of the hold. On `done` charge what is left of the real cost and release the rest; on `failed` or cancel
  release only what no delivered clip was charged (no clip delivered: everything). Ledger can never go negative or charge
  twice (unique key per job and clip). `usage` comes on each step and clip, so that what was spent is known even if the
  job ends early.

- A render of an edited clip is a job with two more fields, `kind` and `edit`: `docs/phase2-editing.md`.

## Website ↔ API (JSON, cookie `__Host-clipkit_session`, HttpOnly, Secure, SameSite=Lax)

Accounts:
- `POST /api/auth/signup {email,password,invite,turnstile}` (password 10 to 128 characters). Same answer for a taken address.
- `POST /api/auth/verify {token,password}`: the emailed token and the password chosen at sign-up (`password_needed`
  without it). Confirms the address and gives the welcome credits; signs nobody in.
- `POST /api/auth/signin {email,password,turnstile?}` → `{id,email,emailVerified}`. `turnstile` is needed after 3 tries for
  an address in 15 minutes. An unconfirmed account answers like a wrong password.
- `POST /api/auth/forgot {email,turnstile}` · `POST /api/auth/reset {token,password}` (ends every session) ·
  `POST /api/auth/signout`
- `GET /api/me` → `{id,email,emailVerified}` · `DELETE /api/me {password?}`: the password is needed unless the session is
  younger than 10 minutes. An email says the account is deleted.
- `POST /api/me/export` → the person's account data and the list of their files, as a JSON attachment; 5 an hour.
- The emailed links are `/verify#token=` and `/reset#token=`.

Uploads:
- `POST /api/uploads {name,size,type}` → `{uploadId,key,partSize,parts:[{n,url}]}` (R2 multipart, presigned, links last 1 hour)
- `GET /api/uploads/:id` → the same shape with fresh links, to resume an unfinished upload
- `POST /api/uploads/:id/complete {parts:[{n,etag}]}` → `{uploadId,key,size}` · `DELETE /api/uploads/:id`. Completing also
  probes the file, so it can take 25 s; 400 `bad_file`, `not_a_video` or `no_speech` when the engine cannot use it.

Jobs and credits:
- `source` is `{type:"youtube",url}` or `{type:"upload",key}`; `options` is
  `{contentType:"auto"|"podcast"|"gaming", language:"auto"|code, maxClips: 1..60}`. A link is one video, as `watch?v=`,
  `youtu.be/` or `shorts/`; anything else is refused.
- The length is always the engine's (`probe`); a `durationSeconds` sent by a client is ignored.
- `POST /api/jobs/estimate` → `{credits, etaSeconds}`.
- `POST /api/jobs` → `{jobId}`. Too few credits: 402 `out_of_credits` with `needed` and `balance`, before any work starts.
- Both can answer: 422 with why the video cannot be had, 503 `service_down` or `busy`, 429 `busy`.
- `GET /api/jobs` → `{jobs:[{jobId,status,title,createdAt,queuePosition,etaSeconds}]}` (newest 50) ·
  `GET /api/jobs/:id` → the same fields and `{steps:[{name,state}], clips:[{n,title,seconds,previewUrl,downloadUrl,thumbnailUrl,reason?}], error}`.
  `status` is `queued`, `running`, `done`, `failed` or `cancelled`.
- `DELETE /api/jobs/:id` (cancel; delivered clips stay and stay charged)
- `GET /api/credits` → `{balance, held, daily_cap, history, packs, owed}`; `balance` includes what is held. `packs` is
  `[{id,credits,priceCents,currency}]`, empty while nothing is sold; `owed` is credits of a refunded or disputed payment
  that were already used (new jobs then get 402 `payment_reversed`).
- `POST /api/payments/checkout {pack}` → `{url}`, Dodo Payments' page for it (404 while nothing is sold; 10 an hour).
  `docs/integrations/dodo.md`.

Other:
- `GET /api/health` · `GET /api/admin/metrics` with `Authorization: Bearer <ADMIN_SECRET>` →
  `{jobsToday, running, queued, failedToday, spendTodayUsd, capUsd}` (last 24 hours; counts and money only; 404 without
  the secret, when none is set, to an address not in a non-empty `ADMIN_ALLOWED_IPS`, or after 10 wrong secrets in 15
  minutes from that address).
- Errors: `{ code, message, fix }` with fitting HTTP status (same shape as the engine's Problem).
- Phase 1 progress: the website polls `GET /api/jobs/:id` every 2 s while a job runs.
- "Your video is ready" (`apps/api/src/ready.ts`): the cron emails the owner when a clips or "Edit my video" job that took over 2 minutes is done, or failed with
  credits given back, unless the job's page asked about it after the end. That page adds `?away=1` while its tab is behind others and cannot show a browser note.
  `GET /api/me` says `emailReady` (on by default), `PATCH /api/me {emailReady}` sets it, and `POST /api/unsubscribe {token}` (the signed link in the email, no
  sign-in) switches it off.

## Launch defaults (`apps/api/wrangler.toml` and the Worker)

- Invite-only sign-up. 100 welcome credits (1 credit = 1 US cent); price is cost × 3.
- 200 jobs on machines at once; per person 2 running, 5 waiting, 20 new an hour and 50 a day, and no more for the day
  after 5 cancelled with work done and nothing charged.
- No new jobs once the last 24 hours cost 100 USD. At 80% and 100% the log gets an alert once a day each, and so does
  `ALERT_EMAIL` when it is set (it is not by default).
- Uploads: 5 GiB a file, 20 a day, 10 GiB unfinished and 20 GiB kept per person. Unfinished ones are removed after a day,
  finished ones after 7 days, clips after 30.

## Rules for every lane

- Research before integrating: read the service's official website, API docs, pricing and limits first; write what you
  learned (with links and date) in `docs/integrations/<service>.md`.
- No real money, no real outside calls in tests: use fakes (`CLIPKIT_FAKE_SPEECH`, `CLIPKIT_FAKE_PICKER`,
  `apps/web/e2e-full/fake-anthropic.mjs`, wrangler/miniflare local D1/R2/Queues, a local Modal shim). Real keys come later from the founder.
- Never commit secrets or the founder's music/private audio. Keys only from env / encrypted store.
- Security requirements in `docs/security/phase1-requirements.md` (lane 5) apply to every lane.
- Rust lanes share `CARGO_TARGET_DIR=~/clipkit-wt/_target`; build only the crates you need; disk is tight (stop and
  report if free disk < 15 GB).
- Commit on your branch with plain messages; no Claude attribution lines. Do not push; the coordinator merges.
