import { act, render, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { createMockBridge } from "../../bridge/mock";
import type { InstagramPost } from "../../bridge/types";
import { BridgeProvider } from "../../context";
import { PostLine } from "./InstagramStatus";

const post = (state: InstagramPost["state"], progress: Partial<InstagramPost["progress"]> = {}, patch: Partial<InstagramPost> = {}): InstagramPost => ({
  id: "p1", video_key: "v", clip_id: "c1", title: "Kai waited", account: "a1", username: "podcastpage", caption: "", cover: null, share_to_feed: true, post_at: null, state,
  progress: { since: 1_000, fraction: null, bytes_sent: 0, bytes_total: 0, ...progress }, failed_step: null, detail: null, cover_note: null, late_secs: null, late_closed: false,
  media_id: null, permalink: null, attempts: 0, retry_at: null, unsure: false, created_at: 100, updated_at: 100, posted_at: null, practice: false, ...patch,
});

function show(shown: InstagramPost) {
  const bridge = createMockBridge("ready", { fast: true, freeze: true });
  const view = (next: InstagramPost) => (
    <BridgeProvider bridge={bridge}>
      <PostLine post={next} onChanged={() => {}} onGone={() => {}} />
    </BridgeProvider>
  );
  const result = render(view(shown));
  return { ...result, show: (next: InstagramPost) => result.rerender(view(next)) };
}

const steps = () => screen.getAllByRole("listitem").map((item) => item.getAttribute("aria-label"));
const bar = () => screen.getByRole("progressbar", { name: "Posting progress" });

afterEach(() => vi.useRealTimers());

describe("a post's progress bar", () => {
  it("shows the export's percentage, the step lit and the others waiting", () => {
    show(post("exporting", { fraction: 0.42 }));
    expect(steps()).toEqual(["Exporting: now", "Uploading: not yet", "Instagram processing: not yet", "Publishing: not yet"]);
    expect(bar().getAttribute("aria-valuenow")).toBe("15");
    expect(screen.getByText("15%")).toBeTruthy();
    expect(screen.getByText("@podcastpage: Exporting the clip")).toBeTruthy();
    expect(screen.getByText("Making the clip at full quality · 42%")).toBeTruthy();
    expect(document.querySelector(".ig-bar-sheen")).toBeNull();
  });

  it("ticks the export once the video is going up, and counts the upload in bytes", () => {
    show(post("uploading", { fraction: 0.25, bytes_sent: 12_000_000, bytes_total: 48_000_000 }));
    expect(steps()).toEqual(["Exporting: done", "Uploading: now", "Instagram processing: not yet", "Publishing: not yet"]);
    expect(bar().getAttribute("aria-valuenow")).toBe("44");
    expect(screen.getByText("Sending the video · 12 MB of 48 MB")).toBeTruthy();
  });

  it("moves by itself while Instagram processes, with the time so far and a note, and does not invent a percentage", () => {
    vi.useFakeTimers({ toFake: ["Date", "setInterval", "clearInterval"] });
    vi.setSystemTime(1_042_000);
    show(post("processing"));
    expect(steps()).toEqual(["Exporting: done", "Uploading: done", "Instagram processing: now", "Publishing: not yet"]);
    expect(bar().getAttribute("aria-valuenow")).toBe("70");
    expect(document.querySelector(".ig-bar-sheen")).toBeTruthy();
    expect(screen.getByText("0:42 · usually about a minute")).toBeTruthy();
    // The clock goes on by itself.
    act(() => void vi.advanceTimersByTime(3000));
    expect(screen.getByText("0:45 · usually about a minute")).toBeTruthy();
    expect(bar().getAttribute("aria-valuenow")).toBe("70");
  });

  it("publishes with a short moving bar and then says Posted with the link", () => {
    const view = show(post("publishing"));
    expect(steps()).toEqual(["Exporting: done", "Uploading: done", "Instagram processing: done", "Publishing: now"]);
    expect(bar().getAttribute("aria-valuenow")).toBe("95");
    expect(document.querySelector(".ig-bar-sheen")).toBeTruthy();
    expect(screen.getByText("Publishing…", { selector: ".ig-progress-detail" })).toBeTruthy();
    view.show(post("posted", {}, { permalink: "https://www.instagram.com/reel/X/" }));
    expect(steps()).toEqual(["Exporting: done", "Uploading: done", "Instagram processing: done", "Publishing: done"]);
    expect(bar().getAttribute("aria-valuenow")).toBe("100");
    expect(screen.getByText("100%")).toBeTruthy();
    expect(screen.getByText("Posted to @podcastpage")).toBeTruthy();
    expect(screen.getByRole("button", { name: "View reel" })).toBeTruthy();
    expect(document.querySelector(".ig-bar-sheen")).toBeNull();
  });

  it("goes red at the step that failed, with the reason and Retry", () => {
    show(post("failed", { fraction: 0.4, bytes_sent: 19_000_000, bytes_total: 48_000_000 }, { failed_step: "uploading", detail: "Instagram does not accept this video's format." }));
    expect(steps()).toEqual(["Exporting: done", "Uploading: failed", "Instagram processing: not yet", "Publishing: not yet"]);
    expect(document.querySelector(".ig-post.failed")).toBeTruthy();
    expect(bar().getAttribute("aria-valuenow")).toBe("49");
    expect(screen.getByText("Not posted to @podcastpage")).toBeTruthy();
    expect(screen.getByText("Instagram does not accept this video's format.")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Retry" })).toBeTruthy();
    expect(document.querySelector(".ig-bar-sheen")).toBeNull();
  });

  it("shows no bar for a post that waits, or one that failed before any step is known", () => {
    const view = show(post("queued"));
    expect(screen.queryByRole("progressbar")).toBeNull();
    view.show(post("failed", {}, { detail: "That Instagram account is not connected any more." }));
    expect(screen.queryByRole("progressbar")).toBeNull();
    expect(screen.getByText("That Instagram account is not connected any more.")).toBeTruthy();
  });

  it("keeps the same four steps, one bar and one line under it in every state, so nothing jumps from step to step", () => {
    const view = show(post("exporting", { fraction: 0.1 }));
    for (const next of [post("uploading", { fraction: 0.5 }), post("processing"), post("publishing"), post("posted"), post("failed", {}, { failed_step: "processing", detail: "x" })]) {
      view.show(next);
      expect(within(screen.getByRole("status")).getAllByRole("listitem")).toHaveLength(4);
      expect(screen.getAllByRole("progressbar")).toHaveLength(1);
      expect(document.querySelectorAll(".ig-progress-detail")).toHaveLength(1);
      expect(document.querySelectorAll(".ig-percent")).toHaveLength(1);
    }
  });
});
