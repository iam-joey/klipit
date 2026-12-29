import type { ReactNode } from "react";
import { BrowserRouter } from "react-router-dom";

/**
 * The one place that decides how addresses are kept. Pages have real paths (`/videos/abc`): both servers (clipkit-server and clipkit-cloud) answer
 * every path that is not a file or `/api` with the app's index.html, so a refresh finds the page.
 */
export function AppRouter({ children }: { children: ReactNode }) {
  return <BrowserRouter>{children}</BrowserRouter>;
}
