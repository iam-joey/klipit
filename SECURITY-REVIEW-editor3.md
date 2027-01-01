# Security review: web editor polish (p2-editor3)

**Verdict: PASS.** No security finding. Reviewed `git diff c4178bd...bcb6a9c`: the website, its tests and one doc only; no
API, engine or package code changes.

## Checked

- **Logo:** the branch adds no upload. The new box shows the person's own logo from the brand kit and calls the existing
  `POST /api/edits/:id/logo {rev, place}`; the server takes the file only from the kit, never from the request. Uploading
  is unchanged: PNG, JPEG or WebP by their bytes (`apps/api/src/picture.ts`), size limits, no SVG, nothing after the end.
- **EXIF:** unchanged. The stored logo keeps its bytes and only its owner gets a link to it; the engine writes the picture
  anew before drawing it.
- **Flags:** phone and wide layouts use the same `api.broll`, `api.hooks`, `api.aiEdit` and `edit.motion`, so what the
  server switches off is hidden in both. The server enforces them anyway.
- **XSS:** all new text is rendered by React; no HTML injection, no links built from user text. Look names come from a
  fixed list or are only compared against the preview's own table.
- **Changes to the document:** the colour look controls build patches from fixed names with clamped strength and times,
  the logo from five fixed places. The server validates every patch. Touch controls use the same functions.

## Tests run

- Web: 857 passed, type check clean.
- Phone Playwright, Pixel 7 only: 3 passed. The two iPhone projects were not run (their WebKit build is not installed).
- Editor Playwright (Chromium): 5 passed.
