# Security review: AI edit API

Reviewed `git diff main...p2-aiapi` at a8d24a1 (main dde2fc4): `apps/api` (aiedit, tidy, edits, events, jobs, admission,
pricing, export, migration 0011), the web adapter and the deploy settings. Engine step (branch `p2-aiedit`) and Modal
wiring are not part of this diff and were only glanced at.

Run: API 297 tests and `npm run check` pass; web 743 tests and `tsc` pass; security suite against `wrangler dev` with the
AI flags on: passed (test-hooks check skipped, local run). No outside or paid service was called.

Merge gate: **PASS**. No medium or higher. One low, with a failing test (`apps/api/test/review/aiapi.test.ts`).

## Low

### L1. Failed or cancelled AI edits lock a person out of making clips

Where: `apps/api/src/jobs.ts:136-162` (`UNPAID_SQL`, `mayStartJob`), used by `aiedit.ts:84` and `createJob`.

What happens: an `ai_edit` job that fails or is cancelled after the model ran counts as one of the 5 unpaid jobs a day.
Five changes the model cannot do (`bad_reply`), or five cancels (the web adapter cancels by itself after 5 minutes,
`httpEdits.ts`), and the account cannot make clips or render for 24 hours, with a message about videos.

Fix: keep the limit on unpaid model calls, but count the two apart: kinds `clips`/`edit` against their own 5, and
`ai_edit` against its own number that blocks only `askAi`.

## Before `AI_EDIT_ENABLED` goes on (Modal and engine, not this diff)

- `deploy/modal/orchestrator.py` on this base ignores `kind` and `ai` (`JOB_FIELDS`, line 587): with the flag on, an AI
  edit would run as a clips job. Keep the flag off until Modal branches on `kind`.
- Usage must be reported for a step that fails or is cancelled, not only one that succeeds. The cost caps and the unpaid
  limit only see what events report; without it, instructions that end in `bad_reply` cost us money nobody counts.

## Notes (no change needed to merge)

- The hold is $0.02 x margin, the step may cost up to about $0.17. With only the hold in the account, the rest is a
  logged shortfall; once per top-up, as the balance is then 0.
- `acceptable` (`aiedit.ts:159`) is looser than `PATCH`: a patch of nearly 256 KB does not fit the PATCH body with
  `rev` and `label`, and a result over 1 MB or over the account's room is refused (413) after the charge. Not reachable
  with the engine's fixed list of edits in normal use.
- The server takes any patch the validator takes (also `framing`, `layouts`, `canvas`, `audio`, `overlays`, `texts`),
  wider than the list the engine can write. Refusing other top-level keys would be cheap defence in depth, as the person
  sees only the summary before applying.
- `readSuggestion` in the web adapter drops `rev`. When the editor gets its AI box it should apply a suggestion on the rev
  it was made on, above all a free cut, which the server does not check for staleness.
- A cancelled, lost or never started AI job keeps its `edit.json` (the person's own document) until the 30 day purge.
- `oneLine` (`aiedit.ts:45`) turns ZWJ/ZWNJ into spaces, which breaks some non-Latin words and emoji in instructions and
  summaries.

## Checked and holding

- Ownership: all three routes go through `own()` (signed in, editor on, own edit, job not purged); the AI job is matched
  by id, user, kind and `ai.id`. Discard clears only that job's suggestion. Other people get 404.
- Flags: `AI_EDIT_ENABLED` is checked on the server, off in every config by default; `PATCH` needs nothing from it.
- Events: signature, `jobId` and time as before; the patch is read from `u/<job user>/j/<job id>/patch.json`, the edit
  by `ai.id` and that user, and only at the rev asked about. Nothing in the event names a file. No clips from an AI job.
  A repeat, or a cancel racing `done`, stores and charges nothing (one batch, guarded by the job still being active).
- Engine output: size cap on the file, `assets`/`canvas.fps` refused, `applyPatch` with all editdoc limits, nothing new
  the export cannot draw; checked again by `PATCH` when applied. One suggestion an account. Nothing is applied unasked.
- Money: the free path is chosen by the server from the words alone and calls no model. A job takes its hold in the
  same transaction, one at a time per person, 30 an hour and 100 a day, inside the usual caps. No result is ever
  readable without a `done`, which charges.
- Inputs: instruction 1 to 500 code points, body 64 KB. Summary is one line, at most 300 characters, control and bidi
  characters removed, returned as JSON; no page renders it yet (render it as text). No new secrets or instruction logging.
