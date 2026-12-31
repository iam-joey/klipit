"""The machine each step runs on, and the cap on how many run at once. Plain data, so that it can be tested without Modal."""

from __future__ import annotations

from dataclasses import dataclass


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


#: One entry for each Modal function that runs a step. `*_big` is where a step goes when it ran out of memory (and where
#: a 4K source is rendered).
SIZES = {
    "fetch": Size(cpu=1, memory=1024, limit=4096, timeout=1200, containers=30),
    "transcript": Size(cpu=1, memory=1024, limit=3072, timeout=900, containers=20),
    "pick": Size(cpu=0.5, memory=1024, limit=3072, timeout=900, containers=20),
    "render": Size(cpu=2, memory=3072, limit=6144, timeout=900, containers=150),
    "finish": Size(cpu=0.25, memory=512, limit=1024, timeout=300, containers=10),
    "fetch_big": Size(cpu=2, memory=4096, limit=12288, timeout=2400, containers=2),
    "transcript_big": Size(cpu=2, memory=4096, limit=12288, timeout=1800, containers=2),
    "pick_big": Size(cpu=2, memory=4096, limit=8192, timeout=1800, containers=2),
    "render_big": Size(cpu=4, memory=8192, limit=16384, timeout=1800, containers=10),
}

#: The orchestrator and the web endpoint only wait, so each container takes many jobs at once.
ORCHESTRATOR_CONTAINERS = 3
ORCHESTRATOR_JOBS_PER_CONTAINER = 50
WEB_CONTAINERS = 1

#: The most containers over the whole app: the sum of every function's cap stays at or under it. The Starter plan allows
#: 250; raise it (and the caps above) on the Team plan.
GLOBAL_MAX_CONTAINERS = 250

# Modal list prices (see docs/integrations/modal.md), for the compute part of each event's usage.
USD_PER_CORE_SECOND = 0.0000131
USD_PER_GIB_SECOND = 0.00000222


def total_containers() -> int:
    return sum(size.containers for size in SIZES.values()) + ORCHESTRATOR_CONTAINERS + WEB_CONTAINERS


def compute_cost(name: str, seconds: float) -> float:
    """What `seconds` on the function `name` cost: the machine asked for, at list price."""
    size = SIZES[name]
    return seconds * (size.cpu * USD_PER_CORE_SECOND + size.memory / 1024 * USD_PER_GIB_SECOND)
