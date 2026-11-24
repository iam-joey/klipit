// Puts the caption drawing program into src-tauri/resources/captions, where the app runs it with its own Node:
//
//   captions/src/cli.mjs         packages/captions/src/cli.ts and everything it imports, as one file (esbuild)
//   captions/fonts, styles, stickers   copied as they are (the stickers are Twemoji, CC BY 4.0: see stickers/NOTICE)
//   captions/node_modules/@napi-rs/canvas*   the drawing library and its Mac program (the .node file), signed
//
// The script keeps the package's layout (src, fonts, styles beside each other), so it finds its fonts the same way.
// Pixels are drawn by the same @napi-rs/canvas as in development.
import { build } from "esbuild";
import { execFileSync } from "node:child_process";
import { cpSync, existsSync, mkdirSync, readdirSync, rmSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const pack = join(here, "../../../packages/captions");
const out = join(here, "../src-tauri/resources/captions");

if (!existsSync(join(pack, "node_modules/@napi-rs/canvas-darwin-arm64"))) {
  throw new Error(`The caption program's libraries are missing. Run \`npm install\` in ${pack}.`);
}
rmSync(out, { recursive: true, force: true });
mkdirSync(join(out, "src"), { recursive: true });

await build({
  entryPoints: [join(pack, "src/cli.ts")],
  outfile: join(out, "src/cli.mjs"),
  bundle: true,
  platform: "node",
  format: "esm",
  target: "node22",
  external: ["@napi-rs/canvas"],
  logLevel: "warning",
});
for (const folder of ["fonts", "styles", "stickers"]) cpSync(join(pack, folder), join(out, folder), { recursive: true });
for (const name of ["canvas", "canvas-darwin-arm64"]) {
  cpSync(join(pack, "node_modules/@napi-rs", name), join(out, "node_modules/@napi-rs", name), { recursive: true });
}
const native = join(out, "node_modules/@napi-rs/canvas-darwin-arm64");
for (const file of readdirSync(native).filter((file) => file.endsWith(".node"))) {
  execFileSync("codesign", ["--force", "-s", "-", join(native, file)], { stdio: "ignore" });
}
console.log("captions are ready");
