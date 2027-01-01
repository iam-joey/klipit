# Security review: motion graphics (p2-motion)

**Verdict: PASS** (re-check at a0f0487). The first review, at f10932a, failed on M1 and M2. Both are fixed, and so is L1.

## Earlier findings

- **M1 (medium), fixed.** A moment now keeps clear of every caption, title and hook item drawn while it is on, and of the faces
  in every part it runs over (`packages/captions/src/scene.ts` `motionItems`).
- **M2 (medium), fixed.** The caption zones come from the captions as drawn, so "behind" is right with and without a matte. A
  moment with too little room for its kind is left out, with no dimming (`LEAST_ROOM` in `motion.ts`).
- **L1 (low), fixed.** With the flag off, a change that only unpins a moment from a cut part is allowed (`addsMotion` in
  `apps/api/src/edits.ts`). Adding or altering one is still refused. Arrays and new ids are still refused by validation.

The 4 review tests are unchanged and pass.

## Merge of main (71ee300)

Nothing dropped. The result differs from git's automatic merge only in `apps/web/src/cloud/editor/EditorPage.tsx`, the one
conflict: main's new layout is kept, and the motion box is in both the tabbed and the wide layout.
The box now shows in the Style tab on phones too; before it was hidden there.

## New notes (low, no fix required)

- A moment with no room is still listed in the editor, which does not say why the preview shows nothing. Seen with captions
  "behind" and a matte (podcast layout, every kind) and with a quote under captions "over" (hinglish layout).
- Card templates (post, news and the like) are not avoided. The cloud edit document cannot make one today.

## Tests run at a0f0487

- Engine (cargo): 1614 of the library tests passed and one timing test failed under heavy load; it passed alone. The other
  test groups passed.
- Web: 837 passed. API: 392 passed. Editdoc: 52 passed. Captions: 252 passed, 1 skipped. Type checks clean.
- A sweep of 6,000 scenes (three layouts, every caption place, all kinds, with and without matte, captions and hook) found no
  moment on a caption or title, outside the safe area or under the buttons.
