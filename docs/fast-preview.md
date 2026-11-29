# Fast preview (the quick look)

Branch `fastpreview`, from main 581bf74. Code: `crates/engine/src/preview/` (`mod.rs`, `pieces.rs`, `tests.rs`), plus small changes to the planner (`export/plan.rs`, `export/effects.rs`), the caption program (`packages/captions`), the sound mix (`sounds/mix.rs`) and the app (`apps/desktop`: one command, one bridge method).

**Verdict.** (Measured before the merge with main; see the last sections for styles, music and the chat editor.) After an edit the person sees the updated clip in **0.5 to 1.0 s when the edit touches one stretch** (an effect, a sticker, a new title), **1.7 to 4.8 s when it touches the whole clip** (a look, a caption style) and 2 to 3 s for a cut, against 13 to 70 s before, on this Mac mini while other jobs kept its load average between 12 and 30 (see "Numbers"). A change of layout is the slowest (5 s for a 42 s podcast clip, 14 s for a 57 s 1080p60 gaming clip) because it changes the picture of every piece. The picture is the final video's picture at 540 x 960: 34 to 38 dB PSNR and SSIM 0.96 against the 1080p final video scaled down, same frames, same length, same loudness. The final video is still made only on export.

## The problem

Every edit meant a full preview render: the sound mix (2 s), the caption pictures if stale (2 to 3 s), and one ffmpeg pass over every frame with the Mac's encoder (6 to 25 s), for a 40 second clip. The chat editor (`docs/chat-spike.md` on `chat-spike`) makes an edit every few seconds and then waits for that.

## What was tried, with numbers

All on a 42.3 s podcast clip (`3-people-change-so-much-friends-ask`, 1080p source, 25 fps, 3 kept parts, 11 layout parts) of the sample set, Apple M2 Mac mini (8 cores). The machine was shared with other jobs the whole time, so wall times carry a lot of noise; CPU seconds are given where they say more.

