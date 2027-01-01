import { defineConfig, devices } from "@playwright/test";

// The editor on phones (e2e-editor/phone.spec.ts), over the Cloud website's stand-in API: `npm run test:e2e:phone`. Needs Playwright's Chromium and WebKit.
const port = process.env.E2E_PORT ?? "47882";

export default defineConfig({
  testDir: "e2e-editor",
  testMatch: "phone.spec.ts",
  outputDir: "test-results/phone",
  timeout: 120_000,
  expect: { timeout: 15_000 },
  workers: 1,
  reporter: [["list"]],
  use: { baseURL: `http://127.0.0.1:${port}`, trace: "retain-on-failure" },
  projects: ["iPhone SE (3rd gen)", "iPhone 14", "Pixel 7"].map((name) => ({ name, use: { ...devices[name] } })),
  webServer: { command: `npx vite --mode cloud --host 127.0.0.1 --port ${port}`, url: `http://127.0.0.1:${port}/`, reuseExistingServer: false },
});
