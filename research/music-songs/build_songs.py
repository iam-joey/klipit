# Builds sounds/music/songs.json: the songs a clip's music card can suggest (names, moods, how long, and where the song's drop is: no audio).
#
# Inputs (all outside the repository):
#   - the private test library's tracks.json (the songs we have audio of: id, moods)
#   - the drops, measured on that audio by the engine's own drop finder:
#       cargo run --example song_drops -- <music-test folder> <scratch home> > drops.jsonl
#   - the reel study's library.sqlite (read only), for how many reels use each song
#
#   python3 -I build_songs.py <music-test folder> <drops.jsonl> <library.sqlite> <out songs.json> <votes.json>
#
# votes.json is the founder's vote ({"liked": [ids]}): only liked songs are `approved`, and only approved songs are ever chosen. The votes left
# funny, emotional and serious thin, so FALLBACK_MOODS adds those moods to liked songs that fit them (the closest liked mood).
#
# The title and artist are the ones the study's identification (Shazam) gave the song on the reels, which is how Instagram names it.
# `exact` is false where the audio the drop was measured on is another upload or cut of that song than the reels' one, so a start time
# computed from it is only close.
import json, re, sqlite3, sys
from pathlib import Path

folder, drops_file, db_file, out_file, votes_file = sys.argv[1:6]
liked = set(json.loads(Path(votes_file).read_text())["liked"])
FALLBACK_MOODS = {
    "go-style-knoa": ["funny"], "we-on-go-danny-ruiz": ["funny"],
    "all-the-stars-kendrick-sza": ["emotional"], "interstellar-main-theme-gacabe": ["emotional"], "raya-slowed-zericxxn": ["emotional"],
    "love-me-not-ravyn-lenae": ["serious"],
}
tracks = {t["id"]: t for t in json.loads((Path(folder) / "tracks.json").read_text())["tracks"]}
drops = {d["id"]: d for d in map(json.loads, Path(drops_file).read_text().splitlines())}
db = sqlite3.connect(f"file:{db_file}?mode=ro", uri=True)

