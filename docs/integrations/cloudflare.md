# Cloudflare (the API of Clipkit Cloud)

Read on 2026-12-31 from the official docs and the `workerd` source. Prices and limits change: read them again before launch.
R2 as the file store is also described from the engine's side in `r2.md` (lane 2).

## Workers (Paid plan)

- $5 a month for the account: 10 million requests and 30 million CPU-ms included, then $0.30 per million requests and
  $0.02 per million CPU-ms. No charge for waiting (network, database) or for egress.
- CPU per request: 30 s by default, up to 5 min. Memory 128 MB per isolate. 10,000 subrequests per invocation. At most 6
  connections waiting for headers at once. Worker size 64 MiB, start-up 1 s. Secrets and variables: 128, 5 KB each.
- **Request bodies are limited by the zone's plan (100 MB on Free and Pro).** Videos therefore never pass through the
  Worker: the browser uploads straight to R2 with presigned URLs.
- The Free plan allows 10 ms of CPU a request, too little for password hashing. The Paid plan is required.
- https://developers.cloudflare.com/workers/platform/limits/ · https://developers.cloudflare.com/workers/platform/pricing/

## D1 (the database)

- SQLite, one writer: queries run one at a time. 10 GB a database, 2 MB a row, 100 bound parameters a query, 30 s a query.
- **No interactive transactions.** `db.batch([...])` runs the statements in order in one transaction; if one fails, none
  take effect. All money and job-state changes here are one statement or one batch, with their conditions written in the
  SQL (`INSERT ... SELECT ... WHERE`), never "read, decide in JavaScript, write".
- Paid plan: 25 billion rows read and 50 million rows written a month included (then $0.001 and $1.00 per million),
  5 GB stored included (then $0.75 per GB-month). No egress fee.
- **Backups: Time Travel.** Any minute of the last 30 days (Paid) can be restored, always on, no set-up:
  `wrangler d1 time-travel info clipkit` and `wrangler d1 time-travel restore clipkit --timestamp=<unix>`. At most
  10 restores per 10 minutes. It does not cover R2.
- Migrations: numbered `.sql` files in `migrations/`, applied with `wrangler d1 migrations apply`.
- https://developers.cloudflare.com/d1/platform/limits/ · https://developers.cloudflare.com/d1/platform/pricing/
- https://developers.cloudflare.com/d1/worker-api/d1-database/#batch · https://developers.cloudflare.com/d1/reference/time-travel/

## Queues

- Paid: 1 million operations a month included, then $0.40 per million (a delivered message is about 3 operations).
  128 KB a message, delay up to 24 h, retries up to 100, consumer wall time 15 min. Delivery is at least once.
- Used here only to retry "start the waiting jobs" after Modal could not be reached. Nothing depends on a message arriving
  exactly once.
- https://developers.cloudflare.com/queues/platform/limits/ · https://developers.cloudflare.com/queues/platform/pricing/

## Cron Triggers

- UTC. 1,000 per account on Paid. One every minute here: admits waiting jobs, ends lost ones, clears old rows. Locally:
  `wrangler dev --test-scheduled`, then `curl http://127.0.0.1:8787/__scheduled`.
- https://developers.cloudflare.com/workers/configuration/cron-triggers/

## R2

- $0.0185 per GB-month (subscriptions from before 2027 keep $0.015 until 2027-03-15), $4.50 per million class A, $0.36 per
  million class B, egress free. Free each month: 10 GB-month, 1 million A, 10 million B. Deleting is free.
- Multipart: parts of 5 MiB to 5 GiB, all the same size except the last, at most 10,000. Unfinished uploads are aborted
  after 7 days. ETag of every part is needed to complete.
- **The Worker binding cannot make presigned URLs.** They are signed with R2's S3 API keys using `aws4fetch` (WebCrypto,
  no Node, 65 KB). Life: 1 s to 7 days, only on `https://<account>.r2.cloudflarestorage.com`, region `auto`. A presigned
  URL is a bearer token: never logged.
- The Worker starts, completes and aborts uploads and deletes objects through the binding; only the browser (PUT part),
  the player and the download (GET) use presigned URLs.
