# Clipkit Cloud: the foundation

Goal: one Clipkit website many people use at once, each with their own account and their own videos. The self-hosted web
app (`clipkit-server`, see `web-api.md`) keeps working exactly as it does; Cloud is built around it, not instead of it.

Later, not in this round: the AI gateway (our own API keys, any model), credits, payments, the Chop-style editor screen.

## Shape

```
browser ──► clipkit-cloud (gateway, one process)          ──► clipkit-server worker for user A (own CLIPKIT_HOME)
             accounts, sign-in, sessions, routing,             clipkit-server worker for user B
             starting/stopping workers, job limits             ...
```

- **One worker process per signed-in user.** The engine keeps a lot of state per home folder (settings, library.db,
  videos, secrets). Instead of threading a user through all of it, each user gets their own `clipkit-server` started with
  `CLIPKIT_HOME=<data>/users/<user_id>`, `--host 127.0.0.1`, a free port, a random per-worker token and `CLIPKIT_MODE=cloud`.
  Users can never see each other's files because their processes never share a home folder.
- Workers start on the first request and stop after `CLIPKIT_WORKER_IDLE` (default 15 min) with no request and no running job.
- The gateway proxies `/api/*` (including SSE `/api/events`, uploads with streaming bodies, Range on `/api/file`) to the
  user's worker, adding the worker's token. The browser never sees worker tokens or ports.
- **Heavy-job limit across all users:** at most `CLIPKIT_MAX_HEAVY_JOBS` (default 2) videos being processed at once on
  the machine. Workers ask the gateway for a slot before a heavy job (`POST http://127.0.0.1:<gateway>/internal/slot`
  with the worker token, long-poll until granted; release on finish). The UI shows "waiting for a free slot" with the
  queue position.

## Gateway: `crates/cloud` (binary `clipkit-cloud`)

- axum, same style as `crates/server`. Its own SQLite file `<data>/cloud.db` (rusqlite, migrations in code).
- Tables: `users(id, email UNIQUE, password_hash, created_at, disabled)`, `sessions(id_hash, user_id, created_at,
  expires_at)`, later `credits`.
- Sign-up / sign-in with email + password (argon2id). Session cookie `clipkit_session`: HttpOnly, Secure when served
  over https, SameSite=Lax, 30 days. `CLIPKIT_SIGNUPS=open|invite|closed` (default `invite`, with `CLIPKIT_INVITE_CODES`
  comma list) so the beta stays private.
- Routes:
  - `POST /auth/signup {email,password,invite?}`, `POST /auth/login {email,password}`, `POST /auth/logout`,
    `GET /auth/me` → `{id,email}` or 401.
  - `/api/*` → the signed-in user's worker (401 JSON when not signed in).
  - `/` and the UI's files: served by the gateway from `--ui` (the same `dist-web` build).
  - `GET /health`.
- Flags/env: `--host`, `--port` (default 47900), `--data` (`CLIPKIT_DATA_DIR`), `--ui`, `--public-url`, `--trust-proxy`,
  `CLIPKIT_SERVER_BIN` (path of `clipkit-server`).
- Rate-limit sign-in attempts per email and per IP. Passwords min 10 chars. No email sending in this round.

## Worker changes for `CLIPKIT_MODE=cloud` (`crates/server`, `crates/engine`, `crates/app`)

- No reading or writing outside the user's home: `/api/file` and every command that takes a path refuse paths outside
  `CLIPKIT_HOME` (uploads land inside it). Commands that open a native folder/file dialog, reveal in Finder, or set an
  export folder anywhere on disk are refused with a clear Problem.
- No Keychain / no user-entered secrets for the AI or speech: those come from the operator's environment
  (passed through by the gateway to every worker). Instagram connect keeps working per user (its tokens live in the user's home,
  encrypted with `CLIPKIT_SECRETS_PASSPHRASE`).
- `get_settings` reports `mode: "cloud"` so the UI can hide what does not apply.
- Heavy jobs take a slot from the gateway when `CLIPKIT_GATEWAY_URL` is set (see above); no gateway set = no limit, as today.

## Web UI changes (`apps/desktop/src`, web build)

- When `/auth/me` is 401: a sign-in / sign-up page (email, password, invite code when asked). On 401 from any `/api` call,
  go back to it. Token gate (`TokenGate`) is only for self-hosted mode.
