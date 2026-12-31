# Security review: YouTube fetching through a proxy (p1-ytfetch)

Reviewed: `git diff 548ab71..47a6f3f` (5 commits), 2027-01-01. Failing tests: `crates/engine/tests/security_ytfetch.rs`
(they state what must hold and fail until fixed).

**Gate: not passed (1 medium).** No critical or high. No path was found by which a person's input adds yt-dlp
arguments, a config file or `--exec`.

## Before merging

### M1. Part of the proxy password is shown and logged when it holds `#`, `/` or `?`
`crates/engine/src/intake/route.rs:241` (`usable`), `:249` (`without`). Test `m1_...`.

`usable` accepts `http://user:Abc#def@host:port`. yt-dlp 2026.12.12 (run against a local proxy) takes the address to end
at the mark and prints `ERROR: Failed to parse: 'user:Abc' is not a valid host or port`. `without` looks for the whole
login, user, password and host, so only the user name is masked. The result is
`The download failed: Failed to parse: '[proxy]:Abc' is not a valid host or port` in `Problem.message` (sent to the
client by `crates/server`, printed by the cloud step, written to the log), and it is tried again as "unexpected".
It takes an operator setting an unencoded password, but the code means to stop unusable addresses and this one passes.

Fix: in `usable`, accept only `http://[user[:password]@]host:port` with an optional final `/`: no `/`, `?`, `#` or `\`
before it, and a numeric port. A refused value already stops the fetch with a message that does not quote it. Say in the
docs that such characters must be percent-encoded.

## Low

### L1. The log can keep the start of the password
`crates/engine/src/process.rs:469`. Test `l1_...`. `tail` cuts each stderr line at 400 characters and `hide_secrets`
runs after it. A password across the cut no longer matches, and without its `@` the address is not recognised by
`redact` either. Fix: `tail(&hide_secrets(stderr), STDERR_LINES)`.

### L2. A link to another host can be sent through the paid proxy
`crates/engine/src/intake/ytdlp.rs:347` (`site_tag_of`). Test `l2_...`. `https://youtube.com:x@other.host/v` counts as
YouTube, because the name is cut at the first `:`. The cloud path is not affected (the step rebuilds the link); a host
that passes a person's link straight in (`crates/server`) would spend proxy bytes on any address. The password still
goes only to the proxy. Fix: take what follows the last `@` of the authority, or do not route a link with `@` in it.

### L3. Every program the engine starts inherits the proxy password
`crates/engine/src/secrets.rs:143` (`scrub`). Test `l3_...`. `CLIPKIT_YTDLP_PROXY` is removed only from yt-dlp's
environment. ffmpeg and ffprobe working on a stranger's upload, and the model programs, still get it. Fix: remove it in
`secrets::scrub` (`Route::apply` already hands yt-dlp the address of the one try), and add `PROXY` to the secret names
in `crates/step/src/env.rs` for `transcript`, `pick` and `finish`.

## When this meets the Modal engine (not in this diff)

- `deploy/modal/runner.py` hands `fetch` and `probe` `HTTP_PROXY`/`HTTPS_PROXY` and no `CLIPKIT_YTDLP_*`. A proxy set that
  way is **not masked**: `hide` and `hide_secrets` only know `CLIPKIT_YTDLP_PROXY`. Switch to the latter for `fetch`,
  `probe` and `render` as the doc says, and remove the old pass-through.
- With a PO-token server set, the bgutil plugin sends the proxy address, password included, to that server. Check what
  the server logs before turning it on (not verified here).
- yt-dlp runs YouTube's JavaScript in Node, which inherits the proxy variables of that try.

## Checked and found sound

- The proxy is never on a command line. `CLIPKIT_YTDLP_PROXY`, `no_proxy` and `all_proxy` are removed from yt-dlp.
- With a well-formed password and real yt-dlp 2026.12.12 against a local proxy answering 407, 403, nonsense or nothing,
  no password was printed; the saved video details of a proxied fetch held no proxy address. ffmpeg 9.0.2 refused with
  407 printed none.
- `socks`, `https`, a missing scheme or host, or one bad entry in the list stops the fetch; nothing goes direct.
- `CLIPKIT_YTDLP_*` come from the server's environment only. Each value is one argument; tries are held to 1 to 5;
  `--ignore-config --no-plugin-dirs` stay; only the named plugin folder is added; the link follows `--`.
- Links: the engine takes any `http(s)` link, as before (the desktop app needs it). The cloud step (`youtube_id` in
  `crates/step`) takes only the YouTube hosts, with no login or port, and rebuilds `watch?v=ID`, as the API does. So no
  SSRF or `file://` on that path. `crates/server` passes links through; unchanged by this branch.
- Private, age-limited, removed and too-long videos are not retried. The API shows fixed words by code. The step does not
  send `detail`. `too_long` still needs its line in the API's table (the doc says so).
- The probe prints only whether a proxy is set, and errors after masking. Website copy and doc show no secret and promise
  no success rate.

## Runs

`security_ytfetch`: 4 fail, as intended. `ytfetch_route`: passes. Engine unit tests: 1500 pass, 6 ignored, 1 failure in
`export::batch` (not touched by this branch) that passed when run alone. The probe example passes `cargo check`.
Worktrees sharing one `CARGO_TARGET_DIR` gave one false "no `route` in `intake`" from another tree's build; touching
`lib.rs` cleared it.

Not checked: any paid proxy, the PO-token server, Modal.

## Re-check of dccbe80, 2027-01-01

**Gate: passed.** M1, L1, L2 and L3 are fixed; no new finding.

- **M1 fixed.** `usable` takes only `http://[login@]host:port`. `#`, `/`, `?`, `\`, a missing or non-numeric port and
  anything after the port stop the fetch, with a message that quotes nothing. `without` also masks the login in pieces and
  decoded. Real yt-dlp 2026.12.12 against a local proxy, with accepted passwords holding `[ ] { } " < > ^ | % @ : ! $ & ' ( )
  * + ; =` and non-ASCII: the only message that quoted the password (a character NFKC rewrites) quotes the whole address,
  which is masked. ffmpeg printed none.
- **L1 fixed.** The whole of stderr is masked, then cut.
- **L2 fixed.** `ensure_link` refuses a link with a name or password in every path to yt-dlp; `site_tag_of` also takes
  such a link, or one with a non-numeric port, for no site. An `@` in the path or query is still fine. This also refuses
  basic-auth links on the desktop, which is intended.
- **L3 fixed.** `secrets::scrub` removes the setting, the two feeding ffmpeg runs in `matte` now start through it, and the
  chat command removes it. yt-dlp still gets the one address of its try.

Merge into `main` (0321400): no conflict (`ytdlp.rs` and `secrets.rs` merge by themselves). Tried on the merged tree:
`security_ytfetch` 4/4, `ytfetch_route` 1/1, `security_lane1` 8/8, unit tests 1523 pass, 6 ignored, 1 fails;
`clipkit-server` and the probe example check. The failure (`the_big_caption_pictures_...`) is this worktree lacking
`packages/captions/node_modules`. The "passed when run alone" noted above was most likely another tree's binary.

For the merge with `p1-engine` (at 0789293): `crates/engine/src/process.rs` conflicts, both changed `start`. Keep its
`pass_only` step after `scrub` and this branch's `pub(crate)`. Its runner and child-environment list already cover the
`HTTPS_PROXY` and inheritance points above.
