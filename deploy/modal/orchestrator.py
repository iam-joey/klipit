"""One job from start to finish: the steps in order, the renders all at once, a bigger machine when one runs out of
memory, and an event for each thing that happens. Modal (`app.py`) and the local runner (`local.py`) both use this; all
they give it is a way to run a step (a backend) and a way to send an event.

What a step says is not believed: a step that reads a stranger's media may have been taken over by it.

Between those, a job says every few minutes that it is still at work (a `heartbeat`): the API gives up on one it has
not heard from (`STUCK_JOB_MINUTES`), and a step may wait a long while for a machine.

A backend has:

* ``run(function, step, payload) -> result`` (see `runner.py`), on the machine `sizes.SIZES[function]`;
* ``trusted(step, payload) -> result``, a step that opens no media (`cache`, `spent`, `weigh`), run here with the
  bucket's keys;
* ``grant(step, payload) -> {key: {get?, put?}}``, the addresses that step of this job may use (`clipkit-step grant`),
  made here, where the bucket's keys are, since the steps have none;
* ``running() -> Running``, or something like it: steps started side by side, what each tells and ends with as it comes.

Event numbers (`seq`) are fixed by what happened, not by when: a job that is started again (a container was preempted)
sends the same numbers, which the API ignores, and clips that finish in another order are not mistaken for each other.
"""

from __future__ import annotations

import functools
import hmac
import json
import logging
import math
import queue
import re
import threading
import time
from pathlib import Path
from typing import Callable, List, Optional

from events import Cancelled, callback_allowed
from sizes import SIZES, USD_PER_PROXY_GB, USD_PER_STORED_GB, compute_cost

log = logging.getLogger("clipkit.job")

SEQ = {
    ("step_started", "fetch"): 10,
    ("step_done", "fetch"): 11,
    ("step_started", "transcript"): 20,
    ("step_done", "transcript"): 21,
    # A video from an idea: its script (a job of its own), then the voice and the pictures, then the render.
    ("step_started", "script"): 22,
    ("step_done", "script"): 23,
    ("step_started", "voice"): 24,
    ("step_done", "voice"): 25,
    ("step_started", "pictures"): 26,
    ("step_done", "pictures"): 27,
    ("step_started", "pick"): 30,
    ("step_done", "pick"): 31,
    ("step_started", "clean"): 35,
    ("step_done", "clean"): 36,
    ("step_started", "render"): 40,
    ("step_done", "render"): 5000,
    ("step_started", "finish"): 5010,
    ("step_done", "finish"): 5011,
    ("step_started", "aiedit"): 60,
    ("step_done", "aiedit"): 61,
    ("step_started", "broll"): 70,
    ("step_done", "broll"): 71,
    ("step_started", "hooks"): 80,
    ("step_done", "hooks"): 81,
    ("done", None): 9000,
    ("failed", None): 9999,
}
#: A recording joined from several files is fetched on the big machine when it is longer than this, or when joining it is
#: more work than this many seconds of 1080p would be (`takesLoad`: the API adds up more for bigger pictures and for HDR).
BIG_JOIN_SECONDS = 300
#: A clip's `clip_ready` is this plus its number.
CLIP_SEQ = 1000

#: Failures that running again will not change: the video, the request or the account is the reason.
FINAL = {
    "age_restricted", "bad_file", "bad_input", "geo_blocked", "key_refused", "no_credit", "no_picks", "no_speech",
    "no_transcript", "not_a_video", "not_found", "not_installed", "out_of_credits", "private", "refused",
    "subscribers_only", "no_space", "too_long_for_credits", "too_long", "live_stream", "spend_limit", "not_allowed", "cut_short",
    # A file the engine wrote is broken: the same files would break the same way.
    "our_fault",
}

#: How often a running job says that it is.
HEARTBEAT_SECONDS = 300.0
#: The most pieces a whole recording made tight is rendered in (`MOST_PIECES` in the engine's `export::split`).
MOST_PIECES = 10

#: A source with more pixels than this is rendered on the big machine.
BIG_PICTURE = 1920 * 1080 * 1.5
#: An edit that may be longer than this, or whose parts lie further apart in the source, in seconds, is rendered on the
#: big machine: the small one's time would run out. Shorter for one whose framing is still to be planned from the picture.
LONG_EDIT, LONG_PLAN = 180, 90

# A step that reads a stranger's media may have been taken over by it: what a step says is taken only as far as these.
MOST_CLIPS = 60
#: The most b-roll inserts of one video (`MOST_INSERTS` in the engine's `broll`).
MOST_INSERTS = 8
#: The most clips `pick` hands on early (`early::MOST` in the engine): so many may come on top of those asked for.
MOST_EARLY = 3
#: A look at the job's files that cannot be had is tried this many times, a little longer apart (seconds) each time.
SWEEP_TRIES, SWEEP_PAUSE = 3, 2.0

#: The most one line of usage may cost: the API takes no more.
MOST_USD = 20.0
#: The steps that call speech and models, and so may say what they cost.
MODEL_STEPS = ("transcript", "pick", "clean", "aiedit", "broll", "hooks", "script", "say", "voice", "pictures", "spent")
#: The job kinds that are one step over a clip's edit document, and the step of each.
DOC_KINDS = {"ai_edit": "aiedit", "broll": "broll", "hooks": "hooks"}
#: A video from a typed idea (`docs/phase3-faceless.md`): the job that writes its script, and the one that makes it.
FACELESS_KINDS = ("faceless_script", "faceless")
#: The parts of making one that each run on a machine of their own and are told of as one step, `voice`.
PARTS = {"say": "voice", "speak": "voice"}
FACELESS_STEPS = ("script", "say", "speak", "voice", "pictures")
#: The most such a job may be allowed to cost.
MOST_MAX_USD = 1.0
#: What the voice must leave for the pictures (each line has one) and for the rest of the job.
USD_PER_PICTURE, AFTER_VOICE_USD = 0.005, 0.015
#: A video's render always has this long (a little over what is held back for it), whatever is left of the money.
LEAST_RENDER_SECONDS = 240
#: The machine that speaks is not started with less than this: loading the model alone takes about a minute.
LEAST_SPEAK_SECONDS = 90
#: The most a step may say it downloaded through the proxy, in GB, and the most for a whole job.
PROXY_GB = {"fetch": 1.0, "render": 0.5}
PROXY_GB_PER_JOB = 4.0
#: What a run of a link's `fetch` or `render` that failed or was stopped is taken to have taken at the least, in GB: the
#: video's page, asked by three routes.
PROXY_GB_FAILED = 0.005


def number(value, least: float = 0.0, most: float = 1e12) -> Optional[float]:
    """`value` when it is a number from `least` to `most`; otherwise None."""
    if isinstance(value, bool) or not isinstance(value, (int, float)):
        return None
    # The range first: `isfinite` raises on an integer too large for a float.
    return value if least <= value <= most and math.isfinite(value) else None


def text(value, most: int) -> str:
    return value[:most] if isinstance(value, str) else ""


def used_lines(result: dict) -> list:
    """The usage a step says, in its answer or with its error."""
    usage = (result.get("output") or result).get("usage")
    return [line for line in usage[:20] if isinstance(line, dict)] if isinstance(usage, list) else []


def model_usage(result: dict) -> List[dict]:
    """The speech and AI lines of a step that calls them."""
    lines = []
    for line in used_lines(result):
        units, cost = number(line.get("units")), number(line.get("costUsd"))
        if line.get("kind") in ("speech", "ai", "pictures") and units is not None and cost is not None:
            lines.append({"kind": line["kind"], "provider": text(line.get("provider"), 100), "units": units, "costUsd": min(cost, MOST_USD)})
    return lines