- Account menu: email, sign out.
- In cloud mode: uploading a file and pasting a link are the ways in; hide local path pickers, "reveal in Finder",
  export-folder choice, AI/speech provider setup and keys; downloads instead of "saved to folder".
- "Waiting for a free slot (2nd in line)" state for a queued video.

## Deploy

- `docker/cloud.Dockerfile` (or a target in the existing Dockerfile) that ships both binaries + the UI; `docker/cloud-compose.yaml`
  with one volume for `<data>`. Behind any https proxy (Caddy example).

## Done means

- Two accounts sign up, each uploads a video, each sees only their own library; user B cannot fetch user A's file by
  path or id (tested).
- Workers start on demand and stop when idle; a third heavy job waits for a slot.
- Self-hosted `clipkit-server` and the desktop app behave exactly as before (all existing tests pass).

## Storage

Videos are big. In Clipkit Cloud they should not sit on the server's disk for long, so the engine can keep them in object storage: Cloudflare R2
(recommended: no fee for downloads), Backblaze B2, AWS S3, or MinIO (or another S3-compatible server) for trying it at home. It is one module
(`crates/engine/src/objects`, a small `ObjectStore` trait with `put`, `get`, `presigned_get`, `delete`, `list`) with two ways to run, set by the environment:

- `CLIPKIT_STORAGE` not set, or `local`: **nothing changes**. Files stay on the disk exactly as before (the desktop app, a self-hosted server).
- `CLIPKIT_STORAGE=s3`: the bucket below is used.

| Variable | Meaning |
|---|---|
| `CLIPKIT_STORAGE` | `local` (default) or `s3` |
| `CLIPKIT_S3_ENDPOINT` | the service's address: `https://<account id>.r2.cloudflarestorage.com` for R2, `http://127.0.0.1:9100` for a local one |
| `CLIPKIT_S3_REGION` | `auto` by default (what R2 wants); `us-east-1`, `eu-central-1`... for AWS or B2 |
| `CLIPKIT_S3_BUCKET` | the bucket's name |
| `CLIPKIT_S3_ACCESS_KEY_ID`, `CLIPKIT_S3_SECRET_ACCESS_KEY` | the keys. Only from the environment, never written to a file or a log (the settings print them as `<hidden>`, errors never carry them) |
| `CLIPKIT_S3_PREFIX` | optional folder inside the bucket every key goes in (`clipkit`), to share a bucket |
| `CLIPKIT_S3_PATH_STYLE` | `true` for `https://endpoint/bucket/key` addresses (MinIO and most self-hosted servers); R2, B2 and S3 want the default `false` |
| `CLIPKIT_KEEP_SOURCES_DAYS` | days a source is kept in the bucket (default 7) |
| `CLIPKIT_CACHE_GB` | most gigabytes of files per home that are both on the disk and in the bucket (default 5) |
| `CLIPKIT_URL_TTL` | seconds a link to the bucket works (default 3600) |

With `s3` and a missing or wrong setting the server refuses to start (so that videos never stay on the disk unnoticed). The gateway hands every
`CLIPKIT_*` variable on to its workers, so set them once, on the gateway.

### Setting up Cloudflare R2, in plain words

1. In the Cloudflare dashboard open **R2 Object Storage** and press **Create bucket**. Name it (say `clipkit-videos`); leave the location on automatic.
2. On the R2 page press **Manage API tokens** (or **Manage R2 API Tokens**), then **Create API token**. Give it the permission **Object Read & Write**, and
   limit it to that one bucket. Press create, and copy the **Access Key ID** and the **Secret Access Key** now: the secret is shown once.
3. The endpoint is `https://<account id>.r2.cloudflarestorage.com` (the account id is on the same page, and the address is shown with the token).
4. Put these in the `.env` next to `docker/cloud-compose.yaml`: `CLIPKIT_STORAGE=s3`, `CLIPKIT_S3_ENDPOINT=...`, `CLIPKIT_S3_BUCKET=clipkit-videos`,
   `CLIPKIT_S3_ACCESS_KEY_ID=...`, `CLIPKIT_S3_SECRET_ACCESS_KEY=...`. The region stays `auto`. Start it again.
