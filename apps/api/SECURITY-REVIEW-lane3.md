# Security review: apps/api (lane 3), 2026-12-31

Reviewed: `git diff main...p1-api` at 48e1d6c against `docs/phase1-plan.md` and lane 5's `phase1-requirements.md`.
Attack tests are in `test/review/` (`npx vitest run test/review`). They state what must hold, so they fail until fixed.
Line numbers are those of 48e1d6c. Nothing here was run against real Cloudflare.

**Merge gate: not passed.** 1 critical, 2 high, 5 medium, 10 low. Existing tests (45) and type check pass; the 16 review
tests fail.

## Critical

### C1. Cancel after the clips arrive and pay nothing
- Where: `src/lifecycle.ts:35`, `wrangler.toml` (`CHARGE_DELIVERED_ON_FAILURE` is not set).
- Attack: make a job, poll `GET /api/jobs/:id`, download every clip as it appears, `DELETE` the job before `done`. The
  whole hold is released. Repeat for ever with the 100 welcome credits. Our AI, speech and machine cost is paid by us,
  until the 25 USD daily cap stops the product for everyone. Hiding the clips afterwards does not help: the links were
  already given out.
- Requirement: X3, M5 (P0).
- Fix: charge delivered jobs by default (remove the flag, or set it to `"1"` in `[vars]`). It is only worth anything
  together with H1, because the charge is capped at a hold the browser chooses. Lane 2 must report `usage` on each step,
  not only with `done`, or a late cancel still costs nothing. If the founder wants "failed = free" from the plan, keep
  that for engine failures only, never for a cancel.
- Test: `money.test.ts` "C1".

## High

### H1. The engine is allowed more video than the job's hold pays for
- Where: `src/admission.ts:45-51`, `src/jobs.ts:72-74`.
- Attack: send `source.durationSeconds: 1`. The hold is 6 credits, but `maxSeconds` is computed from the hold **plus the
  whole free balance**. Two running jobs each get that: about 193 credits of processing on a balance of 100. `done` is
  charged at most what is left (a "shortfall" we pay). With C1 fixed, a cancel is still capped at the 6 credit hold.
  The multiplier is `MAX_RUNNING_PER_USER`.
- Requirement: X6, M8, M2.
- Fix: `maxSeconds = paidSeconds(env, job.estimate_credits)`; or, in the same statement batch that admits the job, raise
  the hold to what `maxSeconds` costs, so two jobs cannot count the same credits (release must then free every hold row).
  The website must send the real length, or a long upload will end with `too_long_for_credits`.
- Test: `money.test.ts` both "H1".

### H2. Create, cancel, repeat: spend that nothing sees or stops
- Where: `src/events.ts:96` (usage of an ended job is thrown away), `src/jobs.ts:118` and `:309` (no rate limit on
  creating; cancel frees the slot at once).
- Attack: create a job, cancel it while the engine is in transcript or pick, repeat. The engine learns of the cancel only
  from the answer to its next event, so fetch and speech run anyway. That usage is never stored, so
  `DAILY_COST_CAP_USD` does not count it; the job no longer counts as running, so fair share and
  `MAX_RUNNING_PER_USER` / global do not either; no credits are charged. One account can start unlimited Modal jobs.
- Requirement: M6, U5.
- Fix: record `usage` of events for cancelled and failed jobs (insert into `job_events`, still answer `cancel: true`,
  change nothing else); limit job creations per user (for example 20 an hour, 50 a day) with `attempt()`; consider
  counting a cancelled job as running until its next event or a timeout; lane 2: a cancel call to Modal.
- Test: `money.test.ts` both "H2".

## Medium

### M1. IPv6 makes every per-address limit meaningless
- Where: `src/http.ts:98` (`clientIp`), used by signup, signin, forgot, verify, reset.
- Attack: one host has a whole /64 (2^64 addresses) and takes a new one per request: unlimited password spraying, invite
  code guessing, sign-up floods, and CPU cost from scrypt.
- Fix: for limit keys, cut an IPv6 address to its /64 (parse it; `::` forms must give the same key).
- Test: `auth.test.ts` "M1".

### M2. Sign-up then sign-in tells whether an address has an account
- Where: `src/accounts.ts:103-110` and `:178-185`.
- Attack: sign up `victim@x` with password P, then sign in with P. `403 not_verified` means the address was free;
  `401` means it has an account. Two requests (in invite mode it also burns one invite use).
- Requirement: A7 (P0, at the latest before sign-up opens).
- Fix: for an unconfirmed account answer sign-in exactly like a wrong password (still send the link in `waitUntil`), and
  have the website say "if you just signed up, confirm your email first"; or keep the sign-up password only on the token
  until it is confirmed.
- Test: `auth.test.ts` "M2".

### M3. Someone else's sign-up can set the password the owner confirms
- Where: `src/accounts.ts:56-61`, `:115-120`, `:141-145`.
- Attack: (a) the owner signs up; the attacker signs up with the same address; the owner's link stops working and the
  newest mail carries the attacker's password. The owner clicks it and the attacker can sign in. (b) The attacker signs up
  first with a stranger's address; if the stranger clicks, the attacker owns a confirmed account in their name.
- Requirement: A14 (P1).
- Fix: `verify` takes `{token, password}` and confirms only when the password matches the one on the token (contract
  change with lane 4); or confirming leads to choosing a password. A second sign-up must not carry its password over.
