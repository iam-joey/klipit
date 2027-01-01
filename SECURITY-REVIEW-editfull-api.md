# Security review: "Edit my video", API and website (p2-editfull-api, de82b61)

## Verdict: gate PASSED (0 critical, 0 high, 0 medium, 0 low)

Scope: `apps/api` and `apps/web` of this branch, and the cuts in `seed.ts`. The engine, the Modal app and
`packages/editdoc` are p2-editmode's review; they were only read where the API depends on them.

## Checked and fine

- Only `clips` and `edit_full` can be asked for. `edit_full` takes only a finished upload of the caller, with the editor
  on, and `autoEdit` holds two fields of fixed words. Links, other kinds and others' uploads are refused before a probe.
- Length is the probe's, kept with the upload, never the browser's; over 901 s is refused before a hold. `fetch` measures
  again against 900 s and the hold's `maxSeconds`.
- Money: 10 minutes holds 72 credits; the charge is cost times margin, never above the hold. One clip, `n` 1, only.
  Admission, queue, cost caps and unpaid limits are those of any job.
- Too long once cut: paid work that is not charged, but `too_long` counts as unpaid. Five a day, then the unpaid budget.
  So it gives no more than other failures do.
- Cancelled before its video arrives: no clip row, so no download, preview or document, though files are in storage.
  The data export lists files without links.
- `doc.json` is read only from the job's own folder, which no upload link reaches, goes through `parseEditDoc` with a new
  id and rev 0, and within the account's limits. A render compares its asset with `video.json` and refuses a mismatch.
- Ownership: clip, edit, download and render all name the signed-in user. The template is the one kept with that job, is
  put on through the document's validator, and is one step to undo. It is not sent to the engine.
- A later render or AI edit carries `auto` in its source but is not started as `edit_full`.
- Website: offered only with the server's editor flag (the server refuses anyway); titles and words are React text, no
  raw HTML. The privacy page says the AI gets the words of the whole recording.

## Small, not counted (cost and product)

- A 12 to 15 minute recording with little to cut fails only after speech and model are paid, and counts against an honest
  person's five a day and unpaid budget.
- "Tell the AI" holds 8 credits ($0.08) while the engine may spend up to $0.17. Ten-minute documents become normal with
  this feature; the loss is ours, within the daily caps.

## Tests run

API 345 pass and type check; web 771 and type check; editdoc 36; API end-to-end run passes; security suite passes
(exit 0) against `wrangler dev` with the editor on. Three temporary probes (six too-long jobs, cancel before the video,
other kinds and another's upload) passed and were removed. No finding, so no failing test is added.

## Re-check: fixed price (0bb3b8e)

**Verdict: gate PASSED (0 critical, 0 high, 0 medium, 0 low).** 120 credits per 10 minutes, the founder's price. The
"Money" line above is replaced by this.

- The flat charge needs a clip row, which only a signed `clip_ready` of a going job makes. Failed or cancelled before it:
  the hold is given back whole. A `clip_ready` or `done` after that, or racing a cancel, charges nothing without a clip.
- It is what is still held, so never above the quote. Repeated and doubled `clip_ready` and `done` events charge once.
- Failure after delivery keeps the charge, and the person keeps the video. Renders and AI edits of it are priced by cost.
- `done` with no video (the engine does not send that) still charges by cost, as before, not the flat price.
- Quote: one credit per 5 s, rounded up, at least 1, at most 181; from the probe's length. Refunds, clawback, daily
  credit limit and cost cap code are unchanged. A running job now counts higher against the cost caps (the safe side).

Small, not counted (founder's call): a recording of a few seconds pays 1 or 2 credits, which may be less than it costs us
(not measured; the old quote started at 27). 100 welcome credits can start up to 100 such jobs, held to 50 a day and the
account's daily cost cap. A minimum price would end that.

Tests: API 345 and type check, web type check. Web: 768 of 771 in one run with the machine at load 70; the two files with
the three timing failures pass on their own. Temporary probes of the points above passed and were removed.
