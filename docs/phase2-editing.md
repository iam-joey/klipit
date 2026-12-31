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

## AI edit (design only; AI calls go through the engine)

1. `POST /api/edits/:id/ai {rev, instruction}` (instruction up to 500 characters) → `{jobId, credits}`. A job of `kind`
   `ai_edit` with a small hold; same admission, caps and limits as a render, and 30 an hour.
2. The Worker writes `<r2Prefix>view.json`: segments and their times, captions as lines with ids and times, the other items,
   and the styles and layouts there are. Never asset keys, links, the account or other clips.
3. `start_job` with `kind: "ai_edit"`, `ai: {viewKey, patchKey, instruction}`. A new step `edit_ai` (holds the model key,
   opens no media; reads the view, writes `patch.json`) asks the model for one merge patch.
4. The orchestrator posts the event `patch`. The Worker reads `patchKey` and checks it: `applyPatch` on the document, `assets`
   and `canvas.fps` refused, and `toClipFile` must not gain anything unsupported. It answers `{errors}` when it does not
   pass; the step is run again with them, twice at most, then the job fails.
5. If the document's rev is still the one the view was made from, it is written as one step `by: "ai"`, labelled with the
   instruction, which Undo takes back. Otherwise the job fails `stale_edit`.
6. Credits: real model cost × margin on `done`; released on `failed`.

The transcript and the instruction are untrusted text to the model. The most a hostile one can do is a valid, visible,
undoable change to the person's own clip: the model has no tools and its answer only ever goes through the validator.

## Open (founder)

Uploads are removed after 7 days, so an edit of an uploaded video can be exported only that long; a YouTube link only while
YouTube has it. Keep uploads longer, or keep each clip's stretch of the source for the 30 days?
