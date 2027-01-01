# Whole-system review, round 3

Main at `18d9780`. Looked for what single-branch reviews miss: problems between features. No product code changed.

**Result: no high, 1 medium, 8 low.** The medium has two failing tests in `apps/api/test/review/round3.test.ts`.

## What was run

- `apps/api`: the 473 tests on main pass and typecheck passes; the two new tests fail, as meant.
- Migrations `0001`-`0019` on an empty local D1, twice (second run: nothing to apply).
- `0001`-`0013`, then rows added (jobs, clips, audit), then `0014`-`0019`: applied. Finished jobs got `told_at = 0`, the running one kept
  `NULL`, users got `email_ready = 1`, and failed sign-ins can still be deleted from `audit`.
- Every route called signed out and signed in with every feature flag off (temporary test, removed).
- The two restore tests pass with a trial edit of `RESTORE.md` (undone).
- Not run: engine, Modal and web tests, and any real service. Money, posting and email points below come from reading the code.

## Medium

### M1. The restore steps were written before posting, brand kits, templates and b-roll

`deploy/cloudflare/RESTORE.md`, section A (section B sends the reader to steps 4 and 5 of it). Point 1 applies as soon as the editor is on,
point 2 once posting is on.

1. **Step 5 cannot delete an account again.** Its table list lacks `social_posts`, `social_accounts`, `social_uploads`, `social_states`,
   `templates`, `brand_kits`, `broll_clips` and `upload_links`. The last command, `DELETE FROM users`, then fails on a foreign key for
   anyone with such a row. The account stays, with its posting tokens and queued posts.
2. **Restored posts go out by themselves.** A post that was `waiting` in the restored copy may since have gone up, been cancelled, or
   belong to a deleted account. The minute cron sends it again (within 2 days of its time). `ADMISSION_PAUSED` does not stop posting, and
   step 3 removes only sessions and links. A Facebook Page disconnected since then comes back with a token that was never revoked.
3. Smaller, same place: the audit query in step 1 omits `social_disconnect`; who unsubscribed since then is emailed again; jobs whose
   `told_at` is restored as `NULL` can be written about a second time.

**Fix:** add the tables to step 5 (posts before accounts). In step 3, also delete or mark `unsure` every post in `waiting`, `sending` or
`processing`, and `UPDATE jobs SET told_at = 0 WHERE finished_at IS NOT NULL`. Better still, give posting a pause like
`ADMISSION_PAUSED` that the restore starts with.

## Low

- **L1. A disabled account's posts can still go out for a few minutes.** `postDue` skips disabled users when it lists what is due, but
  `claim` (`posting/worker.ts`) does not look again, and one run works for up to 8 minutes. Add the `users.disabled = 0` check to `claim`.
- **L2. Switching a feature off does not stop jobs already queued.** Admission strips motion graphics when `MOTION_ENABLED` is off, but
  still starts queued `faceless`, `broll`, `hooks`, `ai_edit` and `edit` jobs. At most 5 per account are queued. `ADMISSION_PAUSED` stops all.
- **L3. YouTube's 100 uploads a day are for everyone, with no total of ours.** Ten accounts at 10 each use them up. Deleting an account
  also removes its `social_uploads` rows, so its own count restarts. Add a global count (and an alert) before posting is opened.
- **L4. A "ready" email that fails is lost and still counted.** `told_at` is set and the day's mail count taken before the send. With a
  provider outage or the test server's `resend.dev` sender (it reaches only the owner), ready mails use up the shared allowance up to 80%
  and are never retried. The cron also sends up to 20 back to back with no pacing, so a provider rate limit would drop some.
- **L5. The "never twice" guard can be cleared by hand.** Deleting a `posted` or `unsure` post removes the row that
  `social_posts_once` relies on, so the same clip can be posted to the same account again. It needs the person's own two actions.
- **L6. Deleting an account while its job runs takes that job's unreported cost out of the global cap** until the engine's next event
  (answered 404, which stops it). What is reported still counts.
- **L7. Social login cannot work on the private test server.** There `API_URL` is the `workers.dev` address, so the callback is refused
  for lack of `FRONT_SECRET`, and the cookie belongs to the other host. It fails closed, and posting is off there today.
- **L8. A recording of 900-901 s is accepted, but exporting its edit can be refused** (`too_spread`) when the speech spans more than
  900 s (`MOST_RECORDING_SPARE` against `MOST_WINDOW_SECONDS`).

## Money

| Kind | Held when queued | Charged | Failed | Cancelled |
|---|---|---|---|---|
| `clips`, `faceless` | estimate / price by length | per clip as it arrives, cost x margin, never above the hold | delivered clips only | delivered clips only |
| `edit_full` | 120 credits per 10 min | whole hold with the video; cut short: that length's price, not below speech cost | nothing without a video | nothing without a video |
| `edit` (export) | render price | cost x margin, within the hold | delivered clip only | delivered clip only |
| `ai_edit`, `broll`, `hooks`, `faceless_script` | price of the step | cost x margin, within the hold | charged if the model was paid and it was not our fault | nothing |

- The rest of a hold is released in the same transaction that ends the job; ledger keys make each part happen once.
- A start retried by admission keeps the one hold. A repeated event is ignored. A job asked again is a new job with a new hold.
- A refund or dispute that leaves credits owed cancels queued jobs; running ones can take no more than their holds.
- Caps: global (`DAILY_COST_CAP_USD`) and per account at queueing and again at admission, over every kind, probes in the global one.
  Posting costs no credits. Unpaid cancels and failures are limited by count and by dollars.
- Emails: ready mails go only to the job owner's confirmed address, 20 a day each, and stop at 80% of the day's total. They carry no text
  of the person's or the video's. The unsubscribe link is an HMAC of the account id and changes only that setting.

