# Security review: templates and brand kit (p2-brand, 43e98e7)

## Verdict: gate PASSED (0 critical, 0 high, 0 medium, 1 low)

## Low

**L1. A JPEG with something after its end is taken.** `picture.ts` says a file that is also something else is refused.
For JPEG only the last two bytes are looked at, so a whole JPEG, then any payload, then `FF D9` passes (PNG does refuse
trailing bytes). It is served from the storage host as `image/jpeg`, so nothing runs today, and the planned re-encode in
the engine drops it. Fix: walk the scan to the first real end marker and require it at the end of the file, or say in the
comment and document that the probe does not promise this.
Test (fails until fixed): `apps/api/test/brand.test.ts`, "refuses a JPEG with something after its end".

## Checked and fine

- Upload: one fixed key per person; the link signs `content-length` and `content-type` and lasts 10 minutes (the local
  storage refused another type and another size; real R2 was not tried). `complete` checks size and kind again before
  reading, reads the bytes' own format, and writes those same bytes under a random name no link can write to.
- No SVG, GIF or animation; 2 MB; 16 to 4096 a side; 10 uploads a day. The stored content type is the probed one.
- Serving: a signed link on the storage host, not the site's origin; the site's CSP allows it for images and it is only
  used in `<img>`. There is no `nosniff` or `attachment` on it; browsers do not sniff an `image/*` answer into a page.
- Ownership: every brand and template query names the signed-in user; another's template is 404. The default template of
  a clip is read only after the clip is shown to be the caller's.
- Templates: unknown fields refused (also `__proto__`), every value an enum, range or short text; no path, asset, word or
  time. `stylePatch` goes through the document's own validator and is skipped when it does not fit.
- Limits: 20 templates counted inside the insert, one default by a unique index, one logo.
- XSS: names and colours are React text and inputs; colours are `#rrggbb` on the server.
- Deletion removes both tables and the whole user folder, and sweeps the folder again for a day. Export has both.
- Behind `EDITOR_ENABLED`; the template is attached to new jobs only with it on, and is not sent to the engine.

## Before the engine draws the logo

The Worker does not decode pixels. Keep the four steps in `docs/phase2-editing.md`: probe again, name the input format,
time limit, re-encode. A WebP's canvas size is not compared with the picture inside it.

## Small, not counted

- A deleted or changed template stays as a copy (name, settings, end card text) in the jobs made while it was the
  default, until the account is deleted; the privacy page says templates are kept until removed.
- "Remove logo" at the same moment as an upload's `complete` can leave that file in the person's folder.

## Tests run

API 334 pass and type check; web 767 and type check; editdoc 33; API end-to-end run (with the logo) passes; security
suite passes (exit 0) against `wrangler dev` with the editor on. Then the new test fails as intended.
