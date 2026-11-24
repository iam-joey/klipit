"""Aggregate the whole study into tables (markdown) for report/full.md: recipes, hit vs weak, hooks, topics, length, songs.
usage: study.py > ~/clipkit-research/report/_study_tables.md   (run with the research venv)"""
import os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import json, re, statistics as st
from collections import Counter, defaultdict
import numpy as np
from scipy import stats as sps
from lib import *

db = connect()
R = [dict(r) for r in db.execute("SELECT * FROM reels WHERE dl_status='ok' AND visual_done IS NOT NULL")] if False else [dict(r) for r in db.execute("SELECT * FROM reels WHERE dl_status='ok' AND n_cuts IS NOT NULL")]
for r in R:
    for k in ("j_broll", "j_features", "caption_accent_colors"):
        try: r[k] = json.loads(r[k]) if isinstance(r.get(k), str) else (r.get(k) or [])
        except Exception: r[k] = [r[k]] if r.get(k) else []
for r in R:   # the page-level agreement: ventormen follows the C layout (a graded look does not make it a street interview); K cards are D's music-led cousin
    if r.get("j_template") == "E" and r["page"] == "ventormen": r["j_template"] = "C"
    if r.get("j_template") == "K": r["j_template"] = "D"
def med(v, n=2):
    v = [x for x in v if x is not None]; return round(float(np.median(v)), n) if v else None
def pct(v):
    v = [x for x in v if x is not None]; return round(100 * float(np.mean(v))) if v else None
def top(c, n=3): return ", ".join(f"{k} ({v})" for k, v in c.most_common(n)) or "-"
def md(head, rows): return "\n".join(["| " + " | ".join(head) + " |", "|" + "---|" * len(head)] + ["| " + " | ".join(str(x) for x in r) + " |" for r in rows])
def views(r): return r["views"] or 0
def fmt(n): return f"{n/1e6:.1f}m" if n >= 1e6 else (f"{n/1e3:.0f}k" if n >= 1e3 else str(n))

print(f"# Study tables (n = {len(R)} analysed reels, {len({r['page'] for r in R})} pages)\n")
print(md(["page", "analysed", "median views", "max views", "median len s", "median cuts/s"],
         [[p, len(g), fmt(med([views(r) for r in g], 0)), fmt(max(views(r) for r in g)), med([r["duration"] for r in g], 0), med([r["cuts_per_s"] for r in g])] for p in dict.fromkeys(r["page"] for r in R) for g in [[r for r in R if r["page"] == p]]]))

# ---- recipes
print("\n## Recipes (by template letter)\n")
rows = []
G = defaultdict(list)
for r in R: G[r.get("j_template") or "?"].append(r)
for t, g in sorted(G.items(), key=lambda x: -len(x[1])):
    pos = Counter(max(("top", "middle", "bottom"), key=lambda k: r["caption_pos_" + k]) for r in g if r.get("caption_pos_top") is not None)
    bl = Counter(b for r in g for b in r["j_broll"] if b != "none")
    feats = Counter(f for r in g for f in r["j_features"])
    cols = Counter(r["caption_color"] for r in g if r.get("caption_color"))
    rows.append([t, len(g), top(Counter(r["page"] for r in g), 3), fmt(med([views(r) for r in g], 0)), med([r["duration"] for r in g], 0), med([r["cuts_per_s"] for r in g]), med([r["avg_shot_s"] for r in g], 1),
                 med([r["caption_words_per_screen"] for r in g], 0), top(pos, 2), pct([(r.get("caption_caps") or 0) > 0.6 for r in g if r.get("caption_caps") is not None]), top(cols, 2), top(Counter(r.get("caption_anim") for r in g if r.get("caption_anim")), 2),
                 top(bl, 3), top(Counter(r.get("j_look") for r in g), 2), med([r["punch_per_s"] for r in g]), pct([r["music_present"] for r in g]), med([r["music_vs_voice_db"] for r in g], 1), med([r["cuts_on_beat_lift"] for r in g]),
                 pct([r["cuts_beat_aligned"] for r in g]), top(Counter(r.get("j_hook_type") for r in g), 2), top(Counter(r.get("j_ending_type") for r in g), 2), pct([r["intro_reveal"] for r in g]), pct([r["end_dark"] for r in g]), top(feats, 4)])
