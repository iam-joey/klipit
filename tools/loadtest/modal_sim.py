#!/usr/bin/env python3
"""A pretend Modal for load runs: the real orchestrator (`deploy/modal/orchestrator.py`) puts each job through its
steps, and a step is a wait as long as the real one takes, on one of as many containers as `sizes.SIZES` allows that
function. It answers `start_job` and `probe` and posts signed events back, as `local.py serve` does. No media is opened,
nothing is paid and nothing leaves this computer.

    MODAL_START_TOKEN=... CLIPKIT_CALLBACK_SECRET=... python3 modal_sim.py --port 8799 --time-scale 0.1 --json out.json

The report (`--json`, written every few seconds) has, for each function, the most containers at once and the most calls
waiting for one, and for each job its length, waits and cost. The step times are fitted from real engine runs with the
timed stand-ins on an Apple M-series core, doubled for a Modal core (`MODAL_SLOWER`); see README.md.
"""

from __future__ import annotations

import argparse
import collections
import hashlib
import json
import logging
import os
import random
import sys
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "deploy" / "modal"))

import events  # noqa: E402
import orchestrator  # noqa: E402
import sizes  # noqa: E402

#: A Modal vCPU against one core of the Mac the times were measured on (deploy/modal/README.md takes "over twice").
MODAL_SLOWER = 2.0
#: A single-use container starts for every call.
COLD_START = 4.0
#: `probe`'s wait (app.py, `PROBE_WAIT`): past it the API is told 503.
PROBE_WAIT = 22.0
#: A recording for "Edit my video", and a video behind a link, in seconds: the least and the most.
UPLOAD_SECONDS, LINK_SECONDS = (180, 900), (1200, 5400)
#: The share of a recording that is left after the cutting (the engine refuses more than 10 minutes).
KEPT = 0.8


def length(kind: str, source: str) -> float:
    """The video's length, the same every time it is asked."""
    low, high = UPLOAD_SECONDS if kind == "upload" else LINK_SECONDS
    return round(low + (high - low) * int(hashlib.sha256(source.encode()).hexdigest()[:8], 16) / 0xFFFFFFFF)


class Pool:
    """At most `size` at once, first come first served."""

    def __init__(self, size: int):
        self.size, self.running, self.line = size, 0, collections.deque()
        self.lock = threading.Lock()
        self.calls, self.peak, self.peak_waiting, self.waits, self.busy = 0, 0, 0, [], 0.0

    def enter(self) -> None:
        with self.lock:
            self.calls += 1
            if self.running < self.size and not self.line:
                self.running += 1
                self.peak = max(self.peak, self.running)
                return
            turn = threading.Event()
            self.line.append(turn)
            self.peak_waiting = max(self.peak_waiting, len(self.line))
        turn.wait()

    def leave(self) -> None:
        with self.lock:
            if self.line:
                self.line.popleft().set()
            else:
                self.running -= 1

    def report(self) -> dict:
        waits = sorted(self.waits)
        at = lambda share: round(waits[min(len(waits) - 1, int(share * len(waits)))], 1) if waits else 0
        return {"cap": self.size, "calls": self.calls, "peak": self.peak, "peakWaiting": self.peak_waiting,
                "waitP50": at(0.5), "waitP95": at(0.95), "waitMax": round(waits[-1], 1) if waits else 0,
                "containerSeconds": round(self.busy)}


def step_model(step: str, kind: str, seconds: float) -> tuple:
    """(seconds on Modal, CPU-seconds, usage lines) of one run of `step` over a video of `seconds`. `kind` is "upload"
    (a recording, edited) or "youtube" (a link, clipped). The AI and speech dollars are those of the calibration runs
    (speech is Groq's price; Deepgram's is several times that)."""
    minutes = seconds / 60
    link = kind == "youtube"
    speech = [{"kind": "speech", "provider": "groq", "units": round(minutes, 2), "costUsd": round(minutes * 0.04 / 60, 5)}]
    ai = lambda usd: [{"kind": "ai", "provider": "openrouter", "units": 1, "costUsd": round(usd, 5)}]
    if step == "probe":
        return 3.0, 0.5, []
    if step == "fetch":
        # A link: the site, then its sound through the proxy. An upload: the file from the store, then its sound.
        cpu = (0.5 if link else 0.3) * minutes * MODAL_SLOWER
        return (20 + 1.0 * minutes if link else 5 + 0.8 * minutes), cpu, []
    if step == "transcript":
        return 3 + 0.45 * minutes, 0.27 * minutes * MODAL_SLOWER, speech
    if step == "clean":
        # Two questions to the strong model (cuts, motion graphics).
        return 2 * (5 + 1500 / 80) + 1, 0.5, ai(0.033 + 0.0018 * minutes)
    if step == "pick":
        # Almost all of it waits for the model.
        return 70 + 1.8 * minutes, 0.1 * minutes * MODAL_SLOWER, ai(0.08 + 0.003 * minutes)
    if step == "finish":
        return 2.0, 0.4, []
    raise ValueError(step)


