# Security review: faster first clip

Reviewed `git diff main...p1-faster` at 16f78ac: one commit over base 1bcb6da (opening of a long video picked from by
itself, clip told before its caption, 12 proofreading requests at once in the cloud). `main` has since moved to e7add8e;
the merged tree was not run.

Run, changed sources touched: engine lib 1549 passed, 7 ignored (with `packages/captions` built); step 47 passed; Modal
78 tests, 8 skipped. No outside or paid service was called.

Merge gate: **PASS**. No medium or higher. One low, with a failing test.

## Low

### L1. The caption of a clip handed on early is lost

Where: `crates/step/src/steps/pick.rs:99-117` (`tell`), `crates/step/src/steps/render.rs:107-108`,
`deploy/modal/orchestrator.py:431-440` (`ready`).

What happens: the render now starts before the caption is written. It reads `clips/<n>.json` without one, `pick` then
uploads the captioned file, and the render, which takes longer, uploads its own copy over it. In the usual timing every
early clip ends with no caption in its clip file, though the model call for it was paid. Also:

- `result.json` then gets the caption from `pick`'s line, which is not written in Roman letters as the render's is
  (`upload`, `pick.rs:130`), so a Hindi video may show Devanagari.
- A caption that arrives after the render has ended is in neither place.

No page in the cloud shows captions yet, so nobody sees this today. No effect on charging or on the video.

Fix: have the render read the stored clip file again before it writes it and keep a `post` it does not have itself (or
have `pick` put captions in a file of their own); transliterate the caption in `pick`'s `upload`.

Test: `a_caption_written_while_its_clip_renders_is_still_on_the_clip_afterwards` in `crates/step/tests/pick.rs`. It
renders a real clip: needs `packages/captions` installed and built, about 80 s in a debug build.

## Notes (no change needed to merge)

- Clips from the opening keep their place, and take up to two of the three early places on a score of 7 from a request
  that saw only the first 8 minutes. With one clip asked for, a long video can give the best of its opening, not of the
  whole. A product choice; a higher bar for the opening, or at most one clip from it, would limit it.
- A clip is charged for what the job has cost when it arrives, which does not yet hold the picking's AI cost. Cancelling
  after the first clip pays no pick cost, and such a job does not count towards the five unpaid ones. This was so before
  for early clips; the opening makes the first one arrive sooner. The account's daily cost cap still bounds it.
- A cancel counts requests on the way at their worst price in the cost caps. With 12 proofreading requests that is about
  $0.19 instead of $0.06, and the opening's request adds about $0.32. Nobody is charged for a cancelled job.

## Checked and holding

- Spend cap: the opening's request, the early ending checks, captions and the 12 proofreading requests all go through
  `Metered`. The hold is taken under one lock, one account per video and job across meters and threads, so the ceiling
  can still be passed by one lone request at most. Holds are settled on answer, error and panic.
- No clip twice: opening and first-pass finds hand on under one lock, which also keeps the order of the events equal to
  the saved order, so numbers match on a retry. Repeats (over half of the shorter, same length kind) are refused then and
  removed from the final pick; charges are once per clip number.
- Cancel: every request runs inside the `pick` or `transcript` process, which a cancel kills as a group. The scope joins
  all threads, so none outlives the step.
- Captions and charging: the second `told` line starts no render and no event; `clip_ready` and its charge are once per
  clip. The caption is cut to 4000 characters and only taken for an allowed number. A failed caption leaves the clip.
- Quality checks: the opening goes through the same word checks (sponsor, category, chapter, start), short-clip rule,
  overlap merge, ending check (no hand on when it cannot be asked), lean, rank and the total of 7. It is picked only
  inside the chosen part of the video. A failed opening request fails nothing and is covered by the first pass.
