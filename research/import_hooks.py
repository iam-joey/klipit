"""Hook library: read the cleaned hook entries (analysis/_hooks_*.json) into h_* columns and write report/hooks.md and report/hooks.csv.   usage: import_hooks.py"""
import os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import json, glob, csv
from lib import *
db = connect(); n = 0
for f in sorted(glob.glob(str(ANALYSIS / "_hooks_[0-9].json"))):
    for code, j in json.load(open(f)).items(): update(db, code, **j); n += 1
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
    for r in rows: w.writerow([r["views"], r["page"], r["rank"], r["url"], round(r["duration"]), r["h_type"], r["c_topic_fine"], r["h_line"], r["h_onscreen"], visual(r), r["h_promise"], r["h_why"], r["h_guest_fame"], r["h_guest"]])
with open(REPORT / "hooks.md", "w") as fh:
    fh.write(f"# Hook library\n\n{len(rows)} reels: every reel with 1M+ views plus the top 5 of each page, sorted by views. Spoken line = what is heard first (cleaned from the transcript); on-screen = the real overlay text or title bar (scene text such as sponsor boards removed); visual = the opening move measured frame by frame (see the 'Edit moves' section of full.md). Raw data: hooks.csv and the h_* columns of library.sqlite.\n\n")
    for r in rows:
        fh.write(f"## {fmt(r['views'])} - {r['page']} #{r['rank']} - {r['h_type']} - {r['c_topic_fine'] or ''}\n[{r['url']}]({r['url']}) - {round(r['duration'])} s\n\n")
        fh.write(f"- **Says:** {r['h_line'] or '(nothing spoken in the first seconds)'}\n- **Shows:** {r['h_onscreen'] or '(no overlay text)'}\n- **Opening move:** {r['h_visual']}\n- **Promise:** {r['h_promise']}\n- **Why it works:** {r['h_why']}\n- **Who:** {r['h_guest_fame']}{(' - ' + r['h_guest']) if r['h_guest'] else ''}\n\n")
print("written", len(rows))
