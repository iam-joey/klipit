#!/usr/bin/env node
// The whole of Clipkit Cloud on this computer, with one command, no account and nothing paid:
//
//   the website (built as for Cloudflare, served with its headers, /api on the same address so that the cookie works)
//   apps/api in `wrangler dev` (local D1, R2 with its S3 endpoint, Queues)
//   the engine (deploy/modal/local.py serve: real clipkit-step processes) with fake speech, a fake picker and a fake yt-dlp
//   stand-ins for Turnstile and the mail service (the emails are caught: GET <site>/__mail?to=<address>)
//   the monitoring: the once-a-minute cron, alerts mailed to alerts@example.com, a stand-in for Sentry (GET <site>/__sentry)
//
// The bucket is wrangler's local R2, not a separate S3 server: the Worker reads uploads through its R2 binding, so the
// browser and the engine have to write into that same bucket (its S3 endpoint).
//
// Secrets are made new for each state folder. Nothing of this computer's environment is handed to the engine but where its
// programs are, so no real key can be used. See docs/integration-notes.md.

import { execFileSync, spawn } from "node:child_process";
import { createHmac, randomBytes } from "node:crypto";
import { closeSync, existsSync, mkdirSync, mkdtempSync, openSync, readFileSync, rmSync, statSync, writeFileSync, chmodSync, realpathSync } from "node:fs";
import { createServer, request as send } from "node:http";
import { tmpdir } from "node:os";
import { extname, join, resolve, sep } from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";
import { DEV, startFake } from "../apps/api/e2e/fake-outside.mjs";
import { startTimedAi } from "./dev-stack/fake_ai.mjs";

const USAGE = `node scripts/dev-stack.mjs [options]
  --port-base N     API on N+1, engine N+2, Turnstile and mail N+3, website N (default 8930)
  --state DIR       keep the database, bucket, built site and logs there (default: a temporary folder, removed on exit)
  --video FILE      what the fake yt-dlp "downloads" for every link (default: a 3 minute test video, made once)
  --skip-build      use the website already built in the state folder
  --no-engine       start no engine: something else answers on the engine's port (security suite, load test)
  --timed-ai        speech and picker answer as slowly as the real services (port N+5), for timing; see dev-stack/fake_ai.mjs
  --all-on          every feature flag on, with posting, payments and stock video answered by stand-ins inside the API
  --test-hooks      the API's local test routes (/__test/outbox, /__test/credits); no mail is sent
  --parallel N      renders at once (default 2)
  --var NAME=VALUE  set an API variable (repeatable), e.g. --var MAX_RUNNING_GLOBAL=1000
  --engine-var NAME=VALUE  set an engine variable (repeatable), e.g. --engine-var CLIPKIT_JOB_MAX_USD=0`;

const { values: options } = parseArgs({
  options: {
    "port-base": { type: "string", default: "8930" },
    state: { type: "string" },
    video: { type: "string" },
    "skip-build": { type: "boolean", default: false },
    "no-engine": { type: "boolean", default: false },
    "timed-ai": { type: "boolean", default: false },
    "test-hooks": { type: "boolean", default: false },
    "all-on": { type: "boolean", default: false },
    parallel: { type: "string", default: "2" },
    var: { type: "string", multiple: true, default: [] },
    "engine-var": { type: "string", multiple: true, default: [] },
    help: { type: "boolean", default: false },
  },
});
if (options.help) {
  console.log(USAGE);
  process.exit(0);
}

const root = fileURLToPath(new URL("..", import.meta.url));
const apiDir = join(root, "apps/api");
const webDir = join(root, "apps/web");
const target = process.env.CARGO_TARGET_DIR ?? join(root, "target");
const step = [join(target, "release/clipkit-step"), join(target, "debug/clipkit-step")].find((path) => existsSync(path));
const wrangler = join(apiDir, "node_modules/.bin/wrangler");

const base = Number(options["port-base"]);
const ports = { site: base, api: base + 1, engine: base + 2, outside: base + 3, inspector: base + 4, ai: base + 5 };
const api = `http://127.0.0.1:${ports.api}`;
const engine = `http://127.0.0.1:${ports.engine}`;
// The host name "localhost": the browser then keeps the API's Secure cookie over plain http.
const site = `http://localhost:${ports.site}`;
const s3 = `${api}/cdn-cgi/local/r2/s3`;

