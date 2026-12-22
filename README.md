# Clipkit

Clipkit turns a long video (a podcast, a stream, a talk) into short, vertical, captioned clips, ready for Instagram Reels, TikTok and YouTube Shorts.
You give it a link or a file. It listens, picks the moments worth watching, frames each one for a phone screen, adds captions and a title, and exports the clips.

It is open source under the [AGPL-3.0](LICENSE). The thinking is done by the AI subscription you already have (Claude Code or Codex), and the speech-to-text can run on your own machine, so there is no Clipkit account and no Clipkit server in the middle.

> Screenshots: coming soon.
> <!-- placeholder: add screenshots of Home, Results and Style Studio here -->

## Status

- **The Mac app works today.** It is the desktop app in `apps/desktop` (Tauri, with a React front end) around the Rust engine in `crates/engine`.
- **The web app is in progress.** A self-hosted version (run it with Docker, open it in a browser) is being built. It is not ready yet, and these instructions will change when it is.
- Everything here is early software. Expect rough edges, and please report them.

## What it does

- Takes a YouTube or Twitch link (anything `yt-dlp` can open may work, but those two are the tested ones) or a video file.
- Transcribes it with a speech model that runs on your computer (whisper.cpp), or with Deepgram if you bring your own key.
- Asks your AI model to pick the best clips, with a score and a reason for each.
- Frames each clip for a vertical screen (speaker focus for podcasts, facecam over gameplay for gaming, or a blurred background), with captions, a hook title, and optional effects.
- Lets you change a clip by typing ("bigger captions", "cut the pauses"), and has a Style Studio for looks and templates.
- Exports MP4 files with a cover picture and a post caption.
- Can post to Instagram through the official Meta API, if you set up your own Meta app (optional).

## Bring your own keys

Clipkit has no keys of its own. Anything that needs one uses yours, and keeps it on your machine:

| What | Which key | Needed? |
|---|---|---|
| Picking clips | A Claude Code or Codex login on the same computer (`claude` or `codex` command) | Yes |
| Speech to text | None for the built-in local model. A [Deepgram](https://deepgram.com) key for the cloud option | Optional |
| Instagram posting and stats | Your own Meta developer app and an Instagram professional account | Optional |

On the Mac app, keys are kept in the macOS Keychain.

## Quick start

### Docker (self-hosted web app)

Not available yet. The web app is in progress; this section will hold the `docker compose up` instructions when it lands.

### From source (the Mac app)

You need macOS on Apple silicon, [Rust](https://rustup.rs), a recent [Node.js](https://nodejs.org), and the Xcode command line tools.

```sh
git clone <this repository>
cd clipkit

# the engine and its command line tool
cargo build --release
./target/release/clipkit doctor        # which models and tools are ready

# the captions library
(cd packages/captions && npm install)

# the desktop app, in development mode
cd apps/desktop
npm install
npm run tauri:dev                      # fetches ffmpeg, yt-dlp, whisper.cpp and Node on first run
```

A release build (`npm run tauri:build`) bundles every tool the app runs, so nothing else has to be installed on the Mac. See [docs/ENGINE.md](docs/ENGINE.md) for the command line, the pipeline step by step, and where files go.

### Tests

```sh
cargo test --workspace
cd apps/desktop && npx tsc --noEmit && npx vitest run
```

## Repository layout

| Folder | What it holds |
|---|---|
| `crates/engine` | The back end in Rust and the `clipkit` command: intake, speech, picking, layouts, captions, export, the chat editor. |
| `crates/instagram` | Posting to Instagram and reading stats through the Meta Graph API. |
| `crates/autopilot` | An optional helper that posts approved clips on a schedule. Not part of the app. |
| `apps/desktop` | The Mac app (Tauri v2 and React). |
| `packages/captions` | The caption and title drawing library (TypeScript). |
| `models` | Small face models built into the engine (see [THIRD_PARTY_NOTICES](THIRD_PARTY_NOTICES)). |
| `docs` | Developer notes. |

## Licence

Clipkit is free software under the GNU Affero General Public License, version 3 or (at your option) any later version. If you run a modified Clipkit as a network service, the AGPL asks you to offer your users the source of your changes. See [LICENSE](LICENSE).

Clipkit runs other programs as separate processes (FFmpeg, yt-dlp, whisper.cpp) and ships fonts and models of its own. Their licences are listed in [THIRD_PARTY_NOTICES](THIRD_PARTY_NOTICES) and [docs/oss/third-party.md](docs/oss/third-party.md).

## Contributing

Contributions are welcome. Read [CONTRIBUTING.md](CONTRIBUTING.md) first, and [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md). To report a security problem, see [SECURITY.md](SECURITY.md).
