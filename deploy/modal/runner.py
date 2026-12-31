"""Runs one `clipkit-step` and says what came of it, watching its memory.

Modal answers a container that runs out of memory by starting the same input again (for ever, in a deployed app), and the
caller may never hear of it. So the step's process tree is watched here and stopped just under the machine's limit, and
that comes back as ``oom``: the orchestrator then runs the step on a bigger machine.

A result is a plain dict, so that it travels between containers: ``{"ok", "output", "error": {code, message, fix},
"oom", "seconds"}``.
"""

from __future__ import annotations

import json
import os
import signal
import subprocess
import time
from typing import Dict, List, Optional

#: The share of the limit at which the step is stopped.
STOP_AT = 0.92

#: All a step is handed of our environment: where its programs are and how to run them. No key is in it. ffmpeg, ffprobe,
#: yt-dlp and Node inherit from the step, so what is not here they cannot see either.
BASE = frozenset(
    "PATH HOME TMPDIR LANG LC_ALL SSL_CERT_FILE SSL_CERT_DIR CLIPKIT_FFMPEG CLIPKIT_FFPROBE CLIPKIT_YTDLP CLIPKIT_NODE "
    "CLIPKIT_CAPTIONS CLIPKIT_RESOURCES CLIPKIT_VISION CLIPKIT_STEP_SPEED CLIPKIT_STEP_WORK CLIPKIT_FFMPEG_THREADS CLIPKIT_LOG "
    "CLIPKIT_SECRET_STORE CLIPKIT_FAKE_SPEECH CLIPKIT_FAKE_PICKER".split()
)
#: The steps that call speech and models, and so are handed their keys and settings. Neither opens anyone's own file.
AI_STEPS = ("transcript", "pick")
#: The bucket's keys, which only `grant` is handed; and the API's, which no step is.
STORE = ("CLIPKIT_STORAGE", "CLIPKIT_S3_", "CLIPKIT_STEP_STORE")
NEVER = STORE + ("CLIPKIT_CALLBACK",)


def step_env(step: str, environ) -> dict:
    """What `clipkit-step <step>` is started with, of `environ`. Every step runs the engine as the cloud's: no key from
    anywhere but the environment, one spending limit for a job, quiet logs."""

    def wanted(name: str) -> bool:
        if name in BASE:
            return True
        if step == "grant":
            return name.startswith(STORE)
        if step in ("fetch", "probe"):
            return name.upper() in ("HTTP_PROXY", "HTTPS_PROXY", "NO_PROXY")
        return step in AI_STEPS and not name.startswith(NEVER) and (name.startswith("CLIPKIT_") or name.endswith("_API_KEY"))

    return {**{name: value for name, value in environ.items() if wanted(name)}, "CLIPKIT_MODE": "cloud"}


def binary() -> str:
    return os.environ.get("CLIPKIT_STEP_BIN", "clipkit-step")


def _processes() -> List[tuple]:
    """(pid, parent, resident KiB) of every process."""
    rows = []
    if os.path.isdir("/proc/self"):
        for name in os.listdir("/proc"):
            if not name.isdigit():
                continue
            try:
                with open(f"/proc/{name}/status") as status:
                    fields = dict(line.split(":", 1) for line in status if ":" in line)
                rows.append((int(name), int(fields["PPid"]), int(fields.get("VmRSS", "0 kB").split()[0])))
            except (OSError, KeyError, ValueError):
                continue
    else:
        out = subprocess.run(["ps", "-axo", "pid=,ppid=,rss="], capture_output=True, text=True).stdout
        for line in out.splitlines():
            parts = line.split()
            if len(parts) == 3:
                rows.append((int(parts[0]), int(parts[1]), int(parts[2])))
    return rows


def tree_memory_mb(root: int) -> float:
    """The resident memory of `root` and everything it started, in MiB."""
    rows = _processes()
    children: Dict[int, List[int]] = {}
    memory = {}
    for pid, parent, rss in rows:
        children.setdefault(parent, []).append(pid)
        memory[pid] = rss
    total, waiting, seen = 0, [root], set()
    while waiting:
        pid = waiting.pop()
        if pid in seen:
            continue
        seen.add(pid)
        total += memory.get(pid, 0)
        waiting.extend(children.get(pid, []))
    return total / 1024


def failed(code: str, message: str, seconds: float = 0.0, oom: bool = False, fix: Optional[str] = None) -> dict:
    return {"ok": False, "output": None, "error": {"code": code, "message": message, "fix": fix}, "oom": oom, "seconds": seconds}


def run_step(
    step: str,
    payload: dict,
    memory_limit_mb: Optional[int] = None,
    timeout: Optional[float] = None,
    env: Optional[dict] = None,
    stderr=None,
    stop=None,
) -> dict:
    """Runs ``clipkit-step <step>`` with `payload` on its stdin. The engine's log goes to `stderr` (ours when None).
    Setting `stop` (a `threading.Event`) ends it."""
    began = time.monotonic()
    try:
        process = subprocess.Popen(
            [binary(), step],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=stderr,
            env=step_env(step, {**os.environ, **(env or {})}),
            # A group of its own, so that the ffmpeg and node it starts are stopped with it.
            start_new_session=True,
        )
    except OSError as error:
        return failed("not_installed", f"The engine could not be started: {error}")
    data: Optional[bytes] = json.dumps(payload).encode()
    why = None
    while True:
        try:
            out, _ = process.communicate(data, timeout=0.5)
            break
        except subprocess.TimeoutExpired:
            data = None
        if why is None:
            if memory_limit_mb and tree_memory_mb(process.pid) > memory_limit_mb * STOP_AT:
                why = "oom"
            elif timeout and time.monotonic() - began > timeout:
                why = "timeout"
            elif stop is not None and stop.is_set():
                why = "stopped"
            if why:
                try:
                    os.killpg(process.pid, signal.SIGKILL)
                except ProcessLookupError:
                    pass
    seconds = time.monotonic() - began
    if why == "stopped":
        return failed("cancelled", "The job was cancelled.", seconds)
    if why == "timeout":
        return failed("took_too_long", f"The {step} step took too long.", seconds)
    # Killed by someone else (the kernel's out-of-memory killer): the same thing as our own stop.
    if why == "oom" or process.returncode == -signal.SIGKILL:
        return failed("out_of_memory", f"The {step} step ran out of memory.", seconds, oom=True)
    lines = out.decode(errors="replace").strip().splitlines()
    try:
        output = json.loads(lines[-1])
    except (IndexError, ValueError):
        return failed("crashed", f"The {step} step stopped without an answer (exit {process.returncode}).", seconds)
    if process.returncode != 0 or "error" in output:
        error = output.get("error") or {}
        return failed(error.get("code", "unexpected"), error.get("message", f"The {step} step failed."), seconds, fix=error.get("fix"))
    return {"ok": True, "output": output, "error": None, "oom": False, "seconds": seconds}
