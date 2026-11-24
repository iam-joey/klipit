"""Words with timings for one reel, through the engine's own transcribe command (Deepgram, language detected).
The engine reads the key from the Keychain itself; this script never sees it.   usage: speech.py <shortcode>"""
import os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import json, re
from lib import *

ENGINE_HOME = TOOLS / "clipkit-home"     # the engine's own cache, kept apart from the app's library

def transcribe(code, language=None):
    db = connect(); row = db.execute("SELECT page, has_audio FROM reels WHERE shortcode=?", (code,)).fetchone()
    out = adir(code)
    path = reel_path(row["page"], code)
    env = dict(os.environ, CLIPKIT_HOME=str(ENGINE_HOME))
    cmd = [CLIPKIT, "transcribe", str(path)] + (["--language", language] if language else [])
    r = subprocess.run(cmd, capture_output=True, text=True, env=env, timeout=600)
    lines = [l for l in r.stdout.splitlines() if l.strip()]
    tpath = next((l for l in reversed(lines) if l.endswith("transcript.json")), None)
    if r.returncode != 0 or not tpath:
        err = (r.stderr or r.stdout).strip().splitlines()[-1:] or ["failed"]
        none = "No speech was found" in (r.stdout + r.stderr)
        update(db, code, speech_status="no_speech" if none else "failed", speech_error=err[0][:300], n_words=0 if none else None)
        if none:
            replace_rows(db, "words", code, []); (adir(code) / "no_speech").write_text("")
        return None
    t = json.load(open(tpath))
    json.dump(t, open(out / "transcript.json", "w"))
    words = t["words"]
    replace_rows(db, "words", code, [dict(idx=i, start=w["start"], end=w["end"], word=w["text"]) for i, w in enumerate(words)])
    dur = db.execute("SELECT duration FROM reels WHERE shortcode=?", (code,)).fetchone()[0] or 0
    spoken = lambda a, b: " ".join(w["text"] for w in words if a <= w["start"] < b)
    first, last = (words[0]["start"] if words else None), (words[-1]["end"] if words else None)
    replace_rows(db, "hooks", code, [])
    db.execute("INSERT OR REPLACE INTO hooks (shortcode, spoken, onscreen, ending_spoken, ending_onscreen) VALUES (?,?,?,?,?)",
               (code, spoken(0, 3), db.execute("SELECT hook_onscreen FROM reels WHERE shortcode=?", (code,)).fetchone()[0],
                spoken(max(0, dur - 3), dur + 1), db.execute("SELECT end_text FROM reels WHERE shortcode=?", (code,)).fetchone()[0]))
    db.commit()
    nspan = (words[-1]["end"] - words[0]["start"]) if words else 0
    update(db, code, speech_status="ok", speech_lang=t.get("language"), n_words=len(words), words_per_s=(len(words) / dur if dur else 0),
           speech_frac=(sum(w["end"] - w["start"] for w in words) / dur if dur else 0), first_word_s=first, last_word_end_s=last,
           speech_gap_end=(dur - last) if last is not None else None, speech_conf=(sum(w.get("confidence", 0) for w in words) / len(words)) if words else None,
           hook_spoken=spoken(0, 3), ending_spoken=spoken(max(0, dur - 3), dur + 1), transcript_text=" ".join(w["text"] for w in words)[:4000])
    return t

if __name__ == "__main__":
    t = transcribe(sys.argv[1], sys.argv[2] if len(sys.argv) > 2 else None)
    print(None if t is None else (t["language"], len(t["words"])))