class Running:
    """Steps going side by side. `begin(function, step, payload, told)` is the backend's: it starts one and returns
    (wait, stop), where `wait()` blocks until the step has ended and returns its result, calling `told(clip)` for each
    clip the step tells of before that, and `stop()` ends it. A `stop` that cannot yet returns what waits until it has."""

    def __init__(self, begin):
        self.begin, self.came, self.going = begin, queue.Queue(), {}

    def start(self, key, function: str, step: str, payload: dict) -> None:
        # Tells this start's words from those of an earlier one under the same key.
        token = object()
        wait, stop = self.begin(function, step, payload, lambda clip: self.came.put((key, token, clip, None, None)))

        def waiting():
            try:
                self.came.put((key, token, None, wait(), None))
            except BaseException as error:  # noqa: BLE001 - raised in `next`, or nobody would ever hear of it
                self.came.put((key, token, None, None, error))

        thread = threading.Thread(target=waiting, daemon=True)
        self.going[key] = (stop, thread, token)
        thread.start()

    def heard(self, key, token) -> bool:
        return key in self.going and self.going[key][2] is token

    def cancel(self, key) -> None:
        """Stops the step under `key`, which has not ended, and hears no more of it."""
        stop = self.going.pop(key)[0]
        try:
            stop()
        except Exception:  # noqa: BLE001 - it ends on its own
            log.warning("a step could not be stopped", exc_info=True)

    def next(self, stop: Optional[threading.Event] = None) -> tuple:
        """The next thing any of them says: (key, a clip told of, None) or (key, None, its result). Raises `Cancelled`
        as soon as `stop` is set, however long the next thing is in coming."""
        while True:
            try:
                key, token, clip, result, error = self.came.get(timeout=None if stop is None else 1.0)
            except queue.Empty:
                if stop.is_set():
                    raise Cancelled()
                continue
            if self.heard(key, token):
                break
        if error is not None:
            raise error
        if result is not None:
            del self.going[key]
        return key, clip, result

    def close(self) -> dict:
        """Stops whatever `next` has not said the end of, and gives it a moment to be gone. Returns {key: result} for
        those that did end: what they say they used is not to be lost."""
        later = []
        for stop, _, _ in self.going.values():
            try:
                later.append(stop())
            except Exception:  # noqa: BLE001 - it ends on its own; the others are still to be stopped
                log.warning("a step could not be stopped", exc_info=True)
        # Only after every other step was told to stop: this can take as long as a machine takes to be free.
        for wait in filter(callable, later):
            wait()
        until = time.monotonic() + 5
        for _, thread, _ in self.going.values():
            thread.join(max(0.0, until - time.monotonic()))
        results = {}
        while not self.came.empty():
            key, token, _, result, _ = self.came.get()
            if result is not None and self.heard(key, token):
                results[key] = result
        self.going = {}
        return results


class StepFailed(Exception):
    def __init__(self, step: str, error: dict):
        super().__init__(f"{step}: {error.get('message')}")
        self.step, self.error = step, error


def public_error(error: dict) -> dict:
    """What the API is told: the engine's `Problem` shape."""
    code = error.get("code")
    return {
        "code": code if isinstance(code, str) and re.fullmatch(r"[a-z_]{1,50}", code) else "unexpected",
        "message": text(error.get("message"), 500) or "Something went wrong.",
        "fix": text(error.get("fix"), 500) or None,
    }


def summed(usage: List[dict]) -> List[dict]:
    """One line for each kind and provider: the API takes at most 100 in an event."""
    lines: dict = {}
    for line in usage:
        key = (line.get("kind"), line.get("provider"))
        total = lines.setdefault(key, {"kind": key[0], "provider": key[1], "units": 0, "costUsd": 0})
        total["units"] = round(total["units"] + (line.get("units") or 0), 6)
        total["costUsd"] = round(total["costUsd"] + (line.get("costUsd") or 0), 6)
    return list(lines.values())


def machine_usage(function: str, result: dict) -> dict:
    """What one run of a step cost in machine time, from what the runner measured. `units` is its seconds."""
    seconds, cpu, memory = (number(result.get(name), 0, 1e7) or 0.0 for name in ("seconds", "cpuSeconds", "peakMemoryMb"))
    cost = min(compute_cost(function, seconds, cpu, memory), MOST_USD)
    log.info("%s: %.1f s, %.1f CPU-seconds, %.0f MB, $%.5f", function, seconds, cpu, memory, cost)
    return {"kind": "compute", "provider": "modal", "units": round(seconds, 2), "costUsd": round(cost, 6)}


