"""Hook library: read the cleaned hook entries (analysis/_hooks_*.json) into h_* columns and write report/hooks.md and report/hooks.csv.   usage: import_hooks.py"""
import os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import json, glob, csv
from lib import *
db = connect(); n = 0
for f in sorted(glob.glob(str(ANALYSIS / "_hooks*_[0-9].json"))):
    for code, j in json.load(open(f)).items():
        if not (j.get("h_line") or "").strip(): j["h_line"] = "(nothing spoken in the first seconds)"
        if not (j.get("h_onscreen") or "").strip(): j["h_onscreen"] = "(no overlay text)"
        update(db, code, **j); n += 1
print(n, "hook entries")
def visual(r):
    o = r["open_move"] or "hard_start"; txt = {"hard_start": "picture is there from the first frame (hard start)", "vertical_open": "opens from a thin band in the middle that grows to full height", "horizontal_open": "opens from a vertical band that grows to full width",
        "scale_up": "a small box grows to full frame", "fade_up": "fades up from black", "flash": "starts with a flash", "slide_in": "slides in", "unknown": "no clear move", "partial": "partial reveal"}.get(o, o)
    ms = f" in {r['open_ms']} ms ({r['open_ease']})" if r["open_ms"] and o not in ("hard_start", "unknown") else ""
    first = "first text already on screen" if r["open_first_caption"] == "already_on_screen" else ("first text at %.1f s" % r["first_text_s"] if r["first_text_s"] is not None else "no text early")
    return f"{txt}{ms}; {first}"
rows = db.execute("SELECT * FROM reels WHERE h_line IS NOT NULL OR h_onscreen IS NOT NULL ORDER BY views DESC").fetchall()
for r in rows: update(db, r["shortcode"], h_visual=visual(r))
rows = db.execute("SELECT * FROM reels WHERE h_why IS NOT NULL ORDER BY views DESC").fetchall()
fmt = lambda n: f"{n/1e6:.1f}m" if n >= 1e6 else f"{n/1e3:.0f}k"
with open(REPORT / "hooks.csv", "w", newline="") as fh:
    w = csv.writer(fh); w.writerow(["views", "page", "rank", "link", "length_s", "hook_type", "topic", "spoken_line", "on_screen", "visual_opening", "promise", "why_it_works", "guest_fame", "guest"])
    for r in rows: w.writerow([r["views"], r["page"], r["rank"], r["url"], round(r["duration"]), r["h_type"], r["c_topic_fine"], r["h_line"], r["h_onscreen"], r["h_visual"], r["h_promise"], r["h_why"], r["h_guest_fame"], r["h_guest"]])
import statistics as st
from collections import Counter
pages = [r[0] for r in db.execute("SELECT DISTINCT page FROM reels ORDER BY tab")]
def habit(rs):
    n = len(rs); t = Counter(r["h_type"] for r in rs).most_common(3)
    words = [len((r["h_line"] or "").split()) for r in rs if r["h_line"]]
    spoken = sum(1 for r in rs if r["h_line"]); shown = sum(1 for r in rs if r["h_onscreen"])
    q = sum(1 for r in rs if "?" in (r["h_line"] or "") or "?" in (r["h_onscreen"] or ""))
    mv = Counter((r["open_move"] or "hard_start") for r in rs).most_common(2)
    tp = Counter(r["c_topic_fine"] for r in rs if r["c_topic_fine"]).most_common(3)
    fame = Counter(r["h_guest_fame"] for r in rs if r["h_guest_fame"]).most_common(2)
    return (f"Hook habits: {', '.join(f'{k.replace(chr(95), chr(32))} {round(100*v/n)}%' for k, v in t)}. "
            f"A spoken line in {round(100*spoken/n)}% of the entries (median {int(st.median(words)) if words else 0} words), overlay text in {round(100*shown/n)}%, a question in {round(100*q/n)}%. "
            f"Opening move: {', '.join(f'{k.replace(chr(95), chr(32))} {round(100*v/n)}%' for k, v in mv)}. Topics: {', '.join(k.replace(chr(95), chr(32)) for k, _ in tp)}. Who is in it: {', '.join(f'{k} {round(100*v/n)}%' for k, v in fame)}.")
with open(REPORT / "hooks.md", "w") as fh:
    fh.write(f"# Hook library\n\n{len(rows)} reels: every analysed reel with 100k+ views plus the top 5 of each page, grouped by page (pages in sheet order, reels by views). Each entry: the spoken opening line (cleaned from the transcript), the real on-screen overlay text (scene text such as sponsor boards removed), the measured opening move (see section 12 of full.md), the promise it makes, why it works, hook type, topic and who is on screen. The same data sorted by views is in hooks.csv and in the h_* columns of library.sqlite.\n\n")
    fh.write("## Contents\n\n" + "\n".join(f"- {p}: {sum(1 for r in rows if r['page']==p)} entries" for p in pages if any(r['page']==p for r in rows)) + "\n\n")
    for p in pages:
        rs = [r for r in rows if r["page"] == p]
        if not rs: continue
        fh.write(f"# {p}\n\n{len(rs)} entries, {fmt(sum(r['views'] for r in rs))} views in total (top reel {fmt(rs[0]['views'])}).\n\n{habit(rs)}\n\n")
        for r in rs:
            fh.write(f"### {fmt(r['views'])} - #{r['rank']} - {r['h_type']} - {r['c_topic_fine'] or ''}\n[{r['url']}]({r['url']}) - {round(r['duration'])} s\n\n")
            fh.write(f"- **Says:** {r['h_line'] or '(nothing spoken in the first seconds)'}\n- **Shows:** {r['h_onscreen'] or '(no overlay text)'}\n- **Opening move:** {r['h_visual']}\n- **Promise:** {r['h_promise']}\n- **Why it works:** {r['h_why']}\n- **Who:** {r['h_guest_fame']}{(' - ' + r['h_guest']) if r['h_guest'] else ''}\n\n")
print("written", len(rows))
