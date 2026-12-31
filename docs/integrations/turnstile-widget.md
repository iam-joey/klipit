# Turnstile widget on the website

Read on 2026-12-31. Code: `apps/web/src/cloud/Turnstile.tsx`. Checking the token is the API's job.

The widget is on sign up, forgotten password, and sign in after three failed tries (or as soon as the API answers `turnstile_failed`); the token goes
in the request body as `turnstile`.

- Explicit rendering: load `https://challenges.cloudflare.com/turnstile/v0/api.js?render=explicit`, then `turnstile.render(element, { sitekey, callback, … })`;
  `reset` after a refused form (a token works once and lives 300 seconds); `remove` when the form goes away.
- `VITE_TURNSTILE_SITEKEY` switches it on. Without it the form shows that the check is off and sends Cloudflare's dummy token `XXXX.DUMMY.TOKEN.XXXX`, which
  only the test secret keys accept; a real secret refuses it, so a site built without a site key cannot sign anyone up (it fails closed).
- Test site keys: `1x00000000000000000000AA` always passes, `2x00000000000000000000AB` always fails, `3x00000000000000000000FF` forces the puzzle.
  Test secrets for the API: `1x0000000000000000000000000000000AA` passes, `2x0000000000000000000000000000000AA` fails.
- CSP: `script-src` and `frame-src` need `https://challenges.cloudflare.com`.

## Links

- https://developers.cloudflare.com/turnstile/get-started/client-side-rendering/
- https://developers.cloudflare.com/turnstile/troubleshooting/testing/
