# Security review: p1-load2 at 950b7b6

Verdict: PASS (nothing at high or medium; 1 low, visual only). The reviews at 925530d and c52aa7c are below as they were written.

- Merges: the only hand-resolved lines are imports and a closing brace. The one-download cache (grant keys, restore and keep, proxy counting) is in the one-pass render, which links still use. The segment sound step still reads the upload's own sound at full quality.
- Opening once: pieces after the first lose `hook_words` and any title that does not stay on, so their captions also start at once. A clip with a logo is now rendered whole. The note about the clean look in the last review is fixed.
- Punch-ins: every piece has them at their own moments, no join falls while one eases, and the joined clip file and document keep each once.
- The new test does a clean-style render in 2 pieces: the second piece has no opening words, and the joined clip and document keep the words and every punch-in. It checks the files, not the pixels.
- Low, by reading the code: in the plain style a later piece guesses from the span's number whether it starts zoomed in. A render in one lets the zoom go at a camera change, so after one the guess can be wrong: a jump cut at the join is then not hidden, or, at a join within a sentence, the picture steps in or out.

Runs: engine and step 1788 passed, 0 failed, 13 ignored (the doc-test stage, which holds no tests, did not run: I had deleted build files to save disk); Modal 143, 9 skipped, all passed; API 492 and typecheck passed.

---

# Security review: p1-load2 at 925530d

Verdict: PASS (the medium and the five lows are fixed; nothing new at high or medium). The first review, at c52aa7c (FAIL: 1 medium, 5 low), is below as it was written.

## Re-check at 925530d

- M1 fixed. `fetch` measures where the picture stops, and `whole_clip` ends the recording there for the weigh, the segments, the sound, the preview and the join alike. The join says `recordingSeconds` and puts the clip file's cuts back. The first review's test passes unchanged (its clip now renders in one).
- The builder's new test (200 s sound, 180 s picture) does exercise segments and the trim: 2 pieces, both segment renders with grants, then sound, preview and join. With the trim switched off it fails (the weigh answers 3 pieces instead of 2).
- Extra probe, a gap in the picture across the first join (no frames 58 s to 76 s): 3 pieces, 199.96 s of picture and of sound, checks pass.
- Sound: the "sound" piece and the preview's cleaned voices read the upload's own sound (`media::voice`), not the small speech copy. `voice.rs` checks the highs of `pieces/sound.m4a`. A whole recording is at most 15 minutes, so reading it all is small.
- Heartbeat and cancel slot: a heartbeat for an ended job is answered "cancel" and writes nothing, so the place and the cost hold stay until the engine's closing event, which it now always sends after a heartbeat cancel. An engine that dies frees the place after 15 minutes and the cost hold after `STUCK_JOB_MINUTES`, as before.
- L1 fixed (`Running.next` looks at the cancel once a second). L2 fixed (stopped pieces are counted by the clock). L3 fixed (`sweep` with `ended` removes `pieces/`). L4 fixed (piece addresses last 5 hours). L5 fixed (no join within a word or a motion graphic; one piece fewer when there is nowhere to part).

Noted, no change needed: the clock count of a stopped piece includes its wait for a machine, so the daily caps can count a little high.

## Before merging into main (not a security finding)

Main (8e04083) now has the clean look, which this branch does not.

- `crates/step/src/steps/render.rs` conflicts (both add functions at one place; keep both).
- By reading the code: a clean-look recording cut into pieces would show the opening words again at the start of every piece. The clean look sets `hook_words`, `split::splittable` does not refuse it, and `keeping` copies it into each piece. Refuse it in `splittable`, or keep it in the first piece only (and the piece must then be long enough for it).
- Not checked: whether the joined document's punch-in zooms (`framed`, `punched_zooms`) are right after a render in pieces.

## Runs at 925530d

- Engine and step: 1767 passed, 0 failed.
- Modal: 141 tests, 9 skipped, one memory test failed under load and passed alone (`test_runner.py`, 27 passed).
- API: 463 passed, typecheck passed.

---

# First review: p1-load2 at c52aa7c against main

Verdict: **FAIL** (1 medium, 5 low).

## Medium

