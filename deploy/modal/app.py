"""Clipkit's engine on Modal: one function for each step, `run_job` that puts a job through them, and the `start_job`
and `probe` web endpoints the API calls. All the thinking is in `orchestrator.py` and `runner.py`; this only says where each runs.

    modal deploy deploy/modal/app.py
    CLIPKIT_FACELESS=1 modal deploy deploy/modal/app.py      # with videos from a typed idea

See `deploy/modal/README.md` for the secrets it needs. Read first: docs/integrations/modal.md.
"""

# No `from __future__ import annotations` here: FastAPI must see `Request` itself, not its name.
import asyncio
import ctypes
import logging
import os
import queue
import resource
import sys
import threading
import time
from pathlib import Path

import modal

sys.path.insert(0, str(Path(__file__).resolve().parent))

import events  # noqa: E402
import orchestrator  # noqa: E402
import runner  # noqa: E402
import sizes  # noqa: E402
import veena  # noqa: E402

# The stand-ins are for tests: a deployed engine with one would answer a real video with made-up words or picks.
_stand_ins = sorted(name for name, value in os.environ.items() if name.startswith("CLIPKIT_FAKE_") and value)
if _stand_ins:
    raise RuntimeError(f"{', '.join(_stand_ins)} is set. Take it out of the Modal secrets, the image and your shell.")

app = modal.App("clipkit-engine")
log = logging.getLogger("clipkit.app")

#: The modules of this folder, which every container imports.
SOURCE = ("events", "orchestrator", "runner", "sizes", "veena")


def _engine_image() -> modal.Image:
    """clipkit-step, ffmpeg, yt-dlp, Node and the caption program. `CLIPKIT_ENGINE_IMAGE` names one already built and
    pushed to a registry; otherwise it is built from `Dockerfile` with the repository as its context."""
    built = os.environ.get("CLIPKIT_ENGINE_IMAGE")
    if built:
        return modal.Image.from_registry(built)
    here = Path(__file__).resolve().parent
    # Inside a container the repository is not there, and the image is already chosen.
    if not modal.is_local():
        return modal.Image.debian_slim()
    return modal.Image.from_dockerfile(here / "Dockerfile", context_dir=here.parents[1])


HERE = Path(__file__).resolve().parent
#: What was chosen at deploy time. It goes into the images: every container reads this module again, and must find the
#: same functions with the same secrets, or Modal does not start it.
CHOSEN = {name: os.environ[name] for name in ("CLIPKIT_FACELESS", "CLIPKIT_PROXY_SECRET", "CLIPKIT_MODAL_PLAN", "CLIPKIT_MAX_CONTAINERS") if os.environ.get(name)}


def _chosen(image: modal.Image) -> modal.Image:
    return image.env(CHOSEN) if CHOSEN else image


def _with_limits(image: modal.Image) -> modal.Image:
    """With the limits the API and the engine read too, beside the modules, where `orchestrator.py` looks for them."""
    # Inside a container the repository is not there, and the image is already built.
    return image.add_local_file(HERE.parents[1] / "crates/engine/limits.json", "/root/limits.json") if modal.is_local() else image


#: The engine's image has FastAPI too (`probe` is a web endpoint that runs `clipkit-step grant`): nothing is installed on
#: top of it, which its user could not do.
engine_image = _with_limits(_chosen(_engine_image()).add_local_python_source(*SOURCE))
#: `start_job`'s: Python by digest, and every package by hash (`requirements-web.txt`).
PYTHON = "python:3.12-slim-trixie@sha256:df5f432ededef71dda688441d1e57f631b2427541ac6cce5cf65da41745d3f76"
small_image = _with_limits(_chosen(modal.Image.from_registry(PYTHON).pip_install_from_requirements(str(HERE / "requirements-web.txt"), extra_options="--require-hashes")).add_local_python_source(*SOURCE))
#: The API gives up after 25 s: what is left of it once a container has started.
PROBE_WAIT = 22

# No step leaves a core file behind: it would hold a stranger's video, or a key.
resource.setrlimit(resource.RLIMIT_CORE, (0, resource.getrlimit(resource.RLIMIT_CORE)[1]))
# Nothing of the same user reads this process or the secrets in its environment (PR_SET_DUMPABLE off).
if sys.platform == "linux":
    ctypes.CDLL(None).prctl(4, 0, 0, 0, 0)

starts, probes = orchestrator.Limit(*sizes.STARTS), orchestrator.Limit(*sizes.PROBES)