if (!existsSync(wrangler)) fail("apps/api has no node_modules: run `npm ci` in apps/api");
if (!options["no-engine"]) {
  if (!step) fail("clipkit-step is not built: cargo build --release -p clipkit-step");
  if (!existsSync(join(root, "packages/captions/node_modules"))) fail("run `npm ci` in packages/captions");
}

const temporary = !options.state;
const state = temporary ? mkdtempSync(join(tmpdir(), "clipkit-stack-")) : resolve(options.state);
for (const folder of ["d1", "tmp", "engine-logs"]) mkdirSync(join(state, folder), { recursive: true });

function fail(message) {
  console.error(message);
  process.exit(1);
}

/** The secrets of this state folder, made the first time. */
function secrets() {
  const file = join(state, "secrets.json");
  if (existsSync(file)) return JSON.parse(readFileSync(file, "utf8"));
  const made = Object.fromEntries(["MODAL_START_TOKEN", "ENGINE_EVENTS_SECRET", "SIGNUP_HASH_SECRET", "DELETION_NOTE_KEY", "ADMIN_SECRET"].map((name) => [name, randomBytes(32).toString("hex")]));
  writeFileSync(file, JSON.stringify(made), { mode: 0o600 });
  return made;
}
const secret = secrets();

/** A 3 minute 720p picture with noise for sound (no two stretches of it sound alike, which the engine needs to find a part). */
function fixture() {
  if (options.video) return resolve(options.video);
  const file = join(state, "fixture.mp4");
  if (!existsSync(file)) {
    execFileSync("ffmpeg", ["-nostdin", "-v", "error", "-f", "lavfi", "-i", "color=c=0x1c2b4a:size=1280x720:rate=30:duration=180",
      "-f", "lavfi", "-i", "anoisesrc=color=pink:amplitude=0.2:seed=7:duration=180",
      "-c:v", "libx264", "-preset", "veryfast", "-pix_fmt", "yuv420p", "-c:a", "aac", "-b:a", "96k", "-shortest", file]);
  }
  return file;
}
const video = fixture();

// ---- the database ----
const quiet = { ...process.env, CI: "1", WRANGLER_SEND_METRICS: "false", CLOUDFLARE_API_TOKEN: "" };
const d1 = (...args) => execFileSync(wrangler, ["d1", ...args, "--local", "--persist-to", join(state, "d1")], { cwd: apiDir, env: quiet, stdio: "pipe" });
d1("migrations", "apply", "clipkit");
d1("execute", "clipkit", "--command", "INSERT OR IGNORE INTO invites (code, max_uses) VALUES ('local-invite', 100000)");

// ---- the website ----
const dist = join(state, "site");
if (!options["skip-build"] || !existsSync(join(dist, "index.html"))) {
  console.log("building the website ...");
  execFileSync(join(webDir, "node_modules/.bin/vite"), ["build", "--mode", "cloud", "--outDir", dist, "--emptyOutDir", "--logLevel", "warn"], {
    cwd: webDir,
    stdio: "inherit",
    env: {
      ...process.env,
      // No Turnstile key: the forms send its test token, and no script of Cloudflare's is loaded. Every setting is given, so
      // that no .env file of this computer reaches the build.
      CLIPKIT_TEST_BUILD: "1",
      VITE_TURNSTILE_SITEKEY: "",
      VITE_POSTHOG_KEY: "",
      VITE_POSTHOG_HOST: "",
      VITE_SENTRY_DSN: "",
      VITE_API_BASE: "",
      VITE_FILES_ORIGIN: api,
    },
  });
}

// ---- the parts that run ----
const children = [];
let closing = false;

function run(name, command, args, more) {
  const log = openSync(join(state, `${name}.log`), "a");
  const child = spawn(command, args, { ...more, stdio: ["ignore", log, log], detached: true });
  closeSync(log);
  child.on("exit", (code) => {
    if (!closing) {
      console.error(`${name} stopped (${code}); the end of ${join(state, `${name}.log`)}:\n${readFileSync(join(state, `${name}.log`), "utf8").slice(-3000)}`);
      stop(1);
    }
  });
  children.push(child);
  return child;
}

