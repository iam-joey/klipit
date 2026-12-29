/**
 * Where the screens are running. In the web build the page is served by a Clipkit server (self-hosted or Cloud), which owns the files:
 * they become uploads, downloads and typed paths. In the mock-up (`?mock`, tests, `npm run dev:web` with no server) there is no server.
 */
let web = import.meta.env.VITE_CLIPKIT_WEB === "1";

/** True when the page is served by a Clipkit server (the web build, or a dev page that found a server); false in the mock-up. */
export const isWeb = (): boolean => web;

/** Called once, where the bridge is chosen (and by tests). */
export function setWeb(on: boolean): void {
  web = on;
}

/** Where the server serves one of its app-made files from. The path is an absolute path on the server. */
export function fileUrl(path: string, download = false): string {
  return `/api/file?path=${encodeURIComponent(path)}${download ? "&download=1" : ""}`;
}

/** Adds the `v` mark that makes the window ask again for a changed file. Works on an address that already has a `?` (the web app's) and on one that has none. */
export function versioned(url: string, version: string | number): string {
  return `${url}${url.includes("?") ? "&" : "?"}v=${encodeURIComponent(String(version))}`;
}
