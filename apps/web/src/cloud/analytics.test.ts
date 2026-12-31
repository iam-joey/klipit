import { describe, expect, it, vi } from "vitest";
import { cleanAddress } from "./scrub";

const posthog = vi.hoisted(() => ({ init: vi.fn(), capture: vi.fn(), reset: vi.fn() }));
vi.mock("posthog-js", () => ({ default: posthog }));

describe("analytics", () => {
  it("does nothing without a key", async () => {
    const { startAnalytics, track } = await import("./analytics");
    startAnalytics({});
    track("signed_up");
    await new Promise((done) => setTimeout(done, 10));
    expect(posthog.init).not.toHaveBeenCalled();
    expect(posthog.capture).not.toHaveBeenCalled();
  });

  it("sends named events only, with cleaned addresses", async () => {
    const { startAnalytics, track, trackOnce } = await import("./analytics");
    startAnalytics({ VITE_POSTHOG_KEY: "phc_test", VITE_POSTHOG_HOST: "https://eu.i.posthog.com" });
    track("job_started", { source: "youtube" });
    trackOnce("job1", "first_clip_seen");
    trackOnce("job1", "first_clip_seen");
    await vi.waitFor(() => expect(posthog.capture).toHaveBeenCalledTimes(2));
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
    // Another host's path can name the account and the file.
    expect(cleanAddress("https://acct.r2.example/u/9f1c/uploads/77aa/My-Video.mp4?sig=1")).toBe("https://acct.r2.example");
  });
});
