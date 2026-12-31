# Security review: p1-errors (a807320, base f8f6121)

**Verdict: PASS.** No critical, high or medium finding. Two low, both rooted in code that was already on main, and two notes.

The question asked was whether someone can trigger an excluded failure on purpose and run unlimited costly jobs. **Not unlimited.**
They can get past the 5 unpaid jobs a day (E1). Past that limit these still hold, none of them looking at the error code:

- the account's daily dollar cap over reported costs, failed and cancelled jobs included (1 USD welcome credits only, 10 USD
  granted), checked when a job is made and again when it is started (`costcap.ts`, `admission.ts`);
- 20 jobs an hour and 50 a day per account (`apps/api/src/jobs.ts:171-172`);
- the cap in all (100 USD a day).

The dollar cap has one gap (E2).

## Findings

### E1 (low, older than this branch, but the new comment says otherwise): a crafted upload fails as `unexpected`, which does not count

- Where: `crates/step/src/media.rs:194` (`cut` answers `Unexpected`), `apps/api/src/failures.ts:58` (`unexpected` is "ours"),
  `apps/api/src/jobs.ts:135`.
- Attack: take an MP4 with a video stream and a sound stream and change the video's codec tag (`avc1` to `zzzz`). `probe` reads
  width, height and length from the header, `fetch` and `transcript` decode only the sound, `pick` is paid for, and then every
  `render` fails with "no decoder found". The job fails as `unexpected`: no charge, not among the 5 unpaid jobs, and each render
  is run twice (`unexpected` is not in `FINAL`). Three such jobs in an hour can also send the founder the failure-rate alert.
- Checked: the three ffmpeg/ffprobe commands of `look`, `extract_audio` and `cut` were run on such a file with local ffmpeg 9.0.2
  (the first two succeed, `cut` exits 234). Not run through `clipkit-step` or the image's ffmpeg.
- Effect: up to the account's dollar cap a day for nothing, on up to 50 jobs instead of 5. Main behaves the same: it left out
  `unexpected` and `service_down` already.
- Fix: put `unexpected` under "either" in `failures.ts` (it is the catch-all, so nothing says no video brings it about; update the
  `OURS_ALONE` line of `failures.test.ts`). Also have `cut` answer `bad_file` for an upload it cannot decode (keeping
  `service_down` when the store is out of reach), so that the person is told the truth and the step is not run again.
- Test: `apps/api/test/jobs.test.ts`, "counts a costly job that failed as `unexpected`" (`it.fails`; without the mark it gets 200
  where 429 is wanted).

### E2 (low, older code, more exposed now): what a failed link step took through the proxy is billed to nobody

- Where: `deploy/modal/runner.py:147` (a failed step has no `output`), `deploy/modal/orchestrator.py:140-153` (proxy lines are read
  from `output`), `crates/step/src/main.rs` (an error carries no usage).
- Effect: a `fetch` or `render` that fails reports machine time only, so the proxy's GB are in no cap. `blocked`, `busy`,
  `interrupted` and `no_internet` now do not count either, so up to 50 such jobs a day per account instead of 5. `blocked` is tried
  on 3 routes and the step run twice: about 9 MB, roughly 0.04 USD a job (estimate from `PAGE_BYTES` and 4 USD/GB, not measured),
  more when a download breaks part-way.
- Not something a person can easily bring about: it needs a link YouTube refuses after the details were read.
- Fix: in the orchestrator, bill a fixed proxy estimate for each failed `fetch` or `render` run of a link (`PAGE_BYTES` at least).
- Test: `deploy/modal/tests/test_orchestrator.py`, `test_a_link_fetch_that_failed_still_bills_what_it_took_through_the_proxy`
  (`expectedFailure`; without the mark the event has only `compute`).

## Notes (no test)

- N1: the excluded codes are not all beyond a video's reach. `blocked`, `busy` and `no_internet` are read from words in yt-dlp's
  stderr (`crates/engine/src/intake/ytdlp.rs:955-1000`, `route.rs:193-213`; any 403 through the proxy is `blocked`). The "not a
  bot" and "rate limited" looks come before "members-only", and YouTube's members-only message quotes the channel's own level
  name. An uploader who changes a video after `probe` could get an excluded code. Only `fetch` is paid for then. Not run.
- N2: the code is the step's own word. The event's HMAC proves it came from the orchestrator, which checks only its shape
  (`orchestrator.py:106`), and a step taken over by a file could name any code. No user can send or sign an event. Main allowed
  the same with `service_down` and `unexpected`. Likewise a 403 from the AI provider, a content refusal included, becomes
  `service_down` (`crates/engine/src/model/http.rs:141`), which did not count before either.

## Checked and fine

- Error texts: fixed strings, nothing from the engine put in. The API stores only the code, answers `job_failed` for one it does
  not know (`Object.hasOwn`), the alert mail lists only known codes, and React renders them as text. No XSS or leak found.
- SQL: the codes put into `UNPAID_SQL` are our own constant keys.
- `spend_limit`: in `FINAL`, so no second run (before, the "no room" case was `took_too_long` and was run again). Not in the web's
  `RETRY` set, and the cloud job page has no "Try again" button. It counts among the unpaid jobs.
- No other code started to be run again; the API never reruns a failed job.
- Cancel still counts (no error stored). The watchdog's `took_too_long` still counts.
- Refunds, holds and charges: `lifecycle.ts` and `credits.ts` are not touched.

## Run

- `apps/api`: `npm test` 230 passed and 1 expected failure; `npm run check` clean.
- `apps/web`: `npm test` 697 passed; `npm run check` clean.
- `deploy/modal`: `python3 -m unittest discover -s tests` 50 ran, 4 skipped (no `modal`/`fastapi` here), 1 expected failure.
- Rust: not built or run (another branch's build was using the shared target and the disk was near its floor). The diff there
  is one enum variant, two uses and one test line, read only.