def _secrets(name: str) -> list:
    """The secrets `sizes.SECRETS` lists for a function, and a proxy for what asks a video site, when one is named at
    deploy time."""
    names = list(sizes.SECRETS[name])
    if (name.startswith(("fetch", "render")) or name == "probe_video") and os.environ.get("CLIPKIT_PROXY_SECRET"):
        names.append(os.environ["CLIPKIT_PROXY_SECRET"])
    return [modal.Secret.from_name(secret) for secret in names]


def _on(name: str) -> dict:
    size = sizes.SIZES[name]
    return dict(
        image=engine_image,
        secrets=_secrets(name),
        cpu=size.cpu,
        memory=(size.memory, size.limit),
        timeout=size.timeout,
        max_containers=size.containers,
        # A step gets no other Modal function, dictionary or secret, whatever takes it over. (The network stays on: each
        # reads and writes its files at their signed addresses, and Modal can only switch all of it off.)
        restrict_modal_access=True,
        single_use_containers=name.split("_")[0] in sizes.SINGLE_USE,
    )


def _run(function: str, step: str, payload: dict, stop=None, told=None) -> dict:
    size = sizes.SIZES[function]
    return runner.run_step(
        step,
        payload,
        memory_limit_mb=size.limit,
        # A little under Modal's own, so that we are the ones to say it took too long.
        timeout=size.timeout - 30,
        # ffmpeg would count the cores of the whole host.
        env={"CLIPKIT_FFMPEG_THREADS": str(max(2, round(size.cpu * 1.5)))},
        stop=stop,
        told=told,
    )


def _stream(function: str, step: str, payload: dict):
    """`_run` for a step that tells of its clips as it goes. Yields this call's id (what cancels it), then
    ``{"told": clip}`` for each clip as it is told, then ``{"result": ...}``."""
    came, stop = queue.Queue(), threading.Event()

    def run():
        try:
            came.put({"result": _run(function, step, payload, stop, lambda clip: came.put({"told": clip}))})
        except BaseException as error:  # noqa: BLE001 - raised below
            came.put(error)

    thread = threading.Thread(target=run, daemon=True)
    thread.start()
    try:
        yield {"call": modal.current_function_call_id()}
        while True:
            item = came.get()
            if isinstance(item, BaseException):
                raise item
            yield item
            if "result" in item:
                return
    finally:
        # A call that is cancelled leaves no step behind.
        stop.set()
        thread.join(timeout=10)


@app.function(**_on("fetch"))
def fetch(step: str, payload: dict) -> dict:
    return _run("fetch", step, payload)


@app.function(**_on("transcript"))
def transcript(step: str, payload: dict) -> dict:
    return _run("transcript", step, payload)


@app.function(**_on("pick"))
def pick(step: str, payload: dict):
    yield from _stream("pick", step, payload)


@app.function(**_on("render"))
def render(step: str, payload: dict) -> dict:
    return _run("render", step, payload)


@app.function(**_on("finish"))
def finish(step: str, payload: dict) -> dict:
    return _run("finish", step, payload)


@app.function(**_on("clean"))
def clean(step: str, payload: dict) -> dict:
    return _run("clean", step, payload)


@app.function(**_on("aiedit"))
def aiedit(step: str, payload: dict) -> dict:
    return _run("aiedit", step, payload)


@app.function(**_on("broll"))
def broll(step: str, payload: dict) -> dict:
    return _run("broll", step, payload)


@app.function(**_on("hooks"))
def hooks(step: str, payload: dict) -> dict:
    return _run("hooks", step, payload)


@app.function(**_on("fetch_big"))
def fetch_big(step: str, payload: dict) -> dict:
    return _run("fetch_big", step, payload)


@app.function(**_on("transcript_big"))
def transcript_big(step: str, payload: dict) -> dict:
    return _run("transcript_big", step, payload)


@app.function(**_on("pick_big"))
def pick_big(step: str, payload: dict):
    yield from _stream("pick_big", step, payload)


@app.function(**_on("render_big"))
def render_big(step: str, payload: dict) -> dict:
    return _run("render_big", step, payload)


@app.function(**_on("segment"))
def segment(step: str, payload: dict) -> dict:
    return _run("segment", step, payload)


@app.function(**_on("probe_video"))
def probe_video(step: str, payload: dict) -> dict:
    return _run("probe_video", step, payload)


