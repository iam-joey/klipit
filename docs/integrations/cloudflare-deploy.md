# Deploying Clipkit Cloud to Cloudflare (and CI on GitHub)

Read on 2027-01-01 from the official docs and from wrangler 4.177.0's own help and source. What each service costs and
allows is in `cloudflare.md`. The scripts that use all this are in `deploy/cloudflare/`.

## Go-live

### Accounts, by hand (once)

1. Cloudflare: the domain added as a zone (nameservers pointed there), **Workers Paid** ($5 a month), R2 switched on, 2FA.
2. An API token (below), and an R2 S3 token for each environment's files bucket (Object Read & Write). The bucket is made by
   `setup.sh`, which needs only the four Cloudflare settings; make the token after its first `--apply`, then go on.
3. A Turnstile widget for the site's host. Resend with the sending domain verified (tracking off). Modal (`pip install
   modal`, `modal token new`). Groq, Deepgram and OpenRouter keys, each with a spend limit.
4. The backup key: `cd deploy/cloudflare/backup && npm ci --ignore-scripts && node keygen.mjs` (writes
   `~/clipkit-backup.key`; it refuses a place inside a git checkout). Keep the file in the password manager and one
   offline place, not on a server.
5. By hand on GitHub and Cloudflare: branch protection on `main` with the CI's checks required, and an expiry date on the
   Cloudflare token.
6. **Before anyone's video is taken**, so that the services keep nothing (why: [retention.md](retention.md)):
   - Groq, Console > Settings > Data Controls: turn on **Zero Data Retention**.
   - OpenRouter, [privacy settings](https://openrouter.ai/settings/privacy): choose **"ZDR only"**, and leave input/output
     logging and "use of inputs/outputs" off.
   - Give the engine no Anthropic or Gemini key: those follow their own account's terms.
7. **Before credits are sold** (`PAYMENTS_ENABLED=true`; all of it in [dodo.md](dodo.md)):
   - Dodo has approved the product.
   - In Dodo's dashboard, **abandoned cart recovery off**: it opens a checkout of its own, whose payment would give no
     credits.
   - **Staging stays invite-only** (`SIGNUPS=invite`): Dodo's test cards are free, the engine's minutes are not. The
     scripts refuse `open` there.
   - The terms no longer say that credits cannot be bought.

### Then

```sh
cp deploy/cloudflare/env.example deploy/cloudflare/env/staging.env     # fill it in
./deploy/cloudflare/go-live.sh staging            # dry run: what is missing and what would happen
./deploy/cloudflare/go-live.sh staging --apply    # setup.sh, then deploy.sh
```

Then the same with `production` (from a clean checkout). `go-live.sh` can be run again after any change.

`setup.sh`: D1, the files bucket with CORS and lifecycle rules, the backup bucket with lifecycle and lock, the queue, the
Pages project with its domain and DNS record, and the four secrets it makes itself. `deploy.sh`: the engine on Modal (its
three secrets, `modal deploy`, the addresses it prints), a Time Travel bookmark and the migrations, the API Worker with its
secrets, the backup Worker, the website, then a look from outside.

### Settings checklist (`env/<environment>.env`)

| Setting | Where from | Default |
|---|---|---|
| `CLOUDFLARE_ACCOUNT_ID`, `CLOUDFLARE_API_TOKEN`, `DOMAIN`, `ZONE_NAME` | Cloudflare | needed |
| `R2_ACCESS_KEY_ID`, `R2_SECRET_ACCESS_KEY` (`MODAL_R2_*` for the engine's own) | R2 token | needed |
| `TURNSTILE_SITEKEY`, `TURNSTILE_SECRET_KEY` | Turnstile | needed |
| `RESEND_API_KEY`, `MAIL_FROM` | Resend | needed |
| `BACKUP_AGE_RECIPIENT` | `backup/keygen.mjs` | needed |
| `GROQ_API_KEY`, `DEEPGRAM_API_KEY`, `OPENROUTER_API_KEY` | the services | needed with the engine |
| `MODAL_START_URL`, `MODAL_PROBE_URL` | `modal deploy` (filled by `deploy.sh`; the same token) | needed |
| `MODAL_START_TOKEN`, `ENGINE_EVENTS_SECRET`, `SIGNUP_HASH_SECRET`, `DELETION_NOTE_KEY`, `ADMIN_SECRET` | `setup.sh` makes them | |
| `ADMIN_ALLOWED_IPS` | the founder's addresses, comma-separated | any |
| `ALERT_EMAIL` | where alerts and the daily summary go (`docs/monitoring.md`) | needed in production |
| `ADMIN_EMAILS` | the account addresses that see the admin page at `/admin`, comma-separated | nobody |
| `MAX_RUNNING_GLOBAL` | jobs on Modal at once | 200 |
| `DAILY_COST_CAP_USD` | no new jobs past this in 24 hours (the security requirements say 25: the founder picks) | 100 |
| `NEW_USER_DAILY_COST_CAP_USD`, `USER_DAILY_COST_CAP_USD` | the same for one account: welcome credits only, or more | 1, 10 |
| `MAIL_DAILY_CAP`, `SIGNUP_CREDITS_DAILY_CAP` | emails and welcome credits in 24 hours, everybody | 500, 5000 |
| `DAILY_CREDIT_CAP` | credits one account may use in 24 hours | off |
| `MODAL_START_TOKEN_PREVIOUS`, `ENGINE_EVENTS_SECRET_PREVIOUS` | only while rotating (`docs/security/incident-plan.md`) | empty |
| `SIGNUPS`, `SIGNUP_CREDITS`, `CREDIT_MARGIN` | | invite, 100, 3 |

### Who is given which key

Settings are read from the env file only, never from the shell. `wrangler` and the scripts' own calls to Cloudflare's API
get the Cloudflare token; `modal` gets its own sign-in and the engine's secrets in a file that is removed at once; `npm`
and the website build get no key at all, and packages are installed with `--ignore-scripts`. Packages are installed and
the website built before anything on the account is touched.

This does not wall off the disk: the build still runs as you and could read the env file. Deploy only from a computer you
trust, and from lock files you have reviewed. If GitHub is ever to deploy, build in a job with no secrets and deploy its
output in a second job with a protected environment that holds the Cloudflare token and nothing else.

### After the first deploy

```sh
node tools/admin/admin.mjs production invite create --uses 5      # also: user, credits grant|refund, disable, metrics
```

Set the zone settings below, check one upload, one link and one download by hand, look the next day for the first backup
(a `backup {...}` line in the backup Worker's logs), and do the restore drill on staging (`deploy/cloudflare/RESTORE.md`).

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
