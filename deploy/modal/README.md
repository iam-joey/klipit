# The engine on Modal

`clipkit-step` (`crates/step`) does one step of a job: `fetch`, `transcript`, `pick`, `render` (one clip), `finish`, and
`probe`, which looks at a video before there is a job. JSON goes in on stdin, JSON comes out on stdout, and files are read and written only in the object store under the keys of
`docs/phase1-plan.md`. This folder puts a job through the steps: on Modal (`app.py`), or on this computer (`local.py`).

| File | What |
|---|---|
| `app.py` | the Modal app: one function per step, `run_job`, the `start_job` and `probe` endpoints |
| `orchestrator.py` | the order of the steps, the fan-out, second tries, events, cancel |
| `runner.py` | runs one step, stops it under its memory or time limit |
| `events.py` | signs and posts events |
| `sizes.py` | the machine for each step, the cap on containers, compute prices |
| `veena.py` | the voice of a video from an idea, on a GPU |
| `local.py` | the same job with no Modal account |
| `tests/` | the glue's tests |
| `Dockerfile` | the image the steps run in |
| `Dockerfile.cross` | only for building that image on an ARM computer |

## Run a job on this computer

```
cargo build --release -p clipkit-step
(cd packages/captions && npm ci)
python3 deploy/modal/local.py run job.json       # one job; or `-` for stdin
python3 deploy/modal/local.py serve --port 8790  # stands in for start_job and probe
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

With `serve`, point the API's `MODAL_START_URL` at `http://127.0.0.1:8790` and `MODAL_PROBE_URL` at
`http://127.0.0.1:8790/probe`, and give both sides the same `MODAL_START_TOKEN` (unset, a random one is made and printed);
only requests with `Host: 127.0.0.1:<port>` or `localhost:<port>` are answered. Events are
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
hands it those, each as a signed address for that one method, good for an hour (`crates/step/src/grant.rs`). The environment
of a step is a short list (`runner.step_env`): no bucket or API keys anywhere, speech and AI keys only in the steps that call them,
(Groq's, Deepgram's and OpenRouter's, and no other's), the YouTube proxy only in `fetch`, `render` and `probe` of a link. In the image a step runs as user 10001, and the
Python process that holds the secrets is closed to it (not dumpable, another user).

