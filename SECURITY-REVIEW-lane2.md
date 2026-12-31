# Security review: lane 2, engine on Modal (`git diff main...p1-engine`)

Reviewed 2027-01-01 against `docs/phase1-plan.md` and `docs/security/` (main). Product code was not changed.

**Verdict: do not merge until the four High findings are fixed.** Critical 0, High 4, Medium 6, Low 9.

Failing tests (11, all expected to fail until fixed):
`cargo test -p clipkit-step --test security` (6; one needs ffmpeg) and
`python3 -m unittest discover -s deploy/modal/tests -p test_security.py` (5; also runs under pytest, which is not installed here).
The existing `clipkit-step` and Modal tests pass.

"Compromised step" below means what the threat model says to assume: a machine parsing a stranger's media has been taken
over, so it controls its stdout and every file it was granted.

## High

### H1. A file that says it is short gets past `maxSeconds` and the 4 hour limit (X6, M8, R4)
`crates/step/src/steps/fetch.rs:31`, `:122`, `:125`; `crates/step/src/media.rs:42`

Both limits use the length the container declares. `extract_audio` has no `-t`, and nothing measures what came out.
**Attack:** set the Matroska `Duration` of a 4 hour file to 10 s (8 bytes). Hold and `probe` price 10 s; 4 hours of sound go
to the paid speech service. Reproduced: a 120 s file declaring 10 s passed `maxSeconds: 30` and 120 s was passed on.
**Fix:** give ffmpeg `-t` of min(maxSeconds, 4 h) plus a small margin, then ffprobe the *extracted* audio and apply both
limits to that; refuse when it differs clearly from the declared length. Do the same for downloaded YouTube audio.
Test: `a_file_that_says_it_is_shorter_than_it_is_cannot_get_past_max_seconds`.

### H2. `video.json` writes files anywhere in the containers that hold the AI keys
`crates/step/src/work.rs:128`, `:137`

`info.key` and `audio` come from the store and are joined to a path unchecked; an absolute or `../` value leaves the work
folder. `audio` is then written with the bytes of the job's `audio` object.
**Attack:** compromised `fetch` (no secrets) writes `video.json` with `"audio": "/path/..."` and the bytes it wants as
`audio`. `transcript`/`pick` (speech and AI keys, root) write them there: from a no-secret sandbox to the key holders.
Reproduced for both fields.
**Fix:** parse `video.json` strictly on every read: `key` passes `intake::is_key` and equals the expected name
(`youtube-<id>` or `upload-<jobId>`), `audio` is a plain `audio.<alnum>` name, numbers are finite and in range.
Tests: `the_sounds_name_in_video_json_...`, `the_videos_key_in_video_json_...`.

### H3. `render` hands yt-dlp whatever address `video.json` holds (SSRF, any extractor)
`crates/step/src/steps/render.rs:106` (`fetch_sections` uses `manifest.info.origin`)

