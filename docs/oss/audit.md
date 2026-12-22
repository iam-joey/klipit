# Open-source audit (private data and music)

Internal. This file names private things, so `oss-exclude.txt` keeps it out of the public tree. Done on branch `oss-clean` (from main `447ec75`), 951 tracked files.
`scripts/oss-export.sh` turns the verdicts below into the public repository: **remove** entries are in `oss-exclude.txt`, **replace** entries are either
text swaps in `scripts/oss-replace.txt` or the repository-name swap (`CLIPKIT_PUBLIC_REPO`), and the scan (`scripts/oss-denylist.txt` and the key patterns) fails the export if any of it is still there.

Nothing outside the worktree was touched or deleted. The founder's real song folders, `music.zip`, `work/`, `music-test/` and downloaded reels are not in git at all
(`.gitignore` covers `work/`, `*.mp4`, `*.wav` except the sound effects, `music-test/`, `*.private.m4a`); the export copies only tracked files and new, not-ignored ones, so they can never come along.

## Summary

| Verdict | Files | What |
|---|---|---|
| remove | 71 (about 7.9 MB) | music beds and lists (13), research (49), internal research notes (5), prototype clip files (4), the download page (1), plus the music-only code files and scripts below |
| replace | 6 groups | the private repository name (2 files), real song names in mock data and tests (4 files), real chat names and a real podcast excerpt in fixtures (3 files, owed), a hard-coded home name in a script (fixed) |
| keep | everything else | no keys, tokens, IP addresses, e-mail addresses or personal names were found in kept files |

Scan results on the working tree (the checks the export script runs): no API keys or tokens (the only matches are fake ones in tests of the log scrubber, the Instagram fake and the Telegram test kit, which are allow-listed by path), no private IP addresses (the Tailscale address `100.87.222.67` is not in the repository at all), no e-mail addresses, and the only real home path was in a script that made fixtures anonymous (fixed; the research scripts that had `/Users/<name>/` paths are removed). History: 383 commits by one author; it is never published, but it holds the founder's name and e-mail, the nine synthetic music beds and the sound effects, and nothing else of the kinds listed in the task (no mp3/mp4/zip/pem/.env ever committed).

## Remove (in `oss-exclude.txt`)

