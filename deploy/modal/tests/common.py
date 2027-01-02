"""What the tests share: the path to the modules, a stand-in for the API's events address and one for `clipkit-step`."""

import json
import os
import stat
import sys
import tempfile
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))


class Receiver:
    """Takes events on this computer and answers each with `answer(event) -> (status, body)`."""

    def __init__(self, answer=lambda event: (200, {"ok": True})):
        seen = self.events = []
        raw = self.raw = []

        class Handler(BaseHTTPRequestHandler):
            def do_POST(self):
                body = self.rfile.read(int(self.headers["Content-Length"]))
                raw.append((dict(self.headers), body))
                event = json.loads(body)
                seen.append(event)
                status, reply = answer(event)
                data = json.dumps(reply).encode()
                self.send_response(status)
                self.send_header("Content-Length", str(len(data)))
                self.end_headers()
                self.wfile.write(data)

            def log_message(self, *args):
                pass

        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.url = f"http://127.0.0.1:{self.server.server_address[1]}/internal/jobs/j1/events"
        threading.Thread(target=self.server.serve_forever, daemon=True).start()

    def close(self):
        self.server.shutdown()
        self.server.server_close()


#: A `clipkit-step` that does nothing but answer as the real one would.
FAKE_STEP = r"""
import json, sys, time
step = sys.argv[1]
payload = json.load(sys.stdin)
usage = []
def say(value):
    print(json.dumps(value))
if "source" in payload:
    name = payload["source"].get("key") or payload["source"].get("url")
    if step == "grant":
        say({"grant": {name: {"get": "/tmp/x"}}})
    elif name.endswith("private"):
        say({"error": {"code": "private", "message": "That video is private.", "fix": None}})
        sys.exit(1)
    else:
        say({"durationSeconds": 600.0, "title": "A talk", "width": None, "height": 1080, "granted": sorted(payload.get("grant") or {}), "usage": usage})
    sys.exit(0)
job = payload["job"]
if step == "grant":
    say({"grant": {f"{job['r2Prefix']}for-{payload['for']}": {"get": "/tmp/x"}}})
    sys.exit(0)
if job["jobId"] == "env":
    import os
    say({"env": dict(os.environ), "usage": usage})
    sys.exit(0)
if job["jobId"] == "child":
    import os, subprocess
    child = subprocess.Popen([sys.executable, "-c", "import time; time.sleep(60)"], start_new_session=True)
    with open(os.environ["CLIPKIT_STEP_WORK"], "w") as note:
        note.write(str(child.pid))
    time.sleep(60)
if job["jobId"] == "flood":
    while True:
        print("x" * 65536)
if job["jobId"] == "crash":
    sys.exit(3)
if job["jobId"] == "error":
    say({"error": {"code": "private", "message": "That video is private.", "fix": None}})
    sys.exit(1)
def note(path, pid):
    # Whole or not there: the test reads it while we run.
    import os
    with open(path + ".new", "w") as file:
        file.write(str(pid))
    os.replace(path + ".new", path)
if job["jobId"] == "busy":
    import os, subprocess
    # CPU and memory of something it started, as ffmpeg's are. It stays until the test says it has been weighed.
    at = os.environ["CLIPKIT_STEP_WORK"]
    child = subprocess.Popen([sys.executable, "-c", "import os, sys, time\nwhile time.process_time() < 0.6: pass\nwhile not os.path.exists(sys.argv[1] + '.weighed'): time.sleep(0.02)", at])
    note(at, child.pid)
    child.wait()
if job["jobId"] == "part":
    import os
    # Half a download in a work folder, as the engine lays one out, and then nothing more.
    for name in ("videos/v", "videos/v/sections"):
        folder = os.path.join(os.environ["CLIPKIT_STEP_WORK"], f"clipkit-step-{os.getpid()}-1", "home", name)
        os.makedirs(folder, exist_ok=True)
        with open(os.path.join(folder, "part"), "wb") as out:
            out.write(bytes(1000000))
    time.sleep(60)
if job["jobId"] == "proxied-error":
    say({"error": {"code": "private", "message": "That video is private.", "fix": None}, "usage": [{"kind": "proxy", "units": 0.2}]})
    sys.exit(1)
if job["jobId"] == "hog":
    import os
    # How much it holds is the test's to say; it ends only when it is stopped.
    note(os.environ["CLIPKIT_STEP_WORK"], os.getpid())
    time.sleep(600)
if job["jobId"] == "slow" or (step == "render" and job["jobId"] == "slow-renders" and payload["clip"] > 1):
    time.sleep(30)
if step == "pick" and job["jobId"].startswith("early"):
    for n in (1, 2):
        print(json.dumps({"told": {"n": n}}), flush=True)
        time.sleep(0.3)
    # Goes on picking: the renders are not to wait for it.
    time.sleep(30 if job["jobId"] == "early-cancel" else 3)
    if job["jobId"] == "early-dies":
        sys.exit(3)
if step == "fetch":
    say({"video": {"duration": 60, "width": 1920, "height": 1080}, "transcriptCached": False, "usage": usage})
elif step == "pick":
    say({"clips": [{"n": n} for n in (1, 2, 3)], "usage": usage})
elif step == "render":
    n = payload["clip"]
    say({"n": n, "title": f"Clip {n}", "seconds": 30, "key": f"k/{n}.mp4", "usage": usage, "timings": {"total_secs": 0.1}})
else:
    say({"usage": usage, "timings": {}})
"""


def fake_step() -> str:
    """The path of the fake, ready to run."""
    handle, path = tempfile.mkstemp(prefix="fake-clipkit-step-")
    with os.fdopen(handle, "w") as file:
        file.write(f"#!{sys.executable}\n{FAKE_STEP}")
    os.chmod(path, os.stat(path).st_mode | stat.S_IXUSR)
    return path


class InTurn:
    """`running()` for a fake backend, all in this thread: a step runs when it is waited for. What the backend's
    `tells(step, payload)` lists is heard as soon as the step is started, and the renders end before the picking does."""

    def __init__(self, backend):
        self.backend, self.waiting, self.heard, self.cancelled = backend, [], [], []

    def start(self, key, function, step, payload):
        tells = getattr(self.backend, "tells", lambda step, payload: [])
        self.heard += [(key, clip, None) for clip in tells(step, payload)]
        self.waiting.append((key, function, step, payload))

    def next(self, stop=None):
        if self.heard:
            return self.heard.pop(0)
        at = next((at for at, (_, _, step, _) in enumerate(self.waiting) if step != "pick"), 0)
        key, function, step, payload = self.waiting.pop(at)
        return key, None, self.backend.run(function, step, payload)

    def cancel(self, key):
        self.cancelled.append(key)
        self.waiting = [step for step in self.waiting if step[0] != key]

    def close(self):
        self.backend.closed = True
        return {}


def job(job_id="j1", **more) -> dict:
    return {
        "jobId": job_id,
        "userId": "u1",
        "source": {"type": "upload", "key": "u/u1/uploads/a1/talk.mp4"},
        "options": {},
        "r2Prefix": f"u/u1/j/{job_id}/",
        **more,
    }
