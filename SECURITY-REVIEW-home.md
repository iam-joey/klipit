# Security review: p2-home (new home screen and result screen)

Head 494ecde against main d5f119a.

**PASS.** Nothing medium or higher. One low.

- Link box: the check (`apps/web/src/cloud/words.ts` `youtubeLink`, and `youtubeUrl` in the API) is unchanged. Only `https` on the YouTube hosts with an 11-character id passes, so `javascript:`, `data:` and look-alike hosts are refused. What is sent is rebuilt from the id, so its length is fixed, and the typed text is only ever the value of the input.
- Price: both cards go through one `useNewJob`. The button is disabled, and `make()` returns, until there is an estimate for exactly the request being sent, and while credits are short. A changed request drops the old price.
- Flags: "More" shows idea videos only with `faceless`, posting only with a non-empty `posting` list, logo and colours only with `brand` and `editor`. "Edit my video" only with `editor`. A test covers the row being absent.
- Upload: `VIDEO_ACCEPT`, the drop handler, `uploads.tsx`, `UploadPanel.tsx`, the bridge and the API are unchanged.
- XSS: no `innerHTML` or `dangerouslySetInnerHTML`; new links go to fixed paths.
- Low: `apps/web/src/cloud/NewVideo.tsx` `UploadCard`: after "Clips" is chosen, the card still says "You get one finished video" (the price and button are right). Fix: choose the sentence by `whole`, not `offered`.

Checked: `tsc --noEmit` clean, web tests 872 passed. The browser (Playwright) specs were not run.
