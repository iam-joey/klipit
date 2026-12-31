# Security review: privacy and terms pages, data export, analytics consent (p1-legal)

Reviewed: `git diff main...p1-legal` at 2247ae1, 2027-01-01, with the policy's claims checked against `main` (d0ab7ea),
and against `p1-engine` for what is only there. Failing tests: `apps/api/test/review/legal.test.ts` and
`apps/web/src/cloud/legal.review.test.tsx` (they state what must hold and fail until fixed).

**Gate: not passed (2 medium).** No critical or high. The export and the deletion fix are sound.

## Medium

### M1. A browser's "do not track" signal is overridden, and the page then says analytics is off
`apps/web/src/cloud/analytics.ts` (`chooseAnalytics`, `load`), `Privacy.tsx` (cookies section). Tests `M1: ...`.

With Global Privacy Control or Do Not Track on, `/privacy` shows "Analytics is not allowed" and an "Allow analytics"
button. Pressing it calls `load()`, which does not look at the signal, so PostHog starts and sends. `analyticsChoice()`
still answers "no", so the page goes on saying "not allowed" and offers no way to turn it off. The policy says the signal
is taken as a refusal. The existing test passes only because it chooses before analytics is started.

Fix: `load()` returns when the signal is on; with the signal, the page says the browser keeps analytics off and shows no
button.

### M2. The policy says two things the code does not do
- **Sentry, website** (`monitoring.ts`): "with email addresses, links, tokens and video names taken out". `beforeSend`
  cleans only address fields. The error's message goes as it is. The server side does scrub. Fix: pass
  `exception.values[].value` and `message` through a scrubber like `apps/api/src/scrub.ts`.
- **Model providers** (`Privacy.tsx`, "Who else handles it"): "receive the transcript and some still pictures". The
  engine also sends the video's title, channel name and chapter titles (`picks/prompts.rs`), and **an upload's title is
  its file name**. Speech services also get names picked from a YouTube video's title and description
  (`speech/keyterms.rs`). Fix: say so.

## Low

### L1. Email addresses in staff notes are logged and survive deletion
`apps/api/src/adminActions.ts`: the reason of `grant` and `refund` goes into the ledger (which cannot be changed), an
invite's `note` is never removed, and `disable` logs its reason as typed (line 169). The policy says our logs record no
email addresses and that what stays after deletion is without yours. Fix: put reason and note through `scrub` as they
come in. Tests `L1: ...`.

### L2. "No" in one tab does not stop the others
`analytics.ts`. A tab that already loaded PostHog keeps its own `chosen = "yes"` and sends on. Fix: listen for the
`storage` event of `clipkit.analytics`. Test `L2: ...`.

## Claims in the legal text that are false or incomplete

| Claim | What the code does |
|---|---|
| The signal is treated as a refusal of analytics | M1 |
| Website error reports have addresses and video names taken out | M2 |
| Model providers receive transcript and pictures | also title (file name), channel, chapters (M2) |
| Our logs record no email addresses | a disable reason is logged as typed (L1) |
| What stays after deletion is without your email address | staff notes keep what was typed (L1) |
| Shared cache: "a public YouTube video", "sound and transcript" (Privacy and Terms) | `main` has no cache. In `p1-engine` (`cache.rs`) it keeps any video that can be fetched, **unlisted ones too**, and also its title, description and speaker data. Restrict it to public videos or reword |
| Staff can see account, job list and credit history | true but not all: whoever runs the service can also open the stored videos, transcripts and clips |

Found true: the retention periods (7 days, 1 day, 30 days, 1 year, 24 h, 30 min, unconfirmed accounts, backups), the one
cookie, hashed passwords and hashed limit keys, PostHog's events (no address, link or file name), and Deepgram opt-out and
OpenRouter zero-retention, which `main`'s engine sends by default (those two "to confirm" notes can go once merged; Groq's
setting stays a manual step). Not checkable here: what Modal, Resend, Cloudflare and Sentry keep.

## Notes

- Sentry loads before any answer, by design: error reports rest on legitimate interest, keep nothing in the browser, and
  the policy says so. Only PostHog waits for consent, and it loads nothing before "yes".
- Events captured just before "no" are still sent a few seconds later; PostHog's `window_id` stays in session storage.
- Acceptance of the terms is not recorded (which version, when). Nothing stops a build with `[COMPANY ...]` placeholders.
- The export shows staff's credit notes to the person, as the policy says: staff should not write about others there.

## Checked and found sound

- **Export:** every query and the file listing go by the session's own user id (`u/<id>/`). Admin routes make no session,
  so no impersonation; a disabled or deleted account has none (401). POST only, origin checked (403), 5 an hour per
  account, counted before any query. No password, session or link hash, ledger key, cost or presigned link. Sent as an
  attachment with `no-store` and `nosniff`.
- **Deletion:** every table holding the person's rows is emptied, now with `probe_failures`; files under `u/<id>/` and
  unfinished uploads go, with a day of sweeps. Cost, alert and check tables hold no address; `cache/` holds nothing of who
  asked. A job running at deletion is told 404 and stops.

## Runs

API tests 185/185 and `npm run check`; web tests 692/692 (one failed once in a first full run and passed on the next) and
`npm run check`; `tools/security-tests` against `wrangler dev`: 60 pass, 1 expected skip. New tests: 3 API and 5 web
fail, as intended. `node_modules` cloned from the main checkout (same lock files). Merging into `main` has no conflict.

## Re-check of 202aa62 (2027-01-01)

**Verdict: gate passed.** No critical, high or medium finding open.

| Finding | Now |
|---|---|
| M1 browser signal overridden | Fixed: `load` and `chooseAnalytics` obey the signal; /privacy says it stays off, with no button. |
| M2 web Sentry and policy claims | Fixed: messages, breadcrumbs and exception values are scrubbed; the policy names what speech and AI services get. Upload keys are `video.<ext>`, so no file name reaches the engine. |
| L1 staff notes | Fixed: scrubbed on the way in and in the disable log; removed at account deletion (credit history and personal invite). |
| L2 other tabs | Fixed: a `storage` event stops or starts analytics. |
| Cache and staff-access claims | Fixed in the text. |

**Upload keys (`.../video.<ext>`)**: `crates/step` (key check, probe, fetch) and `deploy/modal` depend only on the
`u/<user>/uploads/<id>/` shape. The job list and export keep the person's file name (from `uploads.name`); the engine
titles an upload "video".

**Migration 0006**: tried on SQLite. Every column of `credit_ledger` is still locked against `UPDATE` (also `rowid`,
`UPDATE OR REPLACE` and upsert); the one change allowed is removing `$.reason`, whole and nothing else.

**Test merge with main 4b08454** (aborted afterwards): no conflict; API 188/188 and `npm run check`; web 697/697 and
check; `cargo test -p clipkit-step` 38/38; `deploy/modal` tests 49 run, 4 skipped, OK; `tools/security-tests` 60 pass,
1 expected skip.

Left open, both low, neither blocking:

- **L3 (new, from the merge).** `deploy/cloudflare/RESTORE.md`, step A5: deleting accounts again after a restore does not
  take their staff notes out again, though the policy says they are removed. Fix: add the two `UPDATE` statements of
  `apps/api/src/deletion.ts` (ledger `reason`, personal invite `note`) before the `DELETE FROM users`. Path B's repeated
  deletions should go through the product's own deletion.
- **L4 (older than this branch).** The database never refused `DELETE FROM credit_ledger` or `INSERT OR REPLACE` on it
  (only `UPDATE`). No code does either. A `BEFORE DELETE` trigger would close the first; `RESTORE.md` would be unaffected.
