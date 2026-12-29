import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { createMockBridge } from "../bridge/mock";
import type { InstagramScenario } from "../bridge/mockInstagram";
import type { Bridge, InstagramPost, InstagramPostStats } from "../bridge/types";
import { BridgeProvider } from "../context";
import { Posted } from "./Posted";

const now = Math.floor(Date.now() / 1000);

function open(instagram: InstagramScenario, patch: (bridge: Bridge) => void = () => {}) {
  const bridge = createMockBridge("ready", { fast: true, freeze: true, instagram });
  patch(bridge);
  const view = render(
    <BridgeProvider bridge={bridge}>
      <Posted />
    </BridgeProvider>,
  );
  return { bridge, ...view };
}

const reel = (patch: Partial<InstagramPost>): InstagramPost => ({
  id: "p1", video_key: "v", clip_id: "c1", title: "A title", account: "17841400000001", username: "podcastpage", caption: "Caption one", cover: null, share_to_feed: true, post_at: null, state: "posted", detail: null,
  cover_note: null, late_secs: null, late_closed: false, media_id: "m1", permalink: "https://www.instagram.com/reel/ONE/", attempts: 1, retry_at: null, unsure: false, created_at: now - 7200, updated_at: now - 7000, posted_at: now - 7000,
  practice: false, progress: { since: 0, fraction: null, bytes_sent: 0, bytes_total: 0 }, failed_step: null, ...patch,
});

const stats = (post_id: string, views: number | null, patch: Partial<InstagramPostStats> = {}): InstagramPostStats => ({
  post_id, media_id: "m", last_try: now - 60, thumbnail_url: null, note: null,
  snapshots: views === null ? [] : [{ taken_at: now - 120, views, reach: 800, likes: 321, comments: 12, shares: 5, saved: 40, total_interactions: 400, avg_watch_ms: 62_000, total_watch_ms: 3 * 3600_000 }],
  ...patch,
});

