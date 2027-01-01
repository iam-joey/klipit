# Security and edge-case review: cutting by the transcript (`p2-transcript`, `f57017a`)

Scope: `git diff main...p2-transcript` (merge base `2fe0c7f`).

**Verdict: pass to merge. One medium to fix before the engine or API writes `cuts` records, two lows.**
No injection, limit or server-side hole was found.

## M1 (medium, not reachable yet): changing the strength puts back what the person removed themselves

Where: `apps/web/src/cloud/editor/cuts.ts`, `setStrength`, the `back` list.
What happens: every record that the new strength does not take is "put back", also one that was never taken at the old
strength. A neighbouring part grows over it. Trim the start of a part to just past a `strong` repeat (never cut at
`normal`), or delete the part that holds it, then pick `light`: the removed talk is in the video again, without being
asked for. Something removed on purpose (a name, a private remark) can be exported.
Reach: only documents with a record that has a `level`. The server writes none yet, so no real document does.
Fix: put back only records that the old strength took and the new one does not (`wanted(cut, old) && !wanted(cut,
new)`), and leave a record alone where a part next to it was trimmed or deleted since (a part touching only one side of
the stretch, where the cut left one on each side). The first condition alone fixes the two tests, not a record that was
in force and whose surroundings the person then removed.
Test: `apps/web/src/cloud/editor/cuts.review.test.ts`, "M1" (two tests, fail today).

## L1 (low): long, much-cut clips freeze the page

Where: `cuts.ts` `setStrength` (a full parse and check of the document for every record), `Transcript.tsx` (every part
looks through every word on each frame of the player), `EditorPage.tsx` (`canCut={!!cutWords(doc, selected)}` does the
same on each frame, also with nothing chosen), `cutsTold` (records times words on each change).
Measured on a busy machine (load 25 to 50, so read them as upper values), 10 minutes of video, 1,500 words:

| Records | Change strength | `cutWords` (each frame) | `cutsTold` (each change) |
|---|---|---|---|
| 40 (90 s clip) | 26 ms | 2 ms | 2 ms |
| 150 | 0.7 s | 27 ms | 29 ms |
| 450 | 7 s | 0.6 s | 0.7 s |

Only the person's own browser. Fix: sort words into parts once (`useMemo`), ask `cutWords` only when something is
chosen, and in `setStrength` check the whole document once, falling back to record by record only when it is refused.

## L2 (low, for the work that fills `cuts`): "never cut it again" is not kept by the other cutters

Where: `apps/api/src/tidy.ts` and `crates/engine/src/aiedit/ops.rs` (`cut_fillers`, `cut_silences`, `cut`) do not read
`cuts`. "Remove the ums" or "cut the pauses" takes out again a filler or pause that was brought back (`keep: true`).
The person asks for it and sees the suggestion first, but `docs/phase2-editing.md` promises otherwise.
Fix: skip stretches of `keep` records in both, when they learn to write records.

## Checked and holding

- **Limits:** at most 2,000 records; `reason`, `level` and `cutStrength` are fixed lists; unknown fields, reserved and
  `__proto__` ids, negative, infinite and past-the-end times are refused. Records change nothing that is drawn (the
  clip file leaves them out).
- **Server:** `apps/api` checks patches with the same package, so it applies the new limits; size limits of documents,
  patches and history hold as before. The AI step's reader ignores the new fields, so documents with cuts still open.
- **Undo:** forty random runs of cutting, bringing back, cutting again and switching: each accepted patch is undone
  exactly by its inverse, and a brought-back record stays in through every switch of strength.
- **XSS:** transcript words, fixed words, titles (`Heard as "..."`) and the cut list are React text and attributes; no
  raw HTML anywhere in the web source.
- **Ranges:** a record of a second video asset is not held to that asset's length; it has no effect, as the video is cut
  from one source.

## Checks run

`packages/editdoc` 30 pass, type check clean; `apps/web` 776 pass, type check clean; `apps/api` 300 pass. With the
review's file: 2 pass, 2 fail (M1). `git merge-tree` with today's `main` shows no conflict. Browser tests (Playwright)
were not run.
