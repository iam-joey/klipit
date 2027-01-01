# Security review: editing motion graphics (p2-motionux)

**Verdict: PASS.** No security finding. Reviewed `git diff main...fd30e4c`: the website, `packages/editdoc/src/motion.ts`,
tests and one doc. The server, the validator and the engine are unchanged.

## Checked

- **Text:** words, numbers and labels are rendered by React (text, `title`, `aria-label`); no HTML injection. Text made
  from chosen words is cut to the document's limits and stripped of control characters; the inputs keep their `maxLength`.
- **Limits:** the new patches keep 12 at most, 10 s each, one at a time and inside the video. A random run of 90,000
  operations (48,000 patches applied, over a plain and a reordered example) produced none the validator refused. The
  server validates every patch as before.
- **Flag:** with motion off there is no Motion tab, box, marks on the bar or "Add motion". The server still refuses adding
  or changing a moment; removing stays allowed.
- **Undo:** "Remove all motion" is one change, so one Undo brings back exactly those moments and the switch.

## Tests run

- Web: 859 passed. Editdoc: 54 passed. Type checks clean.
- Phone Playwright, Pixel 7 only: 3 passed (the iPhone projects' WebKit build is not installed).
- Editor Playwright (Chromium): 6 passed.
