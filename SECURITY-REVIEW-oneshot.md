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
