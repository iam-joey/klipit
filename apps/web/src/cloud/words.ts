// The small wordings and checks the Cloud pages share.

import { minutesLeftText } from "../lib/format";

/**
 * The link as the API takes it, or null when it is not one video. As the API's `youtubeUrl` (apps/api/src/jobs.ts):
 * `watch?v=`, `youtu.be/` or `shorts/`. A `/live/` link, which YouTube gives for a stream that has ended too, is also taken: what is
 * sent is its `watch?v=` form, and a stream that is still on is then said to be one.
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
    id = url.pathname === "/watch" ? url.searchParams.get("v") : /^\/(?:shorts|live)\/([^/]+)\/?$/.exec(url.pathname)?.[1];
  }
  return id && /^[A-Za-z0-9_-]{11}$/.test(id) ? `https://www.youtube.com/watch?v=${id}` : null;
}

const COPY_IT = "Open the video on YouTube, press Share, then Copy link, and paste it here.";

/** Why what was typed is not a link to one video, and what to do. Only asked when `youtubeLink` gave nothing. */
export function notALink(text: string): string {
  const typed = text.trim().toLowerCase();
  const youtube = /^(https?:\/\/)?((www|m|music)\.)?youtube\.com\//.test(typed);
  if (youtube && /youtube\.com\/(playlist|@|channel\/|c\/|user\/)/.test(typed)) return `That is a channel or a playlist, not one video. ${COPY_IT}`;
  if (!youtube && !typed.includes("youtu.be/") && /^(https?:\/\/|www\.)|^[^\s/]+\.[a-z]{2,}\//.test(typed)) return "Only YouTube links work here. For a video from somewhere else, save it to your device and upload it above.";
  return `That is not a link to a YouTube video. ${COPY_IT}`;
}

/** Videos YouTube will not give us: the file is the way round. */
const BY_FILE = ["private", "subscribers_only", "age_restricted", "geo_blocked", "blocked"];
const NEXT: Record<string, string> = {
  private: "If it is your video, make it Unlisted in YouTube and paste the link again. Or upload the video file.",
  subscribers_only: "If you have the video file, upload it instead.",
  age_restricted: "YouTube only shows it to adults who are signed in. If you have the video file, upload it instead.",
  geo_blocked: "If you have the video file, upload it instead.",
  blocked: "This happens now and then. Try the link again later, or upload the video file if you have it.",
  live_stream: "Come back when the stream has ended, then paste the link again.",
  not_found: `It may have been removed, or a part of the link is missing. ${COPY_IT}`,
};

/** For a link that could not be used: what the person can do (in place of the API's shorter words), and whether uploading the file is it. */
export function linkHelp(code: string | undefined): { fix?: string; byFile: boolean } {
  return { fix: code && Object.hasOwn(NEXT, code) ? NEXT[code] : undefined, byFile: !!code && BY_FILE.includes(code) };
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
