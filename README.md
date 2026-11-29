# Klipit

Turns a long video into scored, captioned vertical clips on your own Mac, using the
Claude Code or Codex subscription you already pay for. "Klipit" and "clipkit" are
working names.

## Layout

| Folder | What it holds |
|---|---|
| `crates/engine` | The back end, in Rust. Builds the `clipkit` command, and holds what the app asks of it: the library (`library.rs`), the job runner (`runner.rs`), the Results view (`results.rs`) and changes to finished clips (`adjust.rs`). |
| `apps/desktop` | The Mac app (Tauri v2, with a React + TypeScript front end). A window around the engine: first-launch Setup, Home, Results, Library (speech models), Settings. |
| `app.json` | The product's name, in one place: the display name, the bundle id and the folder name. See "The app" below. |
| `packages/captions` | The caption library, in TypeScript: draws captions and hook titles for the editor's preview and for the export. |
| `prototype` | The Python prototype the engine is being ported from. Reference only. |
| `examples` | Clip files produced by the prototype on four test videos. |
| `models` | The YuNet face model (MIT licence, from OpenCV Zoo) and the MediaPipe face landmark and blendshape models, converted to ONNX (Apache-2.0, `MEDIAPIPE-LICENSE.txt`). Both are built into the engine. |
| `sounds` | The starter sound library: seven sound effects made by code (`make_sfx.py`, no recordings, no licences) and `sfx/labels.json`, which gives each its name, kind and loudness. |

## Build and test

```sh
cargo test
cargo build --release
./target/release/clipkit doctor                      # which models are ready
./target/release/clipkit fetch <link or file>        # a video's details and sound
./target/release/clipkit models                      # the speech models
./target/release/clipkit models download whisper-turbo-compressed
./target/release/clipkit transcribe <link or file>   # every word, with its time
./target/release/clipkit moments <link or file> --type gaming   # the parts worth reading closely (after transcribe)
./target/release/clipkit clips <link or file>        # a clip file for each best pick (after picking)
./target/release/clipkit layouts <link or file>      # crops, safe zones and zooms in each clip file (after clips)
./target/release/clipkit captions <link or file>     # caption pictures and times for each clip (after layouts)
./target/release/clipkit sounds <link or file>       # plan each clip's sound effects (after clips); --mix <folder> writes tracks to listen to
./target/release/clipkit effects <link, file or video folder> <clip> add zoom 12.3 13.1   # effects on a clip (after clips; off until added): zoom push_in shake flash whip emphasis sticker progress_bar look; also cut, list, remove, undo, apply <file.json>
./target/release/clipkit music <link, file or video folder> <clip> set slowed-night --level -6   # a music bed under the voice (off until set): ducked by the voice, ends on the music; also clear, list (also prints the music folder's songs and each clip's song card), beats <track>; any sound file works as the track
./target/release/clipkit music <video folder> all auto   # music for every clip by its mood (hype, inspiring, emotional, serious, chill, funny): a song of your music folder for each (the `music_folder` setting in settings.json, or "My music folder" in Settings: audio files plus an optional `tracks.json`; with no folder there is no music, and the beds in sounds/music are never chosen; `scripts/music-folder-pack.sh` makes a folder of the liked songs from a bigger library), different songs for different clips, its drop on the clip's strongest line, the bed lower under emotional and serious lines; `--mood emotional` forces one. A final export has the song under the voice (`--music with`, the default; -14 LUFS) or, with `--music clean`, is the voice alone and has " (clean)" at the end of its name; either way a `<title> - song.txt` next to it says which song to add in Instagram, where to start it and how loud. A preview export always has the bed (when the clip has one)
./target/release/clipkit export <link or file>       # the finished MP4 of each clip, best first (after captions); --mode preview|final, --music with|clean, --size 720|1080|2160, --out <folder>
./target/release/clipkit cover <link, file or video folder>   # the Instagram cover of each clip (1080 x 1920 JPG): a sharp frame of the source video cropped round the speaker's face, the hook in big League Gothic capitals over it (key word yellow, inside the 4:5 grid crop); `--clip`, `--out <folder>`. A final export writes `<title> - cover.jpg` next to each video
./target/release/clipkit post <link, file or video folder>    # the Instagram post caption of each clip that has none (hook line, what the clip says, a call to action, credit, hashtags; "Not medical advice" for health), one request to your model; `make` does it too, a final export writes `<title> - caption.txt`, and the chat editor changes it (`set_post`)
./target/release/clipkit make <link or file>         # everything above in order, from a link to finished clips; carries on from where it stopped
./target/release/clipkit keys set deepgram           # save your own cloud speech key
./target/release/clipkit transcribe <link or file> --model deepgram
```

