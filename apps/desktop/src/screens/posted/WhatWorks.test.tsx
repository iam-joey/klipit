import { render, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { createMockBridge } from "../../bridge/mock";
import type { InstagramScenario } from "../../bridge/mockInstagram";
import type { Bridge, InstagramLessons } from "../../bridge/types";
import { BridgeProvider } from "../../context";
import { Posted } from "../Posted";
import { WhatWorks } from "./WhatWorks";

const best = { post_id: "p1", title: "Kai waited", caption: "Kai waited three years.\n#podcast", username: "podcastpage", permalink: "https://www.instagram.com/reel/ONE/", posted_at: Math.floor(Date.now() / 1000) - 5 * 86_400, views: 12_400, traits: ["Hook at the start", "No music", "Podcast"] };

const ready: InstagramLessons = {
  status: "ready",
  counted: 9,
  needed: 6,
  waiting: 1,
  best,
  lessons: [
    { factor: "hook", metric: "views", text: "Clips with a hook at the start got 2.3× more views (5 vs 4 posts)", also: ["They were shared more per view, too."], ratio: 2.3, better_posts: 5, other_posts: 4 },
    { factor: "music", metric: "views", text: "Clips with music got 1.4× more views (3 vs 3 posts)", also: [], ratio: 1.4, better_posts: 3, other_posts: 3 },
  ],
};

function show(answer: InstagramLessons | (() => Promise<InstagramLessons>), instagram: InstagramScenario = "connected") {
  const bridge: Bridge = createMockBridge("ready", { fast: true, freeze: true, instagram });
  bridge.instagramLessons = typeof answer === "function" ? answer : async () => answer;
  return render(
    <BridgeProvider bridge={bridge}>
      <WhatWorks version={0} />
    </BridgeProvider>,
  );
}

describe("WhatWorks", () => {
  it("lists each lesson in plain words with what else the groups show, and the best reel with what it was like", async () => {
    show(ready);
    const lessons = await screen.findByRole("list", { name: "Lessons" });
    const items = within(lessons).getAllByRole("listitem");
    expect(items).toHaveLength(2);
    expect(items[0].textContent).toContain("Clips with a hook at the start got 2.3× more views (5 vs 4 posts)");
    expect(items[0].textContent).toContain("They were shared more per view, too.");
    expect(screen.getByText(/compared at two days after posting/).textContent).toContain("Based on 9 reels");
    const card = screen.getByLabelText("Your best reel so far");
    expect(card.textContent).toContain("Kai waited three years.");
    expect(card.textContent).toContain("@podcastpage");
    expect(card.textContent).toContain("12.4K views in its first two days");
    expect(within(within(card).getByRole("list", { name: "What it was like" })).getAllByRole("listitem").map((item) => item.textContent)).toEqual(["Hook at the start", "No music", "Podcast"]);
    expect(within(card).getByRole("button", { name: "Open on Instagram" })).toBeTruthy();
  });

  it("asks for more reels, with a count, when there is not enough to compare", async () => {
    show({ status: "not_enough", counted: 2, needed: 6, waiting: 3, lessons: [], best });
    expect(await screen.findByText("Post 4 more reels and I'll start showing what works.")).toBeTruthy();
    expect(screen.getByRole("progressbar", { name: "Reels counted so far" }).getAttribute("aria-valuenow")).toBe("33");
    expect(screen.getByText(/2 of 6 reels have had their first two days\. 3 more reels still waiting/)).toBeTruthy();
    expect(screen.queryByRole("list", { name: "Lessons" })).toBeNull();
    // The best reel still shows.
    expect(screen.getByLabelText("Your best reel so far")).toBeTruthy();
  });

  it("says 'reel' for one reel missing", async () => {
    show({ status: "not_enough", counted: 5, needed: 6, waiting: 0, lessons: [], best: null });
    expect(await screen.findByText("Post 1 more reel and I'll start showing what works.")).toBeTruthy();
    expect(screen.queryByLabelText("Your best reel so far")).toBeNull();
  });

  it("says nothing stands out when the reels are all alike", async () => {
    show({ status: "nothing_stands_out", counted: 8, needed: 6, waiting: 0, lessons: [], best });
    expect(await screen.findByText(/Nothing stands out yet/)).toBeTruthy();
  });

  it("shows nothing before a reel has been posted, and nothing when it cannot be worked out", async () => {
    const empty = show({ status: "not_enough", counted: 0, needed: 6, waiting: 0, lessons: [], best: null });
    await waitFor(() => expect(empty.container.textContent).toBe(""));
    empty.unmount();
    const broken = show(async () => {
      throw new Error("nope");
    });
    await new Promise((done) => setTimeout(done, 20));
    expect(broken.container.textContent).toBe("");
  });

  it("is at the top of the Posted screen in the mock: not enough yet for a few reels, lessons for many", async () => {
    const few = createMockBridge("ready", { fast: true, freeze: true, instagram: "posted" });
    const first = render(
      <BridgeProvider bridge={few}>
        <Posted />
      </BridgeProvider>,
    );
    expect(await screen.findByText(/more reels? and I'll start showing what works/)).toBeTruthy();
    first.unmount();
    const many = createMockBridge("ready", { fast: true, freeze: true, instagram: "lessons" });
    render(
      <BridgeProvider bridge={many}>
        <Posted />
      </BridgeProvider>,
    );
    const lessons = await screen.findByRole("list", { name: "Lessons" });
    expect(within(lessons).getAllByRole("listitem").length).toBeGreaterThan(1);
    expect(screen.getByLabelText("Your best reel so far")).toBeTruthy();
  });
});