class ModalBackend:
    """Runs the steps on the functions above."""

    def __init__(self, functions: dict):
        self.functions = functions

    @staticmethod
    def lost(error: BaseException, function: str, began: float) -> dict:
        """A step Modal itself gave up on: a timeout or a container that kept crashing. Its machine is still paid for:
        the time waited, no longer than the function may run."""
        waited = min(time.monotonic() - began, sizes.SIZES[function].timeout)
        return runner.failed("crashed", f"The machine running this step stopped ({type(error).__name__}).", waited)

    def grant(self, step: str, payload: dict) -> dict:
        """Made here, in the orchestrator, which holds the bucket's keys and opens no one's video."""
        result = runner.run_step("grant", {**payload, "for": step})
        if not result["ok"]:
            raise RuntimeError(f"no grant for {step}: {result['error']['message']}")
        return result["output"]["grant"]

    def trusted(self, step: str, payload: dict) -> dict:
        """Here, in the orchestrator: it moves files between the bucket's folders and opens no media."""
        return runner.run_step(step, payload, timeout=600)

    def run(self, function: str, step: str, payload: dict) -> dict:
        began = time.monotonic()
        try:
            return self.functions[function].remote(step, payload)
        except Exception as error:  # noqa: BLE001 - whatever it was, the orchestrator decides what is next
            return self.lost(error, function, began)

    def running(self) -> orchestrator.Running:
        """Steps side by side. Each render is a call of its own (not `.map`), so that the ones not finished can be
        cancelled when the job is; how many run at once is its function's `max_containers`."""

        def begin(function: str, step: str, payload: dict, told):
            if step == "pick":
                return self.streamed(function, step, payload, told)
            began = time.monotonic()
            call = self.functions[function].spawn(step, payload)

            def wait():
                try:
                    return call.get()
                except Exception as error:  # noqa: BLE001 - as in `run`
                    return self.lost(error, function, began)

            return wait, call.cancel

        return orchestrator.Running(begin)

    def streamed(self, function: str, step: str, payload: dict, told):
        """(wait, stop) for a generator function (`_stream`), which cannot be spawned: it is read as it goes, and
        cancelled by the id it says first. That is when it has a machine: a call stopped while it still waits for one is
        waited for, and cancelled then, so that none is left to run with nobody to count what it pays for."""
        began, stopped, call = time.monotonic(), threading.Event(), []
        #: Cancelled after it said its id late, or ended: there is nothing left to wait for.
        over = threading.Event()

        def cancel():
            if call:
                modal.FunctionCall.from_id(call[0]).cancel()

        def wait():
            try:
                for item in self.functions[function].remote_gen(step, payload):
                    if "told" in item:
                        told(item["told"])
                    elif "result" in item:
                        return item["result"]
                    elif item.get("call"):
                        call.append(item["call"])
                        # Stopped before it had said which call it is.
                        if stopped.is_set():
                            cancel()
                            over.set()
                raise RuntimeError("the step ended with no result")
            except Exception as error:  # noqa: BLE001 - as in `run`
                return self.lost(error, function, began)
            finally:
                over.set()

        def stop():
            stopped.set()
            if call:
                return cancel()
            # No longer than the function may run. Only this job's thread waits.
            return lambda: over.wait(sizes.SIZES[function].timeout)

        return wait, stop


STEP_FUNCTIONS = {
    "fetch": fetch,
    "transcript": transcript,
    "pick": pick,
    "render": render,
    "finish": finish,
    "clean": clean,
    "aiedit": aiedit,
    "broll": broll,
    "hooks": hooks,
    "fetch_big": fetch_big,
    "transcript_big": transcript_big,
    "pick_big": pick_big,
    "render_big": render_big,
    "segment": segment,
    "probe_video": probe_video,
}

# A video from a typed idea (`docs/phase3-faceless.md`): only where it was asked for (`sizes.FACELESS`).
if sizes.FACELESS:
    #: The machine that speaks: the same Python, torch and the model's weights (`requirements-voice.txt`, `veena.py`).
    voice_image = _chosen(
        modal.Image.from_registry(PYTHON)
        .pip_install_from_requirements(str(HERE / "requirements-voice.txt"), extra_options="--require-hashes")
        .env({"HF_HOME": "/models"})
        .run_commands(veena.download())
        .env({"HF_HUB_OFFLINE": "1"})
    ).add_local_python_source(*SOURCE)

    @app.function(**_on("script"))
    def script(step: str, payload: dict) -> dict:
        return _run("script", step, payload)

    @app.function(**_on("say"))
    def say(step: str, payload: dict) -> dict:
        return _run("say", step, payload)

    # The voice, which is no `clipkit-step`: our own model, loaded once in a container and kept for the next job's lines.
    # It has no secret, and its files come by signed address.
    @app.function(**{**_on("speak"), "image": voice_image}, gpu=sizes.SIZES["speak"].gpu, scaledown_window=20)
    def speak(step: str, payload: dict) -> dict:
        return veena.speak(payload, veena.loaded)

    @app.function(**_on("voice"))
    def voice(step: str, payload: dict) -> dict:
        return _run("voice", step, payload)

    @app.function(**_on("pictures"))
    def pictures(step: str, payload: dict) -> dict:
        return _run("pictures", step, payload)

    STEP_FUNCTIONS.update(script=script, say=say, speak=speak, voice=voice, pictures=pictures)


