"""The prototype's sound placement, run on a clip file of the engine (for comparing the two).

Usage: sound_cues.py <clip file> [...]    prints, for each clip, the cues render.py's build_sfx would place:
  {"clip": id, "cues": [[start seconds into the clip, sound], ...]}

It uses render.py's own group_words, out_time, norm and constants. The clip file gives what render.py gets from
clips.json: the kept parts, the words (with their fixes) and the keywords; its sound cues are the tagged beats.
Captions are grouped as the gaming_bold style groups them (3 words, 14 characters).
"""
import json
import sys
import wave
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parent))
import render  # noqa: E402

SFX = Path(__file__).resolve().parent.parent.parent / "sounds" / "sfx"


def lengths():
    out = {}
    for path in SFX.glob("*.wav"):
        with wave.open(str(path), "rb") as w:
            out[path.stem] = w.getnframes() / render.SFX_SR
    return out


def words_of(clip, keeps):
    """render.clip_words, from the engine's words: text after the fix, times on the output clock."""
    out, offset = [], 0.0
    for a, b in keeps:
        for w in clip["words"]:
            if not (a - 0.02 <= w["start"] < b):
                continue
            fix = w.get("fix")
            text = w["text"] if not fix else (fix.get("text") if fix["change"] == "text" else "")
            if not text:
                continue
            out.append({"text": text, "t0": max(0.0, w["start"] - a) + offset, "t1": min(w["end"], b) - a + offset, "speaker": "guest"})
        offset += b - a
    return out


def cues_of(clip):
    keeps = [(k["start"], k["end"]) for k in clip["kept"]]
    length = lengths()
    keywords = {render.norm(k) for k in clip["captions"]["keywords"]}
    groups = render.group_words(words_of(clip, keeps), 3, 14)
    kw_groups = []
    for g in groups:
        if any(render.norm(w["text"]) in keywords for w in g["words"]):
            kw_groups.append(g)
    cues = []  # (clip seconds, sound, priority)
    for cue in clip["sounds"]["cues"]:
        tt = render.out_time(cue["at"], keeps)
        if tt is not None:
            if cue["name"] == "riser":
                tt = max(0.0, tt - length["riser"])
            cues.append((tt, cue["name"], 2))
    cues.append((0.0, "impact", 1))
    offset = 0.0
    for a, b in keeps[:-1]:
        offset += b - a
        cues.append((max(0.0, offset - 0.2), "whoosh", 1))
    cues += [(g["t0"], "pop", 0) for g in kw_groups[2::3]]
    cues.sort(key=lambda c: (-c[2], c[0]))
    placed = []
    for tt, name, pr in cues:
        if all(abs(tt - p[0]) >= render.SFX_MIN_GAP for p in placed):
            placed.append((tt, name))
    return sorted(placed)


if __name__ == "__main__":
    for path in sys.argv[1:]:
        clip = json.loads(Path(path).read_text())
        print(json.dumps({"clip": clip["id"], "cues": [[round(t, 3), n] for t, n in cues_of(clip)]}))
