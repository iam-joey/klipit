import { defineConfig } from "@playwright/test";

// A smoke test of the editor (src/cloud/editor) in real browsers, over the Cloud website's stand-in API: `npm run test:e2e:editor`. Chromium unless
// `E2E_BROWSER` says `webkit` (Safari's engine), `firefox` or `all`. Browsers: PLAYWRIGHT_BROWSERS_PATH, as in docs/testing-web.md.
const port = process.env.E2E_PORT ?? "47881";
const every = ["chromium", "webkit", "firefox"] as const;
const wanted = process.env.E2E_BROWSER;
const browsers = wanted === "all" ? every : [every.find((name) => name === wanted) ?? "chromium"];

export default defineConfig({
  testDir: "e2e-editor",
  testMatch: "editor.spec.ts",
  timeout: 90_000,
  expect: { timeout: 15_000 },
  workers: 1,
  reporter: [["list"]],
  use: { baseURL: `http://127.0.0.1:${port}`, viewport: { width: 1280, height: 860 }, trace: "retain-on-failure" },
  projects: browsers.map((browserName) => ({ name: browserName, use: { browserName } })),
  webServer: { command: `npx vite --mode cloud --host 127.0.0.1 --port ${port}`, url: `http://127.0.0.1:${port}/`, reuseExistingServer: false },
});