The app is self-contained: ffmpeg, ffprobe, whisper-cli, yt-dlp and the Node that draws captions all ship inside it (see
"The app" below). The engine finds each in one place (`crates/engine/src/tools.rs`): the app's `Resources` folder first
(next to the running program, or the folder in `CLIPKIT_RESOURCES`), then `tools` in `CLIPKIT_HOME` (where the managed copy
of yt-dlp lives; yt-dlp is a folder, `tools/yt-dlp/yt-dlp`), then the programs on the Mac, so the plain `clipkit` command in development still works with
`brew install ffmpeg whisper-cpp` (and a debug build also knows the folder `npm run fetch-tools` fills).
`CLIPKIT_BUNDLED_ONLY=1` turns that last step off, to prove that nothing depends on what is installed on the Mac.
Cloud speech (Deepgram) is optional and uses your own key, kept in the Mac's Keychain.

Links work for YouTube and Twitch (anything yt-dlp can open is tried, but these two are the ones that are tested). On Twitch that
is a past broadcast or highlight (`twitch.tv/videos/<id>`, folder `twitch-<id>`) and a clip (`clips.twitch.tv/<slug>` or
`twitch.tv/<channel>/clip/<slug>`, folder `twitch-clip-<id>`); see `intake/twitch.rs`. Twitch has no captions of its own, so the
transcript is always made by the speech model. A Twitch clip says no frame rate, which is read from the first part downloaded.
A highlight (cut out of an earlier broadcast) can hand back a part a minute off the time asked for: a part is found by its sound
within 15 s, then 5 minutes, and when it is not where it is needed it is asked for again where it will land right (up to 3 times).
The Podcast / Gaming guess for Twitch is gaming unless the title or the category (Just Chatting, Talk Shows & Podcasts, IRL, Music...;
for a broadcast, the category that fills most of it) says people are talking. A video for subscribers only is refused with a plain
message, and so is a channel link (its live stream: "live streams aren't supported yet"), which is refused without any request.
Set `CLIPKIT_HOME` to keep its files somewhere other than
`~/Library/Application Support/Clipkit`.

Picking (`pick`) also has the model mark, in the same request as the clip itself, the words worth highlighting (one or
two for each sentence, up to the model's judgement) and up to three punchlines with a kind (`punchline`, `bust` or
`reveal`). Only words that really are in the clip's sentences are kept. `clips` puts the words into `captions.keywords`
(the bold style's yellow word and glow's big word) and the punchlines, with their times, on the scorecard (for the
sound effects). Picks made before this have neither: `clips` says so, and `clipkit pick` run again asks the model again.

`clips` cleans each pick by the video's content type (the one its picks were made for).
A podcast has pauses over 1.2 s cut; gaming keeps its pauses, since silence is often the
play, and only fillers ("um", "uh") are cut. A clip that is under 20 s after cleanup is
kept, flagged `TOO SHORT` in the output and given a `length_note` on its scorecard. The
numbers live in `crates/engine/src/clips/settings.json` (per content type), and a file
named `clip-settings.json` in `CLIPKIT_HOME` replaces it.

