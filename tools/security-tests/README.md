# Security tests

Isolation and abuse tests against the Cloud API (`docs/phase1-plan.md`), checking
`docs/security/phase1-requirements.md`. Node 22 or newer, no packages to install.

```
node tools/security-tests/run.mjs              # against API_BASE_URL (default http://127.0.0.1:8787)
node tools/security-tests/run.mjs 20 50        # only the files whose names contain 20 or 50
node tools/security-tests/run.mjs --mock       # against the built-in mock
node tools/security-tests/run.mjs --self-test  # proves the suite: a good mock passes, each planted hole is caught
node tools/security-tests/scan-secrets.mjs     # keys in tracked files; pass a folder to scan a build
node tools/security-tests/audit-rust.mjs <advisory-db clone> [Cargo.lock]   # Rust advisories without cargo-audit
```

Exit code 0 means everything passed. A missing setting **fails** a test instead of skipping it (`SEC_ALLOW_SKIPS=1` to
skip). Never point it at production: it makes accounts, floods sign-in and deletes things.

## Running it against `wrangler dev` (lane 3)

The API needs the local-only hooks of section 13 of the requirements (`TEST_HOOKS=1`: mail outbox, set-credits, the dummy
Turnstile token, `X-Test-Client-IP`). The suite stands in for Modal on port 8799. In `apps/api/.dev.vars`:

```
TEST_HOOKS=1
APP_URL=http://127.0.0.1:8787
MODAL_START_URL=http://127.0.0.1:8799/start_job
MODAL_PROBE_URL=http://127.0.0.1:8799/probe
MODAL_START_TOKEN=local-made-up-modal-token-000000000000
ENGINE_EVENTS_SECRET=local-made-up-events-secret-0123456789
SIGNUP_HASH_SECRET=local-made-up-signup-hash-secret-000000
DELETION_NOTE_KEY=local-made-up-deletion-note-key-0000
TURNSTILE_SECRET_KEY=1x0000000000000000000000000000000AA
R2_ACCESS_KEY_ID=local-access-key-id
R2_SECRET_ACCESS_KEY=local-secret-access-key
MAX_RUNNING_GLOBAL=1000         # the suite's fake engine never finishes a job
DAILY_COST_CAP_USD=100000       # the event tests report made-up costs; the real cap would pause admission
USER_DAILY_COST_CAP_USD=100000  # the same for one account
NEW_USER_DAILY_COST_CAP_USD=100000
UNPAID_BUDGET_USD=100000        # or an account that cancelled such jobs is refused
SIGNUP_CREDITS_DAILY_CAP=1000000  # the suite makes many accounts
```

```
cd apps/api && npx wrangler d1 migrations apply clipkit --local && (npx wrangler dev > /tmp/api.log 2>&1 &) && cd ../..
SEC_API_DIR=$PWD/apps/api SEC_EVENTS_SECRET=local-made-up-events-secret-0123456789 \
SEC_MODAL_TOKEN=local-made-up-modal-token-000000000000 SEC_LOG_FILE=/tmp/api.log node tools/security-tests/run.mjs
```

| Setting | Default | What |
|---|---|---|
| `API_BASE_URL` | `http://127.0.0.1:8787` | the API |
| `SEC_API_DIR` | none | folder of `apps/api`: the invite code is written into its local D1 (not needed with `SIGNUPS=open`) |
| `SEC_D1_NAME` | `clipkit` | its database name |
| `SEC_ORIGIN` | the API's origin | the site's origin, sent as `Origin` |
| `SEC_INVITE` | `test-invite` | invite code for sign-up |
| `SEC_EVENTS_SECRET` | none | the API's events secret (needed for event tests) |
| `SEC_MODAL_TOKEN` | none | checked against the start call's bearer token |
| `SEC_FAKE_MODAL_PORT` | 8799 | the stand-in Modal; `SEC_FAKE_MODAL=off` to use your own engine |
| `SEC_START_CREDITS` | 1000 | balance given to test accounts |
| `SEC_MAX_EXPIRY_WAIT` | 10 | wait for a link to expire when it lasts at most this many seconds (start the API with `UPLOAD_URL_SECONDS` low to check it) |
| `SEC_LOG_FILE` | none | the API's log, searched for passwords, emails, tokens, signatures |
| `SEC_EXPECT_NO_HOOKS` | off | on a preview: development routes must be absent (run `95-logs` only) |

Run it on a database you can throw away (`rm -rf apps/api/.wrangler`, then apply the migrations): it leaves jobs
"running", which count against the global limit for 30 minutes. If a port is taken (another run on this machine), set
`API_BASE_URL` and `SEC_FAKE_MODAL_PORT` and change the URLs in `.dev.vars` to match.

## What each file checks

| File | Checks |
|---|---|
| `10-auth` | no access without a session; password length; Turnstile; no session or credits before verify; a stranger cannot set up your account; verify and reset tokens work once; cookie flags; sign-out and reset end sessions; no account enumeration |
| `20-isolation` | another person cannot read, list, cancel, finish, delete or make clips from your things; random ids; keys under `u/<userId>/`; presigned links short, unchangeable, expiring |
| `30-uploads` | wrong types and sizes; path tricks in names; scripts and playlists posing as video; bigger than declared; unfinished uploads; YouTube links only, rebuilt |
| `40-credits` | no job without credits; parallel starts cannot overspend; cancel releases once; per-person job cap |
| `50-events` | unsigned, wrong, moved to another job, old, unaddressed, repeated, late and nonsense events; never negative; clips delivered are paid for; the engine is told how long a video was paid for |
| `60-web` | cross-site requests, form posts, CORS, safety headers, errors that show nothing |
| `80-delete` | account deletion; no second welcome grant |
| `90-ratelimit` | the bot check after three wrong passwords, password guessing, spraying, spoofed addresses, mail bombing, sign-up floods |
| `95-logs` | nothing secret in the log; no test hooks outside development |

Not covered here (lanes test them themselves): ffprobe checks and the engine sandbox (U4, E1-E6), prompt injection
(AI1-AI3), the website's headers and rendering (W4-W8), Cloudflare settings.

`mock/server.mjs` is a stand-in for the API used to prove the tests and the load test. It is not the product.
`MOCK_BUGS=idor,replay node mock/server.mjs` runs it alone with holes.
