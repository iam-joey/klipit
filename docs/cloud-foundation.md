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