- Browser uploads need a CORS rule on the bucket:
  ```json
  [{ "AllowedOrigins": ["https://<the website>"], "AllowedMethods": ["PUT", "GET"], "AllowedHeaders": ["Content-Type"],
     "ExposeHeaders": ["ETag"], "MaxAgeSeconds": 3600 }]
  ```
- **Local development** (wrangler 4.115 or later): a local bucket can be served over an S3-compatible API at
  `/cdn-cgi/local/r2/s3` with made-up keys (`local_dev.experimental_s3_credentials` in `wrangler.toml`), presigned URLs
  included. Marked experimental by Cloudflare. ListParts is not among the operations it offers.
- https://developers.cloudflare.com/r2/pricing/ · https://developers.cloudflare.com/r2/platform/limits/
- https://developers.cloudflare.com/r2/api/s3/presigned-urls/ · https://developers.cloudflare.com/r2/examples/aws/aws4fetch/
- https://developers.cloudflare.com/r2/objects/upload-objects/ · https://developers.cloudflare.com/r2/buckets/cors/
- https://developers.cloudflare.com/r2/local-development/

## Turnstile (the "are you a person" check)

- `POST https://challenges.cloudflare.com/turnstile/v0/siteverify` with `secret`, `response`, `remoteip`. A token lives
  300 s and works once. The check must be done by the server; the widget alone protects nothing.
- Test secrets: `1x0000000000000000000000000000000AA` passes, `2x0000000000000000000000000000000AA` fails (they accept
  only the dummy token `XXXX.DUMMY.TOKEN.XXXX`).
- https://developers.cloudflare.com/turnstile/get-started/server-side-validation/
- https://developers.cloudflare.com/turnstile/troubleshooting/testing/

## Secrets

- `wrangler secret put NAME` (deploys at once). Locally: `.dev.vars` beside `wrangler.toml`, never committed.
- https://developers.cloudflare.com/workers/configuration/secrets/

## Password hashing inside a Worker

| Option | In Workers | Verdict |
|---|---|---|
| Argon2id (native) | `node:crypto` `argon2` is **not supported** | not available |
| Argon2id (WebAssembly) | Workers refuse to compile wasm from bytes at run time, so the popular packages do not work; needs our own wasm module and its upkeep | not worth it |
| PBKDF2 (WebCrypto) | capped at **100,000 iterations** by `workerd` (OWASP asks 600,000 for SHA-256) | too weak |
| **scrypt (`node:crypto`)** | native, memory-hard; `workerd` caps N x r x p at 2^20 | **chosen** |

Chosen: scrypt with N = 2^14, r = 8, p = 5 (16 MiB), one of OWASP's equal-strength settings (N x r x p = 655,360, under
the cap) and the one in `docs/security/phase1-requirements.md`. 2^17 with p = 1 is also under the cap but needs 128 MiB,
the whole isolate. A hash costs some hundreds of CPU-ms,
about $0.00001. The parameters are stored with each hash, so they can be raised later.

- Cap in the source: `DEFAULT_MAX_PBKDF2_ITERATIONS`, `DEFAULT_MAX_SCRYPT_COST` in
  https://github.com/cloudflare/workerd/blob/main/src/workerd/io/limit-enforcer.h
- https://developers.cloudflare.com/workers/runtime-apis/nodejs/crypto/
- https://cheatsheetseries.owasp.org/cheatsheets/Password_Storage_Cheat_Sheet.html

## Rate limits

The Workers Rate Limiting binding is approximate and counted per Cloudflare location, with periods of 10 or 60 s only, so
sign-in limits are kept in D1 instead (exact, any window). A zone rate-limiting rule in front is still worth adding
against floods. https://developers.cloudflare.com/workers/runtime-apis/bindings/rate-limit/

## Tests

`@cloudflare/vitest-plugin` (the new name of `vitest-pool-workers`) runs the tests inside `workerd` with local D1, R2 and
Queues. Vitest 4.1 or later. https://developers.cloudflare.com/workers/testing/vitest-integration/
