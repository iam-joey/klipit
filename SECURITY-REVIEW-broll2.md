# Security review: b-roll made usable (p2-broll2 1f4e57b, against main 34a10cf)

## Verdict: gate PASSED (0 critical, 0 high, 0 medium, 4 low)

No way found for one person to read or use another's files, or to put an upload into the shared gallery. The four tests
are in `apps/api/test/broll.security.test.ts` and fail until fixed.

## Low

**L1. A full gallery stops new stock footage for everyone.** The gallery has 200 GB and nothing leaves it. When it is
full, `intoGallery` gives null: `POST /api/broll/clips` then answers "That video cannot be used", and a found-footage
job fails as `bad_reply`, which by `PAID_AI_EDIT_SQL` is charged for the model (seen in the code, not run). Any signed-in
account can add 200 videos of up to 80 MB a day at no credits and delete its own copies while the gallery keeps them, so
a few accounts fill it in days; ordinary use fills it too.
Fix: when there is no room, copy the file straight into the person's own videos (or drop the oldest of the gallery).
Test: `a full gallery does not stop anyone adding stock footage`.

**L2. Upload links leave files nothing removes.** A link works for 15 minutes, also after `complete`, and after `DELETE`
of the pending clip (which frees the room at once). What is sent then stays as `u/<user>/broll/incoming-<asset>` until the
account is deleted: no row, so no sweep and no count. 20 links a day of 80 MB is 1.6 GB a day for each account, and the
privacy page's "1 day" for unfinished uploads does not hold for it.
Fix: remember each link's key until the link has run out and delete it then, or an R2 lifecycle rule (upload under a
prefix of its own), which the test would need to be changed for.
Test: `what is sent to an upload link after it was used is deleted`.

**L3. The 100-video and 2 GB limits can be passed.** `room` reads, then `uploadClip` and `keep` insert; requests made
together all pass (8 at 99 videos made 107). Bounded by the rate limits (20 uploads, 200 adds a day).
Fix: put the condition in the `INSERT ... SELECT ... WHERE` itself.
Test: `requests made together do not pass the limit of videos one account keeps`.

**L4. An MP4 with an empty `moov` gives a 500.** `probeVideoFile` asks R2 for a range of no bytes, and that error is not a
`RangeError`. The row stays `pending` and both files stay until the next day's sweep. Own account only.
Fix: refuse `size === start` for `moov`, or treat any read error there as not a video.
Test: `an MP4 with an empty or lying moov is refused, not an error of ours`.

## Notes (no change needed for the gate)

- `docs/integrations/broll.md` says nothing can be downloaded from the gallery. A search answers with a signed link to the
  whole file, which a signed-in person can save. Correct the sentence before a lawyer reads it for the "no standalone
  copies" rules.
- Pexels allows 200 searches an hour for all of us (180 here) and one account may make 120: two accounts can use it up for
  everyone for the hour. Pixabay is not affected.
- With `BROLL_ENABLED` switched off again, people cannot delete single b-roll videos (account deletion still removes all).
- Neither the Worker nor the engine limits the codecs of an upload, or the size of frames that change mid-stream. Only the
  person's own render, on a single-use machine.

## Checked and fine

- Gallery writes: only the Worker, from a file it fetched from an allowed host or from this job's `broll/slot-N.mp4` that
  the step wrote. Uploads go to `incoming-broll_up_<hex>` and `broll/<asset>.mp4`; no link can write a slot or a stock
  temp file. The store checks the SHA-256. Source, licence, page, author and the service's own words are kept; no search
  words, no account.
- Keys: `assetKeys` takes only this person's `ready` rows and their own logo; `check_edit` (Modal) and `job.rs` both hold
  each key to `u/<user>/broll/<asset>.mp4` or `brand/logo-<hex>`; the grant reads only those. A browser patch cannot add
  assets; `inserts` and `accept` take them from this person's rows and the server's suggestion.
- The step's `patch.json`: only new overlays of videos it brought, silent, whole frame, over words still there; sizes
  come from the Worker's and the engine's own reading, not from what the step says.
- Uploads: signed type and size, copied before they are looked at, `ftyp` first, sides 16 to 4096, 600 s, 8 MB of `moov`;
  the render probes again with file protocols only. Served as `video/mp4`.
- Stock fetch: https to exact hosts, each of at most 2 redirects checked again, 80 MB, `video/mp4`; the preview takes only
  a result of a kept search, forwards only a plain `Range`, and sets the type and `nosniff`. Pixabay's key is not logged.
- XSS: tags, authors and pages are drawn as text; a page is a link only if it is on the service (server) and https
  (browser). CSP adds only the API to `media-src`.
- `BROLL_ENABLED`: all twelve routes check it on the server, after sign-in and ownership.
- Money: one job at a time, held, capped at the hold, 10 an hour and 30 a day, counted with AI edits for unpaid failures.
- Stock keys go only to the `broll` step; ffprobe and ffmpeg inherit no key. Deletion, export and the privacy check
  include `broll_clips`; the gallery holds nothing of a person.

## Tests run

API 351 pass and the 4 new fail as intended, type check clean; web 774 and type check; editdoc 41; Modal 98 (8 skipped);
engine 1589 (7 ignored); step 64.
