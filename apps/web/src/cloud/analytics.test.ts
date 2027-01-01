import { waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { cleanAddress } from "./scrub";

const posthog = vi.hoisted(() => ({ init: vi.fn(), capture: vi.fn(), reset: vi.fn() }));
vi.mock("posthog-js", () => ({ default: posthog }));

const settled = () => new Promise((done) => setTimeout(done, 10));
const KEY = { VITE_POSTHOG_KEY: "phc_test", VITE_POSTHOG_HOST: "https://eu.i.posthog.com" };

beforeEach(() => {
  vi.resetModules();
  vi.clearAllMocks();
  vi.unstubAllGlobals();
  try {
    localStorage.clear();
  } catch {
    /* Node's own localStorage may stand in for jsdom's */
  }
});

describe("analytics", () => {
  it("does nothing without a key", async () => {
    const { startAnalytics, track } = await import("./analytics");
    startAnalytics({});
    track("signed_up");
    await new Promise((done) => setTimeout(done, 10));
    expect(posthog.init).not.toHaveBeenCalled();
    expect(posthog.capture).not.toHaveBeenCalled();
  });

  it("loads and sends nothing until the person says yes, and stops when they say no", async () => {
    const { startAnalytics, chooseAnalytics, analyticsChoice, track, trackOnce } = await import("./analytics");
    startAnalytics(KEY);
    expect(analyticsChoice()).toBeNull();
    track("signed_up");
    trackOnce("job0", "first_clip_seen");
    await settled();
    expect(posthog.init).not.toHaveBeenCalled();
    expect(posthog.capture).not.toHaveBeenCalled();

    chooseAnalytics("yes");
    track("verified");
    await waitFor(() => expect(posthog.capture).toHaveBeenCalledTimes(1));
    chooseAnalytics("no");
    track("signed_up");
    await waitFor(() => expect(posthog.reset).toHaveBeenCalled());
    await settled();
    expect(posthog.capture).toHaveBeenCalledTimes(1);
  });

  it("takes Global Privacy Control as no", async () => {
    vi.stubGlobal("navigator", { globalPrivacyControl: true });
    const { startAnalytics, chooseAnalytics, analyticsChoice, track } = await import("./analytics");
    chooseAnalytics("yes");
    startAnalytics(KEY);
    expect(analyticsChoice()).toBe("no");
    track("signed_up");
    await settled();
    expect(posthog.init).not.toHaveBeenCalled();
  });

  it("sends named events only, with cleaned addresses", async () => {
    const { startAnalytics, chooseAnalytics, track, trackOnce } = await import("./analytics");
    startAnalytics(KEY);
    chooseAnalytics("yes");
    track("job_started", { source: "youtube" });
    trackOnce("job1", "first_clip_seen");
    trackOnce("job1", "first_clip_seen");
    await waitFor(() => expect(posthog.capture).toHaveBeenCalledTimes(2));
    const options = posthog.init.mock.calls[0][1];
    expect(options).toMatchObject({ api_host: "https://eu.i.posthog.com", autocapture: false, capture_pageview: false, disable_session_recording: true });
    const event = options.before_send({ properties: { $current_url: `${location.origin}/verify?token=secret`, $pathname: "/jobs/abc123" } });
    expect(event.properties).toEqual({ $current_url: `${location.origin}/verify`, $pathname: "/jobs/:id" });
  });

  it("cuts tokens, signatures and job ids from addresses", () => {
    expect(cleanAddress(`${location.origin}/reset?token=1#2`)).toBe(`${location.origin}/reset`);
    expect(cleanAddress(`${location.origin}/jobs/9f8e7d`)).toBe(`${location.origin}/jobs/:id`);
    expect(cleanAddress("/api/uploads/77aa/complete")).toBe("/api/uploads/:id/complete");
    expect(cleanAddress("/api/jobs/estimate")).toBe("/api/jobs/estimate");
    expect(cleanAddress(`${location.origin}/faceless/9f8e7d`)).toBe(`${location.origin}/faceless/:id`);
    expect(cleanAddress("/api/faceless/scripts/9f8e7d")).toBe("/api/faceless/scripts/:id");
    expect(cleanAddress("/api/faceless/scripts")).toBe("/api/faceless/scripts");
    // Another host's path can name the account and the file.
    expect(cleanAddress("https://acct.r2.example/u/9f1c/uploads/77aa/My-Video.mp4?sig=1")).toBe("https://acct.r2.example");
  });
});
