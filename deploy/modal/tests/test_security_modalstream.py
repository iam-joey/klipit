"""Security review of rendering while picking (`SECURITY-REVIEW-modalstream.md`). Each test says what goes wrong and
fails while it does.

    python3 -m pytest deploy/modal/tests/test_security_modalstream.py      (or python3 -m unittest)
"""

import importlib.util
import threading
import unittest
from unittest import mock

import common  # noqa: F401 - puts deploy/modal on the path


@unittest.skipUnless(importlib.util.find_spec("modal"), "the modal package is not installed")
class ACancelWhileThePickIsStillWaitingForAMachine(unittest.TestCase):
    def test_closing_leaves_no_pick_call_that_was_never_cancelled(self):
        """L1. The second try of `pick` waits for a container (`pick_big` has two) while the first try's renders finish,
        and the person cancels at a `clip_ready`. A generator call says its id only once it runs, so `stop()` has nothing
        to cancel: `close()` gives up after 5 s, `spent` is read, `run_job` returns, and the queued call runs later with
        nobody to cancel it or to count what it pays for."""
        import app

        starts, cancelled = threading.Event(), threading.Event()

        def pick(step, payload):
            starts.wait(30)
            yield {"call": "fc-queued"}
            cancelled.wait(5)
            yield {"result": {"ok": True, "output": {}, "seconds": 1.0}}

        function = mock.Mock()
        function.remote_gen = pick
        call = mock.Mock()
        call.cancel = cancelled.set
        with mock.patch.object(app.modal.FunctionCall, "from_id", lambda name: call):
            running = app.ModalBackend({"pick_big": function}).running()
            running.start("pick", "pick_big", "pick", {})
            # A machine is free 7 s after the cancel.
            later = threading.Timer(7, starts.set)
            later.start()
            try:
                running.close()
                self.assertTrue(cancelled.is_set(), "the job was closed with its pick still to run")
            finally:
                later.cancel()
                starts.set()


if __name__ == "__main__":
    unittest.main()
