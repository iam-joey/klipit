# Security review: editor round 2 (p2-editor2, 991c96b)

## Verdict: gate PASSED (0 critical, 0 high, 0 medium, 3 low)

Three failing tests at the end of `apps/web/src/cloud/editor/Editor.test.tsx` state what must hold.

## Low

**L1. "Applied" after the server refused the suggestion.** `useAi.apply` takes "the rev is now one higher" for success.
If another window changed the clip once, the PATCH is `stale_edit`, the newer version is loaded (one higher), and the box
says "Applied: ..." beside the conflict dialog. "Undo this" then takes back the other window's change (redo restores it).
Fix: have `send` answer whether its own PATCH was accepted. The note is also keyed on the rev alone, so after "Start
over" it could come back (read, not tested): keep the edit id with it.

**L2. Stop does not keep the request from being sent.** Pressed while the last change is still saving, `ask` goes on to
call `aiEdit` with a stopped signal, and the adapter still POSTs (a credit hold and a job) before it cancels.
Fix: return when `stop.signal.aborted` after `settled()`.

**L3. Closing or reloading the tab does not stop the job.** Only leaving the editor inside the app does. The job runs and
is charged, its id is lost, and another instruction is answered "busy" until it ends. Fix: on `pagehide`, abort and send
the DELETE with `keepalive`.

## Checked and fine

- XSS: the summary, server messages and heard words are React text; the preview draws on a canvas. No `innerHTML` in the
  web source. Heard words lose control characters and are cut off at the document's limits.
- `AI_EDIT_ENABLED`: hiding the box is cosmetic, and the server enforces it: `askAi` answers 503 `not_yet` unless it is
  "true" (`apps/api/test/ai.test.ts`, 14 pass). No API change on this branch. The mock is in development builds only.
- A stale suggestion is never applied over a newer version: the rev is checked in the page, the PATCH names it, the server
  checks it, and it is not offered again by "Make my change again".
- While a suggestion is shown, cards are `inert` (React 19), and editing shortcuts, undo, redo, export and start over are off.
- Going to another screen or another clip aborts and discards.
- Preview fallback (shared with the desktop studio): it only redraws more when the video's clock moves without frame
  callbacks, and clears on pause. Desktop studio tests pass.

## Small, not counted

- "Start over" is allowed while the AI works; the job is not stopped, so the next ask can be "busy" (read, not tested).
- One failed status poll gives up without stopping the job; asking the same words again picks it up.
- The phone layout hides tools; it is not a permission.

## Tests run

Web: 755 pass, type check clean, then the 3 review tests fail. Editor browser smoke, with the AI box: Chromium and WebKit
6 pass. Firefox's three did not run: the downloaded Firefox would not start on this machine. `main` merges clean.
