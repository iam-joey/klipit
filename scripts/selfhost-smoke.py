#!/usr/bin/env python3
"""Makes clips end to end through a running Clipkit server's HTTP API (see docs/web-api.md and docs/self-host.md). Standard library only.

  CLIPKIT_URL=http://127.0.0.1:47820 CLIPKIT_TOKEN=... python3 scripts/selfhost-smoke.py video.mp4 --out clips/ [--count 3] [--link URL]

Uploads the video (or, with --link, gives the server a link), finds clips, exports them and downloads the files. Prints a timing line per step.
"""
import argparse, json, os, sys, threading, time, urllib.request, uuid

BASE = os.environ.get("CLIPKIT_URL", "http://127.0.0.1:47820").rstrip("/")
TOKEN = os.environ.get("CLIPKIT_TOKEN", "")
HEAD = {"Authorization": f"Bearer {TOKEN}"} if TOKEN else {}
T0 = time.time()
EVENTS = []


def say(text):
    print(f"[{time.time() - T0:7.1f}s] {text}", flush=True)


def call(name, **args):
    request = urllib.request.Request(f"{BASE}/api/cmd/{name}", json.dumps(args).encode(), {**HEAD, "content-type": "application/json"})
    try:
        with urllib.request.urlopen(request, timeout=600) as reply:
            return json.load(reply)
    except urllib.error.HTTPError as error:
        raise SystemExit(f"{name}: {error.code} {error.read().decode()[:600]}")


def upload(path):
    boundary = uuid.uuid4().hex
    name = os.path.basename(path)
    head = f'--{boundary}\r\nContent-Disposition: form-data; name="file"; filename="{name}"\r\nContent-Type: application/octet-stream\r\n\r\n'.encode()
    tail = f"\r\n--{boundary}--\r\n".encode()
    size = os.path.getsize(path)

    def body():
        yield head
        with open(path, "rb") as file:
            while chunk := file.read(1 << 20):
                yield chunk
        yield tail

    request = urllib.request.Request(f"{BASE}/api/upload", body(), {**HEAD, "content-type": f"multipart/form-data; boundary={boundary}", "content-length": str(len(head) + size + len(tail))})
    with urllib.request.urlopen(request, timeout=3600) as reply:
        return json.load(reply)["path"]


def listen():
    """Collects the server-sent events in the background."""
    def run():
        request = urllib.request.Request(f"{BASE}/api/events", headers=HEAD)
        with urllib.request.urlopen(request) as stream:
            kind = None
            for raw in stream:
                line = raw.decode().rstrip("\n")
                if line.startswith("event:"):
                    kind = line[6:].strip()
                elif line.startswith("data:") and kind:
                    EVENTS.append((time.time() - T0, kind, json.loads(line[5:])))
    threading.Thread(target=run, daemon=True).start()


def wait(job_id, what):
    last = None
    while True:
        job = call("get_job", id=job_id)
        if job is None:
            raise SystemExit(f"{what}: the job is gone")
        running = next((step for step in job.get("steps", []) if step.get("state") == "running"), {})
        note = (job.get("state"), running.get("id"), job.get("note"), job.get("clips_done"))
        if note != last:
            say(f"{what}: {job.get('state')} {running.get('label') or ''} {job.get('note') or ''} clips {job.get('clips_done')}/{job.get('clips_total')}")
            last = note
        if job.get("state") not in ("queued", "running"):
            if job.get("state") != "done":
                raise SystemExit(f"{what} did not finish: {json.dumps(job)[:800]}")
            return job
        time.sleep(3)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("video", nargs="?")
    parser.add_argument("--link")
    parser.add_argument("--out", default="clips")
    parser.add_argument("--count", default="3")
    parser.add_argument("--size", help="an export size the video offers (default: the first it offers, a small picture offers only 720)")
    parser.add_argument("--layout")
    parser.add_argument("--style")
    args = parser.parse_args()
    listen()
    if args.link:
        source = args.link
    else:
        source = upload(args.video)
        say(f"uploaded {args.video} -> {source}")
    options = {"input": source, "content_type": "podcast", "count": args.count}
    for key in ("layout", "style"):
        if getattr(args, key):
            options[key] = getattr(args, key)
    job = call("find_clips", options=options)
    say(f"find_clips: job {job['id']}")
    done = wait(job["id"], "find")
    job["video_key"] = done.get("video_key")
    videos = call("list_videos")
    key = job.get("video_key") or max(videos, key=lambda video: video["updated_at"])["key"]
    results = call("open_video", key=key)
    clips = results["clips"]
    say(f"{len(clips)} clips: " + "; ".join(f"{clip['id']} {clip.get('title', '')[:40]!r}" for clip in clips))
    ids = [clip["id"] for clip in clips][: int(args.count)]
    size = args.size or results["sizes"][0]["id"]
    export = call("export_clips", key=key, ids=ids, size=size)
    wait(export["id"], "export")
    results = call("open_video", key=key)
    os.makedirs(args.out, exist_ok=True)
    for clip in results["clips"]:
        for exported in clip["exported"] if clip["id"] in ids else []:
            path = exported["path"]
            target = os.path.join(args.out, os.path.basename(path))
            request = urllib.request.Request(f"{BASE}/api/file?path={urllib.request.quote(path, safe='')}&download=1", headers=HEAD)
            with urllib.request.urlopen(request) as reply, open(target, "wb") as file:
                file.write(reply.read())
            say(f"downloaded {target} ({os.path.getsize(target) // 1024} KB)")
    kinds = {}
    for _, kind, _ in EVENTS:
        kinds[kind] = kinds.get(kind, 0) + 1
    say(f"events seen over /api/events: {kinds}")


if __name__ == "__main__":
    main()
