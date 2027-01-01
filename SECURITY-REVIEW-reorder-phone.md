# Security review: moving parts, and the editor on phones (p2-reorder-phone e250572, against p2-editint)

## Verdict: gate PASSED (0 critical, 0 high, 0 medium, 1 low)

The diff is the website only: no API, engine or Modal change, and no new input the server trusts. The one finding is not
a security hole but is worth fixing before the merge.

## Low

**L1. On a tablet held sideways, the on-screen keyboard swaps the whole editor and what was typed is lost.** A finger
screen at most 500 px high now counts as a phone, and `index.html` now has `interactive-widget=resizes-content`, by which
Android's keyboard makes the page lower. A 1180 x 820 tablet falls to about 430: the desktop tree is replaced by the
phone one, the box loses focus and its text (AI box, title, a word being fixed), the keyboard closes and the desktop
layout comes back. Typing is then not possible there. Emulated in Chromium by lowering the viewport; not tried on a
device. iOS does not resize the page, so is not expected to be hit.
Fix: choose the phone layout by what the keyboard does not change (for example `max-device-height`, or do not change
layout while a text box has the focus).
Test: `what is being typed stays when the keyboard opens` (`apps/web/e2e-editor/editor.spec.ts`,
`npm run test:e2e:editor -- -g "review:"`).

## Notes (no change needed for the gate)

- On a phone, if the AI's suggestion arrives while another tab is open, every tool there is dead and nothing says why
  (the "Showing the suggestion" line is left out on phones).

## Checked and fine

- Limits: 20 steps back and 8 readings are held by `parseEditDoc` on the server for every patch, undo and redo, and again
  by the engine (`clips/check.rs`). The editor only words the server's refusal.
- Export cost: far-apart parts are held to 15 minutes from first to last whatever their order (API and `render` step);
  any step back goes to the big machine (tested in Modal's tests); the price and cap do not depend on the order.
- Undo: 1363 random moves on the three example documents, split into many parts, with and without a shared transition,
  were each undone to the very same document; none made an export that is refused.
- Touch and XSS: no HTML from strings, links or `eval`; handlers only call the same patch functions as the buttons; a
  part is found by its id when its turn comes. While a suggestion is looked at, the other tools are `inert`.
- Desktop: same tools and shortcuts; the preview's new part-by-part playing passes the unit and browser tests.

## Tests run

Web 813 and type check pass; editor browser tests 3 pass (Chromium) and the new one fails as intended; phone emulation 7
pass, 2 skipped (iPhone SE and 14 in WebKit, Pixel 7 in Chromium); the edit-my-video stack test 3 pass.