## Logs and secrets

Request lines hold the route pattern only, Cloudflare's invocation logs are off, errors pass through `scrub` (which knows the posting,
front and admin secrets), and the social callback's `code` and `state` are not written. Nothing found.

## Routes

`user` = signed-in session, everything read or written is filtered by its id. Every non-GET under `/api` also needs our origin and, with a
body, JSON. With `FRONT_SECRET` set, everything under `/api` is 404 without the front's header; `/internal` and `/__test` are outside that.
Limits are per account unless said otherwise.

| Route | Auth | Flag | Limit |
|---|---|---|---|
| `GET /api/health` | none (detail: admin secret) | | |
| `POST /internal/admin/:action` | admin secret | | 10 wrong per address / 15 min |
| `GET /api/admin/metrics` | admin secret | | same |
| `GET /api/admin/overview` | admin session | `ADMIN_EMAILS` | |
| `POST /api/admin/lookup`, `/grant`, `/unpaid` | admin session under 15 min old | `ADMIN_EMAILS` | grants 20,000 credits a day |
| `POST /api/auth/signup` | invite, Turnstile | `SIGNUPS` | 5 per address / h |
| `POST /api/auth/verify`, `/reset` | emailed token | | 10 per address / 10 min |
| `POST /api/auth/signin` | password | | per address and per email |
| `POST /api/auth/signout` | cookie | | |
| `POST /api/auth/forgot` | Turnstile | | per address and per email |
| `GET /api/me`, `PATCH /api/me` | user | | |
| `DELETE /api/me` | user, password or a session under 10 min old | | password tries |
| `POST /api/me/export` | user | | 5 / h |
| `POST /api/unsubscribe` | signed token | | 20 per address / 10 min |
| `GET /api/credits` | user | | |
| `POST /api/payments/checkout` | user | `PAYMENTS_ENABLED` + keys | 10 / h |
| `POST /internal/payments/dodo` | webhook signature | webhook secrets set | refused and failed ones |
| `POST /api/uploads` | user | | uploads a day |
| `GET /api/uploads/:id`, `POST .../complete`, `DELETE /api/uploads/:id` | user | | |
| `POST /api/jobs/estimate` | user | `edit_full`: `EDITOR_ENABLED` | probe limits |
| `POST /api/jobs` | user | `edit_full`: `EDITOR_ENABLED`; motion: `MOTION_ENABLED` | 20 / h, 50 / day, probe limits |
| `GET /api/jobs`, `GET /api/jobs/:id`, `DELETE /api/jobs/:id` | user | | |
| `GET /api/faceless`, `GET /api/faceless/scripts/:jobId` | user | `FACELESS_ENABLED` | |
| `POST /api/faceless/scripts`, `/videos` | user | `FACELESS_ENABLED` | hour and day |
| `POST /api/edits`, `GET /api/edits/:id`, `.../media`, `PATCH`, `DELETE`, `.../undo`, `.../redo` | user | `EDITOR_ENABLED` | new, media, write |
| `POST /api/edits/:id/render` | user | `EDITOR_ENABLED`, `EDIT_RENDERS` | hour and day |
| `POST /api/edits/:id/logo` | user | `EDITOR_ENABLED` | write |
| `POST /api/edits/:id/inserts` | user | `EDITOR_ENABLED`, `BROLL_ENABLED` | write |
| `POST /api/edits/:id/hooks` | user | `EDITOR_ENABLED`, `HOOKS_ENABLED` | hour and day |
| `GET /api/edits/:id/hooks`, `GET`/`DELETE .../hooks/:jobId`, `GET .../thumbs`, `.../thumbs/:k` | user | `EDITOR_ENABLED`, `HOOKS_ENABLED` | frames 600 / h |
| `POST /api/edits/:id/broll`, `GET`/`DELETE .../broll/:jobId`, `POST .../accept` | user | `EDITOR_ENABLED`, `BROLL_ENABLED` | find: hour and day |
| `GET /api/broll/search`, `/preview/:source/:id`, `GET`/`POST /api/broll/clips`, `DELETE .../:asset`, `POST /api/broll/upload`, `.../complete` | user | `EDITOR_ENABLED`, `BROLL_ENABLED` | search, preview, add, upload |
| `GET /api/brand`, `PATCH`, `POST /api/brand/logo`, `.../complete`, `DELETE` | user | `EDITOR_ENABLED` | write, logos a day |
| `GET`/`POST /api/templates`, `PATCH`/`DELETE /api/templates/:id` | user | `EDITOR_ENABLED` | write |
| `POST /api/edits/:id/ai` | user | `EDITOR_ENABLED`, `AI_EDIT_ENABLED` | hour and day |
| `GET`/`DELETE /api/edits/:id/ai/:jobId` | user | `EDITOR_ENABLED` (reads and discards only) | |
| `GET /api/social`, `DELETE /api/social/accounts/:id` | user | none, on purpose | |
| `POST /api/social/:platform/connect` | user | the platform's `*_POST_ENABLED` + keys | 20 / h |
| `GET /api/social/:platform/callback` | cookie and a one-use `state` of that account | same | by `connect` |
| `GET /api/social/accounts/:id/options` | user | same | TikTok 60 / h |
| `GET /api/posts`, `DELETE /api/posts/:id` | user | none, on purpose | |
| `POST /api/posts`, `.../:id/retry` | user | the platform's flag | 60 / h |
| `POST /api/posts/:id/answer` | user | "not posted": the platform's flag | 60 / h for "not posted" |
| `POST /internal/jobs/:id/events` | HMAC, job id and time signed | | |
| `GET /__test/outbox`, `POST /__test/credits` | none | `TEST_HOOKS`, localhost only | |
