# Security review: "AI edit my video" (job kind `edit_full`), head cd3df49

Scope: `git diff c0d2ec4..cd3df49` (engine `tighten`, step `clean`, grants, Modal orchestrator, editdoc, captions).
The API side is not part of the branch, so nothing here is reachable by users yet.

## Verdict

PASS to merge (no security hole found). Fix M1 before the API offers the job. Merging into today's `main` has
conflicts (`docs/phase2-editing.md`, editdoc `validate.ts` and its test), so the merge result needs a test run.

## Findings

### M1 (medium, reliability and money): one word timed past the end of the video fails the whole job

- Where: `crates/engine/src/tighten/mod.rs:328-333`.
- What: words with `start >= duration` or `end < start` are filtered out, and then any difference in count is
  reported as `BadFile` "The words of this recording are not in order."
- How it happens: speech services (Whisper in particular) can time the last words past the end of the audio.
  Nothing earlier clamps them. The speech has already been paid for; the user is told the file is unreadable, and
  the cost counts against their unpaid budget. Retrying gives the same words, so it fails again.
- Fix: drop (or clamp to `duration`) such words and carry on. Keep the refusal for words really out of order only.
- Test (fails now): `tighten::tests::review_a_word_timed_past_the_end_of_the_video_does_not_fail_the_edit`.

### L1 (low, money): the 10-minute output limit is checked after the paid model call

- Where: `crates/engine/src/tighten/mod.rs:338` (model asked) and `:390` (limit checked).
- What: a recording of 10 to 15 minutes with little to cut pays speech and the model, then fails `too_long`.
- Fix: refuse before asking when even the rules' cuts plus the most the model may take cannot reach 600 s. The API
  and website should say that a recording over 10 minutes may not fit.

### L2 (low): very choppy renders lose frames where a process has a low thread limit

- Where: `crates/engine/src/export/encode.rs:39-45` (every part has its own `scale`, each with its own threads).
- What: on a Mac with ffmpeg 9 (8 cores, 2048 threads a process) a render of 270 parts came out 10 s short and one
  of 450 parts about half as long. The export's own check refuses it, so nothing bad is delivered.
- On the engine's ffmpeg (7.1.6, Linux container, 4 CPUs, 6 filter threads) 450 parts at 1080p gave every frame:
  2272 threads, 6.3 GB peak memory, without captions or sound. Not checked on Modal itself.
- Fix: lower `-filter_complex_threads` when there are many parts (e.g. `min(threads, 1500 / parts)`, at least 1).
  That also lowers memory. A later re-render of such a document must go to `render_big` (`render` stops at 6 GB);
  `edit_machine` already sends anything with jumps there.
- Test: `tighten::tests::review_hundreds_of_cuts_render` (ignored, heavy; `REVIEW_PARTS` sets the size).

### Notes (no change needed to merge)

- A word that is only U+FEFF survives `line()` in `tighten/doc.rs` (Rust's trim keeps it) and the editdoc
  validator then rejects the whole document ("must not be empty"). Very unlikely from a speech service.
- The canvas height 608 (16:9) is now allowed for any edit document, not only `edit_full` ones.
- Kept slivers under 0.6 s with no word are dropped without a cut record, so they cannot be brought back.
- The transcript review's M1 (`setStrength` restores trimmed or deleted talk) becomes reachable once the API gives
  `doc.json`, with its `level` records, to the editor.
- For the API work: accept the `clean` step's events, price the long render inside the hold, map 16:9 in
  `apps/api/src/seed.ts`, and deploy the engine first (an older engine drops `kind`).

## Checked and sound

- Transcript prompt injection: words are numbered, shortened and wrapped so the closing tag cannot be forged; the
  reply is held to a fixed schema (no extra fields), ranges must lie inside the word count, and the share and number
  of cuts are capped. The worst a transcript can do is cut its own video within those caps.
- Model cost: $0.065 cap counted from what is on disk, each call written at once, restored on a retried step, and
  told on failure (`spent` covers `clean`).
- Length limit: taken from the probe and the decoded sound in `fetch`, not from claims; refused in Modal and Rust.
- Kind routing: uploads only, no `edit` or `ai` alongside, `autoEdit` values from a fixed list, in both the
  orchestrator and the step; `clean` refused for other jobs and `pick` refused for this one.
- Grants: `clean` reads the video's facts and transcript and writes the clip file, the document and the carried
  usage, all under the job; it opens no media.
- Documents: a 450-part tall one and a wide one pass `parseEditDoc` and `toClipFile`.
- L5 fix 1a40100 (already merged): quick look only, nothing found.

## Tests run

- Engine lib: 1574 pass (two first failed for no captions folder and for machine load, and pass when rerun), plus
  the new failing M1 test.
- `clipkit-step`: all pass in three full runs; one earlier failure of `edit_full` under load (the build folder is
  shared with other worktrees).
- Modal: 94 run, 8 skipped; the memory measurement test fails under load and passes alone.
- editdoc: validate, patch, security, timeline and editor tests pass (24). `lower.test.ts` was not run.
