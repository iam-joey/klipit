"""Review of compute cost (SECURITY-REVIEW-engine2.md): a machine that ran is told of, however the job ends."""

import unittest

import common  # noqa: F401 - puts the modules on the path
import orchestrator
import sizes
from events import Cancelled
from test_orchestrator import Backend, no, ok, run

#: Too large for a float: `json.loads` takes it from a step's answer as it is.
HUGE = 10**400


def compute_told(events):
    return sum(line["costUsd"] for event in events for line in event.get("usage") or [] if line["kind"] == "compute")


def cost(*functions, seconds=2.0):
    return sum(sizes.compute_cost(function, seconds) for function in functions)


class ComputeIsNotLost(unittest.TestCase):
    def test_a_number_too_large_for_a_float_is_not_a_number(self):
        self.assertIsNone(orchestrator.number(HUGE))

    def test_a_step_cannot_hide_its_machine_with_a_huge_number(self):
        backend = Backend({("fetch", "fetch"): ok({"video": {}, "usage": [{"kind": "proxy", "units": HUGE}]}, seconds=600.0)})
        _, events = run(backend)
        self.assertGreaterEqual(compute_told(events), cost("fetch", seconds=600.0) - 1e-6)

    def test_renders_that_ended_are_told_of_when_the_job_is_cancelled(self):
        backend = Backend({("render", 1): no("bad_file"), ("render", 2): no("bad_file")})

        def cancel(event):
            if event["type"] == "clip_ready":
                raise Cancelled()

        outcome, events = run(backend, send=cancel)
        self.assertEqual(outcome["status"], "cancelled")
        # fetch, transcript, pick and the clip that was ready, then the two that had failed before it (1 s each).
        ran = cost("fetch", "transcript", "pick", "render") + 2 * cost("render", seconds=1.0)
        self.assertGreaterEqual(compute_told(events), ran - 1e-6)

    def test_an_unexpected_error_does_not_drop_what_was_not_told_yet(self):
        class NoSecondGrant(Backend):
            def grant(self, step, payload):
                if step == "render" and ("render", 1) in self.calls:
                    raise RuntimeError("no grant")
                return super().grant(step, payload)

        outcome, events = run(NoSecondGrant({("render", 1): no("crashed")}))
        self.assertEqual(outcome["status"], "failed")
        # Every render that was run, the one that failed included.
        ran = cost("fetch", "transcript", "pick", "render", "render") + cost("render", seconds=1.0)
        self.assertGreaterEqual(compute_told(events), ran - 1e-6)


if __name__ == "__main__":
    unittest.main()
