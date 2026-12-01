// What the screens say about posting to Instagram: the words for each step, the time a post waits for, which posts of a clip to show.

import type { InstagramPost, InstagramState } from "../bridge/types";
import { formatBytes } from "./format";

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

/** The four steps a post goes through, with what each is called on the bar and how much of the whole bar it takes (they add up to 100). */
export const POST_STEPS: { state: InstagramState; label: string; weight: number }[] = [
  { state: "exporting", label: "Exporting", weight: 35 },
  { state: "uploading", label: "Uploading", weight: 35 },
  { state: "processing", label: "Instagram processing", weight: 25 },
  { state: "publishing", label: "Publishing", weight: 5 },
];

/** Where a post is on the four steps: 0 to 3 for a step it is at (or failed at), 4 once posted, null when it has not begun or the step is unknown. */
export function stepOf(post: InstagramPost): number | null {
  if (post.state === "posted") return POST_STEPS.length;
  const state = post.state === "failed" ? post.failed_step : post.state;
  const at = POST_STEPS.findIndex((step) => step.state === state);
  return at < 0 ? null : at;
}

/** How much of the whole bar is full, from 0 to 100: the steps before this one, and the part of this one that is known (none of Instagram's processing is). */
export function overallPercent(post: InstagramPost): number {
  const at = stepOf(post);
  if (at === null) return 0;
  if (at === POST_STEPS.length) return 100;
  const before = POST_STEPS.slice(0, at).reduce((sum, step) => sum + step.weight, 0);
  const fraction = Math.max(0, Math.min(1, post.progress.fraction ?? 0));
  return Math.round(before + POST_STEPS[at].weight * fraction);
}

/** Whether the step a post is at has no percentage: Instagram's processing and the publishing. The bar moves by itself there. */
export const isIndeterminate = (post: InstagramPost) => post.state === "processing" || post.state === "publishing";

/** "0:42" for 42 seconds, "12:05" for a longer wait. */
export function clockText(seconds: number): string {
  const whole = Math.max(0, Math.floor(seconds));
  return `${Math.floor(whole / 60)}:${String(whole % 60).padStart(2, "0")}`;
}

/** The short line under the bar for the step a post is at: "Exporting 42%", "Uploading 12 MB of 48 MB", "0:42 · usually about a minute". */
export function progressText(post: InstagramPost, now = Date.now() / 1000): string {
  const { fraction, bytes_sent, bytes_total, since } = post.progress;
  switch (post.state) {
    case "exporting":
      return fraction === null ? "Making the clip at full quality…" : `Making the clip at full quality · ${Math.round(fraction * 100)}%`;
    case "uploading":
      return bytes_total > 0 ? `Sending the video · ${formatBytes(bytes_sent)} of ${formatBytes(bytes_total)}` : "Sending the video to Instagram…";
    case "processing":
      return `${clockText(since > 0 ? now - since : 0)} · usually about a minute`;
    case "publishing":
      return "Publishing…";
    default:
      return "";
  }
}
