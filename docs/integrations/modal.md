# Modal (runs the engine in Clipkit Cloud)

Read on 2026-12-31 from the official site. Prices and limits change: read them again before launch.

## Links

- Pricing: https://modal.com/pricing
- CPU, memory, disk: https://modal.com/docs/guide/resources
- Scaling (`.map`, max/min containers): https://modal.com/docs/guide/scale
- `Function` reference (`map`, `spawn`, `with_options`): https://modal.com/docs/reference/modal.Function
- Retries and crashes: https://modal.com/docs/guide/retries
- Timeouts: https://modal.com/docs/guide/timeouts
- Preemption: https://modal.com/docs/guide/preemption
- Images: https://modal.com/docs/guide/images, https://modal.com/docs/guide/existing-images
- Secrets: https://modal.com/docs/guide/secrets
- Web endpoints: https://modal.com/docs/guide/webhooks
- Cold starts: https://modal.com/docs/guide/cold-start
- Job queue (`spawn`): https://modal.com/docs/guide/job-queue
- Bucket mounts: https://modal.com/docs/guide/cloud-bucket-mounts

## Prices (list, pay as you go)

| What | Price |
|---|---|
| CPU | $0.0000131 per physical core per second (1 core = 2 vCPU); least 0.125 core |
| Memory | $0.00000222 per GiB per second; least 128 MiB |
| Billing | the higher of what was asked and what was used; an idle container is billed until it scales down (60 s by default) |
| Region pinned | 1.15 to 1.75 times |
| `nonpreemptible=True` | 3 times |
| Egress | $0.04 per GiB after the plan's allowance (Starter 1 TiB a month) |
| Volumes | $0.09 per GiB a month (not used by us) |

Plans: Starter is free with $30 of compute a month and **250 containers**. Team is $250 a month with $100 of compute and
**10,000 containers**. 100 users with 26 clips each is 2,600 renders at once, so the 10-minute promise under load needs
Team (or the global cap below queues them).

What a job costs in compute (26 clips of about a minute, renders of 2 cores and 4 GiB for about 60 s each):
26 × 60 × (2 × 0.0000131 + 4 × 0.00000222) = about **$0.055**, plus fetch, transcript, pick and finish, about $0.01.

## What matters for the code

- **Fan-out.** `fn.map(inputs, order_outputs=False, return_exceptions=True)` runs the renders at once and hands back each
  result as it finishes. A `.map` cannot be called off (in the SDK, 1.7.1, leaving its loop does not cancel its inputs),
  and a deleted job must stop, so `app.py` uses one `fn.spawn` per clip and `FunctionCall.cancel()` for the ones not
  finished. One function has a hard limit of 4,000 containers.
- **`pick` as it goes.** It is a generator function (a clip's render starts before the picking ends), and Modal cannot
  `spawn` one: it is read with `remote_gen`, says its own call id first, and is cancelled by that id. Not tried on real Modal yet.
- **Caps.** `max_containers` on a function limits it. There is no single cap over all functions in the docs: we set one on
  each step (`deploy/modal/sizes.py`) so that their sum is the global cap. The plan's container limit is the real ceiling.
- **Sizes.** `@app.function(cpu=..., memory=(request, limit))`. The limit is a hard one: a container over it is killed.
- **Out of memory.** Modal treats an OOM kill as a crash and **reschedules the same input**; in a deployed app it can do
  so for ever, and the docs do not say the caller ever gets an exception. So we do not wait for Modal to tell us: the
  glue watches the engine's process tree and stops it itself just under the limit (`deploy/modal/runner.py`), raising an
  error that the orchestrator answers by running the step on a bigger function.
- **Retries.** `retries=` / `modal.Retries` retries an input that raised; a crash is rescheduled without it.
- **Timeouts.** 300 s by default, up to 24 h. Set on every function.
- **Preemption.** Any function can be restarted on the same input. Every step is safe to run again (it writes the same
  R2 keys), and event numbers are made so that a repeat is not a new event.
- **Cold start.** A container boots in about 1 s plus image load and imports. `min_containers=1` on `fetch` would keep
  one warm (billed while idle: about $3.4 a day for 1 core and 4 GiB). Off by default.
- **Image.** A Dockerfile works (`modal.Image.from_dockerfile`): `linux/amd64`, `USER` and `VOLUME` ignored. The base
  image needs `python` and `pip`, or `add_python`.
- **Secrets.** `modal.Secret.from_name("...")` becomes environment variables. Up to 32,768 characters a value.
- **Web endpoint.** `@modal.fastapi_endpoint(method="POST")` (the image needs `fastapi[standard]`), URL
  `https://<workspace>--<app>-<function>.modal.run`, 200 requests a second per function. We check our own bearer token.
- **Long orchestration.** The endpoint answers at once after `run_job.spawn(...)`; a spawned call's result is kept 7 days.
- **Storage.** `CloudBucketMount` can mount R2, but it cannot seek-write or rename. The engine writes files that way, so
  we do not mount: each step downloads what it needs to its own disk and uploads what it made, over the S3 API.
- **Disk.** 512 GiB a container by default: enough for an upload of several GB.

## Not known until there is an account

- Real cold start of our image, and the real speed of one core there next to the Mac.
- Whether YouTube blocks Modal's addresses (likely for some videos: see `deploy/modal/README.md`).
- What the caller sees when a container is killed by Modal itself (our watchdog is meant to act first).
