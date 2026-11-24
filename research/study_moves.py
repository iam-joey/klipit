"""Tables for the 'Edit moves' section: openings, transitions, endings, caption motion, by type, recipe and page, with views against the page median,
timings, easing and example reels, plus the reviewer check.   usage: study_moves.py > file   (research venv)"""
import os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import json, glob
from collections import Counter, defaultdict
import numpy as np
from lib import *

db = connect()
R = [dict(r) for r in db.execute("SELECT * FROM reels WHERE dl_status='ok' AND open_move IS NOT NULL")]
by = defaultdict(list)
for r in R: by[r["page"]].append(r)
pm = {p: float(np.median([max(1, q["views"] or 1) for q in g])) for p, g in by.items()}
for r in R: r["rel"] = max(1, r["views"] or 1) / pm[r["page"]]
for r in R:
    for k in ("trans_types", "cap_in_types", "cap_out_types"):
        try: r[k] = json.loads(r[k]) if isinstance(r.get(k), str) else (r.get(k) or {})
        except Exception: r[k] = {}
def conf(n): return "high" if n >= 30 else ("medium" if n >= 15 else "low")
def boot(v, k=600):
    v = np.asarray(v, float)
    if len(v) < 6: return "-"
    rng = np.random.RandomState(3); ms = [np.median(rng.choice(v, len(v))) for _ in range(k)]
    return f"{np.percentile(ms, 10):.2f}-{np.percentile(ms, 90):.2f}"
def md(h, rows): return "\n".join(["| " + " | ".join(h) + " |", "|" + "---|" * len(h)] + ["| " + " | ".join(str(x) for x in r) + " |" for r in rows])
def fmt(n): return f"{n/1e6:.1f}m" if n >= 1e6 else f"{n/1e3:.0f}k"
def link(r): return f"[{fmt(r['views'])} {r['page']}]({r['url']})"
def med(v, n=0):
    v = [x for x in v if x is not None]; return round(float(np.median(v)), n) if v else "-"
def iqr(v):
    v = [x for x in v if x is not None]; return f"{int(np.percentile(v, 25))}-{int(np.percentile(v, 75))}" if len(v) >= 4 else "-"
def toppages(g, n=3): return ", ".join(f"{p} {c}" for p, c in Counter(r["page"] for r in g).most_common(n))
def toprecipes(g, n=3): return ", ".join(f"{p} {c}" for p, c in Counter(r["j_recipe"] for r in g).most_common(n))
def examples(g, n=2): return "; ".join(link(r) for r in sorted(g, key=lambda r: -(r["views"] or 0))[:n])

V = {}
for f in glob.glob(str(ANALYSIS / "_verify_*.json")): V.update(json.load(open(f)))

print(f"Reels measured: {len(R)}. Frame rate of the measurement: 30 per second (one frame = 33 ms), so every timing below has a resolution of about 33 ms.\n")
print("#### Opening moves (the first 2.5 s)\n")
g = defaultdict(list)
for r in R: g[r["open_move"]].append(r)
rows = []
for k, rs in sorted(g.items(), key=lambda x: -len(x[1])):
    rel = [r["rel"] for r in rs]
    rows.append([k, len(rs), f"{100*len(rs)/len(R):.0f}%", conf(len(rs)), round(float(np.median(rel)), 2), boot(rel), med([r["open_ms"] for r in rs if r["open_ms"]]), iqr([r["open_ms"] for r in rs if r["open_ms"]]), toppages(rs, 3), toprecipes(rs, 2), examples(rs)])
print(md(["move", "reels", "share", "confidence", "views vs page median", "80% range", "duration ms (median)", "duration ms (middle half)", "main pages", "main recipes", "two example reels"], rows))
print("\nEasing of the timed openings (how the move accelerates):\n")
rows = []
for k in ("vertical_open", "scale_up", "horizontal_open", "fade_up", "slide_in"):
    rs = [r for r in g.get(k, []) if r["open_ease"]]
    if rs:
        c = Counter(r["open_ease"] for r in rs); rows.append([k, len(rs), ", ".join(f"{a} {100*b//len(rs)}%" for a, b in c.most_common())])
