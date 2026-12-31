// The small wordings and checks the Cloud pages share.

import { minutesLeftText } from "../lib/format";

/** The link as the API should get it, or null when it is not a link to one YouTube video. */
export function youtubeLink(text: string): string | null {
  const typed = text.trim();
  if (!typed) return null;
  let url: URL;
  try {
    url = new URL(/^https?:\/\//i.test(typed) ? typed : `https://${typed}`);
  } catch {
    return null;
  }
  const host = url.hostname.replace(/^(www|m|music)\./, "");
  const video =
    host === "youtu.be" ? url.pathname.slice(1) : host === "youtube.com" ? (url.pathname === "/watch" ? url.searchParams.get("v") : /^\/(?:shorts|live|embed)\/([^/]+)/.exec(url.pathname)?.[1]) : null;
  return video && /^[\w-]{3,}$/.test(video) ? url.href : null;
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
