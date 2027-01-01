"""The machine each step runs on, and the cap on how many run at once. Plain data, so that it can be tested without Modal."""

from __future__ import annotations

import os
from dataclasses import dataclass, replace


@dataclass(frozen=True)
class Size:
    cpu: float
    #: Memory asked for, MiB.
    memory: int
    #: The hard limit, MiB: Modal kills a container over it.
    limit: int
    timeout: int
    #: The most containers of this function at once.
    containers: int
    #: The GPU it has, as Modal names it; none for most.
    gpu: str = ""


#: One entry for each Modal function that runs a step. `*_big` is where a step goes when it ran out of memory (and where
#: a 4K source is rendered). `containers` is what the Team plan gets; the Starter plan's are in `STARTER`, below.
SIZES = {
    "fetch": Size(cpu=1, memory=1024, limit=4096, timeout=1200, containers=30),
    "transcript": Size(cpu=1, memory=1024, limit=3072, timeout=900, containers=20),
    "pick": Size(cpu=0.5, memory=1024, limit=3072, timeout=900, containers=30),
    # As many as the global cap leaves (set below).
    "render": Size(cpu=2, memory=3072, limit=6144, timeout=900, containers=0),
    "finish": Size(cpu=0.25, memory=512, limit=1024, timeout=300, containers=10),
    # A whole recording made tight ("AI edit my video"): words only, and up to two questions to the model.
    "clean": Size(cpu=0.25, memory=512, limit=1024, timeout=600, containers=20),
    # One change of an edit document by the model: it waits for the answer and opens no media.
    "aiedit": Size(cpu=0.25, memory=512, limit=1024, timeout=300, containers=10),
    # Stock footage for an edit: the model's choice of moments, and up to eight downloads of 80 MB.
    "broll": Size(cpu=0.5, memory=1024, limit=2048, timeout=600, containers=5),
    # Opening lines, titles and thumbnail words for an edit: one model call, no media.
    "hooks": Size(cpu=0.25, memory=512, limit=1024, timeout=300, containers=5),
    # A video from an idea: its script, what its voice reads, the voice on a GPU, the lines put together, and the
    # pictures (asked of fal.ai, and waited for).
    "script": Size(cpu=0.25, memory=512, limit=1024, timeout=300, containers=5),
    "say": Size(cpu=0.25, memory=512, limit=1024, timeout=300, containers=5),
    "speak": Size(cpu=2, memory=8192, limit=16384, timeout=330, containers=3, gpu="L4"),
    "voice": Size(cpu=1, memory=1024, limit=2048, timeout=600, containers=5),
    "pictures": Size(cpu=0.25, memory=512, limit=1024, timeout=900, containers=5),
    # Before a job: somebody is waiting for the price. The step is stopped 30 s under the timeout, so after 18 s.
    "probe_video": Size(cpu=0.5, memory=512, limit=2048, timeout=48, containers=30),
    "fetch_big": Size(cpu=2, memory=4096, limit=12288, timeout=2400, containers=2),
    "transcript_big": Size(cpu=2, memory=4096, limit=12288, timeout=1800, containers=2),
    "pick_big": Size(cpu=2, memory=4096, limit=8192, timeout=1800, containers=2),
    "render_big": Size(cpu=4, memory=8192, limit=16384, timeout=1800, containers=20),
    # One piece of the picture of "Edit my video", which is rendered in pieces side by side: up to ten for one recording,
    # a minute or two each (docs/integration-notes.md, "Load").
    "segment": Size(cpu=4, memory=4096, limit=12288, timeout=1200, containers=120),
}

#: The orchestrator and the web endpoint only wait, so each container takes many jobs at once.
# Together as many jobs as the API runs at once (`MAX_RUNNING_GLOBAL`, 200): one more would not be started.
ORCHESTRATOR_CONTAINERS = 4
ORCHESTRATOR_JOBS_PER_CONTAINER = 50
#: How long `run_job` may run, its waits for free containers included. One that is killed tells the API nothing.
ORCHESTRATOR_TIMEOUT = 4 * 3600
#: The web endpoints, `start_job` and `probe`, and the containers of each.
WEB_FUNCTIONS = 2
WEB_CONTAINERS = 1

#: A video from a typed idea (`docs/phase3-faceless.md`) is deployed only when asked for, with `CLIPKIT_FACELESS=1`: without
#: it none of these functions exists, and neither their secret (`clipkit-fal`) nor the voice's image is asked for.
FACELESS = os.environ.get("CLIPKIT_FACELESS") == "1"
#: Its functions. Their containers are a budget of their own, on top of the cap below: the renders give up none.
FACELESS_FUNCTIONS = ("script", "say", "speak", "voice", "pictures")

#: What the workspace's Modal plan allows at once (https://modal.com/pricing): 250 containers on Starter, 10,000 on Team.
PLAN_LIMITS = {"starter": 250, "team": 10_000}
#: The cap of the whole app on each plan. Starter's is its limit. Team's is ours, to bound what a rush can spend: it is what
#: 100 people at once used (docs/integration-notes.md, "Load").
PLAN_CAPS = {"starter": 250, "team": 500}
#: Which plan the workspace is on, said at deploy time with `CLIPKIT_MODAL_PLAN`. Starter when not said: its numbers work
#: on both.
PLAN = os.environ.get("CLIPKIT_MODAL_PLAN") or "starter"
if PLAN not in PLAN_LIMITS:
    raise ValueError("CLIPKIT_MODAL_PLAN is starter or team")