**A step that reads a stranger's media is not trusted.** It may have been taken over by it, so the orchestrator takes what it
says only within limits: at most `maxClips` renders, numbered as asked; a clip's key and number are the job's, never the
step's; speech and AI costs only from the steps that call them; proxy bytes capped and priced here. The next step checks
`video.json` again (no paths out of the work folder; the source link is the job's signed one), and measures the sound itself:
what is transcribed is cut at what the job paid for (`maxSeconds`, at most 4 hours), whatever a file's header claims.

| Modal function | Secrets | Reads |
|---|---|---|
| `fetch`, `render` | the proxy, when named | the person's file or the YouTube video |
| `transcript`, `pick` | `clipkit-ai` | the sound, decoded and encoded again by `fetch` |
| `aiedit` | `clipkit-ai` | a clip's edit document and the person's instruction: text only |
| `clean` | `clipkit-ai` | a whole recording's transcript: text only |
| `broll` | `clipkit-ai`, `clipkit-stock` | a clip's edit document and the gallery's list; it downloads stock video |
| `hooks` | `clipkit-ai` | a clip's edit document: text only |
| `finish` | none | nothing of theirs |
| `script`, `say`, `voice` | `clipkit-ai` | the person's idea or approved script: text only |
| `speak` | none | the lines to read aloud |
| `pictures` | `clipkit-ai`, `clipkit-fal` | the script; it calls fal.ai and takes its pictures |
| `probe_video` | the proxy, when named | what a YouTube page says of a video, or the person's upload |
| `run_job` | `clipkit-api`, `clipkit-store` | no video |
| `start_job` | `clipkit-api` | no video |
| `probe` | `clipkit-api`, `clipkit-store` | no video |

Step functions have `restrict_modal_access`, a timeout and a memory limit, and (but for `finish`) a container of their own for
each input. A step is stopped with everything it started, and may answer with 8 MiB at most.

### The shared cache

One YouTube video is fetched and heard once for everyone. Only `clipkit-step cache`, run by the orchestrator where no media
is opened, reads or writes `cache/`; no step is granted any key of it.

```
cache/yt/<id>/video.json        what the video is, and the hash of its sound
cache/yt/<id>/transcript.json   the hashes of the words said in that sound
cache/yt/<id>/blob/<sha256>     the files, named by what is in them
```

Each is written only when absent (`If-None-Match: *`), checked by its hash when read, and holds nothing of a user. (The
contract's `cache/yt/<videoId>/{audio,transcript.json}` is this layout.)

Between `transcript` and `pick` the engine's usage files and the models' saved answers go along under the job's prefix, and the
engine counts the job's spending limit from those files, so each step is given the whole of it (`CLIPKIT_JOB_MAX_USD` in
`clipkit-ai`; 3 USD when not set). A step saves them while it works, and `clipkit-step spent` tells what a killed one had
used. Every step runs with `CLIPKIT_MODE=cloud`, on Modal and here.

Every program a step starts (ffmpeg, ffprobe, yt-dlp, Node) inherits only `PATH`, `HOME`, `TMPDIR`, the locale and
the certificate file (`crates/step/src/env.rs`), so the ffmpeg that reads a job's sound in `transcript` and `pick` has no key.

### The size of what a job stores

A signed PUT address cannot limit what is put there. After each step, and when the job ends, the orchestrator runs
`clipkit-step sweep`: it lists the job's files, removes what is larger than the paid length can need (`sweep.rs`), and the
job then fails. It fails too (`service_down`) when the look itself cannot be had, after three tries. The size found is told once as `usage` of kind `storage`, in GB. An address lives for an hour, so a taken-over
step could still put a file after the job's last sweep; R2's lifecycle rule removes it with the job's files.

### Accepted risks (Phase 1)

- **The parsing steps keep the network on** (security E1/E8): each needs the store, and Modal can only switch a function's
  network off, not narrow it. A step taken over has its own job's addresses for an hour and, for a link, the proxy password:
  set a spend limit at the proxy. Modal Sandboxes with outbound rules are the follow-up.
- **A `fetch` taken over by a YouTube file can spoil the shared copy of that one video** (not another's). It takes an
  exploit carried in YouTube's own encoding, and `cache/` is deleted after 30 days. On a report, delete `cache/yt/<id>/`.

Also open: who asks `probe` about an upload is checked against the key only when the body has `userId` (the API checks
ownership itself); `start_job` and `probe` count calls per container (200 at once, 120 a minute), Modal proxy auth is not used.

## Before a job: `probe`

`POST <probe>` with `Authorization: Bearer <MODAL_START_TOKEN>` and `{ "source": { "type": "youtube", "url" } }` (or
`{ "type": "upload", "key" }`) answers `200 { durationSeconds, title, width, height }` (any but the first may be missing) or
`422 { code }`: `blocked`, `private`, `subscribers_only`, `age_restricted`, `geo_blocked`, `live_stream`, `not_found`,
`not_a_video`, and for an upload also `bad_file` and `no_speech`. A request that makes no sense is `400`; anything else that
goes wrong, or more than 22 s, is `503 { code: "service_down" }`. Nothing is downloaded: yt-dlp reads what is said of a link,
ffprobe looks at an upload through a signed address. A video over 4 hours is answered with its length, and the API refuses it.

`start_job` also takes `videoId` and leaves it unused: the cache goes by the id in `source.url`, which is the one downloaded,
and nothing is filed under it unless the download really was that video.

## The editor: previews and edit renders

`docs/phase2-editing.md` has the contract. Every clip's `render` also leaves `preview/<n>.mp4` (the source picture round the
clip, 480 high) and `preview/<n>.json` (the words round it), and the cleaned sound
`preview/<n>.voice-{light,strong}.m4a`; one that cannot be made is only logged. A `start_job` with
`kind: "edit"` and `edit: { sourcePrefix, clip, clipKey }` runs one `render` of the edited clip file and then `finish`, with
the same events. `maxSeconds` is then the longest the finished video may be (the end card and opening moment a clip's style
adds are not counted). Its machine goes by what the trusted step `weigh` finds in the edit (`edit_machine`), and a second
try is on the big one. `kind: "ai_edit"` with `ai: { instruction }` is one step, `aiedit`; `kind: "broll"` is one step, `broll`;
`kind: "hooks"` is one step, `hooks`.
`kind: "edit_full"` with `autoEdit: { strength, format }` ("AI edit my video", uploads only) is `fetch`, `transcript`,
`clean`, one `render` on `render_big`, `finish`. Any other `kind` is refused. An edit's `assets` are passed to its render
only when each is that person's own key.

## A video from an idea

Off unless the app is deployed with it (see "Deploy"). `docs/phase3-faceless.md` has the contract. `kind: "faceless_script"` is one step, `script`, which writes `script.json`.
`kind: "faceless"` reads the approved `script.json` and is told of as three steps:

| told as | what runs |
|---|---|
| `voice` | `say` (every text judged; what the voice reads), `speak` (Veena on a GPU, `veena.py`), `voice` (joined, levelled, word times) |
| `pictures` | `pictures`: every description judged, then fal.ai Z-Image Turbo, one a line |
| `render` | `render`: the pictures moving gently, the voice, captions, "Made with AI" in the corner and in the file; then `clip_ready` for clip 1 |

Both kinds come with `maxUsd`. Each step is told what was spent (`spentUsd`) and refuses (`spend_limit`) what would pass it;
`speak` is given no more GPU seconds than what is left pays for, and is not started with under 90. The render may run as long as what is left pays for, and no less than 240 s. A failed job tells what
was used; the API gives the credits back. `usage` of kind `pictures` (provider `fal`) is $0.005 a picture asked for.

The voice's container keeps the model for the next job (`scaledown_window` 20 s; it runs only our code, on up to 15 short
lines). Its weights are in its image at pinned revisions and it fetches nothing. A first call includes the model's load in
its seconds; the 20 s it waits idle are not counted.