print(md(["move", "reels", "easing"], rows))
vo = g.get("vertical_open", [])
if vo:
    print("\nVertical open from the middle, in numbers (to rebuild it): the picture starts as a band %d%% of its final height (middle half %d%% to %d%%) at the vertical centre, full width, and opens up and down to full height in %d ms (middle half %s ms)."
          % (100 * np.median([r["open_start_ratio"] for r in vo if r["open_start_ratio"]] or [0]), 0, 0, np.median([r["open_ms"] for r in vo if r["open_ms"]] or [0]), iqr([r["open_ms"] for r in vo if r["open_ms"]])) if False else "")
    hs = [r for r in vo if r["open_ms"]]
    print(f"\nVertical open, to rebuild it: {len(vo)} reels; it runs a median {med([r['open_ms'] for r in hs])} ms (middle half {iqr([r['open_ms'] for r in hs])} ms); origin is the middle of the frame in {100*sum(1 for r in vo if r['open_origin']=='middle')//len(vo)}% of them; easing: {', '.join(f'{a} {100*b//len(vo)}%' for a, b in Counter(r['open_ease'] for r in vo).most_common())}.")
print("\nFirst text line in the opening:\n")
fc = Counter("already on screen in frame 1" if r["open_first_caption"] == "already_on_screen" else "appears later" for r in R)
print(", ".join(f"{k}: {v} ({100*v//len(R)}%)" for k, v in fc.items()))
print("\nOpening move by recipe (share of the recipe's reels):\n")
rec = defaultdict(list)
for r in R: rec[r["j_recipe"]].append(r)
moves_list = [k for k, _ in Counter(r["open_move"] for r in R).most_common(6)]
print(md(["recipe", "reels"] + moves_list, [[k, len(rs)] + [f"{100*sum(1 for r in rs if r['open_move']==m)//len(rs)}%" for m in moves_list] for k, rs in sorted(rec.items(), key=lambda x: -len(x[1]))]))
print("\nOpening move by page:\n")
print(md(["page", "reels"] + moves_list, [[p, len(rs)] + [f"{100*sum(1 for r in rs if r['open_move']==m)//len(rs)}%" for m in moves_list] for p, rs in by.items()]))

print("\n#### Transitions between shots\n")
tt = Counter(); reels_with = defaultdict(list); ms_by = defaultdict(list)
for t in db.execute("SELECT m.shortcode, m.type, m.ms FROM moves m WHERE kind='transition'").fetchall():
    if t["type"] == "unknown": continue
    tt[t["type"]] += 1; ms_by[t["type"]].append(t["ms"])
rmap = {r["shortcode"]: r for r in R}
for r in R:
    for k, v in r["trans_types"].items(): reels_with[k].append(r)
tot = sum(tt.values())
rows = []
for k, n in tt.most_common():
    rs = reels_with[k]; rel = [r["rel"] for r in rs]
    rows.append([k, n, f"{100*n/tot:.1f}%", len(rs), conf(len(rs)), round(float(np.median(rel)), 2), boot(rel), med(ms_by[k]), toppages(rs, 3), examples(rs)])
print(md(["transition", "count (of %d sampled)" % tot, "share", "reels that use it", "confidence", "views vs page median (reels that use it)", "80% range", "duration ms (median)", "main pages", "two example reels"], rows))
print("\nShare of each reel's sampled transitions that are not a plain hard cut, by recipe:\n")
print(md(["recipe", "reels", "median non-hard share", "reels with 3+ special transitions"], [[k, len(rs), f"{100*np.median([ (r['trans_nonhard'] or 0)/max(1,r['trans_n'] or 1) for r in rs]):.0f}%", sum(1 for r in rs if (r['trans_nonhard'] or 0) >= 3)] for k, rs in sorted(rec.items(), key=lambda x: -len(x[1]))]))
print("\nBy page: share of sampled transitions by type (hard cut / gradual / flash / dip to black / light leak):\n")
rows = []
for p, rs in by.items():
    c = Counter()
    for r in rs:
        for k, v in r["trans_types"].items(): c[k] += v
    n = sum(c.values()) or 1
    rows.append([p, n] + [f"{100*c[k]//n}%" for k in ("hard_cut", "gradual", "flash", "dip_to_black", "light_leak")])
print(md(["page", "transitions sampled", "hard cut", "gradual", "flash", "dip to black", "light leak"], rows))

