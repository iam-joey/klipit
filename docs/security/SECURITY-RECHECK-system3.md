# Re-check of SYSTEM-REVIEW-3 at e80cde3

**PASS.** The medium is fixed. One low claimed fixed (L8) is not.

## Fixed
M1, L1, L2, L3, L4, L6. The two M1 tests in `apps/api/test/review/round3.test.ts` pass unchanged, and the three SQL
commands of step 3 run against the migrated schema. Deletion notes are signed per account; one that is not signed does
nothing.

The `ready.test.ts` change (500 to 403) does not weaken it: 403 still checks "refused, never asked again", and a new
test checks that 429 and 500 go later and are not counted. The idempotency key and the one-day window keep a retry
from sending twice or going on for ever.

## Low
- **L8 not fixed.** The API now takes a stretch of up to 901 s, but the engine still refuses anything over 900
  (`crates/step/src/edit.rs:22` and `:157`; its own test refuses 901). Such an export is now queued and then fails,
  where before it was refused at once. Fix: `MOST_STRETCH = 901.0` and 902 in that test.
- **New: the notes stop counting if `SIGNUP_HASH_SECRET` is changed** (`apps/api/src/tombstones.ts`).
  `docs/security/incident-plan.md:54` allows that after a leak. A restore afterwards brings those accounts back, and
  `deletions apply` answers `deleted: 0`. Fix: accept a previous value too, or say there to delete by hand.
- L2, rest: switching `EDITOR_ENABLED` off still starts queued `ai_edit`, `broll` and `hooks` jobs.
- L4, rest: one ready mail that always times out or answers 5xx holds the others back until it is a day old.

## L5 and L7 left open
Acceptable: L5 needs the person's own two actions, and L7 fails closed with posting off. The branch does not record
the reasons.

## Tests
API 484/484, web 914/914, tsc clean in both, deploy and admin 28/28, Modal 133 OK (9 skipped). Engine not run (no Rust
changed). main is now 8e04083: merges without conflicts, merged tree not tested.
