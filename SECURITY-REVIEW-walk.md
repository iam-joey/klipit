# Security review: six fixes from the full walk, and dev-stack --all-on (p2-walk)

## Re-check at df98676 (main a96388e merged)

Merge gate: **FAIL**, on the typecheck only; no security finding.

- `npm run check` in apps/api fails: `scripts/dev-stack/all_on_worker.ts:128` passes three arguments to
  `api.scheduled`, which takes two. The new `test/devstack.test.ts` brings the file into the typecheck. Fix:
  `return api.scheduled(controller as never, env);` (tried here: the check passes; not committed).
- Tests pass: API 437, web 869 (tsc passes), editdoc 54 (check passes), orchestrator 74. Rust not run.
- `atStart`: optional, true or false only (`validate.ts`; a temporary test showed other values and misspelt keys are
  refused, and the server validates with the same function). Records stay capped by `MOST_CUTS` and the document's size
  limit. The engine ignores the field.
- The four lows are fixed: a name in another script becomes "video"; the comment says where the name goes; the
  stand-in worker serves nothing unless `APP_URL` and `API_URL` are this computer; "here" during the best moment is the
  picture on screen.

## First review (b54f36f)

Reviewed: df61528, e6f0e1e, b54f36f (merge base cfda633) against main d629caf. API: 434 tests pass, typecheck passes.
Web: 852 tests pass, tsc passes. Modal orchestrator: 73 tests pass. Rust tests were not run (another Rust build was
running on this machine); the Rust changes were read only. Nothing real was called.

Merge gate: **PASS**. Four low findings, nothing medium or higher.

**Before merging:** it no longer merges cleanly with main (p2-editor3 landed). Two conflicts, both "keep both sides":
`EditorPage.tsx` (`still` and `playerAt`) and `edits.ts` (the `LogoPlace` and `PreviewClip` imports). A trial merge
resolved that way: web 862 tests pass (one timed out once under load, passed on the rerun), tsc passes.

## Low

- **A file name in a non-Latin script titles the video "mp4".** `cleanName` (apps/api/src/uploads.ts:38) turns every
  other character into "-", so `मेरा इंटरव्यू.mp4` is stored as `mp4`; that is now the title (it was "video").
  `My talk (final).mov` becomes "My-talk-final-". Fall back to "video" when nothing of the stem is left, or keep a
  separate display name with letters of any script (still without control characters or folders).
- **The comment at apps/api/src/uploads.ts:95 is now wrong**: for "Edit my video" the file's name does go to the engine
  (admission.ts:83). It does not reach an AI or speech service: uploads are `Kind::File`, which gets no spelling context,
  no key terms and no title in the post text, and the cutting prompt is given no video information. That is all that
  keeps the privacy page's sentence true, so say so there, and never send the name for a `clips` job (picking prompts
  do include the title).
- **`scripts/dev-stack/all_on_worker.ts` has no guard of its own.** `/api/__fake/pay` signs a payment webhook for
  whoever asks, so deploying that entry would give away credits. Nothing deploys it (deploy/cloudflare builds
  apps/api/src/index.ts). Refuse to serve unless `APP_URL` and `API_URL` are this computer.
- **While the best moment is playing, "here" means the clip's start** (`playerAt()` is 0 in EditorPage.tsx): a split or
  something added at the player acts there, not on the picture seen.

## Checked and holding

- File name: the API keeps at most 100 of `A-Z a-z 0-9 . _ -`, last path part only; React shows it as text. The engine
  drops folders again, takes the file's ending from the stored key and not from the name, and names no file after it.
  No path leak.
- Best moment: the shift is only in what the player shows; edits are still made in clip seconds and checked by the
  server as before. The opening is validated (editdoc `validate.ts`: ends after it starts, limited length, inside the
  video), clamped when lowered, and kept by the engine only when it lies inside a kept part.
- `recipe` in the answer of opening an edit is read from the signed-in person's own clip file and is never accepted back
  from the browser. The export takes only `best_first` more from the document than before.
- Exports are listed only for their owner; an export still cannot be opened in the editor.
- `--all-on`: the flags and made-up keys go only on the `wrangler dev` command line, bound to 127.0.0.1; the stand-in
  worker refuses every address outside this computer (live Dodo included).
