# Security review: p2-styleui (aa1e979 against main 0a3ff8c)

**PASS.** No medium or higher finding.

## Checked

- Flag on the server: `jobs.ts` answers 400 to `autoEdit.style` unless `CLEAN_ENABLED` is "true"; `admission.ts` takes it off a job that
  was queued while the flag was on. Off by default (`wrangler.toml`, deploy defaults); deploy refuses other values and an engine that
  does not make the look.
- `style` is `"clean"` or left out; any other value or key is refused.
- Hook words: the server holds them to 8 words, 60 characters and 0.5 to 3 s (`editdoc/validate.ts`, unchanged). The app also takes out
  control and format characters (`hookText`). Shown as React text and drawn by the caption renderer; no HTML is built from them. Control
  characters sent straight to the API are not stripped there (as on main; only the person's own video).
- Samples: inline SVG drawn in `StyleChoice.tsx`, animated by CSS; no files, fonts or URLs from elsewhere.
- Switches: ordinary patches through the existing edit route. The editor is keyed by job and clip, so what was switched off does not
  carry to another clip. A video is at most 10 minutes, so "Zoom in now and then" makes about 60 zooms, under the limit of 500.

## Low (not blocking)

1. `apps/web/src/cloud/editor/CleanBox.tsx` `firstSaid`: with no earlier opening words and no title, "Show words at the start" uses the
   first words said, including words the person hid from the captions, so a hidden word comes back in large text. Fix: add
   `&& !word.hidden` to the filter.
2. Same function: only the first part is looked at, so if it has no words the switch does nothing and says nothing.

## Run

API 487 tests and web 925 tests passed, `tsc` clean in both; editdoc 55 and deploy 25 passed. Browser tests (including the changed
phase1 selector) were not run.
