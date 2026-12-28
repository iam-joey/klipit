/**
 * Where the screens are running. In the desktop app (and in the mock-up) the window can reach the Mac: native pickers, Finder, app updates.
 * In the web app the page is served by a Clipkit server, which owns the files: those become uploads, downloads and typed paths.
 */
let web = import.meta.env.VITE_CLIPKIT_WEB === "1";

/** True when the page is served by a Clipkit server (the web build, or a dev page that found a server). */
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

/** Whether the page is the desktop app's own window (Tauri's), not a browser's. */
export const insideTheApp = (): boolean => typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
