// Proves the automatic update end to end on this Mac, with nothing published anywhere:
//
//   node scripts/test-update.mjs [--skip-build] [--port 47821]
//
// It builds the app twice, as 0.1.0 and as 0.1.1, with the update feed pointed at a small web server on this Mac (a config
// file laid over the build's; the shipped app's feed is GitHub's and nothing in the app can change it). It installs 0.1.0
// in a scratch "Applications" folder, serves 0.1.1 from the scratch feed folder, opens 0.1.0 and then watches, through
// the window's test probe (CLIPKIT_UI_PROBE, see src-tauri/src/probe.rs):
//   1. the app finds 0.1.1 by itself and downloads it (the server's log shows both requests),
//   2. its window says "Version 0.1.1 is ready." and, when "Restart to update" is pressed, the app closes and opens again,
//   3. the new window runs the new version: the installed app's Info.plist and the About line both say 0.1.1.
// The updater's signature check is the real one: the archive is signed with the real updater key.
import { execFileSync, spawn } from "node:child_process";
import { cpSync, createReadStream, existsSync, mkdirSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { brand, pause, plistVersion, repo } from "./lib.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const args = process.argv.slice(2);
const port = Number(args[args.indexOf("--port") + 1] || 47821);
const skipBuild = args.includes("--skip-build");
const root = join(repo, "work/update-test");
const [first, second] = ["0.1.0", "0.1.1"];
const out = { [first]: join(root, `build-${first}`), [second]: join(root, `build-${second}`) };
const feed = join(root, "feed");
const apps = join(root, "Applications");
const probe = join(root, "probe");
const home = join(root, "home");
const feedUrl = `http://127.0.0.1:${port}`;
const log = [];
const say = (line) => {
  log.push(line);
  console.log(line);
};

// 1. Two builds, 0.1.0 and 0.1.1, that look for updates at this Mac's server.
if (!skipBuild) {
  mkdirSync(root, { recursive: true });
  const overlay = join(root, "feed-overlay.json");
  writeFileSync(overlay, JSON.stringify({ plugins: { updater: { endpoints: [`${feedUrl}/latest.json`], dangerousInsecureTransportProtocol: true } } }));
  for (const version of [first, second]) {
    execFileSync("node", [join(here, "build-app.mjs"), "--version", version, "--config", overlay, "--out", out[version]], { stdio: "inherit" });
  }
}
for (const version of [first, second]) {
  if (!existsSync(join(out[version], `${brand.name}.app`))) throw new Error(`No ${version} build in ${out[version]}: run without --skip-build.`);
}
if (plistVersion(join(out[first], `${brand.name}.app`)) !== first || plistVersion(join(out[second], `${brand.name}.app`)) !== second) throw new Error("The builds do not carry the versions they should.");

// 2. The feed: 0.1.1's archive and a latest.json that points at this server.
rmSync(feed, { recursive: true, force: true });
mkdirSync(feed, { recursive: true });
const archive = `${brand.name}.app.tar.gz`;
cpSync(join(out[second], "update", archive), join(feed, archive));
const latest = JSON.parse(readFileSync(join(out[second], "update/latest.json"), "utf8"));
latest.platforms["darwin-aarch64"].url = `${feedUrl}/${archive}`;
writeFileSync(join(feed, "latest.json"), JSON.stringify(latest, null, 2));
const requests = [];
const server = createServer((request, response) => {
  requests.push(`${request.method} ${request.url}`);
  const file = join(feed, request.url.split("?")[0]);
  if (!file.startsWith(feed) || !existsSync(file) || statSync(file).isDirectory()) {
    response.writeHead(404).end();
    return;
  }
  response.writeHead(200, { "content-length": statSync(file).size });
  createReadStream(file).pipe(response);
});
await new Promise((done) => server.listen(port, "127.0.0.1", done));
say(`feed: ${feedUrl}/latest.json says version ${latest.version}`);

// 3. 0.1.0 is installed in a scratch Applications folder, and opened with a home of its own that is already set up.
rmSync(apps, { recursive: true, force: true });
rmSync(home, { recursive: true, force: true });
rmSync(probe, { recursive: true, force: true });
mkdirSync(apps, { recursive: true });
mkdirSync(home, { recursive: true });
writeFileSync(join(home, "settings.json"), JSON.stringify({ setup_done: true }));
const app = join(apps, `${brand.name}.app`);
execFileSync("ditto", [join(out[first], `${brand.name}.app`), app]);
say(`installed ${plistVersion(app)} at ${app}`);
const exe = join(app, "Contents/MacOS/clipkit-desktop");
const pids = () => {
  try {
    return execFileSync("pgrep", ["-f", exe], { encoding: "utf8" }).split("\n").filter(Boolean).map(Number);
  } catch {
    return [];
  }
};
spawn(exe, [], { env: { PATH: "/usr/bin:/bin", HOME: process.env.HOME, CLIPKIT_HOME: home, CLIPKIT_UI_PROBE: probe }, stdio: "ignore", detached: true }).unref();
const screen = () => (existsSync(join(probe, "screen.txt")) ? readFileSync(join(probe, "screen.txt"), "utf8") : "");
const press = (label) => writeFileSync(join(probe, "do.js"), `[...document.querySelectorAll('button')].find(b => b.textContent.trim().includes(${JSON.stringify(label)}))?.click()`);
const until = async (what, test, seconds) => {
  for (let waited = 0; waited < seconds; waited += 0.5) {
    if (test()) return;
    await pause(500);
  }
  throw new Error(`Gave up waiting for ${what}. The window said:\n${screen()}`);
};
let failed = false;
try {
  await until("the window to open", () => screen().includes("Home"), 60);
  const before = pids();
  say(`opened 0.1.0 (process ${before.join(", ")})`);

  // 4. It finds and downloads 0.1.1 by itself, a few seconds after opening.
  await until("the new version to be found and downloaded", () => screen().includes("Version 0.1.1 is ready."), 120);
  say(`the window says: "${screen().match(/Version 0\.1\.1 is ready\.[^\n]*/)?.[0]}"`);
  say(`the server was asked: ${requests.join(" | ")}`);
  if (!requests.some((request) => request.endsWith("latest.json")) || !requests.some((request) => request.endsWith(".tar.gz"))) throw new Error("The app did not fetch both the feed and the archive.");

  // 5. Restart to update: the app closes, swaps itself and opens again.
  press("Restart to update");
  await until("the old process to end", () => !before.some((pid) => pids().includes(pid)), 60);
  say("the old process ended");
  await until("the app to open again", () => pids().length > 0, 60);
  say(`opened again (process ${pids().join(", ")})`);
  await pause(3000);

  // 6. The new window runs the new version.
  rmSync(join(probe, "screen.txt"), { force: true });
  await until("the new window", () => screen().includes("Home"), 60);
  press("Settings");
  await until("Settings", () => screen().includes("About"), 30);
  const about = screen().match(/Clipkit \d+\.\d+\.\d+/)?.[0];
  say(`Settings → About says: "${about}"; the installed app's Info.plist says ${plistVersion(app)}`);
  if (about !== `Clipkit ${second}` || plistVersion(app) !== second) throw new Error("The app is not 0.1.1 after the update.");
  press("Check for updates");
  await until("the answer", () => screen().includes("You have the latest version."), 30);
  say('asking again: "You have the latest version."');
  say("PASS: 0.1.0 found 0.1.1 by itself, downloaded it, restarted and is now 0.1.1.");
} catch (error) {
  failed = true;
  say(`FAIL: ${error.message}`);
} finally {
  for (const pid of pids()) process.kill(pid);
  server.close();
  writeFileSync(join(root, "report.txt"), log.join("\n") + "\n");
}
process.exit(failed ? 1 : 0);
