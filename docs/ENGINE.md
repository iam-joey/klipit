# Clipkit: engine and developer notes

Turns a long video into scored, captioned vertical clips on your own computer, using the
Claude Code or Codex subscription you already pay for. This file is the developer reference;
the project README is `../README.md`. Anything below about music (the music folder, songs, the song card)
describes the `private-music` cargo feature, which the public build does not have.

## Layout

| Folder | What it holds |
|---|---|
| `crates/engine` | The back end, in Rust. Builds the `clipkit` command, and holds what the app asks of it: the library (`library.rs`), the job runner (`runner.rs`), the Results view (`results.rs`) and changes to finished clips (`adjust.rs`). |
| `crates/app`, `crates/server`, `crates/cloud` | The app core (the command table), `clipkit-server` (HTTP API + the web UI) and `clipkit-cloud` (the multi-user gateway). |
| `apps/web` | The website's screens (React + TypeScript): first-launch Setup, Home, Results, Library (speech models), Settings. |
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

## Cloud speech, two-model picking and cost

- **Speech:** with a Groq key, English goes to Groq (`speech/groq.rs`: pieces sent in parallel); Hindi and Hinglish go to Deepgram when its key is saved too. See `docs/integrations/`.
- **Picking through OpenRouter:** a cheap model reads every window in parallel, the strong one judges only the proposals (`picks/scout.rs`, `model/tiers.rs`). Settings are listed in `docs/integrations/openrouter.md`.
- **Saved answers:** kept by a hash of the question (`model/cache.rs`), so the same video picked again costs nothing. On a server, keep that folder (`CLIPKIT_ANSWER_CACHE`) between jobs and set `CLIPKIT_ANSWER_SCOPE` (the user id, or `shared` for a public video with the usual options).
- **Cost:** each video folder has `speech-usage.json`, `pick-usage.json` and `cost.json` (totals, per hour, and `usage: [{kind, provider, units, costUsd}]`). A job run in steps on different machines has to carry these files along.
- **Comparing:** `cargo run -p clipkit-engine --bin pick-compare -- <video folder or transcript.json> --out report.html` picks the old and the new way and writes both with their costs. Add `--fake` for a trial that calls nothing.

### Clips while the picking goes on (`picks::pick_streaming`)

For a podcast picked with two models, the good finds of the first windows that answer are judged at once (at most 2 requests,
4 finds), checked like every clip (ending check included) and told as `Progress::Clip`, at most 3. The n-th clip told is the
n-th of `Picks::best()`; its ends, title and scores do not change. They are kept in `pick-answers.json`, so a run taken up
again tells the same ones. `pick_reporting` (the desktop) does none of this. Code: `picks/{early,scout}.rs`.

Measured with a fake that waits like the real models (2 h 06 min, `picks/stream_tests.rs`; assumed Haiku 1.5 s + 200 tok/s,
Sonnet 5 s + 100 tok/s, so read the figures as estimates): first clip 119 s before, 42 s now; whole pick 119 s before,
102 s now (the ending check is also asked in parts of 12 side by side); model cost $0.24 before, $0.31 now.

**In the cloud.** `clipkit-step pick` uses it. As each clip is told it uploads `pick-answers.json` and `clips/{n}.json` (post
caption included: one small request a clip, which the figures above do not count) and prints one line on stdout, `{"told":{n,title,seconds,score,reason,post}}`; the
last line is the result as before and lists every clip, the told ones too. A second try brings `pick-answers.json` back (only
`pick` is granted it; entries that do not fit the transcript are dropped) and tells the same clips under the same numbers.
`render` works from the clip file alone, `picks.json` need not be there yet.

Before the first clip is certain (its ending check takes about as long as a render), `pick` uploads the one it will most likely
be and prints `{"told":{"n":1,"likely":"<cut>",...}}`; clip 1's own line then carries `"cut"`. The same fingerprint means the
render begun on it stands, and `pick` leaves the clip file alone; any other means it is cancelled and started again. A render
writes the clip file back only if the one in the store is still of the cut it read.

**On Modal (`deploy/modal`).** `run_step` passes each told line on as it arrives; `pick` and `pick_big` are generator
functions read with `remote_gen`, which say their call's id first so that a cancel can stop them. Only `n`, the caption
and the cut are taken from a told line: each number starts one `render`, once, also across the second try of `pick`. The
exception is the early render of a `likely` line: its clip is told to the API only once `pick` names the same cut, and a
thrown-away one is counted as compute. It happens for uploads and for links without the proxy, where it costs no
traffic. When `pick` ends, the numbers not started are rendered. When `pick` fails for good after renders were started,
those finish and are delivered, `spent` runs, and the job sends `failed` with the code `partial`: delivered clips stay
charged, the rest of the hold is released, no final charge. A cancel stops the pick and the renders, then runs `spent`,
so the picking counts in the daily caps. Accepted: an early clip is charged before the picking's cost is reported, so a
cancel then leaves the picking unpaid by the user (at most 3 clips).

The API shows `pick` as done once a render has started (`apps/api/src/jobs.ts`, `stepStates`): cosmetic, the API lane's.

## The web app

