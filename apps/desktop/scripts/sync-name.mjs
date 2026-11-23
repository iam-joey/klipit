// Writes the product's name into the files Tauri reads, from the one place it is kept: ../../app.json.
// Run by `npm run tauri ...` before Tauri starts, so renaming the product is a one-line change in app.json.
import { readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const brand = JSON.parse(readFileSync(join(here, "../../../app.json"), "utf8"));
const file = join(here, "../src-tauri/tauri.conf.json");
const conf = JSON.parse(readFileSync(file, "utf8"));

conf.productName = brand.name;
conf.identifier = brand.identifier;
conf.app.windows[0].title = brand.name;

const text = JSON.stringify(conf, null, 2) + "\n";
if (text !== readFileSync(file, "utf8")) {
  writeFileSync(file, text);
  console.log(`tauri.conf.json now says ${brand.name} (${brand.identifier})`);
}
