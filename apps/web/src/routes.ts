// The addresses of the app's pages, and how a video or a clip is named in one. Nothing else builds or reads these strings.

import type { Screen } from "./bridge/types";

export const paths = {
  home: "/",
  signin: "/signin",
  welcome: "/welcome",
  clips: "/clips",
  posted: "/posted",
  styles: "/styles",
  settings: "/settings",
  library: "/library",
} as const;

/**
 * A video's address is `/videos/<key>`: the key is the engine's name for the video's work folder (letters, digits, `-` and `_`).
 * A video still being fetched has no key yet, so it is `/videos/job.<id>` (the dot is not in any key); the page swaps the address for
 * the key's as soon as the engine says it.
 */
export function videoPath(target: { key: string | null; jobId: number | null }): string {
  if (target.key) return `/videos/${encodeURIComponent(target.key)}`;
  return `/videos/job.${target.jobId ?? 0}`;
}

export function parseVideoId(id: string): { key: string | null; jobId: number | null } {
  const job = /^job\.(\d+)$/.exec(id);
  return job ? { key: null, jobId: Number(job[1]) } : { key: id, jobId: null };
}

/**
 * A clip's address is `/clips/<video key>.<clip id>`. A clip id is only unique inside its video (the engine's `<n>-<slug>`), and the
 * first dot never belongs to a key, so the two parts always come apart again.
 */
export const clipId = (videoKey: string, clip: string): string => `${videoKey}.${clip}`;

export function clipPath(videoKey: string, clip: string, view?: ClipView): string {
  return `/clips/${encodeURIComponent(clipId(videoKey, clip))}${view ? `?${view}=1` : ""}`;
}

/** Which part of a clip page is open beyond the preview: the Style Studio, or the Post to Instagram window. */
export type ClipView = "style" | "post";

export function parseClipId(id: string): { videoKey: string; clip: string } | null {
  const dot = id.indexOf(".");
  if (dot <= 0 || dot === id.length - 1) return null;
  return { videoKey: id.slice(0, dot), clip: id.slice(dot + 1) };
}

/** The address of a screen by name (`?screen=` on a development page opens one). */
export function screenPath(screen: Screen): string {
  switch (screen) {
    case "home":
      return paths.home;
    case "posted":
      return paths.posted;
    case "library":
      return paths.library;
    case "settings":
      return paths.settings;
    case "setup":
      return `${paths.welcome}?intro=check`;
  }
}
