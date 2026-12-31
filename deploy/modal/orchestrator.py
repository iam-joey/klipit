"""One job from start to finish: the steps in order, the renders all at once, a bigger machine when one runs out of
memory, and an event for each thing that happens. Modal (`app.py`) and the local runner (`local.py`) both use this; all
they give it is a way to run a step (a backend) and a way to send an event.

A backend has:

* ``run(function, step, payload) -> result`` (see `runner.py`), on the machine `sizes.SIZES[function]`;
* ``grant(step, payload) -> {key: {get?, put?}}``, the addresses that step of this job may use (`clipkit-step grant`),
  made here, where the bucket's keys are, since the steps have none;
* ``fan_out(function, step, payloads) -> generator of (index, result)``, in the order they finish; closing it early
  stops what is still running or waiting.

Event numbers (`seq`) are fixed by what happened, not by when: a job that is started again (a container was preempted)
sends the same numbers, which the API ignores, and clips that finish in another order are not mistaken for each other.
"""

from __future__ import annotations

import hmac
import json
import logging
import re
import time
from typing import Callable, List, Optional

from events import Cancelled, callback_allowed
from sizes import compute_cost

log = logging.getLogger("clipkit.job")

SEQ = {
    ("step_started", "fetch"): 10,
    ("step_done", "fetch"): 11,
    ("step_started", "transcript"): 20,
    ("step_done", "transcript"): 21,
    ("step_started", "pick"): 30,
    ("step_done", "pick"): 31,
    ("step_started", "render"): 40,
    ("step_done", "render"): 5000,
    ("step_started", "finish"): 5010,
    ("step_done", "finish"): 5011,
    ("done", None): 9000,
    ("failed", None): 9999,
}
#: A clip's `clip_ready` is this plus its number.
CLIP_SEQ = 1000

#: Failures that running again will not change: the video, the request or the account is the reason.
FINAL = {
    "age_restricted", "bad_file", "bad_input", "geo_blocked", "key_refused", "no_credit", "no_picks", "no_speech",
    "no_transcript", "not_a_video", "not_found", "not_installed", "out_of_credits", "private", "refused",
    "subscribers_only", "no_space", "too_long_for_credits",
}

#: A source with more pixels than this is rendered on the big machine.
BIG_PICTURE = 1920 * 1080 * 1.5


class StepFailed(Exception):
    def __init__(self, step: str, error: dict, usage=None):
        super().__init__(f"{step}: {error.get('message')}")
        #: `usage`: what the step used before it failed, not told of yet.
        self.step, self.error, self.usage = step, error, usage


def public_error(error: dict) -> dict:
    """What the API is told: the engine's `Problem` shape."""
    return {"code": error.get("code", "unexpected"), "message": error.get("message", "Something went wrong."), "fix": error.get("fix")}


def summed(usage: List[dict]) -> List[dict]:
    """One line for each kind and provider: the API takes at most 100 in an event."""
    lines: dict = {}
    for line in usage:
        key = (line.get("kind"), line.get("provider"))
        total = lines.setdefault(key, {"kind": key[0], "provider": key[1], "units": 0, "costUsd": 0})
        total["units"] = round(total["units"] + (line.get("units") or 0), 6)
        total["costUsd"] = round(total["costUsd"] + (line.get("costUsd") or 0), 6)
    return list(lines.values())


def usage_of(function: str, result: dict) -> List[dict]:
    """What a step used: what it says itself (speech, models) and the machine's time."""
    own = list((result.get("output") or {}).get("usage") or [])
    seconds = result.get("seconds") or 0.0
    own.append({"kind": "compute", "provider": "modal", "units": round(seconds, 2), "costUsd": round(compute_cost(function, seconds), 6)})
    return own


