// apps/api on this machine, as its README runs it: a local database and bucket in a throwaway folder, its stand-in for the engine,
// Turnstile and mail, and `wrangler dev`. Started by playwright.phase1.config.ts with PHASE1_API=local. Nothing outside is reached.

import { execFileSync, spawn } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { HOST, WEB_PORT } from "./ports.ts";

const root = resolve(process.env.PHASE1_API_DIR ?? fileURLToPath(new URL("../../api", import.meta.url)));
const wrangler = join(root, "node_modules/.bin/wrangler");
const state = mkdtempSync(join(tmpdir(), "clipkit-web-api-"));
const env = { ...process.env, CI: "1", WRANGLER_SEND_METRICS: "false", CLOUDFLARE_API_TOKEN: "" };
const d1 = (...args: string[]) => execFileSync(wrangler, ["d1", ...args, "--local", "--persist-to", state], { cwd: root, env, stdio: "pipe" });

d1("migrations", "apply", "clipkit");
d1("execute", "clipkit", "--command", "INSERT INTO invites (code, max_uses) VALUES ('BETA-1', 1000)");

// The made-up settings of .dev.vars.example, the test hooks (the mailbox the tests read; no mail is sent), and the tests' site as the website.
const vars = readFileSync(join(root, ".dev.vars.example"), "utf8")
  .split("\n")
  .filter((line) => /^[A-Z0-9_]+=/.test(line) && !line.startsWith("APP_URL="))
  .map((line) => line.replace("=", ":"))
  .concat("TEST_HOOKS:1", `APP_URL:http://${HOST}:${WEB_PORT}`);

const children = [
  spawn("node", ["e2e/fake-outside.mjs"], { cwd: root, env, stdio: "inherit" }),
  spawn(wrangler, ["dev", "--port", "8787", "--ip", "127.0.0.1", "--persist-to", state, ...vars.flatMap((v) => ["--var", v])], { cwd: root, env, stdio: "inherit" }),
];

function stop(code = 0) {
  for (const child of children) child.kill("SIGTERM");
  rmSync(state, { recursive: true, force: true });
  process.exit(code);
}
process.on("SIGINT", () => stop());
process.on("SIGTERM", () => stop());
for (const child of children) child.on("exit", (code) => stop(code ?? 1));
