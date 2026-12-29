import { withActionLog } from "../lib/log";
import { setWeb } from "../lib/platform";
import { createHttpBridge } from "./http";
import { mockFromLocation } from "./mock";
import type { Bridge } from "./types";

function web(): Bridge {
  setWeb(true);
  return withActionLog(createHttpBridge());
}

/** The server's engine in the web build; the mock one when the page is opened in a browser by itself (`?mock`, tests). */
export function defaultBridge(): Bridge {
  if (import.meta.env.VITE_CLIPKIT_WEB === "1" && !new URLSearchParams(window.location.search).has("mock")) return web();
  return mockFromLocation(window.location.search);
}

/**
 * Chooses the bridge when the page opens. The web build knows at once. A plain dev page (`npm run dev:web`) asks the server's
 * `/api/health` whether one is there (through the dev proxy) and uses it, or falls back to the mock-up; `?mock` always gives the mock-up.
 */
export async function detectBridge(probe: typeof fetch = fetch): Promise<Bridge> {
  if (new URLSearchParams(window.location.search).has("mock") || import.meta.env.VITE_CLIPKIT_WEB === "1") return defaultBridge();
  try {
    const response = await probe("/api/health", { signal: AbortSignal.timeout(1500) });
    // 401 is a server that wants its token; the page then shows the token screen.
    if (response.ok ? ((await response.json()) as { ok?: boolean }).ok : response.status === 401) return web();
  } catch {
    /* no server here */
  }
  return mockFromLocation(window.location.search);
}

export type * from "./types";
