#!/usr/bin/env python3
"""The same job on this computer, with no Modal account: each step is a `clipkit-step` process, the renders run side by
side, and the same signed events are posted.

    python3 deploy/modal/local.py run job.json              # job.json is start_job's body
    python3 deploy/modal/local.py serve --port 8790         # stands in for start_job and, at /probe, for probe

See `deploy/modal/README.md`.
"""

from __future__ import annotations

import argparse
import json
import logging
import os
import secrets
import shutil
import sys
import threading
import time
from concurrent.futures import ThreadPoolExecutor
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import events  # noqa: E402
import orchestrator  # noqa: E402
import runner  # noqa: E402
import sizes  # noqa: E402

REPO = Path(__file__).resolve().parents[2]
log = logging.getLogger("clipkit.local")


class LocalBackend:
    def __init__(self, parallel: int, logs=None):
        #: Renders at once, over every job (Modal would use a machine each).
        self.pool = ThreadPoolExecutor(max_workers=parallel)
        self.logs = Path(logs) if logs else None
        cores = os.cpu_count() or 4
        self.env = {"CLIPKIT_FFMPEG_THREADS": str(max(2, cores // parallel))}

    def run(self, function: str, step: str, payload: dict, stop=None, told=None) -> dict:
        piece = payload.get("piece") or {}
        name = step if step != "render" else "-".join(str(part) for part in ("render", payload.get("clip"), piece.get("kind"), piece.get("n")) if part)
        # As long as on Modal, where a probe is stopped 30 s under its function's timeout.
        timeout = sizes.SIZES[function].timeout - 30 if step == "probe" else None
        if not self.logs:
            return runner.run_step(step, payload, env=self.env, stop=stop, timeout=timeout, told=told)
        self.logs.mkdir(parents=True, exist_ok=True)
        of = payload["job"]["jobId"] if "job" in payload else "video"
        with open(self.logs / f"{of}-{name}.log", "ab") as out:
            return runner.run_step(step, payload, env=self.env, stderr=out, stop=stop, timeout=timeout, told=told)

    def grant(self, step: str, payload: dict) -> dict:
        result = runner.run_step("grant", {**payload, "for": step})
        if not result["ok"]:
            raise RuntimeError(f"no grant for {step}: {result['error']['message']}")
        return result["output"]["grant"]

    def trusted(self, step: str, payload: dict) -> dict:
        return runner.run_step(step, payload, timeout=600)

    def running(self) -> orchestrator.Running:
        """Steps side by side: the renders share the pool, `pick` goes on beside them."""

        def begin(function: str, step: str, payload: dict, told):
            stop = threading.Event()
            if step != "render":
                return lambda: self.run(function, step, payload, stop, told), stop.set
            future = self.pool.submit(self.run, function, step, payload, stop)

            def end():
                # Nothing still waiting starts, and what runs is stopped.
                future.cancel()
                stop.set()

            return future.result, end

        return orchestrator.Running(begin)


def default_environment() -> None:
    """What a local run needs, where the person has not said otherwise: fake speech and picker (nothing is paid for), a
    folder for the store, and the engine and caption program from this repository."""
    target = Path(os.environ.get("CARGO_TARGET_DIR", REPO / "target"))
    built = [target / kind / "clipkit-step" for kind in ("release", "debug")]
    for path in built:
        if path.is_file():
            os.environ.setdefault("CLIPKIT_STEP_BIN", str(path))
            break
    os.environ.setdefault("CLIPKIT_CAPTIONS", str(REPO / "packages" / "captions"))
    os.environ.setdefault("CLIPKIT_FAKE_SPEECH", "1")
    os.environ.setdefault("CLIPKIT_FAKE_PICKER", "1")
    os.environ.setdefault("CLIPKIT_FAKE_VOICE", "1")
    os.environ.setdefault("CLIPKIT_FAKE_PICTURES", "1")
    # Each step has a home of its own, so without one named the engine would download yt-dlp again every time.
    if shutil.which("yt-dlp"):
        os.environ.setdefault("CLIPKIT_YTDLP", shutil.which("yt-dlp"))
    if os.environ.get("CLIPKIT_STORAGE") != "s3":
        os.environ.setdefault("CLIPKIT_STEP_STORE", f"fs:{REPO / 'runs' / 'bucket'}")


def sender(callback: str, secret: str, show: bool):
    def send(event: dict):
        if show:
            print(json.dumps(event), flush=True)
        if callback:
            events.post(callback, secret, event)

    return send


def run(body: dict, backend: LocalBackend, show: bool) -> dict:
    callback = body.get("callbackUrl") or ""
    job, _ = orchestrator.check_start({**body, "callbackUrl": callback or "-"}, need_max=False)
    if callback and not events.callback_allowed(callback, os.environ.get("CLIPKIT_CALLBACK_HOSTS", ""), local=True):
        raise ValueError("callbackUrl is https, or http on this computer")
    began = time.monotonic()
    outcome = orchestrator.run_job(job, backend, sender(callback, os.environ.get("CLIPKIT_CALLBACK_SECRET", "local-secret"), show))
    outcome["seconds"] = round(time.monotonic() - began, 2)
    return outcome


def report(outcome: dict) -> str:
    """The timing report: each step's seconds, and what each clip's render spent them on."""
    lines = [f"job {outcome['status']} in {outcome['seconds']} s"]
    for step, took in outcome.get("timings", {}).items():
        if step == "clips":
            for n, detail in sorted(took.items()):
                lines.append(f"  clip {n}: " + ", ".join(f"{key[:-5]} {value}" for key, value in (detail or {}).items()))
        else:
            detail = ", ".join(f"{key[:-5]} {value}" for key, value in (took.get("detail") or {}).items())
            lines.append(f"  {step}: {took['seconds']} s ({detail})")
    return "\n".join(lines)


def serve(port: int, backend: LocalBackend, show: bool) -> None:
    # No token of our own that anyone could guess: a page in a browser can reach this address too.
    token = os.environ.get("MODAL_START_TOKEN") or secrets.token_urlsafe(24)
    hosts = (f"127.0.0.1:{port}", f"localhost:{port}")
    started, lock = set(), threading.Lock()

    class Handler(BaseHTTPRequestHandler):
        #: A sender that stops part-way does not keep its thread.
        timeout = 30

        def answer(self, status: int, body: dict):
            data = json.dumps(body).encode()
            self.send_response(status)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)

        def do_GET(self):
            # Only POST is served, as on Modal. The API's watchdog asks this way whether anything is there, and reads the
            # 501 Python would answer by itself as the engine being down.
            self.answer(405, {})

        def do_POST(self):
            authorization = self.headers.get("Authorization", "")
            if not orchestrator.authorized(authorization, token):
                return self.answer(*orchestrator.UNAUTHORIZED)
            length = self.headers.get("Content-Length") or "0"
            if self.headers.get("Host") not in hosts or not length.isdigit():
                return self.answer(400, {"code": "bad_input", "message": "That request cannot be read."})
            raw = self.rfile.read(min(int(length), orchestrator.MOST_BODY + 1))
            if self.path.rstrip("/") == "/probe":
                return self.answer(*orchestrator.handle_probe(authorization, raw, token, backend))

            def start(job: dict, callback: str):
                # Asked twice for one job, it is run once.
                with lock:
                    if job["jobId"] in started:
                        return
                    started.add(job["jobId"])
                body = {**job, "callbackUrl": callback}
                threading.Thread(target=lambda: log.info("%s", report(run(body, backend, show))), daemon=True).start()

            self.answer(*orchestrator.handle_start(authorization, raw, token, start, os.environ.get("CLIPKIT_CALLBACK_HOSTS", ""), local=True))

    log.info("start_job stand-in on http://127.0.0.1:%s, probe at /probe (Authorization: Bearer %s)", port, "$MODAL_START_TOKEN" if os.environ.get("MODAL_START_TOKEN") else token)
    ThreadingHTTPServer(("127.0.0.1", port), Handler).serve_forever()


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--parallel", type=int, default=max(1, (os.cpu_count() or 4) // 3), help="renders at once")
    parser.add_argument("--logs", help="a folder for each step's engine log (default: this terminal)")
    parser.add_argument("--quiet", action="store_true", help="do not print the events")
    commands = parser.add_subparsers(dest="command", required=True)
    one = commands.add_parser("run", help="run one job from a JSON file (- for stdin)")
    one.add_argument("job")
    server = commands.add_parser("serve", help="answer start_job on this computer")
    server.add_argument("--port", type=int, default=8790)
    args = parser.parse_args()
    logging.basicConfig(level=logging.INFO, format="%(message)s", stream=sys.stderr)
    default_environment()
    backend = LocalBackend(args.parallel, args.logs)
    if args.command == "serve":
        serve(args.port, backend, not args.quiet)
        return 0
    text = sys.stdin.read() if args.job == "-" else Path(args.job).read_text()
    outcome = run(json.loads(text), backend, not args.quiet)
    print(report(outcome), file=sys.stderr)
    return 0 if outcome["status"] == "done" else 1


if __name__ == "__main__":
    sys.exit(main())
