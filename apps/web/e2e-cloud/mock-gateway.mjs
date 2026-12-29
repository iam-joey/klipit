// A small stand-in for the Cloud gateway and one user's worker, for the browser tests of the Cloud UI (e2e-cloud/).
// NOT the real gateway: it speaks the contract of docs/cloud-foundation.md (`/auth/*`, `/api/*` answering 401 JSON when signed out,
// settings with `mode: "cloud"`, a job waiting for a free slot) so that the web UI can be driven without building the Rust crates.
// Replace it with the real `clipkit-cloud` once that branch has landed. `MOCK_KIND=selfhosted` makes it act like a plain clipkit-server
// instead: no /auth routes (the page falls back to the page, as the real one does) and a token required on /api.
import { createServer } from "node:http";
import { readFileSync, existsSync, statSync } from "node:fs";
import { extname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const port = Number(process.env.MOCK_PORT ?? 47871);
const selfHosted = process.env.MOCK_KIND === "selfhosted";
const ui = resolve(fileURLToPath(new URL("../dist-web", import.meta.url)));
const INVITE = "BETA-1";
const users = new Map([["me@example.com", { id: "u1", email: "me@example.com", password: "correct horse battery" }]]);
const sessions = new Map();
const types = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".svg": "image/svg+xml", ".woff2": "font/woff2", ".png": "image/png" };

const send = (res, status, body, headers = {}) => {
  const text = typeof body === "string" ? body : JSON.stringify(body);
  res.writeHead(status, { "Content-Type": typeof body === "string" ? "text/html" : "application/json", ...headers });
  res.end(text);
};
const readBody = (req) => new Promise((done) => {
  let data = "";
  req.on("data", (chunk) => (data += chunk));
  req.on("end", () => done(data));
});
const sessionOf = (req) => {
  const match = /clipkit_session=([^;]+)/.exec(req.headers.cookie ?? "");
  return match ? sessions.get(match[1]) : undefined;
};
const steps = [["download", "Download the video"], ["transcript", "Write the transcript"], ["picking", "Pick the best moments"], ["rendering", "Make the clips"]].map(([id, label]) => ({ id, label, state: "waiting", fraction: null, minutes_left: null, note: null }));
const waitingJob = { id: 7, kind: "find", video_key: null, title: "https://youtu.be/queued", state: "running", steps, note: null, problem: null, clips_done: 0, clips_total: null, results_ready: false, waiting: null, slot_wait: { position: 2 }, started_at: 0, finished_at: null };
const settings = { mode: "cloud", setup_done: false, speech_model: null, thinking_model: null, thinking_models: {}, export_folder: null, music_folder: null, export_songs: "clean", sounds_on: false, sounds_volume: 1, swears: "show", chat_model: null, videos_at_once: "auto" };
const commands = {
  get_settings: () => settings,
  save_settings: () => null,
  choices: () => ({ layouts: [], styles: [], categories: [] }),
  list_videos: () => [],
  current_job: () => null,
  job_line: () => [waitingJob],
  app_info: () => ({ home: "/data/users/u1", models_folder: "/data/users/u1/models", videos_folder: "/data/users/u1/videos", default_export_folder: "/data/users/u1/exports" }),
  storage_usage: () => ({ total_bytes: 0, videos_bytes: 0, videos: [] }),
  chat_models: () => [],
  speech_sources: () => [],
  check_thinking: () => ({ using: null, options: [] }),
  instagram_status: () => ({ redirect_url: "", app_id: null, has_secret: false, accounts: [], practice: false, scopes: [], redirect_ok: true, redirect_problem: null, web: true }),
  instagram_posts: () => [],
  instagram_stats: () => [],
  instagram_lessons: () => ({ status: "not_enough", counted: 0, needed: 6, waiting: 0, from_first_reading: 0, lessons: [], best: null }),
  instagram_boost_picks: () => ({ picks: [], best: [] }),
  instagram_boost_status: () => ({ logged_in: false, ad_account: null, ready: false, cap: null, cap_is_default: true, most_days: 7, practice: false, scopes: [] }),
  instagram_boosts: () => [],
  music_folder_status: () => ({ folder: null, found: false, songs: 0, by_mood: [] }),
};

createServer(async (req, res) => {
  const url = new URL(req.url, "http://x");
  const path = url.pathname;
  if (path.startsWith("/auth/") && !selfHosted) {
    if (path === "/auth/me") {
      const user = sessionOf(req);
      return user ? send(res, 200, { id: user.id, email: user.email }) : send(res, 401, { code: "not_signed_in", message: "Sign in to continue." });
    }
    const body = JSON.parse((await readBody(req)) || "{}");
    if (path === "/auth/logout") {
      sessions.clear();
      return send(res, 200, {}, { "Set-Cookie": "clipkit_session=; Path=/; Max-Age=0" });
    }
    const start = (user) => {
      const id = Math.random().toString(36).slice(2);
      sessions.set(id, user);
      return send(res, 200, { id: user.id, email: user.email }, { "Set-Cookie": `clipkit_session=${id}; Path=/; HttpOnly; SameSite=Lax` });
    };
    if (path === "/auth/login") {
      const user = users.get(String(body.email).toLowerCase());
      return user && user.password === body.password ? start(user) : send(res, 401, { code: "bad_login", message: "Wrong email or password." });
    }
    if (path === "/auth/signup") {
      if (String(body.password ?? "").length < 10) return send(res, 400, { code: "weak_password", message: "Use a password of at least 10 characters." });
      if (body.invite !== INVITE) return send(res, 403, { code: "invite_required", message: "Clipkit is invite-only for now. Enter your invite code." });
      if (users.has(body.email)) return send(res, 409, { code: "exists", message: "exists" });
      const user = { id: `u${users.size + 1}`, email: body.email, password: body.password };
      users.set(body.email, user);
      return start(user);
    }
  }
  if (path.startsWith("/api/")) {
    if (selfHosted && !/Bearer tok/.test(req.headers.authorization ?? "")) return send(res, 401, { code: "not_signed_in", message: "Needs the token." });
    if (!selfHosted && !sessionOf(req)) return send(res, 401, { code: "not_signed_in", message: "Sign in to continue." });
    if (path === "/api/events") {
      res.writeHead(200, { "Content-Type": "text/event-stream", "Cache-Control": "no-cache" });
      return res.write(": hello\n\n");
    }
    if (path === "/api/upload") return send(res, 200, { path: "/data/users/u1/uploads/talk.mp4" });
    if (path === "/api/health") return send(res, 200, { ok: true });
    const name = path.replace("/api/cmd/", "");
    const answer = commands[name];
    return send(res, 200, answer ? answer() : null);
  }
  // The UI's files; any other address gets the page, as the real servers do.
  const file = join(ui, path === "/" ? "index.html" : path);
  const served = file.startsWith(ui) && existsSync(file) && statSync(file).isFile() ? file : join(ui, "index.html");
  res.writeHead(200, { "Content-Type": types[extname(served)] ?? "application/octet-stream" });
  res.end(readFileSync(served));
}).listen(port, "127.0.0.1", () => console.log(`mock ${selfHosted ? "self-hosted server" : "cloud gateway"} on ${port}`));
