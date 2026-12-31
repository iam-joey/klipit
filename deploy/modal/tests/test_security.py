"""Security review of the glue (`SECURITY-REVIEW-lane2.md`). Each test says what an attacker does and fails while it works.

The attacker assumed for the first three has taken over a step that reads a stranger's media: its stdout is then theirs, and
the orchestrator, which holds the bucket's keys and the events secret, believes it.

    python3 -m pytest deploy/modal/tests/test_security.py      (or python3 -m unittest)
"""

import socket
import threading
import time
import unittest

import common  # noqa: F401 - puts deploy/modal on the path
import local
import orchestrator


class Backend:
    """Answers as the steps would; `outputs` replaces what a step says."""

    def __init__(self, picked=None, render=None):
        self.picked = picked or [{"n": 1}]
        self.render = render or (lambda n: {})
        self.renders = 0

    def grant(self, step, payload):
        return {}

    def trusted(self, step, payload):
        return {"ok": True, "output": {"bytes": 0, "removed": 0}, "error": None, "oom": False, "seconds": 0.0}

    def run(self, function, step, payload):
        output = {"usage": []}
        if step == "fetch":
            output["video"] = {"duration": 60, "width": 1280, "height": 720}
        elif step == "pick":
            output["clips"] = self.picked
        return {"ok": True, "output": output, "error": None, "oom": False, "seconds": 1.0}

    def fan_out(self, function, step, payloads):
        for index, payload in enumerate(payloads):
            self.renders += 1
            n = payload["clip"]
            output = {"n": n, "title": "t", "seconds": 30, "key": f"u/u1/j/j1/clips/{n}.mp4", "usage": [], **self.render(n)}
            yield index, {"ok": True, "output": output, "error": None, "oom": False, "seconds": 1.0}


def run(backend, **more):
    events = []
    orchestrator.run_job(common.job(**more), backend, events.append)
    return events


class WhatAStepSaysIsNotBelieved(unittest.TestCase):
    def test_a_pick_cannot_start_more_renders_than_the_job_asked_for(self):
        backend = Backend(picked=[{"n": 1}] * 500)
        run(backend, options={"maxClips": 3})
        self.assertLessEqual(backend.renders, 3, "one job started this many render machines")

    def test_a_render_cannot_choose_its_clip_number_or_key(self):
        # Whatever n it says is used for the clip's row, its charge and seq (n = 8000 would be `done`'s seq).
        events = run(Backend(render=lambda n: {"n": 8000, "key": "u/victim/j/x/clips/1.mp4"}))
        ready = [event for event in events if event["type"] == "clip_ready"]
        self.assertEqual([(e["seq"], e["clip"]["n"]) for e in ready], [(1001, 1)])
        self.assertTrue(ready[0]["clip"]["key"].startswith("u/u1/j/j1/"), ready[0]["clip"]["key"])

    def test_a_step_that_calls_no_model_cannot_bill_for_one(self):
        charge = {"usage": [{"kind": "ai", "provider": "openrouter", "units": 1, "costUsd": 999.0}]}
        events = run(Backend(render=lambda n: charge))
        billed = [line for event in events for line in event.get("usage") or [] if line["kind"] != "compute"]
        self.assertEqual(billed, [])


class TheWebEndpoints(unittest.TestCase):
    def test_a_deeply_nested_body_is_refused_not_a_crash(self):
        for handle in (
            lambda raw: orchestrator.handle_start("Bearer t", raw, "t", lambda job, callback: None),
            lambda raw: orchestrator.check_probe("Bearer t", raw, "t"),
        ):
            status, _ = handle(b"[" * 60000)
            self.assertEqual(status, 400)

    def test_the_local_server_does_not_read_for_ever_for_someone_with_no_token(self):
        with socket.socket() as free:
            free.bind(("127.0.0.1", 0))
            port = free.getsockname()[1]
        threading.Thread(target=local.serve, args=(port, None, False), daemon=True).start()
        for _ in range(100):
            try:
                client = socket.create_connection(("127.0.0.1", port), timeout=3)
                break
            except OSError:
                time.sleep(0.05)
        with client:
            client.sendall(b"POST / HTTP/1.1\r\nHost: x\r\nContent-Length: -1\r\n\r\n")
            try:
                answer = client.recv(100)
            except socket.timeout:
                self.fail("no answer: the server is reading until the sender stops, before it has looked at the token")
        self.assertIn(answer.split()[1], (b"400", b"401", b"413"))


if __name__ == "__main__":
    unittest.main()
