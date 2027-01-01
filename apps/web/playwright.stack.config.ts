import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { defineConfig } from "@playwright/test";

// The whole product on this computer (scripts/dev-stack.mjs): the website, apps/api in `wrangler dev`, the real engine steps
// with fake speech, picker and yt-dlp. `npm run test:e2e:stack`, after `cargo build --release -p clipkit-step`.
// Browsers: PLAYWRIGHT_BROWSERS_PATH, as in docs/testing-web.md.

process.env.STACK_STATE ??= join(tmpdir(), `clipkit-stack-e2e-${process.pid}`);
const port = Number(process.env.STACK_PORT_BASE ?? 8940);

// A 25 minute video, which the picker reads in three parts: two clips (the fake picker's first is dropped as a teaser).
// Noise for sound (the engine finds a part of a video by its sound), and one flat dark colour for picture, so that
// anything bright in a clip was drawn on it.
const fixtures = process.env.E2E_FIXTURES ?? join(tmpdir(), "clipkit-stack-fixtures");
const video = join(fixtures, "stack-25min.mp4");
if (!existsSync(video)) {
  mkdirSync(fixtures, { recursive: true });
  execFileSync("ffmpeg", ["-nostdin", "-v", "error", "-f", "lavfi", "-i", "color=c=0x1c2b4a:size=1280x720:rate=25:duration=1500",
    "-f", "lavfi", "-i", "anoisesrc=color=pink:amplitude=0.2:seed=7:duration=1500",
    "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-c:a", "aac", "-b:a", "128k", "-shortest", video]);
}
process.env.STACK_VIDEO = video;

export default defineConfig({
  testDir: "e2e-stack",
  testMatch: "stack.spec.ts",
  timeout: 20 * 60_000,
  expect: { timeout: 30_000 },
  workers: 1,
  reporter: [["list"]],
  use: { viewport: { width: 1280, height: 860 }, trace: "retain-on-failure" },
  projects: [{ name: "chromium", use: { browserName: "chromium" } }],
  webServer: {
    command: `node ../../scripts/dev-stack.mjs --port-base ${port} --state "${process.env.STACK_STATE}" --video "${video}" --var SUMMARY_HOUR_UTC=0 --var ENGINE_CHECK_MINUTES=0.02`,
    url: `http://127.0.0.1:${port}/`,
    reuseExistingServer: !!process.env.STACK_REUSE,
    timeout: 10 * 60_000,
    stdout: "pipe",
    stderr: "pipe",
    gracefulShutdown: { signal: "SIGTERM", timeout: 10_000 },
  },
});