# The engine's image for `clipkit-step grant`; no video is ever opened here.
@app.function(image=engine_image, secrets=_secrets("run_job"), cpu=0.25, memory=512, timeout=sizes.ORCHESTRATOR_TIMEOUT, max_containers=sizes.ORCHESTRATOR_CONTAINERS)
@modal.concurrent(max_inputs=sizes.ORCHESTRATOR_JOBS_PER_CONTAINER)
def run_job(job: dict, callback_url: str) -> dict:
    secret = os.environ["CLIPKIT_CALLBACK_SECRET"]
    return orchestrator.run_job(job, ModalBackend(STEP_FUNCTIONS), lambda event: events.post(callback_url, secret, event))


async def _body(request) -> bytes:
    """The request's body, no further than one byte past the most taken."""
    raw = bytearray()
    async for chunk in request.stream():
        raw += chunk
        if len(raw) > orchestrator.MOST_BODY:
            break
    return bytes(raw)


@app.function(image=small_image, secrets=_secrets("start_job"), cpu=0.125, memory=256, max_containers=sizes.WEB_CONTAINERS)
@modal.concurrent(max_inputs=100)
@modal.asgi_app()
def start_job():
    from fastapi import FastAPI, Request
    from fastapi.responses import JSONResponse

    web = FastAPI(docs_url=None, redoc_url=None, openapi_url=None)

    @web.post("/")
    async def start(request: Request):
        # The token first: nobody without it gets a body read, or a turn counted.
        authorization = request.headers.get("authorization", "")
        if not orchestrator.authorized(authorization, os.environ["MODAL_START_TOKEN"]):
            return JSONResponse(orchestrator.UNAUTHORIZED[1], status_code=401)
        if not starts.take():
            return JSONResponse(orchestrator.TOO_BUSY[1], status_code=429)
        raw = await _body(request)
        jobs = []
        status, body = orchestrator.handle_start(
            authorization,
            raw,
            os.environ["MODAL_START_TOKEN"],
            lambda job, callback: jobs.append((job, callback)),
            hosts=os.environ.get("CLIPKIT_CALLBACK_HOSTS", ""),
            faceless=sizes.FACELESS,
        )
        for job, callback in jobs:
            # The API asks again when it got no answer: one job is started once.
            started = modal.Dict.from_name("clipkit-started-jobs", create_if_missing=True)
            if not await started.put.aio(job["jobId"], time.time(), skip_if_exists=True):
                continue
            try:
                await run_job.spawn.aio(job, callback)
            except Exception:
                await started.pop.aio(job["jobId"])
                raise
        return JSONResponse(body, status_code=status)

    return web


# Kept a few minutes after a call: the next person who pastes a link does not wait for it to start.
@app.function(image=engine_image, secrets=_secrets("probe"), cpu=0.25, memory=512, timeout=60, max_containers=sizes.WEB_CONTAINERS, scaledown_window=300)
@modal.concurrent(max_inputs=50)
@modal.asgi_app()
def probe():
    from fastapi import FastAPI, Request
    from fastapi.responses import JSONResponse

    web = FastAPI(docs_url=None, redoc_url=None, openapi_url=None)

    @web.post("/")
    async def look(request: Request):
        authorization = request.headers.get("authorization", "")
        if not orchestrator.authorized(authorization, os.environ["MODAL_START_TOKEN"]):
            return JSONResponse(orchestrator.UNAUTHORIZED[1], status_code=401)
        if not probes.take():
            return JSONResponse(orchestrator.TOO_BUSY[1], status_code=429)
        status, value = orchestrator.check_probe(authorization, await _body(request), os.environ["MODAL_START_TOKEN"])
        if not status:
            looking = asyncio.to_thread(orchestrator.probe_video, value, ModalBackend(STEP_FUNCTIONS))
            try:
                status, value = orchestrator.probe_answer(value, await asyncio.wait_for(looking, PROBE_WAIT))
            except asyncio.TimeoutError:
                status, value = 503, {"code": "service_down"}
        return JSONResponse(value, status_code=status)

    return web
