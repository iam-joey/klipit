# Security review: "Clean voice", head c8ec34b

Scope: `git diff main...p2-voice` (engine `sounds::voice` and mix, preview proxies and grant, editdoc `voice`, API,
editor, model and notices).

## Verdict

PASS on security. Fix M1 before merging: it makes the sound worse in the very case the option is for, and it is one line.
`main` merges into the branch without conflicts.

## Findings

### M1 (medium, export audio): "Even out loud and quiet parts" turns down the opening and the words round a pause

- Where: `crates/engine/src/sounds/voice.rs:30` (`EVEN`).
- What: `t=0.015` leaves every frame under the threshold at gain 1, and `dynaudnorm` then smooths that gain over
  3.3 s. Each pause drags down the speech up to 1.6 s on both sides. With no `b=1`, the gain also fades in at the
  start and out at the end.
- Measured on synthetic speech through the export's chain (evening, then two-pass loudnorm): the first second fell
  6 dB under the body, and the sentence before a 1.5 s pause 16 dB under it. The same words with evening off are
  level within about 3 dB. The first second of a short is its hook. Light noise reduction with evening is the
  intended default for "Edit my video".
- Fix: drop `t=0.015` and add `b=1` (`dynaudnorm=f=300:g=11:p=0.9:m=6:r=0.15:b=1`). With that line all `sounds::`
  tests pass, the new one too, and the speech measured level. It also brings up noise in pauses (6 times at most) when
  evening is on and noise reduction is off; listen to one noisy recording that way.
- Test (fails now): `sounds::voice::tests::review_evening_does_not_turn_down_the_start_or_the_words_round_a_pause`.

### Notes (no change needed to merge)

- Deploy the engine before the API and website. A clip file with `voice` is refused by an older engine
  (`deny_unknown_fields`), so edit renders with the option set would fail until then.
- The preview's signed links last 30 to 60 minutes. After that the player falls back to the video's own sound while
  "Hear after" still looks chosen.
- The voice previews are not cut short by the preview's time limit once started. At about 1 to 2 CPU-seconds a minute
  of sound this is not a practical risk.
- `pick::a_caption_written_after_its_clip_was_rendered...` fails some runs under load; the branch does not touch
  picking.

## Checked and sound

- Filter-graph injection: the document gives only `clean` (three fixed words) and `level` (a boolean). The model path
  is a scratch folder of the program's own, escaped with `filter_path`. No number or text from the document reaches a
  filter.
- Validation: editdoc takes `off|light|strong` and a boolean; the engine's `Voice` refuses unknown fields and values;
  the seed copies only those two; the API's media answer has only the two fixed names.
- Cost: noise reduction on 600 s of stereo took 14 CPU-seconds and 25 MB on a loaded Mac. The video is at most 10
  minutes, so "strong" on long edits adds seconds. No speech or model call.
- Preview keys: built from the session's user id and the edit's own job and clip number; other users get 404. The
  render grant adds only the two voice files under the job's own `preview/`. Deleting an account removes the prefix.
  The web takes only web addresses, and the CSP's `media-src` already allows the file host.
- Proxy input: the step reads the same fetched file it has just made the preview from, with protocols limited to
  local ones.
- Model and licence: `models/rnnoise.rnnn` is byte for byte what `scripts/rnnoise_model.py` writes from
  xiph/rnnoise v0.1.1's `rnn_data.c`. The licence text matches upstream's and is in `models/`, in both notices files
  (the engine's copy is in the program and the Modal image).
- Export with voice off: the filter graphs are as before; exports and preview sounds are re-made only for clips that
  set `voice`; music, ducking and "lead" take the cleaned voice from the same place as before.

## Tests run

- `clipkit-engine`: 1593 lib pass, 7 ignored, and the integration tests pass.
- `clipkit-step`: all pass, except the flaky `pick` test above (passes alone and in one of the full runs).
- editdoc 42, API 357 and type check, web 775 and type check, Modal 98 (8 skipped): all pass.
