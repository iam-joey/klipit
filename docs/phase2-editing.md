# Phase 2: editing a finished clip (API built; engine and website to come)

The document is `EditDoc` (`packages/editdoc`, a clip file said by ids). The browser previews it, the AI changes it, and
only Export renders it on the server. One document per finished clip.

## Stored (D1, migration `0010_edits.sql`)

- `edits (id, user_id, job_id, clip, rev, doc_json, mark, ...)`, one for each `(job_id, clip)`.
- `edit_steps (edit_id, seq, by: person|ai, label, patch_json, inverse_json, undone)`: 200 steps and 1 MB of patches at
  most, the oldest go first (the newest always stays).
- One account: 200 edits, and 50 MB of documents and histories together, checked inside the statement that writes.
- Both go with the job's files (30 days) and with the account, and are in the data export.

## API

Exact requests, answers and error codes: `docs/design/edit-api.md`. In short: create from a finished clip, get, delete,
patch with the rev it was made on, undo, redo, render (503 while `EDIT_RENDERS` is not `true`; 422 rather than an export
that leaves something out). The document is made from the clip file and from what was measured of the video
(`video.json`), never from anything the browser says, and every change goes through `packages/editdoc`'s validator.

- Limits: document 1 MB, patch 256 KB, 60 new edits and 1200 writes an hour; asking for a render 120 an hour (refused
  ones included), renders 30 an hour and 100 a day. A render also meets every limit of a job (pause, cost caps, owed
  credits, 5 waiting, 2 running, fair share).
- The engine fetches one stretch of the source, from the first kept moment to the last, so the API refuses to render an
  edit whose stretch is over 15 minutes (422 `too_spread`).
- Credits of a render, held at once: priced as a job (`pricing.ts`) on the longer of that stretch (with 10 s either side)
  and the finished video, plus, for a link while `YOUTUBE_PROXY` is on, the stretch through the proxy. What is charged is
  the cost the engine reports × margin, when the clip is delivered, as for any job.

## Switches

- `EDITOR_ENABLED` (default `false`): the edit routes, and "Edit" on finished clips. Turn on once the engine writes the
  previews below (the editor also works without them, with no picture).
- `EDIT_RENDERS` (default `false`): export. Turn on once the engine renders edits.

## Engine: the preview (to build)

For each clip it makes, the `render` step also writes, under the job's own folder:

- `u/<userId>/j/<jobId>/preview/<n>.mp4`: the whole source picture (not cropped to the clip's frame: the editor frames it
  itself), the source's shape, 480 pixels high (never upscaled), H.264 yuv420p, about 600 kbit/s, AAC mono sound, a key
  frame every second, `+faststart`. From 10 s before the clip's first kept moment to 10 s after its last (the stretch
  already fetched, so a link costs no more through the proxy), within the video.
- `u/<userId>/j/<jobId>/preview/<n>.json`, at most 1 MB:
  `{ "version": 1, "start": 90.0, "end": 190.0, "width": 854, "height": 480, "words": [{ "s": 90.1, "e": 90.4, "text": "Most" }] }`.
  `start` and `end`: the seconds of the source at the video's first and last picture. `words`: the transcript from 30 s
  before the clip to 30 s after, in seconds of the source, spelled as the captions would be (Roman letters), at most 5000
  words of 100 characters.

`grant` for `render` must allow writing both. A preview that cannot be made must not fail the clip. They go with the job's
files after 30 days (the API already removes the whole folder). `GET /api/edits/:id/media` answers the video as a signed
link and the words; `videoUrl: null` when either file is missing.

## Engine: render an edit (to build; `EDIT_RENDERS` stays `false` until it is deployed)

`start_job` for a render has two more fields, and its job is a normal job to the API (same events):

`{ jobId, userId, source, options, videoId?, maxSeconds, r2Prefix, callbackUrl, kind: "edit",
   edit: { sourcePrefix: "u/<userId>/j/<32 hex>/", clip, clipKey: "<r2Prefix>edit.json" } }`

- `maxSeconds` here is how long the finished video may be (not the source): fail `too_long_for_credits` if it would be longer.
- `source` is the original job's (`{type, url}` or `{type: "upload", key}`).
- `deploy/modal`: `check_start` and `JOB_FIELDS` must take `kind` and `edit` (today they are dropped, and the job would run as
  a whole new video: that is why the flag is off). Check `sourcePrefix` is `u/<same userId>/j/<id>/`, `clipKey` is
  `<r2Prefix>edit.json`, `clip` is 1 to 60. The orchestrator runs no fetch, transcript or pick: one `render`, then `finish`.
