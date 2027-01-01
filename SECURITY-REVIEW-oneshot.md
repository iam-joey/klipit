# Security review: p2-oneshot (motion graphics in "Edit my video", and the short-stream render fix)

## Verdict: PASS (0 high, 0 medium, 2 low)

Head `a7742a2` against `main` `d629caf` (a trial merge has no conflicts).

Tests, own target folder: engine and step 1728 passed, 0 failed, 13 ignored; API 436; web 849; editdoc 52; Modal 125 OK
(9 skipped); API and web type checks clean.

## Checked and holding

- **Picks.** Every text on screen goes through the address filter of titles (keyword, small line, label, quote). A quote
  is the words as said, a number must be one that was said, units come from a fixed list, no stickers. The filter is the
  web-address one only, as for titles: a phone number the person says can be drawn, as it is already in their captions.
- **Money.** The motion question shares the $0.065 cap with the cuts question: it is asked only when its worst price fits
  what is left, and earlier tries count. The price and the credit hold are unchanged (the same estimate with motion on
  and off).
- **Density.** Mark 7 or more, starts at least 9 s of the finished video apart, no two of a kind running, about one for
  each 9 s, 12 at most, 1.2 to 8 s each; the clip file check refuses more than 12 or two at once.
- **Toggle.** The API takes only a boolean, drops it while `MOTION_ENABLED` is off and stores only `true`; the engine's
  default is off.
- **Padding.** Tried with `ffmpeg`: a cut is never longer than asked, and the last frame is held at most 2 s past the
  picture's end. Silence fills the sound only to the video's length, and both outputs are trimmed with `-t`. No longer
  render and no bigger bill: the price is set from the probed length before any of this.

## Findings

### L1 (low). The pad is bounded in seconds, not a frame or two

`media.rs` `HELD` is 2.0 s, and `apad` in `sounds/mix.rs` fills any shortfall of sound up to the whole video. Neither
lengthens a render. If a tighter bound is wanted, 0.5 s of held frame is enough for the branch's own tests.

### L2 (low). A queued job keeps motion after the switch is turned off

`admission.ts` sends the stored `source.auto` as it is, so a job made while `MOTION_ENABLED` was on and started after it
was turned off still gets motion graphics. Fix: drop `motion` at dispatch when `motionOn(env)` is false.

## Notes

- Deploy the engine image and the Modal app before `MOTION_ENABLED` is on, or new jobs are refused for the `motion` field
  (the doc says so).
- `clean` has 600 s and two questions may now each wait 180 s twice; a hanging model on the second could time the step out
  instead of being skipped.

## Re-check of the two lows, `267c7b1`: PASS (1 low, usability)

API 443 passed and type check clean, engine and step 1730 passed, Modal 125 (two memory tests failed once on a loaded
machine and pass alone).

- **L2 fixed.** `admission.ts` drops `motion` at job start when the switch is off, for edits of a video and AI edits.
- **L1 fixed.** At most 0.5 s of picture or sound is made up; more is `cut_short`, not retried.

**Low: some uploads that `main` renders are now refused, even where nothing would be lost.** Tried through fetch, clean
and render: sound ending 0.7 s early with the talk ending just before it (normal strength), and 1 s early (light), give
`cut_short`, though only silence would be added; so does a picture ending 1 s early while the talk runs on. Made: sound
0.3 s longer, sound starting 0.7 s late, picture starting 1 s late, a screen recording that stands still (variable frame
rate), and a short end that the cutting removes anyway. No real phone, OBS or Zoom files were at hand: I expect them to
differ by under 0.5 s nearly always, but that is not measured. Recommended: for sound, pad each part to its own length
(`apad=whole_dur=`) and drop `whole_voice` (no longer render, stays in step); for picture, trim the end to the last
frame, or hold up to 2 s as before. A blanket cut to the shorter stream would lose talk over a still last screen.

## Gate: `p2-oneshot-lows2`, `97a6038`: FAIL (1 medium, 1 low)

