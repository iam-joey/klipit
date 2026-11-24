"""What the 100k-1M reels look like next to the 1M+ reels (and the under-100k ones).   usage: study_mid.py > file   (research venv)"""
import os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import json
from collections import Counter, defaultdict
import numpy as np
from scipy import stats as sps
from lib import *
db = connect()
R = [dict(r) for r in db.execute("SELECT * FROM reels WHERE dl_status='ok' AND n_cuts IS NOT NULL")]
def grp(r):
    v = r["views"] or 0
    return "1M+" if v >= 1e6 else ("100k-1M" if v >= 1e5 else "under 100k")
for r in R: r["g"] = grp(r)
G = {k: [r for r in R if r["g"] == k] for k in ("1M+", "100k-1M", "under 100k")}
def md(h, rows): return "\n".join(["| " + " | ".join(h) + " |", "|" + "---|" * len(h)] + ["| " + " | ".join(str(x) for x in r) + " |" for r in rows])
def pc(n, d): return f"{100*n/d:.0f}%" if d else "-"
print("#### Size of the groups\n")
print(md(["group", "reels", "share of reels", "views in total", "median views"], [[k, len(v), pc(len(v), len(R)), f"{sum(r['views'] for r in v)/1e6:.0f}m", f"{int(np.median([r['views'] for r in v])):,}"] for k, v in G.items()]))
print("\n#### Pages: how many reels each page has in each group\n")
rows = []
for p in dict.fromkeys(r["page"] for r in R):
    rows.append([p] + [sum(1 for r in G[k] if r["page"] == p) for k in G] + [pc(sum(1 for r in G["1M+"] if r["page"] == p), max(1, sum(1 for r in R if r["page"] == p)))])
print(md(["page", "1M+", "100k-1M", "under 100k", "share of the page's reels at 1M+"], rows))

def cat(key, label, minn=8):
    vals = [k for k, _ in Counter(r.get(key) for r in R if r.get(key)).most_common()]
    rows = []
    a, b = G["1M+"], G["100k-1M"]
    for v in vals:
        na, nb = sum(1 for r in a if r.get(key) == v), sum(1 for r in b if r.get(key) == v)
        if na + nb < minn: continue
        try: p = sps.fisher_exact([[na, len(a) - na], [nb, len(b) - nb]])[1]
        except Exception: p = float("nan")
        rows.append([v, f"{na} ({pc(na, len(a))})", f"{nb} ({pc(nb, len(b))})", f"{p:.3f}"])
    print(f"\n#### {label}\n"); print(md([label, f"1M+ (n={len(a)})", f"100k-1M (n={len(b)})", "p (Fisher)"], rows))
cat("j_recipe", "Recipe"); cat("c_topic_fine", "Topic"); cat("c_open_type", "Opening type"); cat("c_close_type", "Closing type"); cat("open_move", "Opening move"); cat("arc_shape", "Arc shape"); cat("c_emotion", "Emotion"); cat("c_language", "Language", 5)

print("\n#### Measured numbers (median; p from a rank test)\n")
rows = []
for k, lab in (("duration", "length s"), ("n_cuts", "cuts"), ("cuts_per_s", "cuts per s"), ("avg_shot_s", "avg shot s"), ("caption_words_per_screen", "words on screen"), ("text_events_per_s", "text changes per s"), ("punch_per_s", "zoom punches per s"), ("music_vs_voice_db", "music vs voice dB"), ("first_word_s", "first word at s"), ("wpm", "speaking speed wpm"), ("frac_dark", "dark share"), ("arc_peak_frac", "peak position"), ("like_rate", "likes/views"), ("cm_tag", "share of comments tagging a friend")):
    a = [r[k] for r in G["1M+"] if r.get(k) is not None]; b = [r[k] for r in G["100k-1M"] if r.get(k) is not None]; c = [r[k] for r in G["under 100k"] if r.get(k) is not None]
    if len(a) > 8 and len(b) > 8:
        p = sps.mannwhitneyu(a, b).pvalue
        rows.append([lab, f"{np.median(a):.2f}", f"{np.median(b):.2f}", f"{np.median(c):.2f}" if c else "-", f"{len(a)}/{len(b)}/{len(c)}", f"{p:.3f}"])
