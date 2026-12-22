// Checks the programs inside the app (or, with no argument, the ones `npm run fetch-tools` made) from a bare
// environment, as a Mac with nothing installed would run them, and that the caption program draws the same pixels as
// the development one.
//
//   node scripts/check-bundle.mjs [<Clipkit.app>]
import { spawnSync } from "node:child_process";
import { existsSync, mkdtempSync, readdirSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const app = process.argv[2];
const resources = app ? join(app, "Contents/Resources") : join(here, "../src-tauri/resources");
const pack = join(here, "../../../packages/captions");
const bare = { HOME: process.env.HOME, PATH: "/usr/bin:/bin" };
const run = (command, args) => spawnSync(command, args, { env: bare, encoding: "utf8" });
let failed = false;
const check = (what, ok, detail = "") => {
  console.log(`${ok ? "ok  " : "FAIL"} ${what}${ok ? "" : ` ${detail}`}`);
  failed ||= !ok;
};

const tool = (name) => join(resources, "tools", name);
const said = (name, ...args) => {
  const out = run(tool(name), args);
  return out.status === 0 ? out.stdout + out.stderr : "";
};
check("node runs", said("node", "--version").startsWith("v"));
const ffmpeg = said("ffmpeg", "-version");
check("ffmpeg runs, GPL, with x264", ffmpeg.includes("--enable-gpl") && ffmpeg.includes("--enable-libx264"));
const encoders = said("ffmpeg", "-hide_banner", "-encoders");
check("ffmpeg has libx264 and VideoToolbox", encoders.includes("libx264 ") && encoders.includes("h264_videotoolbox"));
check("ffprobe runs", said("ffprobe", "-version").startsWith("ffprobe version"));
check("whisper-cli runs", said("whisper-cli", "--help").includes("supported audio formats"));
check("the licence of the face expression models (built into the engine) is in the app", existsSync(join(resources, "licenses/mediapipe-LICENSE.txt")));
check("yt-dlp runs", /^\d{4}\.\d\d\.\d\d/.test(said("yt-dlp/yt-dlp", "--version")));

// Nothing from the private music test library may be in the app: no folder of it, and no music list with a "private test only" track.
const privateMusic = (dir, depth = 0) => {
  if (depth > 4 || !existsSync(dir)) return [];
  return readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) return entry.name === "music-test" ? [path] : privateMusic(path, depth + 1);
    return entry.name === "tracks.json" && /private test only/i.test(readFileSync(path, "utf8")) ? [path] : [];
  });
};
const leaked = privateMusic(resources);
const musicList = join(resources, "music/tracks.json");
const shipped = existsSync(musicList) ? JSON.parse(readFileSync(musicList, "utf8")).tracks : [];
check(process.env.CLIPKIT_MUSIC === "1" ? "the music beds are in the app, all CC0 and all there" : "the public build has no music beds in the app", process.env.CLIPKIT_MUSIC !== "1" ? shipped.length === 0 : shipped.length >= 5 && shipped.every((track) => /^CC0/.test(track.licence) && existsSync(join(resources, "music", track.file))));
check("no private test music is in the app", leaked.length === 0, leaked.join(", "));

const out = mkdtempSync(join(tmpdir(), "clipkit-bundle-"));
try {
  const clip = join(pack, "test/fixtures/podcast.json");
  const bundled = run(tool("node"), [join(resources, "captions/src/cli.mjs"), "--out", join(out, "bundled"), clip]);
  const dev = spawnSync("node", [join(pack, "src/cli.ts"), "--out", join(out, "dev"), clip], { encoding: "utf8" });
  check("captions draw with the app's Node", bundled.status === 0, bundled.stderr);
  const id = JSON.parse(bundled.stdout.trim().split("\n")[0]).clip;
  const [a, b] = [join(out, "dev", id), join(out, "bundled", id)];
  const files = readdirSync(a);
  check(`captions: ${files.length} files, same pixels as the development program`, dev.status === 0 && files.length > 1 && files.every((file) => readFileSync(join(a, file)).equals(readFileSync(join(b, file)))));
} finally {
  rmSync(out, { recursive: true, force: true });
}
process.exit(failed ? 1 : 0);
