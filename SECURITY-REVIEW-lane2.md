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