class Job:
    def __init__(self, job: dict, backend, send: Callable[[dict], object]):
        # How much work joining the takes is only picks a machine: no step is told it.
        self.takes_load = number(job.get("takesLoad")) or 0.0
        self.job = {name: value for name, value in job.items() if name != "takesLoad"}
        self.backend, self.send = backend, send
        #: Each step's time and result, for the report printed at the end.
        self.timings: dict = {}
        self.proxy_gb = 0.0
        #: Whether this job's link steps go through a proxy, as far as a runner has said.
        self.proxied = True
        #: The most the job was seen to have in the store, in bytes.
        self.stored = 0.0
        #: What ran and no event has told of yet: however the job ends, the last event takes it.
        self.unsaid: List[dict] = []
        #: What the events have told of so far, in dollars.
        self.told_usd = 0.0
        #: Set when a heartbeat was answered with "stop": nothing more is started.
        self.cancelled = threading.Event()

    def heartbeat(self, ended: threading.Event) -> None:
        """Says the job is at work until `ended` is set. No usage goes with it, and it takes no event number: the API
        only notes that it was heard from."""
        while not ended.wait(HEARTBEAT_SECONDS):
            try:
                self.send({"jobId": self.job["jobId"], "ts": int(time.time()), "seq": 0, "type": "heartbeat"})
            except Cancelled:
                self.cancelled.set()
                return
            except Exception:  # noqa: BLE001 - the next one may get through
                log.warning("a heartbeat was not sent", exc_info=True)

    def going_on(self) -> None:
        if self.cancelled.is_set():
            raise Cancelled()

    def told(self) -> List[dict]:
        """What no event has told of, for the one being made."""
        lines, self.unsaid = self.unsaid, []
        self.told_usd += sum(line.get("costUsd") or 0 for line in lines)
        return lines

    def spent_usd(self) -> float:
        """What the job has cost so far, as far as it is known: told or not."""
        return round(self.told_usd + sum(line.get("costUsd") or 0 for line in self.unsaid), 6)

    def usage_of(self, step: str, function: str, result: dict) -> List[dict]:
        """What a step used: the machine's time, and what it says itself as far as a step of its kind may say it."""
        own = model_usage(result) if step in MODEL_STEPS else []
        if step in PROXY_GB:
            own += self.proxy_usage(step, result)
        own.append(machine_usage(function, result))
        return own

    def proxy_usage(self, step: str, result: dict) -> List[dict]:
        """What one run of a step took through the proxy. A run of a link's step that failed or was stopped is billed
        what was seen of it, and at least the page: it may have said nothing."""
        terms = self.job.get("proxy") or {}
        # Off: the runner gives no step a proxy, so there is nothing to bill.
        if terms.get("on") is False:
            return []
        said = [number(line.get("units")) for line in used_lines(result) if line.get("kind") == "proxy"]
        said = [gb for gb in said if gb is not None]
        self.proxied = result.get("proxied", self.proxied)
        link = (self.job.get("source") or {}).get("type") == "youtube"
        if link and not result.get("ok") and self.proxied:
            seen = (number(result.get("proxyBytes"), 0, 1e15) or 0.0) / 1e9
            said = [max(sum(said), seen, PROXY_GB_FAILED)]
        if not said:
            return []
        # An edit's one render may fetch 15 minutes of the video, more than any clip.
        most = PROXY_GB["fetch" if self.job.get("kind") == "edit" else step]
        gb = min(sum(said), most, PROXY_GB_PER_JOB - self.proxy_gb)
        self.proxy_gb += gb
        # The price is ours, not the step's.
        return [{"kind": "proxy", "provider": "proxy", "units": round(gb, 6), "costUsd": round(min(gb * terms.get("usdPerGb", USD_PER_PROXY_GB), MOST_USD), 6)}]

    def emit(self, kind: str, step: Optional[str] = None, clip: Optional[dict] = None, usage=None, error=None, seq=None):
        # The API takes an event only with its job's id and the time it was made.
        number = seq if seq is not None else SEQ[(kind, step if kind.startswith("step") else None)]
        event = {"jobId": self.job["jobId"], "ts": int(time.time()), "seq": number, "type": kind}
        for name, value in (("step", step), ("clip", clip), ("usage", None if usage is None else summed(usage)), ("error", error)):
            if value is not None:
                event[name] = value
        self.send(event)

    def given(self) -> dict:
        """The job as the steps are told it. A job over an edit document is a plain one to its step: what an AI edit is
        asked goes beside it."""
        if self.job.get("kind") not in DOC_KINDS:
            return self.job
        return {name: value for name, value in self.job.items() if name not in ("kind", "ai")}

    def payload(self, step: str, **more) -> dict:
        """A step's input: the job, and the files it may use."""
        payload = {"job": self.given(), **more}
        payload["grant"] = self.backend.grant(step, payload)
        return payload

    def second(self, function: str, step: str, result: dict) -> Optional[str]:
        """The machine for a failed step's second try: a bigger one after running out of memory, and for an edit's render
        whatever stopped it, the same one for a passing fault. None when trying again is of no use."""
        big = f"{step}_big"
        if result["oom"]:
            if function == big or big not in SIZES:
                return None
            function = big
        elif result["error"]["code"] in FINAL:
            return None
        elif (step in DOC_KINDS.values() or step in FACELESS_STEPS) and result["error"]["code"] == "bad_reply":
            # The step asked twice already, and its answers are saved: another try would hear the same.
            return None
        elif step == "render" and self.job.get("kind") == "edit" and big in SIZES:
            function = big
        log.info("running %s again on %s: %s", step, function, result["error"]["code"])
        return function

    def again(self, function: str, step: str, payload: dict, result: dict):
        """A failed step's second try. Returns (function, result), or None when there is to be none."""
        function = self.second(function, step, result)
        if not function:
            return None
        if "spentUsd" in payload:
            # What the first try paid for is told now, so that the second knows what is left.
            if step in MODEL_STEPS:
                self.spent()
            payload = {**payload, "spentUsd": self.spent_usd()}
            if "machineSeconds" in payload:
                payload["machineSeconds"] = self.render_seconds()
        # Addresses of its own: the first try's may be running out.
        return function, self.backend.run(function, step, {**payload, "grant": self.backend.grant(step, payload)})

    def trusted(self, step: str, **more) -> Optional[dict]:
        """A step that opens no media and is run here, where the bucket's keys are. None when it could not be run."""
        try:
            return self.backend.trusted(step, {"job": self.given(), **more})
        except Exception:
            log.exception("%s could not be run", step)
            return None

    def sweep(self, ended: bool = False) -> Optional[bool]:
        """Looks at what the job has in the store: a signed address cannot limit what is put there. False when
        something was larger than the job can need (it has been removed), None when no look could be had. `ended`: the
        job failed or was cancelled, and the pieces of a render that will not be joined go too."""
        for attempt in range(SWEEP_TRIES):
            time.sleep(SWEEP_PAUSE * attempt)
            result = self.trusted("sweep", **({"ended": True} if ended else {}))
            if result and result["ok"]:
                self.stored = max(self.stored, number(result["output"].get("bytes"), 0, 1e15) or 0.0)
                return not result["output"].get("removed")
            log.warning("the job's files could not be looked at")
        return None

    def swept(self, step: str) -> None:
        """The job goes on only when its files were looked at and are no larger than they can be."""
        within = self.sweep()
        if within:
            return
        code, message = (
            ("service_down", "This job's files could not be checked.")
            if within is None
            else ("unexpected", "This job's files grew larger than they can be.")
        )
        raise StepFailed(step, {"code": code, "message": message, "fix": "Try again."})

    def stored_usage(self) -> list:
        """Told once, when the job ends."""
        gb = self.stored / 1e9
        return [{"kind": "storage", "provider": "r2", "units": round(gb, 6), "costUsd": round(min(gb * USD_PER_STORED_GB, MOST_USD), 6)}] if gb else []

    def taken(self) -> Optional[dict]:
        """What `fetch` would answer, when what many people share already has this video."""
        if (self.job.get("source") or {}).get("type") != "youtube":
            return None
        result = self.trusted("cache", mode="take")
        if result and result["ok"]:
            return result["output"] if result["output"].get("hit") is True else None
        if result and result["error"]["code"] == "too_long_for_credits":
            raise StepFailed("fetch", result["error"])
        if result:
            log.warning("the shared copy could not be used: %s", result["error"]["message"])
        return None

    def keep(self) -> None:
        """Shares what was fetched and heard. A job does not fail for this."""
        if (self.job.get("source") or {}).get("type") == "youtube":
            result = self.trusted("cache", mode="keep")
            if result and not result["ok"]:
                log.warning("nothing was shared: %s", result["error"]["message"])

    def step(self, step: str, payload: dict, function: Optional[str] = None) -> dict:
        """Runs one step, with its second try. What both used is left in `unsaid`."""
        function = function or step
        self.going_on()
        result = self.backend.run(function, step, payload)
        self.unsaid += self.usage_of(step, function, result)
        seconds = result["seconds"]
        if not result["ok"]:
            second = self.again(function, step, payload, result)
            if second:
                function, result = second
                self.unsaid += self.usage_of(step, function, result)
                seconds += result["seconds"]
        self.ended(step, result, seconds)
        self.swept(step)
        return result

    def ended(self, step: str, result: dict, seconds: float) -> None:
        """A step after its last try: its time is noted, and a failure is raised with what it had paid for."""
        self.timings[step] = {"seconds": round(seconds, 2), "detail": (result.get("output") or {}).get("timings")}
        if not result["ok"]:
            if step in MODEL_STEPS:
                self.spent()
            raise StepFailed(step, result["error"])

    def spent(self) -> None:
        """What `transcript`, `pick`, `clean`, `aiedit`, `broll` or a step of a video from an idea paid for in tries that failed, were killed or were stopped."""
        told = self.trusted("spent")
        if told and told["ok"]:
            self.unsaid += model_usage(told)

    def simple(self, step: str, function: Optional[str] = None) -> dict:
        self.emit("step_started", step)
        result = self.step(step, self.payload(step), function)
        self.emit("step_done", step, usage=self.told())
        return result["output"]

    def fetch_machine(self) -> str:
        """A recording joined from several files is encoded again in `fetch`: a long or heavy one takes a bigger machine."""
        takes = (self.job.get("source") or {}).get("takes")
        work = max(number(self.job.get("maxSeconds")) or 0, self.takes_load)
        return "fetch_big" if takes and work > BIG_JOIN_SECONDS else "fetch"

    def skip(self, step: str) -> None:
        """A step that was done for an earlier job: told of, with nothing to pay."""
        self.emit("step_started", step)
        self.emit("step_done", step, usage=[])

    def renders_ahead(self) -> bool:
        """Whether a render may be begun before its clip is certain. One that is thrown away has cost its machine's
        seconds, and for a link behind the proxy the bytes of its part of the video too, which is too much to risk."""
        return (self.job.get("source") or {}).get("type") == "upload" or (self.job.get("proxy") or {}).get("on") is False

    def most_clips(self) -> int:
        return min((self.job.get("options") or {}).get("maxClips") or MOST_CLIPS, MOST_CLIPS)

    def numbers(self, picked: dict) -> List[int]:
        """The clips to render: the picker's numbers, no more of them than were asked for and each once."""
        most = self.most_clips()
        clips = picked.get("clips")
        if not clips:
            raise StepFailed("pick", {"code": "no_picks", "message": "There was no clip to make."})
        numbers = [clip.get("n") if isinstance(clip, dict) else None for clip in clips] if isinstance(clips, list) else [None]
        # A clip told early that the picker's last ranking left out of the places comes on top of them.
        most = min(most + MOST_EARLY, MOST_CLIPS)
        if len(numbers) > most or not all(type(n) is int and 1 <= n <= most for n in numbers) or len(set(numbers)) != len(numbers):
            raise StepFailed("pick", {"code": "unexpected", "message": "The picker answered with clips that were not asked for."})
        return numbers

    def clip(self, n: int, output: dict) -> dict:
        """A rendered clip as the job has it: its number and its files are ours; the rest is only words and measures."""
        prefix = f"u/{self.job['userId']}/j/{self.job['jobId']}/clips/{n}"
        post = output.get("post")
        # Said of a whole recording that had to be ended early: it is paid for only so far.
        recorded = number(output.get("recordingSeconds"), 0, 3600)
        # How many b-roll inserts a whole recording's video was made with: they are paid for only when it has them.
        broll = output.get("broll")
        return {
            **({} if recorded is None else {"recordingSeconds": recorded}),
            **({"broll": broll} if type(broll) is int and 0 <= broll <= MOST_INSERTS else {}),
            "n": n,
            "title": text(output.get("title"), 200),
            "seconds": number(output.get("seconds"), 0, 3600) or 0,
            "score": number(output.get("score"), 0, 100),
            "reason": text(output.get("reason"), 300),
            "key": f"{prefix}.mp4",
            "thumbKey": f"{prefix}.jpg" if output.get("thumbKey") else None,
            "post": text(post, 4000) if isinstance(post, str) else None,
        }

    def clips(self, function: str) -> tuple:
        """Picks, and renders side by side with it: a clip's render starts as soon as `pick` tells of the clip, and the
        rest when the picking has ended. Each is told of as soon as it is ready; the ones that failed get their second
        try after. The first clip's render may start before that, on the clip `pick` says it will most likely be
        (`likely`): it is told of only when `pick` then names the same cut, and is thrown away otherwise. Returns
        (clips, the numbers that failed, each with its error).

        When the picking fails after renders were started, they finish: the job then ends `partial`, told to the API as
        `failed`, so that only the clips delivered are paid for."""
        done, failed, later, per_clip = [], [], [], {}
        #: Each render's input by clip number: a clip is started once, however often it is told of.
        payloads: dict = {}
        #: The captions `pick` tells of after its clips, by number: it writes them while the renders run.
        posts: dict = {}
        #: What has not ended, by "pick" or clip number: (step, function, since when).
        going: dict = {}
        picking_tries, picking_seconds, gave_up = 1, 0.0, None
        #: While the first clip's render is ahead of the word on it: the cut it renders, and its end if that came first.
        self.going_on()
        early, held = None, None
        announced = False
        running = self.backend.running()

        def start(key, step, machine, payload):
            running.start(key, machine, step, payload)
            going[key] = (step, machine, time.monotonic())

        def render(numbers):
            nonlocal announced
            if not numbers:
                return
            if not announced:
                announced = True
                self.emit("step_started", "render")
            granted = {n: self.payload("render", clip=n) for n in numbers}
            payloads.update(granted)
            for n, payload in granted.items():
                start(n, "render", function, payload)

        def ready(n, result, usage):
            clip = self.clip(n, result["output"])
            # A render that started before the caption was written does not know it.
            clip["post"] = clip["post"] or posts.get(n)
            done.append(clip)
            self.emit("clip_ready", "render", clip=clip, usage=usage, seq=CLIP_SEQ + n)

        def rendered(n, result, usage):
            per_clip[n] = (result.get("output") or {}).get("timings")
            if result["ok"]:
                ready(n, result, usage)
            else:
                self.unsaid += usage
                later.append((n, result))

        def settle(cut):
            """The word on the first clip: its early render stands when it is of `cut`, and is thrown away otherwise."""
            nonlocal early, held
            if early is None:
                return
            # Taken first: a job cancelled while the clip is told of must not count what it used twice.
            ahead, kept, early, held = early, held, None, None
            if cut == ahead:
                if kept:
                    rendered(1, *kept)
            else:
                if kept:
                    self.unsaid += kept[1]
                else:
                    step, machine, since = going.pop(1)
                    running.cancel(1)
                    self.unsaid += self.usage_of(step, machine, {"seconds": min(time.monotonic() - since, SIZES[machine].timeout)})
                del payloads[1]

        try:
            self.emit("step_started", "pick")
            start("pick", "pick", "pick", self.payload("pick"))
            while going:
                key, clip, result = running.next()
                self.going_on()
                if result is None:
                    # Only the number, the caption and which cut it is are taken from what the step tells: it reads a
                    # stranger's sound.
                    n = clip.get("n")
                    if type(n) is int and 1 <= n <= self.most_clips():
                        if "likely" in clip:
                            if n == 1 and not payloads and isinstance(clip["likely"], str) and self.renders_ahead():
                                early = clip["likely"]
                                render([n])
                            continue
                        if n == 1 and "cut" in clip:
                            settle(clip["cut"])
                        if isinstance(clip.get("post"), str):
                            posts[n] = text(clip["post"], 4000)
                        if n not in payloads:
                            render([n])
                    continue
                step, machine, _ = going.pop(key)
                usage = self.usage_of(step, machine, result)
                if step == "render":
                    if key == 1 and early is not None:
                        held = (result, usage)
                    else:
                        rendered(key, result, usage)
                    continue
                self.unsaid += usage
                # A picking that has ended without a word on the first clip did not choose it as it was rendered.
                settle(None)
                picking_seconds += result["seconds"]
                if not result["ok"] and picking_tries == 1:
                    machine = self.second(machine, "pick", result)
                    if machine:
                        # It brings the answers it had back and tells the same clips under the same numbers.
                        picking_tries = 2
                        start("pick", "pick", machine, self.payload("pick"))
                        continue
                try:
                    self.ended("pick", result, picking_seconds)
                except StepFailed as error:
                    if not payloads:
                        raise
                    gave_up = error
                    continue
                self.swept("pick")
                numbers = self.numbers(result["output"])
                self.emit("step_done", "pick", usage=self.told())
                render([n for n in numbers if n not in payloads])
        except Exception:
            # A job that is cancelled here stops the picking, the renders still going and the ones still waiting. What
            # they used is noted: by what they said when they got to say it, else their machines until now.
            ran = {key: min(time.monotonic() - since, SIZES[machine].timeout) for key, (_, machine, since) in going.items()}
            ended = running.close()
            if held:
                self.unsaid += held[1]
            for key, (step, machine, _) in going.items():
                result = ended.get(key) or {"seconds": ran[key]}
                self.unsaid += self.usage_of(step, machine, result)
                # Only now that it is stopped: both write what has been told of. It reaches the daily caps this way.
                if step == "pick" and not result.get("ok"):
                    self.spent()
            raise
        finally:
            running.close()
        for n, result in later:
            second = self.again(function, "render", payloads[n], result)
            if second:
                usage = self.usage_of("render", *second)
                result = second[1]
                if result["ok"]:
                    per_clip[n] = result["output"].get("timings")
                    ready(n, result, usage)
                    continue
                self.unsaid += usage
            log.warning("clip %s could not be made: %s", n, result["error"]["message"])
            failed.append((n, result["error"]))
        # A caption told after its clip was made still goes in the job's result.
        for clip in done:
            clip["post"] = clip["post"] or posts.get(clip["n"])
        self.timings["clips"] = per_clip
        if gave_up:
            if not done:
                raise gave_up
            log.warning("the picking failed after %s clips were made: %s", len(done), gave_up.error.get("message"))
            raise StepFailed("pick", {"code": "partial", "message": "Only some of the clips could be made.", "fix": "Try again."})
        return done, failed

    def finish(self, done: list, failed: list) -> dict:
        """The job's result, and the word that it is done."""
        self.emit("step_started", "finish")
        self.step("finish", self.payload("finish", clips=done, failed=failed))
        self.emit("step_done", "finish", usage=self.told())
        self.emit("done", usage=self.stored_usage() or None)
        return {"status": "done", "clips": len(done), "failed": failed}

    def edit_machine(self) -> str:
        """The machine an edit is rendered on. The work goes with the source and what is planned from it, not only with
        the finished length. An edit that cannot be weighed goes to the big one."""
        result = self.trusted("weigh")
        found = result["output"] if result and result["ok"] else {}
        span, jumps, width, height = (number(found.get(name), 0, 1e7) for name in ("span", "jumps", "width", "height"))
        if None in (span, jumps, width, height):
            return "render_big"
        heavy = (
            max(number(self.job.get("maxSeconds")) or 0, span) > LONG_EDIT
            or width * height > BIG_PICTURE
            or jumps > 0
            or (found.get("replan") is not False and span > LONG_PLAN)
        )
        return "render_big" if heavy else "render"

    def doc_change(self, step: str) -> dict:
        """One change of a clip's edit document, from the person's instruction (`aiedit`) or with stock footage
        (`broll`), or suggestions for it (`hooks`): one step, which opens nothing of the person's video. The change is in
        the job's `patch.json` (the suggestions in `hooks.json`) by the time `done` is told."""
        self.emit("step_started", step)
        more = dict(self.job["ai"]) if step == "aiedit" else {}
        self.step(step, self.payload(step, **more))
        self.emit("step_done", step, usage=self.told())
        self.emit("done", usage=self.stored_usage() or None)
        return {"status": "done", "clips": 0, "failed": []}

    def money(self, step: str, **more) -> dict:
        """The input of a step of a video from an idea: it is told what the job has spent, and starts nothing past what
        the job may."""
        return self.payload(step, spentUsd=self.spent_usd(), **more)

    def render_seconds(self) -> int:
        """How long a video's render may run: as long as what is left of `maxUsd` pays for, and no less than the least."""
        left = (number(self.job.get("maxUsd"), 0, MOST_MAX_USD) or 0.0) - self.spent_usd()
        return int(max(LEAST_RENDER_SECONDS, min(left / compute_cost("render", 1.0), SIZES["render"].timeout - 30)))

    def script(self) -> dict:
        """The script of a video, written from the person's idea: one step, which makes no clip."""
        self.emit("step_started", "script")
        self.step("script", self.money("script"))
        self.emit("step_done", "script", usage=self.told())
        self.emit("done", usage=self.stored_usage() or None)
        return {"status": "done", "clips": 0, "failed": []}

    def speak(self, lines: int) -> None:
        """The voice, on the GPU, with no longer than the job can pay for."""
        for attempt in (1, 2):
            left = number(self.job.get("maxUsd"), 0, MOST_MAX_USD) or 0.0
            left -= self.spent_usd() + lines * USD_PER_PICTURE + AFTER_VOICE_USD
            seconds = min(SIZES["speak"].timeout - 30, left / compute_cost("speak", 1.0))
            if seconds < LEAST_SPEAK_SECONDS:
                raise StepFailed("voice", {"code": "spend_limit", "message": "This video reached the most that may be spent on it.", "fix": None})
            result = self.backend.run("speak", "speak", self.payload("speak", gpuSeconds=int(seconds)))
            self.unsaid += self.usage_of("speak", "speak", result)
            self.timings["speak"] = {"seconds": round(result["seconds"], 2), "detail": (result.get("output") or {}).get("timings")}
            if result["ok"]:
                break
            if attempt == 2 or result["oom"] or result["error"]["code"] in FINAL:
                raise StepFailed("voice", result["error"])
            log.info("running the voice again: %s", result["error"]["code"])
        self.swept("voice")

    def video_from_idea(self) -> dict:
        """The video of an approved script: the voice (what is read, then read aloud, then put together), a picture for
        each line, and the render. Its one clip is the video, told of only when everything is made."""
        self.emit("step_started", "voice")
        said = self.step("say", self.money("say"))["output"]
        lines = number(said.get("lines"), 1, 15)
        if lines is None:
            raise StepFailed("voice", {"code": "unexpected", "message": "The lines to read aloud were not said."})
        self.speak(int(lines))
        self.step("voice", self.money("voice"))
        self.emit("step_done", "voice", usage=self.told())
        self.emit("step_started", "pictures")
        self.step("pictures", self.money("pictures"))
        self.emit("step_done", "pictures", usage=self.told())
        self.emit("step_started", "render")
        clip = self.clip(1, self.step("render", self.money("render", clip=1, machineSeconds=self.render_seconds()))["output"])
        self.emit("clip_ready", "render", clip=clip, usage=self.told(), seq=CLIP_SEQ + 1)
        self.emit("step_done", "render", usage=[])
        self.emit("done", usage=self.stored_usage() or None)
        return {"status": "done", "clips": 1, "failed": []}

    def pieces(self) -> int:
        """In how many pieces a whole recording made tight is rendered: 0 for one."""
        result = self.trusted("weigh")
        found = result["output"].get("pieces") if result and result["ok"] else None
        return found if type(found) is int and 2 <= found <= MOST_PIECES else 0

    def in_pieces(self, of: int) -> dict:
        """A whole recording made tight, rendered in pieces: the pictures of each piece side by side, with the sound of
        the whole video and the editor's preview beside them, and then the join that makes the one clip. A piece that
        fails gets the second try any render gets. The preview is not worth one, and the video is told of without
        waiting for it."""
        self.going_on()
        self.emit("step_started", "render")
        began = time.monotonic()
        pieces = {"sound": ("render", {"kind": "sound"}), "preview": ("render", {"kind": "preview"})}
        pieces.update({f"picture-{n}": ("segment", {"kind": "picture", "n": n, "of": of}) for n in range(1, of + 1)})
        running = self.backend.running()
        going, tried, detail, clip = {}, set(), {}, None
        since: dict = {}

        def start(key: str, function: str) -> None:
            going[key], since[key] = function, time.monotonic()
            running.start(key, function, "render", self.payload("render", clip=1, piece=pieces[key][1]))

        def heard(key: str, result: dict) -> None:
            self.unsaid += self.usage_of("render", going.pop(key), result)
            detail[key] = {"seconds": round(result["seconds"], 2), **((result.get("output") or {}).get("timings") or {})}

        try:
            for key, (function, _) in pieces.items():
                start(key, function)
            while going:
                key, _, result = running.next(self.cancelled)
                function = going[key]
                heard(key, result)
                self.going_on()
                if not result["ok"]:
                    second = None if key in tried or key == "preview" else self.second(function, "render", result)
                    if second:
                        tried.add(key)
                        start(key, second)
                    elif key != "preview":
                        raise StepFailed("render", result["error"])
                if key == "join" and result["ok"]:
                    clip = self.clip(1, result["output"])
                    self.emit("clip_ready", "render", clip=clip, usage=self.told(), seq=CLIP_SEQ + 1)
                elif "join" not in pieces and not set(going) - {"preview"}:
                    pieces["join"] = ("render", {"kind": "join", "of": of})
                    start("join", "render")
        finally:
            # The ones stopped because the job is over: by what they said when they got to say it, else their machines
            # until now. It reaches the daily caps this way.
            ran = {key: min(time.monotonic() - since[key], SIZES[function].timeout) for key, function in going.items()}
            ended = running.close()
            for key in list(going):
                heard(key, ended.get(key) or {"seconds": ran[key]})
        self.timings["render"] = {"seconds": round(time.monotonic() - began, 2), "detail": detail}
        self.swept("render")
        self.emit("step_done", "render", usage=self.told())
        return self.finish([clip], [])

    def add_broll(self) -> None:
        """Stock footage for a whole recording made tight, laid over it before it is rendered. The video is not lost for
        it: a step that fails leaves it as it is, and what was paid for is still told."""
        self.emit("step_started", "broll")
        try:
            self.step("broll", self.payload("broll"))
        except StepFailed as error:
            log.warning("the video is made without b-roll: %s", error.error.get("message"))
        self.emit("step_done", "broll", usage=self.told())

    def export(self, machine: str) -> dict:
        """One render, of clip 1, and the result: an edit of an earlier job's clip, for which nothing is fetched whole,
        listened to, picked or shared, or a whole recording made tight."""
        self.emit("step_started", "render")
        clip = self.clip(1, self.step("render", self.payload("render", clip=1), machine)["output"])
        self.emit("clip_ready", "render", clip=clip, usage=self.told(), seq=CLIP_SEQ + 1)
        self.emit("step_done", "render", usage=[])
        return self.finish([clip], [])

    def run(self) -> dict:
        """Runs the job. Returns ``{"status": "done"|"partial"|"failed"|"cancelled", ...}``; never raises for a job's own
        failure."""
        step = "fetch"
        ended = threading.Event()
        threading.Thread(target=self.heartbeat, args=(ended,), daemon=True).start()
        try:
            if self.job.get("kind") == "edit":
                step = "render"
                return self.export(self.edit_machine())
            if self.job.get("kind") == "faceless_script":
                step = "script"
                return self.script()
            if self.job.get("kind") == "faceless":
                step = "voice"
                return self.video_from_idea()
            if self.job.get("kind") in DOC_KINDS:
                step = DOC_KINDS[self.job["kind"]]
                return self.doc_change(step)
            shared = self.taken()
            if shared:
                self.skip("fetch")
                fetched = shared
            else:
                fetched = self.simple("fetch", self.fetch_machine())
            step = "transcript"
            # A transcript shared from an earlier job needs no machine of its own.
            if shared and shared.get("transcriptCached") is True:
                self.skip(step)
            else:
                self.simple("transcript")
                self.keep()
            if self.job.get("kind") == "edit_full":
                # The recording is made tight into one clip: nothing is picked, and its long render has the big machine.
                step = "clean"
                self.simple("clean")
                if (self.job.get("autoEdit") or {}).get("broll") is True:
                    step = "broll"
                    self.add_broll()
                step = "render"
                of = self.pieces()
                return self.in_pieces(of) if of else self.export("render_big")
            step = "pick"
            video = fetched.get("video") if isinstance(fetched.get("video"), dict) else {}
            big = (number(video.get("width")) or 0) * (number(video.get("height")) or 0) > BIG_PICTURE
            done, failed = self.clips("render_big" if big else "render")
            step = "render"
            if not done:
                raise StepFailed(step, failed[0][1] if failed else {"code": "no_picks", "message": "There was no clip to make."})
            self.swept(step)
            self.emit("step_done", step, usage=self.told())
            step = "finish"
            return self.finish(done, [n for n, _ in failed])
        except Cancelled:
            log.info("the API says this job is over: stopping")
            self.sweep(ended=True)
            self.close(step)
            return {"status": "cancelled"}
        except StepFailed as error:
            return self.fail(PARTS.get(error.step, error.step), error.error)
        except Exception:  # A bug or a lost container: the API is still told, so that it can give the credits back.
            log.exception("the job stopped unexpectedly in %s", step)
            return self.fail(step, {"code": "unexpected", "message": "Something went wrong while making the clips.", "fix": "Try again."})
        finally:
            ended.set()

    def close(self, step: str) -> None:
        """A cancelled job hears of nothing more, but the API still counts what ran: one last event when some of it
        has not been told of. One stopped by the answer to a heartbeat always sends it: only by it does the API know
        that nothing of the job is running any more."""
        if not self.unsaid and not self.cancelled.is_set():
            return
        error = {"code": "cancelled", "message": "The job was cancelled.", "fix": None}
        try:
            self.emit("failed", step=step, error=error, usage=self.told() + self.stored_usage())
        except Cancelled:
            pass  # The answer to any event of a job that is over.

    def fail(self, step: str, error: dict) -> dict:
        self.sweep(ended=True)
        usage = self.told() + self.stored_usage() or None
        try:
            self.emit("failed", step=step, error=public_error(error), usage=usage)
        except Cancelled:
            return {"status": "cancelled"}
        status = "partial" if error.get("code") == "partial" else "failed"
        return {"status": status, "step": step, "error": public_error(error)}