#: The containers of each function that has fewer on the Starter plan.
STARTER = {
    "fetch": 20, "transcript": 15, "pick": 20, "clean": 10, "finish": 5, "aiedit": 5, "broll": 3, "hooks": 3, "probe_video": 15,
    "render_big": 5, "segment": 70, "fetch_big": 1, "transcript_big": 1, "pick_big": 1,
}
if PLAN == "starter":
    SIZES.update({name: replace(SIZES[name], containers=most) for name, most in STARTER.items()})

#: The most containers over the rest of the app: the sum of every other function's cap, and the renders of clips get what
#: is left of this. `CLIPKIT_MAX_CONTAINERS` sets it at deploy time, up to the plan's limit.
GLOBAL_MAX_CONTAINERS = int(os.environ.get("CLIPKIT_MAX_CONTAINERS") or PLAN_CAPS[PLAN])
if GLOBAL_MAX_CONTAINERS > PLAN_LIMITS[PLAN]:
    raise ValueError(f"CLIPKIT_MAX_CONTAINERS is more than the {PLAN} plan's {PLAN_LIMITS[PLAN]}")

_faceless = sum(SIZES[name].containers for name in FACELESS_FUNCTIONS)
_others = sum(size.containers for size in SIZES.values()) - _faceless + ORCHESTRATOR_CONTAINERS + WEB_FUNCTIONS * WEB_CONTAINERS
if GLOBAL_MAX_CONTAINERS <= _others:
    raise ValueError(f"CLIPKIT_MAX_CONTAINERS must be more than {_others}: that many are not renders")
SIZES["render"] = replace(SIZES["render"], containers=GLOBAL_MAX_CONTAINERS - _others)

#: Which Modal secrets each function is given, and no other. A function that opens a stranger's file (`fetch`, `render`)
#: has none: the files it may reach come to it as signed addresses (`clipkit-step grant`).
SECRETS = {
    "fetch": (),
    "transcript": ("clipkit-ai",),
    "pick": ("clipkit-ai",),
    "render": (),
    "finish": (),
    "clean": ("clipkit-ai",),
    "aiedit": ("clipkit-ai",),
    # `clipkit-stock` holds the stock video services' keys, which no other step is handed.
    "broll": ("clipkit-ai", "clipkit-stock"),
    "hooks": ("clipkit-ai",),
    "script": ("clipkit-ai",),
    "say": ("clipkit-ai",),
    # The voice is our own model on our own machine: it is given no key at all.
    "speak": (),
    "voice": ("clipkit-ai",),
    # `clipkit-fal` holds the picture service's key, which no other step is handed.
    "pictures": ("clipkit-ai", "clipkit-fal"),
    "fetch_big": (),
    "transcript_big": ("clipkit-ai",),
    "pick_big": ("clipkit-ai",),
    "render_big": (),
    "segment": (),
    "run_job": ("clipkit-api", "clipkit-store"),
    "start_job": ("clipkit-api",),
    "probe_video": (),
    # The web endpoint makes the address of an upload for `probe_video`, so it holds the bucket's keys.
    "probe": ("clipkit-api", "clipkit-store"),
}
#: The steps whose containers take one input and are then thrown away, so that nothing of one person's job is there for the
#: next: every one that reads something of theirs. Not `speak`, which runs only code of ours on a few lines of text, and
#: whose model takes a minute to load.
SINGLE_USE = ("fetch", "transcript", "pick", "clean", "render", "segment", "probe", "aiedit", "broll", "hooks", "script", "say", "voice", "pictures")

# Modal list prices (see docs/integrations/modal.md), for the compute part of each event's usage.
USD_PER_CORE_SECOND = 0.0000131
USD_PER_GIB_SECOND = 0.00000222
USD_PER_GPU_SECOND = {"L4": 0.000206}
#: What a GB through the YouTube proxy costs (docs/integrations/youtube-fetch.md: $2 to $4 residential).
USD_PER_PROXY_GB = float(os.environ.get("CLIPKIT_PROXY_USD_PER_GB") or 4.0)

#: A GB a job leaves in R2 for the month it is kept.
USD_PER_STORED_GB = 0.015

#: What `start_job` and `probe` take at once, and how fast that fills again. 100 people at once must get through.
STARTS = (200, float(os.environ.get("CLIPKIT_STARTS_PER_MINUTE") or 120))
PROBES = (200, float(os.environ.get("CLIPKIT_PROBES_PER_MINUTE") or 120))


def total_containers() -> int:
    """Every container the deployed app may have at once."""
    deployed = sum(size.containers for name, size in SIZES.items() if FACELESS or name not in FACELESS_FUNCTIONS)
    return deployed + ORCHESTRATOR_CONTAINERS + WEB_FUNCTIONS * WEB_CONTAINERS


def compute_cost(name: str, seconds: float, cpu_seconds: float = 0.0, memory_mb: float = 0.0) -> float:
    """What a run of `seconds` on the function `name` cost, at list price. Modal bills what was asked for or what was
    used, whichever is more; `cpu_seconds` and `memory_mb` (the most seen) are what the runner measured."""
    size = SIZES[name]
    core_seconds = max(size.cpu * seconds, cpu_seconds)
    gib_seconds = max(size.memory, memory_mb) / 1024 * seconds
    gpu = USD_PER_GPU_SECOND[size.gpu] * seconds if size.gpu else 0.0
    return core_seconds * USD_PER_CORE_SECOND + gib_seconds * USD_PER_GIB_SECOND + gpu
