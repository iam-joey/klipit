// Puts the programs that ship inside the app into src-tauri/resources/tools (gitignored; nothing big is in git):
// Node (draws the captions), ffmpeg and ffprobe, whisper-cli and yt-dlp (a folder). Each is a pinned version, downloaded
// once into .tools-cache and checked against its SHA-256 (scripts/tools.json), then made executable and
// ad-hoc signed (`codesign -s -`; Phase 13 signs for real). Run again, it does nothing for what is already there.
//
//   node scripts/fetch-tools.mjs [--force]
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { chmodSync, copyFileSync, cpSync, createReadStream, existsSync, mkdirSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { machOFiles } from "./lib.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const root = join(here, "..");
const resources = join(root, "src-tauri/resources");
const tools = join(resources, "tools");
const licences = join(resources, "licenses");
const cache = join(root, ".tools-cache");
const manifest = JSON.parse(readFileSync(join(here, "tools.json"), "utf8"));
const force = process.argv.includes("--force");
const stampFile = join(resources, ".fetched.json");
const stamps = existsSync(stampFile) ? JSON.parse(readFileSync(stampFile, "utf8")) : {};

const run = (command, args, options = {}) => execFileSync(command, args, { stdio: "inherit", ...options });

async function sha256(path) {
  const hash = createHash("sha256");
  for await (const chunk of createReadStream(path)) hash.update(chunk);
  return hash.digest("hex");
}

/** The file at `url`, downloaded into the cache unless it is already there, and checked against `sha256`. */
async function download(url, sha256Wanted) {
  // Only over https, and only ever the file whose SHA-256 is pinned: anything else is thrown away below, and nothing that was
  // downloaded is used before that check (it fails closed).
  if (!url.startsWith("https://") || !/^[0-9a-f]{64}$/.test(sha256Wanted)) throw new Error(`${url}: every download needs an https address and a pinned SHA-256 (see tools.json).`);
  mkdirSync(cache, { recursive: true });
  const file = join(cache, `${sha256Wanted.slice(0, 12)}-${url.split("/").pop()}`);
  if (existsSync(file) && (await sha256(file)) === sha256Wanted) return file;
  console.log(`downloading ${url}`);
  const response = await fetch(url, { redirect: "follow" });
  if (!response.ok) throw new Error(`${url}: ${response.status} ${response.statusText}`);
  const partial = `${file}.part`;
  writeFileSync(partial, Buffer.from(await response.arrayBuffer()));
  const got = await sha256(partial);
  if (got !== sha256Wanted) {
    rmSync(partial);
    throw new Error(`${url} is not the file that was pinned.\n  wanted ${sha256Wanted}\n  got    ${got}`);
  }
  renameSync(partial, file);
  return file;
}

/** Makes a program runnable and signs it ad hoc: a Mac with Apple silicon kills a program with no signature. */
function ready(path) {
  chmodSync(path, 0o755);
  run("codesign", ["--force", "-s", "-", path], { stdio: "ignore" });
}

function scratch(name) {
  const dir = join(cache, name);
  rmSync(dir, { recursive: true, force: true });
  mkdirSync(dir, { recursive: true });
  return dir;
}

const jobs = {
  async node({ url, sha256: sum, version }) {
    const file = await download(url, sum);
    const inside = `node-v${version}-darwin-arm64`;
    const dir = scratch("node");
    run("tar", ["-xzf", file, "-C", dir, `${inside}/bin/node`, `${inside}/LICENSE`]);
    copyFileSync(join(dir, inside, "bin/node"), join(tools, "node"));
    // Local symbols only: 38 MB smaller, and the addon API (which is exported) still works.
    run("strip", ["-x", join(tools, "node")], { stdio: "ignore" });
    copyFileSync(join(dir, inside, "LICENSE"), join(licences, "node-LICENSE.txt"));
    ready(join(tools, "node"));
  },

  async ffmpeg(entry) {
    const dir = scratch("ffmpeg");
    for (const [name, url, sum] of [["ffmpeg", entry.url, entry.sha256], ["ffprobe", entry.ffprobeUrl, entry.ffprobeSha256]]) {
      run("unzip", ["-oq", await download(url, sum), name, "-d", dir]);
      copyFileSync(join(dir, name), join(tools, name));
      ready(join(tools, name));
    }
    copyFileSync(await download(entry.licenceUrl, entry.licenceSha256), join(licences, "ffmpeg-COPYING.GPLv3.txt"));
  },

  async whisper({ url, sha256: sum, version }) {
    try {
      execFileSync("cmake", ["--version"], { stdio: "ignore" });
    } catch {
      throw new Error("whisper-cli is built from source, which needs cmake: `brew install cmake` (and the Xcode command line tools).");
    }
    const file = await download(url, sum);
    const source = scratch(`whisper-${version}`);
    run("tar", ["-xzf", file, "-C", source, "--strip-components=1"]);
    // Static, so the one file runs anywhere: Metal's shaders are inside it and the rest is the system's.
    run("cmake", ["-S", source, "-B", join(source, "build"), "-DCMAKE_BUILD_TYPE=Release", "-DBUILD_SHARED_LIBS=OFF", "-DGGML_METAL=ON", "-DGGML_METAL_EMBED_LIBRARY=ON", "-DGGML_BLAS=OFF", "-DGGML_NATIVE=OFF", "-DWHISPER_BUILD_TESTS=OFF", "-DWHISPER_BUILD_SERVER=OFF", "-DCMAKE_OSX_ARCHITECTURES=arm64", "-DCMAKE_OSX_DEPLOYMENT_TARGET=12.0"]);
    run("cmake", ["--build", join(source, "build"), "--target", "whisper-cli", "-j", "8"]);
    copyFileSync(join(source, "build/bin/whisper-cli"), join(tools, "whisper-cli"));
    copyFileSync(join(source, "LICENSE"), join(licences, "whisper.cpp-LICENSE.txt"));
    ready(join(tools, "whisper-cli"));
  },

  async cacert({ url, sha256: sum }) {
    copyFileSync(await download(url, sum), join(tools, "cacert.pem"));
  },

  async ytdlp({ url, sha256: sum, version }) {
    // A folder: the program (renamed yt-dlp) and `_internal`, the libraries it loads.
    const dir = scratch("yt-dlp");
    run("unzip", ["-oq", await download(url, sum), "-d", dir]);
    const target = join(tools, "yt-dlp");
    rmSync(target, { recursive: true, force: true }); // (an older Clipkit build had yt-dlp as one file)
    rmSync(join(tools, "yt-dlp.version"), { force: true });
    cpSync(dir, target, { recursive: true, verbatimSymlinks: true });
    renameSync(join(target, "yt-dlp_macos"), join(target, "yt-dlp"));
    // The release holds three copies of Python in a framework folder the program never opens: left out.
    rmSync(join(target, "_internal/Python.framework"), { recursive: true, force: true });
    // Every file is for both kinds of Mac; this app is for Apple silicon, so the Intel half goes (a third of the size). A file
    // that is cut loses its signature, so every one is signed again (the build signs them for real later, sign-tools.mjs).
    for (const file of machOFiles(target)) {
      if (execFileSync("lipo", ["-archs", file], { encoding: "utf8" }).trim().split(/\s+/).length > 1) {
        run("lipo", [file, "-thin", "arm64", "-output", `${file}.thin`]);
        renameSync(`${file}.thin`, file);
      }
      ready(file);
    }
    writeFileSync(join(target, "yt-dlp.version"), `${version}\n`);
  },
};

/** Changes when how a program is made ready changes, so what was fetched before is made again. */
const RECIPE = 2;
const files = { node: ["node"], ffmpeg: ["ffmpeg", "ffprobe"], whisper: ["whisper-cli"], ytdlp: ["yt-dlp/yt-dlp"], cacert: ["cacert.pem"] };

mkdirSync(tools, { recursive: true });
mkdirSync(licences, { recursive: true });
for (const [name, job] of Object.entries(jobs)) {
  const entry = manifest[name];
  const pinned = `${entry.version} ${entry.sha256} ${RECIPE}`;
  if (!force && stamps[name] === pinned && files[name].every((file) => existsSync(join(tools, file)))) continue;
  await job(entry);
  stamps[name] = pinned;
  writeFileSync(stampFile, JSON.stringify(stamps, null, 2) + "\n");
  console.log(`${name} ${entry.version} is ready`);
}
copyFileSync(join(root, "src-tauri/notices/THIRD_PARTY_NOTICES.txt"), join(resources, "THIRD_PARTY_NOTICES.txt"));
// The face expression models are built into the engine; their licence (Apache-2.0) travels with the app.
copyFileSync(join(root, "../../models/MEDIAPIPE-LICENSE.txt"), join(licences, "mediapipe-LICENSE.txt"));
