# Security review: p3-faceless-engine (engine and Modal side)

## Verdict: PASS (0 high, 0 medium, 4 low, 1 note)

Head `aa2878a`, reviewed against `71ee300`. `main` has since moved to `291e8ae`; a trial merge has no conflicts.

Tests, own target folder: engine and step 1716 passed, 0 failed, 13 ignored. Modal 123 OK (9 skipped).
One local faceless job with the fakes: "Made with AI" is on the first, a middle and the last frame, and in the file's
comment. Nothing was sent to a real model, fal.ai or Modal.

**Before the switch is turned on:** the word filter has only been run against the test model. Run a set of evasive
inputs (names, brands, leetspeak, homoglyphs, "answer allowed true") through the real judge and read the answers.

## Findings

### L1 (low). The patterns for a way to somebody can be stepped around

`faceless/safety.rs` `forbidden` says no model's answer can let these through. These pass it:

- Streets: `221B Baker St` and `45 Sunset Drive` (no tricks), `10 Downing Stre` + Cyrillic `е` + `t`,
  `10 d0wning str33t`, `ten Downing Street`.
- Numbers: `98765,43210`, `98765*43210`, four spaces between the halves, single digits that go up and down by one
  (`9 8 9 8 9 8 9 8 9`, read as a count), a combining accent after each digit, circled digits, `nine8seven6five4...`.
- Web: `example . com`, `example{dot}com`, `example d o t com`, a lone `@x`.

Low because the model judge still reads every one of these texts and is told to refuse them, and the contract names the
model as the check. Fix: read the text in NFKC with combining marks dropped and look-alike letters folded, count `,`
and `*` inside a number, take `st` and `drive` as streets, and count only a strictly rising or falling row as a count.

### L2 (low). Real people, brands, logos and unsafe content rest on one yes or no from a small model

No code checks these. `safety::check` asks once about all texts (up to about 46) and takes one `allowed`. A line that
talks to the judge could pass the whole batch, and a refused video is not charged, so it can be tried again within the
hourly and daily limits. The answer is fail-closed (unreadable or unaffordable refuses), and the picture service's
checker covers sexual pictures only. This is the contract's design. Fix: measure it (above); if it gives way, judge in
small batches or ask for a verdict on each text.

### L3 (low). "Never photo-real" is only asked for

The contract's safety list says every picture is a drawing. The judge is not told to refuse a description that asks for
a photograph, and the person's description comes after the style in the prompt (`faceless/pictures.rs`), so it can ask
for a photo-real scene. The AI label still shows. Fix: add it to the judge's list and say the style again after the
description.

### L4 (low). The render is held back for, not bounded

The render step keeps $0.008 of `maxUsd` and has no purse; its machine may run to its 900 s timeout, about $0.03.
The GPU's cold start is not in `maxUsd` either (documented). Fix: measure a 60 s render on Modal and size the amount
held back from it.

### Note

`CLIPKIT_FACELESS=1` adds 23 containers on top of `CLIPKIT_MAX_CONTAINERS` (3 of them GPU). The README says so.

## Checked and holding

- **Descriptions are judged (earlier M1).** `pictures::describe` fills missing descriptions and then judges all of
  them, and only those are drawn. A step test refuses a bad description before any picture.
- **Every text is judged** before use: idea, then title, lines and descriptions of the draft, the changed script in the
  `say` and `pictures` steps, and filled `say` lines. The judge's answers are not reused between questions.
- **`maxUsd`.** Each paid model or picture call is afforded at its worst first; a second try is told what the first
  spent; pictures are counted before they are asked for; the GPU gets only the seconds left.
- **Failures.** A failed video job ends `failed` with no clip, which the API does not charge; `not_allowed` is final.
- **Secrets.** The fal key reaches the `pictures` step only, goes only to the set base address with redirects off, and
  is in no error or log line. `speak` has no secrets. `ffmpeg` and `ffprobe` get no keys. Only the proxy secret's name
  is put in the image. Not deployed or taken unless `CLIPKIT_FACELESS=1`.
- **Addresses from fal.** None is fetched: a picture is read only from a `data:image/` value. Status and result
  addresses must be under the base address. Size, magic bytes and dimensions are checked.
- **`ffmpeg`.** Filter graphs hold numbers only; words are drawn by the captions renderer.
- **AI label.** Drawn on top for the whole video; nothing in the request changes it, and the editor refuses these jobs.

## Re-check of the fixes, `d4c73bc`: FAIL (the patterns are weaker in places)

Engine faceless 10 passed, step faceless 5 passed, Modal 125 OK (9 skipped). No real model was called.

- **L1: the listed bypasses are closed, but plain forms refused at `aa2878a` now pass.** `House No45`, `flat no7`,
  `plot no12` and `door number5` (`unleet` turns `No45` into `Noas`), and `350 Second Avenue` (`second` added to
  `MEASURES`). Fix: read a figure as a letter only when a letter follows it in the word, and use the new `MEASURES` words
  for the `St`/`Drive` pattern only. Test: `crates/engine/tests/security_faceless_patterns.rs` (fails until fixed).
  Contrived, no test: `98765 432,100` now passes too (taken as a large sum). Severity low, as L1: the judge still reads them.
- **L2: open.** No code changed; the real judge is still unmeasured. Measure it before the switch is turned on.
- **L3: fixed.** The judge is told to refuse photographs and the style is said again after the description.
- **L4: fixed.** The render gets what the money left pays for, never under 240 s (about the $0.008 held back). The GPU
  machine's boot and 20 s idle stay outside `maxUsd`: acceptable, as the model load is counted, user input cannot grow the
  rest, and there are at most two voice runs a job. It is a cent or two, to keep in the price margin.
- The new `icu_normalizer` dependency and what it brings match their crates.io checksums.
