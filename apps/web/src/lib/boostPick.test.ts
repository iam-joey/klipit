import { describe, expect, it } from "vitest";
import type { BoostPick, BoostPicks, BoostVerdict, InstagramPost } from "../bridge/types";
import { pickOf, sortedPosts, VERDICT_WORDS } from "./boostPick";

const post = (id: string) => ({ id }) as InstagramPost;
const pick = (post_id: string, verdict: BoostVerdict, score: number | null = null): BoostPick => ({ post_id, verdict, reason: "x", score });

describe("the order of Best to boost", () => {
  const posts = ["a", "b", "c", "d", "e", "f", "g"].map(post);
  const picks: BoostPicks = {
    best: ["f"],
    picks: [pick("a", "too_old"), pick("b", "maybe", 1.0), pick("c", "dont", 0.5), pick("d", "maybe", 1.2), pick("e", "too_early"), pick("f", "good", 1.8), pick("g", "already_boosted")],
  };

  it("leaves the newest first alone", () => {
    expect(sortedPosts(posts, picks, "newest").map((item) => item.id)).toEqual(["a", "b", "c", "d", "e", "f", "g"]);
  });

  it("puts good, maybe (higher score first), don't boost, then the ones that cannot be judged", () => {
    expect(sortedPosts(posts, picks, "best").map((item) => item.id)).toEqual(["f", "d", "b", "c", "e", "g", "a"]);
  });

  it("keeps newest-first within a tie, and does nothing before the picks are known", () => {
    const tie: BoostPicks = { best: [], picks: [pick("a", "too_early"), pick("b", "too_early"), pick("c", "too_early")] };
    expect(sortedPosts(posts.slice(0, 3), tie, "best").map((item) => item.id)).toEqual(["a", "b", "c"]);
    expect(sortedPosts(posts, null, "best")).toBe(posts);
    expect(pickOf(null, posts[0])).toBeUndefined();
  });

  it("has words for every verdict", () => {
    expect(Object.values(VERDICT_WORDS)).toEqual(["Good to boost", "Maybe", "Don't boost", "Too early to tell", "Already boosted", "Too old"]);
  });
});
