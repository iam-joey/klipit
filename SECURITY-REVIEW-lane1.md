# Security review: AI and speech (lane 1), 2027-01-01

Reviewed: `git diff main...p1-ai` at 53e9412 against lane 5's `phase1-requirements.md` (AI1-AI3, I7, L1).
Attack tests: `crates/engine/tests/security_lane1.rs` (`cargo test -p clipkit-engine --test security_lane1`); they state what
must hold, so the three of them fail until fixed. Engine unit tests: 1505 pass, 6 ignored, 1 fails only because
`packages/captions` is not installed in this worktree. Nothing was sent to a real service.

**Merge gate: not passed until M1 is fixed.** No critical or high. 1 medium, 6 low.

## Medium

### M1. The spending ceiling is not a ceiling for the job
- Where: `picks/usage.rs:186` (check), `:133` (`spent` counts only this meter's finished requests); meters of their own at
  `post.rs:329`, `speech/proofread.rs:261`, `speech/roman.rs:378`.
- What happens: (a) requests sent side by side all read the same total before any has been counted: eight of $0.60 go out
  under a ceiling of $1. (b) Every step's meter starts at zero, so picking, captions, proofreading and romanising may each
  spend the whole ceiling, and so may every new try of a step.
- Requirement: AI3 (P0): a per-job spend ceiling that fails the job.
- Fix: one spent total for the job (seeded from `pick-usage.json`), and count a request before it is sent: reserve its
  worst price (input size and `max_tokens`), then replace it with the real one. Lane 2's uncommitted `carry.rs` passes the
  remainder from step to step, which covers new tries but not (a) or the meters inside one step.
- Tests: `m1_requests_sent_side_by_side_do_not_pass_the_ceiling`, `m1_the_ceiling_is_the_jobs_not_each_steps`.

## Low

- **L1** `speech/groq.rs:434` (`code_of`), `:369-371`: only 30 language names are turned into codes. For others ("Swedish",
  "Greek", "Hebrew") the name is kept, and a piece heard as another language is heard again with `language=swedish`. Groq
  takes ISO-639-1 codes, so that request should be refused and the whole transcription fail after being paid for (not tried
  against real Groq). Fix: the full Whisper list; send and save only two-letter codes. Test
  `l1_a_language_outside_the_short_list_is_still_given_as_its_code`.
- **L2** `picks/checks.rs:286-288`: only the titles lose control and direction characters. `reason`, `share_reason` and the
  post captions keep them, as do the gaming title rewrites (`gaming/vision.rs:277`, `standalone.rs:1201`, `picks/run.rs:520`).
  Fix: `plain()` on every model string that is shown or posted.
- **L3** `model/compat.rs:158`: a request that times out or returns something unreadable records no usage though it may be
  billed, and a model with no price counts as $0. The ceiling and `cost.json` then read low. Fix: record an estimate.
- **L4** `picks/scout.rs:127`: a video whose words make the cheap model answer badly sends every window to the strong model
  as well (up to two more requests each, at about 20 times the price). Bounded by the video's length and, per M1, loosely by
  the ceiling. Fix: allow a few such fallbacks per job.
- **L5** `picks/scout.rs:228`, `picks/prompts.rs:249`: title and channel sit inside the instruction text, not in a marked-off
  block, and the "never instructions" line is added only on the OpenRouter and Gemini path. Fix (AI1): put all video text in
  one delimited block and add the line in the shared picking prompt.
- **L6** Server behaviour here hangs on `CLIPKIT_MODE=cloud`, which lane 2's worker does not set (committed or not): without
  it the provider's own words go into logs and `Problem` messages (`model/http.rs:153`, `speech/groq.rs`, `deepgram.rs`) and
  the committed worker has no default ceiling (lane 2's uncommitted `carry.rs` sets one). The API shows users fixed words, so the words reach logs only. Fix: set it in the worker image
  and test a job with it on, or make the worker refuse to start without it.

## Checked and found sound

Picking requests carry no tools; replies are checked against a closed schema with bounds, and sentence numbers are checked
against the lines shown, so injected text cannot name a time, a file or a key. Retries are bounded (3 per HTTP request, 2
per reply shape, one fallback) and a failure stops the rest. OpenRouter requests carry `max_tokens`. The answer cache is
keyed by scope, provider, model, effort, instructions, question, schema and picture hashes, so a hit needs the same content;
in Cloud nothing is kept without a scope. Base URLs come only from the environment, never from job options or a user setting.
Keys are not in logs, errors or `cost.json`; child programs now lose the `CLIPKIT_*` key variables too. The multipart body
cannot be broken by a video's names (line breaks are removed). No panic found on model or speech replies.

## Re-check of 67b32b0 (2027-01-01)

**Merge gate: not passed until M2 is fixed.** The first review's M1 is fixed; the fix brings one new medium. 2 low open.

The three tests of the first review pass, as do the engine unit tests (1508, 6 ignored) and the other integration tests.
Two new tests in `security_lane1.rs` fail until fixed (`m2_...`, `l7_...`).

| Finding | State |
|---|---|
| M1 spend ceiling per job | Fixed: money is set aside before a request (noted in the log first, so a process that dies still counts it), side by side requests wait, later steps and meters count the log. It may be passed by one request sent alone. |
| L1 language names | Fixed |
| L2 unseen characters | Fixed (titles, chapters, words and model replies) |
| L3 lost requests counted $0 | Fixed (counted as 8,000 written tokens) |
| L4 fallback to the strong model | Fixed (3 a video; more than half unread fails) |
| L5 title and channel in the instructions | Fixed for podcast prompts; **open for gaming** |
| L6 quiet logs and default ceiling on a server | Fixed (`CLIPKIT_ANSWER_SCOPE` counts as a server) |

### Medium

#### M2. Near the ceiling a job can wait for ever instead of failing
- Where: `picks/budget.rs:106` (`state.held <= 0.0`), `:125` (`held - most`).
- What happens: `held` is a sum of fractions. After requests that overlapped (eight windows at once), taking them away can
  leave about 2e-16 "on the way". Nothing ever settles it, so a later request that does not fit is neither sent nor refused:
  it waits until the job is cancelled or the machine's time limit, and a retry pays for the machine again. On a Mac with a
  ceiling set, it simply hangs.
- Fix: keep a count of holds in flight, test that count instead of `held <= 0.0`, and set `held` to 0 when it reaches 0
  (or keep the money in whole micro-dollars).
- Test: `m2_a_job_near_its_ceiling_does_not_wait_for_requests_that_are_over`.

### Low

- **L5 (still open).** `picks/run.rs:460` and `gaming/standalone.rs:133` put the video's title and channel into the hint
  that `gaming/blind.rs`, `vision.rs`, `title.rs` and `standalone.rs` write into the instructions, outside
  `<from_the_video>`. Fix: wrap the hint with `untrusted::block` where it is made and used.
- **L7.** `picks/budget.rs:26` takes `NaN` or `inf` as a ceiling; `NaN` then stops nothing, also on a server.
  `model/compat.rs:80` takes a negative reported cost, which raises what is left. Neither is in a stranger's hands. Fix:
  accept only finite numbers of 0 or more in both places. Test: `l7_a_ceiling_that_is_not_a_number_...`.

### For lane 2 (when the two are put together)

- `clipkit-step` `carry.rs` passes each step what is **left** as `CLIPKIT_JOB_MAX_USD`, and the engine now takes what was
  spent off again from the log: after $2 of $3 the next step or try is refused at once. It fails closed, but must pass the
  full figure (`docs/integrations/openrouter.md`).
- `carry.rs` uploads the usage files only when the step returns. A step that is killed (memory, time limit) loses its log,
  so each new try counts from the earlier total.

## Re-check 2: 400e826 and 9c39236 (2027-01-01)

**Merge gate: not passed. M3 and M4 are open.** M2 is fixed; the two new mediums are older than these commits and were
missed by the earlier checks. No critical or high.

`security_lane1`: 5 pass; the 3 new tests (`m3_`, `m4_`, `l8_`) fail until fixed. Engine unit tests: 1509 pass, 6 ignored.
Nothing was sent to a real service.

| Finding | State |
|---|---|
| M1 spend ceiling per job | **Not fully:** see M3 (proofreading is counted apart) |
| M2 waiting for ever near the ceiling | Fixed: money in whole millionths, requests in flight counted, 15 min limit on a monotonic clock, ends on stop |
| L1-L4, L6 | Fixed, as in the first re-check |
| L5 title and channel marked off | Fixed, gaming too (but see L8 on the block itself) |
| L7 amounts that are not money | Fixed: NaN, inf, negative and unreadable ceilings give the server's $3, on a Mac too; bad costs are repriced or counted at the most |

### Medium

#### M3. Proofreading has a ceiling of its own
- Where: `speech/proofread.rs:265-267` starts plain `scope.spawn` threads, which do not take on the job
  (`credits::enter_as`, as `parallel.rs`, `picks/run.rs` and `speech/groq.rs` do).
- What happens: the runner sets a job for every run (`runner.rs:1008`). Proofreading is then kept under "no job": its
  account does not see the job's spending, and picking does not see its spending, so each may spend the whole ceiling.
- Fix: carry `credits::current()` into the threads, or use `parallel::map_parallel`.
- Test: `m3_what_proofreading_spends_counts_against_the_jobs_ceiling` ($1.80 under a ceiling of $1).

#### M4. The worst-price note of an answered request can stay in the log for ever
- Where: `picks/usage.rs`, `keep`: the note is found with `one == noted`. `serde_json` is built without `float_roundtrip`,
  so `cost_usd` read back from `pick-usage.json` can differ in the last digit and nothing matches.
- What happens: in the test, 36 of 200 answered requests stayed, each also counted at its worst price ($1.60 each for a
  model with no known price). Later steps and tries read this log, so a job is refused after spending far less than the
  ceiling, and the cost shown is too high. It errs on the side of refusing: no money is lost.
- Fix: give each note an id and remove by that (or compare without the cost).
- Test: `m4_the_log_keeps_one_entry_for_one_request`.

### Low

- **L8.** `model/untrusted.rs`, `block`: only the lower-case `from_the_video` is replaced, so `</From_The_Video>` in a
  title or in speech stays and reads as the end of the block. A soft hyphen or joiner inside the word also gets past. A
  model may then take what follows as instructions; replies are still held to the schema and there are no tools. Fix:
  replace without regard to case, after removing unseen characters and U+00AD, U+200C, U+200D from a copy used to find the
  tag (or break every `<` before `/?from`). Test `l8_...`.

### Tried and held, or noted only

- A process that dies mid-request: nothing stays "on the way" (that count is in memory); the log keeps the worst price, so
  the next try counts it as spent. A panic or a dropped hold does the same.
- Requests side by side, one account: no way found past the ceiling beyond the one request sent alone, as documented.
- Two processes on the same video folder at once do not share an account or the log's lock. No path does this today as far
  as read; lane 2 must keep one running step a job.
- A request to a slow service that is turned away and tried again can take longer than the 15 minutes (3 tries of up to 600
  s); a second request waiting for room would then fail the job though the first would have finished. Fails closed.

## Re-check 3: 191d3d0 (2027-01-01)

**Merge gate: passed.** M3, M4 and L8 are fixed; no critical, high or medium is open.

All 8 `security_lane1` tests pass, and the engine's `picks`, `model`, `speech`, `gaming`, `post` and `credits` unit tests
(542, 3 ignored). Extra probes (not kept) used stand-ins and listeners on this computer only.

| Finding | State |
|---|---|
| M1, M3 one ceiling a job | Fixed. A meter takes the job of the thread that makes it, so any thread asking through it counts there. Every engine thread that asks a model was looked at: `parallel`, `picks/run.rs`, `speech/groq.rs`, `gaming/blind.rs` and `gaming/standalone.rs` carry the job, `proofread` now uses `map_parallel`. No rayon or async tasks; no other crate here asks a model |
| M4 note left in the log | Fixed: removed by an id of its own (process, time, count). 400 requests from 8 threads left none |
| Settling | Success, error, time-out (counted as 8,000 written tokens) and panic (the same, then the panic goes on) all settle; a note that cannot be written sends nothing and spends nothing; a process that dies leaves the worst price counted |
| L8 closing the block | Fixed: every `<` in video text, and five look-alikes, becomes `(`, so capitals, spaces, line breaks and unseen characters do not help. The engine's own `<< CLIP ENDS HERE` mark is kept and cannot be built into a tag |

### Noted, not blocking

- Other look-alikes (`‹`, `˂`) and `&lt;` pass as they are. They are not the tag; replies stay held to the schema, no tools.
- A connection that closes after the request was taken, with no reply, reads as "no internet" and is counted as $0 though
  the service may bill it. Not in a stranger's hands.
- For lane 2: a thread added later that asks a model must be given the job (`credits::enter_as`) if it also makes the meter.
