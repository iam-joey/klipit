#!/usr/bin/env python3
"""Turns a trace of the program's events (CLIPKIT_CHAT_TRACE) into a small recorded turn for the replay tests.

    trim_trace.py trace.jsonl first_line last_line > turn.jsonl

Keeps the lines `first_line` to `last_line` (1-based, as `grep -n '"type":"result"'` shows them), drops what the tests do not read
(status lines, rate limits, the stream's own framing) and what is private to the machine it was recorded on (paths, ids, the
program's long list of its own agents and skills). What is kept is what the program really sent.
"""
import json
import re
import sys

KEEP_INIT = ["type", "subtype", "session_id", "model", "tools", "mcp_servers", "apiKeySource", "permissionMode"]
KEEP_RESULT = ["type", "subtype", "is_error", "result", "usage", "total_cost_usd", "num_turns", "permission_denials", "session_id"]


def clean(text):
    text = re.sub(r"/Users/[A-Za-z0-9._-]+", "/Users/someone", text)
    return re.sub(r"[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}", "00000000-0000-4000-8000-000000000000", text)


def main(path, first, last):
    lines = open(path).read().splitlines()[int(first) - 1 : int(last)]
    for line in lines:
        event = json.loads(line)
        kind = event.get("type")
        if kind == "system" and event.get("subtype") == "init":
            event = {key: event[key] for key in KEEP_INIT if key in event}
        elif kind == "result":
            event = {key: event[key] for key in KEEP_RESULT if key in event}
        elif kind == "stream_event":
            inner = event.get("event", {})
            if not (inner.get("type") == "content_block_delta" and inner.get("delta", {}).get("type") == "text_delta"):
                continue
            event = {"type": "stream_event", "event": inner}
        elif kind in ("assistant", "user"):
            event = {"type": kind, "message": {"content": event["message"]["content"], "usage": event["message"].get("usage", {})}}
        else:
            continue
        print(clean(json.dumps(event, ensure_ascii=False)))


if __name__ == "__main__":
    main(*sys.argv[1:4])
