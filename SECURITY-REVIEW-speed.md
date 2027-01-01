# Security review: faster first clip (p1-speed)

**Re-check at 2cfd963: PASS.** M1 and both lows are fixed. One new low.

- M1: the clip file is written back with `If-Match` on the ETag just read (R2 supports it on PutObject; the folder store
  compares and writes under a lock). A 412 or 409 reads again and stops if the cut changed. The test added for M1 is
  unchanged and passes. An edit's clip file is still written unconditionally, and only its own render writes it.
- Preview low: the render first puts empty placeholders over the preview words, cleaned sounds and frame list. The API change
  (`sounds[at]?.size`) only stops it linking an empty sound file; missing words or frames already showed nothing.
- Double count low: fixed, with a test.
- New low, `crates/step/src/store.rs` `get_versioned`: ureq asks for gzip by default, and R2 is reported to answer compressed
  JSON with a weak ETag (`W/"..."`), which `If-Match` never matches. Step-written JSON has no content type, so it is likely
  not compressed; if it were, no clip file would be written back after a render (framing lost to the editor, a warning in the
  log, nothing superseded shown). Fix: send `Accept-Encoding: identity` on that read. Not tried on a real bucket: check one
  clip file keeps its layouts at go-live.
- Tests: engine and step 1731 passed; API 441 passed, typecheck clean; Modal 132 run, OK (9 skipped).

## First review, at d4f694e (failed)

**Verdict: FAIL** (1 medium). No security hole and no double charge. One race can still deliver a superseded cut.
Reviewed `git diff main...d4f694e`.

## M1 (medium): a superseded early render can put its clip file back over the replacement

- Where: `crates/step/src/steps/render.rs`, the end of `run`: `keep_caption` reads the stored clip file, `cut_of` compares,
  then `store.put` writes.
- What: if `pick` uploads the replacing cut between that read and that write, the old file lands on top. The render that
  follows reads it, so the superseded cut (ends that failed the check) is rendered and delivered as clip 1.
- How likely: the window is a fraction of a second, but both things are timed to happen together. Same person's clip,
  charged once.
- Fix: write the clip file back only on the condition that it is still the one read (R2 `If-Match`, allowed in the grant),
  or have the render begun ahead not write it at all and save the framing another way.
- Test: `crates/step/tests/pick.rs`, `a_cut_put_up_just_as_a_superseded_render_writes_its_clip_back_stays` (fails now).

## Low

- If the render that replaces it has no time for a preview or thumbnail frames, those of the superseded render stay under
  the same names, and the editor shows them.
- `deploy/modal/orchestrator.py` `settle`: `held` is cleared after `rendered(1, *held)`. A job cancelled at that very event
  counts the render's compute twice. Clear it first.

## Checked and holding

- Billing: one `clip_ready` per number; a thrown-away render sends none and is counted as compute only.
- Old steps' words are dropped after a cancel (token per start); cancel, job cancel and a failed `pick` leave none running.
- Links behind the proxy get no early render; uploads and links without it do.
- Cost caps: every AI request sets its worst cost aside before it is sent, so 32 proofreading requests at once cannot pass
  the ceiling. The early render makes no AI call, and happens twice a job at most.
- The local clip file of the guess is removed in `pick`.
- Audio (`-aac_coder fast`, used for transcription): compared on a spoken sample at 16 kHz mono 64k. Loudness -17.2 LUFS and
  true peak the same; closer to the original than before (SDR 38.6 dB against 30.3 dB).

## Tests run

- Engine and step (cargo): 1701 passed; one timing test failed under load and passed alone. The new test above fails.
- Modal: 108 run, OK (8 skipped).