# id -> (title on Instagram, artist, SQL LIKE patterns on the study's song_title that count as this song, exact, basis note)
SONGS = {
    "akuran-180db-super-slowed": ("180db_ [130] [Super Slowed]", "Akuran", ["180db_%"], True),
    "sao-paulo-weeknd-anitta": ("São Paulo", "The Weeknd & Anitta", ["São Paulo"], True),
    "funk-taka-slowed": ("FUNK TAKA (SLOWED)", "ICEDMANE & DYSMANE", ["FUNK TAKA (SLOWED)"], True),
    "m4gn-el-control-super-slowed": ("EL CONTROL (Super Slowed)", "M4GN", ["EL CONTROL (Super Slowed)"], True),
    "raya-slowed-zericxxn": ("Raya (Slowed)", "Zericxxn", ["Raya (Slowed)"], True),
    "baila-lento-slowed": ("BAILA LENTO (Slowed)", "sma$her & MC DA$ILVA", ["BAILA LENTO (Slowed)"], True),
    "love-me-not-ravyn-lenae": ("Love Me Not", "Ravyn Lenae", ["Love Me Not"], True),
    "montagem-pegadora-slowed": ("MONTAGEM PEGADORA (Slowed)", "Rubikdice, Chilx & WAA", ["MONTAGEM PEGADORA (Slowed)"], True),
    "go-style-knoa": ("GO STYLE", "knoa!", ["GO STYLE"], True),
    "te-conoci-super-slowed": ("TE CONOCÍ (Super Slowed)", "bxkq & PXLWYSE", ["TE CONOCÍ (Super Slowed)"], True),
    # The audio we have is an "ultra slowed and reverb" upload: slower than the reels' "(Slowed)".
    "bloody-brazil-slowed": ("BLOODY BRAZIL (Slowed)", "TENZOO", ["BLOODY BRAZIL (Slowed)"], False),
    "canto-de-luna": ("CANTO DE LUNA", "h6itam, DYSMANE & ICEDMANE", ["CANTO DE LUNA"], True),
    "all-the-stars-kendrick-sza": ("All The Stars", "Kendrick Lamar & SZA", ["All The Stars"], True),
    # The reels use BIA's "WE ON GO" (and its instrumental); the audio we have is BIA's official one.
    "we-on-go-danny-ruiz": ("WE ON GO", "BIA", ["WE ON GO%"], True),
    "locrian-dominant-aloboi": ("Locrian Dominant (Slowed)", "Aloboi", ["Locrian Dominant (Slowed)"], True),
    # The reels' is the Einaudi / Daniel Hope / I Virtuosi Italiani recording; the audio we have is an upload of the Einaudi & Hope one.
    "experience-einaudi": ("Experience", "Ludovico Einaudi, Daniel Hope & I Virtuosi Italiani", ["Experience"], False),
    "she-will-instrumental-slowed": ("she will (instrumental slowed)", "932sounds", ["she will (instrumental slowed)"], True),
    "all-i-want-is-you-kid-laroi": ("ALL I WANT IS YOU", "The Kid LAROI", ["ALL I WANT IS YOU"], True),
    "mrs-magic-strawberry-guy": ("Mrs Magic (Strings Version)", "Strawberry Guy", ["Mrs Magic%"], True),
    "do-i-ever-cross-your-mind-sombr": ("do i ever cross your mind", "sombr", ["do i ever cross your mind"], True),
    "september-wallerstedt": ("September", "Wallerstedt", ["September"], True),
    "braincells-tomcbumpz": ("Braincells", "Tomcbumpz", ["Braincells"], True),
    "dramamine-flawed-mangoes": ("Dramamine", "Flawed Mangoes", ["Dramamine"], True),
    "sweet-disposition-feeling-blew": ("Sweet Disposition", "Feeling Blew", ["Sweet Disposition"], True),
    "interstellar-main-theme-gacabe": ("Interstellar - Main Theme", "Gacabe & Jecabe", ["Interstellar - Main Theme"], True),
    "blade-runner-2049-synthwave-goose": ("Blade Runner 2049", "Synthwave Goose", ["Blade Runner 2049"], True),
    # Not on the study's reels more than once or at all: chosen for the mood by design (see the README of the mood samples).
    "on-the-nature-of-daylight-richter": ("On the Nature of Daylight", "Max Richter", ["On the Nature of Daylight%"], True),
    # The reels' "Woops" is the original; the audio we have is the Dimitri Vegas & Junkie Kid remix.
    "woops-bountyhunter-vegas": ("Woops", "Bountyhunter", ["Woops"], False),
    "love-lee-akmu": ("Love Lee", "AKMU", [], True),
    "russian-roulette-red-velvet": ("Russian Roulette", "Red Velvet", [], True),
    "gwiyomi-song-hari": ("Gwiyomi Song", "Hari", [], True),
}

out = []
for id_, (title, artist, likes, exact) in SONGS.items():
    by = re.split(r",| &", artist)[0] + "%"  # the study's artist field can hold more or fewer of a song's artists
    reels = sum(db.execute("select count(*) from reels where song_status='match' and song_title like ? and song_artist like ?", (like, by)).fetchone()[0] for like in likes)
    drop = drops[id_]
    out.append({
        "id": id_,
        "approved": id_ in liked,
        "title": title,
        "artist": artist,
        "moods": tracks[id_]["moods"] + [m for m in FALLBACK_MOODS.get(id_, []) if id_ in liked and m not in tracks[id_]["moods"]],
        "version": "slowed" if re.search(r"slow", title, re.I) else "original",
        "reels": reels,
        "drop": drop["drop"],
        # Only a track that was heard to its end has a length that limits where a clip can start in it (the finder listens to the first 120 s).
        "length": drop["listened"] if drop["listened"] < 119.999 else None,
        "exact": exact,
    })
out.sort(key=lambda song: (-song["reels"], song["title"]))
text = json.dumps({
    "about": "The songs a clip's music card suggests (names only: no audio). Titles are as the reel study's song identification gave them, which is how Instagram names them. `drop` is where the song's strongest section starts, in seconds from the song's start, measured on a copy of the song with the engine's drop finder (`length` is the song's length when under 2 minutes). `exact` is false where that copy is another upload or cut than the reels' one, so a start time computed from it is close, not exact. `reels` is how many of the study's 615 identified reels use it. Built by research/music-songs/build_songs.py.",
    "songs": out,
}, indent=1, ensure_ascii=False) + "\n"
Path(out_file).write_text(text)
print(len(out), "songs;", sum(1 for s in out if s["drop"] is None), "without a drop")