#: A render on Modal, (seconds, CPU-seconds): a clip's, and an edit's for each second of the finished video. Measured on
#: the Mac at 130 CPU-seconds a clip and 3.0 for each second of an edit (captions and motion graphics), doubled. The
#: seconds lean on what Modal lets a container use over the cores it asked for; the cost does not.
CLIP_RENDER = (100.0, 130.0 * MODAL_SLOWER)
EDIT_RENDER_PER_SECOND = (1.3, 3.0 * MODAL_SLOWER)


#: An edit rendered in pieces (`export::split`), in seconds and CPU-seconds per second. The pictures keep the rate of the
#: whole render above (with the CPU measured on a piece, 3.6 a second, doubled). The sound of the whole video took 38
#: CPU-seconds on the Mac for 556 s, the preview 346 for a 900 s recording, and the join is mostly its check.
PIECE_PICTURE_PER_SECOND = (1.3, 3.6 * MODAL_SLOWER)
SOUND_PER_SECOND = 0.07 * MODAL_SLOWER
PREVIEW_PER_SECOND = (0.15, 0.38 * MODAL_SLOWER)
JOIN_PER_SECOND = (0.04, 0.03)


def finished(seconds: float) -> float:
    """The length of the edit of a recording of `seconds`."""
    return min(seconds * KEPT, 600)


def pieces_of(kind: str, seconds: float) -> int:
    """In how many pieces the step `weigh` says an edit is rendered (`export::split::pieces`): 0 for one."""
    count = min(round(finished(seconds) / 75), orchestrator.MOST_PIECES) if kind == "upload" else 0
    return count if count >= 2 else 0


def piece_model(piece: dict, seconds: float) -> tuple:
    if piece["kind"] == "preview":
        wall, cpu = (seconds * per for per in PREVIEW_PER_SECOND)
    elif piece["kind"] == "sound":
        # One thread does nearly all of it.
        wall, cpu = 5 + finished(seconds) * SOUND_PER_SECOND, finished(seconds) * SOUND_PER_SECOND
    elif piece["kind"] == "join":
        wall, cpu = (finished(seconds) * per for per in JOIN_PER_SECOND)
    else:
        wall, cpu = (finished(seconds) / piece["of"] * per for per in PIECE_PICTURE_PER_SECOND)
    return wall, cpu, []


def render_model(kind: str, seconds: float) -> tuple:
    if kind == "upload":
        wall, cpu = (finished(seconds) * per for per in EDIT_RENDER_PER_SECOND)
    else:
        wall, cpu = CLIP_RENDER
    return wall, cpu, []


