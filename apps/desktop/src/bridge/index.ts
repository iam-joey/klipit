import { withActionLog } from "../lib/log";
import { setWeb } from "../lib/platform";
import { createHttpBridge } from "./http";
import { mockFromLocation } from "./mock";
import { tauriBridge } from "./tauri";
import type { Bridge } from "./types";

const insideTheApp = () => typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

function web(): Bridge {
  setWeb(true);
  return withActionLog(createHttpBridge());
}

/** The real engine inside the desktop app; the server's engine in the web build; the mock one when the page is opened in a browser by itself. */
export function defaultBridge(): Bridge {
  if (insideTheApp()) return withActionLog(tauriBridge);
  if (import.meta.env.VITE_CLIPKIT_WEB === "1" && !new URLSearchParams(window.location.search).has("mock")) return web();
  return mockFromLocation(window.location.search);
}

/**
 * Chooses the bridge when the page opens. The desktop app and the web build know at once. A plain dev page (`npm run dev:web`) asks the server's
 * `/api/health` whether one is there (through the dev proxy) and uses it, or falls back to the mock-up; `?mock` always gives the mock-up.
 */
export async function detectBridge(probe: typeof fetch = fetch): Promise<Bridge> {
  if (insideTheApp() || new URLSearchParams(window.location.search).has("mock") || import.meta.env.VITE_CLIPKIT_WEB === "1") return defaultBridge();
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
