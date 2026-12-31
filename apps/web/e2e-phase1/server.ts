// The server of the Cloud website's browser tests (playwright.phase1.config.ts): it builds the site and serves it as Cloudflare Pages would
// (with its `_headers`), with `/api` answered by the contract's mock (src/bridge/cloudMock.ts), and a second origin standing in for R2
// (presigned part PUTs with CORS, clip files). Plain Node runs it.
//
// PHASE1_API_URL=http://127.0.0.1:8787 sends `/api` and `/__test` to a real local apps/api instead (see docs/testing-web.md).

import { execFileSync } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, rmSync, statSync } from "node:fs";
import { createServer, request as send, type IncomingMessage, type ServerResponse } from "node:http";
import { tmpdir } from "node:os";
import { extname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { createMockCloud } from "../src/bridge/cloudMock.ts";
import { ANALYTICS_PORT, API, FILES_PORT, POSTHOG, SENTRY_DSN, WEB_PORT } from "./ports.ts";

const root = fileURLToPath(new URL("..", import.meta.url));
const filesOrigin = `http://127.0.0.1:${FILES_PORT}`;

/** Builds the site. Every VITE_ setting is given, so that no `.env` file of the machine reaches the tests. */
function build(outDir: string, keys: Record<string, string> = {}) {
  if (!process.env.E2E_SKIP_BUILD) {
    execFileSync("npx", ["vite", "build", "--mode", "cloud", "--outDir", outDir, "--logLevel", "warn"], {
      cwd: root,
      stdio: "inherit",
      env: {
        ...process.env,
        CLIPKIT_TEST_BUILD: "1",
        VITE_API_BASE: "",
        VITE_TURNSTILE_SITEKEY: "",
        VITE_POSTHOG_KEY: "",
        VITE_POSTHOG_HOST: "",
        VITE_SENTRY_DSN: "",
        VITE_FILES_ORIGIN: API ? new URL(API).origin : filesOrigin,
        ...keys,
      },
    });
  }
  return join(root, outDir);
}

const plain = build("dist-cloud-e2e");
const measured = build("dist-cloud-e2e-analytics", { VITE_POSTHOG_KEY: "phc_test", VITE_POSTHOG_HOST: POSTHOG, VITE_SENTRY_DSN: SENTRY_DSN });

/** A two second video for every clip and a picture of it, made once. */
function clipFiles(): { video: Buffer; thumbnail: Buffer } {
  const folder = mkdtempSync(join(tmpdir(), "clipkit-e2e-"));
  const [video, thumbnail] = [join(folder, "clip.mp4"), join(folder, "clip.jpg")];
  execFileSync("ffmpeg", ["-v", "error", "-f", "lavfi", "-i", "testsrc=size=180x320:rate=15:duration=2", "-c:v", "libx264", "-pix_fmt", "yuv420p", "-movflags", "+faststart", video]);
  execFileSync("ffmpeg", ["-v", "error", "-i", video, "-frames:v", "1", thumbnail]);
  const made = { video: readFileSync(video), thumbnail: readFileSync(thumbnail) };
  rmSync(folder, { recursive: true });
  return made;
}
const clip = clipFiles();

const mock = createMockCloud({ queueMs: 5000, stepMs: 1500, partSize: 1024 * 1024, filesUrl: filesOrigin });

async function body(req: IncomingMessage): Promise<Buffer> {
  const chunks: Buffer[] = [];
  for await (const chunk of req) chunks.push(chunk as Buffer);
  return Buffer.concat(chunks);
}

const session = (req: IncomingMessage) => /(?:^|;\s*)clipkit_session=([^;]+)/.exec(req.headers.cookie ?? "")?.[1] ?? null;

async function answerApi(req: IncomingMessage, res: ServerResponse) {
  if (API) {
    const target = new URL(req.url!, API);
    // With its test hooks on, a local API puts no per-address limit on an address of this range: the suite makes many accounts.
    const onward = send(target, { method: req.method, headers: { ...req.headers, host: target.host, "x-test-client-ip": "198.18.0.1" } }, (answer) => {
      res.writeHead(answer.statusCode!, answer.headers);
      answer.pipe(res);
    });
    onward.on("error", () => res.writeHead(502).end());
    return void req.pipe(onward);
  }
  const text = (await body(req)).toString();
  const answer = mock.handle({ method: req.method!, path: req.url!, session: session(req), body: text ? JSON.parse(text) : undefined });
  const cookie =
    answer.session === undefined ? {} : { "Set-Cookie": `clipkit_session=${answer.session}; Path=/; HttpOnly; Secure; SameSite=Lax${answer.session ? "" : "; Max-Age=0"}` };
  res.writeHead(answer.status, { "Content-Type": "application/json", "Cache-Control": "no-store", ...cookie });
  res.end(JSON.stringify(answer.body));
}

const TYPES: Record<string, string> = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".svg": "image/svg+xml", ".png": "image/png", ".woff2": "font/woff2" };