| Idea | Result | Kept? |
|---|---|---|
| The old preview (720p, VideoToolbox, one pass) | mix 2.1 s + render 5.8 s at 1080p, 9.4 s at 720p when the machine is quiet; 13 to 40 s under load. Final 1080p: mix 2.2 s + render 28.7 s | the baseline |
| **Pieces, kept and joined with `-c copy`** | a zoom at 12 s changes 1 of 16 pieces: 0.3 to 0.45 s to make it, 0.1 s to join. A cut: 10 of 16 (the pieces after it) | **yes, the core** |
| **Small picture, cheap encoder** (540 x 960, x264 `ultrafast` crf 27; VideoToolbox `-bf 0` where there is no x264) | one 3 s piece made in one job: 0.25 to 0.36 s wall, about 1.1 CPU-s (decode 0.4, crop and scale 0.2, captions 0.4, encode 0.1) | **yes** |
| **Caption pictures drawn small** (540 x 960 on the canvas, node's thread pool 4 to 8) | 2.2 to 2.7 s becomes 0.6 to 0.8 s for the 42 s clip: drawing the text is 0.2 s of it, encoding the PNGs was the rest, and a quarter of the pixels is a quarter of that | **yes** |
| **Two stages: the picture of a piece, kept, and the rest made from it** | a gaming piece (2 s of 1080p60, facecam over game): whole job 2.9 to 3.5 CPU-s; base 2.0 to 2.3 and the rest 0.9, so a first look costs the same and any later edit that is not a crop, layout or cut costs 30%. The base's second generation costs about 1 dB (52 to 55 dB against the one pass in the test) | **yes** |
| **Pieces on the source's key frames** | an ffmpeg asked for a frame decodes from the key frame before it and throws that away; this source has one every 3 to 7 s, so a 3 s piece decoded about twice what it showed. Pieces now start on key frames (read from the container in 0.05 s); a long stretch between two is cut further every 3 s | **yes** |
| **Sound in one pass, level remembered** | the export's mix is five ffmpeg runs (2.1 s here, 5 s under load). For a clip with no sounds on it the draft makes the voice in one run, and a later look of the same clip with parts cut out reuses the loudness it measured. Within 0.5 dB of the mix, same length (test) | **yes**, for voice-only clips; others use the export's mix |
| Hardware decode of the source (`-hwaccel videotoolbox`) | bit-identical pictures (PSNR inf); halves the CPU (19 to 9.3 user-seconds for all 16 pieces) but not faster under load (4.0 s against 3.5 s): the decoder session takes 0.25 s to start | no; worth another look for fanless Airs, where CPU is heat |
| x264 threads per piece (1, 2, 4, default) | no difference beyond noise | default |
| Moving `fps` after the caption conversion in the filter graph | about 10% fewer CPU-seconds per piece, identical pictures; it changes the export's graph | not done: the export is left alone |
| **Live preview in the window** (the cached picture in the webview, with captions, zooms and looks drawn live) | not built, see below | no |

### Why not a live preview in the window

Today the Results screen plays a rendered MP4 in a `<video>` (`ClipCard.tsx`, `assetUrl(card.preview)?v=<version>`), made by the same export pipeline. A live preview would need the crops and layouts, the `perspective` zooms and shakes (cubic interpolation), the whip's stepped blur, the colour looks (`lutyuv` curves and `eq`) and the blurred background drawn a second time in canvas or WebGL, and a jump at every cut of a `<video>` that seeks (50 to 300 ms each). The caption library already has a browser build (`packages/captions/src/browser.ts`), but the rest is a second renderer that must match ffmpeg's to the pixel, with nothing in CI that can show it drifting. It would give the person instant feedback and ask us to keep two renderers equal; the pieces give a second or two with one renderer. The natural next step is the hybrid: pieces without captions, and the captions drawn live over them from the browser build (a caption style change, the most common whole-clip edit, would then cost nothing). Not built here because the person must be able to trust that what they see is what exports, and that needs a test of browser against export for every style first (`npm run compare:browser` exists and is the start of it).

## How it works

`preview::render(home, folder, manifest, clip, &Options, &Cancel) -> Preview` (also `render_for_video(key, clip, size, cancel)`):

1. **Captions.** The small pictures live in `captions-draft/<clip>/` with their own fingerprint (`captions::draft_current`, the same inputs as the usual one plus the scale); drawn again only when the clip changed in a way that changes them (style, words, cuts, layout, title, emphasis, stickers). The usual pictures in `captions/` are not touched.
2. **Sound**, on its own thread, at the same time. Kept in `drafts/<clip>/<fingerprint>.m4a`; the fingerprint is the kept parts on the picture's frames, the sounds and what covers swears, and the sound file.
3. **Pieces, in two stages.** `pieces::split` cuts the clip's frames at the picture's key frames, at the kept parts' edges, and every 3 s inside a long stretch; shorter than 1 s is joined to a neighbour. Each piece is the export's own planner (`plan::build`) given a window of the finished clip: the same stretches, crops, layouts and effects, with the effects on the piece's own clock and only those that reach it. It is made by two ffmpeg jobs (`plan::Stage`). The **base** is the picture of the stretch, decoded from the source, cut, cropped, scaled and placed by its layout, and kept at a high quality (x264 crf 18, about 1 MB a second at 60 fps): it is named by the job and the picture file, and nothing about effects, looks or captions is in its name. The **piece** is made from the base: effects, looks, the progress bar, the caption pictures and the encoder for the look. A piece's name is a hash of its job, of what each caption picture it shows holds (bytes, not file names) and for how many frames, and of its base's name. A piece with that name already on disk is the piece; a piece that is not, whose base is, costs a third of what it did, because the source is not decoded and scaled again (that is the large part: 1080p60 H.264 decodes at about 4 ms a frame).
4. **Join.** The pieces and the sound are joined with `-c copy` into `drafts/<clip>/draft.mp4`, the same file every time. `Preview.version` changes when the picture does (a player adds it to the address); a call with nothing changed does no work (0.1 to 0.2 s).
5. Pieces and sounds of earlier states of the clip stay (up to 256 MB per clip, oldest out first), so **undo and redo cost a join**: going back to a state that was seen makes nothing.

The planner change is the only change to the export's path: `Wanted` has an optional `window` and an optional `sound`; with none the job is what it was (the export's tests pass unchanged). Caption lists now carry the width the pictures were drawn at, so the planner does not scale pictures that are already the right size.

### A clip that opens with its best moment

