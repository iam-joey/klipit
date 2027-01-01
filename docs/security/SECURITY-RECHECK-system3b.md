# Quick gate of r-system3b at 378ab3f

**PASS.** No medium or higher. L8 is now fixed, and the key rotation gap of the last re-check is closed.

## The shared limit
`crates/engine/limits.json` cannot be changed while running: built into the engine, bundled into the Worker (seen in a
`wrangler deploy --dry-run` bundle), and added to both Modal images at deploy. Nothing reads it from a user's folder.
The Modal images were not built.

## Older notes
Yes: a note signed the old way (`SIGNUP_HASH_SECRET`, e80cde3) no longer counts, and after a restore that account
would come back, as would one deleted before there were notes; `RESTORE.md` step 5 redoes those by hand only if the
bucket was lost. No migration is needed today: nothing on this Mac shows the cloud API was ever deployed (no go-live
state, no deploy env file), so there should be no such notes. Cloudflare itself was not asked.

**Low:** if e80cde3 did run somewhere, put the value of `SIGNUP_HASH_SECRET` into `DELETION_NOTE_KEY_PREVIOUS`. The
signed words are the same, so its notes count again. No code is needed, but it is written down nowhere else.

## Rotation
Notes are checked against the key and every earlier one, each at least 32 characters. Deploy refuses without a key,
does not delete `_PREVIOUS` as it does the other two, and setup does not replace a key the Worker holds. Without a key
an account cannot be deleted (it throws before anything is removed).

## Tests
API 488/488 and tsc clean, engine and step all pass (engine lib 1667, 8 ignored), Modal 135 OK (9 skipped), deploy and
admin 28/28. main is now f4b67a6: merges cleanly, and on the merged tree tsc, API 490/490 and deploy 28/28 pass.
