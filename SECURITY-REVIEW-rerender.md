# Review: p1-rerender at 16c182d

**PASS.** No finding at medium or higher.

## The path check
No way round it. `trusted_clip` checks the id and the video, empties `steps`, runs `no_paths` on what is left, and
writes that same value back, so nothing unchecked reaches the engine. Only the top-level `steps` is dropped. Tried with
crafted files: a path in the style, an overlay asset, the id, a key, `Steps`, or a nested `steps` is still refused, and
another video's key too. Paths inside the history do not survive into the written file. A clip file holds no store keys:
those come from the job.

## The write-back token
Unchanged. The fingerprint (`cut_of`) is taken from the file as fetched, before `trusted_clip` touches it, and compared
with the raw file in the store.

## The test
Meaningful: on the base code `crates/step/tests/rerender.rs` fails with `bad_file` at the second render.
Low: it passes without doing anything where `ffmpeg` is missing, and it renders a plain clip only (no overlays, sounds
or whole recording). The export half passed before the fix too.

## Tests
main has moved (a089599, also changes `render.rs`), so these ran on the merged tree; it merges cleanly. Engine and step
all pass (engine lib 1667, 8 ignored). Modal 135: two memory tests in `test_runner.py` failed now and then under load
(about 40 to 80), and passed on other runs; the branch changes nothing there.
