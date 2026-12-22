# Third-party licences

What Clipkit ships, downloads or builds with, under which licence, and what needs care when the source is released under the **AGPL-3.0-or-later**.
The short notice for the repository is [`THIRD_PARTY_NOTICES`](../../THIRD_PARTY_NOTICES); the one inside the Mac app (shown on its Licences page) is `apps/desktop/src-tauri/notices/THIRD_PARTY_NOTICES.txt`.
Checked on branch `oss-clean`. "Not checked" means I could not verify it from the repository and it needs a human.

## Verdict

No licence in the tree conflicts with the AGPL-3.0. Things that need a decision or an action, most important first:

1. **Mac App Store and the AGPL do not mix.** The App Store's terms add restrictions the AGPL (like the GPL) forbids passing on to users; this is why GPL apps are normally refused or pulled. It is fine for **the copyright holder** to publish their own code there, but not code contributed by other people unless they agree. If the founder still wants the App Store build (the distribution plan says website and App Store), either contributors sign a contributor licence agreement that lets the founder relicense, or the App Store build must come from code the founder alone wrote. Decide before accepting outside pull requests (`CONTRIBUTING.md` currently says contributions are AGPL, which would block it). Also the bundled GPL FFmpeg and x264 (below) could not go in a store build.
2. **FFmpeg is a GPL build, with x264 and x265.** It is run as a separate program (never linked), so the AGPL of Clipkit and the GPL of FFmpeg do not combine into one work; this is "mere aggregation", and GPLv3 and AGPLv3 are explicitly compatible anyway (GPLv3 section 13). Obligations that remain: ship the FFmpeg licence text (done: `licenses/ffmpeg-COPYING.GPLv3.txt`), and **offer the source** of FFmpeg, x264 and the other GPL libraries to anyone who gets the binary (the notice names Martin Riedl's build page and the FFmpeg source tarball; the offer by mail in that notice has no address yet: **add one**). The same applies to a **Docker image** that contains FFmpeg: use a Debian/Ubuntu `ffmpeg` package (the distribution carries the source) rather than a hand-copied binary, and keep the notice in the image. H.264/HEVC encoders are patent-encumbered in some countries; the licence says nothing about that. The engine falls back to the Mac's VideoToolbox encoder when an FFmpeg has no x264 (an LGPL build), which is the way to avoid x264 if that matters.
3. **The Claude Code / Codex "use your subscription" model.** Clipkit drives the user's own `claude` or `codex` program. That is not a licence issue for the code, but the providers' terms for automated use of a consumer subscription were not checked: **read them before advertising it**.
4. **YouTube and Twitch downloading** (yt-dlp) is legal software but against those sites' terms for some uses. Say so in the README ("use it on videos you have the right to use"). Not a licence problem.
5. **Test fixtures with other people's words** (`packages/captions/test/fixtures/*.json`, `crates/engine/tests/fixtures/twitch_comments.json`, `kick_history.json`): see `docs/oss/audit.md`; replace with invented text.
6. **Fonts:** all OFL 1.1, fine. Keep each licence text next to its font (done). Do not sell the fonts on their own.
7. **Twemoji stickers are CC BY 4.0**: attribution is required wherever the pictures are shared; the app's Licences page and `packages/captions/stickers/NOTICE` do it. They are art, not code, and CC BY 4.0 is compatible with distributing alongside AGPL code. Exported videos carry no credit line (CC BY asks for credit where the *pictures* are shared; a video with an emoji sticker burnt in is a borderline case: if you want to be strict, add credit to the project page).

## Programs the app runs (bundled in the Mac app, fetched at build time by `apps/desktop/scripts/fetch-tools.mjs`, pinned with SHA-256 in `scripts/tools.json`)

| Program | Version | Licence | Notes |
|---|---|---|---|
| FFmpeg and ffprobe | 9.1 (static macOS arm64 build by Martin Riedl, ffmpeg.martin-riedl.de) | GPL-3.0 build (`--enable-gpl`, libx264, libx265 and more) | See verdict 2. `check-bundle.mjs` insists on `--enable-gpl` and libx264. The licence text is fetched from the FFmpeg `n9.1` tag and hash-checked. |
| whisper.cpp / ggml (`whisper-cli`) | 1.9.5, built from source with Metal | MIT | Source tarball pinned in `tools.json`. |
| yt-dlp | 2026.10.26 (standalone macOS build) | Unlicense (public domain); the bundled Python and libraries are PSF and others | The app refreshes its own copy daily; the build's third-party licence file is kept in the app. |
| Node.js | 26.13.1 | MIT, with V8, OpenSSL, ICU and others inside it | Runs the caption drawing program. |
| Mozilla CA list (`cacert.pem`) | 2026-11-05, via curl.se | MPL-2.0 | Lets the static FFmpeg open https links. |

## Models and data

| What | Licence | Where it comes from |
|---|---|---|
| Whisper speech models (ggml format) | MIT (OpenAI's weights) | **Downloaded on first use** from `huggingface.co/ggerganov/whisper.cpp`, SHA-256 pinned (`speech/models.rs`). Not in the repository. |
| YuNet face detector `models/yunet.onnx` (228 KB) | MIT | OpenCV Zoo. Built into the engine. |
| MediaPipe Face Landmarker, converted to ONNX: `models/face_landmarks.onnx` (4.7 MB), `face_blendshapes.onnx` (1.8 MB) | Apache-2.0 (`models/MEDIAPIPE-LICENSE.txt`) | Google AI Edge MediaPipe, converted. Apache-2.0 asks that changed files say so: **add a line to `models/MEDIAPIPE-LICENSE.txt` that the files are an ONNX conversion** (the README of the models folder says "converted"; not yet in the licence file). |
| Apple Vision framework | System (part of macOS, not shipped) | Used through `objc2-vision`; no file to credit. |

## Fonts (`packages/captions/fonts`, all SIL OFL 1.1, text in `fonts/licences/`)

Inter (Bold, Medium), Nunito Sans (SemiBold, Bold, ExtraBold), League Gothic, Gelasio (Bold, SemiBold Italic), Great Vibes, Barlow Condensed Light, Quicksand Light, Noto Serif Condensed Bold. Trimmed to Latin (a modification the OFL allows; the folder's README says Great Vibes, Barlow Condensed and Noto Serif have no Reserved Font Name; Quicksand, which has one, is shipped whole. Not checked: the same for the first five families, whose trimmed files keep their names). The Hindi/Hinglish looks use Roman letters only. Origin of each file (Google Fonts) is stated in `fonts/README.md`; the original copyright lines are inside the OFL texts. Not checked: that each OFL text has the right copyright line for its family (the files are named per family).

## Art, sound and other assets in the repository

| What | Licence / origin | Verdict |
|---|---|---|
| `packages/captions/stickers/*.svg` (18 emoji pictures) | Twemoji 15.1.0 (jdecked fork), CC BY 4.0; `LICENSE-CC-BY-4.0.txt` and `NOTICE` are next to them | OK with attribution (verdict 7). Apple and system emoji are deliberately not used. |
| `sounds/sfx/*.wav` (7 sound effects) | Made by `sounds/make_sfx.py` from sine waves and noise, no samples | OK. Covered by the repository's licence (say "AGPL-3.0, or CC0 if you prefer" in `sounds/sfx/README` if you want them reusable; optional). |
| `crates/engine/src/studio/art/head.png` | Our own drawing, made by `packages/captions/scripts/make-head-art.mjs` | OK |
| App icon `apps/desktop/src-tauri/icon-source.png`, `icons/*`, `dmg/background.png` | Drawn by `make-icon.mjs` and `make-dmg-background.mjs`: a placeholder, ours | OK. Replace when a real logo exists. The name "Clipkit" is not a registered mark; check for a clash before a launch (not done). |
| `packages/captions/test/golden/*.png` (200) | Drawn by the caption library in its own tests | OK |
| LUTs, overlays, video effects, stock video | None in the repository (`layouts/overlays.rs` is code that draws a frame, no files) | OK |
| `sounds/music/*` | Founder's music: removed from the public tree | See `audit.md` |
| Private meme sounds | Not bundled | OK |

## Libraries

**Rust** (`cargo metadata`, 633 packages in the lock file, all workspace crates and the Tauri app, including build and test crates):

| Licence (SPDX as declared) | Packages |
|---|---|
| MIT, Apache-2.0, or both (alone or in "OR" pairs) | about 540 |
| Zlib, Unlicense, ISC, BSD-2/3-Clause, 0BSD, CC0, BlueOak-1.0.0, MIT-0 (alone or as a choice) | about 40 |
| Unicode-3.0 (ICU4X data crates) | 18 |
| MPL-2.0 (`cssparser`, `selectors`, `dtoa-short`, `option-ext`, from Tauri's web view stack) | 7 |
| CDLA-Permissive-2.0 (`webpki-roots`, `webpki-root-certs`: Mozilla's CA data) | 3 |
| LGPL-2.1-or-later as one *option* of an "OR" (MIT OR Apache-2.0 OR LGPL-2.1-or-later, 2 packages) | 2 (take the MIT choice) |

No Rust dependency is GPL-only, AGPL, SSPL or proprietary. MPL-2.0 is file-level copyleft and fine with the AGPL. A complete list can be generated with `cargo install cargo-about` or `cargo license`; do that for each release and ship the result. The engine's crates `rusqlite` (bundled SQLite, public domain) and `tract-onnx` (MIT/Apache-2.0) are the heaviest.

**npm** (from the lock files):

| Package set | Packages | Licences |
|---|---|---|
| `apps/desktop` (React 19, Vite, Vitest, Tauri API; dev tools included) | 245 | MIT (208), ISC (7), Apache-2.0 and "Apache-2.0 OR MIT" (18), BSD-2/3 (4), BlueOak-1.0.0 (3, `lru-cache`), MIT-0 (2), CC-BY-4.0 (`caniuse-lite`, data only, dev tool), CC0-1.0 (`mdn-data`, dev tool) |
| `packages/captions` (`@napi-rs/canvas`, `puppeteer-core`, TypeScript) | 40 | MIT (30), Apache-2.0 (5), ISC (4), BSD-3-Clause (1) |

Only `react`, `react-dom` and the `@tauri-apps/*` packages end up in the app's page; the rest are build and test tools. `@napi-rs/canvas` (MIT) brings Skia (BSD-3-Clause) into the caption program, as the app notice says.

**Python** (`prototype/`, reference only, not shipped): `uv.lock` was not audited; it is not part of any build.

## Not checked

- The licences of the **transitive** pieces inside the Martin Riedl FFmpeg build beyond what `ffmpeg -buildconf` states.
- The exact copyright lines in each font's OFL text.
- Provider terms (Anthropic, OpenAI, Deepgram, Meta, YouTube, Twitch).
- Trademark clearance of the name "Clipkit".
