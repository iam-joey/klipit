# Security and edge-case review: p1-engine2 at ed8bbc5

Merge gate for `git diff 4b08454..ed8bbc5` (size sweep fails closed, Hindi/Hinglish in Roman letters, compute cost).

**Verdict: PASS.** Critical 0, High 0, Medium 0, Low 3. It merges cleanly into main f8f6121.

Run: step tests all pass (42), engine `speech::` + `captions::` 140 pass (2 ignored), Modal tests with `modal` installed:
the 55 of the branch pass, 0 skipped. The 4 new tests in `deploy/modal/tests/test_security_engine2.py` fail until L1 and
L2 are fixed.

## Low

### L1. A number too large for a float drops all of a job's unsaid usage
- Where: `deploy/modal/orchestrator.py:80` (`number`), reached from `:149` (`model_usage`), the proxy lines in `usage_of`
  and `clip()`.
- Attack: a taken-over step answers `"units": 1` followed by 400 zeros. `math.isfinite` raises `OverflowError`, the job
  ends through the last `except` (`:386`) with no usage at all: not the machine, not the proxy GB, not speech or AI.
  A step that is taken over can already report 0, but it could not hide its machine before.
- Fix: in `number`, check the range before `isfinite` (`least <= value <= most and math.isfinite(value)`); Python compares
  a huge int with a float without converting it.
- Tests: `test_a_number_too_large_for_a_float_is_not_a_number`, `test_a_step_cannot_hide_its_machine_with_a_huge_number`.

### L2. Machines that ran are not told of on cancel or on an unexpected error
- Where: `orchestrator.py:307-345` (`render`: `unsaid` is a local), `:380-391` (`except Cancelled`, `except Exception`).
- Attack (a normal user): cancel while the clips render. The first `clip_ready` is answered with cancel; the renders that
  had already failed, and all those still going (up to 59), are never counted, so both daily caps see less than was spent.
  Repeatable. Bounded: about $0.003 a render ($0.007 on `render_big`); speech and AI are counted. The README lists only
  the renders still going.
- Also: any exception after some renders (for example no grant for a second try) sends `failed` with no usage.
- Fix: keep the unsaid lines on `Job`; send them in the `failed` event of the last `except`, and after `Cancelled` send one
  closing `failed` event with them plus the time waited on the renders that were stopped (the API records the usage of an
  ended job).
- Tests: `test_renders_that_ended_are_told_of_when_the_job_is_cancelled`,
  `test_an_unexpected_error_does_not_drop_what_was_not_told_yet`.
- Same path, older than this diff: a `finish` step out of memory is run again on `finish_big`, which does not exist
  (`KeyError`, now raised in `app.py` `lost`), so the job ends as "unexpected" with the first try's usage lost.

### L3. Compute now raises what the user is charged, and the quote does not include it
- Where: `apps/api/src/pricing.ts` (`USD_AN_HOUR` 0.45 is "speech and AI"), `apps/api/src/lifecycle.ts:46`
  (`charge` = `MIN(owed, held + free)`).
- Effect: the branch's own estimate is $0.035 to $0.10 of compute per podcast, times the margin of 3 is about 10 to 30
  credits more. When that passes the hold, it comes out of free credits, past "the most it may cost" the user was told.
  A CPU-second is also priced as a physical core's (up to 2x over): safe for a cap, not for a bill. A machine Modal gave up
  on (our fault) is billed to the user too once another clip is delivered.
- Fix: add compute to `price()` (about $0.05 to $0.10 an hour of video), or cap the charge at the hold; halve the
  measured CPU-seconds, or decide the over-count is wanted.

## Checked and fine

- Compute cost: monotonic clock only; `seconds`, CPU and memory come from the runner, not from the step's answer; NaN,
  negative and over-range values become 0; the line is capped at $20; failed tries and second tries are counted; a step
  stopped for time or memory is counted at least at the size asked for.
- Sweep: three failed looks fail the job (`service_down`); usage is sent once (in `step_done` or in `failed`, not both);
  clips already delivered are charged once and the rest of the hold is released. The change in `test_security.py` only
  adds `trusted()` to the fake and weakens nothing.
- Speech: every Deepgram request still carries `mip_opt_out=true`; the short listen for Hindi is billed in the step's
  `usage` (checked with a temporary print: `Groq + Deepgram`); a chosen language is not detected.
- Roman letters: no Devanagari comes through titles or posts, whatever the letter; transliteration only adds
  `a-z 0-9 . -`, so it cannot make markup or subtitle tags; emoji and other scripts are left as they are; titles are cut
  to 200 characters, under the API's 500.

## Notes (no action needed to merge)

- `roman.rs`: a danda inside a word ("हाँ।तो") is now dropped and the two words run together ("haanto"). Writing it as "."
  would keep them apart.
- A sweep that hangs is now tried 6 times at up to 600 s each, which is the whole hour of `run_job`; the API's watchdog
  then ends the job. A shorter timeout for `sweep` would keep the `failed` event.
