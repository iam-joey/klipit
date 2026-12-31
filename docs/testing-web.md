# Testing the web app in a browser

`npm run test:e2e` (in `apps/web`) drives the real web UI in a real browser (Chromium, through Playwright) against the real
`clipkit-server`. Nothing is mocked in the page or the server except the two things that cost money or need a big download: the model
that picks clips and the speech-to-text (below).

## Running it

```sh
cd apps/web
npm install
npx playwright install --only-shell chromium     # once: about 220 MB
npm run test:e2e
```

- The browser goes to `PLAYWRIGHT_BROWSERS_PATH` when that is set, otherwise to Playwright's own cache folder
  (`~/Library/Caches/ms-playwright` on a Mac). Only the headless shell is needed (`--only-shell`): about 220 MB, against about 600 MB
  for the full Chromium and its headless shell together.
- `ffmpeg` has to be on the PATH (it makes the 90-second test video, once, in the system's temporary folder).
- The suite builds `dist-web` and `clipkit-server` itself (`npm run build:web`, `cargo build -p clipkit-server`), starts the server on port
  `47861` (`E2E_PORT`) with a token (`E2E_TOKEN`, default `e2e-token`) and a temporary `CLIPKIT_HOME`, and stops it and deletes the home at
  the end. The first run compiles the server, which takes minutes; later runs take seconds to build.
- `E2E_SKIP_BUILD=1` skips the web build (the server is still built; cargo does nothing when it is up to date). `E2E_KEEP=1` keeps the
  temporary home (logs and all) for a look after a failure. `npx playwright test e2e/flow.spec.ts` runs one file.
- Use a `CARGO_TARGET_DIR` that no other checkout builds into. Checkouts that share one target folder overwrite each other's
  `clipkit-server` there, and the suite would then run someone else's server. (The suite copies the program it built to its temporary
  folder right away, but a build of another checkout that is "up to date" in the shared folder can still hand back the wrong one.)

The suite (11 tests) runs in about 3 minutes once the server is built (one browser, one server, one test after another; two of the
tests wait for a real job of about 40 seconds).

## No paid service, nothing of the person's

The test server is started with `CLIPKIT_FAKE_PICKER=1` and `CLIPKIT_FAKE_SPEECH=1`, both test-only switches that do nothing when unset:

- `CLIPKIT_FAKE_PICKER` puts a test model (`crates/engine/src/model/fake.rs`) first among the thinking models. It reads the prompts the
  engine really sends, answers "what kind of video" with podcast, and for each window of the transcript returns one clip built from what
  the window's schema requires (about 40 seconds, from the second sentence). Every other question (names to proofread, titles to check)
  is refused as a busy model would, which the engine copes with. So the real picking code runs: windows, ranking, the checks that drop
  clips, layouts, captions, rendering and export.
- `CLIPKIT_FAKE_SPEECH` (`crates/engine/src/speech/fake.rs`) makes the transcript from a script of distinct sentences timed over the
  length of the sound. The test video is a moving test picture and a tone, so it has no speech to hear.
- `CLIPKIT_FAKE_SLOW_MS` (the suite sets 2500) makes both take a few seconds, so that a job can be looked at while it runs.
- The server also gets `CLIPKIT_SECRET_STORE=file`, a throw-away passphrase and an empty key for every service, so that no key the person
  saved in their Keychain or environment can be read, and exports go inside the temporary home.

## What it covers

| File | Scenario |
|---|---|
| `auth.spec.ts` | No token: the page loads and asks for the token (the page is public, `/api/...` is not); a wrong token brings the screen back saying so; `/?token=` loads the app, sets an HttpOnly cookie and leaves the address clean; pasting the right token gets in. |
| `flow.spec.ts` | Upload by the file chooser, Find clips, progress bars that only move forward, the transcript arriving on the event stream while the job runs, the clips on Results, a clip's video served with `Range` (206) and playing (duration, no error), Export, the Download link answering 200 with `Content-Disposition: attachment`, and the browser's download event. Dropping a file on the page: an upload with a visible progress bar that fills the link box. |
| `routes.spec.ts` | Every page has its own address: Home, then a video found from a file lands on `/videos/<key>` (not `job.<n>` once the key is known), reload keeps it and loads its clips, opening a clip goes to `/clips/<key>.<clip id>`, reload keeps that, Back goes to the video and then Home, Forward comes again; My clips lists the clip as a link and lights up in the sidebar; `/posted`, `/styles`, `/settings`, `/library` by address; an unknown address is "Page not found" with a way home. |
| `screens.spec.ts` | Style Studio on a clip: the preview and the tiles are drawn from the clip's picture (not blank, not black, none failed). Settings: loads, no Show in Finder / updates / logs folder / licence-folder buttons, the folder chooser is the "Folder on the server" dialog. Posted with no Instagram: its empty state, no error. |
| `reload.spec.ts` | Reload in the middle of a job: Results comes back with the job's progress and finishes. Server killed and started again: the page opens a new event stream and hears a job started afterwards, with no reload. |

