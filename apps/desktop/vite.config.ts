import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vitest/config";

// The product's name comes from one file at the top of the repository (app.json); see crates/engine/src/brand.rs.
const brandFile = fileURLToPath(new URL("../../app.json", import.meta.url));
const brand = JSON.parse(readFileSync(brandFile, "utf8")) as { name: string; identifier: string };

// `vite build --mode web` makes the web app (dist-web, served by the Clipkit server); the default build is the desktop app's window (dist).
export default defineConfig(({ mode }) => ({
  plugins: [
    react(),
    { name: "app-name", transformIndexHtml: (html) => html.replaceAll("%APP_NAME%", brand.name) },
  ],
  // The captions package draws the preview's captions and headline with the code the export uses (packages/captions).
  resolve: { alias: { "@captions": fileURLToPath(new URL("../../packages/captions/src", import.meta.url)) } },
  define: { __APP_NAME__: JSON.stringify(brand.name) },
  // Tauri expects a fixed port and no screen-clearing, so its own messages stay readable.
  clearScreen: false,
  // The fonts and styles of the captions package are in packages/, above this folder.
  // In development the page asks /api (commands, events, files, uploads) of the Clipkit server, which listens on 47820 by default.
  server: {
    port: 1420,
    strictPort: true,
    fs: { allow: [fileURLToPath(new URL("../..", import.meta.url))] },
    proxy: { "/api": { target: process.env.CLIPKIT_SERVER ?? "http://127.0.0.1:47820", changeOrigin: false } },
  },
  build: { target: "safari15", outDir: mode === "web" ? "dist-web" : "dist", emptyOutDir: true },
  test: { testTimeout: 20000, env: { VITE_CLIPKIT_MUSIC: "1" }, environment: "jsdom", globals: false, include: ["src/**/*.test.{ts,tsx}"], setupFiles: ["src/test-setup.ts"] },
}));
