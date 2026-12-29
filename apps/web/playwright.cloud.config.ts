import { defineConfig } from "@playwright/test";

// Browser tests of the Cloud sign-in and trimmed screens against e2e-cloud/mock-gateway.mjs (a stand-in for the gateway, NOT the real one),
// plus the same page against a mock plain server to prove the self-hosted token flow is unchanged. `npm run test:e2e:cloud`
// (after `npm run build:web`). Browsers: PLAYWRIGHT_BROWSERS_PATH, as in docs/testing-web.md.
export default defineConfig({
  testDir: "e2e-cloud",
  testIgnore: /real-gateway\.spec\.ts/,
  timeout: 60_000,
  expect: { timeout: 10_000 },
  workers: 1,
  reporter: [["list"]],
  use: { viewport: { width: 1280, height: 860 } },
  projects: [{ name: "chromium", use: { browserName: "chromium" } }],
  webServer: [
    { command: "node e2e-cloud/mock-gateway.mjs", url: "http://127.0.0.1:47871/auth/me", ignoreHTTPSErrors: true, reuseExistingServer: false, env: { MOCK_PORT: "47871" } },
    { command: "node e2e-cloud/mock-gateway.mjs", url: "http://127.0.0.1:47872/", reuseExistingServer: false, env: { MOCK_PORT: "47872", MOCK_KIND: "selfhosted" } },
  ],
});
