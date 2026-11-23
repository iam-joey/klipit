// The nearest thing to a Mac with nothing on it, without another Mac: installs the app from the .dmg the way a person
// does, and runs it with nothing of this Mac's in its way.
//
//   node scripts/clean-mac-test.mjs [--dmg <file.dmg>] [--video <link>] [--no-video]
//
//   1. mounts the .dmg, checks its window (the app and the Applications shortcut), copies the app out of it into a scratch
//      Applications folder (what dragging does) and unmounts it;
//   2. gives the app a brand-new home folder (HOME and CLIPKIT_HOME), a bare environment (`env -i`, PATH with nothing but the
//      system's own folders) and CLIPKIT_BUNDLED_ONLY=1 (no program from this Mac's Homebrew or anywhere else is used);
//      the only things of this Mac's it is given are Claude Code and its sign-in (with the Keychain it is kept in), which the app is meant to use;
//   3. runs `--self-check`: every program inside is found in the app and starts;
//   4. opens the app: the window shows the first-launch Setup;
//   5. unless --no-video: makes the speech model available (copied from the development home: downloading it is a
//      first-use step the app offers itself), then, through the app's own engine, runs one short podcast from its link to
//      finished clips (download with the app's yt-dlp, transcript with its whisper-cli, picking with Claude Code, layouts,
//      captions drawn by its Node, previews with its ffmpeg) and exports the best clip as a finished 1080 x 1920 MP4.
//
// A real second macOS user account is the better test; it needs the account's password, so it is a morning step (RELEASING.md).
import { execFileSync, spawn, spawnSync } from "node:child_process";
import { constants, cpSync, existsSync, mkdirSync, readdirSync, readFileSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { bareEnv, brand, pause, repo } from "./lib.mjs";

const args = process.argv.slice(2);
const flag = (name, fallback) => (args.includes(name) ? args[args.indexOf(name) + 1] : fallback);
const dmg = flag("--dmg", join(repo, "work/app", `${brand.name}.dmg`));
const video = flag("--video", "https://www.youtube.com/watch?v=z08stOX8qes");
const withVideo = !args.includes("--no-video");
const root = join(repo, "work/clean-mac");
const mount = join(root, "mount");
const apps = join(root, "Applications");
const userHome = join(root, "home");
const clipkitHome = join(root, "clipkit-home");
const probe = join(root, "probe");
const log = [];
const say = (line) => {
  log.push(line);
  console.log(line);
};
const check = (what, ok, detail = "") => {
  say(`${ok ? "ok  " : "FAIL"} ${what}${ok ? "" : ` ${detail}`}`);
  if (!ok) throw new Error(`${what} ${detail}`);
};

// A brand-new home. Claude Code is the one thing let in: its program and its sign-in (the Keychain holds the rest).
const real = process.env.HOME;
// USER and LOGNAME are who is signed in to the Mac, which is where Claude Code finds its sign-in in the Keychain.
const bare = { HOME: userHome, USER: process.env.USER, LOGNAME: process.env.USER, PATH: "/usr/bin:/bin", CLIPKIT_HOME: clipkitHome, CLIPKIT_BUNDLED_ONLY: "1", CLIPKIT_NO_UPDATE_CHECK: "1", CLIPKIT_UI_PROBE: probe };
const run = (command, commandArgs, env = bare) => spawnSync("/usr/bin/env", [...bareEnv(env), command, ...commandArgs], { encoding: "utf8" });

let app;
const sqlite = (sql) => execFileSync("sqlite3", [join(clipkitHome, "library.db"), sql], { encoding: "utf8" }).trim();
const screen = () => (existsSync(join(probe, "screen.txt")) ? readFileSync(join(probe, "screen.txt"), "utf8") : "");
const doJs = (code) => writeFileSync(join(probe, "do.js"), code);
const until = async (what, test, seconds) => {
  for (let waited = 0; waited < seconds; waited += 1) {
    if (test()) return;
    await pause(1000);
  }
  throw new Error(`Gave up waiting for ${what}. The window said:\n${screen()}`);
};
let failed = false;
try {
  rmSync(root, { recursive: true, force: true });
  for (const folder of [mount, apps, userHome, clipkitHome, probe]) mkdirSync(folder, { recursive: true });

  // 1. The installer, as a person uses it.
  execFileSync("hdiutil", ["attach", "-nobrowse", "-readonly", "-mountpoint", mount, dmg], { stdio: "ignore" });
  try {
    const items = readdirSync(mount);
    check("the .dmg window holds the app and the Applications shortcut", items.includes(`${brand.name}.app`) && items.includes("Applications"), items.join(", "));
    check("the .dmg's window layout is saved", existsSync(join(mount, ".DS_Store")) && existsSync(join(mount, ".background.png")));
    execFileSync("ditto", [join(mount, `${brand.name}.app`), join(apps, `${brand.name}.app`)]);
  } finally {
    execFileSync("hdiutil", ["detach", mount], { stdio: "ignore" });
  }
  app = join(apps, `${brand.name}.app`);
  execFileSync("codesign", ["--verify", "--deep", "--strict", app]);
  say(`installed ${app} from ${dmg} (signature intact after the copy)`);

  // 2. Claude Code only.
  // (The Keychain folder is shared because that is where Claude Code's sign-in, and the person's own speech key, are kept.)
mkdirSync(join(userHome, "Library"));
for (const name of [".claude", ".claude.json", ".local", "Library/Keychains"]) if (existsSync(join(real, name))) symlinkSync(join(real, name), join(userHome, name));
  say(`new home ${userHome}, CLIPKIT_HOME ${clipkitHome}, env -i, PATH=${bare.PATH}, CLIPKIT_BUNDLED_ONLY=1; Claude Code and the Keychain are shared`);
  const exe = join(app, "Contents/MacOS/clipkit-desktop");

  // 3. Self-check.
  const self = run(exe, ["--self-check"]);
  say(self.stdout.trimEnd());
  check("--self-check: every program is the app's own and starts (exit 0)", self.status === 0 && !/NOT/.test(self.stdout.replace("system programs: switched off", "")), self.stderr);
  check("nothing of this Mac's is used (system programs switched off)", self.stdout.includes("switched off"));

  // 4. The first launch.
  spawn("/usr/bin/env", [...bareEnv(bare), exe], { stdio: "ignore", detached: true }).unref();
  await until("the first-launch window", () => /set ?up|Setup|Speech model/i.test(screen()), 60);
  say(`first launch shows the Setup screen: "${screen().split("\n").filter(Boolean).slice(0, 3).join(" / ")}"`);

  if (withVideo) {
    // 5. One podcast, end to end, from the copied app.
    mkdirSync(join(clipkitHome, "models/speech"), { recursive: true });
    const models = join(repo, "work/home/models/speech");
    if (existsSync(models)) cpSync(models, join(clipkitHome, "models/speech"), { recursive: true, mode: constants.COPYFILE_FICLONE });
    check("a speech model is in place (the app offers to download it on first use)", readdirSync(join(clipkitHome, "models/speech")).length > 0);
    doJs(`window.__TAURI_INTERNALS__.invoke('save_settings', { settings: { setup_done: true, speech_model: 'whisper-turbo-compressed', thinking_model: null, thinking_models: {}, export_folder: null, sounds_on: false, sounds_volume: 1, swears: 'show' } }).then(() => window.__TAURI_INTERNALS__.invoke('find_clips', { options: { input: ${JSON.stringify(video)}, content_type: 'podcast', count: '3' } }))`);
    const began = Date.now();
    await until("the job to start", () => sqlite("select count(*) from jobs") !== "0", 60);
    await until("the video to be made into clips", () => ["done", "failed", "cancelled"].includes(sqlite("select state from jobs order by id limit 1")), 1500);
    const state = sqlite("select state from jobs order by id limit 1");
    const problem = sqlite("select ifnull(problem,'') from jobs order by id limit 1");
    check(`the job ended "done" (${Math.round((Date.now() - began) / 1000)} s)`, state === "done", problem);
    const [key, title] = sqlite("select key, title from videos limit 1").split("|");
    const clips = sqlite(`select id from clips where video_key='${key}' order by total desc`).split("\n").filter(Boolean);
    check(`${clips.length} clips were found and previews made`, clips.length > 0 && Number(sqlite(`select count(*) from clips where video_key='${key}' and preview is not null`)) === clips.length);
    say(`video: ${title.slice(0, 60)}`);
    // The best clip, finished.
    doJs(`window.__TAURI_INTERNALS__.invoke('export_clips', { key: ${JSON.stringify(key)}, ids: [${JSON.stringify(clips[0])}], size: '1080' })`);
    await until("the export job", () => Number(sqlite("select count(*) from jobs where kind='export'")) > 0, 60);
    await until("the export to finish", () => ["done", "failed", "cancelled"].includes(sqlite("select state from jobs where kind='export' order by id desc limit 1")), 900);
    check("the export job ended done", sqlite("select state from jobs where kind='export' order by id desc limit 1") === "done", sqlite("select ifnull(problem,'') from jobs where kind='export' order by id desc limit 1"));
    const file = JSON.parse(sqlite(`select exported from clips where video_key='${key}' and id='${clips[0]}'`))[0]?.[1];
    check("a finished file is in the export folder of the new home", Boolean(file) && file.startsWith(userHome) && existsSync(file), String(file));
    const ffprobe = join(app, "Contents/Resources/tools/ffprobe");
    const shape = run(ffprobe, ["-v", "error", "-show_entries", "stream=codec_name,width,height", "-of", "csv=p=0", file]).stdout.trim().split("\n").join(" | ");
    check(`the finished clip is H.264 1080x1920 with sound (${shape})`, /h264,1080,1920/.test(shape) && /aac/.test(shape));
    // The stats log, written by that run: times and counts only.
    const stats = readFileSync(join(clipkitHome, "stats.jsonl"), "utf8").trim().split("\n");
    check("the transcript was made by the app's own whisper-cli, on this Mac", readFileSync(join(clipkitHome, "stats.jsonl"), "utf8").includes('"speech":"whisper-turbo-compressed"'));
    check(`the stats log has a line for each job (${stats.length}) and no title or link`, stats.length >= 2 && !stats.join("\n").includes(title) && !stats.join("\n").includes("youtube"));
    say(`stats: ${stats.map((line) => { const r = JSON.parse(line); return `${r.job} ${r.outcome} ${Math.round(r.total_seconds)}s clips=${r.clips ?? "-"} speech=${r.speech ?? "-"}`; }).join(" ; ")}`);
  }
  say("PASS: the app installed from the .dmg and worked with nothing of this Mac's but Claude Code.");
} catch (error) {
  failed = true;
  say(`FAIL: ${error.message}`);
} finally {
  try {
    execFileSync("pkill", ["-f", join(apps, `${brand.name}.app`)]);
  } catch {}
  spawnSync("hdiutil", ["detach", mount, "-force"], { stdio: "ignore" });
  mkdirSync(root, { recursive: true });
  writeFileSync(join(root, "report.txt"), log.join("\n") + "\n");
}
process.exit(failed ? 1 : 0);