/** The process groups of the children and of all they started: the engine gives each step a group of its own. */
function groups() {
  const rows = execFileSync("ps", ["-axo", "pid=,ppid=,pgid="]).toString().trim().split("\n").map((line) => line.trim().split(/\s+/).map(Number));
  const found = new Set(children.map((child) => child.pid));
  const all = new Set(found);
  for (const pid of all) for (const [child, parent] of rows) if (parent === pid) all.add(child);
  for (const [pid, , group] of rows) if (all.has(pid)) found.add(group);
  return found;
}

function stop(code = 0) {
  if (closing) return;
  closing = true;
  for (const group of groups()) {
    try {
      process.kill(-group, "SIGTERM");
    } catch {}
  }
  if (temporary) setTimeout(() => (rmSync(state, { recursive: true, force: true }), process.exit(code)), 1500);
  else setTimeout(() => process.exit(code), 500);
}
process.on("SIGINT", () => stop());
process.on("SIGTERM", () => stop());

const outside = await startFake({ port: ports.outside, s3, apiUrl: api });

const vars = {
  APP_URL: site,
  API_URL: api,
  R2_S3_ENDPOINT: s3,
  R2_ACCESS_KEY_ID: DEV.accessKeyId,
  R2_SECRET_ACCESS_KEY: DEV.secretAccessKey,
  MODAL_START_URL: `${engine}/start_job`,
  MODAL_PROBE_URL: `${engine}/probe`,
  MODAL_START_TOKEN: secret.MODAL_START_TOKEN,
  ENGINE_EVENTS_SECRET: secret.ENGINE_EVENTS_SECRET,
  SIGNUP_HASH_SECRET: secret.SIGNUP_HASH_SECRET,
  DELETION_NOTE_KEY: secret.DELETION_NOTE_KEY,
  ADMIN_SECRET: secret.ADMIN_SECRET,
  TURNSTILE_VERIFY_URL: `${outside.url}/turnstile`,
  // Cloudflare's published always-pass test secret.
  TURNSTILE_SECRET_KEY: "1x0000000000000000000000000000000AA",
  RESEND_API_URL: outside.url,
  RESEND_API_KEY: "local",
  ALERT_EMAIL: "alerts@example.com",
  SENTRY_DSN: `http://local@127.0.0.1:${ports.site}/__sentry/1`,
  TEST_HOOKS: options["test-hooks"] ? "1" : "0",
  MAIL_MODE: "send",
};
/** Every flag on, and made-up keys for the stand-ins of dev-stack/all_on_worker.ts. */
function everything() {
  const flags = ["EDIT_RENDERS", "EDITOR_ENABLED", "AI_EDIT_ENABLED", "BROLL_ENABLED", "FACELESS_ENABLED", "HOOKS_ENABLED", "MOTION_ENABLED",
    "PAYMENTS_ENABLED", "YOUTUBE_POST_ENABLED", "TIKTOK_POST_ENABLED", "FACEBOOK_POST_ENABLED", "FACEBOOK_COVER_ENABLED"];
  // Made from another secret of the folder, so that the same state folder always has the same ones.
  const derived = (name) => createHmac("sha256", secret.ADMIN_SECRET).update(name).digest("base64");
  return {
    ...Object.fromEntries(flags.map((name) => [name, "true"])),
    POSTING_TOKEN_KEY: derived("posting"),
    YOUTUBE_CLIENT_ID: "local", YOUTUBE_CLIENT_SECRET: "local",
    TIKTOK_CLIENT_KEY: "local", TIKTOK_CLIENT_SECRET: "local",
    FACEBOOK_APP_ID: "local", FACEBOOK_APP_SECRET: "local",
    DODO_API_URL: "https://test.dodopayments.com", DODO_API_KEY: "local", DODO_WEBHOOK_SECRET: `whsec_${derived("dodo")}`,
    DODO_PRODUCT_SMALL: "local_small", DODO_PRODUCT_MEDIUM: "local_medium", DODO_PRODUCT_LARGE: "local_large",
    PEXELS_KEY: "local",
  };
}
if (options["all-on"]) {
  Object.assign(vars, everything());
  // The picture the stand-in stock service "has".
  const broll = join(state, "broll.mp4");
  if (!existsSync(broll)) {
    execFileSync("ffmpeg", ["-nostdin", "-v", "error", "-f", "lavfi", "-i", "testsrc2=size=720x1280:rate=30:duration=6",
      "-c:v", "libx264", "-preset", "veryfast", "-pix_fmt", "yuv420p", broll]);
  }
}

