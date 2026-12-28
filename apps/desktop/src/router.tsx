import type { ReactNode } from "react";
import { BrowserRouter, HashRouter } from "react-router-dom";
import { insideTheApp } from "./lib/platform";

/**
 * The one place that decides how addresses are kept. A page served by a Clipkit server, or by the dev server, has real paths
 * (`/videos/abc`): both servers answer every path that is not a file or `/api` with the app's index.html, so a refresh finds the page.
 * The desktop app's window is served from its bundle by Tauri's asset protocol, which has no such fallback that this has been checked
 * against, so there the page is kept after a `#` (`#/videos/abc`), which a refresh can always find.
 */
export function AppRouter({ children }: { children: ReactNode }) {
  return insideTheApp() ? <HashRouter>{children}</HashRouter> : <BrowserRouter>{children}</BrowserRouter>;
}
