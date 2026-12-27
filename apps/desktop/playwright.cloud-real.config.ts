import { defineConfig } from "@playwright/test";

// Browser test of Clipkit Cloud against the REAL gateway (`clipkit-cloud`) and real workers (`clipkit-server`) with the test fakes for the
// model and the speech (nothing is sent anywhere). `npm run test:e2e:cloud:real` after `npm run build:web` and
// `cargo build -p clipkit-cloud -p clipkit-server`. Binaries: CLIPKIT_CLOUD_BIN / CLIPKIT_SERVER_BIN (default ../../target/debug). Data folder:
// CLOUD_E2E_DATA (default a fresh folder in the system's temp). Browsers: PLAYWRIGHT_BROWSERS_PATH, as in docs/testing-web.md.
const target = process.env.CARGO_TARGET_DIR ?? "../../target";
const cloudBin = process.env.CLIPKIT_CLOUD_BIN ?? `${target}/debug/clipkit-cloud`;
const serverBin = process.env.CLIPKIT_SERVER_BIN ?? `${target}/debug/clipkit-server`;
const data = process.env.CLOUD_E2E_DATA ?? `${process.env.TMPDIR ?? "/tmp"}/clipkit-cloud-e2e`;

export default defineConfig({
  testDir: "e2e-cloud",
  testMatch: /real-gateway\.spec\.ts/,
  timeout: 120_000,
  expect: { timeout: 20_000 },
  workers: 1,
  reporter: [["list"]],
  use: { viewport: { width: 1280, height: 860 } },
  projects: [{ name: "chromium", use: { browserName: "chromium" } }],
  webServer: {
    command: `rm -rf "${data}" && ${cloudBin} --data "${data}" --ui dist-web --port 47873 --server-bin ${serverBin}`,
    url: "http://127.0.0.1:47873/auth/me",
    ignoreHTTPSErrors: true,
    reuseExistingServer: false,
    timeout: 30_000,
    env: {
      CLIPKIT_SIGNUPS: "invite",
      CLIPKIT_INVITE_CODES: process.env.CLOUD_E2E_INVITE ?? "e2e-invite",
      CLIPKIT_FAKE_PICKER: "1",
      CLIPKIT_FAKE_SPEECH: "1",
      CLIPKIT_SECRET_STORE: "env",
      PATH: process.env.PATH ?? "",
      HOME: process.env.HOME ?? "",
    },
  },
});
