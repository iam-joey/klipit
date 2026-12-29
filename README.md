# Clipkit

Clipkit turns a long video (a podcast, a stream, a talk) into short, vertical, captioned clips, ready for Instagram Reels, TikTok and YouTube Shorts.
You give it a link or a file. It listens, picks the moments worth watching, frames each one for a phone screen, adds captions and a title, and exports the clips.

It is a website. You can run it yourself (self-hosted, one Docker command; nothing leaves your machine except the AI and speech services you choose), or use Clipkit Cloud, where an operator runs it for many people. There is no app to install. It is open source under the [AGPL-3.0](LICENSE).

> Screenshots: coming soon.
> <!-- placeholder: add screenshots of Home, Results and Style Studio here -->

## Status

- **Clipkit is a web app.** The Rust engine in `crates/engine` does the work; `clipkit-server` (`crates/server`) serves it as an HTTP API together with the React front end in `apps/web`. `clipkit-cloud` (`crates/cloud`) is the multi-user gateway for Cloud. (The old Mac desktop app is gone; its last version is the git tag `last-desktop`.)
- Everything here is early software. Expect rough edges, and please report them.

## What it does

- Takes a YouTube or Twitch link (anything `yt-dlp` can open may work, but those two are the tested ones) or a video file.
- Transcribes it with a speech model that runs on the server (whisper.cpp), or with Deepgram if you bring your own key.
- Asks an AI model to pick the best clips, with a score and a reason for each.
- Frames each clip for a vertical screen (speaker focus for podcasts, facecam over gameplay for gaming, or a blurred background), with captions, a hook title, and optional effects.
- Lets you change a clip by typing ("bigger captions", "cut the pauses"), and has a Style Studio for looks and templates.
- Exports MP4 files with a cover picture and a post caption.
- Can post to Instagram through the official Meta API, if you set up your own Meta app (optional).

## Bring your own keys

Self-hosted Clipkit has no keys of its own. Anything that needs one uses yours, set in Settings in the browser (kept encrypted on the server) or in the server's environment. In Clipkit Cloud the operator provides them and you never see a key:

| What | Which key | Needed? |
|---|---|---|
| Picking clips | An API key (Anthropic, Gemini, OpenAI, OpenRouter, DeepSeek), or a Claude Code or Codex login on the machine the server runs on | Yes |
| Speech to text | None for the built-in local model. A [Deepgram](https://deepgram.com) key for the cloud option | Optional |
| Instagram posting and stats | Your own Meta developer app and an Instagram professional account | Optional |

Keys are kept in the server's secret store: an encrypted file in the data folder (the macOS Keychain when the server runs on a Mac for development).

## Quick start

### Self-hosted (Docker)

```sh
sh scripts/install.sh        # from a checkout (Windows: .\scripts\install.ps1); prints a link like http://localhost:47820/?token=...
```

Open the link in a browser, add an AI key in Settings, drop a video in. See [docs/self-host.md](docs/self-host.md) (install, keys, updating, https) and [docs/web-api.md](docs/web-api.md) (the HTTP API).

### Clipkit Cloud (operators)

`docker compose -f docker/cloud-compose.yaml up --build` starts the multi-user gateway. See [docs/cloud-foundation.md](docs/cloud-foundation.md) and [docs/cloud-ai-and-credits.md](docs/cloud-ai-and-credits.md).

### From source (development)

You need [Rust](https://rustup.rs), a recent [Node.js](https://nodejs.org), `ffmpeg` on the PATH, and `yt-dlp` and `whisper-cli` if you want links and local speech.

```sh
git clone <this repository>
cd clipkit

(cd packages/captions && npm install)             # the caption drawing program the engine runs
(cd apps/web && npm install && npm run build:web) # the screens, into apps/web/dist-web
cargo run -p clipkit-server                       # http://127.0.0.1:47820 ; the token is printed (CLIPKIT_TOKEN sets one)
```

`npm run dev:web` in `apps/web` runs the screens with hot reload against that server (or on a built-in mock-up with `?mock`). `cargo run -p clipkit-engine -- doctor` says which models and tools are ready.

### Tests

```sh
cargo test --workspace
cd apps/web && npx tsc --noEmit && npx vitest run
cd apps/web && npm run test:e2e:full     # real browser, real gateway and workers, real ffmpeg; no paid service (docs/testing-web.md)
```

```sh
cargo test --workspace
cd apps/web && npx tsc --noEmit && npx vitest run
```

## Repository layout

| Folder | What it holds |
|---|---|
| `crates/engine` | The back end in Rust and the `clipkit` command: intake, speech, picking, layouts, captions, export, the chat editor. |
| `crates/instagram` | Posting to Instagram and reading stats through the Meta Graph API. |
| `crates/autopilot` | An optional helper that posts approved clips on a schedule. Not part of the app. |
| `crates/app` | The command table every screen call goes through (jobs, library, settings, studio, Instagram, chat). |
| `crates/server` | `clipkit-server`: the app core behind an HTTP API, serving the web UI (self-hosted, and each Cloud worker). |
| `crates/cloud` | `clipkit-cloud`: accounts, sessions, credits and one worker per user (Clipkit Cloud). |
| `apps/web` | The website's screens (React, Vite). |
| `packages/captions` | The caption and title drawing library (TypeScript). |
| `models` | Small face models built into the engine (see [THIRD_PARTY_NOTICES](THIRD_PARTY_NOTICES)). |
| `docs` | Developer notes. |

## Licence

Clipkit is free software under the GNU Affero General Public License, version 3 or (at your option) any later version. If you run a modified Clipkit as a network service, the AGPL asks you to offer your users the source of your changes. See [LICENSE](LICENSE).

Clipkit runs other programs as separate processes (FFmpeg, yt-dlp, whisper.cpp) and ships fonts and models of its own. Their licences are listed in [THIRD_PARTY_NOTICES](THIRD_PARTY_NOTICES) and [docs/oss/third-party.md](docs/oss/third-party.md).

## Contributing

Contributions are welcome. Read [CONTRIBUTING.md](CONTRIBUTING.md) first, and [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md). To report a security problem, see [SECURITY.md](SECURITY.md).
