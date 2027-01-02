# Go-live checklist

## Test server on your tailnet (do this first: under an hour, no domain)

`node scripts/golive.mjs` does the rest. The website is on this Mac, for your tailnet only. The API and the engine must
have public addresses (the engine calls back): under `/api` the API answers this Mac alone, and the rest needs a signature
or a secret. Payments are off, sign-up is by invite, and new jobs stop after 5 USD a day.

**Create these, in order.** Dashboard menu names may differ a little. Keys go only into the prompts of `golive.mjs keys`,
never into a chat, a commit or a command line.

| # | Where to click | Keep |
|---|---|---|
| 1 | Tailscale: login.tailscale.com/admin/dns > **HTTPS Certificates** > Enable (the Mac's tailnet name then shows in public certificate logs) | nothing |
| 2 | Cloudflare: sign up, 2FA. **Workers & Pages** (open it once) > Plans > **Workers Paid**, $5 a month. **R2** > enable | nothing |
| 3 | R2 > Create bucket, name it exactly `clipkit-files-test` | nothing |
| 4 | R2 > **Manage API Tokens** > Create: *Object Read & Write*, only the bucket of step 3 | `R2_ACCESS_KEY_ID`, `R2_SECRET_ACCESS_KEY` |
| 5 | My Profile > API Tokens > Create Custom Token. Account, *Edit*: Workers Scripts, D1, Workers R2 Storage, Queues. Account Settings: *Read* | `CLOUDFLARE_API_TOKEN` |
| 6 | **Turnstile** > Add widget, hostname `macmini.tail793269.ts.net`, mode Managed | `TURNSTILE_SITEKEY`, `TURNSTILE_SECRET_KEY` |
| 7 | resend.com: sign up **with the address you will test with** > API Keys > Create, *Sending access* | `RESEND_API_KEY` |
| 8 | console.groq.com > API Keys. Then Settings > Data Controls > **Zero Data Retention** on | `GROQ_API_KEY` |
| 9 | console.deepgram.com > API Keys > Create. No automatic top-up | `DEEPGRAM_API_KEY` |
| 10 | openrouter.ai > Keys > Create **with a credit limit** ($10). Settings > Privacy: *ZDR only*, logging off | `OPENROUTER_API_KEY` |
| 11 | modal.com: sign up > Settings > Usage and Billing: spend limit ($30). Settings > API Tokens > New token | `MODAL_TOKEN_ID`, `MODAL_TOKEN_SECRET` |

Then on the Mac, from a checkout of `main`:

```sh
node scripts/golive.mjs keys        # asks for each key, shows none, keeps them in the Keychain
node scripts/golive.mjs --dry-run   # the plan; changes nothing
node scripts/golive.mjs             # goes live; 10 to 20 minutes the first time (the engine is built)
```

- A key already in the shell is used as it is. For Groq, Deepgram and OpenRouter, pressing enter uses the key the app on
  this Mac already saved. The dry run says where each came from.
- Check: every smoke line says `ok:`. It ends with the address (`https://macmini.tail793269.ts.net:8443`) and an invite code (a rerun gives the same one
  until it is used up or 14 days old).
- Then by hand (costs cents): sign up with that code and the address of step 7, upload a 3 minute video, make the clips,
  open one in the editor.
- A failed line: run `node scripts/golive.mjs` again; it makes nothing twice.
- Take it down: `tailscale serve --https=8443 off`, `launchctl bootout gui/$(id -u)/com.clipkit.test`, and stop the app
  `clipkit-engine` (environment `test`) in Modal's dashboard.
- Not on the test server: backups, Sentry, PostHog, YouTube proxy, b-roll, videos from an idea, posting.

Everything below is for the public staging and production sites, which need a domain.

Do the steps in order: all of staging first, then production. **[F]** = founder (accounts, payments, dashboards),
**[C]** = Claude on the Mac (commands), **[F+C]** = together. Dashboard menu names may differ a little.
Details: `docs/integrations/cloudflare-deploy.md`, `docs/monitoring.md`, `RESTORE.md`, `docs/security/incident-plan.md`.

**Keys:** the founder types them straight into `deploy/cloudflare/env/<environment>.env` or the password manager. Never
into a chat, a commit or a command line.

## 0. Decide first [F]

- Domain, and the two hosts (e.g. `app.DOMAIN`, `staging.DOMAIN`).
- Company legal name, address, contact email, governing law (for the privacy policy and terms).
- Daily cost cap: 25 USD (security requirements) or 100 (default). Staging: 5.
- Database place: `LOCATION` = `apac`, `weur`, `eeur`, `wnam`, `enam` or `oc`. Cannot be changed later.
- Modal plan: Starter (free, $30 compute a month, 250 containers) or Team ($250, needed for 100 users at once).
- YouTube proxy: not needed to launch with uploads. Without one many YouTube links will fail as "blocked".

## 1. The Mac [C]

- Fresh checkout of `main`, Node 24 or newer, at least 15 GB free.
- Modal's tool:
  ```sh
  python3 -m venv ~/clipkit-modal && . ~/clipkit-modal/bin/activate
  pip install --require-hashes -r deploy/modal/requirements-deploy.txt
  ```
- Check: `git status --porcelain` prints nothing; `modal --version` answers. Write down `git rev-parse HEAD`.
- GitHub [F]: protect `main`, CI checks required.

## 2. Cloudflare account [F]

- Add the domain (point its nameservers). Switch on 2FA, **Workers Paid** ($5 a month) and **R2**.
- API token, custom, with an expiry date:
  - Account, Edit: Workers Scripts, D1, Workers R2 Storage, Queues, Cloudflare Pages. Account Settings: Read.
  - This zone: Workers Routes Edit, DNS Edit, Zone Read.
- Check: the zone shows **Active**. Account ID copied (32 characters).

## 3. Turnstile [F]

- One widget per environment, for that environment's host. Copy site key and secret key.
- Check: the widget's host is exactly `DOMAIN`. (Cloudflare's test keys are refused by the script.)