class Sim:
    """The orchestrator's backend (see `orchestrator.py`), and what it saw."""

    def __init__(self, scale: float, jitter: float = 0.2):
        self.scale, self.jitter = scale, jitter
        self.pools = {name: Pool(size.containers) for name, size in sizes.SIZES.items()}
        self.jobs: dict = {}
        self.lock = threading.Lock()
        self.lines = Pool(sizes.ORCHESTRATOR_CONTAINERS * sizes.ORCHESTRATOR_JOBS_PER_CONTAINER)
        self.probes_late = 0

    def grant(self, step: str, payload: dict) -> dict:
        return {}

    def trusted(self, step: str, payload: dict) -> dict:
        output = {"cache": {"hit": False}, "sweep": {"bytes": 200e6, "removed": []}}.get(step, {})
        if step == "weigh" and payload["job"].get("kind") == "edit_full":
            source = payload["job"]["source"]
            output = {"pieces": pieces_of(source["type"], length(source["type"], source["key"]))}
        return {"ok": True, "output": output, "seconds": 0.1}

    def wait(self, seconds: float, stop: threading.Event) -> bool:
        """`seconds` of real time. False when stopped first."""
        return not stop.wait(seconds * self.scale)

    def run(self, function: str, step: str, payload: dict, stop=None, told=None) -> dict:
        stop = stop or threading.Event()
        source = payload["job"]["source"] if "job" in payload else payload["source"]
        kind = source["type"]
        video = length(kind, source.get("key") or source["url"])
        if payload.get("piece"):
            seconds, cpu, usage = piece_model(payload["piece"], video)
        elif step == "render":
            seconds, cpu, usage = render_model(kind, video)
        else:
            seconds, cpu, usage = step_model(step, kind, video)
        spread = 1 + random.uniform(-self.jitter, self.jitter)
        seconds, cpu = seconds * spread, cpu * spread
        pool, asked = self.pools[function], time.monotonic()
        pool.enter()
        waited = (time.monotonic() - asked) / self.scale
        began = time.monotonic()
        try:
            finished = self.wait(COLD_START, stop)
            limit = sizes.SIZES[function].timeout - 30
            if finished and step == "pick" and told:
                # Clips are told as the picking goes: the first a third in, then the rest before it ends.
                most = payload["job"]["options"].get("maxClips") or 10
                finished = self.wait(seconds / 3, stop)
                for n in range(1, 4):
                    if finished:
                        told({"n": min(n, most)})
                        finished = self.wait(seconds * 0.15, stop)
                finished = finished and self.wait(seconds * (2 / 3 - 0.45), stop)
            elif finished:
                finished = self.wait(min(seconds, limit), stop)
        finally:
            ran = (time.monotonic() - began) / self.scale
            with pool.lock:
                pool.waits.append(waited)
                pool.busy += ran
            pool.leave()
        job = payload.get("job", {}).get("jobId")
        if job in self.jobs:
            with self.lock:
                record = self.jobs[job]
                record["waited"][function] = round(record["waited"].get(function, 0) + waited, 1)
                record["coldStartUsd"] += sizes.compute_cost(function, COLD_START)
        proxied = kind == "youtube" and step in ("fetch", "render")
        if proxied:
            # The sound (28 MB an hour), or a clip's part (60 s and 10 s either side, about 300 kB/s), and the page.
            gb = (video * 8000 if step == "fetch" else 80 * 300_000) / 1e9 + 0.0015
            usage = usage + [{"kind": "proxy", "provider": "proxy", "units": round(gb, 6)}]
        result = {"ok": True, "error": None, "oom": False, "seconds": round(min(seconds, limit), 2), "cpuSeconds": round(cpu, 2),
                  "peakMemoryMb": 1500, "proxied": proxied, "output": self.output(step, payload, video, kind, usage)}
        if not finished:
            result.update(ok=False, output=None, error={"code": "cancelled", "message": "The job was cancelled."}, seconds=ran)
        elif seconds > limit:
            result.update(ok=False, output=None, error={"code": "took_too_long", "message": f"The {step} step took too long."})
        return result

    def output(self, step: str, payload: dict, video: float, kind: str, usage: list) -> dict:
        if step == "probe":
            return {"durationSeconds": video, "title": "A simulated video", "width": 1920, "height": 1080}
        output = {"usage": usage}
        if step == "fetch":
            output["video"] = {"width": 1920, "height": 1080}
        elif step == "pick":
            output["clips"] = [{"n": n} for n in range(1, (payload["job"]["options"].get("maxClips") or 10) + 1)]
        elif step == "clean":
            output["clips"] = 1
        elif step == "render":
            output.update(title="A simulated clip", seconds=round(min(video * KEPT, 600) if kind == "upload" else 45), score=80, thumbKey=True)
        return output

    def running(self) -> orchestrator.Running:
        def begin(function: str, step: str, payload: dict, told):
            stop = threading.Event()
            return lambda: self.run(function, step, payload, stop, told), stop.set

        return orchestrator.Running(begin)

    def start(self, job: dict, callback: str, secret: str) -> None:
        kind = "edit" if job.get("kind") == "edit_full" else "clips"
        source = job["source"]
        record = self.jobs[job["jobId"]] = {
            "kind": kind, "videoSeconds": length(source["type"], source.get("key") or source["url"]), "waited": {},
            "coldStartUsd": 0.0, "usd": {}, "status": "queued", "seconds": None, "refused": 0,
        }

        def send(event: dict) -> None:
            # Killed at its timeout: nothing more is heard of it.
            if (time.monotonic() - record["began"]) / self.scale > sizes.ORCHESTRATOR_TIMEOUT:
                record["status"] = "orchestrator timed out"
                return
            for line in event.get("usage") or []:
                record["usd"][line["kind"]] = round(record["usd"].get(line["kind"], 0) + line["costUsd"], 6)
            try:
                events.post(callback, secret, event)
            except events.Cancelled:
                raise
            except Exception:
                record["refused"] += 1
                logging.getLogger("clipkit.sim").exception("event not accepted")

        def run():
            asked = time.monotonic()
            self.lines.enter()
            record["began"] = time.monotonic()
            record["waited"]["run_job"] = round((record["began"] - asked) / self.scale, 1)
            record["status"] = "running"
            try:
                outcome = orchestrator.run_job(job, self, send)
                if record["status"] == "running":
                    record["status"] = outcome["status"]
            finally:
                record["seconds"] = round((time.monotonic() - record["began"]) / self.scale, 1)
                self.lines.leave()

        threading.Thread(target=run, daemon=True).start()

    def report(self) -> dict:
        functions = {name: pool.report() for name, pool in self.pools.items() if pool.calls}
        return {"timeScale": self.scale, "functions": functions, "runJob": self.lines.report(), "probesLate": self.probes_late,
                "jobs": list(self.jobs.values())}


