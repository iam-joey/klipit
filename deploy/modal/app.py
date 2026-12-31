"""Clipkit's engine on Modal: one function for each step, `run_job` that puts a job through them, and the `start_job`
and `probe` web endpoints the API calls. All the thinking is in `orchestrator.py` and `runner.py`; this only says where each runs.

    modal deploy deploy/modal/app.py

See `deploy/modal/README.md` for the secrets it needs. Read first: docs/integrations/modal.md.
"""

# No `from __future__ import annotations` here: FastAPI must see `Request` itself, not its name.
import asyncio
import ctypes
import logging
import os
import resource
import sys
import time
from concurrent.futures import ThreadPoolExecutor, as_completed
from pathlib import Path

import modal

sys.path.insert(0, str(Path(__file__).resolve().parent))

import events  # noqa: E402
import orchestrator  # noqa: E402
import runner  # noqa: E402
import sizes  # noqa: E402

app = modal.App("clipkit-engine")
log = logging.getLogger("clipkit.app")

#: The modules of this folder, which every container imports.
SOURCE = ("events", "orchestrator", "runner", "sizes")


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
#: The engine's image has FastAPI too (`probe` is a web endpoint that runs `clipkit-step grant`): nothing is installed on
#: top of it, which its user could not do.
engine_image = _engine_image().add_local_python_source(*SOURCE)
#: `start_job`'s: Python by digest, and every package by hash (`requirements-web.txt`).
PYTHON = "python:3.12-slim-trixie@sha256:df5f432ededef71dda688441d1e57f631b2427541ac6cce5cf65da41745d3f76"
small_image = modal.Image.from_registry(PYTHON).pip_install_from_requirements(str(HERE / "requirements-web.txt"), extra_options="--require-hashes").add_local_python_source(*SOURCE)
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


def _run(function: str, step: str, payload: dict) -> dict:
    size = sizes.SIZES[function]
    return runner.run_step(
        step,
        payload,
        memory_limit_mb=size.limit,
        # A little under Modal's own, so that we are the ones to say it took too long.
        timeout=size.timeout - 30,
        # ffmpeg would count the cores of the whole host.
        env={"CLIPKIT_FFMPEG_THREADS": str(max(2, round(size.cpu * 1.5)))},
    )


@app.function(**_on("fetch"))
def fetch(step: str, payload: dict) -> dict:
    return _run("fetch", step, payload)


@app.function(**_on("transcript"))
def transcript(step: str, payload: dict) -> dict:
    return _run("transcript", step, payload)


@app.function(**_on("pick"))
def pick(step: str, payload: dict) -> dict:
    return _run("pick", step, payload)


@app.function(**_on("render"))
def render(step: str, payload: dict) -> dict:
    return _run("render", step, payload)


@app.function(**_on("finish"))
def finish(step: str, payload: dict) -> dict:
    return _run("finish", step, payload)


@app.function(**_on("fetch_big"))
def fetch_big(step: str, payload: dict) -> dict:
    return _run("fetch_big", step, payload)


@app.function(**_on("transcript_big"))
def transcript_big(step: str, payload: dict) -> dict:
    return _run("transcript_big", step, payload)


@app.function(**_on("pick_big"))
def pick_big(step: str, payload: dict) -> dict:
    return _run("pick_big", step, payload)


@app.function(**_on("render_big"))
def render_big(step: str, payload: dict) -> dict:
    return _run("render_big", step, payload)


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

    def fan_out(self, function: str, step: str, payloads: list):
        """Every payload at once; results as they finish, each with the index of its payload. A call of its own for
        each (not `.map`), so that the ones not finished can be cancelled when the job is."""
        began = time.monotonic()
        calls = [self.functions[function].spawn(step, payload) for payload in payloads]
        waiters = ThreadPoolExecutor(max_workers=max(1, len(calls)))
        waiting = {waiters.submit(call.get): index for index, call in enumerate(calls)}
        try:
            for future in as_completed(waiting):
                try:
                    result = future.result()
                except Exception as error:  # noqa: BLE001 - as in `run`
                    result = self.lost(error, function, began)
                yield waiting[future], result
        finally:
            for future, index in waiting.items():
                if not future.done():
                    try:
                        calls[index].cancel()
                    except Exception:  # noqa: BLE001 - it finishes on its own; the others are still to be cancelled
                        log.warning("a render could not be cancelled", exc_info=True)
            waiters.shutdown(wait=False)


STEP_FUNCTIONS = {
    "fetch": fetch,
    "transcript": transcript,
    "pick": pick,
    "render": render,
    "finish": finish,
    "fetch_big": fetch_big,
    "transcript_big": transcript_big,
    "pick_big": pick_big,
    "render_big": render_big,
    "probe_video": probe_video,
}


# The engine's image for `clipkit-step grant`; no video is ever opened here.
@app.function(image=engine_image, secrets=_secrets("run_job"), cpu=0.25, memory=512, timeout=3600, max_containers=sizes.ORCHESTRATOR_CONTAINERS)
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