/** `NAME=VALUE` options as an object. */
function named(option) {
  return Object.fromEntries(
    options[option].map((pair) => {
      const at = pair.indexOf("=");
      if (at < 1) fail(`--${option} takes NAME=VALUE, not ${pair}`);
      return [pair.slice(0, at), pair.slice(at + 1)];
    }),
  );
}
Object.assign(vars, named("var"));
const timed = options["timed-ai"] ? await startTimedAi(ports.ai, (line) => console.log(`[ai] ${line}`)) : null;
const engineVars = { ...timed?.engineVars, ...named("engine-var") };

// (The config is named: wrangler would otherwise look for one beside the other entry, and find none.)
const entry = options["all-on"] ? [join(root, "scripts/dev-stack/all_on_worker.ts"), "--config", join(apiDir, "wrangler.toml")] : [];
run("api", wrangler, ["dev", ...entry, "--test-scheduled", "--port", String(ports.api), "--ip", "127.0.0.1", "--inspector-port", String(ports.inspector),
  "--persist-to", join(state, "d1"), ...Object.entries(vars).flatMap(([name, value]) => ["--var", `${name}:${value}`])], { cwd: apiDir, env: quiet });

let engineProcess;
if (!options["no-engine"]) {
  const ytdlp = join(state, "yt-dlp");
  const quoted = (text) => `'${text.replaceAll("'", "'\\''")}'`;
  writeFileSync(ytdlp, `#!/bin/sh\nexec python3 ${quoted(join(root, "scripts/dev-stack/fake_ytdlp.py"))} --fixture ${quoted(video)} "$@"\n`);
  chmodSync(ytdlp, 0o755);
  engineProcess = run("engine", "python3", [join(root, "deploy/modal/local.py"), "--parallel", options.parallel, "--logs", join(state, "engine-logs"), "serve", "--port", String(ports.engine)], {
    cwd: root,
    env: {
      PATH: process.env.PATH,
      HOME: process.env.HOME,
      LANG: process.env.LANG ?? "en_US.UTF-8",
      TMPDIR: join(state, "tmp"),
      PYTHONUNBUFFERED: "1",
      PYTHONDONTWRITEBYTECODE: "1",
      CLIPKIT_STEP_BIN: step,
      CLIPKIT_CAPTIONS: join(root, "packages/captions"),
      CLIPKIT_YTDLP: ytdlp,
      CLIPKIT_FAKE_SPEECH: "1",
      CLIPKIT_FAKE_PICKER: "1",
      CLIPKIT_FAKE_VOICE: "1",
      CLIPKIT_FAKE_PICTURES: "1",
      CLIPKIT_STORAGE: "s3",
      CLIPKIT_S3_ENDPOINT: s3,
      CLIPKIT_S3_BUCKET: DEV.bucket,
      CLIPKIT_S3_ACCESS_KEY_ID: DEV.accessKeyId,
      CLIPKIT_S3_SECRET_ACCESS_KEY: DEV.secretAccessKey,
      CLIPKIT_S3_PATH_STYLE: "1",
      MODAL_START_TOKEN: secret.MODAL_START_TOKEN,
      CLIPKIT_CALLBACK_SECRET: secret.ENGINE_EVENTS_SECRET,
      ...engineVars,
    },
  });
}

