import { defineConfig } from "@playwright/test";

const port = process.env.FULL_PORT ?? "47880";

// The full browser test of Clipkit Cloud: the REAL gateway (`clipkit-cloud`) and real workers (`clipkit-server`), real ffmpeg, the test speech, and
// the engine's real Anthropic provider talking to a local fake of the API (e2e-full/fake-anthropic.mjs). Nothing reaches an outside service.
// `npm run test:e2e:full` (which also runs the self-hosted suite). Browsers: PLAYWRIGHT_BROWSERS_PATH, as in docs/testing-web.md.
export default defineConfig({
  testDir: "e2e-full",
  testMatch: /.*\.spec\.ts/,
  timeout: 240_000,
  expect: { timeout: 30_000 },
  // One gateway, one data folder, a story told in order: the tests run one after another.
  workers: 1,
  fullyParallel: false,
  reporter: [["list"]],
  use: { baseURL: `http://127.0.0.1:${port}`, viewport: { width: 1280, height: 860 }, trace: "retain-on-failure" },
  projects: [{ name: "chromium", use: { browserName: "chromium" } }],
  webServer: {
    command: "node e2e-full/start-cloud.mjs",
    url: `http://127.0.0.1:${port}/auth/me`,
    ignoreHTTPSErrors: true,
    reuseExistingServer: Boolean(process.env.FULL_REUSE),
    timeout: 900_000,
    stdout: "pipe",
    stderr: "pipe",
  },
});
