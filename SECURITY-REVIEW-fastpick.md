# Security review: streaming picks (`p1-fastpick`, 4330a8b)

Reviewed `git diff d0ab7ea..4330a8b` (`picks::pick_streaming`, side-by-side ending checks).

**Verdict: PASS.** Critical 0, High 0, Medium 0, Low 2. Both Lows have a failing test in
`crates/engine/src/picks/stream_tests.rs`, so fix them before merging to keep the suite green.

`cargo test -p clipkit-engine --lib picks::`: 156 passed, 2 ignored, and the 2 new tests fail. It merges into `main`
(db7e019) without conflicts, and `cargo check -p clipkit-engine -p clipkit-step --all-targets` passes on the merged tree.

`pick_streaming` has no caller yet (`crates/step` and the desktop use `pick_reporting`). What changes for them now is the
ending check, asked in parts of 12 side by side with two models.

## Findings

**N1 (Low, latent). Saved early clips are taken without any check.** `picks/run.rs` `Answers::load` compares only what the
answers were made from. `handed_on` from `pick-answers.json` then goes straight into the picks (`early::kept_first`, past
every check, with whatever title and times it holds), and a sentence number past the transcript panics
(`picks/early.rs:23`), on every retry. The cloud does not carry this file today, and only the pick step would write it.
Fix: on load, drop `scouted`, `early_finals` and `handed_on` entries unless `1 <= first <= last <= sentences`, and unless a
pick's `start`/`end` are those sentences' times. When the step carries the file, grant writing it to `pick` alone.
Test: `a_saved_clip_that_does_not_fit_the_transcript_is_not_taken`.

**N2 (Low, mostly older than this branch). A stopped job keeps asking the model.** With two models, the scout, final,
early and ending requests get no `stop` switch and nothing looks at `job.cancel` between them: in the test, 22 requests went
out for a job stopped during the first one. The server has no cancel inside a pick today; on a person's Mac it spends
their key. Fix: `stop: Some(job.cancel.clone())` on the options in `scout`, `final_pick` and `ask_ends`, and
`job.cancel.check()?` before each request in `a_few_at_a_time`. Test: `a_stopped_job_asks_no_more_of_the_model`.

## Checked and holding

- **Spend cap.** Every request, early ones and ending parts too, goes through the job's one `Meter`. Setting money aside and
  settling it happen under one lock, so side-by-side requests cannot each pass the same room; the ceiling can be passed only
  by a request sent with nothing else on the way, as before. A panic or lost answer is still counted.
- **Bounds.** At most 8 first-pass requests at once, then 4 final, then 3 ending, with 2 early ones beside them; 2 early a run,
  4 finds, 3 clips. No queue grows with the input beyond one message a window.
- **Words of the video.** Every request passes `untrusted::visible` and the guard line. Finds must lie in their window,
  clips in the lines shown, ending verdicts apply only to the clips of their own part and only to ends that were offered.
  Early clips pass the same checks. A transcript that argues for itself can at most take one of the 3 early places in its
  own job.
- **Repeats.** Handed-on clips are compared by the same rule as `merge_overlaps`, before and after ends move, and the
  places are given out under one lock.
- **Errors.** A failed early request is asked again with the rest. A failed ending part leaves its clips as they were and
  the check is not saved.

## Before wiring it into the server

- A clip told early may already be rendered and charged when the pick then fails (`docs/ENGINE.md` says to decide this).
- A failed early request is not counted after a restart, so each retry may make up to 2 again (the spend cap still holds).
- The branch's own estimate puts model cost at $0.31 against $0.24 for a two-hour video; check it against the price.

## Re-check at 77ce780 (7cbf43c fixes, step wiring)

**Verdict: PASS.** Critical 0, High 0, Medium 0, Low 1 (new). N1 and N2 are fixed. It merges into main 66d34bc without
conflicts; on the merged tree the step tests pass (47), engine `picks:: post:: speech:: clips:: costs::` 424 pass (5 ignored)
and the Modal tests pass (64, 5 skipped without `modal`).

- **N1 fixed.** `Answers::load` drops what names a sentence or window that is not there, and a handed-on clip whose times are
  not its sentences'. Only `pick` is granted `pick-answers.json`, so no step that reads the video for a render can change it.
- **N2 fixed.** Scout, final, early, window and kind requests carry the job's stop switch; both tests pass.
- **Signed addresses.** The one new file is `u/{user}/j/{job}/pick-answers.json`, read and write, for `pick` only. Every
  upload in `tell` uses `job.key`. The sweep holds it to 64 MiB like any other file.
- **Retry.** A second try tells the same clips under the same numbers and asks the model nothing again (the step test).
- **Caption requests.** Counted: in a run against a stand-in that charges 0.001 a request, 14 asked, 0.014 in `usage`.
  They go through the job's meter, so `CLIPKIT_JOB_MAX_USD` holds them too.
- **Today's charging on a failed pick.** `deploy/modal` still reads only the last line: nothing early is rendered, sent or
  charged, `spent` reports the pick's cost and a failed job charges nothing.

### Low

**N3. The cost of early picking is paid before anything uses it** (`crates/step/src/steps/pick.rs:48`, `:100`). Merging
makes the cloud's pick ask for early clips and their captions (the branch's estimate: $0.31 against $0.24 for two hours,
plus up to 3 caption requests, times the margin on the user's charge) while the server ignores the told lines, so no clip
arrives sooner. Fix: merge the Modal wiring in the same release, or call `pick_reporting` until then.

### The rule for a pick that fails after clips were told (for the Modal wiring)

1. A clip is charged only when its video is delivered (`clip_ready`), at the cost reported so far. Nothing else is charged
   for a told clip that was not delivered.
2. When `pick` fails for good: start no new render, let the started ones finish and deliver, run `spent`, then send `failed`
   with that cost. The rest of the hold is released and no final charge is taken: the user keeps and pays for what arrived,
   and the picking's cost counts in the daily caps.
3. Cancel while `pick` runs: stop its generator and the renders, then run `spent` and put it in the closing event. Today
   `spent` runs only for a failed step (`orchestrator.py`, `step`), and `close()` sends only what is already noted, so the
   picking's cost would escape the caps once a cancel can arrive during `pick`. Never run `spent` while `pick` still runs:
   both write `billed.json`, and the same cost would be told twice.
4. A told line gives only `n`: an integer from 1 to the job's most clips, each started once, also across the second try.
5. Accepted: an early `clip_ready` comes before the picking's cost is reported, so a user who cancels then pays nothing
   for the picking, on at most 3 clips.

Note for the other lanes: worktrees that share `CARGO_TARGET_DIR` overwrite each other's engine builds. One run here picked
up another tree's engine until every file was touched; touch the sources right before testing.
