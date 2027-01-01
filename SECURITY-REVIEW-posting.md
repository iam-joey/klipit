# Security review: posting to YouTube, TikTok and Facebook (p6-posting)

Reviewed: commits 3cd9701 (API) and 7f2c81c (website), merge base dcb37f8, against main 71ee300 (merges without
conflicts). API: 421 tests pass, typecheck passes. Web (a clean copy of 7f2c81c): 841 tests pass, tsc passes. Every
platform call in the tests goes to the stand-ins in apps/api/test/platforms.ts; nothing real was called.

Not reviewed: while this ran, someone else was changing the worktree (Legal/Privacy/Terms, PostDialog, cloud.css,
posting.test.tsx, two docs). Those changes are uncommitted and are left out of this commit and this verdict.

Merge gate: **FAIL** (1 medium). The flags are off, so nothing is exposed today.

## Medium

### M1. The day's limit on uploads is emptied by removing posts, so one person can use up YouTube's quota for everybody

Where: apps/api/src/posting/posts.ts:194 (the count), :209 (`deletePost`), :220 (`again`, no count);
apps/api/src/posting/accounts.ts:176 (`disconnect` deletes the posts).

What happens: "10 a day per account" counts the rows of `social_posts` that are not failed. The rows go when the person
presses Remove on a posted one, or disconnects and connects again; a post that failed after the upload is not counted,
and Try again is not checked at all. Each time the count drops, the same clip can be uploaded again. YouTube's 100
uploads a day are for the whole project (docs/integrations/youtube-upload.md), so one account with one clip, within the
60 writes an hour, can stop YouTube posting for all users in about two hours, and repeated identical uploads are also
what a platform reads as spam.

Fix: count what was sent, in a place the person's actions do not empty: for example a `social_uploads` table (platform,
external id, time) written by the worker when an upload begins, checked in `createPost`, in `again` and before a new
upload, and kept for a day (delete it with the account). Consider a project-wide YouTube count below 100 too.

Test: apps/api/test/review/posting.test.ts (3 cases, all answer 201 where 429 is expected).

## Low

- **A post that is waiting to try again cannot be cancelled.** A passing error leaves the state `sending`
  (worker.ts:116), so `deletePost` answers 409 and the website shows no Cancel. With the daily quota used up that is up
  to 30 hours, after which it may still be published; only disconnecting stops it. Put it back to `waiting` when nothing
  has been sent (`!maybeOut`).
- **One account's backlog can hold up everybody's posts.** worker.ts:163 takes the 10 oldest due posts, including those
  of an account that has one leased, which `claim` then refuses. With more than 10 due on one account (TikTok 15,
  Facebook 30 a day), other people's posts wait while it uploads. Leave leased accounts out of the query.
- **Facebook access is not revoked** on disconnect or account deletion (no `revoke` in facebook.ts); a Page token has no
  end date. Our copy is deleted. docs/phase6-posting.md says "revokes": say what is true, or keep what is needed to call
  `DELETE /me/permissions`.
- **TikTok revoke sends the stored access token even when it has ended** (accounts.ts:168, tokens last a day), so the
  grant can stay. Refresh first, then revoke.
- **"Failed" where "unsure" would be right** (YouTube): an empty `videos.list` answer after a finished upload
  (youtube.ts, `!video`), or a 4xx from the status question after all bytes went (`ask`), gives Try again and could
  upload twice.
- **Two requests refreshing at once** can mark a healthy account "connect again": the loser reads the row before the
  winner has saved, and `broken` is not cleared by the winner's update (accounts.ts:63).
- **YouTube's description limit is 5000 bytes**, the check counts UTF-16 units, so a long Devanagari description passes
  here and fails at upload.
- **A flag switched off and on again** publishes overdue posts late, however old (same for a re-enabled account).
- **Switched off, the Account page hides the connections**, so a person cannot disconnect from the website (the API
  still allows it).

## Notes

- `claim`'s `NOT EXISTS` reads the whole of `social_posts` (the unique index is partial). An index on
  `(account_id, lease_until)` would do before this has many users.
- Facebook's token calls carry `client_secret` and tokens in the query (Meta's documented form). If Workers traces are
  ever switched on, check that subrequest addresses are not recorded.
- deploy/cloudflare has none of the posting settings or secrets yet.

## Checked and holding

- OAuth: `state` is 256 random bits, stored hashed, single use, 10 minutes, bound to the signed-in person and platform;
  the callback needs that person's session, so neither side can link an account into the other's. PKCE S256 for Google;
  the redirect address is built from `API_URL`, never from the request; the way back is `APP_URL` with one fixed word.
  Scopes are the documented minimum, and Facebook's two cover scopes only with their flag. Changes need our own origin.
- Tokens: AES-256-GCM, fresh 12-byte IV each time, bound to the row; upload progress too. Not in API answers, export or
  logs; the four secrets are scrubbed. Account deletion deletes the three tables' rows and calls revoke.
- Ownership: accounts, posts, clips and files are all looked up by the signed-in user; others' ids answer 404.
- Times: 5 minutes back at most, 29 days ahead and before the files are deleted.
- Double posting: one non-failed post per account, job and clip (unique index); a lease per account longer than a cron
  run; `sent` is saved before every publishing step; lost answers are looked up, not repeated.
- Platform addresses for uploads must be https on the platform's own domain; redirects are not followed.
- Flags: connect, callback, options, create, retry and "post again" are closed when off; the cron does nothing. Lists,
  disconnect, remove and "it is there" stay open, as documented.
- Titles, text and hashtags are length-checked with control characters removed; links shown on the website are https.
- Migration 0015 only adds tables and indexes.
