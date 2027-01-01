import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import react from "@vitejs/plugin-react";
import { loadEnv } from "vite";
import { defineConfig } from "vitest/config";

// The product's name comes from one file at the top of the repository (app.json); see crates/engine/src/brand.rs.
const brandFile = fileURLToPath(new URL("../../app.json", import.meta.url));
const brand = JSON.parse(readFileSync(brandFile, "utf8")) as { name: string; identifier: string };

/** The origin of an address, for the Content-Security-Policy; nothing for an unset or relative one. */
const originOf = (url: string | undefined): string[] => (url && URL.canParse(url) ? [new URL(url).origin] : []);

/**
 * Cloudflare Pages' `_headers` for the Cloud website (docs/security/phase1-requirements.md, W4 and A10). Made at build time because which
 * other hosts the page may reach depends on the build's settings.
 */
export function pagesHeaders(env: Record<string, string>): string {
  // R2's S3 address for the account: uploads go there, previews and downloads come from there.
  const files = originOf(env.VITE_FILES_ORIGIN)[0] ?? "";
  const bot = "https://challenges.cloudflare.com";
  const connect = ["'self'", files, ...originOf(env.VITE_API_BASE), ...originOf(env.VITE_POSTHOG_KEY ? env.VITE_POSTHOG_HOST || "https://us.i.posthog.com" : undefined), ...originOf(env.VITE_SENTRY_DSN)];
  const csp = [
    "default-src 'self'",
    `script-src 'self' ${bot}`,
    `frame-src ${bot}`,
    `connect-src ${connect.join(" ")}`,
    `img-src 'self' data: ${files}`,
    // The API too: a stock video is looked at through it.
    `media-src ${["'self'", "blob:", files, ...originOf(env.VITE_API_BASE)].join(" ")}`,
    "style-src 'self' 'unsafe-inline'",
    "object-src 'none'",
    "base-uri 'none'",
    "form-action 'self'",
    "frame-ancestors 'none'",
  ].join("; ");
  return `/*
  Strict-Transport-Security: max-age=31536000
  X-Content-Type-Options: nosniff
  Referrer-Policy: strict-origin-when-cross-origin
  Permissions-Policy: camera=(), microphone=(), geolocation=()
  Content-Security-Policy: ${csp}

/verify
  ! Referrer-Policy
  Referrer-Policy: no-referrer

/reset
  ! Referrer-Policy
  Referrer-Policy: no-referrer
`;
}

/**
 * A Cloud website for real visitors needs the bot check's key (without it the forms send the test token) and the one storage host of its
 * account (without it the policy would have to allow anybody's). The browser tests build without them, with CLIPKIT_TEST_BUILD=1.
 */
function requireCloudSettings(env: Record<string, string>): void {
  if (process.env.CLIPKIT_TEST_BUILD === "1") return;
  const missing = [!env.VITE_TURNSTILE_SITEKEY && "VITE_TURNSTILE_SITEKEY", (originOf(env.VITE_FILES_ORIGIN).length === 0 || env.VITE_FILES_ORIGIN.includes("*")) && "VITE_FILES_ORIGIN"].filter(Boolean);
  if (missing.length) throw new Error(`build:cloud needs ${missing.join(" and ")} (docs/testing-web.md, "The Cloud website")`);
}

// `vite build --mode web` (npm run build:web) makes the web app: dist-web, served by clipkit-server and clipkit-cloud.
// `--mode cloud` (npm run build:cloud) makes the Cloud website instead: dist-cloud, for Cloudflare Pages, talking to apps/api.
export default defineConfig(({ mode }) => ({
  plugins: [
    react(),
    { name: "app-name", transformIndexHtml: (html) => html.replaceAll("%APP_NAME%", brand.name) },
    // The Cloud website is the same page with another entry.
    mode === "cloud" && { name: "cloud-entry", transformIndexHtml: { order: "pre" as const, handler: (html: string) => html.replace("/src/main.tsx", "/src/cloud/main.tsx") } },
    mode === "cloud" && {
      name: "cloud-headers",
      generateBundle() {
        const env = loadEnv(mode, fileURLToPath(new URL(".", import.meta.url)), "VITE_");
        requireCloudSettings(env);
        this.emitFile({ type: "asset" as const, fileName: "_headers", source: pagesHeaders(env) });
      },
    },
  ],
  // The captions package draws the preview's captions and headline with the code the export uses (packages/captions).
  // The editor's document and its one lowering to what the captions package draws (packages/editdoc).
  resolve: { alias: { "@captions": fileURLToPath(new URL("../../packages/captions/src", import.meta.url)), "@editdoc": fileURLToPath(new URL("../../packages/editdoc/src", import.meta.url)) } },
  define: { __APP_NAME__: JSON.stringify(brand.name) },
  // The fonts and styles of the captions package are in packages/, above this folder.
  // In development the page asks /api (commands, events, files, uploads) of the Clipkit server, which listens on 47820 by default.
  server: {
    port: 1420,
    strictPort: true,
    fs: { allow: [fileURLToPath(new URL("../..", import.meta.url))] },
    // For the Cloud website, /api is apps/api under `wrangler dev` (or `npm run mock:api`).
    proxy: { "/api": { target: mode === "cloud" ? (process.env.CLIPKIT_API ?? "http://127.0.0.1:8787") : (process.env.CLIPKIT_SERVER ?? "http://127.0.0.1:47820"), changeOrigin: false } },
  },
  build: { target: "safari15", outDir: mode === "cloud" ? "dist-cloud" : "dist-web", emptyOutDir: true },
  test: { /* Room for several long waits (src/test-setup.ts). */ testTimeout: 60_000, env: { VITE_CLIPKIT_MUSIC: "1" }, environment: "jsdom", globals: false, include: ["src/**/*.test.{ts,tsx}"], setupFiles: ["src/test-setup.ts"] },
}));
