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

R2 keys: `u/<userId>/uploads/<uploadId>/<name>`, `u/<userId>/j/<jobId>/{audio,transcript.json,picks.json,clips/<n>.mp4,clips/<n>.jpg}`.
Shared cache (same YouTube video for many users): `cache/yt/<videoId>/{audio,video.json,transcript.json,speakers.json}`.
- Only what is the same for everyone: the sound, the video's public facts, and the transcript and speakers when the
  language was left to be found (`auto`). Never picks, clips, titles or anything made with one person's options or
  upload: those stay under `u/<userId>/j/<jobId>/`. No browser is given a link into `cache/`.
- For a link, `start_job` carries `videoId` (11 characters, `A-Z a-z 0-9 _ -`) beside `source`, as a hint; uploads have
  none. The engine may rely on the id in `source.url` instead; it uses no other id, and what it writes to the cache must
  be what the download of that id really returned (security I7).
- Each person is charged for what their own job cost, so a job that finds the cache costs less.

## API ↔ engine

- Before a link is priced, the Worker asks Modal `probe`: `POST <MODAL_PROBE_URL>` `{ source: { type: "youtube", url } }`
  with `Authorization: Bearer <MODAL_START_TOKEN>`. `url` is always `https://www.youtube.com/watch?v=<id>`.
  - `200` `{ durationSeconds, title, width, height }`. `durationSeconds` is above 0; the rest may be left out.
  - `422` `{ code }` when the video cannot be had: `blocked`, `private`, `subscribers_only`, `age_restricted`,
    `geo_blocked`, `live_stream` (never a length of 0), `not_found`, `not_a_video`.
  - Anything else, or no answer in 25 s, is `service_down` to the person: nothing is held and no job is made.
  - It reads what is known of the video and downloads nothing. The rules for `yt-dlp` (no cookies, the URL after `--`)
    and for the token are those of `fetch` and `start_job`. `fetch` still enforces `maxSeconds`.
  - The Worker keeps each answer for an hour by video id (D1), and one person gets 30 new ones an hour, 100 a day.
    Uploads are not probed.
- Worker admits a job (fair share: max running jobs per user; global cap) and calls Modal `start_job`
  `{ jobId, userId, source, options, r2Prefix, callbackUrl }` with `Authorization: Bearer <MODAL_START_TOKEN>`.
- Modal orchestrates the steps (fan-out with `.map` for renders), sizes each machine per step, retries a step on a
  bigger machine if it runs out of memory, and posts events to `callbackUrl`:
  `POST /internal/jobs/:id/events`, header `X-Clipkit-Signature: hex(HMAC-SHA256(secret, body))`, body
  `{ seq, type: "step_started"|"step_done"|"clip_ready"|"failed"|"done", step?, clip?, usage?: [{ kind, provider, units, costUsd }], error? }`.
  Events are idempotent by `(jobId, seq)`.
- Credits: when the job is created, hold the most it may cost (the estimate, from the probed length of a link; for an
  upload of unknown length up to the longest video's price, as far as the free balance goes), and tell the engine the longest video that hold pays for
  (`maxSeconds`). Each clip is charged when it becomes ready and downloadable: the real cost so far × margin (3) not yet
  charged, out of the hold. On `done` charge what is left of the real cost and release the rest; on `failed` or cancel
  release only what no delivered clip was charged (no clip delivered: everything). Ledger can never go negative or charge
  twice (unique key per job and clip). Events carry `jobId` and `ts`, and `usage` on each step and clip.

## Website ↔ API (JSON, cookie `clipkit_session`, HttpOnly, Secure, SameSite=Lax)

- `POST /api/auth/signup {email,password,invite,turnstile}` · `POST /api/auth/verify {token,password}` ·
  `POST /api/auth/signin {email,password,turnstile?}` (needed after 3 failures) ·
  `POST /api/auth/signout` · `POST /api/auth/forgot {email}` · `POST /api/auth/reset {token,password}` · `GET /api/me` · `DELETE /api/me`
- `POST /api/uploads {name,size,type}` → `{uploadId,key,partSize,parts:[{n,url}]}` (R2 multipart, presigned, resumable) ·
  `POST /api/uploads/:id/complete {parts:[{n,etag}]}` · `DELETE /api/uploads/:id`
- `POST /api/jobs/estimate {source,options}` → `{credits, etaSeconds}` · `POST /api/jobs` → `{jobId}` ·
  `GET /api/jobs` · `GET /api/jobs/:id` → `{status, queuePosition, etaSeconds, steps, clips:[{n,title,seconds,previewUrl,downloadUrl}]}` ·
  `DELETE /api/jobs/:id` (cancel)
- `GET /api/credits`
- Errors: `{ code, message, fix }` with fitting HTTP status (same shape as the engine's Problem).
- Phase 1 progress: the website polls `GET /api/jobs/:id` every 2 s while a job runs.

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
