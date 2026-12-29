// What the first-visit pages remember in this browser: that a new Cloud account has not been welcomed yet, and what kind of video the person
// makes (Home starts on it). Nothing here is the engine's: it is the page's own, so clearing the browser's data only asks again.

import type { ContentType } from "../bridge/types";

const PENDING = "clipkit.welcome.pending";
const KIND = "clipkit.default-kind";

function read(key: string): string | null {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
}

function write(key: string, value: string | null) {
  try {
    if (value === null) localStorage.removeItem(key);
    else localStorage.setItem(key, value);
  } catch {
    // Not remembering is fine.
  }
}

/** A new Cloud account was just made: show the welcome page once. */
export const markWelcomePending = () => write(PENDING, "1");
export const welcomePending = () => read(PENDING) === "1";
export const clearWelcomePending = () => write(PENDING, null);

/** What kind of video the person said they make, or null (Auto) when they have not said. */
export function defaultKind(): ContentType | null {
  const kind = read(KIND);
  return kind === "podcast" || kind === "gaming" ? kind : null;
}

export const setDefaultKind = (kind: ContentType | null) => write(KIND, kind);
