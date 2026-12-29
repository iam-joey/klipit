import { describe, expect, it } from "vitest";
import type { Problem } from "../bridge/types";
import { fixesFor, reportable, setupLabel } from "./fixes";

const problem = (code: string, subject: string | null = null): Problem => ({ code, message: "x", fix: null, subject, detail: null });

describe("fixesFor", () => {
  it("offers the video file when the site will not give the video", () => {
    for (const code of ["blocked", "age_restricted", "private", "subscribers_only", "geo_blocked", "not_found"]) {
      expect(fixesFor(problem(code)), code).toEqual(["file"]);
    }
  });

  it("offers Try again for the connection, a busy service and a full disk, and nothing for a video that cannot be used", () => {
    for (const code of ["interrupted", "took_too_long", "no_internet", "service_down", "no_space", "bad_reply", "unexpected"]) {
      expect(fixesFor(problem(code)), code).toEqual(["retry"]);
    }
    for (const code of ["no_speech", "not_a_video", "bad_input", "cancelled"]) expect(fixesFor(problem(code)), code).toEqual([]);
  });

  it("sends a missing or refused Deepgram key to Setup, with the key button's own words", () => {
    for (const code of ["no_key", "key_refused", "no_speech_source", "not_downloaded"]) expect(fixesFor(problem(code, "deepgram")), code).toEqual(["setup"]);
    expect(fixesFor(problem("no_credit", "deepgram"))).toEqual(["setup", "retry"]);
    expect(setupLabel(problem("no_key"))).toBe("Add key");
    expect(setupLabel(problem("key_refused"))).toBe("Check key");
  });

  it("opens Claude Code's own sign-in when it is not signed in, then Try again", () => {
    expect(fixesFor(problem("not_signed_in", "claude"))).toEqual(["sign_in", "retry"]);
  });

  it("says the plan's limit can be waited out, and a download limit can be skipped with a file", () => {
    expect(fixesFor(problem("busy", "claude"))).toEqual(["retry"]);
    expect(fixesFor(problem("busy"))).toEqual(["retry", "file"]);
  });

  it("sends a missing thinking program to Setup and a missing program of the app to the report", () => {
    expect(fixesFor(problem("not_installed", "claude"))).toEqual(["setup"]);
    expect(fixesFor(problem("not_installed", "ffmpeg"))).toEqual([]);
  });

  it("keeps Send report for what is wrong with the app or the Mac, not for what the person typed", () => {
    expect(reportable(problem("bad_input"))).toBe(false);
    expect(reportable(problem("no_speech"))).toBe(false);
    expect(reportable(problem("unexpected"))).toBe(true);
    expect(reportable(problem("not_installed", "ffmpeg"))).toBe(true);
  });
});