Fakes (`local.py` sets them): `CLIPKIT_FAKE_PICKER` (the script and the judge), `CLIPKIT_FAKE_VOICE` (a hum for each word, in
place of `speak`), `CLIPKIT_FAKE_PICTURES` (a drawn landscape). "refuse me" in a text makes the fake judge refuse it, "flag me"
in a picture description makes the fake painter flag it.

## Events

Posted to `callbackUrl` with `X-Clipkit-Signature` = hex HMAC-SHA256 of the raw body:

```
{ jobId, ts, seq, type: step_started|step_done|clip_ready|failed|done, step?, clip?, usage?: [{kind,provider,units,costUsd}], error? }
```

A clip's `render` starts as soon as `pick` tells of the clip, so `clip_ready` events may come before `step_done pick`. When
`pick` fails for good after renders were started, those are delivered and the job ends `failed` with the code `partial`.

`seq` is fixed by what happened (not by when), so a job started twice repeats numbers the API already has. `usage` is only what
that event adds: the API sums it. An answer of `{"cancel": true}`, a 404, 401 or 403 stops the job, the picking and the renders still going.
What ran and had not been told of then goes in one last `failed` event (`cancelled`), which the API only counts.
`start_job` needs `maxSeconds`; a source longer than it fails in `fetch` with `too_long_for_credits` (a link before it is
downloaded). `usage` of kind `proxy` is in GB, priced at `CLIPKIT_PROXY_USD_PER_GB` (4 when not set). A link's `fetch` or `render` that
fails or is stopped is billed what was seen to arrive, and at least 5 MB; a machine Modal gave up on, or a render stopped by
a cancel, only the 5 MB. The engine counts every try of every download through the proxy, whether or not it worked.
A link's part of the video is downloaded once for a job: `render` keeps it as `parts/<n>.mp4` with `parts/<n>.json`, and a
render run again, or the export of an edit of clip `<n>`, takes it from there at no proxy cost.

## Compute cost

Every run of a step adds a `usage` line `{ kind: "compute", provider: "modal", units: <seconds>, costUsd }`, the failed and
second tries too, so the API's cost caps count the machines as well as speech and AI. The runner measures the step's
seconds, the CPU-seconds of the step and of what it started (ffmpeg, Node, yt-dlp) and the most memory it was seen to hold.
The price is Modal's list price (`sizes.py`: $0.0000131 a core-second, $0.00000222 a GiB-second) on what was asked for or
what was used, whichever is more:

```
max(cpu asked x seconds, CPU-seconds) x core price + max(memory asked, most held) x seconds x GiB price
```

A CPU-second on Modal is one of a vCPU and its price is for a physical core (two vCPUs), so a busy step is counted up to
twice over: on the safe side for a cap. A step Modal gave up on is charged the time waited, up to its timeout.

Not counted: container start-up and image load, the orchestrator and web containers and the steps it runs itself
(`cache`, `spent`, `sweep`, `grant`), `probe` (the API counts it on its own), a step still running when a job is cancelled other than `pick` and `render`,
and the CPU of what a stopped step had started (the machine asked for is still counted).

### Estimate for a podcast (not yet measured on Modal)

