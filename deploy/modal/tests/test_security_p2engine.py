"""Security review of edit renders (`SECURITY-REVIEW-p2engine.md`). Each test says what goes wrong and fails while it does.

    python3 -m pytest deploy/modal/tests/test_security_p2engine.py      (or python3 -m unittest)
"""

import unittest

from test_orchestrator import Backend, edit_job, no, run


class AnEditThatIsTooSlowForTheSmallMachine(unittest.TestCase):
    def test_its_second_try_is_not_on_the_same_small_machine(self):
        """L1. The machine is chosen by the finished length alone, but the work goes with the source: up to 920 s of a 4K
        upload is decoded and cut, and a resized edit is scanned for faces over that whole stretch. Such a 30 s edit
        times out on `render`, is run on `render` again, and fails: two machines paid for by nobody, and one of the five
        unpaid jobs a day is gone."""
        backend = Backend({("render", 1): no("took_too_long")})
        run(backend, **edit_job(maxSeconds=30))
        self.assertEqual(backend.calls[:2], [("render", 1), ("render_big", 1)])


if __name__ == "__main__":
    unittest.main()
