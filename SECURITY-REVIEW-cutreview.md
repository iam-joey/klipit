# Security and edge-case review: p2-cutreview (checking what "Edit my video" cut)

Head 5530142 against main d77ac00. Web only.

**PASS.** Nothing medium or higher. Four low.

## Checked

- Patches: the switch and "Bring back" build ordinary editdoc patches (`cuts.ts`), applied by the unchanged `PATCH /api/edits/:id`: ownership, `rev`, 256 KB body, `applyPatch` with every document limit, and the source video cannot be changed. With 300 and 1,000 cuts every switch passed `applyPatch`; patches were under 45 KB.
- Nothing paid: the new paths only open the edit, patch it and play the preview. No render or AI call is made; export is still the paid render.
- Preview sound: the same `media.videoUrl` the editor's picture uses, a short-lived signed link under the signed-in user's own prefix (server unchanged). Only `http(s)` links are accepted.
- Missing preview: no URL shows "no sound to play here" and no "Original" button; a dead link shows an error notice.
- XSS: words are rendered as text and in `aria-label`; no `innerHTML`; `?view=cuts` is only compared.

## Low

- **L1.** `apps/web/src/cloud/editor/useStretchPlayer.ts:36`: after one failed load, "Try again" does not ask for the file again (the element keeps its error while `src` is the same; confirmed in Chromium: one request for three presses). A reload of the page cures it. Fix: `element.removeAttribute("src")` when it fails.
- **L2.** `apps/web/src/cloud/CutSummary.tsx`: `edit.rev > 0` is also true when a default template was put on the edit when it was made, so "This counts your changes in the editor" shows to someone who changed nothing.
- **L3.** `CutList.tsx` "Bring back all" and the switch are built on the page's thread. At the limits (2,000 cuts, 500 parts) "Cut more" took 20 to 30 s in the test runner (`setStrength`, unchanged here, halves its batch until it fits); 300 cuts take milliseconds.
- **L4.** At the 500-part limit, putting back one kind can leave more parts than a document may hold, and the change is refused. Nothing is lost.

## Tests

`tsc --noEmit` clean. Web tests: 881 of 882; the one failure (`posting.test.tsx`, a timeout under load) passes alone. API edit tests 36 passed. Playwright: editor (Chromium) 7 passed; phone (iPhone SE, Pixel 7) 7 passed, 1 skipped by design.