`apps/web` is the website: a React + TypeScript front end (Vite). It is the only app. The front end only draws and asks; the engine
(`crates/engine`) does everything, called as a library by the app core (`crates/app`, one method per command, listed once in
`table.rs`). `clipkit-server` (`crates/server`) answers `POST /api/cmd/<name>` for each command, streams the events (`GET /api/events`)
and serves the built screens; see `docs/web-api.md`. `clipkit-cloud` (`crates/cloud`) is the multi-user gateway in front of one such
server per person (`docs/cloud-foundation.md`). Slow work (a model download, a video) runs on its own thread and reports back on one
event channel (`engine`, see `crates/app/src/events.rs`). The front end's only view of the engine is the `Bridge` interface
(`apps/web/src/bridge/types.ts`); the web build has one over HTTP (`bridge/http.ts`), and a mock (`bridge/mock.ts`) that the front end's
tests and `npm run dev:web` (`?mock`) use.

Node and npm and the Rust toolchain are needed. Once: `cd apps/web && npm install` (and `npm install` in
`packages/captions`, which the engine runs).

```sh
cd apps/web
npm run build:web      # the screens, into dist-web (clipkit-server and clipkit-cloud serve that folder)
npm run dev:web        # the screens with hot reload; they ask a clipkit-server on 47820 (CLIPKIT_SERVER=http://host:port changes it), or use the mock with ?mock&scenario=fresh|signed_out|at_limit|none|key_saved|downloading|paused|failed|ready&screen=setup|library|settings
npm test               # the front end's tests
npm run test:e2e:full  # the real browser suites (docs/testing-web.md)
```

**What runs.** The programs the engine starts are found by `tools.rs`: the Docker images put `ffmpeg`, `ffprobe`, `node`, `whisper-cli` and
`yt-dlp` in `/opt/clipkit/tools` (`CLIPKIT_RESOURCES=/opt/clipkit`), and the caption program in `/opt/clipkit/captions`. For development the
PATH is used (`CLIPKIT_FFMPEG` and the like name a program). `docker/Dockerfile` pins whisper.cpp and yt-dlp with their SHA-256.

- *Licences* (Settings → About → Licences): every program in the image and its licence, read from `THIRD_PARTY_NOTICES.txt`
  (`crates/engine/notices/`, copied to `/opt/clipkit` by the Dockerfiles; `notices.rs`).
- *Stats* (`stats.rs`): one line for each finished job in `stats.jsonl` in the home folder (kind, outcome, video length, each step's time,
  clip and export counts and size, speech source, thinking model; never a name, link or any text). Settings → About → "Copy my stats"
  puts a plain-text summary on the clipboard for testers. It watches the runner's events from outside (`Collector::observe`).
- *Send report* (`report.rs`): one zip (logs, settings, recent jobs; no keys, no video words) in the home folder's `reports` folder, offered by the page as a download.

**The name.** "Clipkit" is a working name. The display name, the bundle id and the folder name are in `app.json` and nowhere else: the
engine reads it at compile time (`brand.rs`) and the front end through Vite. Renaming is a one-line change there. (The Keychain service
stays `clipkit`, so saved keys survive a rename.)

**Files on the server.** `CLIPKIT_HOME` (`/data` in Docker; `~/Library/Application Support/<folder>` on a Mac in development) holds `settings.json`, `models/speech`
and `videos/<each video's work folder>`; made when the app opens (`paths::ensure_folders`). Finished videos go to
`~/Movies/<folder>/<title>` (in Docker, inside `/data`) unless the export folder is changed in Settings; the page offers each finished file as a download. Settings (`settings.rs`) are the person's
choices: which speech and thinking model, the export folder, sounds on and their volume, and whether Setup is done. The
engine already follows the two model choices (`speech::sources::default_source`, `model::default_provider`).

**Setup** (first launch only) has two lines that each get a tick. *Speech model*: add a Deepgram key (saved to the Keychain
and checked with Deepgram at once) or download Whisper (nothing downloads unless chosen; a bar with the minutes left, Pause,
and Resume, which carries on from the partial file). *Thinking model*: Claude Code, else Codex, else an API key, in the
engine's own order (`setup::check_thinking`). Because being signed in says nothing about the plan having run out, the check also
asks the model one tiny question ("at its limit" is only known that way). Not installed, signed out and at the limit each
show their own steps; the sign-in is a command to run in a terminal on the server's machine (`claude auth login`); "Check again"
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
start and carries on from the step it had got to, since every phase keeps what it made. The commands
(`crates/app/src/commands.rs`) are a few lines each over the runner and the library.

**Test hooks** (for trying the app without touching a real sign-in or key):

| Variable | What it does |
|---|---|
| `CLIPKIT_HOME` | Keeps the app's files in another folder, so a test starts as a first launch. |
| `CLIPKIT_KEYCHAIN_SERVICE` | Keeps keys under another Keychain service, so a test never touches the real ones. |
| `CLIPKIT_SIMULATE_CLAUDE` / `CLIPKIT_SIMULATE_CODEX` | `not_installed`, `not_signed_in`, `at_limit` or `ready`: the check acts as if that program were in that state. Can be the path of a file that holds the word, read again at every check, so "signing in" is changing the file. |
| `CLIPKIT_SIMULATE_DOWNLOAD` | `blocked`: every link is refused the way YouTube refuses a robot ("YouTube blocked this download."), with no request made. |
| `CLIPKIT_MODEL_SOURCE` | Where speech models are downloaded from instead of Hugging Face (what comes from Hugging Face is checked against a pinned SHA-256; from here it is not: development only). `node apps/web/scripts/model-server.mjs` is a slow local one that can cut the connection on purpose (`--cut-after MB`, or `curl -X POST localhost:8765/cut`). |