def run_job(job: dict, backend, send: Callable[[dict], object]) -> dict:
    """`job` is `start_job`'s body without `callbackUrl`: ``{jobId, userId, source, options, r2Prefix}``."""
    runner = Job(job, backend, send)
    outcome = runner.run()
    outcome["timings"] = runner.timings
    return outcome


#: What of `start_job`'s body the job is. `videoId` is accepted and left out: the cache goes by the id in `source.url`,
#: the one that is downloaded (security I7).
JOB_FIELDS = ("jobId", "userId", "source", "options", "r2Prefix", "maxSeconds")


#: The most a `start_job` or `probe` body may be.
MOST_BODY = 65536


def authorized(authorization: str, token: str) -> bool:
    """Looked at before anything else, the body included. An unset token lets nobody in."""
    return bool(token) and hmac.compare_digest((authorization or "").encode(), f"Bearer {token}".encode())


UNAUTHORIZED = (401, {"code": "unauthorized", "message": "Bad token."})
TOO_BUSY = (429, {"code": "busy", "message": "Too many requests: try again in a minute."})


class Limit:
    """So many calls at once, filled again by the minute: what a leaked token can start is bounded."""

    def __init__(self, burst: int, per_minute: float, clock=time.monotonic):
        self.burst, self.rate, self.clock = burst, per_minute / 60.0, clock
        self.left, self.at = float(burst), clock()

    def take(self) -> bool:
        now = self.clock()
        self.left, self.at = min(self.burst, self.left + (now - self.at) * self.rate), now
        if self.left < 1:
            return False
        self.left -= 1
        return True


