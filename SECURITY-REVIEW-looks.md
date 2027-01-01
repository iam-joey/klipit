# Security review: one design per video for motion graphics (p2-looks-prep)

**Verdict: PASS.** Two lows, to fix before anything offers the setting. Reviewed `git diff main...f7fa7f9`.

## Low

- `packages/editdoc/src/validate.ts`: `motionStyle.accent` takes `#rgb` (the shared `colour` check), the engine's `Accent`
  takes only `#rrggbb`. A hand-made change with `#fff` is accepted, and that edit's export then fails to read its clip file.
  The same short form, as a brand accent beside a style, also gives the meter colours like `#fff47`. Fix: six digits for
  `motionStyle.accent`, and spell out a short brand accent before adding the opacity (`motion.ts` `gauge`).
- `apps/api/src/edits.ts`: `addsMotion` looks at `patch.motion` only, so `motionStyle` is accepted with `MOTION_ENABLED`
  off and colours the captions of the person's own clip. Refuse it while the flag is off.

## Checked

- Fields: look and font pair are fixed lists, the accent is a hex colour, unknown keys are refused. No font name, path or
  URL can be given.
- The AI sets none of it: its reply names kinds, words and texts (texts with addresses are refused); AI edits make no
  `motionStyle`. A job's settings from the API allow only strength, format and motion.
- `scripts/look-review`: no network, text is escaped, copies are named `*.mp4` (ignored everywhere). Its page is ignored
  only under `work/`, which it asks for but does not enforce. `work/` is in `.gitignore`; nothing under it, and no video,
  is in this branch.

## Tests run

Engine and step 1737 passed; editdoc 55 passed, typecheck clean; captions 252 passed, 1 skipped, and one timing test
("made in a few seconds") failed under machine load, as it does on main here.
