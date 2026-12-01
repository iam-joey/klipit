// What the screens say about posting to Instagram: the words for each step, the time a post waits for, which posts of a clip to show.

import type { InstagramPost, InstagramState } from "../bridge/types";

/** Instagram takes a caption of at most this many characters. */
export const CAPTION_LIMIT = 2200;

/** A post for a later time is only sent when it is at least this many seconds ahead. */
export const SOON = 30;

const STEP_WORDS: Record<InstagramState, string> = {
  queued: "Waiting",
  exporting: "Exporting the clip",
  uploading: "Uploading to Instagram",
  processing: "Instagram is processing it",
  publishing: "Publishing",
  posted: "Posted",
  failed: "Failed",
};

/** Waiting, being worked on, or over. */
export const isOpen = (post: InstagramPost) => post.state !== "posted" && post.state !== "failed";

/** The seconds since 1970 for the value of a `datetime-local` box ("2026-12-02T15:30"), or null when it is not a time. */
export function secondsOf(local: string): number | null {
  const at = new Date(local).getTime();
  return Number.isNaN(at) ? null : Math.floor(at / 1000);
}

/** The value a `datetime-local` box takes for a time in seconds since 1970, in this Mac's own clock. */
export function localValue(seconds: number): string {
  const at = new Date(seconds * 1000);
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${at.getFullYear()}-${pad(at.getMonth() + 1)}-${pad(at.getDate())}T${pad(at.getHours())}:${pad(at.getMinutes())}`;
}

/** "Wed 3:30 PM" for this week, with the date after that. */
export function whenText(seconds: number, now = Date.now() / 1000): string {
  const at = new Date(seconds * 1000);
  const time = at.toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
  if (Math.abs(seconds - now) < 6 * 86_400) return `${at.toLocaleDateString([], { weekday: "short" })} ${time}`;
  return `${at.toLocaleDateString([], { day: "numeric", month: "short" })} ${time}`;
}

/** What a post is doing, in a few words: "Scheduled for Wed 3:30 PM", "Uploading to Instagram", "Posted". */
export function stepText(post: InstagramPost, now = Date.now() / 1000): string {
  if (post.state === "queued" && post.post_at && post.post_at > now) return `Scheduled for ${whenText(post.post_at, now)}`;
  if (post.state === "queued" && post.retry_at && post.retry_at > now) return "Waiting to try again";
  return STEP_WORDS[post.state];
}

/** The latest post of each account for each clip, newest first, so that a clip shows where it went and how each stands. */
export function latestPerAccount(posts: InstagramPost[], clip: string): InstagramPost[] {
  const latest = new Map<string, InstagramPost>();
  for (const post of posts) {
    if (post.clip_id !== clip) continue;
    const had = latest.get(post.account);
    if (!had || post.created_at > had.created_at || (post.created_at === had.created_at && post.id > had.id)) latest.set(post.account, post);
  }
  return [...latest.values()].sort((a, b) => b.created_at - a.created_at || (a.username < b.username ? -1 : 1));
}

/** A post list with one post changed or added (what an `instagram` event says). */
export function withPost(posts: InstagramPost[], post: InstagramPost): InstagramPost[] {
  return posts.some((have) => have.id === post.id) ? posts.map((have) => (have.id === post.id ? post : have)) : [...posts, post];
}
