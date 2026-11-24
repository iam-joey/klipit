// Signs the programs that ship inside the app, from the inside out, before Tauri seals the app around them.
//
//   node scripts/sign-tools.mjs [--identity "<Developer ID Application: Name (TEAMID)>" | -] [--hardened] [<Resources folder>]
//
// Without an identity (or with `-`) each program is signed ad hoc, which is enough for a Mac with Apple silicon to run it
// on this Mac and on the Macs the app is copied to. With a Developer ID identity each is signed with Apple's secure
// timestamp and the hardened runtime, which Apple's notarisation requires of every program in the app. The hardened
// runtime stops a program doing what a normal one may (making memory it can run code from, loading libraries signed by
// someone else), so the programs that need to are given those rights in entitlements-tools.plist:
//   node      V8 makes code as it runs; it loads the caption drawing library (a native add-on)
//   yt-dlp    a Python program that loads its own libraries and runs them. It is a folder (tools/yt-dlp): the program and
//             about a hundred libraries under _internal, every one of which is signed first, since Apple's notarisation refuses
//             any program or library that is not
//   ffmpeg, ffprobe, whisper-cli, the add-on itself: none.
// `--hardened` asks for the hardened runtime on an ad hoc signature too, to try everything under it without a certificate.
import { execFileSync } from "node:child_process";
import { readdirSync, statSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { machOFiles, take } from "./lib.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const ENTITLEMENTS = join(here, "entitlements-tools.plist");
/** The programs that need the entitlements; every other one is signed with none. */
const NEEDS_ENTITLEMENTS = new Set(["node", "yt-dlp"]);

/** Every native add-on under a folder. */
function addons(folder) {
  return readdirSync(folder, { withFileTypes: true }).flatMap((entry) => {
    const path = join(folder, entry.name);
    return entry.isDirectory() ? addons(path) : entry.name.endsWith(".node") || entry.name.endsWith(".dylib") ? [path] : [];
  });
}

/** What gets signed in a Resources folder, as [path, whether it gets the entitlements]: libraries before the programs that load them. */
export function signables(resources) {
  const tools = ["node", "ffmpeg", "ffprobe", "whisper-cli"].map((name) => [join(resources, "tools", name), NEEDS_ENTITLEMENTS.has(name)]);
  const ytdlp = join(resources, "tools/yt-dlp");
  const libraries = machOFiles(ytdlp).filter((path) => path !== join(ytdlp, "yt-dlp"));
  return [...libraries.map((path) => [path, false]), [join(ytdlp, "yt-dlp"), true], ...tools, ...addons(join(resources, "captions")).map((path) => [path, false])];
}

export function signTools({ resources, identity = "-", hardened = false }) {
  const real = identity !== "-";
  const runtime = real || hardened;
  for (const [path, entitled] of signables(resources)) {
    const args = ["--force", "-s", identity];
    if (real) args.push("--timestamp");
    if (runtime) args.push("--options", "runtime");
    if (runtime && entitled) args.push("--entitlements", ENTITLEMENTS);
    execFileSync("codesign", [...args, path], { stdio: "ignore" });
  }
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const args = process.argv.slice(2);
  const identity = take(args, "--identity");
  const hardened = args.includes("--hardened");
  const resources = resolve(args.find((arg) => !arg.startsWith("--")) ?? join(here, "../src-tauri/resources"));
  if (!statSync(resources).isDirectory()) throw new Error(`${resources} is not a folder`);
  signTools({ resources, identity, hardened });
  console.log(`signed ${signables(resources).length} programs in ${resources} (${identity ?? "ad hoc"}${hardened ? ", hardened runtime" : ""})`);
}
