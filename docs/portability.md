# Portability: what in Clipkit is tied to a Mac, and what runs it elsewhere

Clipkit's engine started as a Mac app. This page lists every place the Rust crates (`crates/engine`, `crates/instagram`, `crates/autopilot`) depended on
macOS, what replaced it for Linux (Docker) and Windows, and how far each replacement has been checked. The Mac keeps behaving as it did: every
replacement is chosen at run time, and a Mac picks its own thing unless told otherwise.

Status words: **done** (written and tested on a Mac and, for Linux, compiled and tested in Docker), **done, unverified on Windows** (written with
`cfg` gates, nothing compiled for Windows here), **Mac only** (stays Mac only, with a stated fallback), **owed** (not in this lane).

## Environment variables

| Variable | What it does |
| --- | --- |
| `CLIPKIT_DATA_DIR` | The data folder (settings, videos, models, keys, logs). For a Docker volume: `/data`. |
| `CLIPKIT_HOME` | The same, and wins over `CLIPKIT_DATA_DIR` (tests and trial runs use it). |
| `CLIPKIT_VISION` | `onnx` (open networks) or `vision` / `auto` (Apple Vision on a Mac, networks elsewhere). |
| `CLIPKIT_MATTE_MODEL` | `modnet` (default) or `selfie`: which person cut-out network the ONNX path runs. |
| `CLIPKIT_SECRET_STORE` | `keychain` (Mac default), `file` (default elsewhere), `env` (keys only from the environment). |
| `CLIPKIT_SECRETS_PASSPHRASE` | Locks the encrypted key file with a passphrase (see Secrets). |
| `CLIPKIT_<ACCOUNT>_API_KEY`, `CLIPKIT_SECRET_<ACCOUNT>` | A key given in the environment, for any account: `CLIPKIT_ANTHROPIC_API_KEY`, `CLIPKIT_DEEPGRAM_API_KEY`, `CLIPKIT_SECRET_INSTAGRAM_APP_SECRET` (account in capitals, other characters `_`). The variable a service names itself (`DEEPGRAM_API_KEY`) works too. |
| `CLIPKIT_FFMPEG`, `CLIPKIT_FFPROBE`, `CLIPKIT_YTDLP`, `CLIPKIT_NODE`, `CLIPKIT_WHISPER_CLI` | Path of a program, when it is not bundled and not on `PATH`. |
| `CLIPKIT_RESOURCES`, `CLIPKIT_CAPTIONS` | Where the bundled `tools/` and `captions/` are (the Docker image uses `/opt/clipkit`). |

## Inventory