## 4. Resend [F]

- Add the sending domain, add its SPF, DKIM and DMARC records in Cloudflare DNS, tracking **off**. Make a sending key.
- Free plan is 100 mails a day: set `MAIL_DAILY_CAP=90`, or take Pro ($20) before open sign-ups and keep 500.
- Check: the domain shows **Verified**.

## 5. Speech and AI keys [F]

- **Groq** (English speech): key. Settings > Data Controls > **Zero Data Retention on**.
  Ask for higher limits now: the published ones (10 requests a minute, 7,200 audio seconds a day) are too low to launch.
- **Deepgram** (Hindi, Hinglish, and fallback): key. No automatic top-up. (The engine opts out of model training itself.)
- **OpenRouter** (the picking model): key **with a credit limit** (e.g. $10 for staging). Privacy: **"ZDR only"**,
  input/output logging off.
- No Anthropic or Gemini keys for the engine.
- Check: screenshot of the two privacy settings kept; each key shows in its console; a spend limit or alert set where offered.

## 6. Modal account and spend limit [F+C]

- [F] Make the account. Settings > Usage and Billing: set a **workspace budget and spend limit** (e.g. $30 to start).
- [C] `modal token new` (the founder approves in the browser).
- On Starter put `MODAL_MAX_CONTAINERS=250` in both env files.
- Only with a proxy: first `modal environment create staging`; [F] in Modal's dashboard add a secret `clipkit-proxy` with
  `CLIPKIT_YTDLP_PROXY`, in environment `staging` (and later `main`); then `MODAL_PROXY_SECRET=clipkit-proxy` **and**
  `YOUTUBE_PROXY=true` (the two go together, the settings check refuses one without the other). A price other than $4 a GB
  goes in `PROXY_USD_PER_GB`.
- Check: `modal profile current` shows the right workspace; the limit is visible on the billing page.

## 7. Sentry and PostHog [F]

- Sentry: two projects (website: React; API). Website DSN goes in the env file (`SENTRY_DSN`); keep the API DSN for step 12.
- PostHog (optional): pick US or EU, `POSTHOG_KEY` (`phc_...`) and `POSTHOG_HOST`, turn on "discard client IP".
- Check: DSNs and key saved in the password manager.

## 8. Backup key [F+C]

```sh
cd deploy/cloudflare/backup && npm ci --ignore-scripts && node keygen.mjs
```
- Put `~/clipkit-backup.key` in the password manager **and** one offline place. The printed `age1...` line is
  `BACKUP_AGE_RECIPIENT`.
- Check: both copies exist. Without this file the backups are useless.

## 9. Staging settings and resources [F+C]

```sh
cp deploy/cloudflare/env.example deploy/cloudflare/env/staging.env
```
- Fill in: the four Cloudflare lines, Turnstile, Resend (`MAIL_FROM` on the verified domain), `BACKUP_AGE_RECIPIENT`,
  Groq/Deepgram/OpenRouter, Sentry/PostHog, `LOCATION`, `ALERT_EMAIL`, `DAILY_COST_CAP_USD=5`, `SIGNUPS=invite`.
