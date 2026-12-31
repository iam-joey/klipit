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

## Re-check of b6dd9da to 2cd50ae (2027-01-01)

Reviewed: `git diff 37eea15..2cd50ae`. API: 110 tests and `npm run check` pass. Web: `src/cloud` and `src/bridge` 62 tests
and `tsc` pass. The browser tests (`e2e-phase1`), `tools/security-tests` and the load test were not run.

**Merge gate: passed for this branch's own API and web code.** L1 to L3 are fixed; nothing new of medium or above in this
diff. Two things stay outside it: B1 (do not merge this branch to `main` without the fixed lane 1: it still has 53e9412,
`p1-ai` is at 9c39236) and E1 below, in lane 2's engine, **which must be fixed before go-live**.

| Finding | State |
|---|---|
| L1 admin address list | Fixed. Uses `cf-connecting-ip` only (never `x-forwarded-for`); the test header counts only on localhost. IPv6 spellings compare equal; anything unreadable in the list (a range, a port) matches nobody. |
| L2 pause switch and probes | Fixed for links, uploads and completion. A kept answer is still given while paused, with no engine call. |
| L3 wrong admin secrets | Fixed. Counted before it is looked at, per IPv6 /64; nothing sent and no address in the log. |

### High, in the engine (lane 2, seen on `p1-integrate` at 3958817; not part of this branch)

#### E1. An upload is priced and limited by the length written in its own header
- Where: `crates/step/src/media.rs` `look` (the probe: `format=duration`), `crates/step/src/steps/fetch.rs` `upload`
  (`within(job, probe.duration)` and the 4-hour check read the same field). `extract_audio` then writes all the sound
  there is, and `transcript` sends all of it. Nothing measures again, and the job spending ceiling is only asked before
  model requests, not before speech.
- What happens: the uploader writes that field. A file that says 1 second costs 7 credits (`maxSeconds` 60) and may hold
  hours of sound, past 4 hours too; the speech (and compute) is ours to pay, bounded by the step time limits, 20 uploads a
  day and the daily cost cap, which then stops new jobs for everybody.
- Seen with ffmpeg (a 600 s MKV with the 8 bytes of its `Duration` element set to 1000.0): `ffprobe` says `1.000000`,
  the sound taken out as `extract_audio` does it is `600.000000` s. Not run through the engine itself.
  ```
  ffmpeg -f lavfi -i color=s=64x64:r=1 -f lavfi -i sine=sample_rate=16000 -t 600 -c:v libvpx -c:a libopus long.mkv
  python3 -c "import struct;b=bytearray(open('long.mkv','rb').read());i=b.find(b'\x44\x89\x88');b[i+3:i+11]=struct.pack('>d',1000.0);open('lie.mkv','wb').write(b)"
  ffprobe -v error -show_entries format=duration -of csv=p=0 lie.mkv
  ffmpeg -v error -i lie.mkv -vn -map 0:a:0 -ac 1 -ar 16000 -c:a aac -f mp4 lie.m4a
  ffprobe -v error -show_entries format=duration -of csv=p=0 lie.m4a
  ```
- Fix: in `fetch`, measure the sound that was taken out and apply `maxSeconds` and the 4-hour limit to that, before the
  step ends; give `extract_audio` a `-t` just past the limit so that a lying file cannot fill the disk; use the measured
  length from then on. Test to add in `crates/step` with the file above: `fetch` of it with `maxSeconds` 60 must fail with
  `too_long_for_credits`. No test is added here: this branch has no `crates/step`.

### Checked and found right in the new commits

- **Whose upload:** the price and the job find the upload by owner, exact key and `complete`; completion finds it by id
  and owner; `uploadSeconds` checks the `u/<user>/uploads/` prefix again. The engine is sent only the key kept in D1.
- **Client's length:** `durationSeconds` is read nowhere in the API and no longer sent by the website.
- **Complete against job:** a job made while completion is still asking simply asks too; both count against the person's
  probe limit and no hold is made without a length. A finished object cannot be replaced through the part links.
- **Migration 0003:** one nullable column; every insert names its columns, so the old Worker runs on the new table. The
  deploy applies migrations before the Worker (it must: the new code reads the column).
- **Links:** other hosts, `youtube.com.evil.com`, user or password, other ports, look-alike letters and ids with anything
  extra are refused by both checks; the website's result is always one the API takes. Full-width or `%2E` spellings of the
  host are the real host after parsing, and the link is rebuilt from the id.
- **Error copy:** problem text and titles are rendered as React text; no `innerHTML` anywhere in `apps/web/src`.

### Notes (no change needed for this merge)

- **I4.** `estimate` and upload completion still ask the engine when the daily cost cap is reached (only `createJob`
  looks); the pause switch does stop them. Bounded by the per-person probe limits.
- **I5.** Deleting an upload while a new job is still waiting for its length can leave a job whose file is gone. It fails
  and the hold is given back.
