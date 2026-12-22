import { defineConfig } from "@playwright/test";

const port = process.env.E2E_PORT ?? "47861";

// Browser tests of the web app against the real clipkit-server (its own port and temporary home, a fake model and fake speech).
// `npm run test:e2e`. Browsers live in PLAYWRIGHT_BROWSERS_PATH (see docs/testing-web.md).
export default defineConfig({
  testDir: "e2e",
  timeout: 120_000,
  expect: { timeout: 30_000 },
  // One server, one home: the tests share it, so they run one after another.
  workers: 1,
  fullyParallel: false,
  reporter: [["list"]],
  use: { baseURL: `http://127.0.0.1:${port}`, viewport: { width: 1280, height: 860 }, trace: "retain-on-failure" },
  projects: [{ name: "chromium", use: { browserName: "chromium" } }],
  webServer: {
    command: "node e2e/start-server.mjs",
    url: `http://127.0.0.1:${port}/api/health`,
    // The health check answers 401 without the token, which is up as far as waiting goes.
    ignoreHTTPSErrors: true,
    reuseExistingServer: false,
    timeout: 600_000,
    stdout: "pipe",
    stderr: "pipe",
  },
  globalSetup: "./e2e/global-setup.ts",
});
