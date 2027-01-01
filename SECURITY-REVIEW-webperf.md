# Security review: lighter first load and accessibility (p2-webperf)

**Verdict: PASS.** One low. Reviewed `git diff main...c0af35b`.

## Low

- A page's code that does not load (connection lost, or a new deploy under an open tab) reaches only the boundary at the top
  (`apps/web/src/cloud/main.tsx`), which replaces the whole site with "Something went wrong". That takes down
  `UploadProvider`, whose cleanup stops a running upload. Account, Faceless, Privacy, Terms and the post dialog can now fail
  this way; before, only the editor and Templates could. Reload recovers, and what was sent is kept. Fix: a second boundary
  in `Shell.tsx` around `<Outlet />` (keyed by the path), and one round `PostDialog`. Seen with a throwaway test.

## Checked

- Sign-in and flag gates: lazy pages are the same children of `SignedInOnly` and `FacelessOnly`. The early fetch of the
  editor's code on `/edit/...` gets public code only, no data.
- The return address from paying is still cleaned in `main.tsx` before anything reads it.
- CSP, `_headers`, `index.html`, Vite settings and dependencies are unchanged: no new scripts. The built page has one script,
  its own.
- A style from the API is still checked (`parseStyle`) before use, now fetched with the first answer.
- New labels say only clip times and fixed words.

## Tests run

Typecheck clean; unit tests 874 passed; browser tests: built site with its CSP 10, editor 7, phone (Pixel 7) 4, all passed.