describe("Posted", () => {
  it("lists each posted reel newest first with the account, the caption and its numbers in plain words", async () => {
    open("connected", (bridge) => {
      bridge.instagramPosts = async () => [reel({ id: "old", caption: "The older reel", posted_at: now - 5 * 86_400, media_id: "m1" }), reel({ id: "new", caption: "The newer reel", username: "gamingpage", posted_at: now - 100_000, media_id: "m2" }), reel({ id: "failed", state: "failed", media_id: null })];
      bridge.instagramStats = async () => [stats("old", 3000), stats("new", 12_400)];
    });
    const list = await screen.findByRole("list", { name: "Posted reels" });
    const rows = within(list).getAllByRole("listitem").filter((item) => item.classList.contains("posted-row"));
    expect(rows).toHaveLength(2);
    expect(rows[0].textContent).toContain("The newer reel");
    expect(rows[0].textContent).toContain("@gamingpage");
    expect(rows[1].textContent).toContain("The older reel");
    const numbers = within(rows[0]).getByRole("list", { name: "Numbers" }).textContent!;
    expect(numbers).toContain("12.4K views");
    expect(numbers).toContain("1m 2s avg watch");
    expect(numbers).toContain("321 likes");
    expect(numbers).toContain("12 comments");
    expect(numbers).toContain("5 shares");
    expect(numbers).toContain("40 saves");
    expect(numbers).toContain("800 people reached");
    expect(numbers).toContain("3h watched in all");
  });

  it("adds up a totals row at the top", async () => {
    open("connected", (bridge) => {
      bridge.instagramPosts = async () => [reel({ id: "a", media_id: "m1" }), reel({ id: "b", media_id: "m2", posted_at: now - 9000 })];
      bridge.instagramStats = async () => [stats("a", 1000), stats("b", 2500)];
    });
    const totals = await screen.findByLabelText("Totals");
    expect(within(totals).getByText("Total views").nextSibling?.textContent).toBe("3.5K");
    expect(within(totals).getByText("Likes").nextSibling?.textContent).toBe("642");
    expect(screen.getByText("2 reels posted")).toBeTruthy();
  });

  it("says stats come a few hours after posting for a fresh reel with no numbers", async () => {
    open("connected", (bridge) => {
      bridge.instagramPosts = async () => [reel({ id: "fresh", posted_at: now - 600 })];
      bridge.instagramStats = async () => [];
    });
    expect(await screen.findByText("Stats come in a few hours after posting.")).toBeTruthy();
  });

  it("says there are no numbers for an old reel, with the reason when Instagram gave one", async () => {
    open("connected", (bridge) => {
      bridge.instagramPosts = async () => [reel({ id: "old", posted_at: now - 4 * 86_400 })];
      bridge.instagramStats = async () => [stats("old", null, { note: "Instagram had a problem on its side." })];
    });
    expect(await screen.findByText(/Instagram did not give the numbers: Instagram had a problem on its side\./)).toBeTruthy();
  });

  it("says when nothing has been posted", async () => {
    open("connected", (bridge) => {
      bridge.instagramPosts = async () => [];
    });
    expect(await screen.findByText("Nothing has been posted yet.")).toBeTruthy();
  });

  it("opens the reel on Instagram", async () => {
    const user = userEvent.setup();
    const { bridge } = open("connected", (b) => {
      b.instagramPosts = async () => [reel({})];
      b.instagramStats = async () => [stats("p1", 10)];
    });
    const openUrl = vi.spyOn(bridge, "openUrl");
    await user.click(await screen.findByRole("button", { name: "Open on Instagram" }));
    expect(openUrl).toHaveBeenCalledWith("https://www.instagram.com/reel/ONE/");
  });

  it("asks Instagram again when Refresh is pressed and shows the new numbers", async () => {
    const user = userEvent.setup();
    let views = 100;
    const { bridge } = open("connected", (b) => {
      b.instagramPosts = async () => [reel({})];
      b.instagramStats = async () => [stats("p1", views)];
      b.instagramRefreshStats = async () => ({ stats: [stats("p1", views)], round: { read: 1, failed: 0, needs_reconnect: [] } });
    });
    const refresh = vi.spyOn(bridge, "instagramRefreshStats");
    expect(await screen.findByText("100 views")).toBeTruthy();
    views = 250;
    await user.click(screen.getByRole("button", { name: "Refresh" }));
    expect(await screen.findByText("250 views")).toBeTruthy();
    expect(refresh).toHaveBeenCalledTimes(1);
  });

  it("asks to reconnect Instagram when a login cannot read the stats, and the button uses the usual connect", async () => {
    const user = userEvent.setup();
    const { bridge } = open("statsreconnect");
    const connect = vi.spyOn(bridge, "instagramConnect");
    const notice = await screen.findByText("Reconnect Instagram to see stats", { selector: ".notice-title" });
    expect(notice.parentElement!.textContent).toContain("@gamingpage");
    expect(notice.parentElement!.textContent).toContain("Posting still works");
    // The reel of the account that cannot read says so too, and the other account's reel shows numbers.
    const rows = (await screen.findAllByRole("listitem")).filter((item) => item.classList.contains("posted-row"));
    expect(rows.some((row) => row.textContent!.includes("Reconnect Instagram to see stats") && row.textContent!.includes("@gamingpage"))).toBe(true);
    expect(rows.some((row) => row.textContent!.includes("@podcastpage") && /views/.test(row.textContent!))).toBe(true);
    await user.click(within(notice.parentElement!).getByRole("button", { name: "Reconnect Instagram" }));
    expect(connect).toHaveBeenCalled();
    // Once connected again the notice is gone and the numbers are there.
    await waitFor(() => expect(screen.queryByText("Reconnect Instagram to see stats", { selector: ".notice-title" })).toBeNull(), { timeout: 3000 });
    expect(screen.getAllByText(/views/).length).toBeGreaterThan(2);
  });

  it("shows the browser mock's sample reels: one with no numbers yet because it is a minute old", async () => {
    open("posted");
    expect(await screen.findByText("Stats come in a few hours after posting.")).toBeTruthy();
    expect(screen.getAllByRole("listitem").filter((item) => item.classList.contains("posted-row"))).toHaveLength(4);
  });

  it("does not crash when the screen is left while asking", async () => {
    const { unmount } = open("posted");
    await act(async () => {});
    unmount();
  });
});
