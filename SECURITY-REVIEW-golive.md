# Security review: p1-golive (`scripts/golive.mjs`, the test server on the tailnet, `FRONT_SECRET`)


## Re-check of the three lows (`p1-golive-lows` at 61c039a, base 77ba480)

**PASS.** L1, L2 and L3 are fixed. Nothing medium or higher. One new low.

- L1 fixed: SIGHUP, SIGINT and SIGTERM leave no `secrets.json` (SIGKILL cannot be caught).
- L2 fixed: `config.json` holds the Keychain service name only; `serve.mjs` reads the secret with `security find-generic-password` (names on the command line, value on stdout) and does not log it. Writes go to `security -i` on stdin. In a full run against stand-ins no made secret or key was on any command line, and none was in any file apart from the stand-ins' own records.
- L3 fixed: the code is kept in the Keychain and given again while it has uses left and has not expired. Past the newest 100 invites it is not found, and a new one is made.
- New, low (L4): `deploy/cloudflare/lib/deploy.mjs:24-33`: the signal listeners act only at the next event-loop turn. `kill <pid>` of the script alone leaves no file, but the synchronous steps that follow (on to `tailscale serve`) still run before it exits 143. Ctrl-C reaches the running program too and stops it there. Fix if wanted: have the callers `await` one event-loop turn after `withSecretFile`.

Checked: the deploy and admin script tests 28 passed; `--dry-run` with stand-ins only read the Keychain and `tailscale status` / `serve status`, and wrote nothing.

## Verdict: PASS (0 high, 0 medium, 3 low)

Head `fa2003d` against `main` `9e72421` (a trial merge has no conflicts).

Tests: API 438 passed, API type check clean, the deploy and admin script tests 24 passed. A dry run with made-up keys
and recording stand-ins only read the Keychain and `tailscale status`: nothing written, no key printed, and
`PAYMENTS_ENABLED=true` and a Dodo key left in the shell were ignored. Nothing was run against a real service.

## Checked and holding

- **Secrets.** Typed keys are not shown, go to `security` on standard input (no command line, no shell history), are
  redacted from what the script prints, and reach only the program that needs them. Secrets files are 0600 and removed.
  The state file holds no key. Worker invocation logs are off, so the front's header is not logged.
- **`FRONT_SECRET`.** 256 random bits, compared as SHA-256 digests with `timingSafeEqual`. Every route is under `/api`,
  `/internal` or `/__test` (local only), and the router matches exact path parts, so no other spelling reaches an `/api`
  handler. It goes up in the same `wrangler deploy` as the code, and preview addresses are off.
- **What stays public.** `/internal/jobs/:id/events` needs the engine's signature over job id and time;
  `/internal/admin/*` needs the admin secret and counts wrong tries; the Dodo webhook answers 404 with Dodo not set up.
- **The front.** Listens on this computer only, turns away other host names, never passes `/internal` on, drops a
  visitor's own `x-clipkit-front` and forwarding headers, and serves no file outside the build. `funnel` on its port stops
  the script.
- **Payments.** Forced off; no Dodo key is sent.
- **Again.** A second run makes no database, bucket, queue or secret twice.
- **`--dry-run`.** As tried above.

## Findings

### L1 (low). Ctrl-C can leave every Worker secret in a temporary file

`withSecretFile` (`deploy/cloudflare/lib/deploy.mjs`, also used before this branch) removes the file in `finally`, which
does not run when SIGINT ends the script during `wrangler deploy` or `modal secret create`. Tried: `secrets.json` stays
in `$TMPDIR` (0600, in the user's own folder). Fix: remove it on SIGINT and SIGTERM too.

### L2 (low). The front's secret is kept in plain text

`~/clipkit-test/config.json` holds `FRONT_SECRET` (0600). It only opens `/api`, which anyone on this Mac can reach
through the front anyway. `golive-serve.mjs` could read it from the Keychain instead.

### L3 (low). Each run that passes makes another invite code

Five uses, 14 days, printed. Only the tailnet can sign up, but running the script again to update the server adds
codes that stay usable.

## Notes

- Posting sign-in callbacks and b-roll preview links are built from `API_URL`, here the public workers.dev address, so
  the lock would answer them 404. Both are off; give them the site's address before turning either on here.
- Through the front every tester has this Mac's address, so the per-address sign-up and sign-in limits are shared.
- An `ADMIN_SECRET`, `SIGNUP_HASH_SECRET` or `FRONT_SECRET` already exported in the shell is used in place of the
  Keychain's. Run it from a clean shell.