/** The rules of `_headers` that fit the path: `/*` for all, then an exact path, where `! Name` takes one away. */
function headersFor(rules: string, path: string): Record<string, string> {
  const headers: Record<string, string> = {};
  let applies = false;
  for (const line of rules.split("\n")) {
    if (!line.startsWith(" ")) applies = line === "/*" || line === path;
    else if (applies && line.trim().startsWith("! ")) delete headers[line.trim().slice(2)];
    else if (applies) headers[line.slice(0, line.indexOf(":")).trim()] = line.slice(line.indexOf(":") + 1).trim();
  }
  return headers;
}

function site(dist: string) {
  const rules = readFileSync(join(dist, "_headers"), "utf8");
  return (req: IncomingMessage, res: ServerResponse) => {
    const path = new URL(req.url!, "http://x").pathname;
    if (path.startsWith("/api/") || path.startsWith("/__")) return void answerApi(req, res);
    const file = join(dist, path);
    // Any other address gets the page, as Pages does for a single-page app.
    const served = file.startsWith(dist) && path !== "/_headers" && existsSync(file) && statSync(file).isFile() ? file : join(dist, "index.html");
    res.writeHead(200, { "Content-Type": TYPES[extname(served)] ?? "application/octet-stream", ...headersFor(rules, path) });
    res.end(readFileSync(served));
  };
}

/** What stands in for R2 when the API is the mock. */
async function files(req: IncomingMessage, res: ServerResponse) {
  const cors = { "Access-Control-Allow-Origin": req.headers.origin ?? "*", "Access-Control-Allow-Methods": "PUT, GET, HEAD", "Access-Control-Allow-Headers": "Content-Type", "Access-Control-Expose-Headers": "ETag" };
  if (req.method === "OPTIONS") return void res.writeHead(204, cors).end();
  const url = new URL(req.url!, filesOrigin);
  const part = /^\/parts\/([^/]+)\/(\d+)$/.exec(url.pathname);
  if (req.method === "PUT" && part) {
    const answer = mock.putPart(part[1], Number(part[2]), (await body(req)).length);
    return void ("etag" in answer ? res.writeHead(200, { ...cors, ETag: answer.etag }).end() : res.writeHead(answer.status, cors).end());
  }
  if (url.pathname.startsWith("/clips/")) {
    const name = url.pathname.split("/").pop();
    const disposition = url.searchParams.has("download") ? { "Content-Disposition": `attachment; filename="clip-${name}"` } : {};
    const picture = url.pathname.endsWith(".jpg");
    const bytes = picture ? clip.thumbnail : clip.video;
    res.writeHead(200, { ...cors, "Content-Type": picture ? "image/jpeg" : "video/mp4", "Content-Length": bytes.length, ...disposition });
    return void res.end(bytes);
  }
  res.writeHead(404, cors).end();
}

createServer(files).listen(FILES_PORT, "127.0.0.1");
createServer(site(measured)).listen(ANALYTICS_PORT, "127.0.0.1");
createServer(site(plain)).listen(WEB_PORT, "127.0.0.1", () => console.log(`Cloud website on ${WEB_PORT}, API: ${API || "mock"}`));
