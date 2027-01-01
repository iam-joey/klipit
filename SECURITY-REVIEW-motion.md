# Security review: motion graphics (p2-motion)

**Verdict: FAIL.** No security hole found. One listed check fails: overlays do not stay clear of the captions (M1, M2).
The flag is off, so nothing reaches users today.

Reviewed `git diff main...p2-motion` at f10932a.

## Findings

### M1 (medium): a moment lies on the captions after a layout change

- Where: `packages/captions/src/scene.ts` `motionItems`, lines 742-756.
- What: the room is worked out only from the part the moment starts in. A moment lasts up to 10 s. When the next part puts the
  captions (or title, or faces) somewhere else, the graphic stays where it was and covers them. All five kinds overlap.
- Fix: take the room from every part the moment covers (or from the caption items actually drawn during it), or end the moment
  at the layout change.
- Test: `a moment that runs on into another layout stays clear of the captions there`.

### M2 (medium): captions set to "behind" break the room

- Where: `packages/captions/src/scene.ts` line 753 against lines 355-357.
- What: motion takes the caption zone of `behind`. The captions are drawn in `behind.otherwise` wherever there is no matte, so
  the two disagree. `behind` is a normal choice in the editor document and in AI edits.
  - Podcast: the free band has height 0. Gauge, quote, count and pop draw nothing or nonsense (count asks for a 0 px font).
    Quote and count still darken the whole video (`motion.ts` lines 274 and 442).
  - Gaming: every kind is drawn on top of the captions.
- Fix: use the zones the captions are really drawn in. If the free room is too small (about 100 x 60), leave the moment out,
  with no dimming.
- Tests: `with the captions behind the speaker ...` (podcast, gaming) and `a moment with nowhere to be drawn does not darken the video`.

### Low

- **L1** `apps/api/src/edits.ts:358` `addsMotion`: if the flag is turned off after moments exist, cutting a part a moment is pinned to
  sends `{seg: null}` (web `unpin`, `model.ts:91`; AI edit; `tidy.ts:147`). That counts as adding, so the change is refused
  with 503. Fix: treat a patch that only unpins or removes as allowed. Found by reading the code, no test.

### Notes

- Two copies of one source stretch, each with a moment, would lower to overlapping times that the engine rejects. Only a
  hand-made patch can do this. Not checked whether the engine accepts copied kept stretches at all.
- One very long word overflows the quote card or the side-text sub line. Looks only.
- Deploy the engine before turning the flag on: the clip file refuses unknown fields.

## Checked and sound

- Validation: count and gauge numbers are finite and bounded, emoji from a fixed list, text length counted in code points,
  control characters and surrogates refused, 12 moments at most, one at a time, 10 s each. TypeScript and Rust agree.
- Render cost: no new canvases, loops are bounded by text length and fixed counts.
- AI suggestions: text goes through the address filter; the cost and token caps are unchanged; the ops are not offered when off.
- Flag: `MOTION_ENABLED` is `false` in `wrangler.toml` and gates the patch, the AI suggestion, accepting it, the job and the prompt.
- ffmpeg: motion text is drawn into pictures only. None of it reaches a filter string.
- Instagram: a sweep of three layouts, every caption place and all five kinds found nothing outside the safe area or under the
  buttons, and no title overlap.

## Tests run

- Engine and step (cargo): 1702 passed, 0 failed.
- API: 390 passed, type checks clean. Web: 819 passed, type check clean.
- Editdoc: 52 passed, type check clean. Modal: 102 run, OK (8 skipped).
- Captions: type check clean. The only failures are the 4 new tests in `packages/captions/test/motion.review.test.ts`.
  The 40-second speed test failed once under heavy load and passed alone.