- `crates/step`, step input `job.kind`, `job.edit` (checked again in the step, as ids and keys are now):
  - `grant` for this render: read `video.json`, `audio`, speakers, `picks.json`, `clips/<clip>.json` under `sourcePrefix`,
    `edit.clipKey`, and the upload; write only `<r2Prefix>clips/1.{json,mp4,jpg}`. Nothing under `sourcePrefix` is written.
  - `render`: the clip file is `clipKey` (already lowered and validated; still through `trusted_clip`). From the original
    `clips/<clip>.json` take what a document cannot say: `patches`, `mature`, `blur_mature`, `post`, `scorecard`,
    `best_moment` (only if it is still inside `kept`), and of `recipe` everything except `name`, `captions.{off,anim,place}`,
    `title.mode`, `ending`, `size` and `cuts`, which are the edit's.
  - Set `planned_for` (this version, the look of the merged recipe) so the person's framing is not planned over; only parts
    whose layout is `auto` are the engine's to choose.
  - Fetch only the needed stretch, as now, and report the proxy's bytes in `usage`. `kept` may not be in source order; the
    stretch from its first moment to its last is at most 15 minutes (fail otherwise).
  - Output is clip 1: events `step_started`/`step_done` `render`, `clip_ready {n: 1, title, seconds}`, `done`, with `usage`.
    `failed` releases the hold.

Before the flag goes on, also fix L3 and L4 of `SECURITY-REVIEW-editdoc.md`: an accepted document can make one export time out
or pass ffmpeg's argument limit.

The editor does not yet add the preview's words to the document when a part is stretched past the clip: until it does,
that stretch has no captions.

## AI edit (engine and step built; API and Modal to wire)

`clipkit-step aiedit` (`crates/engine/src/aiedit/`). The model does not write the patch: it picks from a fixed list of
edits (cut these words, caption style, title, zoom, ...) and names words by number; the engine builds the merge patch and
checks the limits. So it can only touch `video`, `captions`, `title`, `zooms`, `effects`, `look`, `ending` (and unpins
items from a removed segment), never a path, link or asset. A plain "remove the ums / cut the pauses" uses no model.
An answer that does not pass is asked for once more; then the step fails `bad_reply`.

- stdin `{job, instruction, grant}`. `instruction` up to 500 characters. `job` is the usual one: `jobId` and `r2Prefix`
  are the **AI edit job's own** (`u/<user>/j/<jobId>/`), `source` the clip's, `options.language` the clip's if known.
- reads `<r2Prefix>edit.json` (the stored `EditDoc` as it is; instead of the `view.json` designed before), writes
  `<r2Prefix>patch.json` `{patch, summary}`. An empty `patch` means nothing to change; `summary` says why.
- prints `{summary, changed, modelCalls, usage}`.
- Cost: about $0.01 to $0.02 an edit (`anthropic/claude-sonnet-5.5`, low effort; estimated, not measured), at most about
  $0.17; $0 for fillers and pauses. `CLIPKIT_AIEDIT_MODEL` changes the model.

### Modal (`deploy/modal`) needs

1. `sizes.py`: `SIZES["aiedit"] = Size(cpu=0.25, memory=512, limit=1024, timeout=300, containers=10)`,
   `SECRETS["aiedit"] = ("clipkit-ai",)`, and `aiedit` in `SINGLE_USE`.
2. `app.py`: the function `aiedit`, in `STEP_FUNCTIONS` too. `runner.py`: `aiedit` in `AI_STEPS`.
3. `orchestrator.py`: `check_start` takes `kind: "ai_edit"` and `ai: {instruction}` (a string of 1 to 500). Such a job is
   one step: `started`-style events `step_started`/`step_done` with step `aiedit` (add both to `SEQ`), grant
   (`{job, for: "aiedit"}`), run with `{job, instruction, grant}`, then `done`; `failed` with the step's error. Usage:
   the machine's line and `model_usage(result)`. No fetch, cache, render or sweep.

### API (`apps/api`) needs

1. `POST /api/edits/:id/ai {rev, instruction}` → `{jobId, credits}`: job kind `ai_edit`, small hold, the usual admission
   and caps, 30 an hour.
2. Before `start_job`: write the document at `rev` to `u/<user>/j/<jobId>/edit.json`. Send the usual body (`maxSeconds`
   included) with `kind` and `ai`.
3. On `done` of an `ai_edit` job (no new event type), before it is marked done: read `patch.json`. Not empty:
   `applyPatch(doc, patch, {reorder: true})` with the same refusals as `PATCH`, and `toClipFile` must gain nothing
   unsupported; if the rev is still the one sent, write one step `by: "ai"` labelled with the instruction, else fail
   `stale_edit`. Empty: no step. Keep `summary` to show the person. A patch that does not apply fails the job (the engine
   has already had its second try). Then remove the job's files.
4. Credits: real cost × margin on `done`; released on `failed`.

The transcript and the instruction are untrusted text to the model. The most a hostile one can do is a valid, visible,
undoable change to the person's own clip.

## Open (founder)

Uploads are removed after 7 days, so an edit of an uploaded video can be exported only that long; a YouTube link only while
YouTube has it. Keep uploads longer, or keep each clip's stretch of the source for the 30 days?

The `EditDoc` has no caption size, so "bigger captions" can only switch to a caption style with larger text. Add a size
setting to the captions?
