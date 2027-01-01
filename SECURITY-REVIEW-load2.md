# Security review: p1-load2 at c52aa7c against main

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