print("\n#### Endings\n")
g = defaultdict(list)
for r in R: g[r["end_move"]].append(r)
rows = []
for k, rs in sorted(g.items(), key=lambda x: -len(x[1])):
    rel = [r["rel"] for r in rs]
    rows.append([k, len(rs), f"{100*len(rs)//len(R)}%", conf(len(rs)), round(float(np.median(rel)), 2), boot(rel), med([r["end_move_ms"] for r in rs if r["end_move_ms"]]), toppages(rs, 3), examples(rs)])
print(md(["ending move", "reels", "share", "confidence", "views vs page median", "80% range", "fade ms (median)", "main pages", "two example reels"], rows))
print("\nThe end card (logo, handle) - how its content arrives:\n")
g = defaultdict(list)
for r in R:
    if r["end_card_motion"] and r["end_card_motion"] != "none": g[r["end_card_motion"]].append(r)
rows = []
for k, rs in sorted(g.items(), key=lambda x: -len(x[1])):
    rel = [r["rel"] for r in rs]
    rows.append([k, len(rs), conf(len(rs)), round(float(np.median(rel)), 2), med([r["end_card_ms"] for r in rs if r["end_card_ms"]]), toppages(rs, 3), examples(rs)])
print(md(["card motion", "reels", "confidence", "views vs page median", "ms (median)", "main pages", "two example reels"], rows))
cl = [json.load(open(ANALYSIS / r["shortcode"] / "moves.json")).get("card_len") for r in R if r["end_card_motion"] not in (None, "none")]
cl = [c for c in cl if c]
if cl: print(f"\nCard length: median {int(np.median(cl)*1000)} ms (middle half {int(np.percentile(cl,25)*1000)}-{int(np.percentile(cl,75)*1000)} ms) over {len(cl)} reels with an end card.")

print("\n#### Caption motion\n")
ci = Counter(); co = Counter()
for r in R:
    for k, v in r["cap_in_types"].items(): ci[k] += v
    for k, v in r["cap_out_types"].items(): co[k] += v
print(f"Sampled caption lines: {sum(ci.values())+0} entering, {sum(co.values())} leaving (up to 8 per reel). Automatic labels: entering {dict(ci)}, leaving {dict(co)}.")
rv = Counter(v["cap_in"] for v in V.values())
print(f"\nWhat reviewers saw on the {len(V)} filmstrips for the first caption line: {dict(rv)} - so of the lines they could judge ({rv['cut']+rv['fade']+rv['pop_scale']+rv['slide_up']+rv['slide_down']+rv['slide_side']+rv['typewriter']}), {100*rv['cut']//max(1,(rv['cut']+rv['fade']+rv['pop_scale']+rv['slide_up']+rv['slide_down']+rv['slide_side']+rv['typewriter']))}% appeared in a single frame.")
print("\nCaption animation inventory by page (from the 4 fps text tracks and colour sampling; first caption entry from the filmstrips is above):\n")
rows = []
for p, rs in by.items():
    n = len(rs)
    wr = lambda k: f"{100*np.mean([ (r.get(k) or 0) for r in rs if r.get(k) is not None]):.0f}%"
    rows.append([p, n, wr("caption_anim_word"), wr("caption_anim_phrase"), wr("caption_anim_build"), wr("caption_anim_pop"),
                 f"{100*np.mean([bool(json.loads(r['caption_accent_colors'] or '[]')) if isinstance(r.get('caption_accent_colors'), str) else bool(r.get('caption_accent_colors')) for r in rs]):.0f}%",
                 f"{100*np.mean([ (r.get('caption_caps') or 0) > 0.6 for r in rs]):.0f}%", Counter(r["caption_color"] for r in rs if r["caption_color"]).most_common(1)[0][0] if any(r["caption_color"] for r in rs) else "-",
                 f"{100*np.mean([ r.get('cap_in_dominant') == 'cut' for r in rs]):.0f}%"])
print(md(["page", "reels", "single-word swaps", "phrase held", "words added one by one", "pop/size animation", "has an accent-colour word", "mostly capitals", "main colour"], [r[:-1] for r in rows]))
print("\n#### Reviewer check of the automatic labels (blind, on %d reels, 140 filmstrips; the same reels were used to tune the thresholds, so real accuracy is a little lower)\n" % len(V))
