# The engine on Modal

`clipkit-step` (`crates/step`) does one step of a job: `fetch`, `transcript`, `pick`, `render` (one clip), `finish`. JSON goes
in on stdin, JSON comes out on stdout, and files are read and written only in the object store under the keys of
`docs/phase1-plan.md`. This folder puts a job through the steps: on Modal (`app.py`), or on this computer (`local.py`).

| File | What |
|---|---|
| `app.py` | the Modal app: one function per step, `run_job`, the `start_job` endpoint |
| `orchestrator.py` | the order of the steps, the fan-out, second tries, events, cancel |
| `runner.py` | runs one step, stops it under its memory or time limit |
| `events.py` | signs and posts events |
| `sizes.py` | the machine for each step, the cap on containers, compute prices |
| `local.py` | the same job with no Modal account |
| `tests/` | the glue's tests |
| `Dockerfile` | the image the steps run in |

## Run a job on this computer

```
cargo build --release -p clipkit-step
(cd packages/captions && npm ci)
python3 deploy/modal/local.py run job.json       # one job; or `-` for stdin
python3 deploy/modal/local.py serve --port 8790  # a stand-in for start_job
```

`job.json` is the body of `start_job`; leave `callbackUrl` out to only print the events:

```json
{ "jobId": "j1", "userId": "u1", "r2Prefix": "u/u1/j/j1/",
  "source": { "type": "upload", "key": "u/u1/uploads/a1/talk.mp4" },
  "options": { "contentType": "podcast", "maxClips": 8 } }
```

Unless told otherwise a local run uses the fake speech and picker (`CLIPKIT_FAKE_SPEECH`, `CLIPKIT_FAKE_PICKER`: nothing is
paid for) and a folder for the store, `runs/bucket/` (`CLIPKIT_STEP_STORE=fs:/some/folder` for another): put the upload there
under its key. `--parallel` is the number of renders at once, `--logs DIR` keeps each step's engine log, `--quiet` hides the
events. A timing report is printed at the end. Needs ffmpeg, ffprobe, Node and, for links, yt-dlp.

With `serve`, point the API's `MODAL_START_URL` at `http://127.0.0.1:8790` and give both the same `MODAL_START_TOKEN`; events are
signed with `CLIPKIT_CALLBACK_SECRET` (the API's `ENGINE_EVENTS_SECRET`). `run` signs with the same variable.

### With an S3 service instead of the folder

The store the API writes to (R2, MinIO, rustfs, `wrangler dev`'s R2), the same way the cloud does it:

```
export CLIPKIT_STORAGE=s3 CLIPKIT_S3_ENDPOINT=http://127.0.0.1:9000 CLIPKIT_S3_BUCKET=clipkit-files \
       CLIPKIT_S3_ACCESS_KEY_ID=... CLIPKIT_S3_SECRET_ACCESS_KEY=... CLIPKIT_S3_PATH_STYLE=1
```

For `wrangler dev` the endpoint is `http://127.0.0.1:8787/cdn-cgi/local/r2/s3`.

## Who holds what

A step is never given the bucket. The orchestrator asks `clipkit-step grant` for the files one step of one job may use and
hands it those, each as a signed address for that one method (`crates/step/src/grant.rs`). The environment of a step is a
short list (`runner.step_env`): no bucket or API keys anywhere, speech and AI keys only in `transcript` and `pick`, so ffmpeg,
ffprobe and yt-dlp have nothing to leak.

| Modal function | Secrets | Reads |
|---|---|---|
| `fetch`, `render` | none | the person's file or the YouTube video |
| `transcript`, `pick` | `clipkit-ai` | the sound, encoded again by `fetch` |
| `finish` | none | nothing of theirs |
| `run_job` | `clipkit-api`, `clipkit-store` | no video |
| `start_job` | `clipkit-api` | no video |

Step functions have `restrict_modal_access`, a timeout and a memory limit, and (but for `finish`) a container of their own for
each input. Their network is on: Modal can switch a function's network off, not narrow it, and each step needs the store.

Between `transcript` and `pick` the engine's usage files and the models' saved answers go along under the job's prefix, and the
job's spending limit (`CLIPKIT_JOB_MAX_USD`, 3 USD unless set in `clipkit-ai`) is what is left of it.

## Events

Posted to `callbackUrl` with `X-Clipkit-Signature` = hex HMAC-SHA256 of the raw body:

```
{ jobId, ts, seq, type: step_started|step_done|clip_ready|failed|done, step?, clip?, usage?: [{kind,provider,units,costUsd}], error? }
```

`seq` is fixed by what happened (not by when), so a job started twice repeats numbers the API already has. `usage` is only what
that event adds: the API sums it. An answer of `{"cancel": true}` or a 404 stops the job and the renders still going. A source
longer than `start_job`'s `maxSeconds` fails in `fetch` with `too_long_for_credits` (a link before it is downloaded).

## Deploy (needs a Modal account)

1. `pip install modal`, `modal token new`.
2. Three secrets:
   - `clipkit-store`: `CLIPKIT_STORAGE=s3`, `CLIPKIT_S3_ENDPOINT`, `CLIPKIT_S3_BUCKET`, `CLIPKIT_S3_ACCESS_KEY_ID`,
     `CLIPKIT_S3_SECRET_ACCESS_KEY`.
   - `clipkit-ai`: the speech and AI keys (`CLIPKIT_<NAME>_API_KEY`).
   - `clipkit-api`: `MODAL_START_TOKEN`, `CLIPKIT_CALLBACK_SECRET`, `CLIPKIT_CALLBACK_HOSTS` (the API's host name; without it
     no job is taken).
3. `modal deploy deploy/modal/app.py`. The `start_job` URL it prints is the API's `MODAL_START_URL`. At deploy time,
   `CLIPKIT_MAX_CONTAINERS` sets the cap on containers (default 300; 250 on the Starter plan), and `CLIPKIT_PROXY_SECRET`
   names a secret with `HTTPS_PROXY` for the fetches.

The image is built from `Dockerfile` on Modal. If Modal's builder does not take its stages, build it elsewhere, push it to a
registry and deploy with `CLIPKIT_ENGINE_IMAGE=<name>`.

## To check on a real account

- The image builds and a job runs end to end.
- YouTube: it often refuses downloads from data centres. A proxy can be set (above); uploads are not affected.
- The Starter plan allows 250 containers over the whole workspace, under the default cap of 300. 100 people at once need about
  that; the Team plan allows it.
- How long a container takes to start, and the sizes in `sizes.py` against what the steps really use.

## Timings (measured on one 8-core Mac, not on Modal)

A synthetic 75-minute 1080p30 upload, 7 clips of about 38 s, fake speech and picker, other work running on the machine:

| | full settings, one render at a time | fast settings, renders side by side |
|---|---|---|
| whole job, first run | 240 s | 160 s (2 at once) |
| whole job, second run (busier machine) | 316 s | 180 s (4 at once) |

`fetch` took 30 s when it encoded stereo sound and takes 6 to 10 s now (mono 16 kHz). One render with the fast settings is
about 20 s here when nothing else runs, and 70 to 90 CPU-seconds. The test video has no faces, so framing costs more on a
real one. On Modal each render has a machine of its own, so the renders' share of a job is about the slowest clip's time; that
is still to be measured there.

## Tests

```
python3 -m unittest discover -s deploy/modal/tests     # with `modal` and `fastapi[standard]` installed, app.py is tested too
cargo test -p clipkit-step
```
