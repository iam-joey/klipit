# Security review: the EditDoc package and kept parts in any order (p2-editdoc)

Reviewed `git diff 7688e2b..3a55df9` (e8e4244, cfb2c7d, 3a55df9). 2027-01-01.

**Verdict: gate not passed.** No critical or high; 4 medium, 2 low. Failing tests:
`packages/editdoc/test/security.test.ts` (6) and `crates/engine/tests/security_editdoc.rs` (1).

M1 and M2 need `reorder: true`, which is off unless asked for, so the document path reaches them only once the editor
turns it on. The engine takes parts in any order from any clip file now.

## Medium

### M1. A 53 KB document lowers to a 5 MB clip file with 125,000 effects
`packages/editdoc/src/lower.ts:95-112`, `timeline.ts:114` (`sourceSpans`). An item over segments played out of order is
written once for every stretch of the source under it: 500 segments (evens, then odds) and 500 shakes over half the
video give 500 x 250 effects. The engine then compares every pair of them (`clips/effects.rs:355` `list_fault`) and draws
each. Held zooms multiply the same way: 500 of them took 7 s of CPU just to lower.
**Fix:** bound what is lowered (effects and held zoom spans, say 2,000 each) and refuse the document past it.

### M2. Every step back in the source is one more open decoder
`crates/engine/src/export/plan.rs:775` (`readings`), used by `plan.rs` `build` and `matte/mod.rs`. The overlap rule holds,
but nothing limits how often the order goes back: 500 reversed segments are 500 `-i` inputs of the picture file.
Measured with ffmpeg 9.0.2 on 1080p H.264: peak 95 MB for 1 reading, 356 MB for 8, 620 MB for 20, about 28 MB each, so
about 14 GB for 500 (not run; more for 4K, and each input is also an open file). The render dies or the machine swaps.
**Fix:** a limit on backward steps (8 is plenty for moved moments) in `validate.ts` and in `clips/check.rs` `kept_fault`.

### M3. The document says how big and long the source is
`lower.ts:54,168`. `video.duration/width/height` of the clip file come from `doc.assets.<main>`, which the browser or
the model writes (and a patch can change). Every bound on `kept`, crops and words, here and in the engine's `check`, is
against these claims: a document can say 86,400 s and 16,384 x 16,384 for a 30 s 1080p file. ffmpeg cannot read outside
the file and the document holds no path or URL, so the harm is cost and renders that fail late, and wrong prices if any
is worked out from the document.
**Fix:** `Source` carries the measured `width`, `height`, `duration` (and `fps`); `toClipFile` writes those and refuses a
kept part or crop beyond them.

### M4. No bound on the length of the video, nor on placements
`validate.ts:34,64` and the segment checks in `cross`.
- The only limit on the finished video is the source's claimed length, up to a day.
- `layouts.*.placement` may be 16,384 x 16,384. The export scales to that size (`export/plan.rs` split layouts), so one
  frame is about 400 MB. It may also be negative or fractional, which the engine cannot read (`Rect` is `u32`): the
  document is "good" and the export fails.

**Fix:** a total length limit (the longest export the product sells); placements and safe zones as whole numbers from 0,
inside the canvas.

## Low

### L1. Undo restores the values, not their order
`patch.ts:19-39`. A removed entry comes back at the end of its map, and lowering follows that order for effects, words
with equal times and zoom ties. After undo the same document can draw overlapping effects the other way up.
**Fix:** order by id (or by time, then id) in `lower.ts`.

### L2. CI runs neither these tests nor the captions tests
`.github/workflows/ci.yml` has no job for `packages/`; only the Rust job reads `fixtures/lowered.json`. **Add** a job
(Node 24): `npm ci` in `packages/captions` and in `packages/editdoc` (editdoc's lowering test imports the captions
helpers, which need `@napi-rs/canvas`), then `npm run check` and `npm test` in both folders. Add `packages/editdoc` to
the two `npm audit` loops.

## For the server that takes documents (not built yet)

