# Security review: the editor over the real API (p2-wire)

Reviewed `git diff main...p2-wire` at c0cffb0 (2a7defc, c0cffb0 and the two merges). 2027-01-01.

**Verdict: gate passed.** No critical, high or medium; 2 low. Failing tests: `apps/api/test/review/wire.test.ts` (L2),
`apps/web/src/cloud/wire.review.test.ts` (L1).

Without them: API 282/282, web 732/732, both type checks, editdoc 27/27, deploy config 12/12, security suite passes on
`wrangler dev`.

## Low

### L1. Error reports now carry edit ids
`apps/web/src/cloud/scrub.ts` cuts ids out of `/jobs/` and `/uploads/` only. The real adapter calls `/api/edits/:id...`,
and Sentry records each request's address. Main's f9f2f1f already cuts `/edit/...`, not `/api/edits/`.
**Fix:** add `edits` to `(jobs|uploads)`.

### L2. "Start over" on an old page throws a newer version away
`apps/api/src/edits.ts` `deleteEdit`, `apps/web/src/cloud/editor/httpEdits.ts` `reset`. Every other change names the rev it
was made on; this one does not, so a tab left open deletes the document and its history, changes made elsewhere since
included, with no conflict prompt. Same person only. **Fix:** send `If-Match` and answer 409 `stale_edit`.

## Held

- Preview: signed in, own edit, own job, files not purged, else 401 or 404; the two keys are built from the session's user
  and the stored job and clip, nothing from the request. A GET link for that one object, 30 to 60 minutes, rate limited
  (600 an hour); the answer is `no-store`. The words file is held to its shape and size.
- The link is kept in memory only: nothing of it goes to `localStorage`, PostHog or Sentry (the `<video>` loads it, which
  makes no breadcrumb; other hosts are cut to the host anyway).
- `EDITOR_ENABLED`: every edit route checks it on the server, after sign-in (503 `not_yet`; a stranger 401); `editable` on
  a job follows it; default `false` in both wrangler files and the deploy settings.
- Conflicts: the server refuses a stale rev; the page shows the newer version and asks before making a change again, from
  the newer document. Changes made offline are sent only if the rev has not moved.
- Database alert: sizes only, once a day for each level.

## Merging

Main (223b4c5) conflicts in `apps/web/src/cloud/editor/EditorPage.tsx`: the cut and delete fix and this branch's conflict
handling both rewrite `change` and the buttons. Keep both, and run the editor tests and smoke test on the result.

## Notes (not findings)

- The preview's words are passed on whatever their times; "30 s either side" is left to the engine (not built). The
  file is the person's own video's.
- The preview link does not pin `response-content-type` or cache headers: the stored object's are served.
- `DATABASE_LIMIT_BYTES` is not in `deploy/cloudflare/wrangler.api.toml`, so on D1's free plan (500 MB) the alert would
  never fire.
- Held changes are dropped if the retry meets a server error or the edit was started over elsewhere, and the header then
  reads "Saved".
