// The whole way through, over HTTP: `wrangler dev` with a local database and bucket, and fakes for everything outside.
// Sign up, confirm, upload in parts over presigned links, make clips, download them, delete the account.
import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { DEV, startFake, USAGE_USD } from "./fake-outside.mjs";

const root = fileURLToPath(new URL("..", import.meta.url));
const wrangler = join(root, "node_modules/.bin/wrangler");
const state = mkdtempSync(join(tmpdir(), "clipkit-api-e2e-"));
const port = Number(process.env.E2E_PORT ?? 8897);
const api = `http://127.0.0.1:${port}`;
const app = "http://localhost:5173";
const s3 = `${api}/cdn-cgi/local/r2/s3`;
const environment = { ...process.env, CI: "1", WRANGLER_SEND_METRICS: "false", CLOUDFLARE_API_TOKEN: "" };

const d1 = (...args) => execFileSync(wrangler, ["d1", ...args, "--local", "--persist-to", state], { cwd: root, env: environment, stdio: "pipe" });
d1("migrations", "apply", "clipkit");
d1("execute", "clipkit", "--command", "INSERT INTO invites (code, max_uses) VALUES ('e2e-invite', 1)");

const fake = await startFake({ port: port + 1, s3, apiUrl: api, log: process.env.E2E_LOG ? console.log : undefined });
const vars = {
  APP_URL: app,
  API_URL: api,
  R2_S3_ENDPOINT: s3,
  R2_ACCESS_KEY_ID: DEV.accessKeyId,
  R2_SECRET_ACCESS_KEY: DEV.secretAccessKey,
  MODAL_START_URL: `${fake.url}/start_job`,
  MODAL_PROBE_URL: `${fake.url}/probe`,
  MODAL_START_TOKEN: DEV.token,
  ENGINE_EVENTS_SECRET: DEV.secret,
  SIGNUP_HASH_SECRET: "local-made-up-signup-secret-000000",
  DELETION_NOTE_KEY: "local-made-up-deletion-note-key-0000",
  TURNSTILE_VERIFY_URL: `${fake.url}/turnstile`,
  // Cloudflare's published always-pass test secret.
  TURNSTILE_SECRET_KEY: "1x0000000000000000000000000000000AA",
  RESEND_API_URL: fake.url,
  RESEND_API_KEY: "local",
  TEST_HOOKS: "0",
  MAIL_MODE: "send",
  EDITOR_ENABLED: "true",
};
const output = [];
const dev = spawn(
  wrangler,
  ["dev", "--port", String(port), "--ip", "127.0.0.1", "--inspector-port", String(port + 2), "--persist-to", state,
    ...Object.entries(vars).flatMap(([name, value]) => ["--var", `${name}:${value}`])],
  { cwd: root, env: environment, stdio: ["ignore", "pipe", "pipe"], detached: true },
);
for (const stream of [dev.stdout, dev.stderr]) stream.on("data", (chunk) => output.push(chunk.toString()));

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
let cookie = "";
async function call(method, path, body, expected = 200) {
  const response = await fetch(api + path, {
    method,
    headers: { origin: app, ...(cookie && { cookie }), ...(body !== undefined && { "content-type": "application/json" }) },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  const answer = await response.json();
  assert.equal(response.status, expected, `${method} ${path}: ${response.status} ${JSON.stringify(answer)}`);
  const set = response.headers.get("set-cookie");
  if (set) cookie = set.split(";")[0];
  return answer;
}

try {
  for (let at = 0; ; at++) {
    const up = await fetch(`${api}/api/health`).then((response) => response.ok, () => false);
    if (up) break;
    assert.ok(at < 120, "wrangler dev did not start");
    await sleep(500);
  }
  const email = "e2e@example.com";
  const password = "correct horse battery";
  await call("POST", "/api/auth/signup", { email, password, invite: "e2e-invite", turnstile: "token" });
  const token = /verify#token=([0-9a-f]+)/.exec(fake.seen.mails.at(-1).text)[1];
  await call("POST", "/api/auth/verify", { token, password });
  await call("POST", "/api/auth/signin", { email, password });
  assert.equal((await call("GET", "/api/credits")).balance, 100);
  console.log("ok  sign up, confirm, sign in");

  // Ten minutes, as the fake probe says: (10 / 60 x 0.50 + 0.04) x 300, rounded up.
  const link = { source: { type: "youtube", url: "https://youtu.be/dQw4w9WgXcQ" } };
  assert.equal((await call("POST", "/api/jobs/estimate", link)).credits, 37);
  console.log("ok  a link priced by its real length");

  const file = new Uint8Array(20 * 1024 * 1024).map((_, at) => at % 251);
  file.set([0, 0, 0, 24, ...new TextEncoder().encode("ftypisom")]);
  const plan = await call("POST", "/api/uploads", { name: "talk.mp4", size: file.length, type: "video/mp4" });
  assert.equal(plan.parts.length, 2);
  const put = (url, body) => fetch(url, { method: "PUT", headers: { origin: app }, body });
  // A part that is not the size that was signed is refused.
  assert.notEqual((await put(plan.parts[1].url, file.slice(0, 1000))).status, 200);
  const parts = [];
  for (const { n, url } of plan.parts) {
    const response = await put(url, file.slice((n - 1) * plan.partSize, n * plan.partSize));
    assert.equal(response.status, 200, await response.text());
    parts.push({ n, etag: response.headers.get("etag") });
  }
  await call("POST", `/api/uploads/${plan.uploadId}/complete`, { parts });
  console.log("ok  upload in two parts over presigned links");

  const request = { source: { type: "upload", key: plan.key }, options: { contentType: "auto", language: "auto", maxClips: 2 } };
  const { credits } = await call("POST", "/api/jobs/estimate", request);
  const { jobId } = await call("POST", "/api/jobs", request);
  let job;
  for (let at = 0; job?.status !== "done"; at++) {
    assert.deepEqual(fake.seen.errors, []);
    assert.ok(at < 100, `the job did not finish: ${JSON.stringify(job)}`);
    await sleep(200);
    job = await call("GET", `/api/jobs/${jobId}`);
  }
  assert.equal(job.clips.length, 2);
  assert.ok(job.steps.every((step) => step.state === "done"));
  console.log(`ok  job done (${credits} credits held)`);

  const [clip] = job.clips;
  const watched = await fetch(clip.previewUrl);
  assert.equal(watched.status, 200);
  assert.deepEqual(new Uint8Array(await watched.arrayBuffer()), file.slice(0, 64 * 1024));
  const saved = await fetch(clip.downloadUrl);
  assert.equal(saved.status, 200);
  await saved.body.cancel();
  // The local bucket ignores response-content-disposition; that it saves the file is to be seen on the real R2.
  assert.match(new URL(clip.downloadUrl).searchParams.get("response-content-disposition"), /^attachment; filename="clip-1\.mp4"$/);
  assert.ok((await fetch(clip.previewUrl.split("?")[0])).status >= 400, "a link without its signature must not work");
  assert.ok((await fetch(clip.previewUrl.replace("1.mp4", "2.mp4"))).status >= 400, "a signature is for one file only");
  const charged = Math.ceil(USAGE_USD * 3 * 100 - 1e-9);
  const after = await call("GET", "/api/credits");
  assert.deepEqual([after.balance, after.held], [100 - charged, 0]);
  console.log(`ok  clips downloaded, ${charged} credits charged`);

  // A logo, over its presigned link: the kind and the size are signed into it.
  const logo = Buffer.from("iVBORw0KGgoAAAANSUhEUgAAACAAAAAgCAIAAAD8GO2jAAAAKElEQVR42u3NsQkAAAgDsJ7v1/YKByGQPdnJqQgEAoFAIBAIBIIvQQH0ARxbIqZtKAAAAABJRU5ErkJggg==", "base64");
  const announced = await call("POST", "/api/brand/logo", { type: "image/png", size: logo.length });
  const send = (body, type) => fetch(announced.url, { method: "PUT", headers: { origin: app, "content-type": type }, body });
  assert.notEqual((await send(logo, "text/html")).status, 200);
  assert.notEqual((await send(logo.subarray(1), "image/png")).status, 200);
  assert.equal((await send(logo, "image/png")).status, 200);
  const kit = await call("POST", "/api/brand/logo/complete", {});
  assert.deepEqual([kit.logo.type, kit.logo.width, kit.logo.height], ["image/png", 32, 32]);
  const shown = await fetch(kit.logo.url);
  assert.equal(shown.headers.get("content-type"), "image/png");
  assert.deepEqual(Buffer.from(await shown.arrayBuffer()), logo);
  console.log("ok  logo uploaded, looked at and served back");

  await call("DELETE", "/api/me", { password });
  assert.ok((await fetch(clip.previewUrl)).status >= 400, "the files must be gone");
  console.log("ok  account and files deleted");
} catch (error) {
  console.error(output.join("").slice(-4000));
  throw error;
} finally {
  process.kill(-dev.pid);
  fake.close();
  rmSync(state, { recursive: true, force: true });
}
