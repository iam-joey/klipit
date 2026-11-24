// After `tauri build`: checks the app is whole and signed, and puts what the build made where it can be found:
//
//   <out>/<Name>.app   the app             <out>/<Name>.zip   a zip of it, for copying to another Mac
//   <out>/<Name>.dmg   the installer       <out>/update/      what goes on a release for the automatic updater
//                                                              (<Name>.app.tar.gz, its .sig and latest.json)
//
//   node scripts/finish-app.mjs [<folder for the finished files>]
//
// Tauri has signed the app (every program inside was signed before it, see sign-tools.mjs) and made the update archive;
// the .dmg is made here (make-dmg.mjs) from the finished app. The names come from ../../app.json.
import { execFileSync, spawnSync } from "node:child_process";
import { cpSync, existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { brand, plistVersion, repo } from "./lib.mjs";
import { makeDmg } from "./make-dmg.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const bundle = join(repo, "target/release/bundle");
const run = (command, args) => execFileSync(command, args, { stdio: "inherit" });

/** Where the updater will find the new version's archive: the release of that version on the product's site. */
const releaseUrl = (version, file) => `${brand.website}/releases/download/v${version}/${encodeURIComponent(file)}`;

export function finishApp({ outDir, notarised = false, signedUpdates = false } = {}) {
  const out = resolve(outDir ?? join(repo, "work/app"));
  const built = join(bundle, "macos", `${brand.name}.app`);
  if (!existsSync(built)) throw new Error(`${built} is not there: run \`npm run tauri:build\`.`);
  const resources = join(built, "Contents/Resources");
  for (const file of ["tools/node", "tools/ffmpeg", "tools/ffprobe", "tools/whisper-cli", "tools/yt-dlp/yt-dlp", "tools/yt-dlp/_internal/Python", "captions/src/cli.mjs", "captions/fonts/fonts.json", "THIRD_PARTY_NOTICES.txt", "licenses/ffmpeg-COPYING.GPLv3.txt"]) {
    if (!existsSync(join(resources, file))) throw new Error(`The app is missing ${file}.`);
  }
  run("codesign", ["--verify", "--deep", "--strict", built]);
  if (notarised) {
    run("xcrun", ["stapler", "validate", built]);
    run("spctl", ["--assess", "--type", "exec", "--verbose", built]);
  }
  const version = plistVersion(built);

  mkdirSync(out, { recursive: true });
  const app = join(out, `${brand.name}.app`);
  const zip = join(out, `${brand.name}.zip`);
  const dmg = join(out, `${brand.name}.dmg`);
  for (const old of [app, zip, dmg]) rmSync(old, { recursive: true, force: true });
  run("ditto", [built, app]);
  run("ditto", ["-c", "-k", "--keepParent", app, zip]);
  makeDmg(app, dmg);
  const files = [app, zip, dmg];

  if (signedUpdates) {
    const archive = `${brand.name}.app.tar.gz`;
    const update = join(out, "update");
    rmSync(update, { recursive: true, force: true });
    mkdirSync(update, { recursive: true });
    cpSync(join(bundle, "macos", archive), join(update, archive));
    cpSync(join(bundle, "macos", `${archive}.sig`), join(update, `${archive}.sig`));
    const feed = {
      version,
      notes: `${brand.name} ${version}`,
      pub_date: new Date().toISOString(),
      platforms: { "darwin-aarch64": { signature: readFileSync(join(update, `${archive}.sig`), "utf8").trim(), url: releaseUrl(version, archive) } },
    };
    writeFileSync(join(update, "latest.json"), JSON.stringify(feed, null, 2) + "\n");
    files.push(update);
  }
  // The app must open as it would on a Mac that has nothing else: what is inside, from a bare environment.
  const check = spawnSync("node", [join(here, "check-bundle.mjs"), app], { stdio: "inherit" });
  if (check.status !== 0) throw new Error("The app's programs did not all run from a bare environment.");
  console.log(files.join("\n"));
  return { dmg };
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  finishApp({ outDir: process.argv[2], signedUpdates: existsSync(join(bundle, "macos", `${brand.name}.app.tar.gz`)) });
}
