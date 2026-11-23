// Makes the .dmg installer: a window with the app and a shortcut to Applications, to drag one onto the other.
//
//   node scripts/make-dmg.mjs <the .app> <the .dmg to write>
//
// Tauri's own .dmg step lays the window out by scripting Finder, which needs a person at the Mac to allow it (and hangs
// where there is none, such as a build server). This one writes the window's layout file (.DS_Store) itself with
// dmgbuild (a Python program, used only here, while building; it is not part of the app). The first run makes a small
// Python environment for it in .tools-cache (gitignored) and installs the pinned version.
import { execFileSync } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { dmgLayout } from "./lib.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const desktop = join(here, "..");
const venv = join(desktop, ".tools-cache/dmgbuild-venv");
/** Pinned, with what it needs. */
const PACKAGES = ["dmgbuild==1.6.5", "ds-store==1.3.1", "mac-alias==2.2.2"];

function ensureDmgbuild() {
  const python = join(venv, "bin/python3");
  const installed = existsSync(python) ? new Set(execFileSync(python, ["-m", "pip", "freeze"], { encoding: "utf8" }).split("\n")) : new Set();
  if (!PACKAGES.every((pinned) => installed.has(pinned))) {
    execFileSync("python3", ["-m", "venv", venv], { stdio: "inherit" });
    execFileSync(python, ["-m", "pip", "install", "--quiet", ...PACKAGES], { stdio: "inherit" });
  }
  return join(venv, "bin/dmgbuild");
}

export function makeDmg(app, dmg) {
  app = resolve(app);
  dmg = resolve(dmg);
  const name = basename(app, ".app");
  const icon = join(app, "Contents/Resources/icon.icns");
  const settings = [
    `application = ${JSON.stringify(app)}`,
    `files = [application]`,
    `symlinks = {"Applications": "/Applications"}`,
    `icon_locations = {${JSON.stringify(`${name}.app`)}: ${JSON.stringify(dmgLayout.app)}, "Applications": ${JSON.stringify(dmgLayout.applications)}}`,
    `background = ${JSON.stringify(join(desktop, "src-tauri/dmg/background.png"))}`,
    existsSync(icon) ? `icon = ${JSON.stringify(icon)}` : "",
    `window_rect = ((200, 120), (${dmgLayout.width}, ${dmgLayout.height}))`,
    `icon_size = 112`,
    `text_size = 13`,
    `format = "UDZO"`,
    `default_view = "icon-view"`,
    `show_status_bar = False`,
    `show_tab_view = False`,
    `show_toolbar = False`,
    `show_pathbar = False`,
    `show_sidebar = False`,
  ].join("\n");
  const folder = mkdtempSync(join(tmpdir(), "clipkit-dmg-"));
  try {
    writeFileSync(join(folder, "settings.py"), settings);
    rmSync(dmg, { force: true });
    execFileSync(ensureDmgbuild(), ["-s", join(folder, "settings.py"), name, dmg], { stdio: "inherit" });
  } finally {
    rmSync(folder, { recursive: true, force: true });
  }
  return dmg;
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const [app, dmg] = process.argv.slice(2);
  if (!app || !dmg) throw new Error("usage: node scripts/make-dmg.mjs <the .app> <the .dmg to write>");
  console.log(makeDmg(app, dmg));
}