`layouts` decides how each clip fills the vertical frame. It downloads the clip parts it needs, scans
each clip once for camera cuts and faces (Apple's Vision framework, part of macOS, with the YuNet model, built into the
engine and run in Rust, for the faces Vision misses, and the MediaPipe face models, also built in and run in Rust with `tract`, for how each
face moves (smile, jaw, eyebrows); the scan is saved in the video's `layout-scans` folder), planning each
clip as soon as its part has arrived while the other parts are still downloading, and writes a plan into the clip file: `parts` (a
layout, its crops and who is talking, starting on the exact frame of a camera cut), `layout_settings`
(where each piece goes on the 1080 x 1920 frame and the safe zones for the title and captions) and
`zooms` that hide the jump cuts. Podcasts get speaker focus, gaming gets facecam above gameplay, and
anything it cannot show cleanly (no face, nobody clearly talking, a crop that would be blown up too far)
falls back to full frame on blur, with the reason printed. A podcast close-up with no room under the face stays a
close-up: the captions go as low as the bottom margin and the title sits just above them, slightly over the chin. For gaming the
streamer's camera is found per clip; if there is no clean one, the clip is shown on blur and the
command asks for a box: put it under `layout_settings.facecam_above_gameplay.facecam` with
`"confirmed": true` and run `layouts` again, and it is used as it is. `--layout <name>` uses one layout
for every clip. The numbers (enlargement limits, zoom, face sizes, speaker rules) live in
`crates/engine/src/layouts/settings.json`; a file named `layout-settings.json` in `CLIPKIT_HOME` replaces it.
`cargo test --release --test ground_truth -- --ignored --nocapture` checks the layouts against the test
videos' hand-measured boxes and speakers (needs them in `CLIPKIT_HOME`).

`captions` draws each clip's captions and hook title (the style in its clip file: `speaker_colour`,
`plain`, `bold`, `minimal` or `glow`) as a transparent 1080 x 1920 picture for each time the text changes, plus a
list of when each is on screen, into the video's `captions/<clip>` folder. `clips` starts a podcast clip in
`speaker_colour` and a gaming clip in `bold`; `--style` draws every clip in another style. The drawing is
the TypeScript library in `packages/captions`, which the editor's live preview will use too; run `npm install`
there once; the app runs it with its own Node, bundled into one script (see "What is bundled"), and a development build
runs the sources with the Node on the Mac. `CLIPKIT_CAPTIONS` points the engine at another copy of it. Your own styles go in `caption-styles` in `CLIPKIT_HOME`, one JSON file each (see
`packages/captions/README.md`). Layouts have to be planned first: the title and captions go in the safe zones
`layouts` wrote.