| # | Mac-only thing | Where | Replacement | Status |
| --- | --- | --- | --- | --- |
| 1 | **Apple Vision face finder** (`VNDetectFaceRectanglesRequest`, landmarks) and **text finder** (`VNRecognizeTextRequest`) via `objc2-vision` | `layouts/vision.rs`, used by `layouts/faces.rs` | Faces: the YuNet network already shipped inside the engine (`models/yunet.onnx`, MIT) run with `tract`, plus MediaPipe's two blendshape networks for expressions (already shipped, Apache-2.0). Chosen by `vision::backend()`. Text finding has no replacement: where Vision is absent, `Faces::texts` returns `None` and the gaming gate and the scan skip the "avoid on-screen text" step (the look is drawn as if there were none). | done; text: **Mac only**, falls back |
| 2 | **Apple Vision person segmentation** (`VNGeneratePersonSegmentationRequest`) | `matte/vision.rs`, `matte/mod.rs` | `matte/onnx.rs`: MODNet (Apache-2.0) run with `tract`, fetched on first use, sha256-pinned. Behind the new `matte::Segment` trait; `matte::segmenter(backend, w, h)` picks. | done |
| 3 | **Keychain** (`/usr/bin/security`) for every API key and token | `engine/secrets.rs`; `instagram/secrets.rs` and `autopilot/secrets.rs` now go through it | Environment variables first; saved keys in an encrypted file (`vault.rs`) off a Mac. The `SecretStore` trait of the Instagram crate is unchanged. | done |
| 4 | **VideoToolbox** (`h264_videotoolbox`, `hevc_videotoolbox`) | `export/encode.rs` (probes `ffmpeg -encoders`), `export/plan.rs`, `export/settings.rs`, `studio/copy.rs`, `matte/mod.rs`, `autopilot/media.rs` | Already switched at run time: the plan uses VideoToolbox only when the ffmpeg in use lists it, libx264 otherwise (the same switch the App Store build relies on). Matte encoding now has a third step (`mpeg4`) for an ffmpeg with neither. NVENC/VAAPI: not done (skipped on purpose). | done |
| 5 | **Data folder** `~/Library/Application Support/<name>`, logs `~/Library/Logs/<name>`, exports `~/Movies/<name>` | `paths.rs`, `export/batch.rs` | `paths::home()`: `CLIPKIT_HOME`, then `CLIPKIT_DATA_DIR`, then the system's own place (Mac: unchanged; Linux: `$XDG_DATA_HOME` or `~/.local/share/<name lower case>`; Windows: `%APPDATA%\<name>`). Logs go to `<data>/logs` off a Mac. Exports go to `<data>/exports` when the data folder was chosen, else `~/Videos/<name>`. | done |
| 6 | **Unix file modes** (`0o700` folders, `0o600` key files), `std::os::unix` | `paths.rs`, `process.rs`, `tools.rs`, `intake/ytdlp.rs`, `setup.rs`, ... | `cfg(unix)` gates with no-ops on Windows in `paths.rs`, `process.rs` (`is_executable`, `.exe` lookup), `intake/ytdlp.rs`. Other uses are in tests or in Mac-only code. | done on Linux; **unverified on Windows** (see below) |
| 7 | **Bundled programs** in `Contents/Resources/tools` (node, ffmpeg, ffprobe, whisper-cli, yt-dlp) | `tools.rs`, `process.rs::search_dirs` | Unchanged lookup order, with a new first step: `CLIPKIT_FFMPEG` etc. `PATH` is searched (plus `/usr/local/bin`, `/usr/bin`, `/bin`). The Docker image sets `CLIPKIT_RESOURCES=/opt/clipkit`, which holds the same `tools/` and `captions/` layout. | done |
| 8 | **yt-dlp managed copy**: only `yt-dlp_macos.zip` was downloaded | `intake/ytdlp.rs` | The release asset is picked per system: `yt-dlp_linux.zip`, `yt-dlp_linux_aarch64.zip`, `yt-dlp_win.zip` (program `yt-dlp.exe`). `CLIPKIT_YTDLP` uses a named one as it is. | Linux done; **Windows unverified** (asset layout checked, never run) |
| 9 | **Machine facts**: `sysctl`, `system_profiler`, `ObjC NSProcessInfo.thermalState`, `sysctl kern.memorystatus_vm_pressure_level` | `machine.rs`, `perf.rs` | Off a Mac: cores from `available_parallelism`, memory and CPU name from `/proc`, no thermal state, no memory-pressure reading. "Videos made at once: Auto" then goes by memory (2 at 32 GB or more). | done (Linux); Windows reports cores only |
| 10 | **`ps -axo pid=,ppid=,rss=,pcpu=`** for the load sampler | `perf.rs` | Works with procps on Linux (the Docker image installs it). Not on Windows: the sampler gets nothing and the app runs without load stats. | done on Linux |
| 11 | **`/usr/bin/open -R`** (show the report in Finder), **`open -a Terminal`** (sign-in terminal) | `report.rs`, `setup.rs` | Report: saved, not shown. Terminal: a message with the command to run yourself. | done |
| 12 | **launchd** service for the autopilot, `/Applications/Clipkit.app`, `plutil`, `pbcopy` | `crates/autopilot/src/service.rs`, `main.rs`; `apps/desktop/src-tauri/src/about.rs` | The autopilot crate compiles on Linux but its service installer is launchd only; on a server the web app runs it. | **Mac only** (the autopilot as a service); other lane for the Tauri shell |
| 13 | **Tauri shell** (`apps/desktop/src-tauri`: `/usr/bin/open`, `pbcopy`, Keychain calls through the engine) | `apps/desktop/src-tauri/src/*.rs` | Being replaced by the web server. Not touched here. | **owed** (web-server lane) |
| 14 | **Caption drawing** (Node + `@napi-rs/canvas` native module, the `darwin-arm64` build) | `apps/desktop/scripts/bundle-captions.mjs` | The Docker image bundles the same program with the `linux-x64-gnu` / `linux-arm64-gnu` canvas module from `npm ci`. | done in the image; not run end to end here |
| 15 | **whisper.cpp** built with Metal | `apps/desktop/scripts/tools.json` | Built for the CPU in the Docker image from the same pinned source (`v1.9.5`). Cloud speech (Deepgram) works with a key. | done in the image |
| 16 | **Fonts and sounds** | bundled in the repo | Nothing system-installed is used for captions. | n/a |

