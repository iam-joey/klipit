# Security review: AI edit, engine step (p2-aiedit, 767ed51)

## Verdict: gate PASSED (0 critical, 0 high, 0 medium, 4 low)

Four failing tests in `crates/engine/src/aiedit/tests.rs` (`review_*`) state what must hold. They fail until fixed.

## Low

**L1. A cut can make a patch the editor refuses.** `ops::limits` checks segments, zooms and effects, not sounds
(4 a second). Removing pauses can push sounds together: `applyPatch` then answers "at most 4 sounds can begin in one
second". The API fails the job after the model was paid for. Overlays, texts and stickers pinned to output times are not
checked either (read, not tested). Fix: mirror those limits, or have the refusal said here.
Test: `review_cutting_pauses_never_crowds_the_sounds`.

**L2. The summary can claim a filler that is still there.** With overlapping words (two speakers), the hole starts at
the earlier word's end, so the filler stays heard and captioned, and the summary still says "Removed 2 filler words".
Fix: count only words whose midpoint falls in a hole.
Test: `review_a_filler_said_over_another_word_is_removed_or_not_claimed`.

**L3. The address filter in `shown()` is easy to pass.** `t.me/...`, `wa.me/...`, `evil.com:443/x`, a full-width dot and
`.co` all get through, in the note (up to 200 characters shown to the person), titles and caption fixes. A stranger's
transcript can ask the model to write such a note. Fix: treat any `name.tld` (with port, and the other dot characters) as
an address; or show a fixed sentence in place of the model's note.
Test: `review_no_address_gets_through_in_a_note_or_a_title`.

**L4. The stated most an edit costs ($0.17) is not enforced.** `MOST_USD` only guards the second request. 3000 long
words make a first request that may cost $0.23 (more with non-Latin words). Only the job ceiling ($3 on a server) applies.
Fix: count `budget::worst` before the first request, or cap the length of the question.
Test: `review_no_request_that_could_cost_more_than_documented_is_sent`.

## Checked and fine

- Fixed list only: schema (`additionalProperties: false`, enums, ranges), `deny_unknown_fields`, allow-lists for names.
  The patch can touch video, captions, title, zooms, effects, look, ending, and unpin items. No asset, path or link field.
- Injection: the transcript and title are inside the video's block with brackets neutralised; the instruction has `<>`
  and unseen characters removed and is at most 500 characters; the guard sentence is added. No secret is in the prompt.
  An obeying model can still cut or retitle: visible and undoable.
- At most 2 requests, 6000 output tokens and 120 s each. ZDR and "no data collection" rules apply (OpenRouter path).
- Summary: fixed phrases, numbers and allow-listed names; the only free model text is the note. Nothing on the website
  shows it yet. It may hold `<` and `>`: render it as text only.
- Plain filler or pause asks use no model; negations and mixed asks go to the model.
- Cuts, anchors, transitions, removing the first or last part and hook-first ranges give patches `packages/editdoc` takes.

## For whoever wires or merges it

- `main` (dde2fc4) merges clean; `cargo check --all-targets` of the merged tree passes.
- p2-engine: one text conflict, `crates/step/src/grant.rs` (keep both sides; the test's `STEPS` list has all six).
  `job.rs`, `main.rs` and the doc merge by themselves.
- p2-engine's `Job.check` and `orchestrator.check_edit` refuse any `kind` but `edit`. `ai_edit` must be accepted by the
  orchestrator and not passed on inside the step's `job`.
- p2-engine's list of steps an edit job may not run (`main.rs`) should include `AiEdit` (the grant already refuses it).
- API: "released on failed" leaves a paid request uncharged. Read the failed job's usage (`spent`) and keep the hourly
  limit counting failures. Treat `patch.json` and the summary as untrusted input.
- Small: the step keeps the speech keys though it needs only the model's; `captions_off` then `captions_on` in one reply
  leaves them off; repeated edits repeat their phrase in the summary.

## Tests run

Engine lib: 1553 pass, 6 ignored, the 4 review tests fail; one export test needs `packages/captions/node_modules` and
passed with them. Step crate: 46 pass.
