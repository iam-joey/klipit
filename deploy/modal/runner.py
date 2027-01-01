"""Runs one `clipkit-step` and says what came of it, watching its memory.

Modal answers a container that runs out of memory by starting the same input again (for ever, in a deployed app), and the
caller may never hear of it. So the step's process tree is watched here and stopped just under the machine's limit, and
that comes back as ``oom``: the orchestrator then runs the step on a bigger machine.

A result is a plain dict, so that it travels between containers: ``{"ok", "output", "error": {code, message, fix},
"oom", "seconds"}``.
"""

from __future__ import annotations

import glob
import json
import os
import signal
import subprocess
import threading
import time
from typing import Dict, List, Optional

#: The share of the limit at which the step is stopped.
STOP_AT = 0.92

#: All a step is handed of our environment: where its programs are and how to run them. No key is in it. ffmpeg, ffprobe,
#: yt-dlp and Node inherit from the step, so what is not here they cannot see either.
BASE = frozenset(
    "PATH HOME TMPDIR LANG LC_ALL SSL_CERT_FILE SSL_CERT_DIR CLIPKIT_FFMPEG CLIPKIT_FFPROBE CLIPKIT_YTDLP CLIPKIT_NODE "
    "CLIPKIT_CAPTIONS CLIPKIT_RESOURCES CLIPKIT_VISION CLIPKIT_STEP_SPEED CLIPKIT_STEP_WORK CLIPKIT_FFMPEG_THREADS CLIPKIT_LOG "
    "CLIPKIT_SECRET_STORE CLIPKIT_FAKE_SPEECH CLIPKIT_FAKE_PICKER CLIPKIT_FAKE_VOICE CLIPKIT_FAKE_PICTURES CLIPKIT_MAX_UPLOAD_BYTES".split()
)
#: The steps that call speech and models, and so are handed their keys and settings. Neither opens anyone's own file.
AI_STEPS = ("transcript", "pick", "clean", "aiedit", "broll", "hooks", "script", "say", "voice", "pictures")
#: The stock video services' keys, which only `broll` is handed.
STOCK = ("CLIPKIT_PEXELS_KEY", "CLIPKIT_PIXABAY_KEY")
#: The picture service's key, which only `pictures` is handed.
FAL = ("CLIPKIT_FAL_KEY", "FAL_KEY")
#: The only services whose keys a step is handed, under the names the engine reads them by. Another key of the operator's
#: in the environment (Anthropic's, Gemini's) goes to no step.
KEYS = frozenset(form.format(service) for service in ("GROQ", "DEEPGRAM", "OPENROUTER") for form in ("{}_API_KEY", "CLIPKIT_{}_API_KEY", "CLIPKIT_SECRET_{}"))
SECRET_LOOKING = ("_API_KEY", "CLIPKIT_SECRET", "TOKEN", "PASSWORD", "PASSPHRASE")
#: The steps that open no media and are handed the bucket's keys.
TRUSTED = ("grant", "cache", "spent", "sweep", "weigh")
#: The steps that ask YouTube for something, and so need the proxy (`CLIPKIT_YTDLP_*`), for a link.
ASKING = ("fetch", "probe", "render")
#: The bucket's keys, which only the trusted steps are handed; and the API's, which no step is.
STORE = ("CLIPKIT_STORAGE", "CLIPKIT_S3_", "CLIPKIT_STEP_STORE")
NEVER = STORE + ("CLIPKIT_CALLBACK", "CLIPKIT_YTDLP_")
#: The most a step may answer with: held in this process, which its memory limit does not watch.
MOST_OUTPUT = 8 * 1024 * 1024
#: The most clips a step is listened to about before it ends: more than any job has, and its second try's again.
MOST_TOLD = 200


def step_env(step: str, environ, link: bool = True) -> dict:
    """What `clipkit-step <step>` is started with, of `environ`. Every step runs the engine as the cloud's: no key from
    anywhere but the environment, one spending limit for a job, quiet logs. `link`: the job's video is a YouTube link; an
    upload, the file most likely to be hostile, is opened with no proxy password about."""

    def wanted(name: str) -> bool:
        if name in BASE:
            return True
        if name in STOCK:
            return step == "broll"
        if name in FAL:
            return step == "pictures"
        if step in TRUSTED:
            return name.startswith(STORE)
        if step in ASKING:
            return link and name.startswith("CLIPKIT_YTDLP_")
        if step not in AI_STEPS or name.startswith(NEVER):
            return False
        return name in KEYS or (name.startswith("CLIPKIT_") and not any(word in name for word in SECRET_LOOKING))

    return {**{name: value for name, value in environ.items() if wanted(name)}, "CLIPKIT_MODE": "cloud"}


