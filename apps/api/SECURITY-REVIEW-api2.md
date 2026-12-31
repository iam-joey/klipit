# Security review: API follow-ups (branch p1-api2), 2027-01-01

Reviewed: `git diff main...p1-api2` at dae8f07: `apps/api` (probe, shared-cache hint, emails, admin metrics, tests) and
`docs/phase1-plan.md`. Engine code in that diff comes only from the merge of lane 1 (see B1). Read beside it, not reviewed:
lane 2's cache code and the deploy templates (`p1-ops`).
Attack tests: `test/review/api2.test.ts`; the three named L1 to L3 fail until fixed. Before adding them: 94 tests and
`npm run check` passed. Nothing was sent to a real service.

**Merge gate: not passed.** No critical, high or medium in the new API code; 3 low. The branch also carries lane 1
without its fix.

## Before merging

- **B1. The branch contains lane 1 at 53e9412 (merge 1222d74), whose M1 is open** (the per-job spend ceiling,
  `p1-ai/SECURITY-REVIEW-lane1.md`). `main` does not have lane 1, so merging this branch would put it there. Fix: merge
  lane 1 after its gate passes, then this branch on top.

## Low

- **L1. The admin address list does nothing.** `src/admin.ts:12-13`. `p1-ops/deploy/cloudflare/env.example` asks for
  `ADMIN_ALLOWED_IPS` ("addresses that may use the admin tool") and `wrangler.api.toml:37` passes it to the Worker, which
  never reads it. Whoever has the secret gets the metrics from anywhere although the list says otherwise. Fix before go-live:
  when the list is not empty, answer 404 to any other `cf-connecting-ip` (or remove the setting from the deploy files).
- **L2. The pause switch does not stop probes.** `src/jobs.ts:79` (`readRequest`), `:113` (`estimate`); only `createJob`
  looks at `ADMISSION_PAUSED` (`:154`). With the switch on, `POST /api/jobs/estimate` still makes the engine run yt-dlp
  against YouTube. Fix: refuse in `estimate` too, or before `probeVideo`, when paused.
- **L3. No limit and no log for wrong admin secrets.** `src/admin.ts:12-13`. A random 32-character secret cannot be
  guessed, but the code accepts any 32 characters, and nobody would see the trying. Fix: when a Bearer is sent and is wrong,
  log it and count it per address (`addressKey`); over the limit, answer 404 even to the right one from that address.

## Checked and found right

- **Link to probe, SSRF:** https, three YouTube hosts and `youtu.be`, no user or port; the link is rebuilt from the
  11-character id, so the engine gets only `https://www.youtube.com/watch?v=<id>`. Refused requests never reach the engine.
- **Probe answer:** 25 s limit, at most 64 KiB, status and length checked, title cleaned and cut, the engine's words never
  shown (only its code picks ours). Every failure ends with no job and no hold.
- **Money:** a link's length no longer comes from the browser; hold and `maxSeconds` follow the probed length. The two
  changes in the earlier review tests only make the fake probe say what the browser used to say; they test the same thing.
- **Shared-cache hint:** `videoId` is taken from the rebuilt link; lane 2 drops the field and reads the id from the URL.
  The `probes` table holds public facts and no user.
- **Emails:** no user text in subject, body or links; links are `APP_URL` only, tokens after `#`; HTML escaped; sent as
  JSON, so no header injection. Nothing is loaded from outside. The deletion mail goes to the confirmed address.
- **Admin metrics:** fails closed when the secret is unset or short, same 404 as an unknown path, compared by hash in
  constant time, counts and money only, no cookie involved, not callable from another site's page.
- **Plan:** the endpoints, limits and defaults in `docs/phase1-plan.md` match the code read.

## Notes (no change needed for this merge)

- **I1. The engine has no `probe` yet, and `p1-ops` sets no `MODAL_PROBE_URL`** (`wrangler.api.toml`, `lib/config.mjs:105`
  checks only the start URL). Merged as they are, every YouTube link answers 503 (it fails closed). Whoever builds `probe`:
  compare the token in constant time, check the link again (`youtube_id`), `--` before the URL, no cookies, no secrets in
  yt-dlp's environment, cap the body and the containers, download nothing. The deploy side should require https.
- **I2.** A cached probe answer costs no rate-limit count and comes back faster, so a person can learn that somebody priced
  a certain video in the last hour (and, from a lower charge, that somebody processed it). Low value to an attacker; to
  close the first, count before looking in the cache.
- **I3.** Probe limits are per person only (30 an hour, 100 a day) and probes are not in the daily cost cap. Fine while
  sign-up is by invite; before opening it, add a total limit.
