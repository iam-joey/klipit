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
  the cost the engine reports × margin, when the clip is delivered, and at most what was held, as for any job.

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

Also needed from the engine later, for the editor itself: a small preview video of each clip's stretch, and the transcript
words 30 s either side of it. Until then a part that is stretched past the clip has no captions.

## AI edit (engine, step and API built; Modal to wire; `AI_EDIT_ENABLED` stays `false` until then)

`clipkit-step aiedit` (`crates/engine/src/aiedit/`). The model does not write the patch: it picks from a fixed list of
edits (cut these words, caption style, title, zoom, ...) and names words by number; the engine builds the merge patch and
checks the limits (a filler or pause whose cut would crowd sounds, effects or other cuts past them stays in). So it can only touch `video`, `captions`, `title`, `zooms`, `effects`, `look`, `ending` (and unpins
items from a removed segment), never a path, link or asset. A plain "remove the ums / cut the pauses" uses no model.
An answer that does not pass is asked for once more; then the step fails `bad_reply`.

- stdin `{job, instruction, grant}`. `instruction` up to 500 characters. `job` is the usual one: `jobId` and `r2Prefix`
  are the **AI edit job's own** (`u/<user>/j/<jobId>/`), `source` the clip's, `options.language` the clip's if known.
- reads `<r2Prefix>edit.json` (the stored `EditDoc` as it is; instead of the `view.json` designed before), writes
  `<r2Prefix>patch.json` `{patch, summary}`. An empty `patch` means nothing to change; `summary` says why.
- prints `{summary, changed, modelCalls, usage}`.
- Cost: about $0.01 to $0.02 an edit (`anthropic/claude-sonnet-5.5`, low effort; estimated, not measured), never more than
  $0.17 (a request that could pass it is not sent); $0 for fillers and pauses. `CLIPKIT_AIEDIT_MODEL` changes the model.

### Modal (`deploy/modal`) needs

1. `sizes.py`: `SIZES["aiedit"] = Size(cpu=0.25, memory=512, limit=1024, timeout=300, containers=10)`,
   `SECRETS["aiedit"] = ("clipkit-ai",)`, and `aiedit` in `SINGLE_USE`.
2. `app.py`: the function `aiedit`, in `STEP_FUNCTIONS` too. `runner.py`: `aiedit` in `AI_STEPS`.
3. `orchestrator.py`: `check_start` takes `kind: "ai_edit"` and `ai: {instruction}` (a string of 1 to 500). Such a job is
   one step: `started`-style events `step_started`/`step_done` with step `aiedit` (add both to `SEQ`), grant
   (`{job, for: "aiedit"}`), run with `{job, instruction, grant}`, then `done`; `failed` with the step's error. Usage:
   the machine's line and `model_usage(result)`. No fetch, cache, render or sweep.

### API (`apps/api`, built)

1. `POST /api/edits/:id/ai {instruction, rev?}` (docs/design/edit-api.md). Removing filler words and pauses, asked in
   plain words, the API does itself, at once, for nothing and with no job (`src/tidy.ts`: the engine's `quick` and `cut`
   rules and its `clips/fillers.json`). Anything else is a job of kind `ai_edit`: a hold of 0.025 dollars times the margin (8 credits, the
   most it can cost the person),
   the usual admission and caps, one at a time for a person, 30 an hour and 100 a day; after 10 in a day that failed or were
   cancelled and cost something, no more AI edits that day. They do not count against clips and renders.
2. It writes the document to `<r2Prefix>edit.json` and sends the usual `start_job` body with `kind: "ai_edit"` and
   `ai: {instruction}`; `maxSeconds` is the clip's length, `options.language` the clip's.
3. On `done` it reads `<r2Prefix>patch.json` and checks the patch as a browser's (`applyPatch`, `assets` and `canvas.fps`
   refused, at most 256 KB; `toClipFile` must gain nothing unsupported). No patch, or one that does not pass: the job is
   `failed` (`bad_reply`). Passed: it is kept as the edit's **suggestion** (`edits.suggestion_json`,
   at most one an account), not written as a step; a clip changed meanwhile keeps nothing. The job's files are removed.
4. The page applies the suggestion with a normal `PATCH` on the same `rev`; the server sees that it is its own and records
   the step `by: "ai"`. Any other change, undo or redo drops it; so does `DELETE .../ai/:jobId`.
5. Credits: real cost times the margin, at most the hold, on `done` (also when the clip had changed). A `failed` job whose usage shows the
   model was paid for is charged the same way, unless the fault was ours alone (`failures.ts`); the rest of the hold is
   released. All reported usage counts towards the cost caps.

The transcript and the instruction are untrusted text to the model. The most a hostile one can do is a valid, visible,
undoable change to the person's own clip.

## Open (founder)

Uploads are removed after 7 days, so an edit of an uploaded video can be exported only that long; a YouTube link only while
YouTube has it. Keep uploads longer, or keep each clip's stretch of the source for the 30 days?

The `EditDoc` has no caption size, so "bigger captions" can only switch to a caption style with larger text. Add a size
setting to the captions?
