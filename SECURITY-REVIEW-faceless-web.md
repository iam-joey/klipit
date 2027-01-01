# Security review: faceless videos, website and the two API changes (`p3-faceless-web`)

Reviewed `git diff main...p3-faceless-web` at 03ba64d (merge base 436044e).

Run: API 390 tests and `npm run check` pass; web 824 tests and `tsc` pass; the `e2e-phase1` browser suite (mock API)
passes, 10 of 10; a temporary browser run of the whole faceless flow at 375 px and 320 px passed. No outside or paid
service was called.

Merge gate: **PASS** at 221bdfc (re-check below). The first pass, at 03ba64d, failed on M1.

## Re-check at 221bdfc

| | Status | What was checked |
|---|---|---|
| M1 | Fixed | The review test is unchanged and passes. The five addresses above are refused; `5 Ways To Drive Better` and the other innocent titles are still kept. |
| L1 | Fixed | Numbers after a `+` and in five pairs are refused. Digit by digit with no `+` still passes, as intended: the engine's filter has to catch it. |
| L2 | Fixed | `/faceless/:id` and `/api/faceless/scripts/:id` are hidden by `cleanAddress`; the two collection addresses are left. |
| L3 | Fixed | A ready script shows a spinner while prices load, and says so when there is none for its length. |
| L4 | Fixed | The idea page warns when the credits may not reach the video. |

One new note, low, no change needed: the pairs rule also reads a countdown from twenty (`20 19 18 17 16`) as a number.
Such a draft is dropped and not charged; such a line gets a 400.

Run: API 391 tests and `npm run check` pass; web 825 tests and `tsc` pass. The browser suites were not run again.

## Medium (fixed)

### M1. The narrower street check lets plain addresses through

Where: `apps/api/src/faceless.ts:39-48` (`NAME`, the street pattern in `CONTACT`).

What happens: a street word followed by any capitalised word no longer counts, full stop or not. These were refused
before this branch and are now accepted in an idea, an approved line, a picture description and a draft:

- `Visit 12 Baker Street London`
- `Rohan lives at 12 Baker Street. Visit him.`
- `A walk to 45 MG Road Bengaluru`
- `The house at 12 Park Avenue New York`
- `221B Baker St. London`

The second is the ordinary shape of a script line. This weakens the fix for M2 of `SECURITY-REVIEW-faceless.md`, and the
engine's filter, which is the real check, is not built yet.

Fix: only bare `St` needs the "no capitalised word after" rule (for `St Paul's`). Take it off the other street words:

    (?:(?:[Ss]treet|[Rr]oad|Rd|[Aa]venue|[Ll]ane|[Bb]oulevard|[Nn]agar|[Mm]arg|[Cc]olony|[Gg]ali)(?![\p{L}'’])
      |St(?![\p{L}'’]|\s+\p{Lu})|[Dd]rive(?=\s*(?:[,.;:!?)]|$)))

Tried: it refuses the five above and still accepts every innocent title in `faceless.test.ts`.

Test: `apps/api/test/review/faceless-web.test.ts`.

## Low (fixed)

- **L1. Phone numbers in pairs pass.** `+91 98 76 54 32 10` and `98-76-54-32-10` were refused before and are accepted now
  (no group of three), as is a number spelled digit by digit, which the countdown exception allows. Fix: count a run with
  a leading `+` whatever its grouping.
- **L2. The script's id goes to analytics.** `cleanAddress` (`apps/web/src/cloud/scrub.ts`) hides the ids in `/jobs/`,
  `/uploads/`, `/edits/` and `/edit/`, not in `/faceless/:id`, and `job_started` is sent from that page (rule W8). Fix:
  add `faceless` to the first pattern.
- **L3. A ready script can show as still being written.** Until the prices arrive, and for good if they hold no entry for
  the script's length, `ScriptView` shows "Writing your script" with a Cancel button (`apps/web/src/cloud/Faceless.tsx`).
- **L4. Credits for the script but not the video** are not warned of on the idea page (both prices are shown there).

## Not charging a dropped draft: holds

- The draft is not delivered: the script route answers `failed` with no title or lines, the job holds none of it, the
  export lists the file by name only, and `POST /api/faceless/videos` answers 409. Nothing signs a link to it.
- It cannot be farmed: dropped drafts count in the 10 a day for one-step jobs (the 11th ask is 429) and in the lifetime
  unpaid budget, so at most about $0.30 a day of our cost, stopping at that budget. Both counts rest on the engine
  reporting what it spent, also for a draft we then drop.
- Only `faceless_script` ending `done` gets `draft_dropped`; the browser cannot set an error code.

## Website: holds

- **Switch.** The nav link and both pages need `me.faceless`; otherwise "Page not found". All four API routes are gated.
- **Input and drawing.** Idea 300, line 200, picture 400 characters in the page and again in the API, with the word,
  character and line limits of the length. Everything is React text; a `<img onerror>` idea shows as text.
- **Price.** Both prices stand above "Write the script", and the video's above "Make the video"; neither button works
  before the prices are in or without enough credits. The charge is never above what is shown.
- **Made with AI.** On the video's page and in the list, from the job's kind, with no setting to hide it; the editor
  refuses these jobs. The mark inside the video is the engine's and is checked at its gate.
- **Errors and refunds.** Refused, failed and dropped scripts say why; the balance is read again; a second click or a
  lost answer gives the same job.
- **Phones.** No sideways scroll at 375 or 320 px on the idea, script (also with a 200-letter word), progress, result and
  failure screens.

## Before the flag goes on (not this branch)

The engine's filter; fal.ai on the privacy page (the contract says so).