- Leave the R2 keys and the four generated secrets empty.
```sh
./deploy/cloudflare/setup.sh staging            # dry run
./deploy/cloudflare/setup.sh staging --apply    # database, buckets, queue, Pages, DNS, generated secrets
```
- [F] R2 > Manage API Tokens: **Object Read & Write, bucket `clipkit-files-staging` only**. Put both values in
  `R2_ACCESS_KEY_ID` and `R2_SECRET_ACCESS_KEY`.
- [F] Copy the whole env file into the password manager. `SIGNUP_HASH_SECRET` must never change, and `DELETION_NOTE_KEY` only as the incident plan says.
- Check: setup ends with "Set up" or "Done" and no `!` line about DNS; dashboard shows D1 `clipkit-staging`, buckets
  `clipkit-files-staging` and `clipkit-backups-staging`, queue `clipkit-admit-staging`, Pages `clipkit-web-staging`.

## 10. Staging deploy (secrets, engine, migrations, API, backup, website) [C]

```sh
./deploy/cloudflare/go-live.sh staging           # dry run: nothing should be listed as missing
./deploy/cloudflare/go-live.sh staging --apply   # the first image build on Modal takes a while
```
- Check:
  - The end shows four `ok:` lines and `Live: https://...`. (A new domain can need some minutes: run again.)
  - `MODAL_START_URL` and `MODAL_PROBE_URL` are now filled in the env file (copy to the password manager again).
  - Modal dashboard, environment `staging`: app deployed, three secrets `clipkit-store`, `clipkit-ai`, `clipkit-api`.
  - Migrations: set up the helper below, then the list says nothing is left to apply.

Helper for later commands (run from the repository; `ENV=production` later):
```sh
REPO=$PWD; ENV=staging
setting() { sed -n "s/^$1=//p" "$REPO/deploy/cloudflare/env/$ENV.env"; }
wrangler() { CLOUDFLARE_ACCOUNT_ID="$(setting CLOUDFLARE_ACCOUNT_ID)" CLOUDFLARE_API_TOKEN="$(setting CLOUDFLARE_API_TOKEN)" "$REPO/apps/api/node_modules/.bin/wrangler" "$@"; }
wrangler d1 migrations list clipkit-staging --remote -c deploy/cloudflare/.generated/staging/wrangler.api.toml
```

## 11. Zone settings [F]

