// After `tauri build`: seals the app (every program inside was signed ad hoc when it was fetched; this signs the app
// around them, still unsigned in Apple's sense: Phase 13 signs and notarises), checks it is whole, and puts it and a
// zip of it, for copying to another Mac, in work/app.
//
//   node scripts/finish-app.mjs [<folder for the finished app>]
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, rmSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const repo = join(here, "../../..");
const brand = JSON.parse(readFileSync(join(repo, "app.json"), "utf8"));
const built = join(repo, "target/release/bundle/macos", `${brand.name}.app`);
const outDir = process.argv[2] ?? join(repo, "work/app");
const app = join(outDir, `${brand.name}.app`);
const zip = join(outDir, `${brand.name}.zip`);
const run = (command, args) => execFileSync(command, args, { stdio: "inherit" });

if (!existsSync(built)) throw new Error(`${built} is not there: run \`npm run tauri:build\`.`);
const resources = join(built, "Contents/Resources");
for (const file of ["tools/node", "tools/ffmpeg", "tools/ffprobe", "tools/whisper-cli", "tools/yt-dlp", "captions/src/cli.mjs", "captions/fonts/fonts.json", "THIRD_PARTY_NOTICES.txt"]) {
  if (!existsSync(join(resources, file))) throw new Error(`The app is missing ${file}.`);
}
run("codesign", ["--force", "-s", "-", built]);
run("codesign", ["--verify", "--deep", "--strict", built]);

mkdirSync(outDir, { recursive: true });
rmSync(app, { recursive: true, force: true });
rmSync(zip, { force: true });
run("ditto", [built, app]);
run("ditto", ["-c", "-k", "--keepParent", app, zip]);
console.log(`${app}\n${zip}`);