print(md(["template", "n", "pages", "median views", "len s", "cuts/s", "shot s", "words/screen", "caption position", "% caps", "colour", "animation", "B-roll", "look", "punch/s", "% music", "bed dB", "beat lift", "% beat-cut", "hooks", "endings", "% scale-up", "% dark end", "features"], rows))

# ---- hit vs weak: within each page compare the top quarter with the bottom quarter by views
print("\n## Hit versus weak (within page: top quarter vs bottom quarter by views)\n")
metrics = [("duration", "length s"), ("n_cuts", "cuts"), ("cuts_per_s", "cuts per s"), ("avg_shot_s", "avg shot s"), ("text_events_per_s", "text changes per s"), ("caption_words_per_screen", "words on screen"),
           ("caption_caps", "share caps"), ("frac_talking_head", "talking-head share"), ("punch_per_s", "punch-ins per s"), ("first_word_s", "first word at s"), ("words_per_s", "words per s"),
           ("music_vs_voice_db", "music vs voice dB"), ("music_swell_db", "music swell dB"), ("cuts_on_beat_lift", "beat lift"), ("end_dark", "dark/logo end"), ("intro_reveal", "scale-up intro"), ("frac_dark", "dark share"), ("frac_desaturated", "desaturated share"), ("static_area", "fixed-background share")]
