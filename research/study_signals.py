"""Which extra signals line up with views (views relative to the page median).   usage: study_signals.py > file   (research venv)"""
import os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import json
from collections import defaultdict
import numpy as np
from scipy import stats as sps
from lib import *

db = connect()
R = [dict(r) for r in db.execute("SELECT * FROM reels WHERE dl_status='ok' AND n_cuts IS NOT NULL")]
by = defaultdict(list)
for r in R: by[r["page"]].append(r)
pm = {p: float(np.median([max(1, q["views"] or 1) for q in g])) for p, g in by.items()}
for r in R: r["rel"] = max(1, r["views"] or 1) / pm[r["page"]]
def conf(n): return "high" if n >= 30 else ("medium" if n >= 15 else "low")
def boot(v, k=800):
    v = np.asarray(v, float)
    if len(v) < 6: return "-"
    rng = np.random.RandomState(2); ms = [np.median(rng.choice(v, len(v))) for _ in range(k)]
    return f"{np.percentile(ms, 10):.2f}-{np.percentile(ms, 90):.2f}"
def md(h, rows): return "\n".join(["| " + " | ".join(h) + " |", "|" + "---|" * len(h)] + ["| " + " | ".join(str(x) for x in r) + " |" for r in rows])

print("### Continuous signals against views relative to the page (Spearman)\n")
rows = []
for k, lab in (("like_rate", "likes / views"), ("comment_rate", "comments / views"), ("cm_song_ask", "share of sampled comments asking for the song"), ("cm_tag", "share tagging a friend (@)"), ("cm_keyword", "share of 'comment the keyword' style"), ("cm_disagree", "share disagreeing"), ("cm_praise", "share praising"), ("cm_emoji_only", "share emoji-only"), ("cm_question", "share with a question"),
               ("cap_len", "caption length"), ("cap_emoji", "emoji in caption"), ("cap_hashtags", "hashtags in caption"), ("cap_mentions", "@mentions in caption"), ("wpm", "speaking speed (words per minute)"), ("loop_sim", "last line similar to first line"), ("first_text_s", "seconds until the first text"), ("post_hour_ist", "posting hour (IST)"), ("age_days", "age of the reel in days (a control)")):
    xs = [(r[k], r["rel"]) for r in R if r.get(k) is not None]
    if len(xs) >= 30:
        s = sps.spearmanr([x[0] for x in xs], [x[1] for x in xs]); rows.append([lab, len(xs), f"{s.correlation:.2f}", f"{s.pvalue:.3f}"])
print(md(["signal", "n", "rho", "p"], rows))

print("\n### Yes/no signals (median views relative to the page median)\n")
rows = []
def binary(k, lab, f=lambda v: bool(v)):
    a = [r["rel"] for r in R if r.get(k) is not None and f(r[k])]; b = [r["rel"] for r in R if r.get(k) is not None and not f(r[k])]
    if len(a) >= 8 and len(b) >= 8:
        try: p = sps.mannwhitneyu(a, b).pvalue
        except Exception: p = float("nan")
        rows.append([lab, len(a), conf(len(a)), round(float(np.median(a)), 2), boot(a), len(b), round(float(np.median(b)), 2), f"{p:.3f}"])
binary("cap_cta", "caption has a call to action (comment, follow, share, tag...)")
binary("cap_keyword_cta", "caption says 'comment <word>' (DM-keyword style)")
binary("cap_question", "caption has a question")
binary("cap_empty", "caption is empty")
binary("cap_starts_quote", "caption starts with a quote")
binary("cap_mentions", "caption tags another account (@)")
binary("text_on_frame1", "text on screen from the first frame")
binary("loop_flow", "last line flows back into the first (loopable)")
binary("cm_song_ask", "at least one sampled comment asks for the song")
binary("cm_tag", "at least one sampled comment tags a friend")
binary("cm_keyword", "at least one comment is a keyword comment")
binary("cm_disagree", "at least one comment disagrees")
print(md(["signal", "yes: reels", "confidence", "yes: median", "80% range", "no: reels", "no: median", "p"], rows))

print("\n### Posting day (IST) and time\n")
rows = []
names = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]
for d in range(7):
    g = [r["rel"] for r in R if r.get("post_weekday_ist") == d]
    if g: rows.append([names[d], len(g), conf(len(g)), round(float(np.median(g)), 2), boot(g)])
print(md(["day", "reels", "confidence", "median vs page median", "80% range"], rows))
try:
    kw = sps.kruskal(*[[r["rel"] for r in R if r.get("post_weekday_ist") == d] for d in range(7)]); print(f"\nKruskal-Wallis across weekdays: p = {kw.pvalue:.3f}")
except Exception: pass
rows = []
for a, b in ((0, 4), (4, 8), (8, 12), (12, 16), (16, 20), (20, 24)):
    g = [r["rel"] for r in R if r.get("post_hour_ist") is not None and a <= r["post_hour_ist"] < b]
    if g: rows.append([f"{a:02d}-{b:02d}h", len(g), conf(len(g)), round(float(np.median(g)), 2), boot(g)])
print("\n" + md(["posted (IST)", "reels", "confidence", "median vs page median", "80% range"], rows))
rows = []
for a, b in ((0, 30), (30, 90), (90, 180), (180, 365), (365, 9999)):
    g = [r["rel"] for r in R if r.get("age_days") is not None and a <= r["age_days"] < b]
    if g: rows.append([f"{a}-{b if b < 9999 else '+'} days", len(g), round(float(np.median(g)), 2)])
print("\nAge (a reel that is older has had more time to collect views; this is the control):\n\n" + md(["age", "reels", "median vs page median"], rows))

if any(r.get("h_guest_fame") for r in R):
    print("\n### Guest fame (judged for the 567 hook-library reels, all with 100k+ views)\n")
    rows = []
    for k in ("famous", "semi", "unknown", "none"):
        g = [r["rel"] for r in R if r.get("h_guest_fame") == k]
        if g: rows.append([k, len(g), conf(len(g)), round(float(np.median(g)), 2), boot(g), int(np.median([r["views"] for r in R if r.get("h_guest_fame") == k]))])
    print(md(["who is in it", "reels", "confidence", "median vs page median", "80% range", "median views"], rows))
    print("\nNote: this set is every reel with 100k+ views, so every group is already a reasonably high-view group; compare groups with each other, not with the whole study.")
print("\n### Engagement\n")
print(f"Median likes/views {np.median([r['like_rate'] for r in R if r.get('like_rate')])*100:.1f}%, median comments/views {np.median([r['comment_rate'] for r in R if r.get('comment_rate')])*100:.3f}%. Sampled comments per reel: median {int(np.median([r['cm_n'] for r in R if r.get('cm_n')]))}.")
tot = defaultdict(int); n = 0
for r in R:
    if r.get("cm_n"):
        n += r["cm_n"]
        for k in ("cm_song_ask", "cm_tag", "cm_keyword", "cm_disagree", "cm_praise", "cm_emoji_only"): tot[k] += r[k] * r["cm_n"]
print("Of all sampled comments (n=%d): " % n + ", ".join(f"{k[3:].replace('_', ' ')} {100*v/n:.1f}%" for k, v in tot.items()))
