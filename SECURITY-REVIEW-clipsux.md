# Re-check: p2-clipsux at 9b54c5b

**PASS**. The medium and the low below are fixed.

- The review's failing test (`crates/step/tests/pick.rs`) passes, unchanged since b325b97.
- `render.rs` now says `reason`. `why()` transliterates it first and then drops it whole if the engine's `address` filter
  (the titles' one) matches. `pick` uses the same function.
- Length: 300 in the orchestrator and in the API, which also strips control and direction characters. A clip without a
  reason is stored as NULL.
- Rendering: React text in the cloud card (and text and `title` in the desktop card). No HTML, no link.

## Phone numbers: not blocking, recommended as a small follow-up
`address` does not match them, so "Call +91 98765 43210" would be shown. The risk is low (plain text, only the job's
owner sees it, titles are the same). It is still model text, from a stranger's video, printed in our own interface, and
the fix is cheap: in `apps/api/src/events.ts` blank the reason when `hasContact` (`faceless.ts`, export it) matches. That
one already leaves year spans and counting alone.

## Tests
API 447/447. Web 900/900. `clipkit-step`: unit tests 37/37 and `--test pick` 4/4.
Not run: the other engine and step tests, Modal, tsc, Playwright.

---

# Review: p2-clipsux at 43e7c84 against main (31d13aa)

**FAIL** (1 medium, 1 low)

## Medium: the "why" never reaches a real job
`crates/step/src/steps/render.rs:193` (the render's result) has no `reason`. The orchestrator builds every clip from
that result (`deploy/modal/orchestrator.py:478`, `clip()`), so `clip_ready` always carries `""` and the API stores NULL.
Only `pick` says the reason (`steps/pick.rs`, `listed()`), and the orchestrator does not carry it over. The card shows
the "why" with the mock only.

Fix: in `render.rs` add `"reason": rendered.scorecard.as_ref().map(|card| speech::roman::transliterate_text(&card.reason))`.

Failing test: `crates/step/tests/pick.rs`, last check of `a_caption_written_while_its_clip_renders_is_still_on_the_clip_afterwards`.

## Low: no address filter on the "why"
`apps/api/src/events.ts` (`const reason`) strips control and direction characters and cuts at 300, but keeps web,
e-mail and phone addresses. The words come from a model that read a stranger's video. They are plain text, not a link,
and only the job's owner sees them (titles and captions are not filtered either).

Fix: blank the reason when it matches the contact forms in `apps/api/src/faceless.ts` (`hasContact`).

## Checked, no finding
- Length: 300 in the orchestrator and again in the API. Rendered as React text.
- Download all: the browser follows the signed links of the one job, which `getJob` reads by `job_id` and `user_id`.
  No server zip, no new endpoint.
- Errors: the new messages are fixed text keyed by code (`Object.hasOwn`); what was typed is not echoed.
- Migration 0017: one nullable column, no other 0017. The data export gives a person only their own.

## Tests
API 447/447. Web 899/900: one `NewVideo.test.tsx` drop test timed out under load (about 60), 23/23 alone three times.
tsc clean in both. Modal 133 OK (9 skipped). Playwright not run.
