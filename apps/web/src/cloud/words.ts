// The small wordings and checks the Cloud pages share.

import { minutesLeftText } from "../lib/format";

/**
 * The link as the API takes it, or null when it would not take it. The same rule as the API's `youtubeUrl`
 * (apps/api/src/jobs.ts): one video, as `watch?v=`, `youtu.be/` or `shorts/`; `/live/` and `/embed/` are not taken.
 */
export function youtubeLink(text: string): string | null {
  let typed = text.trim();
  if (/^((www|m)\.)?(youtube\.com|youtu\.be)\//i.test(typed)) typed = `https://${typed}`;
  let url: URL;
  try {
    // A link copied with `http` is the same video.
    url = new URL(typed.replace(/^http:\/\//i, "https://"));
  } catch {
    return null;
  }
  if (url.protocol !== "https:" || url.username || url.password || url.port) return null;
  let id: string | null | undefined;
  if (url.hostname === "youtu.be") id = url.pathname.slice(1);
  else if (["youtube.com", "www.youtube.com", "m.youtube.com"].includes(url.hostname)) {
    id = url.pathname === "/watch" ? url.searchParams.get("v") : /^\/shorts\/([^/]+)\/?$/.exec(url.pathname)?.[1];
  }
  return id && /^[A-Za-z0-9_-]{11}$/.test(id) ? `https://www.youtube.com/watch?v=${id}` : null;
}

/** "About 3 minutes left", from the seconds the API gives. */
export const timeLeft = (seconds: number | null): string => minutesLeftText(seconds === null ? null : seconds < 60 ? 0 : Math.ceil(seconds / 60));

/** "about 3 minutes", before a job starts. */
export function takes(seconds: number): string {
  const minutes = Math.ceil(seconds / 60);
  return seconds < 60 ? "under a minute" : `about ${minutes} ${minutes === 1 ? "minute" : "minutes"}`;
}

/** A clip's length: "0:42". */
export const clipLength = (seconds: number): string => `${Math.floor(Math.round(seconds) / 60)}:${String(Math.round(seconds) % 60).padStart(2, "0")}`;
