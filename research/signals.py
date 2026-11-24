"""Extra signals per reel that may help explain views: engagement ratios, what commenters say, posting day and time, caption style and CTA,
first-frame text, loopability, speaking speed.   usage: signals.py   (research venv)"""
import os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import json, re, difflib
from datetime import datetime, timezone, timedelta
import numpy as np
from lib import *

IST = timedelta(hours=5, minutes=30)
RE = dict(
    song=re.compile(r"(song|music|track|audio|bgm|sound)\b.*\?|name of (the )?(song|music|track)|which (song|music|track)|(song|music|track) name|what('?s| is) (the )?(song|music|track)|\bsong\b\??\s*$", re.I),
    keyword=re.compile(r"keyword|comment (the )?['\"“”‘’]?\w+['\"“”‘’]?\s*$|send me|link (please|pls|plz)|\bdm\b|\bpls send\b", re.I),
    disagree=re.compile(r"\b(disagree|wrong|not true|nope|fake|cap|bs|overrated|lies|lie|nonsense|ridiculous|dumb|trash|cringe|toxic|bad take)\b", re.I),
    praise=re.compile(r"\b(facts|so true|true|real|love this|needed this|insane|fire|goat|legend|great|powerful|well said|best|amazing|beautiful|wow|exactly|truth)\b", re.I),
)
CTA = re.compile(r"\b(comment|follow|share|save|dm|link in bio|tag|subscribe|join|send|watch the full|full episode)\b", re.I)
EMOJI = re.compile("[\U0001F300-\U0001FAFF☀-➿⭐❤]")

def sim(a, b): return difflib.SequenceMatcher(None, re.sub(r"\W+", " ", (a or "").lower()).strip(), re.sub(r"\W+", " ", (b or "").lower()).strip()).ratio()

def main():
    db = connect()
    rows = db.execute("SELECT * FROM reels WHERE dl_status='ok' AND n_cuts IS NOT NULL").fetchall()
    snap = []
    for r in rows:
        f = REELS / r["page"] / f"{r['shortcode']}.info.json"
        try: snap.append(json.load(open(f)).get("epoch") or 0)
        except Exception: pass
    snapshot = float(np.median([s for s in snap if s])) if snap else datetime.now().timestamp()
    for r in rows:
        v = {}
        views = r["views"] or 0
        if views and r["ig_likes"] is not None: v["like_rate"] = r["ig_likes"] / views
        if views and r["ig_comment_count"] is not None: v["comment_rate"] = r["ig_comment_count"] / views
        # commenters (a sample of about ten per reel)
        try: com = json.load(open(REELS / r["page"] / f"{r['shortcode']}.info.json")).get("comments") or []
        except Exception: com = []
        texts = [(c.get("text") or "").strip() for c in com]
        if texts:
            n = len(texts)
            v["cm_n"] = n
            v["cm_song_ask"] = sum(1 for t in texts if RE["song"].search(t)) / n
            v["cm_tag"] = sum(1 for t in texts if "@" in t) / n
            v["cm_keyword"] = sum(1 for t in texts if RE["keyword"].search(t)) / n
            v["cm_disagree"] = sum(1 for t in texts if RE["disagree"].search(t)) / n
            v["cm_praise"] = sum(1 for t in texts if RE["praise"].search(t)) / n
            v["cm_emoji_only"] = sum(1 for t in texts if not re.search(r"[A-Za-zऀ-ॿ]", t)) / n
            v["cm_question"] = sum(1 for t in texts if "?" in t) / n
            v["cm_len"] = float(np.mean([len(t) for t in texts]))
        # posting day and time (IST: most of the audience)
        ts = r["ig_timestamp"]
        if ts:
            d = datetime.fromtimestamp(ts, timezone.utc) + IST
            v["post_weekday_ist"] = d.weekday(); v["post_hour_ist"] = d.hour; v["age_days"] = (snapshot - ts) / 86400
        # caption text
        cap = r["ig_caption"] or ""
        v["cap_len"] = len(cap); v["cap_empty"] = int(len(cap.strip()) == 0); v["cap_emoji"] = len(EMOJI.findall(cap))
        v["cap_hashtags"] = cap.count("#"); v["cap_mentions"] = cap.count("@"); v["cap_question"] = int("?" in cap)
        v["cap_cta"] = int(bool(CTA.search(cap))); v["cap_keyword_cta"] = int(bool(re.search(r"comment\s+['\"“”‘’]?\w+['\"“”‘’]?", cap, re.I)))
        v["cap_lines"] = len([l for l in cap.split("\n") if l.strip()])
        v["cap_starts_quote"] = int(cap.strip()[:1] in "\"'“‘")
        # first-frame text and loopability
        mj = ANALYSIS / r["shortcode"] / "moves.json"
        if mj.exists():
            m = json.load(open(mj)); v["first_text_s"] = m.get("first_caption_start")
            v["text_on_frame1"] = int(m.get("first_caption") == "already_on_screen")
        fl, ll = r["first_line"] or "", r["last_line"] or ""
        if fl and ll:
            s1 = sim(fl, ll)
            open_end = not re.search(r"[.?!।…][\"')\]]*$", ll.strip())
            starts_low = fl.strip()[:1].islower()
            v["loop_sim"] = s1
            v["loop_flow"] = int((open_end and starts_low) or s1 >= 0.5 or r["c_close_type"] in ("cut_mid_sentence", "loop_back"))
        # speaking speed (words per minute over the spoken stretch)
        if r["n_words"] and r["last_word_end_s"] is not None and r["first_word_s"] is not None and r["last_word_end_s"] - r["first_word_s"] > 3:
            v["wpm"] = r["n_words"] / (r["last_word_end_s"] - r["first_word_s"]) * 60
        update(db, r["shortcode"], **v)
    print(len(rows), "reels")

if __name__ == "__main__":
    main()