def as_step_user() -> dict:
    """Where this process is root and the image has a user for steps (`CLIPKIT_STEP_UID`), a step runs as that user: an
    ffmpeg taken over by a file cannot then read this process, which holds the secrets."""
    uid = os.environ.get("CLIPKIT_STEP_UID")
    if not uid or os.geteuid() != 0:
        return {}
    return {"user": int(uid), "group": int(uid), "extra_groups": []}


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
        # Named in full: whatever PATH this process was given.
        out = subprocess.run(["/bin/ps", "-axo", "pid=,ppid=,rss="], capture_output=True, text=True).stdout
        for line in out.splitlines():
            parts = line.split()
            if len(parts) == 3:
                rows.append((int(parts[0]), int(parts[1]), int(parts[2])))
    return rows


def tree(root: int, rows: List[tuple]) -> set:
    """`root` and everything it started."""
    children: Dict[int, List[int]] = {}
    for pid, parent, _ in rows:
        children.setdefault(parent, []).append(pid)
    waiting, seen = [root], set()
    while waiting:
        pid = waiting.pop()
        if pid not in seen:
            seen.add(pid)
            waiting.extend(children.get(pid, []))
    return seen


def tree_memory_mb(root: int, rows: Optional[List[tuple]] = None) -> float:
    """The resident memory of `root` and everything it started, in MiB."""
    rows = _processes() if rows is None else rows
    memory = {pid: rss for pid, _, rss in rows}
    return sum(memory.get(pid, 0) for pid in tree(root, rows)) / 1024


def _signal(pid: int, number: int) -> None:
    try:
        os.kill(pid, number)
    except (ProcessLookupError, PermissionError):
        pass


def kill_tree(process: subprocess.Popen, seen: set) -> None:
    """Stops the step and everything it started. Its yt-dlp is in a process group of its own, so its group alone is not
    enough; `seen` holds what it was seen to start, for when it has already gone."""
    running = process.returncode is None
    if running:
        # Held still, so that it starts nothing more while the rest is looked up.
        _signal(process.pid, signal.SIGSTOP)
        seen = seen | tree(process.pid, _processes())
    for pid in seen - {process.pid, os.getpid()}:
        _signal(pid, signal.SIGKILL)
    try:
        os.killpg(process.pid, signal.SIGKILL)
    except (ProcessLookupError, PermissionError):
        pass


def ended(process: subprocess.Popen, wait: float) -> Optional[float]:
    """Waits up to `wait` seconds for the step to end. Returns the CPU-seconds it used, with those of what it started
    and waited for (ffmpeg, Node, yt-dlp), or None while it runs."""
    until = time.monotonic() + wait
    while True:
        pid, status, used = os.wait4(process.pid, os.WNOHANG)
        if pid:
            process.returncode = os.waitstatus_to_exitcode(status)
            return used.ru_utime + used.ru_stime
        if time.monotonic() >= until:
            return None
        time.sleep(0.02)


def left_behind(given: dict, pid: int, step: str) -> int:
    """The bytes a step that was stopped had downloaded: what is still in its work folder, which it had no time to
    remove. A `render`'s folder also holds the job's sound from the store, so only its parts of the video are counted."""
    base = given.get("CLIPKIT_STEP_WORK") or given.get("TMPDIR") or "/tmp"
    total = 0
    for work in glob.glob(os.path.join(glob.escape(base), f"clipkit-step-{pid}-*")):
        for folder, _, names in os.walk(os.path.join(work, "home")):
            if step == "fetch" or os.path.basename(folder) == "sections":
                for name in names:
                    try:
                        total += os.lstat(os.path.join(folder, name)).st_size
                    except OSError:
                        pass
    return total


