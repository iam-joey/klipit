// Starts everything the full Clipkit Cloud browser suite talks to, on 127.0.0.1 only: the fake Anthropic API, and the REAL gateway
// (`clipkit-cloud`) with REAL workers (`clipkit-server`), real ffmpeg, the test speech (CLIPKIT_FAKE_SPEECH) and the engine's real
// Anthropic provider pointed at the fake API. Builds the web UI and the two programs first (E2E_SKIP_BUILD=1 skips the web build).
// Writes `cloud-full.json` (the programs, the data folder, the fake API's address) in the system's temporary folder for the tests.
import { spawn, spawnSync } from "node:child_process";
import { copyFileSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { startFakeAnthropic } from "./fake-anthropic.mjs";

const root = resolve(fileURLToPath(new URL("../../..", import.meta.url)));
const web = join(root, "apps/web");
const port = Number(process.env.FULL_PORT ?? "47880");
const fakePort = Number(process.env.FULL_FAKE_PORT ?? "47881");
const target = process.env.CARGO_TARGET_DIR ?? join(root, "target");
const scratch = mkdtempSync(join(tmpdir(), "ckfull-e2e-"));
const data = join(scratch, "data");
mkdirSync(data, { recursive: true });

if (!process.env.E2E_SKIP_BUILD) {
  const built = spawnSync("npm", ["run", "build:web"], { cwd: web, stdio: "inherit" });
  if (built.status !== 0) process.exit(built.status ?? 1);
}
// Built here and copied at once: checkouts that share one target folder each replace the same file there.
const cargo = spawnSync("cargo", ["build", "-p", "clipkit-cloud", "--bin", "clipkit-cloud", "-p", "clipkit-server", "--bin", "clipkit-server", "--message-format=json-render-diagnostics"], {
  cwd: root,
  stdio: ["ignore", "pipe", "inherit"],
  encoding: "utf8",
  maxBuffer: 1 << 28,
  env: { ...process.env, CARGO_TARGET_DIR: target },
});
if (cargo.status !== 0) process.exit(cargo.status ?? 1);
const made = cargo.stdout.split("\n").filter((line) => line.startsWith("{")).map((line) => JSON.parse(line)).filter((message) => message.executable);
const executable = (name) => {
  const found = made.filter((message) => message.target?.name === name).pop();
  if (!found) throw new Error(`cargo did not say where ${name} is`);
  const copy = join(scratch, name);
  copyFileSync(found.executable, copy);
  return copy;
};
const cloudBin = executable("clipkit-cloud");
const serverBin = executable("clipkit-server");

const fake = await startFakeAnthropic(fakePort);
const info = { cloudBin, serverBin, data, base: `http://127.0.0.1:${port}`, fake: `http://127.0.0.1:${fakePort}`, invite: process.env.FULL_INVITE ?? "full-invite" };
writeFileSync(join(tmpdir(), "cloud-full.json"), JSON.stringify(info));

const gateway = spawn(cloudBin, ["--data", data, "--ui", join(web, "dist-web"), "--port", String(port), "--server-bin", serverBin], {
  stdio: "inherit",
  env: {
    PATH: process.env.PATH ?? "",
    HOME: process.env.HOME ?? "",
    TMPDIR: process.env.TMPDIR ?? "",
    CLIPKIT_SIGNUPS: "invite",
    CLIPKIT_INVITE_CODES: info.invite,
    // Real ffmpeg, a test transcript (nothing is sent to a speech service) and the real Anthropic provider on the fake API.
    CLIPKIT_FAKE_SPEECH: "1",
    CLIPKIT_FAKE_SLOW_MS: process.env.CLIPKIT_FAKE_SLOW_MS ?? "1500",
    CLIPKIT_ANTHROPIC_API_KEY: "sk-ant-fake-key-for-tests",
    CLIPKIT_ANTHROPIC_BASE_URL: info.fake,
    CLIPKIT_SECRET_STORE: "env",
    CLIPKIT_LOG: "info",
  },
});
const stop = () => {
  gateway.kill("SIGTERM");
  fake.close();
  setTimeout(() => {
    if (!process.env.E2E_KEEP) rmSync(scratch, { recursive: true, force: true });
    rmSync(join(tmpdir(), "cloud-full.json"), { force: true });
    process.exit(0);
  }, 800);
};
process.on("SIGTERM", stop);
process.on("SIGINT", stop);
gateway.on("exit", (code) => {
  fake.close();
  if (!process.env.E2E_KEEP) rmSync(scratch, { recursive: true, force: true });
  rmSync(join(tmpdir(), "cloud-full.json"), { force: true });
  process.exit(code ?? 0);
});