## Face and person finding

`vision::backend()` reads `CLIPKIT_VISION`; a Mac uses Apple Vision unless it says `onnx`, every other system uses the networks whatever it says.

| Job | Mac default | Everywhere else (and `CLIPKIT_VISION=onnx`) |
| --- | --- | --- |
| Face boxes and mouth corners | Vision, with YuNet as the second look (when Vision finds none and a face was there a moment ago) | YuNet only |
| Face expression (mouth, eyes) | Vision landmarks, blendshape networks | blendshape networks (as on a Mac) |
| Person matte | Vision `Accurate` | MODNet through tract |
| On-screen text | Vision | not available (skipped) |

I used `tract` (pure-Rust ONNX runtime, already a dependency for YuNet) rather than the `ort` crate: no native library to ship, sign or find on a server or a
PC, the same code path on all three systems, and the face finder already proved it. The cost is speed: tract on a CPU is slower than ONNX Runtime
(see the timings below), so a long clip's matte takes minutes.

### Models

| Model | Used for | Licence | Size | Source | SHA-256 |
| --- | --- | --- | --- | --- | --- |
| YuNet (`yunet.onnx`) | faces | MIT (OpenCV Zoo) | 0.2 MB, **in the repo** (`models/`) | already shipped | n/a |
| MediaPipe face landmarks and blendshapes | expressions | Apache-2.0 (`models/MEDIAPIPE-LICENSE.txt`) | 6.8 MB, **in the repo** | already shipped | n/a |
| MODNet (`modnet.onnx`) | person matte (default) | Apache-2.0 (github.com/ZHKKKe/MODNet; ONNX export by Xenova) | 25.9 MB, **fetched on first use** into `<data>/models/vision/` | `https://huggingface.co/Xenova/modnet/resolve/main/onnx/model.onnx` | `07c308cf0fc7e6e8b2065a12ed7fc07e1de8febb7dc7839d7b7f15dd66584df9` |
| MediaPipe Selfie Segmentation (`mediapipe_selfie_segmentation.onnx`) | person matte, `CLIPKIT_MATTE_MODEL=selfie` (faster, worse) | Apache-2.0 | 0.46 MB, fetched on first use | `https://huggingface.co/onnx-community/mediapipe_selfie_segmentation/resolve/main/onnx/model.onnx` | `3241ac4ad8aa35bdaf33946776db29f7c283a413aa0b0dacb9483594b4531aad` |

A file that does not hash to the pinned value is thrown away and never read. To work offline, put the file in `<data>/models/vision/` under the name above.
RVM (Robust Video Matting) was left out: it is GPL-3.0 and no better for a still speaker.

### Quality: ONNX against Vision, same frames

`cargo run --release -p clipkit-engine --example matte_compare -- frame.jpg ...` writes a matte per backend beside each frame and prints the share of
the picture that is a person, the time, and the intersection-over-union (IoU) with Vision's matte at 50%. Frames: 7 pictures from the sample clips in
`work/samples` (close-up, two people on a boat), the gaming facecam clips, and a wide movie shot. Time includes ffmpeg decoding the picture (about 40 ms).

