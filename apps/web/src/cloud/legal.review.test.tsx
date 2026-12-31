// Security review of the privacy and terms work (SECURITY-REVIEW-legal.md). Each test states what must hold; it fails
// until its finding is fixed.
import { cleanup, render, screen } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const posthog = vi.hoisted(() => ({ init: vi.fn(), capture: vi.fn(), reset: vi.fn() }));
vi.mock("posthog-js", () => ({ default: posthog }));
const sentry = vi.hoisted(() => ({ init: vi.fn(), breadcrumbsIntegration: vi.fn(), reactErrorHandler: vi.fn() }));
vi.mock("@sentry/react", () => sentry);

const KEY = { VITE_POSTHOG_KEY: "phc_test" };
const settled = () => new Promise((done) => setTimeout(done, 20));

beforeEach(() => {
  vi.resetModules();
  vi.clearAllMocks();
  const kept = new Map<string, string>();
  vi.stubGlobal("localStorage", {
    getItem: (name: string) => kept.get(name) ?? null,
    setItem: (name: string, value: string) => void kept.set(name, value),
    removeItem: (name: string) => void kept.delete(name),
  });
});
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  Reflect.deleteProperty(navigator, "globalPrivacyControl");
});

const signal = () => Object.defineProperty(navigator, "globalPrivacyControl", { value: true, configurable: true });

describe("legal review", () => {
  // M1. The policy: "We treat a Global Privacy Control or Do Not Track signal from your browser as a refusal".
  it("M1: with the browser's signal on, PostHog is never loaded, whatever is pressed", async () => {
    signal();
    const { startAnalytics, chooseAnalytics, track } = await import("./analytics");
    startAnalytics(KEY);
    chooseAnalytics("yes");
    track("signed_up");
    await settled();
    expect(posthog.init).not.toHaveBeenCalled();
    expect(posthog.capture).not.toHaveBeenCalled();
  });

  it("M1: with the signal on, the privacy page does not offer to allow analytics", async () => {
    signal();
    const { startAnalytics } = await import("./analytics");
    const { Privacy } = await import("./Privacy");
    startAnalytics(KEY);
    render(
      <MemoryRouter>
        <Privacy />
      </MemoryRouter>,
    );
    expect(screen.queryByRole("button", { name: "Allow analytics" })).toBeNull();
  });

  // M2. The policy: Sentry gets reports from the website "with email addresses, links, tokens and video names taken out".
  it("M2: the website's error reports have addresses, links and file names taken out of the message", async () => {
    const { startMonitoring } = await import("./monitoring");
    startMonitoring("https://key@sentry.invalid/1");
    const { beforeSend } = sentry.init.mock.calls[0]![0];
    const sent = beforeSend({
      exception: { values: [{ type: "Error", value: "no upload of Our-Wedding.mp4 for someone@example.org at https://files.example/u/1/x?sig=topsecret" }] },
    });
    const text = JSON.stringify(sent);
    for (const personal of ["Our-Wedding", "someone@example.org", "topsecret"]) expect(text).not.toContain(personal);
  });

  // M2. The engine puts the video's title (an upload's is its file name) and channel in what it asks the model.
  it("M2: the policy says that the model providers get the video's title", async () => {
    const { Privacy } = await import("./Privacy");
    render(
      <MemoryRouter>
        <Privacy />
      </MemoryRouter>,
    );
    const item = screen.getByText("OpenRouter, and the AI model providers it passes requests to").closest("li")!;
    expect(item.textContent).toMatch(/receives?\b[^.]*(video's title|title of (the|your) video|file name)/i);
  });

  // L2. "Take back consent ... at any time": a second open tab goes on sending.
  it("L2: a no said in another tab stops this one", async () => {
    const { startAnalytics, chooseAnalytics, track } = await import("./analytics");
    startAnalytics(KEY);
    chooseAnalytics("yes");
    await settled();
    localStorage.setItem("clipkit.analytics", "no");
    window.dispatchEvent(new StorageEvent("storage", { key: "clipkit.analytics", newValue: "no" }));
    track("signed_up");
    await settled();
    expect(posthog.capture).not.toHaveBeenCalled();
  });
});