When a clip's style says best moment first and its best moment can play (`ClipFile::lead`), the look is the lead and then the clip. The lead is made from pieces of its own, cut from the lead's frames only (`pieces::split` on the lead's span); the clip's pieces are the pieces it always had, moved by the lead's frames, so their pictures and their names are the same with the switch on and off: turning the switch on makes only the lead's pieces, turning it off again makes nothing. No piece holds both the lead and the clip's first frames (that would ask one job for frames in falling order). The sound's name has the lead in it only when it plays. The Vertical open is left out when a lead plays.

## Calling it

- **Rust**, for the chat editor: `preview::render(&home, &folder, &manifest, &clip_id, &preview::Options::default(), &Cancel::default())`. It is a drop-in for the chat's `render_preview`, which today calls `batch::run` (8 to 27 s). It returns the file, a `version`, the size, how many pieces there are and how many of them (and of the pictures they are made from) were made now, and timings. One look of a clip is made at a time (the second caller waits); `Cancel` stops the pieces being made.
- **CLI**: `clipkit preview <video link | work folder> <clip> [--size 540|720|1080] [--json]`. `clipkit effects ... --lazy-captions` leaves the usual caption pictures stale after an edit (the look does not need them); `clipkit captions` and `clipkit layouts` take `--clip`.
- **App**: Tauri command `render_preview(key, clip, size)`, `bridge.renderPreview(key, clip, size?)`, `lookSource(bridge, look)` for the address to play (with `?v=<version>`), and a mock.
- **Logs**: one `quick look made` line per call (pieces, made, kept sound, each step's seconds) and a `piece made` line per piece at debug level.

`--lazy-captions` matters: the chat spike's lesson was that redrawing the usual captions after every edit (2 to 4 s) is the thing to avoid. Anything that makes a finished video (`clipkit make`, the app's export) draws them first; `clipkit export` on its own trusts what is in the folder, as it always did.

## Numbers

Time from the edit to a playable file. "Before" is what the chat spike did: the edit (with the usual caption redraw where the edit makes them stale), then `export --mode preview --size 720`. "After" is the edit (`--lazy-captions`) and `clipkit preview` (540p), a look of the unedited clip having been made first, as in an editing loop. Medians (best) of 3 runs for the podcast clip and 2 for the gaming clip, in seconds; the load average was 12 to 30 the whole time, so every figure is worse than a quiet Mac's. The caption style was changed to `glow` (podcast) and `plain` (gaming); the cut is a pause at 15.8 s (podcast) and 28.4 s (gaming).

**Podcast clip**: 42.3 s, 1080p 25 fps, 11 layout parts (speaker focus), 16 pieces.

| Edit | Before | After | Pieces made | Where the time goes (after) |
|---|---|---|---|---|
| add zoom at 12 s | 18.3 (13.6) | **0.5** (0.5) | 1 of 16 | piece 0.2, join 0.1, the rest checks |
| change caption style | 23.6 (14.6) | **2.4** (2.4) | 16 of 16 | captions 0.85, pieces 1.3 |
| change look (warm) | 24.8 (21.8) | **1.8** (1.7) | 16 of 16 | pieces 1.5 |
| cut a pause | 21.3 (18.6) | **2.8** (2.4) | 10 of 16 | captions 0.65, sound 0.7 in parallel, pieces 1.4 |
| change layout (full frame on blur) | 24.5 (20.5) | **4.9** (4.6) | 16 of 16 (and their pictures) | captions 0.7, pieces 3.7; the planner itself 0.03 s, its scan is cached |

**Gaming clip**: 56.9 s, 1080p 60 fps, facecam over gameplay, 23 pieces.

| Edit | Before | After | Pieces made | Notes |
|---|---|---|---|---|
| add zoom at 12 s | 49.9 (39.2) | **1.0** (0.7) | 1 of 23 | |
| change caption style | 49.3 (35.3) | **4.5** (3.8) | 22 of 23 | |
| change look (warm) | 58.4 (48.2) | **4.8** (4.3) | 23 of 23 | |
| cut a pause | 60.0 (55.8) | **2.2** (2.1) | 1 of 23 | 0.45 s is 27 frames at 60 fps, so the words after the cut keep their frame against the picture and nothing else changes |
| change layout (full frame on blur) | 71.9 (67.4) | **14.4** (13.3) | 23 of 23 (and their pictures) | the blurred background is the heaviest filter graph there is, at 60 fps |

A first look of a clip, with nothing kept: 5.6 s for the podcast clip and 13.6 s for the gaming clip (captions 0.6 to 0.7 s and the sound 1.8 to 2.5 s run while the pieces are made). The final 1080p video of the podcast clip: 31 s. What the look keeps on disk: 46 MB for the podcast clip (16 pictures of pieces and 16 pieces) and 88 MB for the gaming clip, at most 256 MB for a clip.

**What decides the whole-clip figures** is CPU: the source is 1080p H.264 and a first look decodes every frame of it (4 ms a frame; the 60 fps clip has 3.4 times the frames), crops, scales and encodes it, about 19 CPU-seconds for the podcast clip and 60 for the gaming clip, on 8 cores shared with other jobs. The two stages (see above) are what take a look, a caption style or an effect down to a third of that. Not done, and the next things to try if a layout change must be faster: hardware decode of the source, which halves the CPU but not the time under load (`-hwaccel videotoolbox` is bit-identical to software decoding; 19 to 9.3 user-seconds for the podcast clip, 4.0 s against 3.5 s); and drawing 60 fps sources at 30 fps in the draft (the decode is the same, the rest is half). A cut also remakes the pieces after it where the cut is not a whole number of frames: the caption pictures move by the cut's length, so the same words land a frame earlier or later against the video (the export does the same), which is a different picture and so a different piece.

## Quality and differences from the export

Measured on the real clip, with a zoom, a flash, a push-in and the warm look on it, against the 1080p final video scaled to 540 x 960 (17 frames sampled): PSNR 34.5 to 38.5 dB, SSIM 0.955 to 0.980; 1058 frames in both, 42.32 s in both, loudness -14.0 LUFS in both. On a test video the pieces joined against the same clip in one pass at the same size: 54 to 56 dB (the encoder's noise only), and the hardware encoder's pieces against x264's: 45 to 55 dB with no gap or repeated frame at the joins.

Differences, all deliberate:

1. 540 x 960, not 720 or 1080 (`--size 720` and `1080` make the same pieces from the usual caption pictures, slower).
2. Encoded for speed: x264 `ultrafast`, crf 27: a little softer and blockier than the final (crf 15, `slow`), and 9.7 MB for 42 s. Where the ffmpeg has no x264 (the App Store build) the hardware encoder is used.
3. The caption pictures are drawn at 540 x 960, not drawn at 1080 x 1920 and scaled, so letters can differ in the last pixel (the text sits within 6 px of where it is on the 1080 pictures, tested in `packages/captions`).
4. The sound of a clip with no sounds on it is made in one pass and the loudness of an earlier look may be reused after cuts: within 0.5 dB of the export's, the same length. A clip with sounds on is mixed exactly as the export does.
5. Pieces are separate encodes joined at key frames: the stream has a key frame every piece (about every 3 s). The export has one every 2 s.
6. Piece edges and the source's key frames decide where pieces start; they change nothing in the picture.

## Limits and things to know

- A fanless MacBook Air has less CPU than this Mac mini: expect a whole-clip edit to take longer there (a one-piece edit still takes about a second). Four pieces are made at a time (`draft.parallel` in the export settings), and the work lasts a few seconds, not minutes.
- Pieces and the pictures they are made from are kept on disk: 46 to 88 MB for a clip of 40 to 60 s, 256 MB at most, in `<video>/drafts/<clip>/`. They are removed with the clip (`adjust::drop_clips_except`).
- Two processes (the CLI and the app) making a look of the same clip at once is not guarded; two callers in one process are.
- The look reads the clip file and the files the engine made for it; it does not plan layouts (`clipkit layouts` does, and the chat's `set_layout`).
- `export-settings.json` replaces the built-in settings as a whole; one from before this change has no `draft` block and gets the built-in one.

## After the merge with main: styles, music, the chat editor

Main moved on (style presets with openings, an end card, a title bar, one-word captions and caption placement; a music bed with ducking that plays over the end card; the chat editor). The look follows all of it, from the same clip file:

- **Openings, fades, end card.** `plan::build` gives each piece the part of the recipe that falls in it. The opening (vertical open, scale-up) is drawn on the piece that starts the clip, so that piece is made long enough to hold all of it (`pieces::hold_start`); a fade up likewise; the fade to black is on the piece that ends the clip (`pieces::hold_end`), on that piece's own clock. The **end card is a piece of its own** (black, with the handle's picture or the logo faded in; `plan::card_job`), after the clip's frames, so the look is as long as the export (clip plus card), and a changed handle makes only that piece again. The opening works on the base picture and the captions go over it, as in the export.
- **Title bar, one-word captions, caption placement, burned-text and face avoidance.** These are drawn by the caption program from the clip file (`packages/captions`), which the draft draws at half size like the rest, end card included (a test draws a style at both sizes). The draft pictures' fingerprint now includes the recipe, as the usual ones do.
- **Music.** A clip with a bed is not a voice-only clip: its sound is the export's own mix (voice, bed set against the voice and ducked by it, sounds, the ending eased, the end card's music), made for a look with two things left out: the listening to the voice (its loudness is kept from the last look and reused while the clip only loses parts), and the measuring after the level is set (so the level can be off by up to half a unit of loudness, where the export's is within a fifth). Its AAC is made with the encoder's fast search. The sound is named by the kept parts, the bed's settings and track file, and the length of the end card, so changing the bed, its level or the card makes the sound again and nothing else. A test checks the look's mix against the export's for length and loudness.
- **The chat editor.** `chat::preview::default_previewer()` is now `Quick`, which calls `preview::render_file` for the clip the chat has open and gives each revision its own name with a hard link to the look (so an older picture the window still shows is not changed under it, and keeping the newest few costs nothing). `Standard` (the 720p export) is still there. The results card plays the quick look of a clip the chat has changed (`bridge.renderPreview`, `lookSource`).
- **Checks.** A clip with each kind of opening, a fade to black, an end card with its text, music and a zoom is made as a look and in one pass at the same size (the export's own planner): the same frames (113 for 88 of clip and 25 of card), the same picture to 51 to 99 dB; the one place they differ is the first frames of the fade to black, where the look can be a frame off in how far the fade has got (the one pass itself differs by a frame between one opening and another). On a real Podcast Punch clip with music (43.2 s: 41.4 s and the 1.85 s card), against the 1080p final video scaled down: PSNR 35.7 to 43.6 dB, SSIM 0.99 to 0.9995, 1080 frames in both, 43.2 s in both, -14.0 LUFS in both.

### Chat turn: edit to picture, on a real Podcast Punch clip with music

`~/clipkit/work/morning-home`, a copy of `youtube-KmZKA_DG4-0` clip 1 (43.2 s with its end card, 1080p 25 fps, band on black, one-word captions, vertical open, music bed; the bed is a track of the shipped library, since the private test tracks are only read by debug builds). The edit is what the chat tools call (the clip file is changed, the full-size captions left stale); then the picture. "Before" is the old chat previewer (`export --mode preview --size 720`: captions redrawn where stale, sound mix, one pass). Median of 3 runs, seconds, load average 5 to 14 (the model's own time, 2 to 6 s a turn, is not in either).

| Turn | Before | After | Made | Where the time goes (after) |
|---|---|---|---|---|
| add a zoom at 12 s | 14.4 | **0.4** | 2 of 16 pieces | pieces 0.2, join 0.05 |
| apply a style (dark one word, a handle) | 13.6 | **2.9** | 16 of 16 pieces, no pictures | sound 1.6 (the bed again), pieces 1.0, captions 0.5 |
| set music (another track) | 12.7 | **1.9** | none | sound 1.6, join 0.05 |
| cut a pause (15.8 s) | 14.0 | **2.5** | 6 of 16 pieces, 1 picture | sound 1.7, captions 0.55, pieces 0.5 |

The sound is now the longest step wherever a bed is on the clip: the export's mix, in a few passes (the voice, the bed's DSP, the loudness measured and set, the AAC), about 1.6 s with the level remembered; it was 3.6 s before the listening to the voice and the final measurement were left out of a look. The last 1.6 s is mostly four measurements of loudness at 0.25 s each.
