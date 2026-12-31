"""The signed events the engine posts to the API (`docs/phase1-plan.md`, "API <-> engine")."""

from __future__ import annotations

import hashlib
import hmac
import http.client
import json
import logging
import time
import urllib.error
import urllib.request
from typing import Optional
from urllib.parse import urlsplit

log = logging.getLogger("clipkit.events")

SIGNATURE_HEADER = "X-Clipkit-Signature"


class Cancelled(Exception):
    """The API says to stop: it answered `{"cancel": true}` or 404, or refused our signature. No more work is done for
    the job."""


def sign(secret: str, body: bytes) -> str:
    return hmac.new(secret.encode(), body, hashlib.sha256).hexdigest()


def callback_allowed(url: str, allowed_hosts: str = "", local: bool = False) -> bool:
    """Whether events may be sent to `url`: https to one of `allowed_hosts` (a comma list; with none, nowhere); plain
    http only to this computer, and only for local runs."""
    parts = urlsplit(url)
    host = (parts.hostname or "").lower()
    if not host or parts.username or parts.password:
        return False
    if local and host in ("localhost", "127.0.0.1", "::1"):
        return parts.scheme in ("http", "https")
    hosts = [item.strip().lower() for item in allowed_hosts.split(",") if item.strip()]
    return parts.scheme == "https" and host in hosts


class _NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *args, **kwargs):
        return None


_opener = urllib.request.build_opener(_NoRedirect)


def _says_cancel(answer: bytes) -> bool:
    try:
        body = json.loads(answer)
    except ValueError:
        return False
    return isinstance(body, dict) and body.get("cancel") is True


def post(url: str, secret: str, event: dict, tries: int = 5, sleep=time.sleep) -> bool:
    """Posts one event, trying again after a network or server error. Says whether the API took it. An event is the same
    bytes each time, so the API sees one (jobId, seq). Raises `Cancelled` when the answer says to stop."""
    body = json.dumps(event, separators=(",", ":"), sort_keys=True).encode()
    headers = {"Content-Type": "application/json", SIGNATURE_HEADER: sign(secret, body), "User-Agent": "clipkit-engine"}
    for attempt in range(tries):
        status: Optional[int] = None
        try:
            with _opener.open(urllib.request.Request(url, data=body, headers=headers, method="POST"), timeout=15) as response:
                answer = response.read(65536)
            if _says_cancel(answer):
                raise Cancelled()
            return True
        except urllib.error.HTTPError as error:
            status = error.code
        except (urllib.error.URLError, OSError, http.client.HTTPException):
            pass
        if status == 404:
            raise Cancelled()
        # It does not take our signature: nobody would hear of anything more this job did, or paid for.
        if status in (401, 403):
            log.error("the API refuses our events (%s): the job is stopped", status)
            raise Cancelled()
        # The API said no to this event, and would say no again.
        if status is not None and 300 <= status < 500 and status not in (408, 429):
            break
        if attempt + 1 < tries:
            sleep(min(2.0**attempt, 10.0))
    log.warning("an event was not taken: %s seq %s", event.get("type"), event.get("seq"))
    return False