class Job:
    def __init__(self, job: dict, backend, send: Callable[[dict], object]):
        self.job, self.backend, self.send = job, backend, send
        #: Each step's time and result, for the report printed at the end.
        self.timings: dict = {}

    def emit(self, kind: str, step: Optional[str] = None, clip: Optional[dict] = None, usage=None, error=None, seq=None):
        # The API takes an event only with its job's id and the time it was made.
        number = seq if seq is not None else SEQ[(kind, step if kind.startswith("step") else None)]
        event = {"jobId": self.job["jobId"], "ts": int(time.time()), "seq": number, "type": kind}
        for name, value in (("step", step), ("clip", clip), ("usage", None if usage is None else summed(usage)), ("error", error)):
            if value is not None:
                event[name] = value
        self.send(event)

    def payload(self, step: str, **more) -> dict:
        """A step's input: the job, and the files it may use."""
        payload = {"job": self.job, **more}
        payload["grant"] = self.backend.grant(step, payload)
        return payload

    def again(self, function: str, step: str, payload: dict, result: dict):
        """A failed step's second try: a bigger machine after running out of memory, the same one for a passing fault.
        Returns (function, result), or None when trying again is of no use."""
        big = f"{step}_big"
        if result["oom"]:
            if function == big:
                return None
            function = big
        elif result["error"]["code"] in FINAL:
            return None
        log.info("running %s again on %s: %s", step, function, result["error"]["code"])
        return function, self.backend.run(function, step, payload)

    def step(self, step: str, payload: dict, function: Optional[str] = None) -> tuple:
        """Runs one step, with its second try. Returns (result, usage of both tries)."""
        function = function or step
        result = self.backend.run(function, step, payload)
        usage = usage_of(function, result)
        seconds = result["seconds"]
        if not result["ok"]:
            second = self.again(function, step, payload, result)
            if second:
                function, result = second
                usage += usage_of(function, result)
                seconds += result["seconds"]
        self.timings[step] = {"seconds": round(seconds, 2), "detail": (result.get("output") or {}).get("timings")}
        if not result["ok"]:
            raise StepFailed(step, result["error"], usage)
        return result, usage

    def simple(self, step: str) -> dict:
        self.emit("step_started", step)
        result, usage = self.step(step, self.payload(step))
        self.emit("step_done", step, usage=usage)
        return result["output"]

    def render(self, clips: List[dict], function: str) -> tuple:
        """All the clips at once, best first. Each is told of as soon as it is ready; the ones that failed get their
        second try after. Returns (outputs, numbers that failed, usage not told of yet)."""
        payloads = [self.payload("render", clip=clip["n"]) for clip in clips]
        done, failed, unsaid, later = [], [], [], []

        def ready(function, result):
            output = result["output"]
            done.append(output)
            clip = {key: output.get(key) for key in ("n", "title", "seconds", "score", "key", "thumbKey", "post")}
            self.emit("clip_ready", "render", clip=clip, usage=usage_of(function, result), seq=CLIP_SEQ + output["n"])

        per_clip = {}
        stream = self.backend.fan_out(function, "render", payloads)
        try:
            for index, result in stream:
                per_clip[clips[index]["n"]] = (result.get("output") or {}).get("timings")
                if result["ok"]:
                    ready(function, result)
                else:
                    later.append((index, result))
        finally:
            # A job that is cancelled here stops the renders still going and the ones still waiting.
            stream.close()
        for index, result in later:
            unsaid += usage_of(function, result)
            second = self.again(function, "render", payloads[index], result)
            if second and second[1]["ok"]:
                per_clip[clips[index]["n"]] = second[1]["output"].get("timings")
                ready(*second)
                continue
            if second:
                unsaid += usage_of(*second)
                result = second[1]
            log.warning("clip %s could not be made: %s", clips[index]["n"], result["error"]["message"])
            failed.append((clips[index]["n"], result["error"]))
        self.timings["clips"] = per_clip
        return done, failed, unsaid

    def run(self) -> dict:
        """Runs the job. Returns ``{"status": "done"|"failed"|"cancelled", ...}``; never raises for a job's own failure."""
        step = "fetch"
        try:
            fetched = self.simple("fetch")
            step = "transcript"
            # A transcript shared from an earlier job needs no machine of its own.
            if fetched.get("transcriptCached"):
                self.emit("step_started", step)
                self.emit("step_done", step, usage=[])
            else:
                self.simple("transcript")
            step = "pick"
            picked = self.simple("pick")
            clips = picked["clips"]
            step = "render"
            video = fetched.get("video") or {}
            big = (video.get("width") or 0) * (video.get("height") or 0) > BIG_PICTURE
            self.emit("step_started", step)
            done, failed, unsaid = self.render(clips, "render_big" if big else "render")
            if not done:
                error = failed[0][1] if failed else {"code": "no_picks", "message": "There was no clip to make."}
                raise StepFailed(step, error, unsaid)
            self.emit("step_done", step, usage=unsaid)
            step = "finish"
            self.emit("step_started", step)
            result, usage = self.step("finish", self.payload("finish", clips=done, failed=[n for n, _ in failed]))
            self.emit("step_done", step, usage=usage)
            self.emit("done")
            return {"status": "done", "clips": len(done), "failed": [n for n, _ in failed]}
        except Cancelled:
            log.info("the API says this job is over: stopping")
            return {"status": "cancelled"}
        except StepFailed as error:
            return self.fail(error.step, error.error, error.usage)
        except Exception:  # A bug or a lost container: the API is still told, so that it can give the credits back.
            log.exception("the job stopped unexpectedly in %s", step)
            return self.fail(step, {"code": "unexpected", "message": "Something went wrong while making the clips.", "fix": "Try again."})

    def fail(self, step: str, error: dict, usage=None) -> dict:
        try:
            self.emit("failed", step=step, error=public_error(error), usage=usage)
        except Cancelled:
            return {"status": "cancelled"}
        return {"status": "failed", "step": step, "error": public_error(error)}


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


