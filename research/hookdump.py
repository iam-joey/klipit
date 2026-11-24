"""Dump for the hook library: the reels with 1M+ views and the top 5 of each page, with what is said and shown in the first 3 s.
usage: hookdump.py <out prefix>   writes <prefix>_0.txt .. _3.txt and prints the count"""
import os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import json
from lib import *
db = connect()
rows = db.execute("SELECT * FROM reels WHERE dl_status='ok' AND n_cuts IS NOT NULL AND (views>=100000 OR rank<=5) AND h_why IS NULL ORDER BY views DESC").fetchall()
c = lambda s, n: (s or "").replace("\n", " ").replace("|", "/")[:n]
parts = [[], [], [], []]
for k, r in enumerate(rows):
    V = json.load(open(ANALYSIS / r["shortcode"] / "visual.json"))
    ev = [e for e in V["events"] if e["start"] < 3.2 and e["conf"] > 0.45][:12]
    words = [dict(w) for w in db.execute("SELECT start, word FROM words WHERE shortcode=? AND start<3.4 ORDER BY idx", (r["shortcode"],))]
    lines = [f"## {r['shortcode']} {r['page']} #{r['rank']} views={r['views']} {r['duration']:.0f}s lang={r['speech_lang'] or '-'}",
             f"  said in first 3 s: {' '.join(w['word'] for w in words)}",
             f"  first sentence: {c(r['first_line'], 200)}",
             f"  transcript start: {c(r['transcript_text'], 260)}",
             "  on-screen events (start, seconds shown, conf, position, height) : " + " || ".join(f"{e['text'][:50]} [{e['start']:.1f},{e['end']-e['start']:.1f},{e['conf']:.2f},{e['pos']},{e['height_frac']:.2f}]" for e in ev),
             f"  title bar: {c(r['title_bar_text'], 50)} | IG caption: {c(r['ig_caption'], 170)}",
             f"  earlier labels: topic={r['c_topic_fine']} open_type={r['c_open_type']} angle={c(r['c_angle'], 110)} promise={c(r['c_open_promise'], 80)} emotion={r['c_emotion']}"]
    parts[k % 4].append("\n".join(lines))
for i, p in enumerate(parts):
    open(f"{sys.argv[1]}_{i}.txt", "w").write("\n".join(p) + "\n")
print(len(rows), [len(p) for p in parts])
