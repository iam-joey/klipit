# Security review: the edit API (p2-api)

Reviewed `git diff main...p2-api` at bdcb31b (d64c8c9, 7a598bb, bdcb31b). 2027-01-01.

**Verdict: gate not passed.** No critical or high; 2 medium, 3 low. Failing tests: `apps/api/test/review/editapi.test.ts`
(6). Without them: API 263/263, type check, deploy config 12/12, security suite passes on `wrangler dev`.

## Medium

### M1. A few accounts can fill the database
`apps/api/src/edits.ts:22-26,174-192`. The limits are per document (1 MB), per history (4 MB) and 200 edits a person;
nothing bounds what one account holds in all. That is about 1 GB of D1 with ASCII text and 2.6 GB or more with 3-byte
text (L1). A D1 database holds 10 GB at most, and jobs, sign-in and credits are in the same one: a handful of accounts
with 200 clips each (a free account reaches hundreds of MB) stops every write for everybody.
**Fix:** a byte budget per account (documents and history, say 50 to 100 MB), checked in `write` and `createEdit`, and a
smaller history (1 MB is many steps of ordinary editing).

### M2. A render's hold goes with the output's length, not with what has to be fetched
`edits.ts:306-307`, `pricing.ts` `renderPrice`. The validator bounds how long the finished video is, not where in the
source its segments lie, and the engine fetches one window from the earliest kept moment to the latest
(`crates/step/src/steps/render.rs` `span`). Two 2 s segments at 0:01 and 3:53:00 of a 4 h link give a 4 s render with a
hold of 7 credits (0.02 USD) that downloads hours of picture through the paid proxy (billed up to 4 GB, 16 USD a job).
The charge takes the rest only from a free balance, so with none the loss is ours; the user's and the global daily cost
caps see it only once it is spent. Separately, `renderPrice` knows nothing of the proxy, which main now puts in the quote
(`expectedUsd`): an ordinary 30 s link render holds 10 credits against about 40.
Not reachable while `EDIT_RENDERS=false`.
**Fix:** bound the window (max `out` minus min `in`, say 15 minutes) or have the engine step fetch each stretch by itself
and say so in `docs/phase2-editing.md`; price a link render with the proxy (`proxyGb` of the window or the stretches).

## Low

### L1. The history cap counts characters
`edits.ts:204` `length(patch_json)`. 20 ordinary patches of Devanagari text kept 8 MB under the "4 MB" cap (up to 16 MB
with 4-byte text). **Fix:** `length(CAST(... AS BLOB))`.

### L2. A restore can no longer delete deleted accounts again
`deploy/cloudflare/RESTORE.md:64`. Step 5's table list lacks `edit_steps` and `edits`. For anyone with an edit,
`DELETE FROM jobs` and `DELETE FROM users` then fail on the foreign keys (checked), and their email, links and transcript
words stay. **Fix:** put `edit_steps edits` first in the list.

### L3. Refused renders are not limited
`edits.ts:277-309`. `renders:*` is counted only after every check, so a request that ends 422 or 400 can be repeated
without end, each reading two files of up to 4 MB and validating the document. **Fix:** a limit on asking (say 120 an
hour) before `sources`.

## Held

- Every route: signed in, own edit, own job, files not purged, else 404; create takes only the person's own `clips` job.
  Disabled users get 401. PATCH, DELETE and the POSTs are behind the origin check.
- Races: two changes on one rev give one 200 and one 409, with one step; delete against patch leaves no rows; four
  renders at once make one job, one hold and one `edit.json`.
- History: undo and redo apply only stored inverses and patches and validate the result.
- Patches: `assets`, `canvas.fps`, `id`, `rev` refused; canvas width and height are fixed values; 256 KB, validated
  server side. The source and its measurements come from the job row and the engine's `video.json`, never the browser.
- Renders: admission is the same as for a job; the hold is atomic; a repeat of a rev holds nothing and returns the same
  job; delete and recreate or a new rev is charged anew. With the flag off, nothing after the ownership check runs, and
  nothing else makes an `edit` job.
- Account deletion and the 30-day purge remove edits and steps; the export lists them.

## Before `EDIT_RENDERS=true`

M2; L3 and L4 of `SECURITY-REVIEW-editdoc.md` (an accepted document can time an export out or pass ffmpeg's argument
limit), as `docs/phase2-editing.md` says; and the engine must take `kind` and `edit` (today they are dropped).

## To the AI edit design (not built, not blocking)

- The Worker must make `patchKey` from the job row, never from the event, read at most 256 KB, and take one patch, only
  for a job of that kind that is still going.
- `edit_ai` must report the model's cost on every end, also `failed`, or the cost caps and the unpaid-jobs limit are blind
  to it. Releasing the hold on `stale_edit` (the user edits while it runs) gives free model calls: charge those. Add a
  daily limit beside the 30 an hour.

## Merging

Main (99fa28b) conflicts with this branch in `apps/api/src/admission.ts`. Keep both:
`maxSeconds: edit ? edit.seconds : paidSeconds(env, held, source.type === "youtube" ? options.maxClips : undefined)`.

## Re-check at cf93905 (fixes, with main 99fa28b merged in)

**Verdict: gate passed.** Critical 0, High 0, Medium 0, Low 0 new. M1, M2, L1, L2 and L3 are fixed. Type check passes,
API tests 276/276, deploy config 12/12, the security suite passes on `wrangler dev`. It already holds main, so it merges
without conflicts.

- **M1 fixed.** 50 MB an account over documents and histories, in bytes, checked inside the statement that writes, so
  requests at once cannot pass it together; undo and redo that grow the document are checked too. History is 1 MB an
  edit. The sum is read from the two indexes alone (query plan: covering index).
- **M1 test.** The new fixture stores 150 documents of 1 MB (the old one was cut at 100,000 characters a row and stored
  15 MB). With the `edits.ts` of 655daac put back, the patch answers 200 and the test fails, so it still proves M1.
- **M2 fixed.** More than 15 minutes from the first kept moment to the last is refused (the same `min`/`max` of `kept`
  the engine's `span` uses; a document always has at least one segment, all of one source). The hold is by the fetched
  stretch, with the proxy for a link.
- **L1, L2, L3 fixed.** Bytes, not characters; `edit_steps edits` are deleted first on a restore; 120 render asks an
  hour before anything is read, while asking again for a render already made stays free.
- **Proxy quote from main.** The quote, the hold and `maxSeconds` use one function that only rises with the length;
  `PROXY_COST_TO_USER=off` takes the proxy out of the charge with the same rounding it was added with, and the caps still
  count what is reported.

### Notes (not blocking)

- The budget is per account: about 200 accounts that fill theirs would still reach D1's 10 GB, and the editor's documents
  are not behind `EDIT_RENDERS`. Watch the database's size. Step labels and row overhead are not counted (at most about
  20 MB an account).
- With `PROXY_COST_TO_USER=off` the estimate of a running job leaves the proxy out, so the daily caps see it only when it
  is reported (as before the proxy was quoted).
