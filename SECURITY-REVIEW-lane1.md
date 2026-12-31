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
