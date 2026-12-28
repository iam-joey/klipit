// The "My clips" page's ordering and filter, kept apart from the page so that they can be tested alone.

import type { ClipListing, InstagramPost } from "../bridge/types";

export type ClipSort = "best" | "newest";

/** `video_key` and the clip's id together: the one name of a clip. */
export const clipKey = (clip: Pick<ClipListing, "video_key" | "id">) => `${clip.video_key}\u0000${clip.id}`;

/** The clips that have been posted to Instagram (the post went all the way). */
export function postedClips(posts: InstagramPost[]): Set<string> {
  return new Set(posts.filter((post) => post.state === "posted").map((post) => clipKey({ video_key: post.video_key, id: post.clip_id })));
}

/** Best: by the score shown, the newer video first among equals. Newest: the most recently changed video first, the best clip first inside it. */
export function arranged(clips: ClipListing[], sort: ClipSort, notPosted: boolean, posted: Set<string>): ClipListing[] {
  const kept = notPosted ? clips.filter((clip) => !posted.has(clipKey(clip))) : [...clips];
  const best = (a: ClipListing, b: ClipListing) => b.total - a.total;
  return kept.sort(sort === "best" ? (a, b) => best(a, b) || b.video_updated_at - a.video_updated_at : (a, b) => b.video_updated_at - a.video_updated_at || best(a, b));
}