- SSL **Full (strict)**, Always Use HTTPS, minimum TLS 1.2, DNSSEC.
- **Bot Fight Mode off** (it would block Modal's messages to `/internal/*`).
- One rate-limit rule on `/api/auth/*`. Optional WAF rule on `/internal/admin/*`.
- Notifications: billing and Worker errors to both founders.
- Check: `curl -sI http://<DOMAIN>/ | head -1` is a redirect; `curl -s https://<DOMAIN>/api/health` has `"status":"ok"`.

## 12. Error reports and uptime [F+C]

- [C] `wrangler secret put SENTRY_DSN --name clipkit-api-staging` (founder types the API DSN at the prompt).
- [F] UptimeRobot, every 5 minutes, alerts to both founders:
  1. Keyword monitor `https://<DOMAIN>/api/health`, alert when `"status":"ok"` is **missing**.
  2. HTTP monitor `https://<DOMAIN>/`.
- [C] Details and numbers:
  ```sh
  curl -s -H "Authorization: Bearer $(setting ADMIN_SECRET)" https://$(setting DOMAIN)/api/health
  node tools/admin/admin.mjs staging metrics
  ```
- Check: every health check is `ok`; both monitors **Up**; a UptimeRobot test alert arrives. Next morning the daily
  summary reaches `ALERT_EMAIL`.

## 13. Smoke test on staging, under $1 [F+C]

1. [C] `node tools/admin/admin.mjs staging invite create --uses 5`
2. [F] Sign up on the site with the code, open the emailed link, sign in. Check: mail in the inbox (not spam), 100 credits.
   For the admin page, [C] sets `ADMIN_EMAILS` to your address and deploys; then open `https://<DOMAIN>/admin`.
3. [F] Upload **one real talking video, 3 to 5 minutes, English** (yours to use). Check: the quote is about 20 to 25 credits.
4. [F] Make the clips. Check: they finish, play, have captions, download; note the minutes to first clip.
5. [C] Money:
   ```sh
   wrangler d1 execute clipkit-staging --remote --command "SELECT j.id, j.status, j.estimate_credits AS quoted,
     (SELECT -COALESCE(SUM(delta),0) FROM credit_ledger l WHERE l.job_id=j.id AND l.kind='charge') AS charged,
     (SELECT SUM(cost_microusd)/1e6 FROM job_events e WHERE e.job_id=j.id) AS usd FROM jobs j ORDER BY j.created_at DESC LIMIT 5"
   ```
   Check: `charged` <= `quoted`; `usd` well under 1. **A charge above the quote stops the launch.**
6. [F] Check the Groq, OpenRouter and Modal billing pages against `usd`; no errors in Sentry or the Modal logs
   (kept 1 day on the free plan); the probe answered within 25 s (the quote appeared).
7. [F] One Hindi or Hinglish video of 2 minutes (tests the Deepgram key). Check: Roman-letter captions, Deepgram usage moved.
8. [F] One YouTube link. "Blocked" is expected without a proxy. With a proxy: run one, then compare `charged` with `quoted`
   and the proxy's bill before allowing it in production (known risk: proxy bytes can exceed the quote).
9. [C] Next day: the first backup is in `clipkit-backups-staging`; then do `RESTORE.md`'s restore drill once on staging.

## 14. Before production [F+C]

- Fill `COMPANY` in `apps/web/src/cloud/Legal.tsx`, settle every "To confirm before publishing" note, lawyer reads it
  (including YouTube links). Commit. Check: no `[` placeholders on the privacy and terms pages.
- Security contact in `docs/security/incident-plan.md`, a second person, recovery codes stored; practise one key rotation.
- Groq's higher limits granted; Modal plan and spend limit raised to the launch size; OpenRouter key limit set for production.
- All of step 13 passed.

## Editor flags, each on its own, later [C+F]

Off until the engine that does the work is deployed; the settings check refuses a
flag the engine in the checkout cannot serve. For each: set it in the env file, `go-live.sh <env> --apply` **without**
`--skip-modal`, then try it on staging before production.

- [ ] `EDITOR_ENABLED=true`: make a clip, open it in the editor, the preview plays, a change is kept.
- [ ] `EDIT_RENDERS=true`: export that edit; the new file has the change; the charge is at most the price shown.
- [ ] `AI_EDIT_ENABLED=true` (OpenRouter key and spend limit set): ask for one change; a suggestion comes; the charge is
  at most the price shown.
- [ ] `MOTION_ENABLED=true`: ask for a count or a quote on screen; it shows in the preview and in the export.
- [ ] `CLEAN_ENABLED=true`: edit a video with "Simple (captions + zooms)"; the result has opening words, highlighted
  captions and punch-ins.

## 15. Production [F+C]

- Repeat steps 3 and 9 to 13 with `production`: its own Turnstile widget, R2 token (bucket `clipkit-files`), env file and
  new generated secrets (leave them empty). `ALERT_EMAIL` is required. Set the chosen `DAILY_COST_CAP_USD`. Separate
  provider keys from staging's. Resource names have no `-staging`; Modal's environment is `main`.
- Deploy only from a clean checkout of `main`. Write down the commit.
- Every later release: **deploy the API before the engine**, so that the API that reads the engine's files is never the
  older of the two: `deploy.sh production --apply --skip-modal`, then `deploy.sh production --apply`. (The first deploy of
  all needs the engine first, for its addresses: `go-live.sh` as above.)
- Smoke test: one short video, under $1.
- Then: `node tools/admin/admin.mjs production invite create --uses 5`. `SIGNUPS=open` only after a quiet week.

## Rollback

Stop the damage first, then go back. Use the helper of step 10 with `ENV=production` (staging: add `-staging` to names).

| Problem | Do | Check |
|---|---|---|
| Anything costly or broken: stop new jobs | `wrangler secret put ADMISSION_PAUSED --name clipkit-api` (value `1`) | health with the admin secret says `paused: true`; a new job is refused |
| Sign-ups abused | `SIGNUPS=closed` in the env file, `deploy.sh production --apply` | sign-up refused |
| Running jobs must stop too | `modal app stop clipkit-engine --env main` | no containers; after the stuck-job time the API marks them failed, credits back |
| Bad API | `wrangler rollback --name clipkit-api` | `/api/health` ok, sign in works |
| Bad website | Dashboard > Pages > `clipkit-web` > Deployments > Rollback | old page loads |
| Bad engine (or all three) | `git checkout <last good commit>` then `./deploy/cloudflare/deploy.sh production --apply` | four `ok:` lines, one test job |
| Bad migration or wrong data | `RESTORE.md` A (Time Travel; the bookmark is in `.generated/production/deploy-log.txt`) | rows right, everyone signs in again |
| Database gone or account broken into | `RESTORE.md` B (daily encrypted copy) | same |
| A key leaked | Revoke it at the provider, new one in the env file, deploy; `docs/security/incident-plan.md` | old key refused, a test job works |

To resume: `wrangler secret delete ADMISSION_PAUSED --name clipkit-api`. A deploy does **not** remove it.
Migrations only go forward: rolling code back does not undo them.
