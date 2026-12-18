// What the Posted screen says about which reel to boost: the words for each verdict and the order of the list.

import type { BoostPick, BoostPicks, BoostVerdict, InstagramPost } from "../bridge/types";

export const VERDICT_WORDS: Record<BoostVerdict, string> = {
  good: "Good to boost",
  maybe: "Maybe",
  dont: "Don't boost",
  too_early: "Too early to tell",
  already_boosted: "Already boosted",
  too_old: "Too old",
};

/** Best first: the order of "Best to boost". Reels that cannot be judged come after the ones that can. */
const ORDER: BoostVerdict[] = ["good", "maybe", "dont", "too_early", "already_boosted", "too_old"];

export type PostedSort = "newest" | "best";

export const pickOf = (picks: BoostPicks | null, post: InstagramPost): BoostPick | undefined => picks?.picks.find((pick) => pick.post_id === post.id);

/** The reels in the order asked for. `posts` come newest first; "best" keeps that order within the same verdict and score. */
export function sortedPosts(posts: InstagramPost[], picks: BoostPicks | null, sort: PostedSort): InstagramPost[] {
  if (sort === "newest" || !picks) return posts;
  const rank = (post: InstagramPost) => {
    const pick = pickOf(picks, post);
    return pick ? ORDER.indexOf(pick.verdict) : ORDER.length;
  };
  return posts
    .map((post, index) => ({ post, index }))
    .sort((a, b) => rank(a.post) - rank(b.post) || (pickOf(picks, b.post)?.score ?? 0) - (pickOf(picks, a.post)?.score ?? 0) || a.index - b.index)
    .map((item) => item.post);
}
