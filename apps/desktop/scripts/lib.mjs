// Small things the build and test scripts share.
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
/** The repository's root folder. */
export const repo = join(here, "../../..");
/** The product's name and the rest of app.json. */
export const brand = JSON.parse(readFileSync(join(repo, "app.json"), "utf8"));
/** The installer window's layout, in pixels (src-tauri/dmg/layout.json). */
export const dmgLayout = JSON.parse(readFileSync(join(here, "../src-tauri/dmg/layout.json"), "utf8"));

export const pause = (ms) => new Promise((done) => setTimeout(done, ms));

/** Takes `--flag value` out of `args` and returns the value (undefined when the flag is not there). */
export function take(args, flag) {
  const at = args.indexOf(flag);
  return at < 0 ? undefined : args.splice(at, 2)[1];
}

/** The version an app says it is. */
export const plistVersion = (app) => execFileSync("/usr/libexec/PlistBuddy", ["-c", "Print :CFBundleShortVersionString", join(app, "Contents/Info.plist")], { encoding: "utf8" }).trim();

/** `env -i NAME=value ...`: the arguments that start a program with exactly this environment and no other. */
export const bareEnv = (env) => ["-i", ...Object.entries(env).map(([name, value]) => `${name}=${value}`)];
