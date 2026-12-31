import { defineConfig } from "@playwright/test";
import { API, HOST, LOCAL_API, WEB_PORT } from "./e2e-phase1/ports.ts";

// Browser tests of the Cloud website (src/cloud) against the contract's mock API, or against apps/api:
// PHASE1_API=local starts it here as its README does; PHASE1_API_URL points at one already running.
// `npm run test:e2e:phase1`. Browsers: PLAYWRIGHT_BROWSERS_PATH, as in docs/testing-web.md.
export default defineConfig({
  testDir: "e2e-phase1",
  testMatch: "*.spec.ts",
  timeout: 120_000,
  expect: { timeout: 10_000 },
  workers: 1,
  reporter: [["list"]],
  use: { viewport: { width: 1280, height: 860 }, trace: "retain-on-failure" },
  projects: [{ name: "chromium", use: { browserName: "chromium" } }],
  webServer: [
    ...(LOCAL_API
      ? [
          {
            command: "node e2e-phase1/local-api.ts",
            url: `${API}/api/health`,
            reuseExistingServer: false,
            timeout: 120_000,
            stdout: "pipe" as const,
            stderr: "pipe" as const,
            gracefulShutdown: { signal: "SIGTERM" as const, timeout: 10_000 },
          },
        ]
      : []),
    {
      command: "node e2e-phase1/server.ts",
      url: `http://${HOST === "localhost" ? "127.0.0.1" : HOST}:${WEB_PORT}/`,
      reuseExistingServer: false,
      timeout: 180_000,
      stdout: "pipe",
      stderr: "pipe",
    },
  ],
});
