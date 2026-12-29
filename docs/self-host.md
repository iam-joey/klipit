# Self-hosting Clipkit with Docker

## Install (one copy-paste)

Mac or Linux, in a terminal (Docker must be installed and running; the script checks and tells you what to do if not):

```sh
curl -fsSL https://PLACEHOLDER-clipkit-install-url/install.sh | sh
```

Windows, in PowerShell (written, **not tested**: there was no Windows machine to run it on):

```powershell
irm https://PLACEHOLDER-clipkit-install-url/install.ps1 | iex
```

The addresses are placeholders until the project is public. From a checkout of the repository, run `sh scripts/install.sh` (or `.\scripts\install.ps1`).

It makes the folder `~/clipkit` with a `compose.yaml` and a `.env` (a freshly made token and a passphrase that locks your saved keys), builds and starts Clipkit, and prints a link like
`http://localhost:47820/?token=...`. Open it in your browser. The first screen asks for an AI key: paste it there (see "Keys").
Run the script again at any time: it keeps your token and data and brings the app up to date.

The folder also has a `clipkit` command (`clipkit.ps1` on Windows):

| Command | Does |
| --- | --- |
| `~/clipkit/clipkit stop` | `docker compose down`: stops it, keeps your videos and settings |
| `~/clipkit/clipkit start` | starts it again and prints the link |
| `~/clipkit/clipkit update` | pulls the published image (or the latest source) and `up -d --build` |
| `~/clipkit/clipkit logs` / `status` / `link` / `open` | the log, the container, the link with the token, open it in the browser |

Settings (environment variables for the script, or lines in `~/clipkit/.env`): `CLIPKIT_DIR` (where it lives), `CLIPKIT_PORT` (default 47820),
`CLIPKIT_IMAGE` (a published image to pull instead of building; **placeholder `ghcr.io/OWNER/clipkit:latest`, nothing is published yet**, so by default the app
is built on your computer from the source: 10 to 30 minutes the first time, about 1.2 GB for the image), `CLIPKIT_REPO` (where the source is fetched from when the
script is not run from a checkout; also a placeholder).

### Without the script

```sh
docker compose -f docker/compose.yaml up --build      # from a checkout; then open http://localhost:47820
```

With no `CLIPKIT_TOKEN` set a new one is made up at every start and printed in the container's output (`docker compose logs`).

## Keys (bring your own)

Clipkit needs two outside things, and neither is included:

1. **A thinking model** that reads the transcript and picks the clips. There is no Claude Code to sign in to in a container, so in the browser the Setup screen
   offers only "API key": choose the service (Claude/Anthropic, OpenAI, DeepSeek, OpenRouter), paste the key, press Add key. The key is kept encrypted in the data
   volume (`/data/secrets.enc`, locked with `CLIPKIT_SECRETS_PASSPHRASE` which the installer made for you) and is never written to the log. Or give it as an environment
   variable (in `.env`, picked up by the compose file): `CLIPKIT_ANTHROPIC_API_KEY`, `CLIPKIT_OPENAI_API_KEY`, `CLIPKIT_DEEPSEEK_API_KEY`, `CLIPKIT_OPENROUTER_API_KEY`
   (the image's entrypoint then lists the service for you); `CLIPKIT_ANTHROPIC_MODEL` and the like choose the model.
2. **Speech to text.** Either a Deepgram key (`CLIPKIT_DEEPGRAM_API_KEY`, or pasted in Setup; fast, the audio is sent to Deepgram) or the free local Whisper model
   (Setup's "Download Whisper", 574 MB into the volume; slow on a CPU, see below).

**No key at all: the offline picker.** Set `CLIPKIT_OFFLINE_PICKER=1` (in `.env`) and, when no real model is ready, clips are picked without any AI model: the
moment map (loud stretches, raised voices, quick back-and-forth, exclamations and questions) says where the video is lively; each lively moment becomes a clip of
whole sentences, 20 to 60 seconds, opening one sentence earlier when it would start on an answer. It never replaces a model that is set up. It cannot judge a hook
or whether a thought is finished, its titles are the clip's first words, and it picks no highlights or punchlines, so the clips are rougher than a model's. It is
there so that a self-hoster can try the whole pipeline (and make real clips) before paying for anything.

## Data

Everything that follows you is in one volume, `clipkit-data`, mounted at `/data`: settings, keys (encrypted), the library, uploads, each video's work folder,
speech models, the ONNX vision models, logs (`/data/logs`) and the exports (`/data/exports`). `docker compose down` keeps it; `docker compose down -v` deletes it.
Download finished clips from the Results screen (or `GET /api/file?path=...&download=1`, see `docs/web-api.md`). Back it up with
`docker run --rm -v clipkit_clipkit-data:/data -v "$PWD":/out alpine tar czf /out/clipkit-data.tgz /data`.

The server listens on `127.0.0.1` only (compose publishes it there). Anything else needs a reverse proxy with HTTPS in front: the token is the only password, and Clipkit is a
one-person app.

## What it needs

- **Docker** with Compose v2. Linux x86_64 or aarch64 (the image was built and run on aarch64; the x86_64 build was not run).
- **CPU**: 4 cores or more. Everything is CPU only (no GPU is used). Whisper and the person cut-out are the slow parts.
- **RAM**: 4 GB for the container is enough for one video at a time (peak seen: 1.3 GB during speech-to-text, 0.5 GB elsewhere); 8 GB if you make several at once.
- **Disk**: the image is 1.2 GB; the volume needs about 1 GB for the speech model and the vision models, plus roughly the source video's size times 1.5 for each video kept
  (Settings has "free up" and "delete old videos"); a clip is 2 to 10 MB. Keep 10 GB free.

## Timings (one run, to plan with)

Docker (Colima) on an Apple-silicon Mac mini, 4 cores and 8 GB given to the container's VM, the Mac busy with other work at the same time (so these are pessimistic).
Source: an 8-minute excerpt (534x300, one speaker) of Cory Doctorow's "Closing Keynote for Grand Reopening of the Public Domain" (Internet Archive, 2013), on
Wikimedia Commons, licence **CC0**; the full talk is 25 minutes.
Offline picker, local Whisper (turbo, compressed), 720p exports.

| Step | Time | Per hour of video |
| --- | --- | --- |
| Upload (local) and fetch (audio extract) | 4 s | 30 s |
| Speech to text (Whisper turbo on 4 CPU cores, including about 45 s to load the model and find the language) | 765 s (about 1.6 times the video's length) | about 95 minutes |
| Picking (offline picker) and previews of 3 clips | 54 s | seconds, plus about 20 s per clip |
| Export of 3 clips (24, 30 and 45 s) at 720p, with captions | 54 s | about 18 s per clip |
| Re-make of one 24 s clip with the person cut-out (MODNet on CPU) | 227 s | about 10 s of work for each second of clip |
| Re-make of one clip with a face-centred crop and blurred background | 18 s | n/a |
| Model download (Whisper, 574 MB) | 67 s on this connection | once |

So: with the local Whisper model, plan on about the video's length times 1.5 for the transcript on a small CPU. A Deepgram key makes that about a minute for two hours.
The cut-out looks (words behind the speaker, outline) are the slowest thing Clipkit does on a CPU.

## YouTube links

`yt-dlp` runs inside the container: a link was resolved and downloaded from it (a public video; metadata in under 3 s, audio in about 1 s). YouTube changes
often, so the app keeps its own copy of yt-dlp in `/data` and refreshes it daily; if a link stops working, `clipkit update` brings a newer one with the image. A video that
needs a sign-in (age, private, members) cannot be fetched this way: download it yourself and upload the file.

## Known limits

- One user. There is no login except the token; do not expose it to the internet without HTTPS in front.
- Small source pictures: a video can only be exported at sizes its picture fills (a 534x300 source offers 720p only).
- Text on screen is not found on Linux (Apple Vision only): the gaming template's "avoid on-screen text" step is skipped.
- Face and person finding use open networks (YuNet, MODNet); the person matte is rougher at hair and with a second person at the edge than Apple's on a Mac (see `docs/portability.md`).
- No hardware encoding: x264 on the CPU.
- Not in the web app: signing in to Claude Code / Codex from the browser (use an API key, or sign in in a terminal on the server), the server's own folders as pickers (use upload and download), app updates (use `clipkit update`), music folders and the song edits (the public build has no songs).
- Instagram posting needs a public HTTPS address for the Facebook login to come back to (`CLIPKIT_PUBLIC_URL`, see `docs/web-api.md`).
- Windows install script: not tested.

## Tests on Linux

```sh
docker build -f docker/Dockerfile -t clipkit:local .
docker build -f docker/tests.Dockerfile -t clipkit-tests .
docker run --rm --init -v "$PWD":/src -v clipkit-test-target:/target clipkit-tests     # cargo test --workspace
docker volume rm clipkit-test-target                                            # it holds several GB
```

`scripts/selfhost-smoke.py` makes clips through the HTTP API (upload, find, export, download) against a running server.