by = defaultdict(list)
for r in R: by[r["page"]].append(r)
rows = []
for k, label in metrics:
    hi, lo, diffs = [], [], []
    for p, g in by.items():
        g = sorted([r for r in g if r.get(k) is not None], key=views, reverse=True)
        q = max(2, len(g) // 4)
        if len(g) < 8: continue
        h, l = [r[k] for r in g[:q]], [r[k] for r in g[-q:]]
        hi += h; lo += l; diffs.append(np.mean(h) - np.mean(l))
    if len(diffs) < 5: continue
    try: p = sps.mannwhitneyu(hi, lo).pvalue
    except Exception: p = float("nan")
    npos = sum(1 for d in diffs if d > 0)
    rows.append([label, len(hi), len(lo), round(float(np.mean(hi)), 2), round(float(np.mean(lo)), 2), f"{npos} of {len(diffs)}", f"{p:.3f}"])
print(md(["measure", "n top", "n bottom", "mean top", "mean bottom", "pages where top is higher", "p (rank test)"], rows))

# ---- length vs views
print("\n## Length against views (views relative to the page median, so a big page does not dominate)\n")
rel = []
for p, g in by.items():
    m = np.median([views(r) for r in g])
    for r in g: rel.append((r["duration"], views(r) / m if m else 0, r))
bins = [(0, 10), (10, 15), (15, 20), (20, 30), (30, 45), (45, 60), (60, 1e9)]
rows = []
for a, b in bins:
    g = [x for x in rel if a <= x[0] < b]
    if g: rows.append([f"{a}-{b if b < 1e8 else '+'}s", len(g), round(float(np.median([x[1] for x in g])), 2), fmt(med([views(x[2]) for x in g], 0)), round(100 * float(np.mean([x[1] >= 2 for x in g])))])
print(md(["length", "reels", "median views vs page median", "median views", "% at 2x page median or more"], rows))
rs = sps.spearmanr([x[0] for x in rel], [x[1] for x in rel]); print(f"\nSpearman length vs relative views: rho {rs.correlation:.2f}, p {rs.pvalue:.3f}, n {len(rel)}")

# ---- topics
print("\n## Topics\n")
tg = defaultdict(list)
for r in R: tg[r.get("j_topic") or "?"].append(r)
rows = []
for t, g in sorted(tg.items(), key=lambda x: -sum(views(r) for r in x[1])):
    rel_t = [views(r) / (np.median([views(q) for q in by[r['page']]]) or 1) for r in g]
    rows.append([t, len(g), fmt(sum(views(r) for r in g)), fmt(med([views(r) for r in g], 0)), round(float(np.median(rel_t)), 2), top(Counter(r["page"] for r in g), 3)])
print(md(["topic", "reels", "total views", "median views", "median vs page median", "main pages"], rows))

# ---- hooks
print("\n## Hooks\n")
hg = defaultdict(list)
for r in R: hg[r.get("j_hook_type") or "?"].append(r)
rows = []
for t, g in sorted(hg.items(), key=lambda x: -len(x[1])):
    rel_t = [views(r) / (np.median([views(q) for q in by[r['page']]]) or 1) for r in g]
    best = max(g, key=views)
    rows.append([t, len(g), round(100 * len(g) / len(R)), fmt(med([views(r) for r in g], 0)), round(float(np.median(rel_t)), 2), f"{(best.get('j_hook_line') or '')[:70]} ({fmt(views(best))}, {best['page']})"])
print(md(["hook type", "reels", "%", "median views", "median vs page median", "best example"], rows))
print("\nExamples by language (top by views):\n")
for lang in ("en", "hi", "hinglish"):
    g = sorted([r for r in R if r.get("j_language") == lang and r.get("j_hook_line")], key=views, reverse=True)[:6]
    print(f"- **{lang}** (n={sum(1 for r in R if r.get('j_language')==lang)}): " + "; ".join(f"\"{r['j_hook_line'][:80]}\" [{r['j_hook_type']}, {fmt(views(r))}, {r['page']}]" for r in g))

# ---- endings
print("\n## Endings\n")
eg = Counter(r.get("j_ending_type") for r in R)
print(md(["ending", "reels", "%", "median vs page median"], [[k, v, round(100 * v / len(R)), round(float(np.median([views(r) / (np.median([views(q) for q in by[r['page']]]) or 1) for r in R if r.get('j_ending_type') == k])), 2)] for k, v in eg.most_common()]))

# ---- songs
print("\n## Songs and music families\n")
def clean(t): return re.sub(r"\s*[\(\[].*?[\)\]]", "", t or "").strip().lower()
def family(r):
    t = ((r.get("song_title") or "") + " " + (r.get("song_genre") or "")).lower()
    if not r.get("song_title"): return "no song found"
    if re.search(r"slowed|super slow|phonk|montagem|funk|brazil", t): return "slowed / phonk / Brazilian funk"
    if re.search(r"instrumental|strings|piano|ambient|score|soundtrack|classical|cinematic", t): return "instrumental / piano / strings / cinematic"
    if re.search(r"hip.?hop|rap|trap|drill", t): return "hip-hop / rap / trap"
    if re.search(r"k-?pop|pop|dance|electronic|house|edm|techno", t): return "pop / dance"
    if re.search(r"indian|bollywood|punjabi|hindi|devotional", t): return "Indian / Bollywood"
    return "other"
fam = Counter(family(r) for r in R)
print(md(["family", "reels", "%"], [[k, v, round(100 * v / len(R))] for k, v in fam.most_common()]))
sc = Counter((clean(r["song_title"]), (r["song_artist"] or "")) for r in R if r.get("song_title"))
print("\nMost used songs:\n")
print(md(["song", "artist", "reels", "pages"], [[t, a, n, len({r['page'] for r in R if clean(r.get('song_title')) == t})] for (t, a), n in sc.most_common(15)]))
print("\nShazam genres:", top(Counter(r.get("song_genre") for r in R if r.get("song_genre")), 8))
print(f"\nMusic present in {pct([r['music_present'] for r in R])}% of reels; song named for {sum(1 for r in R if r.get('song_title'))} of {len(R)}; median bed vs voice {med([r['music_vs_voice_db'] for r in R],1)} dB (quartiles {np.percentile([r['music_vs_voice_db'] for r in R if r['music_vs_voice_db'] is not None],[25,75]).round(1).tolist()}); cuts beat-aligned in {pct([r['cuts_beat_aligned'] for r in R if r.get('cuts_on_beat_lift') is not None])}% of reels that have beats and cuts.")
rows = []
for p, g in by.items():
    c = Counter(clean(r["song_title"]) for r in g if r.get("song_title"))
    rows.append([p, len(g), top(c, 2), round(100 * (c.most_common(1)[0][1] / len(g))) if c else 0])
print("\nSame song reused within a page:\n"); print(md(["page", "reels", "top songs", "% on the top song"], rows))

# ================= content and arcs =================
def rel_views(r):
    m = np.median([views(q) for q in by[r["page"]]]) or 1
    return views(r) / m
def conf(n): return "high" if n >= 30 else ("medium" if n >= 15 else "low")
def boot(vals, k=1000):
    vals = np.asarray(vals, float)
    if len(vals) < 5: return "-"
    rng = np.random.RandomState(1); ms = [np.median(rng.choice(vals, len(vals))) for _ in range(k)]
    return f"{np.percentile(ms, 10):.2f}-{np.percentile(ms, 90):.2f}"
def ranked(key, label, min_n=6, example_key=None):
    g = defaultdict(list)
    for r in R:
        if r.get(key): g[r[key]].append(r)
    rows = []
    for k, rs in sorted(g.items(), key=lambda x: -np.median([views(r) for r in x[1]])):
        if len(rs) < min_n: continue
        rv = [rel_views(r) for r in rs]
        ex = max(rs, key=views)
        rows.append([k, len(rs), conf(len(rs)), fmt(med([views(r) for r in rs], 0)), round(float(np.median(rv)), 2), boot(rv), round(100 * np.mean([x >= 2 for x in rv])), top(Counter(r["page"] for r in rs), 2)] + ([f"\"{(ex.get(example_key) or '')[:75]}\" ({fmt(views(ex))}, {ex['page']})"] if example_key else []))
    print(md([label, "reels", "confidence", "median views", "median vs page median", "80% range of that", "% at 2x page median+"] + (["top example"] if example_key else []) + [] if False else [label, "reels", "confidence", "median views", "median vs page median", "80% range", "% at 2x+", "main pages"] + (["top example"] if example_key else []), rows))

if any(r.get("c_topic_fine") for r in R):
    print("\n## Fine topics (ranked by median views)\n"); ranked("c_topic_fine", "topic")
    print("\n## Opening types (ranked by median views)\n"); ranked("c_open_type", "opening", example_key="c_open_line")
    print("\n## Closing types (ranked by median views)\n"); ranked("c_close_type", "closing", example_key="c_close_line")
    print("\n## Emotion\n"); ranked("c_emotion", "emotion")
    print("\n## Call to action\n"); ranked("c_cta", "cta")
    for key, lab in (("c_open_type", "opening"), ("c_close_type", "closing")):
        print(f"\nBest {lab} examples by language (top by views):\n")
        for lang in ("en", "hi", "hinglish"):
            g = defaultdict(list)
            for r in R:
                if r.get("c_language") == lang and r.get(key.replace("type", "line")): g[r[key]].append(r)
            for k, rs in sorted(g.items(), key=lambda x: -max(views(r) for r in x[1]))[:3]:
                b = max(rs, key=views); print(f"- {lang} / {k}: \"{b[key.replace('type','line')][:90]}\" ({fmt(views(b))}, {b['page']})")
    # angles of the top reels
    print("\n## What the 25 most-viewed reels say\n")
    for r in sorted(R, key=views, reverse=True)[:25]:
        print(f"- {fmt(views(r))} {r['page']} [{r.get('c_topic_fine')}, {r.get('c_open_type')}, {r.get('arc_shape')}, {r['duration']:.0f}s]: {r.get('c_angle')}")

print("\n## Arc shapes (the 'high' curve)\n")
print("Shape rules: instant spike = peak in the first quarter and quieter at the end; mid climax = peak between 25% and 60%; slow build = peak after 60% and the curve rises overall; late spike = peak after 60% without a steady rise; rollercoaster = 3+ separate peaks; flat = little change.\n")
ranked("arc_shape", "arc shape", min_n=5)
print("\nWhere the peak lands (share of the reel's length):\n")
rows = []
for a, b in ((0, .15), (.15, .3), (.3, .5), (.5, .7), (.7, .85), (.85, 1.01)):
    g = [r for r in R if r.get("arc_peak_frac") is not None and a <= r["arc_peak_frac"] < b]
    if g: rows.append([f"{int(a*100)}-{int(min(b,1)*100)}%", len(g), conf(len(g)), round(float(np.median([rel_views(r) for r in g])), 2), fmt(med([views(r) for r in g], 0))])
print(md(["peak lands at", "reels", "confidence", "median vs page median", "median views"], rows))
print("\nPeak lands on the last line (payoff on the peak) vs not:\n")
rows = []
for flag in (1, 0):
    g = [r for r in R if r.get("arc_payoff_at_peak") == flag]
    rows.append(["yes" if flag else "no", len(g), round(float(np.median([rel_views(r) for r in g])), 2), boot([rel_views(r) for r in g]), fmt(med([views(r) for r in g], 0))])
print(md(["last line on the peak", "reels", "median vs page median", "80% range", "median views"], rows))
print("\nHow many separate peaks:\n")
rows = []
for k in (0, 1, 2, 3, 4):
    g = [r for r in R if r.get("arc_n_peaks") is not None and (r["arc_n_peaks"] == k if k < 4 else r["arc_n_peaks"] >= 4)]
    if g: rows.append([str(k) if k < 4 else "4+", len(g), round(float(np.median([rel_views(r) for r in g])), 2), round(float(np.median([r["duration"] for r in g]))), fmt(med([views(r) for r in g], 0))])
print(md(["peaks", "reels", "median vs page median", "median length s", "median views"], rows))
rows = []
for k, label in (("arc_ramp_s", "seconds from first lift to the peak"), ("arc_time_to_half_s", "seconds until the reel first reaches half intensity"), ("arc_open_intensity", "intensity of the first 3 s"), ("arc_end_intensity", "intensity of the last 3 s"), ("arc_peak_frac", "peak position (share of length)"), ("arc_range", "size of the swings")):
    xs = [(r[k], rel_views(r)) for r in R if r.get(k) is not None]
    if len(xs) > 30:
        s = sps.spearmanr([x[0] for x in xs], [x[1] for x in xs]); rows.append([label, len(xs), f"{s.correlation:.2f}", f"{s.pvalue:.3f}"])
print("\nArc measures against views relative to the page (Spearman):\n"); print(md(["measure", "n", "rho", "p"], rows))
print("\nAverage curve by decile of the reel (0 = start, 1 = end), by views tertile within page:\n")
import itertools
cur = {"top third": [], "middle third": [], "bottom third": []}
for p, g in by.items():
    g = sorted([r for r in g if r.get("arc_curve")], key=views, reverse=True); t = len(g) // 3
    for name, part in (("top third", g[:t]), ("middle third", g[t:2 * t]), ("bottom third", g[2 * t:])):
        cur[name] += [json.loads(r["arc_curve"]) if isinstance(r["arc_curve"], str) else r["arc_curve"] for r in part]
for k, v in cur.items(): print(f"- {k} (n={len(v)}): " + " ".join(f"{x:.2f}" for x in np.mean([np.interp(np.linspace(0, 19, 10), range(20), c) for c in v], axis=0)))

print("\n## Winning combinations (views relative to the page median; only groups of 8 or more reels spread over 3 or more pages)\n")
def lenb(r): d = r["duration"]; return "<15s" if d < 15 else ("15-30s" if d < 30 else ("30-60s" if d < 60 else "60s+"))
fields = {"topic": "c_topic_fine", "opening": "c_open_type", "closing": "c_close_type", "arc": "arc_shape", "format": "j_template"}
combos = []
for (na, fa), (nb, fb) in itertools.combinations(fields.items(), 2):
    g = defaultdict(list)
    for r in R:
        if r.get(fa) and r.get(fb): g[(r[fa], r[fb])].append(r)
    for k, rs in g.items():
        if len(rs) >= 8 and len({r['page'] for r in rs}) >= 3: combos.append((np.median([rel_views(r) for r in rs]), len(rs), f"{na}={k[0]} + {nb}={k[1]}", rs))
g = defaultdict(list)
for r in R:
    if r.get("j_template"): g[(r["j_template"], lenb(r))].append(r)
for k, rs in g.items():
    if len(rs) >= 8 and len({r['page'] for r in rs}) >= 3: combos.append((np.median([rel_views(r) for r in rs]), len(rs), f"format={k[0]} + length={k[1]}", rs))
for r in R: pass
combos.sort(key=lambda x: -x[0])
print("Best 15:\n"); print(md(["combination", "reels", "pages", "median vs page median", "80% range", "median views"], [[c[2], c[1], len({r["page"] for r in c[3]}), round(float(c[0]), 2), boot([rel_views(r) for r in c[3]]), fmt(med([views(r) for r in c[3]], 0))] for c in combos[:15]]))
print("\nWorst 8:\n"); print(md(["combination", "reels", "pages", "median vs page median", "80% range", "median views"], [[c[2], c[1], len({r["page"] for r in c[3]}), round(float(c[0]), 2), boot([rel_views(r) for r in c[3]]), fmt(med([views(r) for r in c[3]], 0))] for c in combos[-8:]]))
print(f"\n({len(combos)} combinations with 8+ reels were tested; with that many comparisons some of the top ones will be luck - treat them as leads, not rules.)")