API 443 passed and type check clean, engine and step tests all passed (exit 0).

### M1 (medium). "Edit my video" charges the whole recording for a video cut to its picture

Billing does not use the trimmed length: `chargeStatements` (`apps/api/src/lifecycle.ts`) takes the whole hold for
`edit_full` once the clip exists. Tried: 60 s of talk with 5 s of picture gives a 5 s video, and 1.2 s of picture gives
1.2 s; the rest of the talk is dropped, nothing tells the person, and all of the recording is paid for (a 15-minute one,
180 credits). Before, this was `cut_short` and free. Failing test: `apps/api/test/editfull.test.ts`, "is charged for the
length that was kept". Fix: have the engine say where it cut (the test suggests `recordingSeconds`), charge that and say
so on the job page; or refuse (`cut_short`, no charge) when much of the recording would be lost.

### L1 (low). The old rule is still in the doc

`docs/phase2-editing.md`: after the new sentence, "0.5 s of missing picture is the last frame held ... fails with
`cut_short`" was left in.

### Checked and fine

- The edit documents of trimmed videos pass `parseEditDoc`; segments, the clip file and the video end together, and a
  second run of `render` gives the same. Words, cut records, zooms and motion past the new end are kept but never drawn.
- Silence is added only up to a part's own length, so the render is never longer than the length stated and paid for.
- Audio alone is refused (`bad_file`), video alone too (`no_speech`). Talk wholly after the picture ends is `cut_short`.
  Sound of 0.3 s with 20 s of picture is made, the rest silent.

## Re-check, `2127708`: PASS (2 low)

API 445 passed and type check clean, engine and step 1733 passed, Modal 133 (one memory test failed in the full run on a
loaded machine and passes alone).

- **M1 fixed.** The render says `recordingSeconds` (where the picture ends) and the API charges that length's price. My
  test passes unchanged. Charged for a 15-minute recording (180 held): 1.1, 0 or 0.001 give 10 (the least), 451 gives
  91, 900 or 3600 give 180; 3601, negative and text are refused; none given charges all. `done` or `failed` afterwards
  takes no more and nothing stays held. A real run with 1.1 s of picture under 15 minutes of sound says 1.12, the same
  on a second run.
- **Old doc sentence removed.**

### L1 (low). The person is not told the video was cut

The job page and editor say nothing; they see a shorter video and a smaller charge. Fix: say it where
`recordingSeconds` was given.

### L2 (low). A whole transcript for the least price

With 1.1 s of picture under 15 minutes of talk, the edit document still holds every word, for 10 credits, which is a
little under what that speech costs us. It takes a paid job each time. Fix, if wanted: never charge below the speech
cost of the recording's full length.

## Gate: `p2-oneshot-lows3`, `bd612b7`: PASS (1 low)

API 447 and web 881 passed, both type checks clean. Both lows above are fixed.

- **Floor.** 1.1 s of picture under 15 minutes with $0.11 of speech pays 33 (10 with no speech used, AI lines are not
  counted); two tries of speech count both (66). A speech line that is negative, text or $50 is refused.
- **No dodge by reuse.** The shared transcript cache is for YouTube links only (`orchestrator.py` `taken`, `keep`,
  `cache.rs`), and "Edit my video" takes uploads only. An upload's transcript is reused only inside its own job, so no
  user or account gets another's.
- **Cap.** Speech of $0.59 to $19 on a 120 hold pays 120. Charged once, nothing stays held.
- **Migration.** One nullable column, no number clash. Applied twice to a local D1: the second run has nothing to apply.
  `golive.mjs` and `deploy.mjs` migrate before the Worker, which needs the column.
- **Note.** Two numbers the server measured, shown as React text, only to the job's owner.

### L1 (low). The note's words where the floor applies

"we edited that 1 second and charged for it": the charge then is the speech-to-text of the whole recording (33, not 10).
Fix: say the words of the whole recording were written down and that is part of the price.
