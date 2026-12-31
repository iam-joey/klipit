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
    const event = options.before_send({ properties: { $current_url: "https://a.b/verify?token=secret", $pathname: "/jobs/abc123" } });
    expect(event.properties).toEqual({ $current_url: "https://a.b/verify", $pathname: "/jobs/:id" });
  });

  it("cuts tokens, signatures and job ids from addresses", () => {
    expect(cleanAddress("https://x.y/reset?token=1#2")).toBe("https://x.y/reset");
    expect(cleanAddress("https://x.y/jobs/9f8e7d")).toBe("https://x.y/jobs/:id");
  });
});
