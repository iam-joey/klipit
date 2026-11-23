# Klipit

Turns a long video into scored, captioned vertical clips on your own Mac, using the
Claude Code or Codex subscription you already pay for. "Klipit" and "clipkit" are
working names.

## Layout

| Folder | What it holds |
|---|---|
| `crates/engine` | The back end, in Rust. Builds the `clipkit` command. |
| `packages/captions` | The caption library, in TypeScript: draws captions and hook titles for the editor's preview and for the export. |
| `prototype` | The Python prototype the engine is being ported from. Reference only. |
| `examples` | Clip files produced by the prototype on four test videos. |
| `models` | The YuNet face model (MIT licence, from OpenCV Zoo). |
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
./target/release/clipkit keys set deepgram           # save your own cloud speech key
./target/release/clipkit transcribe <link or file> --model deepgram
```

For now the engine uses programs already on the Mac: `ffmpeg`, and `whisper-cli`
for speech (`brew install ffmpeg whisper-cpp`). The app will ship its own copies.
Cloud speech (Deepgram) is optional and uses your own key, kept in the Mac's Keychain.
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
each clip once for camera cuts and faces (the YuNet model, built into the engine and run in Rust; the
scan is saved in the video's `layout-scans` folder), and writes a plan into the clip file: `parts` (a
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
there once, and the engine runs it with Node (`brew install node`). `CLIPKIT_CAPTIONS` points the engine at
another copy of it. Your own styles go in `caption-styles` in `CLIPKIT_HOME`, one JSON file each (see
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

The captions library's tests: `cd packages/captions && npm install && npm test`.

The prototype's own tests: `cd prototype && uv run pytest`.