def refused(authorization: str, raw: bytes, token: str) -> Optional[tuple]:
    """What both web endpoints answer before reading anything of the body."""
    if not authorized(authorization, token):
        return UNAUTHORIZED
    if len(raw) > MOST_BODY:
        return 413, {"code": "bad_input", "message": "The request is too large."}
    return None


def parsed(raw: bytes):
    try:
        return json.loads(raw)
    except RecursionError:
        raise ValueError("the request is nested too deeply") from None


def is_id(value) -> bool:
    return isinstance(value, str) and re.fullmatch(r"[A-Za-z0-9_-]{1,100}", value) is not None


#: Why a video cannot be had, as the API words it: a 422. Anything else that goes wrong is ours, a 503. The API throws an
#: upload away for any of its own, so only what says the file itself cannot be used is one.
CANNOT_BE_HAD = {
    "youtube": frozenset("blocked private subscribers_only age_restricted geo_blocked live_stream not_found not_a_video".split()),
    "upload": frozenset("bad_file not_a_video no_speech".split()),
}


def check_probe(authorization: str, raw: bytes, token: str) -> tuple:
    """(status, body) when the request is refused; (None, {source, userId?}) when the video is to be looked at. The
    engine checks the link and the key again."""
    early = refused(authorization, raw, token)
    if early:
        return early
    try:
        body = parsed(raw)
        source = body["source"]
        field = {"youtube": "url", "upload": "key"}[source["type"]]
        if not isinstance(source[field], str) or not source[field]:
            raise ValueError
        asked = {"source": {"type": source["type"], field: source[field]}}
        # One of several files to be joined may have no sound.
        if body.get("silentOk") is True and field == "key":
            asked["silentOk"] = True
        # When the API says who asks, an upload must be theirs.
        user = body.get("userId")
        if user is not None:
            if not is_id(user) or (field == "key" and not source[field].startswith(f"u/{user}/uploads/")):
                raise ValueError
            asked["userId"] = user
    except (ValueError, KeyError, TypeError):
        return 400, {"code": "bad_input", "message": "source is a YouTube url or an upload key of the user's"}
    return None, asked


