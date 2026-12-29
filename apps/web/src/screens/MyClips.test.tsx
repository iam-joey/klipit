import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter } from "react-router-dom";
import { describe, expect, it } from "vitest";
import { createMockBridge } from "../bridge/mock";
import type { ClipListing, InstagramPost } from "../bridge/types";
import { BridgeProvider } from "../context";
import { arranged, postedClips } from "../lib/myClips";
import { clipPath } from "../routes";
import { MyClips } from "./MyClips";

const clip = (video_key: string, id: string, total: number, video_updated_at: number): ClipListing => ({ video_key, video_title: video_key, video_updated_at, content_type: "podcast", id, title: `${video_key} ${id}`, total, shown: total, label: "Good", category: null, preview: null, poster: null, exported: 0 });
const post = (video_key: string, clip_id: string, state: string) => ({ video_key, clip_id, state }) as unknown as InstagramPost;

describe("the order and filter of My clips", () => {
  const clips = [clip("old", "a", 9, 100), clip("new", "b", 6, 300), clip("new", "c", 8, 300), clip("mid", "d", 7, 200)];
  const titles = (list: ClipListing[]) => list.map((one) => one.title);

  it("puts the best first, or the newest video first with its best clip first", () => {
    expect(titles(arranged(clips, "best", false, new Set()))).toEqual(["old a", "new c", "mid d", "new b"]);
    expect(titles(arranged(clips, "newest", false, new Set()))).toEqual(["new c", "new b", "mid d", "old a"]);
  });

  it("leaves out the clips that were posted when asked, and counts only a post that went through", () => {
    const posted = postedClips([post("old", "a", "posted"), post("new", "b", "failed"), post("new", "c", "queued")]);
    expect([...posted]).toHaveLength(1);
    expect(titles(arranged(clips, "best", true, posted))).toEqual(["new c", "mid d", "new b"]);
  });
});

describe("My clips", () => {
  function show() {
    const bridge = createMockBridge("cards", { fast: true, freeze: true });
    render(
      <MemoryRouter>
        <BridgeProvider bridge={bridge}>
          <MyClips />
        </BridgeProvider>
      </MemoryRouter>,
    );
    return { bridge, user: userEvent.setup() };
  }
  const rows = () => within(screen.getByRole("list", { name: "Clips" })).getAllByRole("link");

  it("lists every clip of every video as a link to the clip's page", async () => {
    const { bridge } = show();
    const listed = await bridge.listClips();
    await waitFor(() => expect(rows()).toHaveLength(listed.length));
    expect(listed.length).toBeGreaterThan(3);
    expect(new Set(listed.map((one) => one.video_key)).size).toBeGreaterThan(0);
    const first = rows()[0]!;
    expect(first.getAttribute("href")).toMatch(/^\/clips\/[\w-]+\.[\w-]+$/);
  });

  it("sorts by best and by newest, and leaves out what was posted when asked", async () => {
    const { bridge, user } = show();
    const listed = await bridge.listClips();
    await waitFor(() => expect(rows()).toHaveLength(listed.length));
    const best = [...listed].sort((a, b) => b.total - a.total || b.video_updated_at - a.video_updated_at)[0]!;
    expect(rows()[0]!.getAttribute("aria-label")).toBe(best.title);
    await user.click(screen.getByRole("button", { name: "Newest" }));
    expect(screen.getByRole("button", { name: "Newest" }).getAttribute("aria-pressed")).toBe("true");
    const all = rows().length;
    await user.click(screen.getByRole("switch", { name: "Not posted yet" }));
    // Nothing was posted in the mock-up, so nothing goes.
    expect(rows()).toHaveLength(all);
  });

  it("a clip that went to Instagram is marked Posted and goes when Not posted yet is on", async () => {
    const bridge = createMockBridge("cards", { fast: true, freeze: true });
    const listed = await bridge.listClips();
    const one = listed[0]!;
    const where = clipPath(one.video_key, one.id);
    bridge.instagramPosts = async () => [post(one.video_key, one.id, "posted")];
    render(
      <MemoryRouter>
        <BridgeProvider bridge={bridge}>
          <MyClips />
        </BridgeProvider>
      </MemoryRouter>,
    );
    await waitFor(() => expect(rows()).toHaveLength(listed.length));
    await waitFor(() => expect(within(rows().find((row) => row.getAttribute("href") === where)!).getByText("Posted")).toBeTruthy());
    await userEvent.setup().click(screen.getByRole("switch", { name: "Not posted yet" }));
    expect(rows()).toHaveLength(listed.length - 1);
    expect(rows().some((row) => row.getAttribute("href") === where)).toBe(false);
  });
});
