import { withActionLog } from "../lib/log";
import { mockFromLocation } from "./mock";
import { tauriBridge } from "./tauri";
import type { Bridge } from "./types";

/** The real engine inside the app; the mock one when the page is opened in a browser. */
export function defaultBridge(): Bridge {
  const insideTheApp = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
  return insideTheApp ? withActionLog(tauriBridge) : mockFromLocation(window.location.search);
}

export type * from "./types";