def told_clip(line: bytes) -> Optional[dict]:
    """The clip of a line `{"told": {...}}`, which `pick` prints for each clip while it goes on; otherwise None."""
    try:
        said = json.loads(line)
    except (ValueError, RecursionError):
        return None
    return said["told"] if isinstance(said, dict) and isinstance(said.get("told"), dict) else None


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
    told=None,
) -> dict:
    """Runs ``clipkit-step <step>`` with `payload` on its stdin. The engine's log goes to `stderr` (ours when None).
    Setting `stop` (a `threading.Event`) ends it. `told(clip)` is called, from another thread, as the step tells of each
    clip."""
    began = time.monotonic()
    # What the orchestrator allows this run of a step, in seconds; no step reads it.
    allowed = payload.get("machineSeconds")
    if allowed:
        payload = {name: value for name, value in payload.items() if name != "machineSeconds"}
        timeout = min(timeout or allowed, allowed)
    # The API's word on the proxy travels with the job; no step reads it.
    job = payload.get("job")
    terms = job.get("proxy") if isinstance(job, dict) else None
    if terms is not None:
        payload = {**payload, "job": {name: value for name, value in job.items() if name != "proxy"}}
    source = (payload.get("job") or payload).get("source") or {}
    user = as_step_user()
    given = step_env(step, {**os.environ, **(env or {})}, link=source.get("type") != "upload")
    if timeout:
        # For work that is only done with time to spare (the editor's preview).
        given["CLIPKIT_STEP_SECONDS"] = str(int(timeout))
    if user:
        given["HOME"] = "/tmp"
    # Switched off by the API: no proxy, whatever this deployment holds.
    if terms is not None and terms.get("on") is False:
        given.pop("CLIPKIT_YTDLP_PROXY", None)
    try:
        process = subprocess.Popen(
            [binary(), step],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=stderr,
            env=given,
            # A group of its own, so that the ffmpeg and node it starts are stopped with it.
            start_new_session=True,
            **user,
        )
    except OSError as error:
        return failed("not_installed", f"The engine could not be started: {error}")

    said, flood = bytearray(), threading.Event()

    def read():
        line, heard = 0, 0
        for piece in iter(lambda: process.stdout.read1(65536), b""):
            if len(said) + len(piece) > MOST_OUTPUT:
                flood.set()
                continue
            new = len(said)
            said.extend(piece)
            while told and (end := said.find(b"\n", new)) >= 0:
                clip = told_clip(bytes(said[line:end]))
                line = new = end + 1
                # One that is being stopped is listened to no more.
                if clip is not None and heard < MOST_TOLD and not flood.is_set():
                    heard += 1
                    told(clip)

    def write():
        try:
            process.stdin.write(json.dumps(payload).encode())
            process.stdin.close()
        except OSError:
            pass

    reader, writer = threading.Thread(target=read, daemon=True), threading.Thread(target=write, daemon=True)
    reader.start()
    writer.start()
    why, seen, peak = None, set(), 0.0
    while True:
        cpu = ended(process, 0.5)
        if cpu is not None:
            break
        rows = _processes()
        seen |= tree(process.pid, rows)
        memory = tree_memory_mb(process.pid, rows)
        peak = max(peak, memory)
        if why is None:
            if memory_limit_mb and memory > memory_limit_mb * STOP_AT:
                why = "oom"
            elif timeout and time.monotonic() - began > timeout:
                why = "timeout"
            elif stop is not None and stop.is_set():
                why = "stopped"
            elif flood.is_set():
                why = "flood"
            if why:
                kill_tree(process, seen)
    if process.returncode != 0:
        kill_tree(process, seen)
    reader.join(timeout=2)
    if reader.is_alive():
        # Something it started still holds its answer open.
        kill_tree(process, seen)
        reader.join(timeout=5)
    writer.join(timeout=1)
    if not reader.is_alive():
        process.stdout.close()
    seconds = time.monotonic() - began

    def answer() -> dict:
        if why == "stopped":
            return failed("cancelled", "The job was cancelled.", seconds)
        if why == "timeout":
            return failed("took_too_long", f"The {step} step took too long.", seconds)
        if flood.is_set():
            return failed("crashed", f"The {step} step said more than a step says.", seconds)
        # Killed by someone else (the kernel's out-of-memory killer): the same thing as our own stop.
        if why == "oom" or process.returncode == -signal.SIGKILL:
            return failed("out_of_memory", f"The {step} step ran out of memory.", seconds, oom=True)
        lines = bytes(said).decode(errors="replace").strip().splitlines()
        try:
            output = json.loads(lines[-1])
            # A step that ended on a clip it told of never answered.
            if not isinstance(output, dict) or "told" in output:
                raise ValueError
        except (IndexError, ValueError, RecursionError):
            return failed("crashed", f"The {step} step stopped without an answer (exit {process.returncode}).", seconds)
        if process.returncode != 0 or "error" in output:
            error = output.get("error") if isinstance(output.get("error"), dict) else {}
            code, message, fix = (error.get(name) if isinstance(error.get(name), str) else None for name in ("code", "message", "fix"))
            # What it paid the proxy before it failed.
            return {**failed(code or "unexpected", message or f"The {step} step failed.", seconds, fix=fix), "usage": output.get("usage")}
        return {"ok": True, "output": output, "error": None, "oom": False, "seconds": seconds}

    # What the step used is the price of its machine (`sizes.compute_cost`), however it ended.
    result = {**answer(), "cpuSeconds": round(cpu, 2), "peakMemoryMb": round(peak)}
    proxied = step in ("fetch", "render") and bool(given.get("CLIPKIT_YTDLP_PROXY"))
    if proxied and not result["ok"]:
        result["proxyBytes"] = left_behind(given, process.pid, step)
    return {**result, "proxied": proxied}
