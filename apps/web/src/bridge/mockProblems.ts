// The failed finds the mock can show (?scenario=fail_...), worded exactly as the engine words them (crates/engine/src/problem.rs and friends).

import type { Problem } from "./types";

const problem = (code: string, message: string, fix: string | null, subject: string | null = null, detail: string | null = null): Problem => ({ code, message, fix, subject, detail });

export const FAILURES: Record<string, Problem> = {
  fail_limit: problem("busy", "Your Claude Code plan has hit its usage limit.", "The limit resets at 3pm. Try again then, or press Try again after that.", "claude", "You've hit your limit · resets 3pm"),
  fail_overloaded: problem("service_down", "Claude Code is overloaded right now.", "This passes. Wait a few minutes and try again.", "claude", "api_error_status 529"),
  fail_signed_out: problem("not_signed_in", "Claude Code is not signed in.", "Sign in to Claude Code, then try again.", "claude", "Invalid API key · Please run /login"),
  fail_key: problem("key_refused", "Deepgram did not accept the key.", "Check the key, or save a new one.", "deepgram", "HTTP 401 INVALID_AUTH"),
  fail_no_key: problem("no_key", "No Deepgram key is saved yet.", "Add your Deepgram key.", "deepgram"),
  fail_credit: problem("no_credit", "The Deepgram account has no credit left.", "Add credit to the Deepgram account, or switch to another one.", "deepgram", "HTTP 402"),
  fail_offline: problem("no_internet", "No internet connection.", "Check it and try again.", null, "nodename nor servname provided"),
  fail_geo: problem("geo_blocked", "This video is not available in your country.", "Drop the video file in instead.", null, "The uploader has not made this video available in your country"),
  fail_rate: problem("busy", "YouTube is limiting downloads from this Mac for now.", "Wait a while (up to an hour) and try again, or drop the video file in instead.", null, "rate-limited by YouTube for up to an hour"),
  fail_disk: problem("no_space", "This Mac's disk is full.", "Free some space (empty the Trash, delete big files), then try again.", null, "ffmpeg: No space left on device"),
  fail_tool: problem("not_installed", "ffmpeg is not installed.", "A part of the app is missing. Download the app again and replace this copy, then try again.", "ffmpeg"),
  fail_render: problem("unexpected", "The video could not be made.", "Try again. If it keeps happening, send a report from Settings.", null, "ffmpeg: Conversion failed!"),
};