print(md(["measure", "1M+", "100k-1M", "under 100k", "n (1M+/mid/low)", "p (1M+ vs mid)"], rows))
print("\n#### Binary features (share of reels)\n")
rows = []
for k, lab in (("end_dark", "dark or logo end"), ("intro_reveal", "reveal at the start"), ("stacked_layout", "stacked layout"), ("cuts_beat_aligned", "cuts on the beat"), ("cap_cta", "CTA in caption"), ("loop_flow", "loopable"), ("text_on_frame1", "text on frame 1")):
    a = [r[k] for r in G["1M+"] if r.get(k) is not None]; b = [r[k] for r in G["100k-1M"] if r.get(k) is not None]; c = [r[k] for r in G["under 100k"] if r.get(k) is not None]
    if a and b:
        p = sps.fisher_exact([[sum(1 for x in a if x), sum(1 for x in a if not x)], [sum(1 for x in b if x), sum(1 for x in b if not x)]])[1]
        rows.append([lab, pc(sum(1 for x in a if x), len(a)), pc(sum(1 for x in b if x), len(b)), pc(sum(1 for x in c if x), len(c)), f"{p:.3f}"])
print(md(["feature", "1M+", "100k-1M", "under 100k", "p"], rows))
# hook library: types and fame for 100k+
H = [r for r in R if r.get("h_why") and (r["views"] or 0) >= 1e5]
print(f"\n#### Cleaned hook entries (n={len(H)}): hook type and who is in it\n")
for key, lab in (("h_type", "hook type"), ("h_guest_fame", "who is in it")):
    vals = [k for k, _ in Counter(r[key] for r in H if r.get(key)).most_common()]
    a = [r for r in H if r["g"] == "1M+"]; b = [r for r in H if r["g"] == "100k-1M"]
    print(md([lab, f"1M+ (n={len(a)})", f"100k-1M (n={len(b)})"], [[v, pc(sum(1 for r in a if r.get(key) == v), len(a)), pc(sum(1 for r in b if r.get(key) == v), len(b))] for v in vals]) + "\n")

print("\n#### Same comparison inside pages (pages with at least 6 reels in both groups)\n")
pages = [p for p in dict.fromkeys(r["page"] for r in R) if sum(1 for r in G["1M+"] if r["page"] == p) >= 6 and sum(1 for r in G["100k-1M"] if r["page"] == p) >= 6]
print("Pages used: " + ", ".join(pages) + f" ({sum(1 for r in G['1M+'] if r['page'] in pages)} reels at 1M+, {sum(1 for r in G['100k-1M'] if r['page'] in pages)} at 100k-1M).\n")
rows = []
for k, lab in (("duration", "length s"), ("n_cuts", "cuts"), ("cuts_per_s", "cuts per s"), ("avg_shot_s", "avg shot s"), ("caption_words_per_screen", "words on screen"), ("text_events_per_s", "text changes per s"), ("music_vs_voice_db", "music vs voice dB"), ("first_word_s", "first word at s"), ("wpm", "speaking speed wpm"), ("like_rate", "likes/views"), ("cm_tag", "comments tagging a friend")):
    diffs = []; a_all = []; b_all = []
    for p in pages:
        a = [r[k] for r in G["1M+"] if r["page"] == p and r.get(k) is not None]; b = [r[k] for r in G["100k-1M"] if r["page"] == p and r.get(k) is not None]
        if len(a) >= 4 and len(b) >= 4: diffs.append(np.mean(a) - np.mean(b)); a_all += a; b_all += b
    if len(diffs) >= 4:
        rows.append([lab, f"{np.mean(a_all):.2f}", f"{np.mean(b_all):.2f}", f"{sum(1 for d in diffs if d > 0)} of {len(diffs)}", f"{sps.mannwhitneyu(a_all, b_all).pvalue:.3f}"])
print(md(["measure", "1M+ mean", "100k-1M mean", "pages where 1M+ is higher", "p"], rows))
for key, lab in (("c_open_type", "Opening type"), ("c_close_type", "Closing type"), ("c_topic_fine", "Topic")):
    a = [r for r in G["1M+"] if r["page"] in pages]; b = [r for r in G["100k-1M"] if r["page"] in pages]
    vals = [k for k, _ in Counter(r.get(key) for r in a + b if r.get(key)).most_common(8)]
    print(f"\n{lab} inside those pages:\n"); print(md([lab, f"1M+ (n={len(a)})", f"100k-1M (n={len(b)})"], [[v, pc(sum(1 for r in a if r.get(key) == v), len(a)), pc(sum(1 for r in b if r.get(key) == v), len(b))] for v in vals]))