Every test also fails on any console error, uncaught page error, failed request or 4xx/5xx answer (`fixtures.ts`), unless the test says
that it expects one (a refused token, a server that is down).

## What it does not cover

- Instagram, Meta and YouTube (the suite never reaches them). The Posted screen is only seen with nothing posted.
- The real model's and the real speech model's answers (see above for what the fakes do). That check is done by hand, with Whisper and
  Claude Code on a Mac.
- Other browsers (Safari, Firefox) and phones. Playwright's Chromium plays H.264, which is what the clips are.
- Long videos and many jobs at once.

## Clipkit Cloud UI (`npm run test:e2e:cloud`)

`apps/web/e2e-cloud/` drives the sign-in page and the trimmed Cloud screens in Chromium against `e2e-cloud/mock-gateway.mjs`, a small stand-in for the
gateway and one worker. **It is a mock, not `clipkit-cloud`**: it speaks the contract of `cloud-foundation.md` (`/auth/me|signup|login|logout`, `/api` answering
401 JSON when signed out, `mode: "cloud"` in the settings, a job waiting for a free slot) so the UI can be tested without the Rust crates. A second copy of it
plays a plain `clipkit-server` (no `/auth`, a token on `/api`) to show that the self-hosted token screen is unchanged. Run `npm run build:web` first; set
`PLAYWRIGHT_BROWSERS_PATH` as above and `SHOTS_DIR=<folder>` to save screenshots. 

**Against the real gateway, end to end:** `npm run test:e2e:full` runs the self-hosted suite and then `playwright.full.config.ts` (`e2e-full/`). It builds the web
UI and `clipkit-cloud` + `clipkit-server` (`E2E_SKIP_BUILD=1` skips that), copies the binaries to a scratch folder and starts the REAL gateway on 127.0.0.1:47880 with
real ffmpeg, `CLIPKIT_FAKE_SPEECH=1` and the real Anthropic provider pointed (`CLIPKIT_ANTHROPIC_BASE_URL`) at `e2e-full/fake-anthropic.mjs` on 47881, a local
stand-in for the API (nothing leaves the machine; `GET /_stats` shows what it was asked). Seven serial tests: sign up with an invite (100 credits), upload a 2 minute
video, the estimate on the button, live progress, clips; Settings, Credits history that adds up; open a clip, chat, change the style, export, download and check the
mp4 with ffprobe; a second user sees nothing of the first; credits taken to zero with `clipkit-cloud credits grant` refuse a job in plain words; sign out and in. Set
`FULL_REUSE=1` to use a stack already running, `E2E_KEEP=1` to keep the scratch folder. The self-hosted path (token gate, upload, find clips, export, download) is in
`e2e/`.

## The Cloud website (`npm run test:e2e:phase1`)

The website of `docs/phase1-plan.md` (`apps/web/src/cloud/`) is a second entry of the same Vite project. The self-hosted app is not part of it.

```sh
npm run dev:cloud        # http://localhost:5173, /api proxied to apps/api on 127.0.0.1:8787 (CLIPKIT_API to change)
                         # add ?mock to the address to work without any API (accounts and links are printed in the console)
npm run build:cloud      # dist-cloud, with the Cloudflare Pages `_headers` file
npm run test:e2e:phase1  # needs ffmpeg and the Playwright headless shell, as above; no Rust build
```

Build settings (all public values; a feature is off when its setting is empty): `VITE_TURNSTILE_SITEKEY`, `VITE_POSTHOG_KEY`, `VITE_POSTHOG_HOST`,
`VITE_SENTRY_DSN`, `VITE_API_BASE` (only if the API is not on the site's own address), `VITE_FILES_ORIGIN` (R2's address, for the security headers).
`build:cloud` fails without `VITE_TURNSTILE_SITEKEY` and `VITE_FILES_ORIGIN` (`https://<account id>.r2.cloudflarestorage.com`); the browser tests build
without the key, with `CLIPKIT_TEST_BUILD=1`.

`e2e-phase1/server.ts` builds the site twice (without and with analytics keys), serves it with its `_headers`, answers `/api` with the mock of the
contract (`src/bridge/cloudMock.ts`, also used by vitest) and stands in for R2 on a second origin, so presigned part uploads cross origins as they will.
`SHOTS_DIR=<folder>` saves screenshots; `E2E_SKIP_BUILD=1` reuses the last builds.

**Against a local `apps/api`** (not the mock): `PHASE1_API=local npm run test:e2e:phase1`. It starts the API as `apps/api/README.md` does (after
`npm install` there): a throwaway local database and bucket, `wrangler dev` on 8787 with the made-up settings of `.dev.vars.example` and
`TEST_HOOKS=1`, and `npm run fake` on 8799; those two ports must be free. `PHASE1_API_DIR` points at another checkout of the API.
`PHASE1_API_URL` uses one that is already running instead (the site is then on `http://localhost:5173`, the API's default `APP_URL`; the API
needs `TEST_HOOKS=1` and an invite `BETA-1`, or `PHASE1_INVITE`). The upload-fault, cancel and analytics tests only run against the mock, and the fake engine's clips are not playable, so that check is
skipped.
