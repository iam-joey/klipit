# Security review: edit renders and previews in the engine (`p2-engine`, cdfd101)

**Verdict: PASS** (gate). No critical, high or medium finding. Two low. `EDIT_RENDERS` should stay off until the list
below is done.

Reviewed `git diff $(git merge-base main HEAD)..HEAD` (main dde2fc4 is already in): `crates/step`, `layouts/plan.rs`,
`deploy/modal`, against the API's side of the contract.

Run: `clipkit-step` 56/56; engine `clips:: export:: layouts:: process::` 399 pass, 1 ignored, 1 that needs the captions'
`node_modules` and passes with `CLIPKIT_CAPTIONS` set; Modal tests 82 (8 skipped: `modal` not installed), plus the new
one, which fails. The preview's ffmpeg command was run on a made file (854x480, right length). **No edit render was run
end to end**, here or in any test.

## Findings

### L1 (low): a slow edit is tried twice on the small machine and fails

- Where: `deploy/modal/orchestrator.py` `export` (`LONG_EDIT` looks at `maxSeconds` only), `second` (the same machine for
  `took_too_long`).
- How: the work goes with the source, not the finished length. A 30 s edit whose parts lie 15 minutes apart has up to
  920 s of the source fetched or cut (a 4K upload is decoded and encoded again, `steps/render.rs` `part`), and a resize,
  or a newly chosen layout, scans faces over that whole stretch (`layouts::run::window` is the clip's extent). The
  normal path puts a large source on `render_big`; an edit does not.
- Cost: two runs of up to 870 s that nobody pays for, and one of the person's 5 unpaid jobs a day.
- Fix: for `kind: "edit"`, run the second try after `took_too_long` on `render_big` (or always start there).
- Test: `deploy/modal/tests/test_security_p2engine.py`.

### L2 (low): the preview's time counts against the clip's

- Where: `crates/step/src/steps/render.rs` (preview after the upload, before the answer), `media.rs` `PREVIEW_LIMIT`
  (180 s of the step's 870 s).
- How: a render that finishes near its limit is stopped while making the preview: the clip is made and uploaded, but the
  step gives no answer, so it is not delivered. The second try does the same. The contract says a preview that cannot be
  made must not fail the clip.
- Fix: make the preview only with time to spare (give it what is left, less a margin; skip it when that is small).

## Before `EDIT_RENDERS=true`

1. Deploy this Modal app and engine image first. The engine on `main` drops `kind` and `edit`, so it would run an export
   as a new video on the export's hold.
2. On Modal, export once from a link and once from an upload, with one edit resized and one with parts out of order and
   far apart. Look at the times on `render`.
3. L3 and L4 of `SECURITY-REVIEW-editdoc.md` are **fixed** (41be149, f9f2f1f, both here): stickers and overlays are
   limited, and a long filter graph goes to ffmpeg in a private file (`-/filter_complex`; the image's ffmpeg is 7.1).
   `docs/phase2-editing.md` still says to fix them.
4. L1, fixed or accepted.

## Notes (accepted or minor)

- The end card (at most 6 s) and the opening moment are not in `maxSeconds`. No free compute: the charge is the cost the
  engine measured, and the hold is priced at rates that include speech and AI, far above a render's machine time.
- The step checks the edit again for counts, stretch, length and placements, but not the draw-cost limits (stickers,
  items at once, per second). Those are only in the Worker's validator. Only the Worker writes `edit.json`.
- A cancel during an export is seen only when the render has ended (no event until `clip_ready`, and the step is not
  cancellable as a clip's render is). Nothing is charged or shown; the cost is in the caps.
- Every new clip now pays for its preview's machine time, also while `EDITOR_ENABLED` is off.

## Checked and holding

- Lowered file: at most 8 MB; its video facts are replaced by the measured ones; kept parts, crops, effects and cues are
  inside the video; parts out of order are held to 20 steps back and 8 readings (`clips::check`, run on the file and on
  the merged clip); stretch at most 900 s, length at most 600 s and what was held; music refused.
- No paths or addresses outside what people wrote; logo and card pictures need a full path, which is refused.
- From the earlier clip only what a document cannot say is taken, through the same checks; its history is dropped.
- Job: the source folder must be another job of the same user, the clip file this job's `edit.json`, the clip 1 to 60,
  any other `kind` refused (orchestrator and step). `fetch`, `transcript`, `pick` and `cache` refuse an edit.
- Signed addresses: an export reads the earlier job's six files, the upload and its `edit.json`, and writes only its own
  `clips/1.{json,mp4,jpg}`. A clip's render writes only its own `preview/<n>.{json,mp4}`; the API signs that one key for
  its owner. The words file stays within the 1 MB and 5000 words the API reads. `render` still has no key or secret.
- Events and money: one `clip_ready` numbered 1, charged as any clip; `failed` releases the hold; proxy bytes are
  capped at 1 GB; the sweep's room follows the export's length. Admission, caps and limits are the API's, as reviewed.

## Re-check, head 956ea9c (L1 and L2 fixes, AI edit wiring)

**Verdict: PASS** (gate). No critical, high or medium. L1 and L2 are fixed; one new low (L3).

Reviewed `git diff aa9b0b5..956ea9c`. Run: `clipkit-step` 59/59; `cargo test -p clipkit-engine --lib` 1566 pass,
7 ignored; Modal tests 88 (8 skipped: `modal` not installed), of which two memory measurements in `test_runner.py`
failed with the machine at a load of 30 to 60 and passed when that file was run again. Nothing was run on Modal, and no
edit render or AI edit with a real model.

- **L1 fixed:** `weigh` (trusted, opens no media) picks the machine; an edit that cannot be weighed, and every second try
  of an edit's render, goes to `render_big`. The old test passes.
- **L2 fixed:** the preview gets only the time the step has left, less 60 s, and is skipped under 20 s; a failure is only
  logged.
- **Kinds:** `ai_edit` needs `ai.instruction` and no `edit`; any other `kind`, `edit` or `ai` must be a good edit job or
  is refused. The steps of an AI edit get the job without `kind` and `ai`, and the step still refuses any other kind.
- **What an AI edit can do:** one step, `aiedit` (then `done`): no fetch, render or finish. Its addresses are `edit.json`
  (read), `patch.json` (write) and the usage and answer files of its own folder. It holds the model keys only, no proxy or
  bucket key, in a single-use container. `sweep` runs after it as after every step, over that job's folder alone.
- **Usage:** told on success (`step_done`), on a failed or killed step (`spent`, then `failed`), and on a cancel (the
  `step_done` the API answers with `cancel` already carries it). Except L3.
- **Merge:** `grant.rs`, `main.rs` (an edit job may not run `aiedit`) and the step list in the tests are right.

### L3 (low): what the model cost is lost when the patch cannot be saved

- Where: `crates/step/src/steps/aiedit.rs:29-30`, `carry.rs` `around`, `main.rs` (a failed step reports only `proxy`).
- How: `around` writes `billed.json` as told, then `put_json(patch.json)` runs. If that write fails, the error answer
  drops the `ai` line, and the second try and `spent` both take it as already told. The model is paid for; nothing is
  charged or counted in the caps. It takes a fault of the store, not something a person can ask for (at most $0.17).
- Fix: write `patch.json` inside the closure given to `around`.
- Test: `crates/step/tests/security_aiedit.rs` (fails).

Before `AI_EDIT_ENABLED=true`: deploy this Modal app and engine image first, and try one AI edit on Modal.