/** The website as Cloudflare Pages serves it (its _headers), with /api and /__test passed on to the API. */
const TYPES = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".svg": "image/svg+xml", ".png": "image/png", ".woff2": "font/woff2", ".ttf": "font/ttf", ".json": "application/json" };
const rules = readFileSync(join(dist, "_headers"), "utf8");
function headersFor(path) {
  const headers = {};
  let applies = false;
  for (const line of rules.split("\n")) {
    if (!line.startsWith(" ")) applies = line === "/*" || line === path;
    else if (applies && line.trim().startsWith("! ")) delete headers[line.trim().slice(2)];
    else if (applies) headers[line.slice(0, line.indexOf(":")).trim()] = line.slice(line.indexOf(":") + 1).trim();
  }
  return headers;
}

/** What the API sent to "Sentry", as sent. */
const reports = [];

const web = createServer((request, response) => {
  const url = new URL(request.url, "http://x");
  const path = url.pathname;
  if (path === "/__mail") {
    const to = url.searchParams.get("to") ?? "";
    response.writeHead(200, { "content-type": "application/json" });
    return void response.end(JSON.stringify({ messages: outside.seen.mails.filter((mail) => mail.to === to) }));
  }
  if (path === "/__broll.mp4" && options["all-on"]) {
    const file = readFileSync(join(state, "broll.mp4"));
    response.writeHead(200, { "content-type": "video/mp4", "content-length": file.length });
    return void response.end(file);
  }
  if (path === "/__sentry" || path.startsWith("/__sentry/")) {
    let body = "";
    request.on("data", (chunk) => (body += chunk));
    return void request.on("end", () => {
      if (request.method === "POST") reports.push(body);
      response.writeHead(200, { "content-type": "application/json" });
      response.end(JSON.stringify(request.method === "POST" ? {} : { reports }));
    });
  }
  if (path.startsWith("/api/") || path.startsWith("/__test/")) {
    const headers = { ...request.headers, host: `127.0.0.1:${ports.api}` };
    // With the test hooks on, the API puts no per-address limit on an address of this range.
    if (options["test-hooks"]) headers["x-test-client-ip"] = "198.18.0.1";
    const onward = send(new URL(request.url, api), { method: request.method, headers }, (answer) => {
      response.writeHead(answer.statusCode, answer.headers);
      answer.pipe(response);
    });
    onward.on("error", () => response.writeHead(502).end());
    return void request.pipe(onward);
  }
  const file = join(dist, path);
  const found = file.startsWith(dist + sep) && path !== "/_headers" && existsSync(file) && statSync(file).isFile() ? file : join(dist, "index.html");
  response.writeHead(200, { "content-type": TYPES[extname(found)] ?? "application/octet-stream", ...headersFor(path) });
  response.end(readFileSync(found));
});

async function up(what, url) {
  for (let at = 0; at < 240; at++) {
    // Any answer is one: the engine has no GET, and says so.
    if (await fetch(url, { signal: AbortSignal.timeout(2000) }).then(() => true, () => false)) return;
    await new Promise((done) => setTimeout(done, 500));
  }
  console.error(`${what} did not start; see the logs in ${state}`);
  stop(1);
  await new Promise(() => {});
}

await up("the API", `${api}/api/health`);
if (!options["no-engine"]) await up("the engine", engine);
await new Promise((done, failed) => web.once("error", failed).listen(ports.site, "127.0.0.1", done));

// Cloudflare runs the cron every minute; `wrangler dev` does not, so it is asked to here.
const cron = () => fetch(`${api}/__scheduled?cron=*+*+*+*+*`, { signal: AbortSignal.timeout(50_000) }).catch(() => {});
void cron();
setInterval(cron, 60_000);

const info = { site, api, engine, enginePid: engineProcess?.pid, s3, state: realpathSync(state), video, invite: "local-invite", secrets: secret };
writeFileSync(join(state, "stack.json"), JSON.stringify(info, null, 2), { mode: 0o600 });
console.log(`
Clipkit Cloud is running on this computer.
  website   ${site}   (invite code: local-invite)
  emails    ${site}/__mail?to=<address>
  API       ${api}
  engine    ${options["no-engine"] ? "(none started)" : engine}
  state     ${state}   (logs, stack.json)
Ctrl-C stops it.`);