| Frame | Vision person % | MODNet % (IoU) | Selfie % (IoU) |
| --- | --- | --- | --- |
| close-up, one speaker (720x1280) | 60.9 | 73.0 (0.85) | 74.1 (0.83) |
| two people, boat (720x1280) | 15.1 | 9.6 (0.43) | 15.2 (0.39) |
| gaming facecam, car below (1080x1920) | 17.5 | 23.6 (0.37) | 56.5 (0.32) |
| gaming facecam, car below (1080x1920) | 5.7 | 8.3 (0.65) | 66.2 (0.08) |
| movie close-up (3840x1608) | 34.4 | 35.1 (0.83) | 10.7 (0.33) |
| movie two-shot (3840x1608) | 19.2 | 19.0 (0.91) | 18.9 (0.92) |
| movie wide (3840x1608) | 42.1 | 42.4 (0.97) | 27.9 (0.62) |
| Time per frame (release, M-series) | about 90-220 ms | about 230-290 ms | about 40-50 ms |

What it shows (judged by eye as well as by IoU):

- MODNet is close to Vision on a single clear speaker or a wide shot (IoU 0.83 to 0.97), with a softer edge round hair and a little more bleed into
  what is held in front of the speaker. It is worse on a small second person at the edge (the boat frame) and in a webcam inset next to game footage: there
  it covers the black bar under the inset and part of the game picture (IoU 0.37 and 0.65). Vision is stricter about what is not a person.
- The selfie network is 5 times faster but made for square phone selfies: on a 9:16 frame it squashes the picture and finds "person" in game footage
  (56 to 66% of the frame). It is not the default and is not recommended for clips.
- The matte's "poor frame" test (`judge` / `poor_frame`, written for Vision) is applied unchanged to MODNet's output: a frame it is unsure of is poor and
  the look falls back to the plain caption position, so a bad matte costs the effect, not the clip. That test was tuned on Vision's masks; it has not been
  re-tuned for MODNet (a to-do: a few more podcast frames would settle it).
- Not compared: stability from frame to frame (Vision keeps its earlier masks, the networks run each frame alone), and a whole clip's look.
- Speed: about 5 frames a second on an M-series Mac for MODNet at `MODNET_SIDE = 288`, so a 40 s clip at 30 fps takes about 4 minutes there and longer on
  a slow server CPU. Raising `MODNET_SIDE` makes edges finer and slower.

## Secrets

