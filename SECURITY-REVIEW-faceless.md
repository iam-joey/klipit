# Security review: Phase 3 faceless videos, API side (branch p3-faceless, 21b3b29)

**Verdict: FAIL.** High 0, medium 2, low 4.

The API code holds up. Both medium findings are gaps in `docs/phase3-faceless.md`, which the engine is to be built from,
and each is a sentence or two to fix. `FACELESS_ENABLED` is off, so nothing is exposed today.

Tests at 21b3b29: `npm run check` passed, `vitest` 378 of 378 passed. `apps/api/test/faceless.security.test.ts` (added
with this review) fails on purpose until M1 and M2 are fixed.

## Checked and holding

- **Switch.** All four routes answer 503 `not_yet` unless `FACELESS_ENABLED` is `"true"` (401 first when signed out).
  `POST /api/jobs` refuses `kind: "faceless"` (400). Jobs already queued still run if the switch is turned off;
  `ADMISSION_PAUSED` stops those.
- **Money.** Hold 9 / 36 / 45 / 51 credits, charge never above the hold. A failed video (`internal`, `not_allowed`), a
  cancelled one and a `done` with no clip are charged nothing and the hold comes back. Three copies of `done` sent at once
  charged once; a `failed` after `done` changed nothing; `clip_ready` then `failed` charged for the delivered video only.
  Five different video requests at once made one job.
- **Caps.** Global cost cap and pause (503), the account's cost cap (429), the daily credit cap (402), 15 scripts an hour
  and 6 videos an hour (429) all apply.
- **Input.** Length limits apply to idea, lines and pictures; newlines and control characters become spaces; the browser
  cannot set `say`, `title` or anything else the engine is sent beyond line `text` and `picture`. Another account's draft
  is 404.
- **AI label.** No request field reaches it, and the editor refuses a faceless job (`POST /api/edits` 404). The label
  itself is the engine's to draw and has to be checked there. A person can still crop a downloaded file in any editor.
- **Where filtering lives.** The contract says: in the engine, not the API ("Safety"). The API passes `picture` text
  through unfiltered, which is right only as long as the engine does what the contract says.

## Medium

### M1. Picture descriptions written by the model skip the filter

"Engine" step 2 (`voice`) fills `say` and filters. Step 3 (`pictures`) then fills the missing descriptions and draws them,
with no filter in between. A line the person changed or wrote has no description unless they gave one, so this is the
normal path. Their line is data to the model that writes the description, and that output (a brand, a real person, an
address) goes straight to the image model. fal's safety checker does not check for those.

Fix: in step 3, filter each filled description before it is drawn, and say so in "Safety".

### M2. Addresses are not refused

The refusal list names real people, brands and several kinds of content, but no street, web or e-mail addresses or phone
numbers. `"Visit 12 Baker Street, London"` and a picture of "the house at 12 Baker Street, with its number on the door"
are accepted by the API and allowed by the contract's filter: a way to point a video at somebody's home. "No writing
inside a picture" is a drawing rule and does not stop the house being drawn or the address being spoken and captioned.

Fix: add addresses, phone numbers and other details of private persons to what the filter refuses, for lines and picture
descriptions alike.

## Low

- **L1. The word limit counts spaces.** Eight lines of 200 digits (1600 characters, minutes of speech) pass the 85 words
  of a 30-second video. Only the engine's `maxSeconds` and `maxUsd` then hold, and a job it stops there is ours to pay.
  Fix: also cap the characters in all.
- **L2. Invisible or broken text is accepted.** An idea of three zero-width joiners or Hangul fillers (U+3164), or one
  with a lone surrogate (`\ud800`), starts a paid script job. Strict JSON readers in the engine may also reject the lone
  surrogate. Fix: require a letter or digit other than a filler, and call `toWellFormed()`.
- **L3. The script's title is not in the filter list.** The model writes it from the idea; it is shown and stored as the video
  job's title. "Safety" names only the idea, lines and descriptions.
- **L4. Failure paths not in the tests.** `faceless.test.ts` has no engine `failed` for a video after spend, no repeated
  `done`, no `clip_ready` then `failed`, no global cost cap or pause, and no hourly limits. All behaved correctly when
  tried by hand (above). The test named "stops at the daily cost cap" only tries the account's cap.