`fetch` and `probe` rebuild the URL from the id; `render` does not. `ensure_link` only asks for http(s), and there is no
`--use-extractors`. Reproduced: yt-dlp was run with `-- http://169.254.169.254/latest/meta-data/`.
**Fix:** in every step, overwrite `info.origin` with `https://www.youtube.com/watch?v=<job.youtube_id()>` (and `kind` from
the job's source) before the engine sees the record. Also M3.
Test: `render_asks_yt_dlp_only_for_the_jobs_own_video`.

### H4. The shared YouTube record is trusted and handed to other users' jobs (I7)
`crates/step/src/steps/fetch.rs:55`; `crates/step/src/grant.rs:28`

A cached `cache/yt/<id>/video.json` is used as is and copied into the next user's job, so H2 and H3 cross accounts. Each
`fetch` for an id gets a presigned PUT on it, so it can also be overwritten later (I7 says written once). The same applies
to the cached `audio` and `transcript.json`: a compromised `fetch`/`transcript` can replace what everyone gets for that
video.
**Fix:** validate and rebuild the record when reading the cache (as H2/H3); grant cache PUTs only when the object is not
there yet, signed with `If-None-Match: *`; better, let a step that opens no media write the cache.
Test: `a_shared_record_that_names_other_places_is_not_handed_to_another_users_job`.

## Medium

### M1. The number of renders is whatever `pick` says (cost bomb)
`deploy/modal/orchestrator.py:150`, `:200`
`[{"n":1}] * 500` starts 500 renders for a job with `maxClips: 3` (duplicates pass the grant, which only bounds `n`).
**Fix:** require unique ints in 1..=min(maxClips or 60, 60), else fail the job. Test: `test_a_pick_cannot_start_...`.

### M2. The orchestrator believes a render's clip number, key and costs
`deploy/modal/orchestrator.py:82-86`, `:157`; `crates/step/src/steps/finish.rs:19`
A compromised render chooses `n` (another clip's row and charge; `seq` follows it), `key`, and any `ai`/`speech` usage up
to the API's ceiling, which is billed from the user's hold. A non-number `n` or a non-object usage line ends the job.
**Fix:** take `n` from the payload asked for, build `key`/`thumbKey` from the job prefix, take only `title/seconds/score/post`
with type and length checks; keep non-compute usage only from `transcript` and `pick`, finite and >= 0; pass `finish` only
those cleaned clips. Tests: `test_a_render_cannot_choose_...`, `test_a_step_that_calls_no_model_cannot_bill_for_one`.

### M3. yt-dlp is not held to YouTube (E4, P0)
`crates/engine/src/intake/ytdlp.rs:497-500`
No `--use-extractors youtube`, so a redirect or a bad address reaches the generic extractor; no duration filter; no
`--max-filesize` on picture parts. **Fix:** in cloud mode add `--use-extractors youtube --max-filesize 4G`.
Test: `yt_dlp_is_held_to_the_youtube_extractor`.

### M4. The key-holding steps parse media less strictly than the others, and env scrubbing does not protect their keys
`crates/engine/src/intake/media.rs` `mono_copy` (no `-format_whitelist`); `crates/step/src/steps/fetch.rs:65-72`
`transcript`/`pick` run ffmpeg on the job's `audio` with any demuxer. For YouTube that file is not re-encoded by us (the
README says it is), and after a compromised `fetch` it is anything. All steps run as root, so a compromised child can read
the parent's `/proc/<pid>/environ`, where the Modal secrets are, whatever the child's own environment holds.
**Fix:** re-encode YouTube audio in `fetch` as for uploads, pass `-f mov` (or `-format_whitelist mov`) when reading it;
run ffmpeg as another user, or hand keys to the step on stdin and not through the container's environment.

### M5. No length, no limit
`deploy/modal/orchestrator.py:337`; `crates/engine/src/intake/ytdlp.rs:786`
`start_job` accepts a body without `maxSeconds` (X6 says it carries it), so a bug in the API means no money limit. A
YouTube answer without a duration becomes 0 and passes `maxSeconds` and the 4 h checks, then up to 4 GB of audio is fetched.
**Fix:** require `maxSeconds` in `start_job` (not in `local.py run`); refuse duration <= 0 in `fetch`, as `probe` does;
H1's measurement closes the rest.

### M6. The image is not pinned and runs as root (E6, P0)
`deploy/modal/Dockerfile:9`, `:14`, `:21`, `:33-38`
Base images by tag, ffmpeg from apt unpinned, `pip install` without `--require-hashes` (yt-dlp's dependencies float),
`npx esbuild@0.25` floats, no `USER`. `modal`/`fastapi` dependencies are not locked either. No music or keys are baked in.
`.dockerignore` does not exclude `.env*`/`.dev.vars`, and `crates/` is copied whole.
**Fix:** digests, a hashed requirements file, exact esbuild in the lockfile, add the ignore lines; check whether Modal can
run as non-root.

## Low

1. `deploy/modal/local.py:141-142`: `Content-Length: -1` makes it read without bound before the token is checked (bound to
   127.0.0.1, good). Default token `local-token` is reachable by DNS rebinding: check `Host`, require a token. Test:
   `test_the_local_server_does_not_read_for_ever_...`.
2. `orchestrator.py:274`, `:351`: deeply nested JSON raises `RecursionError` (500, not 400). Test: `test_a_deeply_nested_...`.
3. `crates/step/src/store.rs:33`, `:127`, `:169`: grants last 2 h (threat model assumes 1 h); a presigned PUT and the
   download have no size cap (a compromised step can store 5 GiB; an oversize upload fills the disk). Cap both ends.
4. `crates/engine/src/process.rs:255`: yt-dlp gets its own process group, so the runner's `killpg` on timeout, memory or
   cancel does not stop it or its ffmpeg (orphans locally; in Modal they end with the container).
5. `app.py:65`: with `CLIPKIT_PROXY_SECRET`, proxy credentials sit in the containers that parse hostile media.
6. `steps/probe.rs:26`, `job.rs` `check(None)`: `probe` reads any user's upload key; send `userId` and check it too.
7. `events.py:79`: a 401/403 (wrong secret) stops retrying but the job carries on, spending money nobody is told of.
8. `app.py:239`: the body is read before the token is looked at, and one small container serves `start_job`/`probe`, so
   slow anonymous requests can block job starts (Modal proxy auth would stop them at the edge). No start rate limit: a
   leaked `MODAL_START_TOKEN` can fill all 300 containers until spend limits act.
9. `runner.py:130`: a step's stdout is buffered without limit in the parent, which the memory watch does not count; if
   Modal kills the parent it reschedules the input.

Also noted: parsing steps keep the network on (E1/E8 ask for blocking or an allowlist; they need R2, and Modal cannot narrow
it), so a compromised one can send out its job's files. Accept in writing or move to Sandboxes with outbound rules.

## Checked and holding

No shell anywhere; URL after `--`, `--ignore-config --no-plugin-dirs --no-playlist`, no cookies; `youtube_id` rejects
userinfo, ports and other hosts; upload keys and `r2Prefix` are tied to the user; grants name single files per step and no
grant writes an upload; no bucket or events secret in any step; AI keys only in `transcript`/`pick`; bearer compare is
constant-time and fails closed on an empty token; callback hosts are an allowlist, https only, no redirects; events carry
`jobId`, `ts`, `seq` and are HMAC-SHA256 over the raw body; signed URLs are kept out of errors and logs; ffprobe of uploads
limits protocols and containers; `-map` takes one video and one audio stream (no subtitles or attachments); retries are
bounded at one per step; saved-answer file names are checked before writing.

---

# Re-check of the fixes (65ff488)

**Verdict: PASS. The four High are closed. Fix N1 and N2 before merging (both a few lines, two failing tests), and merge
with `p1-ytfetch` (N3).** Critical 0, High 0, Medium 1 (rest of M4), Low as listed.

Run: `cargo test -p clipkit-step` 34/34 before the two tests added here; `cargo test -p clipkit-engine --lib intake::`
65/65; `deploy/modal/tests` 46/46 (4 skip without `modal`; with `requirements-deploy.txt` under Python 3.12 all 46 ran and
passed, after one run where `test_the_step_that_is_started_sees_nothing_else` failed to find `ps` and passed on rerun).
Base image digests resolve. Not done: the image was not built, nothing ran on Modal or Linux (the uid drop and
`PR_SET_DUMPABLE` are checked by reading only), nothing ran against R2.

## The earlier findings

| Finding | Now |
|---|---|
| H1 short header | Closed: length counted from decoded samples, capped at `maxSeconds`, again before transcription; `probe` counts packets |
| H2 paths in `video.json` | Closed: key, sound name, numbers and container checked on every read; step JSON refused if it names a path |
| H3 render SSRF | Closed: origin rebuilt from the job's id, also in the clip file |
| H4 shared cache | Closed: no step is granted `cache/`; written once by a step that opens no media; files named by SHA-256 |
| M1, M2, M3, M5, M6 | Closed |
| M4 | Partly: `-f mov` and the uid drop are in, but see N1 |
| L1, L2, L4, L7, L8, L9 | Closed |
| L3 | Grants 1 h and downloads capped; PUT size still open (below) |
| L5 | No proxy password for uploads; link `fetch` and `render` must still hold it |
| L6 | The step checks `userId` when sent; the API does not send it, but checks ownership itself |

The old test `a_shared_record_that_names_other_places_...` now passes without reaching the code it was written for (`fetch`
no longer reads the cache); `the_shared_cache_is_written_once_...` in `sandbox.rs` covers the new path.

## New

**N1 (Medium, rest of M4). The ffmpeg that reads `job/audio` holds the AI keys.** `crates/step/src/media.rs:44` `decode()`
starts ffmpeg with the step's environment, so in `transcript` and `pick` it has the Deepgram and OpenRouter keys in its own
memory, with the network on. `job/audio` is written by `fetch`. One ffmpeg bug in the MOV demuxer serves twice: take over
`fetch` with an upload, write the same kind of file as `audio`, read the keys in `transcript`.
Fix, in `decode()` (and `measure()`): `env_remove` every variable for which `env::unwanted(Step::Render, name)` is true.
Test: `the_ffmpeg_that_reads_the_jobs_sound_is_not_given_the_ai_keys`.

**N2 (Low). A broken upload's file name turns it into an outage.** `media.rs:161`: `out_of_reach` searches ffprobe's words,
which contain the address and so the uploader's file name. `connection.mp4`, `tls-talk.mp4` or `network.mp4`, when broken,
answer `service_down`: the API keeps the file, the user retries for ever, and the engine watch counts an outage.
Fix: `out_of_reach(&out.stderr.replace(source, ""))`. Test: `a_broken_upload_is_not_read_as_an_outage_because_of_its_name`.

**N3 (Low, integration). On this branch alone the proxy is not used and is still billed.** Nothing here reads
`CLIPKIT_YTDLP_PROXY` (it comes with `p1-ytfetch`) and `HTTPS_PROXY` is no longer passed to steps, while
`steps/fetch.rs:27` charges for proxy bytes when the variable is set. Merge the two together;
`deploy/cloudflare/env.example:40` still says to put `HTTPS_PROXY` in the Modal secret. After the merge `render`'s ffmpeg
and Node still inherit `CLIPKIT_YTDLP_PROXY` with its password (yt-dlp alone needs it).

## The three items left open

1. **Network on in parsing steps: accept for Phase 1, in writing.** E1 asks for `block_network` where a step needs only local
   files, and each of these needs the store; E8 (P1) stays open. A taken-over step has its own job's addresses for 1 h and,
   for links, the proxy password, so set a spend limit at the proxy. Sandboxes with outbound rules are the follow-up.
2. **PUT size: a hard maximum is not possible with R2 presigned PUT, and none is needed to merge (Low).** R2 has no POST
   policy, so no `content-length-range`; a signed `Content-Length` (as the API signs upload parts) pins one exact size, which
   is not known when the grant is made. Worst case after a takeover: each granted key holds one object up to R2's single-PUT
   limit (about 5 GiB); reads are capped (`store.rs` `most_bytes`), and lifecycle rules delete `u/` after 31 days.
   Proposed: after each step, and once more at job end (addresses live 1 h), a trusted step HEADs every key the grant let be
   written, deletes any over `most_bytes(key)` and fails the step. A hard cap needs the step to ask for an address after it
   knows the size (a new authenticated endpoint); not worth it now.
3. **A taken-over `fetch` can spoil one video's shared copy: accept.** It needs an exploit carried in YouTube's own
   re-encoded stream, touches one video id, and `cache/` is deleted after 30 days. Add to the incident plan: delete
   `cache/yt/<id>/` on a report.

---

# Final gate (46f0ced, with `main` merged in)

**Verdict: PASS.** Critical 0, High 0, Medium 0. N1, N2 and N3 are closed.

Run, after touching `lib.rs` and `main.rs` (shared target): `clipkit-step` 38/38 (the two N1/N2 tests among them), engine
`intake::` 80/80 and `process::` 13/13, `deploy/modal/tests` 49 run, 45 passed, 4 skipped (`app.py`, unchanged since it
ran in full above). No release build. Still not done: image build, anything on Modal, Linux or R2.

- **N1 closed.** `process::pass_only` gives every child only `env::PASSED_ON`; all production spawns go through
  `process::start` (`/bin/kill` aside). `runner.step_env` hands the AI steps Groq's, Deepgram's and OpenRouter's keys only;
  Anthropic, Gemini and other tokens reach no step (tested).
- **N2 closed.** The address and any other URL are taken out before ffprobe's words are read.
- **N3 closed.** `p1-ytfetch` is merged and `env.example` names `CLIPKIT_YTDLP_PROXY`. Tried with a fake yt-dlp through
  `clipkit-step probe`: it gets `http_proxy`, not `CLIPKIT_YTDLP_PROXY` or the AI key; the password is in no argument or log.
- **Size sweep: accepted.** Only the keys a grant names can be written (a PUT address cannot start a multipart upload or
  take another name), so many small objects are not a way round; the S3 list is paged. A PUT still in flight, or made after
  the last sweep with a kept address (1 h), stays until the `u/` lifecycle rule (31 days), which
  `deploy/cloudflare/lib/setup.mjs` applies from `r2-lifecycle.json`. The limits leave room for real jobs: sound twice its
  bit rate, 300 MiB a clip on average up to 600 MiB + 4 MiB a paid second, and 512 MiB spare.

Low, not blocking: a failed sweep (store error) lets the job go on; a clip removed by the sweep after `clip_ready` stays
listed and charged (only after a takeover of `render`); proxy bytes of yt-dlp's failed tries are not billed to the job.

To check once on real R2 (not verifiable here): a presigned PUT sent with an unsigned `x-amz-copy-source` header must be
refused. If it were accepted, a taken-over step could copy another object whose key it knew into its own.