def probe_video(asked: dict, backend) -> dict:
    """Looks at the video, on a machine with no key. Returns the step's result."""
    payload = dict(asked)
    try:
        # A link is read from its site; only an upload is in the store.
        if asked["source"]["type"] == "upload":
            payload["grant"] = backend.grant("probe", payload)
        return backend.run("probe_video", "probe", payload)
    except Exception:
        log.exception("a video could not be looked at")
        return {"ok": False, "error": {"code": "unexpected", "message": "The video could not be looked at."}}


def probe_answer(asked: dict, result: dict) -> tuple:
    if result["ok"]:
        output = result["output"]
        seconds = number(output.get("durationSeconds"), 0, 1e7)
        if not seconds:
            return 503, {"code": "service_down"}
        answer = {"durationSeconds": seconds}
        for told in ("sound", "hdr"):
            if isinstance(output.get(told), bool):
                answer[told] = output[told]
        if isinstance(output.get("title"), str):
            answer["title"] = output["title"][:300]
        for side in ("width", "height"):
            if number(output.get(side), 1, 16384) is not None:
                answer[side] = int(output[side])
        return 200, answer
    code = result["error"]["code"]
    if code in CANNOT_BE_HAD[asked["source"]["type"]]:
        return 422, {"code": code}
    if code == "bad_input":
        return 400, {"code": code, "message": result["error"]["message"][:500]}
    log.warning("probe: %s: %s", code, result["error"]["message"])
    return 503, {"code": "service_down"}


