# Load test

Many people at once: each signs in, uploads a video or pastes a link, waits for the clips and downloads them. Reports the
waits (p50, p95, max) and passes or fails against the plan's targets. No dependencies, Node 22 or newer, no real AI,
speech service or video work.

```
node tools/loadtest/loadtest.mjs --mock --time-scale 0.05      # 100 people against the built-in mock, under a minute
SEC_API_DIR=$PWD/apps/api SEC_EVENTS_SECRET=... node tools/loadtest/loadtest.mjs --time-scale 0.05   # against wrangler dev
```

Exit code 0 only when all targets pass:

- nobody waits more than 600 s (real-engine time) from "make clips" to the last clip;
- no job fails or gets stuck;
- every clip downloads;
- no engine event is refused.

"First clip in about a minute" is reported, not judged.

## Options

| Option | Default | What |
|---|---|---|
| `--users` | 100 | 1 to 1000 |
| `--ramp` | 30 | seconds (real-engine time) over which they arrive |
| `--mix` | 0.5 | share that uploads; the rest paste a link |
| `--edit` | 0 | share that uploads a recording for "Edit my video" with motion graphics (needs `EDITOR_ENABLED`, `MOTION_ENABLED` and an engine that knows it: `modal_sim.py`); `--mix` splits the rest |
| `--clips` | 10 | clips per video |
| `--containers` | 100 | how many machines the pretend engine has: set it to the Modal limit of the plan |
| `--time-scale` | 1 | 0.05 = the pretend engine runs 20 times faster; times are reported as if at 1 |
| `--max-wait` | 600 | the target, seconds |
| `--fail-rate` | 0 | share of jobs the engine fails |
| `--file` | made-up bytes | a real video to upload (needed with a real engine) |
| `--size-kb` | 64 | size of the made-up upload |
| `--external-engine` | off | use the API's own engine (lane 2's local runner) instead of the pretend one |
| `--no-download` | off | the engine writes no files (`modal_sim.py`): downloads are not tried or judged |
| `--engine-port` | 8799 | where the pretend engine listens |
| `--json file` | | the report as JSON |

## Against `wrangler dev`

`apps/api/.dev.vars` as in `../security-tests/README.md` (`TEST_HOOKS=1`, `MODAL_START_URL=http://127.0.0.1:8799/start_job`,
`MODAL_PROBE_URL=http://127.0.0.1:8799/probe`, `ENGINE_EVENTS_SECRET`, `MODAL_START_TOKEN`), plus, for a load run:

```
MAX_RUNNING_GLOBAL="1000"        # or what you want to test
DAILY_COST_CAP_USD="100000"      # the pretend jobs report about 0.30 USD each
```

For working download links, give the pretend engine the local bucket (made-up keys from `wrangler.toml`):
`SIM_S3_ENDPOINT=http://127.0.0.1:8787/cdn-cgi/local/r2/s3`.

The pretend engine also runs alone (`node tools/loadtest/engine-sim.mjs`) for hand testing the website and the API.

## The pretend engine

One container per step, first come first served, `--containers` in all. Seconds per step: cold start 5, fetch 20,
transcript 30, pick 45, each render 60, finish 3 (±20%). **These are guesses** for about an hour of podcast; replace them
in `STEP_SECONDS` (`engine-sim.mjs`) with what lane 2 measures on Modal. A pass here says the API and the queue can do it,
not that the real engine is fast enough.

## The real orchestrator over pretend containers (`modal_sim.py`)

`engine-sim.mjs` has one pool of containers and an hour-long video for everybody. `modal_sim.py` runs each job through the
real `deploy/modal/orchestrator.py`, with one pool for each function as large as `sizes.SIZES` says, `probe` and
"Edit my video" included, and adds up what each job would cost. It needs Python and nothing else.

```
MODAL_START_TOKEN=... CLIPKIT_CALLBACK_SECRET=... python3 tools/loadtest/modal_sim.py --port 8962 --time-scale 0.2 --json sim.json
API_BASE_URL=... node tools/loadtest/loadtest.mjs --external-engine --no-download --time-scale 0.2 --edit 0.6 --mix 0 --max-wait 2400
```

The API needs `EDITOR_ENABLED`, `MOTION_ENABLED` and `YOUTUBE_PROXY` true, and the daily cost caps raised
(`node scripts/dev-stack.mjs --no-engine --test-hooks --var ...` starts one). Give both the same `--time-scale`.

Its step times are **not measured on Modal**: they come from real engine runs with the timed stand-ins on an Apple M-series
core, the CPU doubled: a clip 260 CPU-seconds on Modal, an edit 6 for each second of the finished video, with motion
graphics, and about 1.3 s of wall time. An edit long enough to be rendered in pieces is put through its pieces, sound,
preview and join (the rates are in `modal_sim.py`). `CLIPKIT_MODAL_PLAN` picks the plan's caps.

## Why a Node script and not k6 or autocannon

Looked at 2026-12-31:

- **k6** (https://grafana.com/docs/k6/) is strong at load, but is a separate binary to install, its scripts do not run on
  Node, so it could not share the API client with the security tests, and the pretend engine would still be Node.
- **autocannon** (https://github.com/mcollina/autocannon) measures HTTP request rates. It can chain requests, but a
  journey that uploads parts, polls until a job ends and measures minutes of waiting is not what it is for.
- **This script** needs nothing installed (disk is tight), is about 300 lines, reuses the tested client, and measures what
  we are judged on: each person's wait. 1,000 people polling every 2 s is about 500 requests a second, which Node handles.

For a later test of the deployed site's raw capacity from many places, use k6.

## Reading the results

- On one laptop the test, the API and the pretend engine share the CPU: API times are not production times. `wrangler dev`
  is one process; its limits are not Cloudflare's.
- `ECONNRESET` under "problems" with 1,000 users is macOS refusing connections on a local server (its queue is 128); they
  are retried.
- With a small `--time-scale`, HTTP time does not shrink, so it is counted as if 1/scale longer. Use 0.2 or 1 for the
  final numbers.

## Measured 2026-12-31 against `apps/api` in `wrangler dev`

100 people, 10 clips each, 300 pretend containers, `--time-scale 0.2`, on the Mac mini:

| API commit | `MAX_RUNNING_GLOBAL` | done | all clips p50 / p95 / max | result |
|---|---|---|---|---|
| 4df1313 | 10 (the default) | 90 of 100, 10 gave up after 30 min | 976 / 1767 / 1780 s | FAIL |
| 4df1313 | 200 | 100 of 100, 1,000 clips downloaded | 333 / 373 / 382 s | PASS |
| 42e175f | 200 | 100 of 100, 1,000 clips downloaded | 318 / 375 / 384 s | PASS |

So the global limit must be at least the number of people expected at once. The default was still 10 at 42e175f, and so
was `DAILY_COST_CAP_USD=25`, which at about 0.30 USD a job stops new jobs after some 80 a day. Both runs that pass raised
the cap. The pretend engine's step times are guesses.

## Capacity, by the numbers above

100 people with 10 clips each are 1,000 renders of about 60 s. With 100 containers that alone is 10 minutes, and the run
fails (about 13 minutes worst wait); with 200 containers it passes (about 8 minutes worst). The levers: more containers,
faster renders, or more than one clip per container.
