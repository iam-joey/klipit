# Security and edge-case review: p1-e2e-walk (04cdad1 against main bb374b2)

**FAIL** on one medium finding (a fault in what is shown, not a security hole).

## Medium

1. `crates/engine/src/export/batch.rs:719` with `crates/engine/src/clips/motion.rs:127`: every edited clip now gets a bare frame as its
   cover, not only "Edit my video". `whole()` asks only whether the recipe is called `edit`, and `toClipFile`
   (`packages/editdoc/src/lower.ts:239`) calls every edit's recipe that. Exporting any edit of a picked clip therefore drops the
   designed cover (the title over the picture) for the frame at 1 s, here with no title on it and at 720 x 1280.
   Fix: also require `clip.scorecard.is_none()` (a picked clip has one, a whole recording none, and an edit keeps the original's), or
   mark a whole recording explicitly.
   Failing test: `crates/step/tests/rerender.rs` (likeness to the frame 0.98; 0.53 with that fix tried and taken out again).

## Low

2. `crates/engine/src/cover.rs:414`: a finished video of 1.0 s or less gets no cover (ffmpeg writes nothing; tried at 30, 29.97 and
   23.976 fps with 0.5 and 1.0 s; 1.02 s and up work). The render still succeeds, but the API records `clips/1.jpg` anyway. Before,
   the cover came from the source and did not depend on the length. Fix: take it at `min(1.0, seconds / 2)`.
3. `crates/engine/src/speech/fake.rs:85`, `deploy/modal/runner.py:30`: the stand-in speech is turned on by the environment variable
   alone, and every cloud step is handed it. Nothing a user sends can set it, `deploy.mjs` builds the Modal secrets from a fixed list
   and the image sets none, so production has it off; but nothing refuses it if someone adds it to a secret by hand. The new
   `.json` form reads whatever path the variable names. Fix: have the deployed Modal functions drop `CLIPKIT_FAKE_*`.
4. Same fault as commit 1 elsewhere, already on main, read from the code and not reproduced: `clips/mod.rs:733` copies the picker's
   punchlines unclamped and `clips/check.rs:284` refuses one that ends past the video; `cleanup.rs:111` does not bound a start.
   Both need a word timed past the video's end.

## The clamp

Right at the exact end and for fractional lengths: both clip ends that `cleanup::clean` makes are floored to the millisecond, and
`extend` and `tighten` were already inside. For a few whole-millisecond lengths floating point gives 1 ms less (1.001 s gives 1.000),
which does no harm.

## Run

Engine and step: 1791 passed, 13 ignored, 1 failed (the new test above). No paid calls. Nothing pushed.
