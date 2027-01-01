# Security review: b-roll and overlays in the export (p2-overlays 3ac3ae7, with p2-broll a604cc5)

## Verdict: gate PASSED (0 critical, 0 high, 0 medium, 2 low)

Both tests are in `crates/engine/src/export/overlays.rs`, measure memory in a process of their own, and fail until fixed.

## Low

**L1. A picture is decoded before its size is known.** `picture` says a picture that would unpack to gigabytes is never
decoded, but `ffprobe` decodes the first frame to learn the size. A 46-byte WebP that says 100 x 100 (the API's look takes
it: it reads the canvas only) holds a 12000 x 12000 frame: 370 to 560 MB to refuse it, about 1 GB at the largest size.
Fix: `-max_pixels 16777216` before `-i` in both the `ffprobe` and the `ffmpeg` call (tried, the test then passes). The API
could also compare a WebP's picture with its canvas.
Test: `a_picture_that_would_unpack_huge_is_refused_before_it_is_decoded`.

**L2. `cover` enlarges first and crops after.** A logo of 1080 x 16 (allowed) with `fit: "cover"` is scaled to
129600 x 1920 before the crop: 0.6 to 1.1 GB and seconds of processor time a frame, so the render runs until it is
stopped. A person can patch an overlay's fit. Not reachable until the API sends assets; thin footage does the same.
Fix: crop to the box's shape before scaling, `crop='min(iw,ih*W/H)':'min(ih,iw*H/W)',scale=W:H` (tried).
Test: `a_thin_picture_over_the_whole_frame_is_not_first_made_huge`.

## Checked and fine

- Download: https to exactly `cdn.pixabay.com`, `videos.pexels.com` or `player.vimeo.com`; each of at most 2 redirects
  checked again; private addresses dropped at connect; 80 MB by header and by count; `video/mp4`, `ftyp` and `ffprobe`
  with file protocols only; errors do not quote the address. Files are only read by ffmpeg.
- Keys: search errors carry a status or kind. At `CLIPKIT_LOG=debug` the step's log writer removes URL queries and `key=`,
  and the HTTP library hides `Authorization`, which is also dropped on a redirect. No key in the cache or the credits.
- Queries: at most 5 words of letters and digits, 50 characters, so no URL or path. The transcript is in an untrusted
  block, the answer is held to a schema, two asks and $0.10.
- Files from storage: only this user's `j/<job>/assets/<asset>.mp4` and `brand/logo-<hex>`; ids are letters, digits, `-`,
  `_`; the grant reads only those; 80 MB and 2 MB caps.
- Logo: told by its first bytes, read only as that format, drawn again as a PNG without metadata; the upload itself is
  never drawn, so a polyglot ends there. SVG and GIF refused.
- Filter graph: numbers and fixed words only. Font from the bundled list and `#` colours, checked in TS and Rust, drawn
  by the captions canvas.
- Limits: 40 stretches, 4 at once, 600 s, inside the frame, in `packages/editdoc` and again in Rust, which the edit's
  render runs on the clip file and on the merged clip.
- A browser patch cannot add assets. Today the API passes no file to `toClipFile`, so an overlay export is refused, and
  the Modal app drops `assets`.

## For the API and Modal step (not built)

The Worker must take from `patch.json` only new `broll_` video assets and overlays of them; `check_edit` must check asset
keys as the step does.

## Tests run

Engine 1585 pass and the 2 new fail as intended (7 ignored); step 61; editdoc 40; API 335; web 768 and type check;
captions 242. The machine was at load 40 to 200: one captions timing test and two web tests failed in the full run and
passed on their own later. No live call to Pixabay or Pexels (fakes only).
