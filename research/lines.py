"""First and last spoken sentence of every reel (or the first/last on-screen text when nobody speaks), into the database."""
import os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import re
from lib import *
db = connect()
END = re.compile(r"[.?!।…]+[\"')\]]*$")
def sentences(words):
    out, cur = [], []
    for w in words:
        cur.append(w)
        if END.search(w["word"]): out.append(cur); cur = []
    if cur: out.append(cur)
    return out
n = 0
for r in db.execute("SELECT shortcode, hook_onscreen, end_text FROM reels WHERE dl_status='ok' AND n_cuts IS NOT NULL").fetchall():
    ws = [dict(w) for w in db.execute("SELECT idx,start,end,word FROM words WHERE shortcode=? ORDER BY idx", (r["shortcode"],))]
    if ws:
        ss = sentences(ws)
        # a first "sentence" of one or two words ("Yeah.", "Listen.") is a filler: join it with the next
        first = ss[0] + (ss[1] if len(ss[0]) <= 2 and len(ss) > 1 else [])
        last = ss[-1] if len(ss[-1]) >= 3 or len(ss) == 1 else ss[-2] + ss[-1]
        update(db, r["shortcode"], first_line=" ".join(w["word"] for w in first)[:200], last_line=" ".join(w["word"] for w in last)[:200], last_line_start=last[0]["start"], last_line_end=last[-1]["end"], first_line_source="speech")
    else:
        update(db, r["shortcode"], first_line=(r["hook_onscreen"] or "").replace(" | ", " / ")[:200], last_line=(r["end_text"] or "")[:200], first_line_source="screen")
    n += 1
print(n)
