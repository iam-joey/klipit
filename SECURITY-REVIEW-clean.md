# Security review: the clean look for Edit my video (p2-clean)

**Re-check at 53878e9: PASS.**

- M1 fixed: `check_auto_edit` takes `style` with `clean` only; the test is unchanged and passes.
- `#rgb` accent fixed in the engine (`Accent` reads three digits) and the captions (spelled out before the meter's opacity),
  from 2ab5e90; that commit also refuses `motionStyle` while `MOTION_ENABLED` is off. The editor's clean controls never send
  it, so they still work with the flag off.
- Tests: engine and step 1762 passed; API 463 passed, typecheck clean; Modal 134 run, OK (9 skipped); captions motion 6
  passed.

## First review, at d440ded (failed)

**Verdict: FAIL** (1 medium: the feature cannot run in the cloud). No security hole found. Reviewed `git diff main...d440ded`.

## M1 (medium): the engine's front door refuses `style`

- Where: `deploy/modal/orchestrator.py` `check_auto_edit` knows `strength`, `format` and `motion` only.
- What: the API accepts `autoEdit.style: "clean"` and sends it on; `start_job` answers 400, and the API marks the job
  failed (`service_down`, credits released). Every clean job fails.
- Fix: allow `style` with the one value `clean`.
- Test: `deploy/modal/tests/test_orchestrator.py` `test_start_job_takes_the_clean_style_the_api_sends` (fails now).

## Low (from the review of p2-looks-prep, still open)

- `motionStyle.accent` takes `#rgb` in `packages/editdoc/src/validate.ts`, the engine takes `#rrggbb` only: a hand-made
  change makes that edit's export fail. Every clean document has a `motionStyle`, so it is easier to reach now.

## Checked and holding

- `style` is `clean` or left out, in the API and in the engine's settings. It has no flag: anyone who may start an
  `edit_full` job can ask for it.
- Opening words: asked within the edit's cost cap (worst cost checked before sending, two tries, 300 tokens); the reply is
  at most 6 words and 48 characters, with no web address, hidden characters, `@` or `#`; 3 s.
- Punch-ins: 1.12 only, 4 to 8 s apart, kept only on one person whose face is under 40% of the picture's height. Ones added
  by hand use 1.12 too, without the face check.
- Highlighting: odd letters give no highlight or a plain one; no index or loop that odd input can break.
- Editor controls: opening words, highlight and punch-in changes pass the document's check.

## Tests run

Engine and step 1761 passed; API 448 and web 895 passed, typechecks clean; editdoc 55 passed; captions 256 of 258, the two
under machine load: the browser comparison passed alone, the "few seconds" timing test fails on main here too. Modal 134
run, 9 skipped, 1 error (the test above).