def serve(port: int, sim: Sim, token: str, secret: str) -> ThreadingHTTPServer:
    started, lock = set(), threading.Lock()

    class Handler(BaseHTTPRequestHandler):
        def answer(self, status: int, body: dict):
            data = json.dumps(body).encode()
            self.send_response(status)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)

        def do_GET(self):
            self.answer(405, {})

        def do_POST(self):
            authorization = self.headers.get("Authorization", "")
            if not orchestrator.authorized(authorization, token):
                return self.answer(*orchestrator.UNAUTHORIZED)
            raw = self.rfile.read(min(int(self.headers.get("Content-Length") or 0), orchestrator.MOST_BODY + 1))
            if self.path.rstrip("/") == "/probe":
                asked = time.monotonic()
                status, value = orchestrator.handle_probe(authorization, raw, token, sim)
                if (time.monotonic() - asked) / sim.scale > PROBE_WAIT:
                    sim.probes_late += 1
                    status, value = 503, {"code": "service_down"}
                return self.answer(status, value)

            def start(job: dict, callback: str):
                with lock:
                    if job["jobId"] in started:
                        return
                    started.add(job["jobId"])
                sim.start(job, callback, secret)

            self.answer(*orchestrator.handle_start(authorization, raw, token, start, local=True))

        def log_message(self, *args):
            pass

    class Server(ThreadingHTTPServer):
        request_queue_size = 512
        daemon_threads = True

    return Server(("127.0.0.1", port), Handler)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--port", type=int, default=8799)
    parser.add_argument("--time-scale", type=float, default=0.1, help="0.1 = ten times faster than the real steps")
    parser.add_argument("--json", help="where the report is written")
    args = parser.parse_args()
    logging.basicConfig(level=logging.WARNING, format="%(message)s")
    sim = Sim(args.time_scale)
    server = serve(args.port, sim, os.environ["MODAL_START_TOKEN"], os.environ["CLIPKIT_CALLBACK_SECRET"])
    if args.json:
        def keep():
            while True:
                time.sleep(2)
                Path(args.json).write_text(json.dumps(sim.report()))

        threading.Thread(target=keep, daemon=True).start()
    print(f"pretend Modal on http://127.0.0.1:{args.port}", flush=True)
    server.serve_forever()


if __name__ == "__main__":
    main()
