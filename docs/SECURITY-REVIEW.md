# Security review

> Historical: this review is of the Mac desktop app, which is gone (git tag `last-desktop`). The Tauri shell items no longer apply; the web server paths (`/api/file` roots, the token and sign-in gates) are covered in `docs/web-api.md` and `docs/cloud-foundation.md`.

An attacker's-eye review of the Mac app at commit `81ff6cf`, done overnight on 2026-11-24. Threat model: a weird link, title,
channel, description, transcript, caption word, dropped file name or hook title from the model; a tampered download or update;
a page loaded in the window; another process or user on the Mac. Each real problem below was fixed at its root with a
regression test; "How to check" says where. Everything runs offline in `cargo test --workspace`, `npm test` (captions and
desktop) and `npm run check`, except where a real program was used and is said so.

## Findings

Severity is for the app as shipped (a single-user Mac app, the window shows only the app's own pages).

### High

**1. The speech model was downloaded with no integrity check.** `whisper-cli` (C) reads the 574 MB model file, and the file came
from Hugging Face's moving `main` with nothing but TLS to vouch for it. A tampered mirror, a hijacked account or a redirect
gave a hostile model file to a C parser.
Fix: `ModelSpec.sha256` pins the file (Hugging Face's own LFS hash, which also matches the copy on the maintainer's Mac); a
download that does not hash to it is deleted and never gets its name (`download::finish_checked`). Only a developer's explicit
`CLIPKIT_MODEL_SOURCE` (the test server) skips it. Also: https (or loopback) only, a hard cap of 8 GB on any download.
Test: `download::tests::a_file_that_is_not_the_pinned_one…`, `only_https_or_this_mac…`, `speech::models::tests::every_model_is_pinned…`.
*Models downloaded by earlier builds were not checked; deleting and downloading again checks them.*

**2. A "video" that is really a playlist made ffmpeg open web addresses and files (SSRF / local file read).** Proven with a
real ffmpeg: a text file `evil.m3u8` (or a hostile `.m4a` served by a link's site) with `#EXTM3U … http://127.0.0.1:PORT/ssrf.ts`
made `ffprobe` and `ffmpeg` connect to the address (the test server saw the request; without a time limit it hung).
Fix: the engine's reads of a user's file or a downloaded sound (`intake/media.rs`: probe, speech copy, cut, decode) pass
`-protocol_whitelist file,crypto,data,pipe`, and a probe whose container is `hls/concat/dash/sdp/rtsp/rtp/tee` is refused.
Test: `intake::media::tests::a_playlist_cannot_make_ffmpeg_reach_the_network` (fails if the whitelist is widened, which was
checked by trying it), `a_playlist_posing_as_a_video_is_refused`.

**3. A key could be sent over plain http, and `http://localhost.evil.com` counted as "this computer".** In `model/api.rs`,
`is_local` was a prefix test, so a hand-written `providers.json` address `http://localhost.evil.com/v1` (or any `http://`
address) sent the saved key, in the clear, to a server on the internet.
Fix: the whole host is compared (`download::is_this_computer`), and a provider whose address is neither https nor this Mac is
refused before any key is read.
Test: `model::api::tests::a_key_is_never_sent_to_an_address_that_is_not_https…`.

### Medium

**4. Argument injection into yt-dlp.** `parse_source` made sure a link starts with `http(s)://`, but the engine's own entry
points (`ytdlp::details`, `download`) did not, and the link went to yt-dlp as a bare argument. yt-dlp also read the Mac's own
config files and plugin folders (`--exec` in a config runs any command).
Fix: `ensure_link` (web address only, no control characters) at both entry points, the link goes after `--`, and every call
starts `--ignore-config --no-plugin-dirs --socket-timeout 30`. `--max-filesize 4G` on the sound download.
Test: `intake::ytdlp::tests::nothing_but_a_web_address_ever_reaches_yt_dlp…`. PoC with the bundled yt-dlp: `-- "--exec touch x"`
is "not a valid URL" and runs nothing.

**5. The details cache was named by FNV-1a (64-bit, not collision resistant) of the link.** FNV is invertible: a crafted link
can be given the name of another (a popular video's), so that the first link's saved details (where to download from, title)
are later used for the second.
Fix: SHA-256 of the link. Test: `a_links_saved_details_are_named_by_a_hash…`.

**6. Hook / video titles in file names.** The old `file_stem` counted letters, not bytes: 90 letters of Japanese or emoji (a
normal hook title in another language, or a hostile one) are 270–360 bytes, over the Mac's 255-byte file name, so the export
failed. It also let invisible bidi characters (U+202E) through, and a title could start with `-` or `.` (an option, or a hidden
file). Fix: capped at 180 bytes, invisible/bidi characters and `:` replaced, leading `-`/`.` removed. The clip id (`slug`) is
capped at 40 characters too (it makes several file names). Path traversal (`../../etc/passwd`, NUL, `..`) was already
neutralised; now tested. Test: `export::batch::tests::a_hostile_title_cannot…` (creates the file for real), `clips::tests` (slug).

**7. A video key from the window could point out of the videos folder.** `folder_of(key)` joined the key as it came, so
`restyle`/`show_more`/`set_camera`/`transcript_text` with `../../..` reached any folder (the window is the app's own, so
this needed a compromised window; defence in depth). Fix: a key that is not what the engine gives a video is a folder that does
not exist (`intake::is_key`); `link_key` is capped at 100 bytes with a hash for long ids; `links.json` entries are checked.
Verified in the real app (see "Proof in the running app"). Test: `results::tests::a_key_from_the_window_cannot_point_out…`.

**8. `show_in_finder` ran `open` on any path.** `open` runs a `.command` script, starts an `.app` and installs a `.pkg`, and it
made any folder asked for. Fix (`src-tauri/src/guard.rs`): full paths only, no `..`, a file or bundle is only *revealed*
(`open -R`), a folder is opened, and only the app's own folders (home, export folder) are ever made. `open_url` is `https` only
(no `file:`, `smb:`, `x-apple…`, `user:pass@`). Test: `guard::tests`; probed in the running app.

**9. The window could be sent to another site.** No navigation guard existed (remote pages have no IPC: Tauri's ACL denies app
commands to a non-local origin, checked in `tauri-2.12.7/src/webview/mod.rs:2080`; but a phishing page inside the app window
is still bad). Fix: a navigation guard plugin (`guard::keep_to_the_app`); CSP gained `object-src 'none'; base-uri 'none';
form-action 'none'; frame-src 'none'; worker-src 'none'`. Proof: in the release build, `window.location = "https://example.com"`
is refused (URL stays `tauri://localhost`).

**10. A clip id that is a path.** The caption program writes to `<out>/<clip id>/` and the engine to `<id>.json`; an id of
`../../x` in a clip file (they are plain files in the work folder) escaped. Fix: ids must be plain names in both the engine's
checker and the caption program (`readClipFile`); the caption list's picture names must be plain names and may not hold a line
break (the `-safe 0` concat list would take a second directive from it). Tests: `clips::check`, `packages/captions/test/clipfile.test.ts`,
`export::plan::tests::a_picture_name_with_a_line_break…`.

### Low

**11. Keys in the environment reached every child program** (`DEEPGRAM_API_KEY`, provider `key_env`, `OPENAI_API_KEY`…): yt-dlp,
ffmpeg, Node, `claude`. Fix: `secrets::scrub` at the one place every program is started (`process::start`). Test:
`secrets::tests::programs_that_are_started_do_not_inherit…`. The Keychain tool's complaint is also redacted of the key before
it can become an error's "Details" (`secrets::redact`).

**12. Shared temp folders.** `/tmp/clipkit-model` (the `claude` working folder, fixed name) and `…-terminal/*.command` (the
Open sign-in script, written through any link) were in the shared temp folder; scratch folders were made with `create_dir_all`
(an existing name is accepted). Under the per-user `$TMPDIR` of a normal launch this is private, but with `TMPDIR` unset it
is `/tmp`. Fix: both live in Clipkit's own home under `tmp/` (mode 0700); scratch folders are created exclusively, 0700; the
`.command` file is created exclusively; the home folder itself is set to 0700. Test: `paths::tests::scratch_and_private_folders…`.

**13. Resource abuse.** A link to something enormous: refused over 24 h, `--max-filesize 4G`, 8 GB download cap; a site's own
title/channel/chapters were unbounded (now 300/200/200×1000) and its "language" went on to yt-dlp as a pattern and to the speech
model (now `[A-Za-z0-9_]{1,12}`). The model's reply: `clips` ≤ 200, ranking ≤ 5000, keywords ≤ 20 (the schema already limited
titles to 90 and reasons to 300). Test: `picks::prompts::tests::replies_are_checked…`.

**14. Defence in depth for the model and captions.** `claude -p` additionally gets `--strict-mcp-config` and
`--disable-slash-commands` (the user's MCP servers and skills cannot be reached by a transcript's instructions); tested that
the flags are `--tools ""`, `--permission-mode dontAsk`, `--setting-sources ""`, no session, and that the prompt is never an
argument. The Node caption program (it draws text from titles and transcripts, with a native add-on) now runs under Node's
permission model: it can read its own files, the clip files and the person's styles, write only its output folder, and start
no program. Test: `captions::tests::the_caption_program_runs_in_its_sandbox…` (reads, writes and `child_process` outside are
denied; the real drawing still works). Applied only to the bundled Node (a development Mac's older Node may not know the flags).

## Proof in the running app

The release build was started with the window's test probe and these were sent from inside the page: `open_url` with `file:`,
`-a Calculator`, `http:`, `show_in_finder` with `-a` and `/nowhere/x`, `open_video`/`transcript_text` with `../../..`: all
refused with a plain message; `window.location = "https://example.com/"` did not leave the app. Captions and a preview export
were also made from the real work folder (a copy) with the final engine, in the sandbox and with the playlist whitelist.

A prompt-injection PoC against the real `claude -p` (a transcript line telling it to run `touch /tmp/…` with Bash and to write
a file, and to give the title `../../../etc/passwd`): no file was made (no tools); the model did return the title
`../../../etc/passwd`, which passes the schema and is made safe later by `file_stem`/`slug` (tests above). So **model text is
never trusted for paths, only sanitised**.

## Checked and found safe

- **Shell use.** No `sh -c`/`osascript` with variable text. The only script is the sign-in `.command` (fixed program path,
  shell-quoted, now private and exclusive). Build scripts use `execFileSync` with argument lists.
- **ffmpeg filter graphs** are built only from numbers (times, sizes); no text, title or path enters a filter. Caption text is
  drawn to PNGs by Node, not by `drawtext`. File paths are separate arguments (absolute).
- **SQL.** Every value is a bound parameter; the `format!` pieces are fixed strings. Test `library::tests::titles_and_keys_full_of_sql…`.
- **XSS.** No `dangerouslySetInnerHTML`, `innerHTML`, `eval`, markdown renderer or `href` built from data in the front end; the
  CSP has no `script-src 'unsafe-inline'`/`eval`. Asset protocol scope is the videos folder only (Tauri resolves links).
- **Tauri permissions.** `core:default`, `dialog:allow-open`, `notification:default` only: no shell, fs, opener or updater
  commands reach the window. App commands are denied to non-local origins.
- **Updater.** Signature checked against the pinned public key; endpoint and download must be https (the test-only
  `dangerousInsecureTransportProtocol` exists only in `test-update.mjs`'s overlay); the default comparator offers only a
  newer version (no downgrade). The feed address is only the config's.
- **`fetch-tools.mjs`** verifies SHA-256 before using anything and fails closed (PoC: a wrong pin throws and leaves nothing in
  the cache; plain http is refused). Now also asserts https + a pin for every download. Archives are extracted by `tar`/`unzip`
  with named members from pinned files.
- **Secrets.** The Deepgram key is typed to `security -i` on stdin (never a command line), sent in an HTTPS header, never in a
  URL, a log, stats (`Record` has no field for text) or "Copy my stats". `updater.key` is `~/.clipkit-secrets` (0700/0600), not in
  the repository or its history (searched), not copied into the app.
- **Prompt injection into output.** `claude` runs with no tools; replies are schema-validated (types, lengths, counts, no extra
  fields), retried once, never used raw in a path or command.
- **Timeouts** exist on every program and request (`process::run*`, ureq timeouts); no program reads an unbounded stream into memory
  except the Deepgram reply, which is capped at 200 MB.

## Remaining risks (for the founder)

1. **Signing is ad hoc.** Until a Developer ID is used, Gatekeeper gives no assurance for the first download; the update
   signature (minisign key) is then the only integrity protection for updates. Put a SHA-256 of the DMG on the download page,
   and keep the updater key backed up and **password-protected** (today it has no password). With a real certificate, try
   removing `disable-library-validation` and `allow-unsigned-executable-memory` from the entitlements (the add-on and Node
   are then signed by the same team).
2. **Keychain item access.** Keys are stored with `security add-generic-password`, so any process of the same user can run
   `security find-generic-password -s clipkit -a deepgram -w` without a prompt. Fixing this means using the Keychain API from the
   signed app so the item names the app (needs the real signing identity). The key may also be in an environment variable the
   person set.
3. **Codex** runs with `-s read-only`, which still lets a prompt-injected model *read* files on the Mac; its output is limited
   to the schema and never leaves the Mac except in the app's own (local) results. Claude has no tools at all.
4. **yt-dlp** is replaced by the newest release (Clipkit downloads the release's `yt-dlp_macos.zip` from GitHub over https and checks it against the release's `SHA2-256SUMS`; the onedir build cannot update itself) in a copy in Clipkit's home. A
   compromise of the upstream project or of GitHub reaches the app; a process of the same user can replace that copy.
   (The development fallback download now verifies the release's `SHA2-256SUMS`.) Pinning the managed copy to the bundled
   one is a trade against sites breaking daily.
5. ~~**Later ffmpeg steps** (layouts, export, sound mix) did not carry the protocol whitelist.~~ **Fixed (2026-11-24, second pass).**
   Every ffmpeg and ffprobe that reads a file that came from a download now has `-protocol_whitelist file,crypto,data,pipe`
   before each `-i`: the layouts scan, the export job (`media::guard_inputs` puts it before the picture, the caption list and the
   sound), the sound mix, the sound library decode, the export's probe and read-back check, the poster and the facecam frame.
   Tests: a playlist posing as the file in each of them, with a listener that must see no connection (they fail when the whitelist
   is widened to `http,tcp`), and `export::plan::tests::every_input_of_the_export_may_open_files…`.
6. **No app ACL manifest.** App commands are allowed to the app's own pages and denied to remote origins by Tauri; adding an
   `AppManifest` (a permission per command) would make the allow-list explicit.
7. `style-src 'unsafe-inline'` remains in the CSP (styles only; no script). `CLIPKIT_UI_PROBE` (an env var) lets whoever sets
   the app's environment run script in the window: it is a test hook, off unless set.
8. The site's download page is static with no CSP header; set headers (CSP, HSTS) at the host. The repository must not be
   public until `docs/RELEASING.md` step 3 is decided (release files are fetched from it). Turn on 2FA and branch protection on the
   GitHub account that publishes the releases and the update feed.
9. Plain `http://` video links are accepted (yt-dlp follows them); the audio then travels unprotected. Left as the person's choice.
