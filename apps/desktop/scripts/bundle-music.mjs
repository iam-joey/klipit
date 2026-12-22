// Puts the music beds that may be shipped into src-tauri/resources/music, where the app reads them:
//   music/tracks.json   the list (title, family, moods, tempo, licence, source of each track)
//   music/*.m4a         the files it names
//   music/NOTICE.md     where they came from
// Only tracks whose licence is CC0 are taken, and the build stops for any other: the private test songs (licence "private test
// only", kept outside the repository) must never get in here.
//
// The public build has no music: unless CLIPKIT_MUSIC=1 (or the beds are not in the checkout), the folder is made empty (an empty list), because the
// app's resource list names it.
//
//   node scripts/bundle-music.mjs [<out folder>]
import { copyFileSync, existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const source = join(here, "../../../sounds/music");
const out = process.argv[2] ?? join(here, "../src-tauri/resources/music");

if (process.env.CLIPKIT_MUSIC !== "1" || !existsSync(join(source, "tracks.json"))) {
  rmSync(out, { recursive: true, force: true });
  mkdirSync(out, { recursive: true });
  writeFileSync(join(out, "tracks.json"), '{"tracks":[]}\n');
  console.log("no music in this build (CLIPKIT_MUSIC=1 turns it on)");
  process.exit(0);
}
const { tracks } = JSON.parse(readFileSync(join(source, "tracks.json"), "utf8"));
const refused = tracks.filter((track) => !/^CC0/.test(track.licence));
if (refused.length) throw new Error(`These tracks may not be shipped (their licence is not CC0): ${refused.map((track) => `${track.id} (${track.licence})`).join(", ")}`);
for (const track of tracks) if (!existsSync(join(source, track.file))) throw new Error(`The track file ${track.file} is not there.`);

rmSync(out, { recursive: true, force: true });
mkdirSync(out, { recursive: true });
for (const name of ["tracks.json", "NOTICE.md", ...tracks.map((track) => track.file)]) copyFileSync(join(source, name), join(out, name));
console.log(`${tracks.length} music tracks are ready`);