def refused(authorization: str, raw: bytes, token: str) -> Optional[tuple]:
    """What both web endpoints answer before reading anything: the token is looked at first."""
    if not token or not hmac.compare_digest((authorization or "").encode(), f"Bearer {token}".encode()):
        return 401, {"code": "unauthorized", "message": "Bad token."}
    if len(raw) > MOST_BODY:
        return 413, {"code": "bad_input", "message": "The request is too large."}
    return None


#: Why a video cannot be had, as the API words it: a 422. Anything else that goes wrong is ours, a 503.
CANNOT_BE_HAD = frozenset(
    "blocked private subscribers_only age_restricted geo_blocked live_stream not_found not_a_video bad_file no_speech".split()
)
#: What `probe` answers with, of what the step says.
PROBED = ("durationSeconds", "title", "width", "height")


def check_probe(authorization: str, raw: bytes, token: str) -> tuple:
    """(status, body) when the request is refused; (None, source) when the video is to be looked at. The engine checks
    the link and the key again."""
    early = refused(authorization, raw, token)
    if early:
        return early
    try:
        source = json.loads(raw)["source"]
        field = {"youtube": "url", "upload": "key"}[source["type"]]
        if not isinstance(source[field], str) or not source[field]:
            raise ValueError
    except (ValueError, KeyError, TypeError):
        return 400, {"code": "bad_input", "message": "source is a YouTube url or an upload key"}
    return None, {"type": source["type"], field: source[field]}


def probe_video(source: dict, backend) -> dict:
    """Looks at the video, on a machine with no key. Returns the step's result."""
    payload = {"source": source}
    try:
        # A link is read from its site; only an upload is in the store.
        if source["type"] == "upload":
            payload["grant"] = backend.grant("probe", payload)
        return backend.run("probe_video", "probe", payload)
    except Exception:
        log.exception("a video could not be looked at")
        return {"ok": False, "error": {"code": "unexpected", "message": "The video could not be looked at."}}


def probe_answer(result: dict) -> tuple:
    if result["ok"]:
        output = result["output"]
        return 200, {name: output[name] for name in PROBED if output.get(name) is not None}
    code = result["error"]["code"]
    if code in CANNOT_BE_HAD:
        return 422, {"code": code}
    if code == "bad_input":
        return 400, {"code": code, "message": result["error"]["message"]}
    log.warning("probe: %s: %s", code, result["error"]["message"])
    return 503, {"code": "service_down"}


def handle_probe(authorization: str, raw: bytes, token: str, backend) -> tuple:
    """What `probe` answers: (status, body)."""
    status, value = check_probe(authorization, raw, token)
    return (status, value) if status else probe_answer(probe_video(value, backend))


def check_start(body) -> tuple:
    """(job, callbackUrl) from `start_job`'s body; raises ValueError when something is missing. The engine checks the
    ids, the keys and the link again in every step."""
    if not isinstance(body, dict):
        raise ValueError("a JSON object is expected")
    for name in ("jobId", "userId", "r2Prefix", "callbackUrl"):
        if not isinstance(body.get(name), str) or not body[name]:
            raise ValueError(f"{name} is missing")
    source = body.get("source")
    if not isinstance(source, dict) or source.get("type") not in ("youtube", "upload"):
        raise ValueError("source is youtube or upload")
    if body.get("options") is not None and not isinstance(body["options"], dict):
        raise ValueError("options is an object")
    # Ids as the API makes them, and nothing of anyone else's. Every step checks this again.
    if not all(re.fullmatch(r"[A-Za-z0-9_-]{1,100}", body[name]) for name in ("jobId", "userId")):
        raise ValueError("jobId and userId are letters, digits, - and _")
    if body["r2Prefix"].rstrip("/") != f"u/{body['userId']}/j/{body['jobId']}":
        raise ValueError("r2Prefix is not this user's job")
    if source["type"] == "upload":
        key = source.get("key")
        if not isinstance(key, str) or not key.startswith(f"u/{body['userId']}/uploads/") or ".." in key.split("/"):
            raise ValueError("the upload is not this user's")
    most = body.get("maxSeconds")
    if most is not None and (isinstance(most, bool) or not isinstance(most, (int, float)) or not most > 0):
        raise ValueError("maxSeconds is a number of seconds")
    job = {name: body.get(name) for name in JOB_FIELDS}
    job["options"] = job["options"] or {}
    return job, body["callbackUrl"]


def handle_start(authorization: str, raw: bytes, token: str, start: Callable[[dict, str], object], hosts: str = "", local: bool = False) -> tuple:
    """What `start_job` answers: (status, body). `start(job, callbackUrl)` begins the job and returns at once."""
    early = refused(authorization, raw, token)
    if early:
        return early
    try:
        job, callback = check_start(json.loads(raw))
        if not callback_allowed(callback, hosts, local):
            raise ValueError("callbackUrl is not an address events may be sent to")
    except ValueError as error:
        return 400, {"code": "bad_input", "message": str(error)}
    start(job, callback)
    return 202, {"jobId": job["jobId"]}