From the Mac timings below, taking a Modal render to be 90 s and 180 CPU-seconds on 2 cores and 3 GiB (over twice the Mac's),
and guessing the steps that mostly wait on the network:

| step | 1 hour, 10 clips | cost | 2 hours, 15 clips | cost |
|---|---|---|---|---|
| fetch (1 core) | 120 s | $0.002 | 240 s | $0.004 |
| transcript (1 core) | 90 s | $0.001 | 150 s | $0.002 |
| pick (0.5 core) | 180 s | $0.002 | 300 s | $0.003 |
| renders (2 cores each) | 10 x 90 s | $0.030 | 15 x 90 s | $0.044 |
| finish (0.25 core) | 10 s | under $0.001 | 10 s | under $0.001 |
| **compute in all** | | **about $0.035** | | **about $0.055** |

A source above 1080p renders on `render_big` (4 cores, 8 GiB): about $0.07 and $0.10. Speech, AI, the proxy and storage
are lines of their own and are not in these. Replace the guesses with the `compute` lines of the first real jobs.

## Deploy (needs a Modal account)

1. `pip install --require-hashes -r deploy/modal/requirements-deploy.txt`, `modal token new`.
2. Four secrets (and `clipkit-fal` for videos from an idea, step 4):
   - `clipkit-store`: `CLIPKIT_STORAGE=s3`, `CLIPKIT_S3_ENDPOINT`, `CLIPKIT_S3_BUCKET`, `CLIPKIT_S3_ACCESS_KEY_ID`,
     `CLIPKIT_S3_SECRET_ACCESS_KEY`.
   - `clipkit-ai`: the speech and AI keys (`CLIPKIT_<NAME>_API_KEY` for Groq, Deepgram and OpenRouter).
   - `clipkit-stock`: `CLIPKIT_PIXABAY_KEY`, `CLIPKIT_PEXELS_KEY` (may be empty; b-roll then finds only gallery footage).
   - `clipkit-api`: `MODAL_START_TOKEN`, `CLIPKIT_CALLBACK_SECRET`, `CLIPKIT_CALLBACK_HOSTS` (the API's host name; without it
     no job is taken).
3. `modal deploy deploy/modal/app.py`. The `start_job` and `probe` URLs it prints are the API's `MODAL_START_URL` and
   `MODAL_PROBE_URL`. At deploy time,
   `CLIPKIT_MODAL_PLAN` (`starter`, the default, or `team`) sets the cap on containers and how many each function gets: 250
   on Starter (70 for clips' renders, 70 for the pieces of edits) and 500 on Team (188 and 120). `CLIPKIT_MAX_CONTAINERS`
   sets another cap, at most the plan's limit (Starter 250, Team 10,000: https://modal.com/pricing). `CLIPKIT_PROXY_SECRET`
   names a secret with `CLIPKIT_YTDLP_PROXY` (and any other `CLIPKIT_YTDLP_*` of `docs/integrations/youtube-fetch.md`) for
   what asks YouTube (the fetches, the renders and `probe_video`).
4. Videos from a typed idea, only when wanted: make the secret `clipkit-fal` (`CLIPKIT_FAL_KEY`) and deploy with
   `CLIPKIT_FACELESS=1 modal deploy deploy/modal/app.py`, before turning on the API's `FACELESS_ENABLED`. That adds `script`,
   `say`, `speak` (with the voice's GPU image), `voice` and `pictures`. Their containers (23 at the most) are their own,
   on top of that cap, so the renders keep theirs: where the plan's limit counts (250 on Starter), set
   `CLIPKIT_MAX_CONTAINERS=227`. Without `CLIPKIT_FACELESS=1` none of it is deployed, no `clipkit-fal` is needed, and `start_job`
   refuses those jobs. A later deploy without it takes them away again, so keep it in the deploy command.

### A long edit is rendered in pieces

A recording made tight whose video is about two minutes or more is cut into pieces of about 75 s (10 at most), where it
is cut anyway or between two words, never within a word or a motion graphic (`crates/engine/src/export/split.rs`). The step `weigh` says how many; then the
orchestrator runs, side by side, each piece's pictures on `segment`, the sound of the whole video and the editor's preview
on `render`, and then a join that copies the pictures and the sound into one file and runs the export's checks. The sound
is one mix from end to end, so a join of pictures is never heard, and is read from the upload at its full quality. A
recording whose picture stops early is ended there before it is cut up (`fetch` measures where that is), as a render in one
ends it. The words a video opens with, and a title that does not stay on, are drawn by the first piece only. A link, a short
video and a clip file with an opening, an end card, a logo, a fade or music are rendered whole, as before.
A piece's signed addresses are good for 5 hours, longer than the orchestrator runs. A job that is cancelled stops its
pieces at once, counts their machines by the clock, and `sweep` removes what they left.

While a job runs the orchestrator posts a `heartbeat` event every 5 minutes, so that one waiting for a container is not
taken for dead (`STUCK_JOB_MINUTES`).

The image is built from `Dockerfile` on Modal. If Modal's builder does not take its stages, build it elsewhere, push it to a
registry and deploy with `CLIPKIT_ENGINE_IMAGE=<name>`.

### Building the image

On x86-64 (Modal does this):

```
docker build -f deploy/modal/Dockerfile --platform linux/amd64 -t clipkit-engine:local .
```

On an ARM computer under qemu emulation the Rust stage may not build (seen with Colima's qemu 7.0: the linker crashes).
Cross-compile the program first; the other stages build emulated:

```
docker buildx build --platform linux/amd64 -f deploy/modal/Dockerfile.cross -t clipkit-step-program --load .
docker buildx build --platform linux/amd64 --build-context build=docker-image://clipkit-step-program \
  -f deploy/modal/Dockerfile -t clipkit-engine:local --load .
```

Measured on an Apple Silicon Mac (a VM of 4 cores and 8 GiB, qemu), 2027-01-01:

- Size: 338 MB to pull, 917 MB unpacked: ffmpeg and its libraries 448 MB, Python packages 127 MB, Node 125 MB, the
  Python base 120 MB, `clipkit-step` 61 MB, captions 37 MB.
- Time, nothing cached: about 13 minutes (the program 8, of which the Rust compile 7; the rest 5).
- Every subcommand answers `--help`; ffmpeg 7.1 has `lut3d`, `drawtext` and `libx264`; the caption fonts, styles and
  stickers are in `/opt/clipkit/captions`, the 7 looks are inside the program.
- No layer holds a sound or video file, a `.env` or key file, or a key of ours (what looks like one is in the code of
  yt-dlp, its crypto library and GnuTLS). No compiler or build tool. `pip` stays, as Modal asks for it.
- The image's user is root because Modal always starts containers so; steps run as user 10001, and no program is setuid.

- One upload job (150 s of 720p, one clip made) ran to `done` in 16 minutes, 15 of them the emulated render: not a guide
  to Modal's times.

A job against the image, with fake speech and picker and no network (put the upload in a folder that user 10001 can write):

```
docker run --rm --network none -v "$PWD/deploy/modal:/repo/deploy/modal:ro" -v /tmp/clipkit-bucket:/tmp/bucket \
  -e CLIPKIT_STEP_STORE=fs:/tmp/bucket -e CLIPKIT_FAKE_SPEECH=1 -e CLIPKIT_FAKE_PICKER=1 \
  -v /tmp/clipkit-job.json:/tmp/job.json:ro clipkit-engine:local python3 -B /repo/deploy/modal/local.py run /tmp/job.json
```

### Pins

The image's base images are pinned by digest, Debian by the day of its archive (`DEBIAN_SNAPSHOT`), Python packages by hash
(`requirements-*.txt`, made from `requirements-*.in` by the command at the top of each), the voice's weights by revision
(`veena.py`), esbuild and npm packages by lockfile,
crates by `Cargo.lock`. `Dockerfile.dockerignore` lets in only what the image copies. To move a pin, change it, then:

```
uvx pip-audit --require-hashes --disable-pip -r deploy/modal/requirements-engine.txt   # and -web, -deploy
(cd deploy/modal/esbuild && npm audit)
```

## To check on a real account

- The voice has never run on a GPU: the image of `speak` builds, Veena reads Hindi, Hinglish and English well in it, its
  seconds per video, and whether 20 s of idle and the model's load make the GPU part cost what `compute_cost` says.
- The image builds on Modal and a job runs end to end there (done on this computer only, see "Building the image").
- YouTube: it often refuses downloads from data centres. A proxy can be set (above); uploads are not affected.
- Modal takes `Dockerfile.dockerignore`, and a step there can switch to user 10001.
- An edit in pieces (below) has never run on Modal: its times are from stand-ins.
- How long a container takes to start, and the sizes in `sizes.py` against what the steps really use.
- `probe` inside the API's 25 s: it may need two containers to start (`probe`, `probe_video`). If it is too slow, keep one of
  each warm (`min_containers=1`, which is paid for while idle).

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