5. Keep the bucket private (the default). People are given links that end after an hour; nothing is public. Nothing else needs setting: not even CORS,
   because the page only plays and shows what it is redirected to. (Only if you later fetch a file with JavaScript, add a CORS rule that allows `GET` from
   your site's address.)

Backblaze B2 and AWS S3 are the same with their own endpoint (`https://s3.<region>.backblazeb2.com`, `https://s3.<region>.amazonaws.com`), region and keys.

### What is kept where, and when

A person's home folder stays the place the engine reads and writes (every tool it runs, ffmpeg above all, wants a file). With `s3` the home becomes a
**cache of the bucket**:

| File | Kind | Goes to the bucket | Leaves the disk | Leaves the bucket |
|---|---|---|---|---|
| the upload (`uploads/*`) | source | at once when it lands (in the background) | when the video's job ends | after `CLIPKIT_KEEP_SOURCES_DAYS` |
| the downloaded picture and sound (`videos/<key>/sections/*`, `audio.*`, `speech.wav`) | source | when a job on the video ends | when the job ends | after `CLIPKIT_KEEP_SOURCES_DAYS` |
| clips, covers (`videos/<key>/previews|covers|posters/*`) and finished videos (`exports/*`) | output | when a job on the video ends (and again if made again) | only when the cache is over `CLIPKIT_CACHE_GB`, least recently used first | when the video is deleted |
| small records (transcript, picks, library, settings) and temporary pieces (drafts, caption pictures, the chat editor's previews) | | never | | |

- **Needing a source again** (show more clips, restyle, export, a cover, the studio, finding clips again on the same upload): the job (or screen) first
  brings back whatever the bucket holds for that video into its own place in the home folder; when the job ends the sources leave the disk again.
  After `CLIPKIT_KEEP_SOURCES_DAYS` a source is gone for good: a video from a link is downloaded again, an upload has to be uploaded again.
- **Serving**: `GET /api/file` answers `302` to a presigned link of the bucket for a file the bucket has (see `web-api.md`); a file that is only on the disk,
  or newer on the disk than in the bucket, is streamed by the server as before. So the video bytes of a played clip never pass through the server.
- **Cleanup**: when a worker starts and then once a day: sources older than the days kept are deleted from the bucket; a source nobody used for an hour is
  removed from the disk; the disk is trimmed to `CLIPKIT_CACHE_GB` by removing the least recently used files that are also in the bucket (never one used in the
  last hour, one changed since it was stored, or the video being worked on). The cap is per person's home, not for the whole machine.
- **Deleting a video** in the app deletes its objects (the work folder's, and the upload it was made from) from the bucket first; if the bucket cannot be
  reached the video is not deleted and can be deleted again. Finished videos in `exports/` stay, as they do on the disk.

### Keys, and keeping people apart

An object's key is `[CLIPKIT_S3_PREFIX/]<home id>/<path inside the home folder>`, for example `clipkit/users/17/videos/file-ab12/previews/Clip 1.mp4`.
The **home id** is `CLIPKIT_STORAGE_PREFIX`, which the gateway sets for each worker to `users/<user id>` (and holds back from the operator's own
environment), or, for a server run by itself, a random id kept in `<home>/.storage-id`. A worker only ever makes keys from paths it has confined to its own
home (`CLIPKIT_MODE=cloud`), so one person's worker cannot name another's objects, and a presigned link is a signature over one exact key. The same
bucket and keys are used by all workers, so they should have a token limited to that bucket and nothing else.

What the home folder remembers about its objects (what is in the bucket, its size, when it was last used) is `<home>/objects.db`; losing it loses
nothing in the bucket (deleting a video still finds its objects by listing, a file is found again when asked for).

### Trying it on your own machine

Any S3-compatible server will do. MinIO's own image is no longer published on Docker Hub; these were run for the tests:

```
docker run -d --name ck-minio -p 9100:9000 -e RUSTFS_ACCESS_KEY=ckminio -e RUSTFS_SECRET_KEY=ckminio-secret-1 rustfs/rustfs:latest /data
# (an older MinIO works the same: docker run -d --name ck-minio -p 9100:9000 -e MINIO_ROOT_USER=ckminio -e MINIO_ROOT_PASSWORD=ckminio-secret-1 minio/minio server /data)
```

The bucket is made in the server's own console, or by the engine tests (`S3Store::create_bucket`). Then run the cloud gateway with
`CLIPKIT_STORAGE=s3 CLIPKIT_S3_ENDPOINT=http://127.0.0.1:9100 CLIPKIT_S3_BUCKET=clipkit CLIPKIT_S3_ACCESS_KEY_ID=ckminio CLIPKIT_S3_SECRET_ACCESS_KEY=ckminio-secret-1
CLIPKIT_S3_PATH_STYLE=true` added to the command under "Running the gateway".

The tests that use a real server skip themselves with a message when none is reachable at `CLIPKIT_TEST_S3_ENDPOINT` (default `http://127.0.0.1:9100`, keys
`CLIPKIT_TEST_S3_KEY` / `CLIPKIT_TEST_S3_SECRET`, default `ckminio` / `ckminio-secret-1`): `cargo test -p clipkit-engine --test object_storage` (put, get, a
70 MB multipart upload, presigned links with Range and a download name, delete, errors that show no key) and `cargo test -p clipkit-cloud --test storage`
(the whole flow through the gateway and real workers: upload, find clips, redirect, a second person, export, a cover, delete). Build `clipkit-server` first.

## Slot API

The worker (`CLIPKIT_GATEWAY_URL` set) calls this before a heavy job (finding clips, exporting) and after it. Both are `POST` with
`Authorization: Bearer <CLIPKIT_TOKEN>` (the worker's own token, which the gateway made) and a JSON body. They are for workers on the
same machine only: the gateway refuses a request that is not from loopback or that carries a proxy header (`X-Forwarded-For` ...).
Never send them through the public address.

**`POST {CLIPKIT_GATEWAY_URL}/internal/slot`**, body `{ "job_id": "<the worker's id of the job>" }` (a string or a number; unique
within this worker).

- `200 {"granted": true, "slot_id": "<user>-<job_id>"}`: go ahead. Asking again for a job that holds a slot answers the same.
- `202 {"granted": false, "position": 1}`: not yet; `position` is the place in the line (1 is next). The gateway holds the request
  for up to `CLIPKIT_SLOT_POLL` seconds (default 20) and answers early the moment the slot is free, so the worker simply asks
  again straight away (if an answer ever comes back faster than a second, wait 2 s). Each answer is a chance to show "waiting for a
  free slot (2nd in line)". Use a client timeout of at least 30 s.
- `401` the token is not a running worker's; `400` no `job_id`; `404` the request did not come from this machine.

A job that stops asking for 10 s leaves the line; a slot that was granted and never collected (no answer read) is taken back after 15 s.
The gateway frees all slots and places in line of a worker that exits or is stopped.

**`POST {CLIPKIT_GATEWAY_URL}/internal/slot/release`**, body `{ "job_id": "..." }`: `200 {"released": true|false}`. Call it when the
job ends for any reason (done, failed, cancelled), and also to leave the line when a waiting job is cancelled.

While a worker holds a slot it is not stopped as idle. A worker with a running job that holds no slot (a light one) is not known to
the gateway: only open requests (the event stream counts) and held slots keep a worker alive.

## Credits

The design is in `cloud-ai-and-credits.md` (part 2). **1 credit = 1 US cent of what the user is charged**; the user is charged what we were charged times
`CLIPKIT_CREDIT_MARGIN` (default `3`). The gateway owns all the money (`cloud.db`: `credit_ledger`, an append-only list whose `delta`s add up to the
balance, and `credit_holds`, one row per job with what it holds, what it has used in dollars and the credits charged so far). Workers only ask. Nothing
here runs unless `CLIPKIT_MODE=cloud` and `CLIPKIT_GATEWAY_URL` is set; self-hosted and desktop never charge, hold or show credits.

Operator settings (the gateway's): `CLIPKIT_SIGNUP_CREDITS` (100), `CLIPKIT_CREDIT_MARGIN` (3; the gateway hands it to its workers, which use it to
estimate), `CLIPKIT_DAILY_CREDIT_CAP` (credits one user may spend in 24 hours; unset: no cap). Worker setting: `CLIPKIT_RENDER_COST_PER_MIN` (0.002 US
dollars per minute of finished clip). Until payments exist: `clipkit-cloud --data <dir> credits grant <email> <n> [--note "..."]` (a negative `n` takes
credits away) and `credits show <email>` (balance, what is held, the last 10 lines); neither needs the gateway to be running.

**`GET /api/credits`** (browser, signed in; served by the gateway, not proxied): `{"balance": n, "held": n, "daily_cap": n|null, "history": [{"id", "delta",
"kind", "job_id", "detail", "created_at"} ...last 50, newest first]}`. `kind` is `signup`, `grant`, `ai`, `speech`, `render` or `storage`. A new account is
given `CLIPKIT_SIGNUP_CREDITS` (kind `signup`) when it is made.

The **internal API** follows the Slot API's rules: `POST`, JSON body, `Authorization: Bearer <CLIPKIT_TOKEN>`, loopback only, refused (`404`) behind a
proxy header, `401` for a token that is not a running worker's. `job_id` is the worker's id of the job (string or number).

- **`POST /internal/credits/hold`** `{"job_id", "estimate": <credits>}`: sets the estimate aside. `200 {"held": n}`; asking again for the same job replaces its
  hold. `402 {"code": "out_of_credits", "balance", "needed"}` when the balance less what the user's other jobs still hold is below the estimate, or
  `402 {"code": "daily_cap", "spent", "cap"}` when the hold would pass the daily cap. The worker refuses the job with `out_of_credits`.
- **`POST /internal/credits/charge`** `{"job_id", "kind": "ai"|"speech"|"render"|"storage", "cost_usd": <what we were charged>, "detail": {...}}`: `200 {"balance"}`.
  The job's dollars add up; the job has been charged `ceil(dollars x margin x 100)` credits in all (at least 1 once it used anything), and each call adds only
  the difference, so fractions of a credit carry within a job and a ledger line is written when a whole credit is crossed. The ledger is always debited (the
  money is spent). `402` (same bodies) when the job has used more than it held and the balance, less other jobs' holds, is below zero, or when the user is
  past the daily cap: the worker stops the job like a cancel, keeps what is finished, and the job ends `failed` with the problem `out_of_credits`. A job may
  use more than it held while the balance covers it (the hold never grows). A charge with no hold is allowed (chat, strays: job `other`).
  `400` for an unknown `kind` or a negative or missing `cost_usd`.
- **`POST /internal/credits/release`** `{"job_id"}`: `200 {"released": true|false}`. The job ended (done, failed, cancelled): what it held and did not use is free.

The worker side is `crates/engine/src/credits.rs`: `hold` in `Runner::submit` (so a refused job never starts and `submit` answers the problem), `register`/`enter`
in `run_job` (the job's switch and which job a thread works for; `parallel` carries it to its threads), `end` in `finish`. Charges: `prices::report_usage` calls
`credits::on_usage` for every AI request that reports a `Usage` (a usage with no `cost_usd` is charged at Sonnet 5.5's rate; one `included_in_plan` is free),
`speech::transcribe` charges a cloud service by the minute of sound (`prices::speech_cost`), `export::render` charges each finished clip. A charge the gateway
could not receive is kept and goes with the next one. The `estimate_job` command (`options: FindOptions` -> `{usd, credits, minutes, approximate}`; `credits`
is 0 outside Cloud) looks the video's length up (a file is probed, a link asked of the site; unknown is taken as 30 minutes and `approximate` is true) and
prices the chosen model's tokens per minute, the speech and the renders. The per-minute figures are hand-set constants, not measured.

UI (Cloud only): the sidebar shows the balance ("Out of credits" at 0 or less; it links to Settings), the Find button reads "Find clips · ~12 credits" and is
off at 0, and Settings has a Credits card with the history.

Chat messages: each message is a small job of its own (`chat-<pid>-<n>` in the history). It holds 2 credits before it is sent (an empty account cannot chat), every request is charged to it, and a `402` stops the message before its next request.

## Running the gateway

```
cargo build -p clipkit-cloud -p clipkit-server
clipkit-cloud --data ./cloud-data --ui apps/desktop/dist-web --port 47900 --server-bin target/debug/clipkit-server
```

To try it locally with invite sign-up and the test fakes (no outside service is called; `ffmpeg` and `ffprobe` must be on the `PATH`):

```
export CARGO_TARGET_DIR=target   # or wherever the build goes
cargo build -p clipkit-cloud -p clipkit-server && (cd apps/desktop && npm run build:web)
CLIPKIT_SIGNUPS=invite CLIPKIT_INVITE_CODES=my-invite CLIPKIT_FAKE_PICKER=1 CLIPKIT_FAKE_SPEECH=1 CLIPKIT_SECRET_STORE=env \
  $CARGO_TARGET_DIR/debug/clipkit-cloud --data /tmp/cloud-data --ui apps/desktop/dist-web --port 47900 --server-bin $CARGO_TARGET_DIR/debug/clipkit-server
# open http://127.0.0.1:47900 and sign up with the invite code my-invite
```

Settings (flag / environment): `--host` / `CLIPKIT_HOST` (127.0.0.1), `--port` / `CLIPKIT_PORT` (47900), `--data` / `CLIPKIT_DATA_DIR`,
`--ui` / `CLIPKIT_UI`, `--public-url` / `CLIPKIT_PUBLIC_URL` (also the cookie's `Secure` and what workers tell Facebook),
`--trust-proxy` / `CLIPKIT_TRUST_PROXY=true` (believe `X-Forwarded-For/-Host/-Proto`, only behind your own proxy),
`--server-bin` / `CLIPKIT_SERVER_BIN`, `CLIPKIT_SIGNUPS` (`invite`), `CLIPKIT_INVITE_CODES`, `CLIPKIT_WORKER_IDLE` (seconds, 900),
`CLIPKIT_MAX_HEAVY_JOBS` (2), `CLIPKIT_SLOT_POLL` (seconds, 20). Workers also get `CLIPKIT_STORAGE_PREFIX=users/<id>` (see Storage).

Workers get: `CLIPKIT_HOME`, `CLIPKIT_TOKEN`, `CLIPKIT_MODE=cloud`, `CLIPKIT_GATEWAY_URL`, `CLIPKIT_TRUST_PROXY=true`, `CLIPKIT_PUBLIC_URL`
(when set), `--host 127.0.0.1 --port <free>`, and from the gateway's environment only: `PATH HOME LANG LC_ALL TMPDIR SSL_CERT_*
RUST_LOG ANTHROPIC_API_KEY DEEPGRAM_API_KEY OPENAI_API_KEY` and every other `CLIPKIT_*` variable that is not one of the gateway's own
(so `CLIPKIT_SECRETS_PASSPHRASE`, `CLIPKIT_RESOURCES`, `CLIPKIT_VISION`, `CLIPKIT_ANTHROPIC_API_KEY`, `CLIPKIT_DEEPGRAM_API_KEY` ... go
through; invite codes do not). Worker logs: `<data>/logs/worker-<user id>.log`. When `<data>/providers.json` exists (the Docker
entrypoint writes it from the operator's keys), it is copied into a new user's home.

**Shared tools and models.** Without help, every user's home would get its own copy of the whisper models and yt-dlp. The operator should
point the workers at one shared folder with variables the gateway passes on as they are: `CLIPKIT_FFMPEG`, `CLIPKIT_FFPROBE`, `CLIPKIT_YTDLP`
(a yt-dlp that is used as it is and never refreshed, so no worker writes to a shared folder), `CLIPKIT_WHISPER_CLI`, `CLIPKIT_NODE`,
`CLIPKIT_RESOURCES` (a folder that holds all of the programs), and `CLIPKIT_MODELS_DIR` (the speech models go in `<dir>/speech`, the person-cut-out
networks in `<dir>/vision`; fill it once, by hand or by running one worker with it set). Nothing here downloads anything new.

**Idle stop.** A worker is stopped after `CLIPKIT_WORKER_IDLE` seconds only when it has no open request, holds no slot and its
`GET /api/health` says `"busy": false` (no video job running or queued: fetches and picks hold no slot, so this is what keeps them up).

**Links.** In cloud mode `find_clips` refuses a link that is not `http(s)://`, or that is `localhost` or leads (after the name is looked up) to a
loopback, private, link-local or unique-local address, IPv4 or IPv6. (The check is made when the job is submitted; a site that redirects
to a private address afterwards is not caught here: also block the workers' route to private networks in the firewall.)

Details of the proxy: the browser's `Cookie`, `Authorization`, `Origin` and `X-Forwarded-*` are removed and the worker gets
`Authorization: Bearer <its token>`, `Host: 127.0.0.1:<port>` and `X-Forwarded-Host/-Proto` from the gateway. A state-changing request with
an `Origin` of another site is refused by the gateway (`403`). `/instagram/callback` (Facebook's way back) is proxied too, for the browser's
session. Errors the gateway makes have the worker's `Problem` shape (`code`, `message`): `not_signed_in` 401, `busy` 429 (sign-in or
sign-up rate limit), `service_down` 502/503 (worker not answering or not starting), `bad_input` 400/403/409. A sign-up with a missing or wrong invite code is `403 invite_required` (the sign-in page then shows the invite field), and
`GET /auth/me` when signed out carries `"invite_required": true` when the sign-ups need a code.
`POST /auth/signup|login` answer `200 {id,email}` and set the cookie.
