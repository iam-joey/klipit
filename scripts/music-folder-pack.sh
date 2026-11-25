#!/bin/bash
# Makes a music folder for Clipkit's "My music folder" setting from a bigger library: copies only the songs whose ids are in the
# "liked" list of a votes file, with a tracks.json of just those songs. Where sounds/music/songs.json knows a song, its title and artist
# (as Instagram names them) go into the entry, so the song card can name it.
#
#   scripts/music-folder-pack.sh <library folder> <votes.json> <output folder>
#
# For a private install on one Mac. The songs are commercial: keep the output folder outside the repository and never commit it.
set -euo pipefail
[ $# -eq 3 ] || { sed -n '2,9p' "$0" | sed 's/^# \{0,1\}//'; exit 2; }
repo="$(cd "$(dirname "$0")/.." && pwd)"
python3 -I - "$1" "$2" "$3" "$repo/sounds/music/songs.json" <<'PY'
import json, os, shutil, sys

library, votes, out, catalog = sys.argv[1:5]
liked = json.load(open(votes))["liked"]
tracks = {t["id"]: t for t in json.load(open(os.path.join(library, "tracks.json")))["tracks"]}
names = {s["id"]: s for s in json.load(open(catalog))["songs"]}
missing = [i for i in liked if i not in tracks]
if missing:
    sys.exit("not in the library's tracks.json: " + ", ".join(missing))
os.makedirs(out, exist_ok=True)
kept = []
for song_id in liked:
    track = dict(tracks[song_id])
    if song_id in names:
        track["title"], track["artist"] = names[song_id]["title"], names[song_id]["artist"]
    shutil.copy2(os.path.join(library, track["file"]), os.path.join(out, track["file"]))
    kept.append(track)
with open(os.path.join(out, "tracks.json"), "w") as file:
    json.dump({"tracks": kept}, file, indent=2)
    file.write("\n")
print(f"{len(kept)} songs in {out}")
PY
