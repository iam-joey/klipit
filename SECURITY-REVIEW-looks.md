# Security review: colour looks (p2-looks, 30ba2b6)

## Verdict: gate PASSED (0 critical, 0 high, 0 medium, 1 low)

## Low

**L1. Render cost is not unchanged, and grows with each table look.** Every look adds its own `yuv420p` to `gbrp` to
`lut3d` and back. `enable` switches only `lut3d`, so both conversions run on every frame of the video.

Measured here (1080x1920, loaded machine, CPU time): one whole-video table look adds about 1.1 CPU-seconds per second of
video (5 to 9.5 s over a 4 s x264 `medium` test clip). 64 looks, each on half a second: 25 CPU-seconds and 810 MB to
filter 1 s of video, against 1.4 CPU-seconds and 80 MB for 64 of the older `warm` looks. An edit document may hold up to
500 looks that do not overlap: a `PATCH` can make its own export time out or run out of memory, and at around 400 the
filter graph passes Linux's 128 KiB per argument. The website's editor and AI only make one look, and `EDITOR_ENABLED` is
off.

Fix before that flag goes on, with L3 and L4 of `SECURITY-REVIEW-editdoc.md`: convert once around all the tables (one
`lut3d` for each different table, its `enable` naming all its stretches).
Test (fails until fixed): `export::effects::tests::review_many_table_looks_convert_the_picture_once`.

## Checked and fine

- Names: a strict list in the document (`oneOf`), the clip file's check and the AI (schema, then `choice` over the seven
  and `none`). The export takes a table only on an exact match with a built-in name; no text from a document or a model
  reaches `lut3d=file=`.
- Path: made of the temp folder, the matched name, a whole percent and a content hash, escaped for both of ffmpeg's
  levels (tested with quotes, brackets, commas). A cached file is used only if its text is what it should be.
- Strength: 0.05 to 1 in the document and clip file (NaN and infinity fail), whole 5 to 100 from the AI, clamped before
  the file is made.
- Parser: reads only the seven files compiled into the engine.
- Ours: `python3 scripts/looks.py --check` reproduces the seven `.cube` files and `lutLooks.ts` byte for byte from the
  numbers in the script. No third-party table, picture or preset is in the diff. The licence terms quoted for sources
  we did not use were not checked.
- Preview: an SVG filter from numbers in the bundle; its id is a known name and a number.

## Small, not counted

- A clip file that names a table look and leaves out `strength` is drawn at half (the document and the command line
  give the whole look).
- Deploy the API and the render engine together: an older engine refuses the new names.

## Tests run

Engine lib 1570 pass, 7 ignored; step 48; editdoc 28; web 744 and type check. The new test fails as intended.
`main` merges clean.
