# Security review: p2-clean2 (49c4eed against main)

**PASS.** No medium or higher finding.

## Checked

- `clean_plain` (a caption style, not an `autoEdit.style`): editdoc and the API take style names by pattern; the AI edit's `STYLES`
  has it (a test holds the list to the folder); the Mac restyle reads the folder; the Modal image copies `styles` and `fonts`.
  `autoEdit.style` is still only `clean` in the API and the orchestrator, neither changed here.
- Anton is in `fonts.json` (API and engine read it) and editdoc `FONTS`; licence text included. `chest` is an allowed caption place.
- Linux/cloud: `read_titles` returns before doing anything without Vision, the Vision code is all behind `cfg(macos)`, and with no
  text read `title_cards` is empty. No model call is added, so no cost-cap exposure.
- The ~200 s first pass: Vision's first "accurate" text request by a new program compiles its model. Measured here: 73 to 199 s the
  first time, about 50 ms a picture after. Cloud never runs it. On a Mac it is inside the 30-minute ffmpeg limit.
- Title cards: only boxes and word counts are kept; no text from the picture is stored or sent to a model.
- Zooms: editdoc holds them to 1 to 4; the engine asks for at most 1.15 and `punched` only lowers what is asked. An edit's render
  keeps the document's own zooms.

## Low (not blocking, Mac only)

1. `crates/engine/src/layouts/run.rs` `plan_clip` / `Replanner::new`: `read_titles` is optional but its error ends the layouts run
   (`?`), its result is not saved with the scan (each replan reads again: about 45 to 90 s for a 15-minute recording), and the first
   use shows no progress for up to some minutes. Fix: warn and go on, keep the lines with the scan, warm the reader early.

## Run

Engine and step 1770 passed (14 ignored); captions 264 (1 skipped); editdoc 55; API 474; web 920; `tsc` clean. Not run: a Linux build
or test (no Linux toolchain here), Modal tests (nothing there changed). `main` has moved since the branch point; the merge is clean
but was not tested merged.
