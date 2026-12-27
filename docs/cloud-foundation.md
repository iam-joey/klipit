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
`CLIPKIT_MAX_HEAVY_JOBS` (2), `CLIPKIT_SLOT_POLL` (seconds, 20).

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