`sounds` puts short sound effects on the moments that matter and writes the cues into each clip file (`sounds.cues`:
which sound, when, how loud), so the editor can show and move them. The rules are a data file
(`crates/engine/src/sounds/rules.json`; `sound-rules.json` in `CLIPKIT_HOME` replaces it): a hit as the clip
opens, a whoosh over each jump cut, a soft pop on every third highlighted caption word, a sound on each
punchline the model marked in picking (boom for a punchline, fail for a bust, ding for a reveal), a riser that
ends exactly on the biggest of those, and at least 0.6 s between sounds, with the model's own moments winning over
the automatic ones. A cue added by hand (`--add boom@12.5 --clip <name>`) is never moved or thinned out, and
`--remove <number>` takes one away. The library is a folder of sound files and a `labels.json` (name, file, kind,
loudness: where the sound's loudest point lands, in dB below full scale); put your own in a folder called `sounds`
in `CLIPKIT_HOME` and it replaces the starter set. For the export, the voice is levelled to -14 LUFS first, the
sounds are added on top, and the sum is held at -14 LUFS under a limiter. **Sounds are off in every clip
(`sounds.on`) until you turn them on** with `--on`, because the levels need listening to: `--mix <folder>` writes
each clip's sound track with its sounds (`--plain` for the voice alone, `--wav` for .wav instead of .m4a) and prints
its measured loudness. `--volume` is one volume for all the sounds of a clip. Export is a later phase; it calls
`sounds::mix_for_export`.

`export` turns each clip file into the finished video: an MP4 at the source's frame rate and colour tags, 1080 x 1920 unless
`--size` says otherwise (see "Export sizes" below). One
ffmpeg run does everything (`crates/engine/src/export`): it cuts the kept parts on whole frames, crops and resizes each
part for its layout with Lanczos, stacks the panels (facecam above gameplay, the picture on a blurred copy of itself, the
band on black), applies the zooms, lays the caption pictures over it and adds the sound track that `sounds::mix_for_export`
makes (the voice at -14 LUFS, the sounds on top only where `sounds.on` is set). `--mode preview` uses the Mac's hardware
encoder (about 3 to 8 times faster than playback, for a quick look); `--mode final` (the default) uses x264 at CRF 15 with
the `slow` preset and 256 kbit/s sound. The numbers live in `crates/engine/src/export/settings.json`; `export-settings.json`
in `CLIPKIT_HOME` replaces it. An ffmpeg without x264 (an LGPL build) makes Final with VideoToolbox at 24 Mbit/s instead.
The clips are made best score first, each named from its hook title in `--out` (`~/Movies/Clipkit/<the video's title>` when
not given; `(preview)` is added to a preview's name, `(clean)` to a clean export's, and a number to a title another clip already has). What each file was
made from (clip file, caption pictures, sounds, picture, settings) is fingerprinted in the video's `exports` folder, so
running it again renders only the clips that changed, and a clip whose only change is its title is renamed. After every
render the file is measured and the result recorded: 1080 x 1920, the source frame rate, the number of frames and the length
(within one frame of the clip file), a sound track present and within 1 LU of -14 LUFS; a file that fails says why and the
command ends with an error. The cut and the sound are on the same frames: the kept parts are moved onto whole frames before
the sound is cut (`export::aligned`), so picture and sound never drift apart over many cuts. The export itself
(`export::render`) takes a clip file, the picture, the caption folder and a sound track and makes an MP4 and a check report;
it can be stopped from another thread (`Cancel`) and reports progress frame by frame (`Progress`), which `clipkit export`
prints. Only `export::batch` knows about the other phases.

`make <link or file>` runs fetch, transcript, moments, pick, clips, layouts, captions, sounds and export in order. Each phase's
result is kept, and `make` reuses it: a transcript, picks and clip files that are there are not made again (so an unchanged
video costs no model calls), layouts are planned only for clips that have none, captions are drawn only for clips whose
text or layout changed, and the export renders only the clips that changed. Stop it at any point (Ctrl-C) and run it again:
it carries on from where it was. It takes the options of the phases it runs (`--type`, `--model`, `--instruction`, `--count`,
`--layout`, `--style`, `--mode`, `--out`, `--sounds` to turn the sounds on, `--clip`, `--force`).

**Effects.** A clip file can carry a list of effects (`clips/effects.rs`): `{kind, start, end, strength, params, source}`, with
times in seconds of the source video like everything else in the file, so cutting something out moves them along with the
words and sounds. A clip with none is written and rendered exactly as before. They are off until someone adds one:
`clipkit effects <video> <clip> add zoom 12.3 13.1` (seconds into the clip; `--source` for the source video's seconds),
`add flash 20`, `add sticker 8 --set emoji=fire --sfx pop`, `add progress_bar`, `look warm|cool|punchy|bw|film`,
`cut 12.4 12.9`, `list`, `remove 2`, `undo`, `apply effects.json`. Each change is one edit with a step on the clip file
(`ClipFile::add_effect`, `remove_effect`, `replace_effects`, `replace_effects_from(Auto, ..)`, `set_look`, `cut_range`), so it
can be undone and a future editor calls the same functions. A cut is not in the list: it changes the kept parts and the
cuts between them (its reason, `hand` or `pause`, says who made it). Zoom, push-in, shake and whip are `perspective`
filters, a flash is `eq`, a look is a chain of YUV filters (`lutyuv`, `eq`, `vignette`), the progress bar is an
overlay, each on only for its own stretch, in the same single ffmpeg pass (`export/effects.rs`; the numbers and the looks are
in `export/settings.json`). Emphasis (a word pops and takes a colour) and stickers (Twemoji pictures, CC BY 4.0, in
`packages/captions/stickers`, see its `NOTICE`) are drawn by the captions library from the same list. A sound hook (`sfx`
setting, a name from the sound library) plays with the effect through the sound mix whether or not the clip's sounds are on.

**Styles (recipes).** `clipkit style <video folder> <clip|all> apply podcast_punch|title_bar_podcast|dark_one_word [--handle @you] [--logo /path.png]
[--title "text"] [--emoji skull]` puts a whole look from the reel study (`research/`) on a clip in one edit (`recipes/`), and `list` shows the
presets. A preset is a data file (`recipes/presets/*.json`; your own in `style-presets/` of the Clipkit home folder add presets or replace those of the
same name, and `style-presets/openings.json` adds openings) that sets the layout (`band_on_black` is the letterbox on black, the new
`full_frame_on_dark` is the clip over a darkened copy of itself), the caption style, mode and place, the title (the caption style's, none, or a bar
for the whole clip), a colour look (`dark` is new), an opening (`novxy`, `ventormen` and `glazemind` vertical opens, `scale_up`, `fade_up`), a fade out
and an end card (a handle drawn by the captions library, or a logo file; 1 to 2.4 s on black, cutting in at once with its content fading in; a hard cut
to black is a card with nothing on it), effects (the rules' own, `source: auto`) and a `music` slot that nothing reads yet. What the clip keeps of it is
`recipe` on the clip file (`clips/recipe.rs`): the captions library reads its caption mode (`word`: one to three words that swap with each spoken word,
no pop), place (`middle`, `top`, `bottom`, `beside` the face) and title bar; the export (`export/reveal.rs`) reads the opening and the ending. A clip with no
recipe is drawn and rendered exactly as it was. Applying is one step on the clip file, so `clipkit effects <video> <clip> undo` takes it back. A hard
one-frame white cut is `add flash 5 --set mode=cut` (`frames=2` for two).

**Export sizes.** `--size 720` (720 x 1280), `--size 1080` (1080 x 1920, the default) or `--size 2160` (2160 x 3840, "4K"), on
`export` and `make`. A video offers only the sizes its picture can fill, judged by the shorter side of its picture with a
5% allowance (so a 1920 x 1038 video is 1080p): a 720p video offers 720p only, a 1080p one 720p and 1080p, a 4K one all three, a
1440p one 720p and 1080p (a 1440p picture would be blown up 1.5 times to fill 4K). The smallest, 720p, is always offered. The
list is `export::available_sizes(&info)` (what the app's size picker will call); `clipkit fetch` and `clipkit export` print it,
and `make` prints it after fetching. With no `--size`, a video that cannot do 1080p is exported at the biggest size it can; a
size it does not offer is refused at once (before any download, model call or render) with the sizes it does offer. Nothing is
planned again for a size: the layouts, safe zones and caption pictures are made on the 1080 x 1920 frame and scaled when the
video is rendered (placements by their edges, so pieces that touch still touch; the crops are in pixels of the video, so
their enlargement is the same at every size and the phase 6 limits still hold; caption pictures with their colours weighted by
opacity so letters get no dark fringe). The picture is downloaded at up to 1080 high for `layouts` as before; only an export
that asks for a size the downloaded picture is too small for downloads more, so **4K is downloaded only when 4K is asked
for**. A smaller size is cut from the downloaded picture. The check after each render uses the chosen size. Files at another
size than 1080p have it in their name (`Title (720p).mp4`, `Title (4K).mp4`), and each size has its own record in the `exports`
folder, so exporting at one size leaves the others as they are. Bitrates (the preview mode's and the no-x264 fallback) are for
1080 x 1920 and scale with the number of pixels.

The captions library's tests: `cd packages/captions && npm install && npm test`.

The prototype's own tests: `cd prototype && uv run pytest`.

## The app

`apps/desktop` is the Mac app: a Tauri v2 window with a React + TypeScript front end (Vite). The front end only draws and
asks; the engine (`crates/engine`) does everything, called as a library from the Tauri commands in
`apps/desktop/src-tauri/src/commands.rs`. Slow work (a model download, a video) runs on its own thread and reports back on
one event channel (`engine`, see `events.rs`). The front end's only view of the engine is the `Bridge` interface
(`apps/desktop/src/bridge/types.ts`); the same interface has a mock (`bridge/mock.ts`) that the front end's tests and
`npm run dev:web` use.

Node and npm and the Rust toolchain are needed. Once: `cd apps/desktop && npm install` (and `npm install` in
`packages/captions`, which the engine runs).

```sh
cd apps/desktop
npm run tauri:dev      # the app in a window, reloading as the front end changes
npm run tauri:build    # fetches and signs the bundled programs, builds, and puts Clipkit.dmg (the installer), Clipkit.app, Clipkit.zip and update/ (for the updater) in work/app; see "Installing and updating"
npm run fetch-tools    # only the bundled programs (tauri:dev and tauri:build run it first; it does nothing for what is already there)
npm run check:bundle   # [path to Clipkit.app]: runs each bundled program from a bare environment, and compares the caption pixels
                       # (and `Clipkit.app/Contents/MacOS/clipkit-desktop --self-check` says where the app found each program)
npm run dev:web        # just the front end in a browser, on the mock engine: ?scenario=fresh|signed_out|at_limit|none|key_saved|downloading|paused|failed|ready&screen=setup|library|settings
npm test               # the front end's tests
```

**What is bundled.** A fresh Mac with Apple silicon needs nothing installed but Claude Code or Codex. The programs are not in
git: `scripts/fetch-tools.mjs` downloads pinned versions (`scripts/tools.json`: version, link and SHA-256 of each) into
`src-tauri/resources` (gitignored), makes them executable and signs them ad hoc (`codesign -s -`), and
`scripts/bundle-captions.mjs` makes the caption program. `tauri.bundle.conf.json` (used only by `tauri:build`, so
`cargo test` needs none of it) puts them in the app's `Contents/Resources`:

| Where in `Resources` | What | How |
|---|---|---|
| `tools/node` | Node 26.13.1 (arm64), runs the caption program | nodejs.org's own build, local symbols stripped |
| `captions/` | the caption program: `src/cli.mjs` (the TypeScript, bundled by esbuild into one file), `fonts`, `styles`, and `node_modules/@napi-rs/canvas*` (the drawing library and its `.node` file) | same pixels as development: `check:bundle` compares them |
| `tools/ffmpeg`, `tools/ffprobe` | FFmpeg 9.1, a static GPL build with libx264 and VideoToolbox | Martin Riedl's build (ffmpeg.martin-riedl.de); VideoToolbox is what the previews use, x264 the finished videos |
| `tools/whisper-cli` | whisper.cpp 1.9.5, static, Metal shaders inside | built from the pinned source by `fetch-tools` (whisper.cpp publishes no Mac program), so the Mac that builds Clipkit needs `brew install cmake` and the Xcode command line tools. The speech model is not bundled: it is downloaded on first use |
| `tools/yt-dlp/` | yt-dlp 2026.10.26, the standalone Mac program (no Python), the "onedir" build: a folder with the program and its libraries, arm64 only, about 44 MB. (The one-file build unpacks itself on every start, which took ten seconds per call; this one starts in 0.2 s.) | on first use the folder is copied into `CLIPKIT_HOME/tools` and, once a day, replaced by the newest release when that is newer (downloaded and checked against the release's `SHA2-256SUMS`; the onedir build cannot update itself with `-U`); a newer app replaces an older kept copy. Parts of a video are downloaded three at a time. It is given the bundled ffmpeg (`--ffmpeg-location`) and the bundled Node (`--js-runtimes`, which YouTube needs for its video links) |
| `THIRD_PARTY_NOTICES.txt`, `licenses/` | the licences (FFmpeg is GPL v3, the rest MIT, Unlicense or SIL OFL) and where to get the source | `src-tauri/notices/` |

To update a program, change its version, link and SHA-256 together in `scripts/tools.json` (and `notices/`), then
`npm run fetch-tools`. The app is about 345 MB (160 MB zipped, a 170 MB .dmg), mostly the two copies of ffmpeg and Node. The front end,
the engine (with the YuNet and MediaPipe face models and the starter sounds built into it), the caption fonts and these programs are all inside it; the
speech model is not (downloaded on first use).

**Installing and updating (Phase 13).** Apple silicon only for now. Everything is in `apps/desktop/scripts` and `docs/RELEASING.md`
(what the founder has to buy and set up, and how to publish a version).

- *The build* (`npm run tauri:build`, `scripts/build-app.mjs`): fetches the programs, signs each one inside out (`sign-tools.mjs`),
  has Tauri build and sign the app and the update archive, makes the .dmg (`make-dmg.mjs`: the window with the app, an arrow and the
  Applications shortcut, laid out with dmgbuild because Tauri's own step scripts Finder, which needs a person at the Mac), checks the
  app from a bare environment and puts everything in `work/app` (`finish-app.mjs`). `--out`, `--version` and `--config` change where it
  goes, the version and the Tauri config (the updater test uses them).
- *Signing*: ad hoc (runs on any Apple-silicon Mac, but the first open takes "Open Anyway", see `site/download/index.html`) unless
  `APPLE_SIGNING_IDENTITY` is set; then every program gets the hardened runtime and Apple's timestamp (Node and yt-dlp get the
  entitlements in `scripts/entitlements-tools.plist`; without them they do not start), the app and .dmg are notarised and stapled when
  `APPLE_ID`/`APPLE_PASSWORD`/`APPLE_TEAM_ID` (or an API key) are set too. **The real-certificate path is untested: it needs the founder's
  Apple account.** `--hardened` tries the hardened runtime with an ad hoc signature.
- *Automatic updates* (`src-tauri/src/updates.rs`, Tauri's updater plugin): a few seconds after opening and every six hours the app reads
  the feed (`plugins.updater.endpoints`, GitHub Releases' `latest.json`), downloads a newer version quietly, checks its signature against
  the public key in `tauri.conf.json`, and shows "Restart to update" (Settings → About has "Check for updates"). The private key is
  `~/.clipkit-secrets/updater.key` (outside the repo; back it up). Nothing is published by the build. `node scripts/test-update.mjs` proves
  it on this Mac: builds 0.1.0 and 0.1.1, serves 0.1.1 from a local server (a config overlay, never in the shipped app), and watches 0.1.0
  update itself and restart.
- *Licences* (Settings → About → Licences): every bundled program and its licence, read from `THIRD_PARTY_NOTICES.txt` in the app
  (`notices.rs`).
- *Stats* (`stats.rs`): one line for each finished job in `stats.jsonl` in the home folder (kind, outcome, video length, each step's time,
  clip and export counts and size, speech source, thinking model; never a name, link or any text). Settings → About → "Copy my stats"
  puts a plain-text summary on the clipboard for testers. It watches the runner's events from outside (`Collector::observe`).
- *The download page*: `site/download/index.html`, static, not deployed anywhere.
- *Clean-Mac test*: `node scripts/clean-mac-test.mjs` installs from the .dmg into a scratch Applications folder and runs the app with a
  new home, `env -i`, `CLIPKIT_BUNDLED_ONLY=1`: `--self-check`, first launch, and one podcast from link to a finished clip. A real new macOS
  user account is the better test (a morning step in `docs/RELEASING.md`).
- `CLIPKIT_NO_UPDATE_CHECK=1` turns the automatic check off.

**The name.** "Clipkit" is a working name. The display name, the bundle id and the folder name (Application Support and
Movies) are in `app.json` and nowhere else: the engine reads it at compile time (`brand.rs`), the front end through Vite, and
`npm run tauri ...` writes it into `tauri.conf.json` (`scripts/sync-name.mjs`) before Tauri starts. Renaming is a one-line
change there. (The Keychain service stays `clipkit`, so saved keys survive a rename.)

**Files on the Mac.** `~/Library/Application Support/<folder>` (or `CLIPKIT_HOME`) holds `settings.json`, `models/speech`
and `videos/<each video's work folder>`; made when the app opens (`paths::ensure_folders`). Finished videos go to
`~/Movies/<folder>/<title>` unless the export folder is changed in Settings. Settings (`settings.rs`) are the person's
choices: which speech and thinking model, the export folder, sounds on and their volume, and whether Setup is done. The
engine already follows the two model choices (`speech::sources::default_source`, `model::default_provider`).

**Setup** (first launch only) has two lines that each get a tick. *Speech model*: add a Deepgram key (saved to the Keychain
and checked with Deepgram at once) or download Whisper (nothing downloads unless chosen; a bar with the minutes left, Pause,
and Resume, which carries on from the partial file). *Thinking model*: Claude Code, else Codex, else an API key, in the
engine's own order (`setup::check_thinking`). Because being signed in says nothing about the plan having run out, the check also
asks the model one tiny question ("at its limit" is only known that way). Not installed, signed out and at the limit each
show their own steps; "Open sign-in" opens Terminal with the sign-in command running (`setup::open_sign_in`); "Check again"
runs the check again. Every error is shown the same way (`ErrorNotice`): the engine's `Problem` as a short message, what to do,
and a Details link for the technical text.

**Home and Results.** Home is where a video starts: a box for a link and an area to drop (or choose) a file, the Podcast / Gaming
switch (set from the app's guess, `guess.rs`: the site's category, title, channel and tags, no model), How many clips (Auto, 3, 5,
10, All; "All" asks for about a clip for each minute), More options (clip length, part of the video, a typed instruction, layout,
caption style, cleanup, sounds) and the list of past videos. **Find clips** is a job. Results shows its four steps (download,
transcript, picking, rendering) with minutes left, the transcript as it arrives, and for gaming a frame with the facecam box to
confirm, drag, draw, or give up on ("use full frame on blur"). The run does not wait for the answer: the clips are first made with
the camera the engine found, and an answer re-plans and re-renders them. As each clip's preview is rendered (Mac hardware encoder, in
the video's `previews` folder) its card appears, best first: playable preview, hook title, score, kind, one-line reason, the five
scores on click, a tick (clips at 7 or above start ticked, later choices are kept), "Check captions" when words in it are doubtful,
and nothing to edit (the editor is not in this version). Filters by kind and lowest score, "Show more clips" (makes the next five of the
picks that were not clips), and "Change the look of all clips" (layout, caption style, sounds on/off and volume, music on/off) which draws and renders
again without asking the model. **Export selected** asks for a size (only those the video can do, 1080p unless it cannot) and makes the
finished files in the export folder from Settings, in a folder named for the video. Finding a video again with other picks (another kind of video, instruction or length) replaces its clips: the old clip files, caption
pictures, previews and records are removed (`adjust::drop_clips_except`), never the finished videos in the export folder.

**The library** (`library.rs`) is `library.db` (SQLite) in the home folder: every video (title, link, kind, state), its clips (title,
score, ticked, preview, exported files) and every job with what was asked. A past video reopens from it and its clip files, with no new
transcript and no model call. Clip files in the video's work folder stay the source of everything else about a clip.

**The job runner** (`runner.rs`) runs one job at a time, in order: find clips (the nine phases of `make`), restyle, show more clips, set
the camera, export. It reports with events (`job` with the four steps, `clip`, `transcript`, `camera`) and a job can be cancelled (a
running one stops at the next safe point: between phases and between clips; a download or a transcription in progress is finished
first). Each job is written to the library when asked, so one that was running when the app was closed goes back in the line at the next
start and carries on from the step it had got to, since every phase keeps what it made. The window's Tauri commands
(`src-tauri/src/commands.rs`) are a few lines each over the runner and the library. A Mac notification says when a video's clips are ready.

**Test hooks** (for trying the app without touching a real sign-in or key):

| Variable | What it does |
|---|---|
| `CLIPKIT_HOME` | Keeps the app's files in another folder, so a test starts as a first launch. |
| `CLIPKIT_KEYCHAIN_SERVICE` | Keeps keys under another Keychain service, so a test never touches the real ones. |
| `CLIPKIT_SIMULATE_CLAUDE` / `CLIPKIT_SIMULATE_CODEX` | `not_installed`, `not_signed_in`, `at_limit` or `ready`: the check acts as if that program were in that state. Can be the path of a file that holds the word, read again at every check, so "signing in" is changing the file. "Open sign-in" then runs nothing real. |
| `CLIPKIT_SIMULATE_DOWNLOAD` | `blocked`: every link is refused the way YouTube refuses a robot ("YouTube blocked this download."), with no request made. |
| `CLIPKIT_MODEL_SOURCE` | Where speech models are downloaded from instead of Hugging Face (what comes from Hugging Face is checked against a pinned SHA-256; from here it is not: development only). `node apps/desktop/scripts/model-server.mjs` is a slow local one that can cut the connection on purpose (`--cut-after MB`, or `curl -X POST localhost:8765/cut`). |