Set `id` and `rev` itself (`id` names the clip's files), never apply a client's `inverse` except through `applyPatch`
(`undo` does not check again), and cap the request body before parsing.

## Checked and found sound

- Unknown fields, `NaN`, `Infinity`, negative and out-of-range numbers, control characters and lone surrogates are
  refused; lists and maps over their count are not read; errors are capped; `parseEditDoc` does not throw.
- `__proto__`, `constructor`, `prototype` are refused as ids in every map and anywhere in a patch; no pollution seen.
  Patches cannot touch `format`, `version`, `id`, `rev`, and a refused patch changes nothing.
- No field is a path or URL. `id`, caption style, sticker and sound names cannot hold `.` or `/`; `origin`, `title` and
  the track come from the server.
- The engine still refuses parts that show a moment twice, parts outside the video and empty parts; extending a moved
  clip is refused.

## Runs

`packages/editdoc` 19/19 and check; `packages/captions` 240 pass, 1 skipped, and check; `cargo test -p clipkit-engine
--lib` 1530 pass, 6 ignored. The 7 new tests fail as intended. `node_modules` was cloned from the main checkout and
removed again.

## Re-check of be45757 and 2be5fca (2027-01-01)

**Verdict: gate passed.** No critical, high or medium finding open.

| Finding | Now |
|---|---|
| M1 amplification | Fixed: at most 2,000 lowered effects and zoom spans (also 2,000 effects in the engine), 8 on at once. |
| M2 decoders | Fixed: 20 steps back and 8 readings, in the document and in the engine's `check`. |
| M3 source size | Fixed: `Source` must carry the measured width, height and duration; the clip file takes those, and what reaches past them is refused. |
| M4 length, placements | Fixed: 10 minutes; placements, safe zones and overlay boxes are whole pixels inside the canvas. |
| L1 undo order | Fixed: everything drawn goes by id. |
| L2 CI | Fixed, see below. |
| Backdrop read at the clip's seconds | Fixed, for the opening copy of the best moment too. |

**Trying to defeat the limits.** The largest document accepted here (500 segments, 2,000 framings, 500 zooms, 12,000
words, 1.3 MB) is checked in 0.2 s and lowered in 0.06 s to 1.45 MB. Parts in two readings, interleaved or swapped,
did not make ffmpeg 9.0.2 hold frames (240 to 260 MB peak on 720p; production has 7.1, not tried). Two ways are left to
waste one export, both ending at the render step's time or argument limit:

- **L3. Stickers are slow to draw.** 8 at once took 1.5 to 2.4 s a picture (this Mac under load about 50; 2 ms with none;
  size hardly matters, the shadow does). With pop-ins spread over 10 minutes that is hours, so the step stops at its
  900 s, or 1,800 s on the big machine (`deploy/modal/sizes.py`): one job's compute is the most lost. **Fix:** draw a
  sticker with its shadow once and reuse that picture.
- **L4. An accepted document can be too long for ffmpeg's command line.** Starts of framings and zooms have no rate
  limit, and the filter graph is one argument (`export/plan.rs:1420`). Linux takes 128 KiB per argument; at about 140
  bytes a stretch that is near 900 stretches, and the document above has about 3,000. The export would fail after the
  captions are drawn. By arithmetic, not run; the engine did this before this branch. **Fix:** pass the graph as a file.

Also, `doc.look` is not counted: with exactly 2,000 lowered effects it makes 2,001, which the engine refuses.

**CI job.** Pinned actions, read-only token, no secrets, `npm ci` from the lock files, `editdoc` added to the audit: no
finding. Not checked: that `node --test test/` finds the tests on Node 24 (it does on 26); look at the first run. The
captions test "a 40 second clip in under 8 s" fails here under load, with the old code too, and may on a shared runner.

**Runs.** `packages/editdoc` 26/26 and check; `packages/captions` 240 pass, 1 skipped, 1 timing failure (above), and
check. Test merge with main 21b0ca5 (no conflict, aborted afterwards): `cargo test -p clipkit-engine --lib` 1541 pass,
6 ignored; `security_editdoc` 1/1; `clipkit-step` 42/42.
