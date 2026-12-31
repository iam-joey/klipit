# Security review: the editor screen, draw-cost caps and the filter graph file (p2-editor)

Reviewed `git diff main...p2-editor` (41be149, 03dd57c). 2027-01-01.

**Verdict: gate passed.** No critical, high or medium; 3 low. Failing tests for the three:
`apps/web/src/cloud/editor.review.test.ts`, `packages/editdoc/test/review-editor.test.ts` and
`process::tests::a_filter_graph_file_is_readable_and_writable_by_its_owner_only`.

Without them: web 723/723 and type check; editor smoke test passes (Chromium); editdoc 27/27; engine lib 1542 passed,
6 ignored (with `packages/captions` installed). Merges into main (220fdbb) without conflicts.

## Low

### L1. The editor's address carries the video's id into error reports
`apps/web/src/cloud/scrub.ts:9` cuts the id out of `/jobs/:id` and `/uploads/:id`, not the new `/edit/:jobId/:clip`. So
Sentry (request address, navigation breadcrumbs) and PostHog's address properties get it, against W8 and the comment
there. **Fix:** add `edit` to the pattern.

### L2. Stickers are counted at the canvas's rate, drawn at the source's
`packages/editdoc/src/validate.ts:203` `seconds * doc.canvas.fps`. The canvas is held to 60 (`apps/api/src/seed.ts`), the
asset may say up to 240, and the engine renders at the source's rate (`export/plan.rs`). On a 120 fps upload the cap lets
through twice the pictures (about 20 minutes of drawing against a limit of 15). Self-inflicted and behind
`EDIT_RENDERS`. **Fix:** count with the larger of the canvas's and the main asset's `fps`.

### L3. The filter graph file is made with ordinary permissions under a name that can be guessed
`crates/engine/src/process.rs:624-626`: `std::fs::write` to `$TMPDIR/clipkit-graph-<pid>-<n>`, mode 0644, opening
whatever is already there. ffmpeg does what the file says (`movie=` reads files), so on a host with a shared `/tmp`
another user could try to put the file there first. Linux's protected_regular/symlinks, one tenant per Modal container
and a private `TMPDIR` on macOS leave little of this. A killed process leaves the file behind.
**Fix:** `OpenOptions::new().create_new(true).mode(0o600)`, or write it in the job's work folder.

## Held

- Graph content: the file holds byte for byte what `-filter_complex` held. Captions and titles are never text in the
  graph (they are pictures, listed in an ffconcat file that refuses control characters); there is no `drawtext` or
  `subtitles` filter; paths go through the unchanged `filter_path`. No user-controlled name reaches the file's path. It
  is removed after success, failure and cancel, and lives until ffmpeg has ended at all three callers.
- Sticker and overlay caps: applied by the validator every change goes through.
- XSS: words and titles are React text and attributes, or canvas `fillText`; no `innerHTML` or `eval` in the editor,
  preview, captions or editdoc code. Sentry breadcrumbs record no clicks, PostHog has autocapture off.
- Production: `services.edits` is null unless `?mock` in a development build, so `/edit/...` shows "Editing is not open
  yet" (the page checks it itself, not only the button). A `vite build --mode cloud` has none of the stand-in or its
  sample in any file.
- Ownership is the server's (`SECURITY-REVIEW-editapi.md`); the page asks only for what the address names.
- Drafts: only the stand-in writes to `localStorage` (document and history; no links, tokens or keys).

## Not security

`model.ts` `split` rounds the cut to a millisecond. When that rounds up past the player, the player is still in the first
half, so "Delete part" right after "Cut in two here" removes the first half (seen in a run with an older WebKit).

## When the real adapter is written

Encode every id put into an address, keep documents and signed preview links out of `localStorage`, and clear anything
kept there at sign-out.
