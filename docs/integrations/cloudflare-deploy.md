# Deploying Clipkit Cloud to Cloudflare (and CI on GitHub)

Read on 2027-01-01 from the official docs and from wrangler 4.177.0's own help and source. What each service costs and
allows is in `cloudflare.md`. The scripts that use all this are in `deploy/cloudflare/`.

## One domain for the website and the API

The session cookie is `SameSite=Lax` with no `Domain`, so the site and the API must be the same host (requirement X5).

- The website is a **Cloudflare Pages** project with the custom domain (`app.example.com` or the apex).
- The API Worker gets **routes** on the same host: `<host>/api/*` and `<host>/internal/*`. A route needs an active zone and
  a proxied DNS record; the Pages custom domain's CNAME is that record. Requests pass through the zone first, so the route
  takes them before they reach Pages. `workers_dev = false`, so the API has no second address.
- Cloudflare documents route precedence for Workers Custom Domains, not for Pages in words, so `deploy.sh` checks
  `https://<host>/api/health` after each deploy.
- Other ways, not used: Pages advanced mode (`_worker.js`), or one Worker with static assets (Cloudflare's newer advice for
  new projects). The plan says Pages; changing it is the coordinator's decision.
- https://developers.cloudflare.com/workers/configuration/routing/routes/ ·
  https://developers.cloudflare.com/pages/configuration/custom-domains/

### Pages

- `wrangler pages project create <name> --production-branch main`, then
  `wrangler pages deploy <folder> --project-name <name> --branch main`. Direct Upload: 20,000 files, 25 MiB a file.
  A Direct Upload project cannot later be switched to Git builds.
- wrangler has no command for custom domains: `POST /accounts/{account}/pages/projects/{name}/domains`, which attaches the
  domain but does not make the DNS record (a proxied CNAME to `<name>.pages.dev`, made with the DNS API). A CNAME without
  the attachment answers 522.
- The apex needs the zone on the same account. `_headers` from the build is honoured. With no `404.html`, unknown paths get
  `index.html`, which the single-page app needs.
- https://developers.cloudflare.com/pages/get-started/direct-upload/

## Worker, secrets, D1, Queues

- `wrangler deploy --secrets-file <json>` uploads code and secrets in one step; a secret left out of the file keeps its
  value. `wrangler secret put` deploys at once; `wrangler secret list` gives names only.
  https://developers.cloudflare.com/workers/configuration/secrets/
- A secret and a variable may not share a name. `ADMISSION_PAUSED` is kept out of the config, so
  `wrangler secret put ADMISSION_PAUSED` (value `1`) pauses new jobs and `wrangler secret delete` resumes.
- `wrangler d1 create`, `wrangler d1 list --json`, `wrangler d1 migrations apply <db> --remote`, `wrangler queues create`.
  Each deploy replaces the variables with those of the config file.
- **Time Travel:** any minute of the last 30 days on Paid, restored in place:
  `wrangler d1 time-travel info <db>` / `restore <db> --timestamp=<unix>`. It cannot make a copy.
  https://developers.cloudflare.com/d1/reference/time-travel/
- **Export:** `wrangler d1 export <db> --remote --output=file.sql` blocks other queries while it runs, cannot export virtual
  tables, and needs an API token wherever it runs. So the daily backup here is a second Worker that reads the tables
  itself. Import: `wrangler d1 execute <db> --remote --file=file.sql`, up to 5 GiB, 100,000 bytes a statement,
  `PRAGMA defer_foreign_keys = true` if the order needs it.
  https://developers.cloudflare.com/d1/best-practices/import-export-data/
- Cron Triggers that run hourly or less often get up to 15 minutes of CPU.
  https://developers.cloudflare.com/workers/platform/limits/

## R2: CORS, lifecycle, locks

wrangler's files are **not** in the S3 shape: each is `{"rules": [...]}` in the R2 API's names.

- CORS (`wrangler r2 bucket cors set <bucket> --file f.json`):
  `{"rules":[{"allowed":{"origins":[],"methods":[],"headers":[]},"exposeHeaders":["ETag"],"maxAgeSeconds":3600}]}`
  https://developers.cloudflare.com/r2/buckets/cors/
- Lifecycle (`... lifecycle set`): `id`, `enabled`, `conditions.prefix`, `deleteObjectsTransition` and
  `abortMultipartUploadsTransition`, each `{"condition":{"type":"Age","maxAge":<seconds>}}`. `set` replaces every rule,
  the built-in 7-day multipart one too. Deletion happens within a day of the age.
  https://developers.cloudflare.com/r2/buckets/object-lifecycles/
- Locks (`... lock set`): `id`, `enabled`, `prefix`, `condition: {"type":"Age","maxAgeSeconds":...}`. A lock beats a
  lifecycle rule and blocks overwrites too. https://developers.cloudflare.com/r2/buckets/bucket-locks/
- R2 API tokens (the S3 keys for presigned links) are made in the dashboard only, per bucket.

## The API token for the scripts

My Profile > API Tokens > Create Custom Token, with exactly:
Account: Workers Scripts Edit, D1 Edit, Workers R2 Storage Edit, Queues Edit, Cloudflare Pages Edit, Account Settings Read.
Zone (the product's zone only): Workers Routes Edit, DNS Edit, Zone Read.
https://developers.cloudflare.com/fundamentals/api/reference/permissions/

## Zone settings (by hand)

- SSL/TLS: Full (strict), Always Use HTTPS, minimum TLS 1.2, DNSSEC.
- **Leave Bot Fight Mode off:** it cannot be skipped by any rule, so it can challenge Modal's signed events on
  `/internal/*`. Super Bot Fight Mode (Pro plan) can be skipped by path.
  https://developers.cloudflare.com/bots/get-started/bot-fight-mode/
- One rate-limit rule on `/api/auth/*`; optionally a WAF rule limiting `/internal/admin/*` to the founder's address.
- Notifications for Worker errors and usage (CF3). A failed backup shows as an error of the backup Worker.

## GitHub Actions

- Private repository on the Free plan: about 2,000 Linux minutes a month (billed as $12 of compute; macOS costs about ten
  times as much per minute), 10 GB of cache. The workflow uses only `ubuntu-latest`.
  https://docs.github.com/en/billing/concepts/product-billing/github-actions
- Actions are pinned to a commit SHA, and the token is `contents: read`.
  https://docs.github.com/en/actions/reference/security/secure-use
- The CI needs no Cloudflare, Modal or AI secret: everything outside is faked. It never deploys.
