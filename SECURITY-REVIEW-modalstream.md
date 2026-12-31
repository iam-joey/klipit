# Security review: rendering while picking (`p1-modalstream`, a06212e)

**Verdict: PASS** (gate). No critical, high or medium finding. One low, with a failing test.

Reviewed: `git diff $(git merge-base main HEAD)..HEAD`, mainly `deploy/modal` (`crates` is the `p1-fastpick` work passed
at 53e02cd). Merges cleanly with `main` (220fdbb, and 223b4c5 which arrived during the review).

On the merge with 223b4c5: `clipkit-step` 47/47; Modal tests 76/76 with `modal` installed (nothing skipped), plus the one
new test below, which fails.

## Findings

### L1 (low): a cancel can leave the second try of `pick` to run

- Where: `deploy/modal/app.py` `ModalBackend.streamed` (`stop` / `cancel`), `orchestrator.py` `Running.close` (5 s join).
- How: the first try of `pick` fails after telling clips; the second (`pick_big`, two containers) waits for a machine
  while the first try's renders finish; the person cancels, seen at a `clip_ready`. A generator call says its id only
  once it runs, so `stop()` has nothing to cancel. `close()` gives up after 5 s, `spent` is read and `run_job` returns.
  The call is cancelled only if the orchestrator's container is still up when the id arrives.
- Cost: at most one more `pick` (bounded by the job's spend limit), not counted in the daily caps. The person pays
  nothing for it.
- Fix: for a stopped stream whose id is not known yet, have `close()` wait for the id (up to the function's timeout)
  and cancel before `spent` runs; or run `pick` as a spawned call, which has its id at once.
- Test: `deploy/modal/tests/test_security_modalstream.py`.

## To check at the first deploy (cannot be checked here)

- `pick` and `pick_big` are now generators with `restrict_modal_access=True`. Run one real job: what they yield must
  reach the orchestrator. If it does not, every job fails at `pick`.
- Cancel a real job while it picks, and see in Modal's dashboard that the `pick` container stops.

## Notes (accepted or minor)

- A cancel between an early clip and the end of `pick` leaves the picking unpaid by the person (at most the 3 early
  clips). It is in the daily caps. Such a job has a charge, so it is not one of the 5 unpaid jobs a day.
- A bad answer from `pick` (`numbers`) or a failed sweep after renders started stops those renders, where a failed
  `pick` lets them finish. Delivered clips stay charged; the stopped ones are not.
- `partial` takes the place of the pick's own code (`spend_limit`, `key_refused`, `no_credit`): the alert still fires,
  the cause is only in the logs.
- `spent` runs as soon as the cancel is sent: a model call in flight at that moment may not be counted.
- A cancel is seen only in the answer to an event, and none is sent while `pick` runs before its first clip (as before).

## Checked and holding

- Renders: only `n` is taken from a told line, an integer from 1 to the job's `maxClips` (at most 60), each started once,
  also across the second try. Told lines are at most 200 a run. How many run at once is `max_containers`, under the
  global cap.
- A pick that fails for good: no new clip is started, started ones finish (with their second try), `spent` runs once,
  `failed`/`partial` is sent, the hold is released, no final charge.
- Cancel: the pick is stopped by its call id and renders by theirs; `spent` runs only after the stop (except L1); what
  ran goes in one closing event.
- `partial`: blame "either", so it alerts; it has delivered clips, so it has a charge and is not counted as unpaid. The
  website shows a failed job's clips.
- Events: signing is unchanged; every `seq` in a job is distinct whatever order clips arrive in; the API needs no order.
- Secrets and walls: per function as before; a told line carries nothing that reaches a key, a path or a price.
