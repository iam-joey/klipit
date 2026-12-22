// Starts clipkit-server for the browser tests: its own port, its own temporary CLIPKIT_HOME, a token, and the test-only fake
// model and fake speech (no paid service, no downloaded model). Stops and cleans up when Playwright stops it.
import { spawn, spawnSync } from "node:child_process";
import { copyFileSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(fileURLToPath(new URL("../../..", import.meta.url)));
const port = process.env.E2E_PORT ?? "47861";
const token = process.env.E2E_TOKEN ?? "e2e-token";
const target = process.env.CARGO_TARGET_DIR ?? join(root, "target");
const scratch = mkdtempSync(join(tmpdir(), "ckweb-e2e-"));
const home = join(scratch, "home");
mkdirSync(home, { recursive: true });

if (!process.env.E2E_SKIP_BUILD) {
  const web = spawnSync("npm", ["run", "build:web"], { cwd: join(root, "apps/desktop"), stdio: "inherit" });
  if (web.status !== 0) process.exit(web.status ?? 1);
}
// The program is built here and copied at once: several checkouts can share one target folder, and each one's build replaces
// the same file there.
const cargo = spawnSync("cargo", ["build", "-p", "clipkit-server", "--bin", "clipkit-server", "--message-format=json-render-diagnostics"], {
  cwd: root,
  stdio: ["ignore", "pipe", "inherit"],
  encoding: "utf8",
  maxBuffer: 1 << 28,
  env: { ...process.env, CARGO_TARGET_DIR: target },
});
if (cargo.status !== 0) process.exit(cargo.status ?? 1);
const built = cargo.stdout.split("\n").filter((line) => line.startsWith("{")).map((line) => JSON.parse(line)).filter((message) => message.executable).pop();
if (!built) throw new Error("cargo did not say where the server program is");
const binary = join(scratch, "clipkit-server");
copyFileSync(built.executable, binary);

// What a server of this suite runs with. A test that needs a second server (to stop and start it) reads this from `server.json`.
const serverEnv = {
  // Nothing of the person's own: no saved keys (the Keychain, the key variables), so no paid service can be reached.
  CLIPKIT_SECRET_STORE: "file",
  CLIPKIT_SECRETS_PASSPHRASE: "e2e",
  CLIPKIT_KEYCHAIN_SERVICE: "clipkit-e2e",
  DEEPGRAM_API_KEY: "",
  CLIPKIT_DEEPGRAM_API_KEY: "",
  ANTHROPIC_API_KEY: "",
  CLIPKIT_ANTHROPIC_API_KEY: "",
  // The test-only fake model and fake speech, slowed a little so that a job can be looked at while it runs.
  CLIPKIT_FAKE_PICKER: "1",
  CLIPKIT_FAKE_SPEECH: "1",
  CLIPKIT_FAKE_SLOW_MS: process.env.CLIPKIT_FAKE_SLOW_MS ?? "2500",
  CLIPKIT_LOG: process.env.CLIPKIT_LOG ?? "info",
  CLIPKIT_TOKEN: token,
};
const infoFile = join(tmpdir(), "ckweb-server.json");
writeFileSync(infoFile, JSON.stringify({ binary, ui: join(root, "apps/desktop/dist-web"), env: serverEnv }));
const child = spawn(binary, ["--port", port, "--ui", join(root, "apps/desktop/dist-web")], {
  stdio: "inherit",
  env: { ...process.env, ...serverEnv, CLIPKIT_HOME: home },
});
const stop = () => {
  child.kill("SIGTERM");
  setTimeout(() => {
    if (!process.env.E2E_KEEP) rmSync(scratch, { recursive: true, force: true });
    rmSync(infoFile, { force: true });
    process.exit(0);
  }, 500);
};
process.on("SIGTERM", stop);
process.on("SIGINT", stop);
child.on("exit", (code) => {
  if (!process.env.E2E_KEEP) rmSync(scratch, { recursive: true, force: true });
  rmSync(infoFile, { force: true });
  process.exit(code ?? 0);
});