def handle_probe(authorization: str, raw: bytes, token: str, backend) -> tuple:
    """What `probe` answers: (status, body)."""
    status, value = check_probe(authorization, raw, token)
    return (status, value) if status else probe_answer(value, probe_video(value, backend))


def check_options(options) -> dict:
    if options is None:
        return {}
    if not isinstance(options, dict) or set(options) - {"contentType", "language", "maxClips"}:
        raise ValueError("options is contentType, language and maxClips")
    for name in ("contentType", "language"):
        if options.get(name) is not None and not isinstance(options[name], str):
            raise ValueError(f"{name} is a word")
    most = options.get("maxClips")
    if most is not None and not (type(most) is int and 1 <= most <= MOST_CLIPS):
        raise ValueError("maxClips is from 1 to 60")
    return options


def check_proxy(terms) -> dict:
    """The API's word on the YouTube proxy: whether this job may use one, and what a GB of it costs."""
    if not isinstance(terms, dict) or type(terms.get("on")) is not bool or number(terms.get("usdPerGb"), 0, 1000) is None:
        raise ValueError("proxy is {on, usdPerGb}")
    return {"on": terms["on"], "usdPerGb": terms["usdPerGb"]}


def check_edit(body: dict) -> dict:
    """The edited clip that an edit job renders. A job of any other kind is refused: run as a new video it would be made,
    and paid for, as one."""
    edit = body.get("edit")
    if body.get("kind") != "edit" or not isinstance(edit, dict):
        raise ValueError("kind is edit, with its edit")
    user, job = body["userId"], body["jobId"]
    prefix = edit.get("sourcePrefix")
    found = re.fullmatch(f"u/{re.escape(user)}/j/([A-Za-z0-9_-]{{1,100}})/", prefix) if isinstance(prefix, str) else None
    if not found or found[1] == job:
        raise ValueError("sourcePrefix is not an earlier job of this user's")
    clip = edit.get("clip")
    if not (type(clip) is int and 1 <= clip <= MOST_CLIPS):
        raise ValueError("clip is from 1 to 60")
    if edit.get("clipKey") != f"u/{user}/j/{job}/edit.json":
        raise ValueError("clipKey is not this job's edit.json")
    if body.get("maxSeconds") is None:
        raise ValueError("maxSeconds is a number of seconds")
    checked = {"sourcePrefix": prefix, "clip": clip, "clipKey": edit["clipKey"]}
    assets = edit.get("assets")
    if assets is not None:
        if not isinstance(assets, dict) or len(assets) > MOST_ASSETS or not all(own_asset(user, *item) for item in assets.items()):
            raise ValueError("a picture or video of the edit is not this user's")
        if assets:
            checked["assets"] = dict(assets)
    return checked


#: The most pictures and videos an edit brings.
MOST_ASSETS = 40


def own_asset(user: str, asset, key) -> bool:
    """Whether `key` is where this user's file for the edit's `asset` is: their b-roll or their brand logo. A key of ours,
    never an address; the engine holds it to the same."""
    if not isinstance(asset, str) or not isinstance(key, str) or not re.fullmatch(r"[A-Za-z0-9_-]{1,64}", asset):
        return False
    if asset == "brand_logo":
        return re.fullmatch(f"u/{re.escape(user)}/brand/logo-[0-9a-fA-F]{{8,64}}\\.(png|jpg|webp)", key) is not None
    return asset.startswith("broll_") and key == f"u/{user}/broll/{asset}.mp4"


def check_ai(body: dict) -> dict:
    """What an AI edit job is asked."""
    ai = body.get("ai")
    instruction = ai.get("instruction") if isinstance(ai, dict) else None
    if not isinstance(instruction, str) or not 1 <= len(instruction) <= 500 or body.get("edit") is not None:
        raise ValueError("an ai_edit job has ai.instruction, of 1 to 500 characters")
    # Motion graphics are suggested only where the API says they are switched on.
    return {"instruction": instruction, **({"motion": True} if ai.get("motion") is True else {})}


@functools.cache
def limits() -> dict:
    """The numbers the API and the engine read too (`crates/engine/limits.json`). In a container the file lies beside this
    module (`app.py` puts it there)."""
    here = Path(__file__).resolve().parent
    found = here / "limits.json"
    if not found.exists():
        found = here.parents[1] / "crates/engine/limits.json"
    return json.loads(found.read_text())


def longest_recording() -> float:
    """The longest recording that is taken, in seconds."""
    return limits()["mostRecordingSeconds"] + limits()["recordingSpareSeconds"]