| Path | Why |
|---|---|
| `sounds/music/` (13 files, 7.2 MB) | The nine synthetic beds (CC0, made by `make_music.py`) are not private, but they are the music feature. `songs.json` and `suggested_songs.json` are private: the founder's votes and the song names and artists taken from other people's reels (31 liked songs with drop times, a per-recipe "most used songs" list). `tracks.json`/`NOTICE.md` describe both. |
| `sounds/make_music.py` | Makes the beds. |
| `scripts/music-folder-pack.sh` | Builds the founder's private song folder from a votes file. |
| `crates/engine/examples/song_drops.rs` | Tool for building `songs.json` from a private library. |
| `crates/engine/src/music/songs.rs`, `suggested.rs` | Read the two private lists (`include_str!`); only compiled with `private-music`. |
| `research/` (49 files) | The reel studies: scrapers and downloaders for other people's reels (`download.py`, `import_sheet.py`...), a vote sheet importer, the 1,188-line `studio/reference-reels.json` (115 Instagram creator pages, with links to their reels), picker evals that hard-code `/Users/joey/...`, and `songrec-lite` (GPL-3 code from SongRec talking to Shazam's private API, research only). None of it is product. |
| `docs/research/` (5 files) | Internal research on AI harnesses, T3 Code, Instagram boost API. Planning notes, one names the founder's paths. |
| `examples/` (4 files) | Clip files the prototype made from four test videos (other people's podcasts and streams). The engine's tests only mention the folder in comments. |
| `docs/RELEASING.md` | The founder's Apple account steps, the private repository name and a plan for a separate releases repository. Write a public one when releases exist. |
| `site/` | Download page that links to the private repository's releases. Rebuild once the public repository exists. |
| `oss-exclude.txt`, `scripts/oss-*`, `docs/oss/audit.md` | The export tooling and this file; they name private paths. |

## Replace

| Path | Problem | How |
|---|---|---|
| `app.json` (`website`), `apps/desktop/src-tauri/tauri.conf.json` (updater `endpoints`) | The private repository `iam-joey/klipit` (a GitHub username). The updater endpoint also decides where installed apps look for updates. | Export swaps in `CLIPKIT_PUBLIC_REPO` (`owner/name`). Without it the scan fails. **Owed by the founder:** the public repository name, and a decision whether the updater `pubkey` stays (it is public by nature, but updates are signed with the founder's key). |
| `apps/desktop/src/bridge/mockVideos.ts`, `screens/results/ClipCard.test.tsx`, `crates/engine/src/results.rs` (test), `crates/engine/src/music/library.rs` (test ids) | Real commercial song and artist names used as sample data (Aloboi, Ravyn Lenae, Max Richter, ICEDMANE...) and the private track ids. | `scripts/oss-replace.txt` swaps them for "Sample Song One" and the like in the copy (tests were run on the copy and pass). Better long term: change the source (left alone here because `apps/desktop/src/bridge` is another lane's area). |
| `crates/engine/src/chat/fixtures/trim_trace.py` | Named `/Users/joey` in a string. | Fixed in source (any `/Users/<name>` becomes `/Users/someone`). |
| `docs/autopilot.md` | `/Users/joey/clipkit/work/my-music`. | Fixed in source. |
| `crates/engine/tests/fixtures/twitch_comments.json`, `kick_history.json` | Real chat messages and user names from public broadcasts (4 Twitch and 1 Kick commenter, 7 KB). Public data, but other people's. | **Owed:** anonymise (names, ids, text) and keep the shape; they are `include_str!`ed by the intake tests so they stay for now. Low risk. |
| `packages/captions/test/fixtures/podcast.json`, `gaming.json` | Transcript words from a real podcast and a real stream, a few sentences each (third-party speech). | **Owed:** replace with written sample text. Low risk (short, test-only), but not ours. |
| `apps/desktop/src-tauri/notices/THIRD_PARTY_NOTICES.txt` | Listed the music beds. | Fixed in source. |

## Keep, but worth knowing

| Path | Note |
|---|---|
| `crates/autopilot/`, `docs/autopilot.md` | A personal Telegram-to-Instagram helper ("not part of the Mac app"). No secrets in it (tokens are read from the Keychain; fake ones in tests are allow-listed). The founder decides whether it belongs in the public repository; it works without the music feature. |
| `crates/instagram/` | Meta Graph API client. Meta app id and secret are entered by the user and kept in the Keychain; none in the tree. |
| `docs/chat-spike.md`, `docs/fast-preview.md`, `docs/SECURITY-REVIEW.md` | Developer notes with branch names and commit ids, nothing private. `SECURITY.md` links the review. |
| `models/*.onnx` | Face models, licences in `models/` (see third-party.md). |
| `prototype/` | The Python prototype the engine was ported from, reference only, no private data. |
| `apps/desktop/src/bridge/servedCatalog.json`, `servedGaming.json`, `lib/studioGuard.json` | Generated copies of the Style Studio catalog. They contain the word "music" (the Music step) only. |
| `.gitignore` | Mentions `music-test/` and `*.private.m4a` (private test songs). Harmless; ignore rules for files nobody else has. |

## Music out of the public build

The feature is `private-music` in `crates/engine` (default **off**; `apps/desktop/src-tauri` and `crates/autopilot` forward it). The UI flag is `VITE_CLIPKIT_MUSIC=1` (`apps/desktop/src/lib/flags.ts`), and `CLIPKIT_MUSIC=1` makes `bundle-music.mjs` ship the beds. All three are needed for the founder's own build.

**Gated (compiled out or hidden when off)**

| Part | How |
|---|---|
| Music folder lookup | `Library::music_folder` returns `None`, `Library::open` returns an empty library, `settings::music_folder` returns `None`. So no song, bed or music card is ever chosen, mixed, exported or planned. This is the root gate: every path that picks music (the clip recipes, `adjust` "music on", the chat editor, export, preview) goes through them. |
| `clipkit music` command | The CLI subcommand, its action enum and handler are `cfg`'d out. |
| Chat editor music tools | `set_music`, `clear_music`, `list_music` (`chat/music.rs`) are not registered or compiled. |
| Private song lists | `music/songs.rs`, `music/suggested.rs` (the founder's votes) are `cfg`'d out. |
| App screens | Settings "My music folder", the Setup checklist row, the Results "Music" switch, the export dialog's "With song / Clean + song card" choice and its note, the "Restyle all" music row, the clip card's Song tab and Style Studio's "Music" step are hidden. |
| App build | `bundle-music.mjs` writes an empty `music/tracks.json` (the bundle config names the folder); `check-bundle.mjs` checks there are no beds. |
| Tests | The tests that need a song folder are `cfg`'d to `private-music`; `cargo test --workspace` (feature off) passes 1,597 tests and `cargo test -p clipkit-engine --features private-music` passes 1,441. UI tests run with the flag on (`vite.config.ts`); `flags.test.ts` checks the flag. |

**Not gated (listed, a clean gate needs a refactor)**

| Part | Why it stays |
|---|---|
| `Mood` (hype, inspiring, emotional, serious, chill, funny) in the clip picker and the scorecard | It is also how the model describes a clip; the data format and the prompts use it. With music off it is unused metadata. |
| `clips::Music` (the `music` field of a clip file), `clips/music.rs`, `music/bed.rs`, `beats.rs`, `dsp.rs`, `levels.rs` | A clip file can carry a music setting and the sound mixer (`sounds/mix.rs`) and preview know how to mix one. With no library nothing sets it. Removing it changes the clip file format and the export planner. |
| The "music" group and section in `studio/catalog.json` and `StyleChoice` (`music: "steady"` default, `musicVolume`...) | Part of the catalog format; the UI hides the section. The default choice names a bed that cannot be found, which means no music. |
| `music_folder` / `export_songs` in `Settings`, `Card.music_on` / `Card.song`, `restyle`'s `music` option, `music_folder_status` command | Bridge and settings types shared with the other lanes' bridge work. Always empty or false in the public build. |
| `Results.song` card text in `export/batch.rs` | Writes a "song.txt" only when a card exists, which needs a song. |
| Mentions in comments, docs (`docs/ENGINE.md`), the catalog's sub-titles | Words only. |
| Private meme sounds | None are bundled. The sound library (`sounds/library.rs`) reads a `sounds` folder in the user's home when there is one ("such as meme sounds"); it ships only the seven synthetic effects in `sounds/sfx/`. Nothing to gate. |
