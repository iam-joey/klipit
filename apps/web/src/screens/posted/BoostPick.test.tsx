import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { createMockBridge } from "../../bridge/mock";
import type { BoostScenario } from "../../bridge/mockBoost";
import type { Bridge, BoostPicks } from "../../bridge/types";
import { BridgeProvider } from "../../context";
import { Posted } from "../Posted";

function open(boost: BoostScenario = "ready", patch: (bridge: Bridge) => void = () => {}, instagram: "posted" | "lessons" = "posted") {
  const bridge = createMockBridge("ready", { fast: true, freeze: true, instagram, boost });
  patch(bridge);
  render(
    <BridgeProvider bridge={bridge}>
      <Posted />
    </BridgeProvider>,
  );
  return bridge;
}

const rows = async () => within(await screen.findByRole("list", { name: "Posted reels" })).getAllByRole("listitem").filter((item) => item.classList.contains("posted-row"));
const rowFor = async (text: string) => (await rows()).find((row) => row.textContent?.includes(text))!;

describe("Best to boost now", () => {
  it("lists the best reel with why, and its Boost button opens the Boost dialog for that reel", async () => {
    open();
    const card = await screen.findByLabelText("Best to boost now");
    expect(card.textContent).toContain("You will not believe how this round ended");
    expect(card.textContent).toContain("People share it 3× more than your other reels");
    const user = userEvent.setup();
    await user.click(within(card).getByRole("button", { name: "Boost this reel" }));
    const dialog = await screen.findByRole("dialog", { name: "Boost this reel" });
    expect(dialog.textContent).toContain("You'll spend at most ₹200 over 2 days.");
  });

  it("lists two when two reels are good", async () => {
    open("ready", () => {}, "lessons");
    const card = await screen.findByLabelText("Best to boost now");
    expect(within(card).getAllByRole("button", { name: "Boost this reel" })).toHaveLength(2);
  });

  it("says none stand out when no reel qualifies", async () => {
    open("ready", (bridge) => {
      bridge.instagramBoostPicks = async () => ({ picks: [], best: [] }) satisfies BoostPicks;
    });
    const card = await screen.findByLabelText("Best to boost now");
    expect(card.textContent).toContain("None of your reels stand out yet — post more and check back");
    expect(within(card).queryByRole("button")).toBeNull();
  });

  it("is not shown before a reel has been posted", async () => {
    const bridge = createMockBridge("ready", { fast: true, freeze: true, instagram: "connected" });
    render(
      <BridgeProvider bridge={bridge}>
        <Posted />
      </BridgeProvider>,
    );
    await screen.findByText("Nothing has been posted yet.");
    expect(screen.queryByLabelText("Best to boost now")).toBeNull();
  });

  it("moves on to the next reel once the best one has been boosted", async () => {
    open();
    const user = userEvent.setup();
    const card = await screen.findByLabelText("Best to boost now");
    await user.click(within(card).getByRole("button", { name: "Boost this reel" }));
    const dialog = await screen.findByRole("dialog", { name: "Boost this reel" });
    // Setting up Boost happens in the mock at once; the form follows.
    await user.click(await within(dialog).findByRole("checkbox"));
    await user.click(within(dialog).getByRole("button", { name: /^Boost for up to/ }));
    await waitFor(() => expect(screen.queryByRole("dialog", { name: "Boost this reel" })).toBeNull());
    await waitFor(async () => expect((await rowFor("You will not believe")).textContent).toContain("Already boosted"));
    // The card moves on to the next reel (the mock calls the best one still open good).
    await waitFor(() => expect(screen.getByLabelText("Best to boost now").textContent).toContain("Kai waited"));
    expect(screen.getByLabelText("Best to boost now").textContent).not.toContain("You will not believe");
  });
});

describe("the verdict on each reel", () => {
  it("shows a chip and a reason on every reel", async () => {
    open();
    const clutch = await rowFor("You will not believe");
    expect(within(clutch).getByLabelText("Boost pick").textContent).toBe("Good to boostPeople share it 3× more than your other reels");
    expect((await rowFor("Kai waited")).textContent).toContain("Maybe");
    const fresh = await rowFor("Posted a minute ago");
    expect(fresh.textContent).toContain("Too early to tell");
    expect(fresh.textContent).toContain("Posted less than a day ago");
  });

  it("calls a reel that has a boost already boosted", async () => {
    open("boosts");
    await waitFor(async () => {
      const kai = await rowFor("Kai waited");
      expect(within(kai).getByLabelText("Boost pick").textContent).toContain("Already boosted");
    });
    // Kai (finished boost) and the 5-hour reel (running boost) are boosted; the 30-hour one had its boost rejected, so it is still a candidate.
    expect(screen.getByLabelText("Best to boost now").textContent).toContain("You will not believe");
  });

  it("shows Don't boost and Too old with their reasons", async () => {
    open("ready", (bridge) => {
      bridge.instagramBoostPicks = async () => {
        const posts = await bridge.instagramPosts();
        return {
          best: [],
          picks: posts.map((post, index) => (index === 0 ? { post_id: post.id, verdict: "dont" as const, reason: "People leave early: average watch 4 s of 38 s", score: 0.5 } : { post_id: post.id, verdict: "too_old" as const, reason: "Posted over 3 weeks ago. Boosting an old reel rarely pays", score: null })),
        };
      };
    });
    const all = (await rows()).map((row) => row.textContent ?? "");
    expect(all.some((text) => text.includes("Don't boost") && text.includes("average watch 4 s of 38 s"))).toBe(true);
    expect(all.some((text) => text.includes("Too old") && text.includes("rarely pays"))).toBe(true);
  });
});

describe("the sort toggle", () => {
  const captions = async () => (await rows()).map((row) => row.querySelector(".posted-caption")?.textContent ?? "");

  it("keeps the newest first until Best to boost is pressed, then puts the good ones first and the ones that cannot be judged last", async () => {
    open();
    const user = userEvent.setup();
    await screen.findByLabelText("Best to boost now");
    const newest = await captions();
    expect(newest[0]).toContain("Posted a minute ago");
    expect(newest[newest.length - 1]).toContain("Kai waited");
    const group = screen.getByRole("group", { name: "Sort the reels" });
    expect(within(group).getByRole("button", { name: "Newest" }).getAttribute("aria-pressed")).toBe("true");
    await user.click(within(group).getByRole("button", { name: "Best to boost" }));
    const best = await captions();
    expect(best[0]).toContain("You will not believe");
    expect(best[1]).toContain("Kai waited");
    expect(best.slice(2).join(" ")).toContain("Posted a minute ago");
    await user.click(within(group).getByRole("button", { name: "Newest" }));
    expect((await captions())[0]).toContain("Posted a minute ago");
  });
});