def check_takes(body: dict, source: dict) -> None:
    """The files a recording is joined from: several, each once, each this user's, and only for `edit_full`."""
    takes = source.get("takes")
    if takes is None:
        return
    mine = f"u/{body['userId']}/uploads/"
    good = lambda key: isinstance(key, str) and key.startswith(mine) and ".." not in key.split("/") and key != source.get("key")
    if source["type"] != "upload" or body.get("kind") != "edit_full" or not isinstance(takes, list) or not 2 <= len(takes) <= limits()["mostTakes"]:
        raise ValueError("takes are the files of one edit_full job")
    if not all(good(key) for key in takes) or len(set(takes)) != len(takes):
        raise ValueError("a file to join is not this user's, or is there twice")


def check_auto_edit(body: dict) -> dict:
    """The fields of a job that makes a whole recording tight ("AI edit my video")."""
    if body["source"]["type"] != "upload" or body.get("edit") is not None or body.get("ai") is not None:
        raise ValueError("an edit_full job is of an upload, with no edit and no ai")
    if (body.get("maxSeconds") or 0) > longest_recording():
        raise ValueError("maxSeconds is more than the longest recording")
    # `docFaces`: the API that asks reads where the faces are from the document (an older one refuses them).
    job = {"kind": "edit_full", **({"docFaces": True} if body.get("docFaces") is True else {})}
    asked = body.get("autoEdit")
    if asked is None:
        return job
    allowed = {"strength": ("light", "normal", "strong"), "format": ("9:16", "16:9"), "style": ("clean",)}
    # Whether motion graphics and b-roll are added, true or false; the API asks for them only where they are switched on.
    good = lambda name, value: isinstance(value, bool) if name in ("motion", "broll") else name in allowed and value in allowed[name]
    if not isinstance(asked, dict) or not all(good(name, value) for name, value in asked.items()):
        raise ValueError("autoEdit is strength (light, normal or strong), format (9:16 or 16:9), motion and broll (true or false) and style (clean)")
    return {**job, "autoEdit": dict(asked)}


def check_faceless(body: dict) -> dict:
    """The fields of a job that makes a video from an idea, or writes its script. The engine checks them again."""
    kind, spec = body.get("kind"), body.get("faceless")
    if kind not in FACELESS_KINDS or (body.get("source") or {}).get("type") != "faceless":
        raise ValueError("a faceless_script or faceless job has the source faceless")
    if any(body.get(name) is not None for name in ("edit", "ai", "autoEdit")):
        raise ValueError(f"a {kind} job has no edit or instruction")
    wanted = "idea" if kind == "faceless_script" else "scriptKey"
    counts = ("seconds", "maxLines", "maxWords", "maxChars")
    if not isinstance(spec, dict) or set(spec) != {"language", wanted, *counts} or spec["language"] not in ("en", "hi", "hinglish"):
        raise ValueError(f"faceless is language, seconds, maxLines, maxWords, maxChars and {wanted}")
    if not all(type(spec[name]) is int and 1 <= spec[name] <= 3000 for name in counts) or not 3 <= spec["maxLines"] <= 15:
        raise ValueError("the limits of the script are not ones a video has")
    if kind == "faceless_script":
        if not isinstance(spec["idea"], str) or not 3 <= len(spec["idea"]) <= 300:
            raise ValueError("idea is 3 to 300 characters")
    elif spec["scriptKey"] != f"u/{body['userId']}/j/{body['jobId']}/script.json":
        raise ValueError("scriptKey is not this job's script.json")
    most, seconds = number(body.get("maxUsd"), 1e-6, MOST_MAX_USD), number(body.get("maxSeconds"), 1, 120)
    if most is None or seconds is None:
        raise ValueError("maxUsd and maxSeconds say what the video may cost and how long it may run")
    return {"kind": kind, "faceless": dict(spec), "maxUsd": most}


def check_start(body, need_max: bool = True) -> tuple:
    """(job, callbackUrl) from `start_job`'s body; raises ValueError when something is missing. The engine checks the
    ids, the keys and the link again in every step. `need_max`: the API always says what was paid for; a run by hand may
    leave it out, and then only the 4 hour limit holds."""
    if not isinstance(body, dict):
        raise ValueError("a JSON object is expected")
    for name in ("jobId", "userId", "r2Prefix", "callbackUrl"):
        if not isinstance(body.get(name), str) or not body[name]:
            raise ValueError(f"{name} is missing")
    source = body.get("source")
    faceless = body.get("kind") in FACELESS_KINDS
    if not isinstance(source, dict) or source.get("type") not in (("faceless",) if faceless else ("youtube", "upload")):
        raise ValueError("source is youtube or upload")
    options = check_options(body.get("options"))
    # Ids as the API makes them, and nothing of anyone else's. Every step checks this again.
    if not all(is_id(body[name]) for name in ("jobId", "userId")):
        raise ValueError("jobId and userId are letters, digits, - and _")
    if body["r2Prefix"].rstrip("/") != f"u/{body['userId']}/j/{body['jobId']}":
        raise ValueError("r2Prefix is not this user's job")
    if source["type"] == "upload":
        key = source.get("key")
        if not isinstance(key, str) or not key.startswith(f"u/{body['userId']}/uploads/") or ".." in key.split("/"):
            raise ValueError("the upload is not this user's")
    elif source["type"] == "youtube" and not isinstance(source.get("url"), str):
        raise ValueError("a link is missing")
    check_takes(body, source)
    load = body.get("takesLoad")
    if load is not None and (source.get("takes") is None or number(load, 0, 1e9) is None):
        raise ValueError("takesLoad is a number, of a job that joins files")
    most = body.get("maxSeconds")
    if (need_max or most is not None) and not number(most, 1e-9, 1e9):
        raise ValueError("maxSeconds is a number of seconds")
    job = {name: body.get(name) for name in JOB_FIELDS}
    # Kept with the job up to the runner, which takes it out before a step reads the job.
    if body.get("proxy") is not None:
        job["proxy"] = check_proxy(body["proxy"])
    job["source"] = {name: source[name] for name in ("type", "url", "key", "name", "takes") if source.get(name) is not None}
    job["options"] = options
    if load is not None:
        job["takesLoad"] = load
    if faceless:
        job["source"] = {"type": "faceless"}
        job.update(check_faceless(body))
    elif body.get("kind") == "ai_edit":
        job.update(ai=check_ai(body), kind="ai_edit")
    elif body.get("kind") == "edit_full":
        job.update(check_auto_edit(body))
    elif body.get("kind") in ("broll", "hooks"):
        if body.get("edit") is not None or body.get("ai") is not None:
            raise ValueError(f"a {body['kind']} job has no edit or instruction")
        job["kind"] = body["kind"]
    elif any(body.get(name) is not None for name in ("kind", "edit", "ai")):
        job.update(edit=check_edit(body), kind="edit")
    return job, body["callbackUrl"]


def handle_start(
    authorization: str, raw: bytes, token: str, start: Callable[[dict, str], object], hosts: str = "", local: bool = False, faceless: bool = True
) -> tuple:
    """What `start_job` answers: (status, body). `start(job, callbackUrl)` begins the job and returns at once. `faceless`:
    whether this deployment has the functions of a video from an idea."""
    early = refused(authorization, raw, token)
    if early:
        return early
    try:
        job, callback = check_start(parsed(raw))
        if not callback_allowed(callback, hosts, local):
            raise ValueError("callbackUrl is not an address events may be sent to")
        if not faceless and job.get("kind") in FACELESS_KINDS:
            raise ValueError("videos from an idea are not deployed here (CLIPKIT_FACELESS)")
    except ValueError as error:
        return 400, {"code": "bad_input", "message": str(error)}
    start(job, callback)
    return 202, {"jobId": job["jobId"]}