- Test: `auth.test.ts` both "M3". With the first fix they still pass (the attacker's click-through gives no session).

### M4. A request body of any size is read into memory before it is refused, without a session or a signature
- Where: `src/http.ts:84-86`, `src/events.ts:74-77`.
- Attack: `POST /api/auth/signin` or `/internal/jobs/x/events` with a chunked 100 MB body and no `Content-Length`. The
  whole body is buffered (more than twice that as a JS string), past the isolate's 128 MB: other people's requests in that
  isolate fail. Sign-in reads the body before its rate limit.
- Fix: one helper that reads `request.body` chunk by chunk, cancels above 64 KiB and answers 413; use it in both places.
  For events, check the signature over those bytes (that also meets H1 "raw bytes": `text()` drops a BOM and rewrites bad
  UTF-8 before the HMAC).
- Test: `auth.test.ts` both "M4".

### M5. No Turnstile on sign-in after failures
- Where: `src/accounts.ts:158-189`.
- Attack: password guessing and credential stuffing by script: 10 tries per address per 15 minutes, with no proof of a
  person, across many accounts and (with M1) many client addresses.
- Requirement: A11 (P0).
- Fix: after 3 counted failures for the email, require `turnstile` (answer `turnstile_failed`); lane 4 shows the widget.
- Test: `auth.test.ts` "M5".

## Low

- **L1** `src/accounts.ts:21`: `cleanEmail` takes mail-header syntax such as `x<victim@example.com>`. If the mail provider
  reads it as a display name (not checked against Resend), one mailbox gets any number of accounts, welcome credits and
  verification mails. Fix: allow only `[a-z0-9.!#$%&'*+/=?^_`{|}~-]` before the `@` and `[a-z0-9.-]` after it. Test "L1".
- **L2** `src/uploads.ts:78`, `src/jobs.ts:64,72`: `type: "constructor"` or a number given as
  `{"toString":1,"valueOf":1}` answers 500. Fix: `Object.hasOwn(TYPES, type)`; accept only `typeof === "number"`. Test "L2".
- **L3** `src/deletion.ts:24`: deleting an account deletes its `job_events`, so its spend leaves the 24 hour cost cap. Fix:
  keep cost and time (no personal data) or keep the rows. Test "L3".
- **L4** `src/accounts.ts:172-188`: a sign-in with the old password that is being checked while a reset commits gets a
  session that survives the reset. Fix: insert the session only `WHERE` the user's `password_hash` is still the one
  checked. (Read from the code; no test, the timing is not deterministic.)
- **L5** `src/accounts.ts:56`: tokens are in the query string, so they reach the website host's logs. Use `#token=`
  (the website's `useLinkToken` already reads it). Requirement A10.
- **L6** `src/credits.ts:43`: without `SIGNUP_HASH_SECRET` it silently uses plain SHA-256 of the email, which is kept after
  deletion and is easy to reverse; setting the secret later re-grants everybody. Fix: fail closed (S2).
- **L7** `src/env.ts`: nothing stops production from running with a Turnstile test secret (passes everyone, hostname
  unchecked, `turnstile.ts:24`), `MAIL_MODE=log` (tokens in logs) or an `http://` `APP_URL`. Refuse these when the request
  host is not local.
- **L8** `src/uploads.ts`: only unfinished uploads have a byte quota; 20 finished uploads a day of 5 GiB each are kept for
  7 days (about 700 GiB per account). Add a total stored-bytes quota.
- **L9** `src/admission.ts:29-42`: a disabled user's queued jobs are still started. Add `users.disabled = 0` to the claim.
- **L10** `src/credits.ts:31`: `/api/credits` history returns `cost_usd`, showing users our cost and margin. Drop it.

## Smaller notes (no action needed for the merge)

Invite codes are checked before Turnstile (`accounts.ts:90-92`): use long random codes, not `friend-1`. A `verify` token
can be replayed for 24 h (harmless, returns the email). The `dummy` hash promise is shared between requests
(`accounts.ts:156`): a constant precomputed hash is safer in Workers. One failing R2 call in `maintain` skips the rest of
that run.

## Checked and found sound

Every user query is scoped to the session's user (uploads, jobs, clips, credits): no IDOR found; SQL is bound; R2 keys are
server-built and a hostile file name cannot leave its folder; part links sign `Content-Length` (R2's enforcement of it can
only be checked on a real account); the ledger trigger, unique keys and single-batch ending prevent a negative balance and
a double charge or release; events need the HMAC, the matching `jobId` and a fresh `ts`, and repeats do nothing; YouTube
links are rebuilt from the id; session and email tokens are 256 bit and stored hashed; cookie flags, Origin and JSON
content-type checks, and CORS are right; no secrets in code; logs carry no addresses or tokens; test hooks need both the
variable and a local host. Password hashing matches A1; its CPU time on a deployed Worker is not verified.

## Lane 3's answer (after 49ab0df)

All 18 findings are fixed; the review tests are unchanged and pass. No test was thought wrong. Choices to check:

- C1: every delivered clip is charged as it arrives (coordinator's decision); the switch is gone.
- H1: `maxSeconds` is what the job's own hold pays for. A video of unknown length holds up to the longest video's price, so
  a small balance runs one such job at a time.
- H2: late usage of an ended or deleted job is recorded; 20 jobs an hour and 50 a day; a cancelled job keeps its machine
  slot until the engine's next event, at most 15 minutes.
- M2/M3: `verify` needs the sign-up password (lane 4: add the field). An unconfirmed sign-in answers 401, so
  `not_verified` is no longer sent. Lane 5's suite must send `password` to `verify` (three calls); with that it passes.