### M1. Rendering in pieces ignores a picture that stops early, which main handles
The branch was made before main learned to end such a recording at its picture and charge only that far
(`media::cut` returns where the picture stops; `render.rs` cuts the clip there and says `recordingSeconds`).
`steps/pieces.rs` does none of that, and the branch no longer merges: `crates/step/src/preview.rs` and
`steps/render.rs` conflict.

Tried: a trial merge with main (b569368), resolved the plain way (both sides kept, `pieces.rs` changed only as far as it
needs to compile). A recording with 150 s of sound and 135 s of picture:
- in one render: passes, ends at the picture, says `recordingSeconds`;
- in pieces: piece 2 of 2 fails "did not pass its checks", twice, so the job fails.

`render::part`'s new result is silently dropped by `work.time(...)?`, so the compiler does not point this out. As main
is today such a recording is delivered; merged, every long one would fail after the pieces had been paid for by us
(the person is not charged).

Fix: when merging, have `weigh` answer 0 pieces for a recording whose picture is short, or end the clip at the picture
before cutting it up (pieces, sound, preview, `framed`, `recordingSeconds` from the join).

Test: `a_long_recording_whose_picture_stops_early_ends_there_and_is_paid_for_only_so_far`
(`crates/step/tests/edit_full.rs`). It fails now (`cut_short`, as the branch's one render would too) and still fails
after the plain merge; it passes on the merged tree when rendered in one.

## Low

- **L1. A cancel is acted on late, and frees the person's place early.** `in_pieces` blocks in `running.next()`; a
  heartbeat answered with "cancel" only sets a flag, so nothing is stopped until some piece ends (with no free
  containers, that can be long). The same answer makes the API clear `stopping_until`, so the slot (2 per person) and
  the cost reservation are let go while up to 12 calls still run or wait. Fix: wake `next()` on cancel, and do not clear
  `stopping_until` for a heartbeat.
- **L2. Stopped pieces are not counted.** `Running.close()` returns only runs that ended. On a cancel, or when one piece
  fails twice, the machine time of the others never reaches the daily, per-person and unpaid caps (about $0.04 for each
  minute that ten were running). Before, the one render ran to its end and was counted. Fix: count a stopped run by the
  clock.
- **L3. Pieces are left in the store when a job fails or is cancelled** (`pieces/*.mp4`, `sound.m4a`): only a join that
  succeeds empties them.
- **L4. Addresses last 1 hour, and every piece gets its at the start.** A piece that waits longer for a container fails;
  its retry gets new ones and waits again. `run_job` may now wait 4 hours.
- **L5. A join can fall inside a motion graphic** when there is no cut or gap between words near enough
  (`split::boundary` falls back to `target` without looking): the graphic would start over at the join.

## Checked and fine

- **Join, A/V:** 250 s of flashes and beeps at 29.97 fps, three pieces, the real encoder: 5984 frames, evenly spaced,
  picture and sound the same length; sound against picture within the same range as the one render of the same clip
  (-68 to +6 ms, against -68 to +1; the source itself accounts for up to 33 ms). Pictures of the two differ only in
  runs of 1 to 5 frames. Sound is one mix from end to end; -13.9 LUFS. Gain with a limiter reached -14 on very uneven
  test sounds too. No title or opening is redrawn at a join.
- **Fan-out:** 2 to 10 pieces, checked by the engine, the step's input and the orchestrator; at most sound, preview,
  ten pictures and a join, each tried at most twice (the preview once). Only the server makes `piece`.
- **Billing:** the price of "Edit my video" is fixed and the clip is told of once; each run that ends is counted once.
- **Grants:** each run is given only what its piece reads and writes.
- **Heartbeat:** same signature, job id and time window as other events; no usage taken, no event row; a replay only
  says again that the job was heard from.
- **Caps:** Starter (250) unless said; an unknown plan or a cap over the plan stops the deploy. Videos from an idea add
  23 on top, as the README says.
- **ffmpeg 9 threads:** counted before a long graph is moved to a file.

## Runs

- Engine and step: 1739 passed, 0 failed (before the new test was added).
- Modal: 138 run; one memory test in `test_runner.py` fails on this loaded Mac (not the same one each time); the runner
  and its tests are the same as on main.
- API: 444 passed, type check clean. Web: 876 of 877, the other (a templates page test) passes alone; type check clean.
- Not tried: anything on Modal itself, a real 15 minute recording, real footage.
