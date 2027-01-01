import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { defineConfig } from "@playwright/test";

// "Edit my video" through the whole product on this computer (scripts/dev-stack.mjs), as `playwright.stack.config.ts` does for
// clips, with the editor on and a fake speech that stumbles, so that there is something to cut. `npm run test:e2e:editfull`,
// after `cargo build --release -p clipkit-step`.
// Chromium only: the session cookie is `Secure`, and WebKit does not keep one over http on localhost.

process.env.STACK_STATE ??= join(tmpdir(), `clipkit-editfull-e2e-${process.pid}`);
const port = Number(process.env.STACK_PORT_BASE ?? 8960);
process.env.STACK_PORT_BASE = String(port);

// A 70 second recording: noise for sound (the fake speech hears nothing of it) and a flat dark colour for picture, blue
// for the first half and red for the second, so that anything bright in the video was drawn on it and a part moved from the
// end to the front can be told by its colour.
const fixtures = process.env.E2E_FIXTURES ?? join(tmpdir(), "clipkit-stack-fixtures");
const video = join(fixtures, "talk-70s-blue-red.mp4");
if (!existsSync(video)) {
  mkdirSync(fixtures, { recursive: true });
  execFileSync("ffmpeg", ["-nostdin", "-v", "error", "-f", "lavfi", "-i", "color=c=0x1c2b4a:size=1280x720:rate=25:duration=35",
    "-f", "lavfi", "-i", "color=c=0x4a1c1c:size=1280x720:rate=25:duration=35",
    "-f", "lavfi", "-i", "anoisesrc=color=pink:amplitude=0.2:seed=7:duration=70",
    "-filter_complex", "[0:v][1:v]concat=n=2:v=1[v]", "-map", "[v]", "-map", "2:a",
    "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-c:a", "aac", "-b:a", "128k", "-shortest", video]);
}
process.env.STACK_VIDEO = video;

export default defineConfig({
  testDir: "e2e-stack",
  testMatch: "edit-full.spec.ts",
  timeout: 15 * 60_000,
  expect: { timeout: 60_000 },
  workers: 1,
  reporter: [["list"]],
  use: { viewport: { width: 1280, height: 860 }, trace: "retain-on-failure" },
  projects: [{ name: "chromium", use: { browserName: "chromium" } }],
  webServer: {
    command: `node ../../scripts/dev-stack.mjs --port-base ${port} --state "${process.env.STACK_STATE}" --var EDITOR_ENABLED=true --var EDIT_RENDERS=true --engine-var CLIPKIT_FAKE_SPEECH=stumbles`,
    url: `http://127.0.0.1:${port}/`,
    reuseExistingServer: !!process.env.STACK_REUSE,
    timeout: 10 * 60_000,
    stdout: "pipe",
    stderr: "pipe",
    gracefulShutdown: { signal: "SIGTERM", timeout: 10_000 },
  },
});
