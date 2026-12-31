# Security review: apps/web Cloud website (lane 4), 2026-12-31

Reviewed: `git diff main...p1-web` at c3ed4bc against `docs/phase1-plan.md` and lane 5's `phase1-requirements.md`.
Attack tests: `src/review/security.test.tsx` (`npx vitest run src/review`); they state what must hold, so they fail until
fixed. Line numbers are those of c3ed4bc. Playwright was not run.

**Merge gate: not passed until M1 and M2 are fixed.** No critical or high. 2 medium, 7 low. Existing tests pass (663;
one unrelated Studio test failed once in a loaded run and passed in the next), type check passes, the 9 review tests fail.

## Medium

### M1. Sentry is told the file name and account id of every upload
- Where: `src/cloud/scrub.ts:2`, `src/cloud/monitoring.ts:6-8,19-22`.
- What happens: the SDK records every XMLHttpRequest, and each upload part goes to
  `.../u/<userId>/uploads/<uploadId>/<file name>?X-Amz-...`. `cleanAddress` cuts the query (so no signature) but keeps the
  path. Any later error sends those breadcrumbs to Sentry: names of unreleased videos, a stable user id.
- Requirement: W8, L1.
- Fix: in `beforeBreadcrumb`, keep only the origin for any address that is not the website's own (or return `null` for
  `xhr` breadcrumbs); same in `cleanAddress`.
- Test "M1".

### M2. Upload links and file names stay in the browser after sign out and account deletion
- Where: `src/bridge/cloudUpload.ts:96-98,115-123,218` (`saved` holds `parts[].url`; the key holds user id and file name);
  `src/cloud/useSignOut.ts`, `src/cloud/Account.tsx:23-29` clear neither.
- Attack: on a shared or borrowed computer, or with any script on the origin, the next person reads the previous person's
  file names and, for an hour, presigned PUT links that write into that person's unfinished upload (replacing parts of
  the video before it is completed). After "delete my account" it is all still there.
- Requirement: I6 ("never store or log them"), DEL1.
- Fix: store only `uploadId`, `partSize` and the finished ETags, and ask `GET /api/uploads/:id` for links on resume; make
  the storage key a hash of name, size and date; on sign out and deletion remove every `clipkit.upload.*`.
- Test "M2" (three).

## Low

- **L1** `src/cloud/Account.tsx:21,66-78`: the password typed into "Delete account" is still there when the box is closed
  and opened again; the next person at the screen only has to press Delete. Clear `typed` on close. Test "L1".
- **L2** `src/cloud/Reset.tsx:20-21`: `end()` only changes the screen. Using a reset link for account A in a browser signed
  in as B shows "signed out" while B's cookie still works; a reload is B again. Call `api.signout()` after the reset.
  Test "L2".
- **L3** `src/cloud/CloudApp.tsx:36-41,50`: `from` is used unchecked. `https://<site>//evil.example` then sign in: the
  router refuses the outside address (so **no open redirect**) by throwing, and the person gets "Something went wrong".
  Accept `from` only if it starts with one `/` and no second slash or backslash. Test "L3".
- **L4** `src/bridge/cloudApi.ts:126`: `webAddress` means to refuse protocol-relative addresses but takes `/\host`, which
  browsers read as `//host`. Matters only if the API's answer is hostile. Refuse `^/[\\/]`; better, require `https:`
  outside development. Test "L4".
- **L5** `src/bridge/cloudUpload.ts:197-201`: Cancel while the upload is being created leaves it on the server, counting
  against the unfinished-upload quota for a day. Abort it before throwing. Test "L5".
- **L6** `vite.config.ts:20`, `src/cloud/Turnstile.tsx:48,66`: a production build without `VITE_TURNSTILE_SITEKEY` sends the
  dummy token, and without `VITE_FILES_ORIGIN` the CSP allows any R2 account (an attacker's too). Make `build:cloud` fail
  without both (W4). No test.
- **L7** `npm audit`: one high advisory in `ws`, a development dependency (through jsdom); nothing in shipped code
  (`npm audit --omit=dev` is clean). Run `npm audit fix`.

## Notes (no change needed for the merge)

- `src/cloud/Verify.tsx` confirms the address as soon as the page opens. With lane 3's finding M3 (someone else's sign-up
  sets the password) a mail scanner or one click confirms the attacker's account. The fix there needs this page to ask
  for the password.
- `createJob` has no idempotency key: after a 30 s timeout, pressing again can make and charge a second job.
- The emailed token is still in the query (lane 3's L5); the site already accepts `#token=`.
- `main.tsx` starts Sentry and PostHog before the token is taken out of the address. Today nothing is captured in between;
  taking it out first, in `main.tsx`, would keep it that way.

## Checked and found sound

No `dangerouslySetInnerHTML`, `innerHTML` or `eval`; API and model text is rendered as text; `javascript:` addresses are
dropped. Session only in the HttpOnly cookie, nothing about it in storage. Sign out ends the server session first and says
so if it fails; screens are keyed by account. Resume is keyed by user id and the API scopes upload ids. Delete needs the
password and a confirmation. Errors show the API's words. PostHog: five named events, no autocapture, recording or
page views, addresses cleaned in what is sent (checked with the real SDK: the reset and verify pages send and store no
token). Sentry: no user info, cookies, headers, bodies or query strings; no DOM or console breadcrumbs. The mock is not in
a production build (built and searched); no source maps; `posthog-js` and `@sentry/react` are pinned by the lockfile and
load no outside scripts as configured.

## Re-check of ebee6fe (2026-12-31)

**Merge gate: passed.** M1, M2 and the seven lows are fixed, checked in the code. The review tests are unchanged and pass;
674 tests pass with `--testTimeout 60000` on a loaded machine, type check passes, `npm audit` finds nothing. Playwright was
not run, and nothing here was run against real Cloudflare, Sentry or PostHog.

| Finding | State | How |
|---|---|---|
| M1 | fixed | `cleanAddress` cuts another host to its origin and hides upload and job ids; the SDK (11.30) puts addresses only in the `url`, `from`, `to` and `Referer` fields that are cleaned |
| M2 | fixed | only the upload id, part size and ETags are kept, under a SHA-256; sign out, deletion and reset remove them; an upload begun before a sign out writes nothing more |
| L1 | fixed | closing the box clears the password |
| L2 | fixed | the reset page ends this browser's session, and reads the session again if that fails |
| L3 | fixed | `from` must start with a single `/` |
| L4 | fixed | read as a browser reads it; `https`, or `http` on this machine only |
| L5 | fixed | an upload cancelled while being created is aborted |
| L6 | fixed | `build:cloud` fails without the Turnstile key and one storage origin (tried); the policy no longer has a wildcard; `CLIPKIT_TEST_BUILD=1` skips this and must not be set where the site is deployed |
| L7 | fixed | `ws` 8.23.4 |

New code, looked at for new holes:

- Verify page: the token leaves the address at once and goes only in the POST body; the password stays in the page's state,
  is not stored, and is not in anything Sentry or PostHog send (no bodies, no autocapture or recording). Opening the link
  confirms nothing by itself.
- Unconfirmed sign-in to reset link: the hint follows every refused sign-in alike, so it tells nothing about an address. The
  address is passed in the router's state, not in the URL.
- Resume with fresh links, and `complete` for an already finished upload: match `apps/api` at 42e175f (409, then the same
  answer again). Presigned links there are path-style, so the single storage origin in the policy covers them.

No new findings. Wording only: the sign-in page says "Confirm your email first" after any wrong password, also to someone
whose account is confirmed.
