// Builds the installable app: the app itself, its zip, the .dmg installer and the files the automatic updater needs.
//
//   npm run tauri:build                      (this script)
//   node scripts/build-app.mjs [--out <folder>] [--version <x.y.z>] [--config <file.json>] [--hardened]
//
// Ad hoc unless a Developer ID is given. With no Apple account (today) every program in the app and the app itself are
// signed ad hoc, which runs on any Apple-silicon Mac but is "from an unidentified developer": the first open takes the
// steps on the download page. When these are in the environment the build signs for real and notarises (see RELEASING.md):
//   APPLE_SIGNING_IDENTITY        "Developer ID Application: Your Name (TEAMID)", a certificate in the Mac's keychain
//   and, for Apple's notary service, either
//   APPLE_ID, APPLE_PASSWORD, APPLE_TEAM_ID                  (an app-specific password), or
//   APPLE_API_ISSUER, APPLE_API_KEY, APPLE_API_KEY_PATH      (an App Store Connect API key)
// The update archive is signed with the updater key: the file in TAURI_SIGNING_PRIVATE_KEY_PATH (default
// ~/.clipkit-secrets/updater.key, kept outside the repository), password in TAURI_SIGNING_PRIVATE_KEY_PASSWORD (default none).
//
// --version builds as another version (a test of the updater builds 0.1.0 and 0.1.1 of the same code); --config merges a
// Tauri config file over the build's (the updater test points the feed at a local server with it); --out is where the
// finished files go (default work/app).
import { execFileSync } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { finishApp } from "./finish-app.mjs";
import { repo, take } from "./lib.mjs";
import { signTools } from "./sign-tools.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const desktop = join(here, "..");

const args = process.argv.slice(2);
const version = take(args, "--version");
const extraConfig = take(args, "--config");
const outDir = take(args, "--out");
const hardenedAdHoc = args.includes("--hardened") || process.env.CLIPKIT_HARDENED === "1";

const identity = process.env.APPLE_SIGNING_IDENTITY || "-";
const real = identity !== "-";
const notarising = real && notarisationCredentials();
const keyFile = resolve(process.env.TAURI_SIGNING_PRIVATE_KEY_PATH ?? join(homedir(), ".clipkit-secrets/updater.key"));
const canSignUpdates = existsSync(keyFile);

/** Which way of reaching Apple's notary service is in the environment: whole sets only, never half of one. */
function notarisationCredentials() {
  const has = (...names) => names.every((name) => process.env[name]);
  const any = (...names) => names.some((name) => process.env[name]);
  if (has("APPLE_API_ISSUER", "APPLE_API_KEY", "APPLE_API_KEY_PATH") || has("APPLE_ID", "APPLE_PASSWORD", "APPLE_TEAM_ID")) return true;
  if (any("APPLE_API_ISSUER", "APPLE_API_KEY", "APPLE_API_KEY_PATH", "APPLE_ID", "APPLE_PASSWORD", "APPLE_TEAM_ID")) {
    throw new Error("The notarisation settings are only partly there: give APPLE_ID, APPLE_PASSWORD and APPLE_TEAM_ID, or APPLE_API_ISSUER, APPLE_API_KEY and APPLE_API_KEY_PATH.");
  }
  return false;
}

const run = (command, commandArgs, options = {}) => execFileSync(command, commandArgs, { stdio: "inherit", cwd: desktop, ...options });

console.log(real ? `Signing as ${identity}${notarising ? ", and notarising" : " (no notarisation settings: Apple's notary service is skipped)"}.` : `Signing ad hoc${hardenedAdHoc ? " with the hardened runtime" : ""}: no Developer ID in APPLE_SIGNING_IDENTITY.`);
if (!canSignUpdates) console.log(`No updater key at ${keyFile}: this build cannot be sent out as an update.`);

run("node", ["scripts/sync-name.mjs"]);
run("node", ["scripts/fetch-tools.mjs"]);
run("node", ["scripts/bundle-captions.mjs"]);
run("node", ["scripts/bundle-music.mjs"]);
signTools({ resources: join(desktop, "src-tauri/resources"), identity, hardened: hardenedAdHoc });

// A build from before yt-dlp became a folder left it in target/release/tools as one file, and Tauri cannot copy the folder over it.
const oldYtdlp = join(repo, "target/release/tools/yt-dlp");
if (existsSync(oldYtdlp) && statSync(oldYtdlp).isFile()) {
  rmSync(oldYtdlp);
  rmSync(join(repo, "target/release/tools/yt-dlp.version"), { force: true });
}

// The build's own settings, over the app's: what to bundle, who signs, and anything this run was asked to change.
const merge = (base, over) => {
  for (const [key, value] of Object.entries(over)) {
    base[key] = value && typeof value === "object" && !Array.isArray(value) ? merge(base[key] ?? {}, value) : value;
  }
  return base;
};
let config = JSON.parse(readFileSync(join(desktop, "src-tauri/tauri.bundle.conf.json"), "utf8"));
merge(config, { bundle: { createUpdaterArtifacts: canSignUpdates, macOS: { signingIdentity: identity, hardenedRuntime: real || hardenedAdHoc } } });
if (version) merge(config, { version });
if (extraConfig) merge(config, JSON.parse(readFileSync(resolve(extraConfig), "utf8")));
const configFile = join(mkdtempSync(join(tmpdir(), "clipkit-build-")), "tauri.build.conf.json");
writeFileSync(configFile, JSON.stringify(config, null, 2));

const env = { ...process.env };
if (canSignUpdates) {
  env.TAURI_SIGNING_PRIVATE_KEY = keyFile;
  env.TAURI_SIGNING_PRIVATE_KEY_PASSWORD ??= "";
}
// CLIPKIT_MUSIC=1 is the founder's own build: the songs feature in the engine, the music screens and the music beds (see docs/oss/audit.md).
const music = process.env.CLIPKIT_MUSIC === "1" ? ["--features", "private-music"] : [];
run("npx", ["tauri", "build", "--bundles", "app", "--config", configFile, ...music], { env: process.env.CLIPKIT_MUSIC === "1" ? { ...env, VITE_CLIPKIT_MUSIC: "1" } : env });

const { dmg } = finishApp({ outDir, notarised: notarising, signedUpdates: canSignUpdates });
if (notarising) notariseDisk(dmg);

/** Apple's notary service looks at the .dmg too, and a stapled ticket lets it open with no internet. */
function notariseDisk(dmg) {
  const credentials = process.env.APPLE_API_KEY
    ? ["--key", process.env.APPLE_API_KEY_PATH, "--key-id", process.env.APPLE_API_KEY, "--issuer", process.env.APPLE_API_ISSUER]
    : ["--apple-id", process.env.APPLE_ID, "--password", process.env.APPLE_PASSWORD, "--team-id", process.env.APPLE_TEAM_ID];
  run("codesign", ["--force", "--timestamp", "-s", identity, dmg]);
  run("xcrun", ["notarytool", "submit", dmg, "--wait", ...credentials]);
  run("xcrun", ["stapler", "staple", dmg]);
  run("xcrun", ["stapler", "validate", dmg]);
}