Order: environment variable (the service's own name, `CLIPKIT_<ACCOUNT>_API_KEY`, `CLIPKIT_SECRET_<ACCOUNT>`), then the store:

- Mac: the Keychain, as before (service `clipkit`; the autopilot's is `clipkit-autopilot`).
- Linux / Windows: `<data>/secrets.enc`, ChaCha20-Poly1305, written whole with a new nonce each time. The key is made from `CLIPKIT_SECRETS_PASSPHRASE`
  (PBKDF2-HMAC-SHA256, 210,000 rounds, random salt in the file) when that is set, otherwise a random key kept in `<data>/secrets.key` (mode 0600). Without a
  passphrase, someone who can read the whole data folder can read the keys; with one, they cannot. The OS keyring (`keyring` crate: Secret Service on Linux,
  Credential Manager on Windows) was not used: Secret Service needs D-Bus, which a container has not. It can be added as a third store behind
  `secrets::Store`.
- `CLIPKIT_SECRET_STORE=env`: nothing is saved; saving says to set the variable.

The Instagram crate's `SecretStore` trait (`Keychain`, `Memory`) is unchanged; `Keychain` is now "the engine's store" and its doc says so.

## Docker and Linux: what was run

`docker/Dockerfile` (multi-stage: Rust build, whisper.cpp build, caption bundle, Node 22 runtime on Debian 13 with ffmpeg, yt-dlp, procps),
`docker/entrypoint.sh` and `docker/compose.yaml`. The image runs `clipkit-server` (crates/server, written by the web-server lane), port 47820, volume
`/data`, `CLIPKIT_DATA_DIR=/data`, `CLIPKIT_VISION=onnx`, as user `clipkit`. `CLIPKIT_HOST` and `CLIPKIT_PORT` are set to `0.0.0.0` and `47820`: the server
must read them (or the `ENV` and `CMD` in the Dockerfile change to what it does read). The entrypoint writes `/data/providers.json` for any of
`CLIPKIT_ANTHROPIC_API_KEY`, `CLIPKIT_OPENAI_API_KEY`, `CLIPKIT_DEEPSEEK_API_KEY`, `CLIPKIT_OPENROUTER_API_KEY` that is set (there is no Claude Code to sign
in to in a container); the keys stay in the environment.

Run on this Mac (Colima, so an **aarch64** Linux; x86_64 was not built):

- `cargo check` of the engine, Instagram and autopilot crates on Linux (Debian 13, Rust 1.100): compiles; warnings from code that only a Mac uses were gated.
- `cargo test --lib --bins` for the three crates on Linux (ffmpeg 7.1, Node from the distribution): engine 1441 passed, 9 failed, Instagram 128 and autopilot 50 passed. The 9:
  six export tests used `h264_videotoolbox` for the *preview* encoder on any system (a real bug: fixed in `export/plan.rs`, so a preview is x264, or MPEG-4 with
  no x264), one test needs a non-root user (it now skips as root), two need the caption program, which a plain Rust container has not (the image has it). The
  fixes were tested on the Mac (1456 engine tests pass) but **not re-run on Linux** after the fix.
- With Debian 12's ffmpeg 5.1, 15 of the engine's sound-mix tests fail ("The sound of the clip could not be made"): the mix needs a newer ffmpeg. The image is
  therefore Debian 13 (ffmpeg 7.1.6). The Mac app ships ffmpeg 9.1; a static 9.1 for Linux, pinned by hash, is the better thing and is not done.
- The image was built with `--build-arg PACKAGE=clipkit-engine --build-arg BIN=clipkit` (the server crate did not exist): all stages build. In that image:
  ffmpeg encodes with libx264, `yt-dlp` runs (the Linux onedir release, checked against the release's SHA2-256SUMS at build), `whisper-cli` runs (whisper.cpp 1.9.5,
  CPU), `@napi-rs/canvas` loads under Node 22 from the caption bundle, `doctor` shows the Anthropic API provider as ready from `CLIPKIT_ANTHROPIC_API_KEY`
  alone, and `keys set` writes `/data/secrets.enc` and `/data/secrets.key` with mode 0600 and no key in the clear. Image size about 1.2 GB.
- The Docker host needs the legacy builder to work too: no BuildKit-only syntax is used (no cache mounts), so it builds without `buildx`.
- `docker compose` was not run (the same image).

## Run end to end on Linux (web-linux branch)

A whole video was made into clips through the web API in the Docker image (aarch64, Debian 13): upload, whisper.cpp speech-to-text, the offline picker, previews,
captions drawn by Node + `@napi-rs/canvas`, export with a face-centred crop on a blurred background, and the MODNet person cut-out with an outline. Stills were
checked by eye. `cargo test --workspace` (without the Tauri shell) passes in Docker (`docker/tests.Dockerfile`). Details, timings and limits: `docs/self-host.md`.
Fixed on the way: the web stage of the image (it read `app.json` and three engine data files), the Linux test container (`--init`, the Tauri shell excluded),
the load sampler's `ps` line in the log, an empty `CLIPKIT_TOKEN` read as a token.

## What has not been checked

- **Windows**: nothing was compiled for it. The engine's `std::os::unix` uses in non-test code are gated or Mac-only, but several tests and some helpers
  (`export/batch.rs` file stamps with `MetadataExt`, `OsStrExt`; `chat/claude.rs` file modes; `process.rs` signal numbers) still use Unix APIs: expect a few
  more gates when someone builds it on Windows.
- `x86_64` Linux (the build host is aarch64; whisper.cpp is built with AVX2 there by flags that were not run).
- A whole clip end to end on Linux with the ONNX matte and a real caption render; a real model reply through the Anthropic OpenAI-compatible endpoint
  (the preset address and model name are from the provider's documentation, not called).
- NVENC / VAAPI hardware encoding (skipped on purpose).
- The matte's stability over time and its tuning for MODNet (above), and its speed on a slow server CPU.
