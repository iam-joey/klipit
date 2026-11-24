"""Build report/full.md from the hand-written findings and the generated tables.   usage: assemble_full.py"""
import os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import csv, re
from lib import *
R = REPORT
def rd(n): return (R / n).read_text()
head = rd("full_findings.md")
head = head.split("## Appendix: all tables")[0]
moves = rd("moves_findings.md") + rd("_verify_tables.txt") + "```\n"
rows = list(csv.DictReader(open(R / "hooks.csv")))
fmt = lambda n: f"{int(n)/1e6:.1f}m" if int(n) >= 1e6 else f"{int(n)/1e3:.0f}k"
hook = ["\n## 13. Hook detail: the first 3 seconds (spoken line, on-screen text and the opening move)\n",
        f"The full library of {len(rows)} reels (every reel with 1M+ views and the top 5 of each page) is in `report/hooks.md` and `report/hooks.csv` (also `h_line`, `h_onscreen`, `h_visual`, `h_promise`, `h_why`, `h_type`, `h_guest_fame` in `library.sqlite`). The spoken line is cleaned from the transcript, the on-screen text has scene text (sponsor boards, logos, signs) removed, and the visual is the measured opening move. The 15 most-viewed:\n",
        "| views | page | type | says | shows | opening move | why it works |", "|---|---|---|---|---|---|---|"]
for r in rows[:15]:
    c = lambda s, n: (s or "").replace("|", "/").replace("\n", " ")[:n]
    hook.append(f"| [{fmt(r['views'])}]({r['link']}) | {r['page']} | {r['hook_type']} | {c(r['spoken_line'], 90)} | {c(r['on_screen'], 55)} | {c(r['visual_opening'], 70)} | {c(r['why_it_works'], 110)} |")
from collections import Counter
t = Counter(r["hook_type"] for r in rows)
hook.append("\nHook types among these 250 high-view reels: " + ", ".join(f"{k} {v}" for k, v in t.most_common()) + ". Two openings sit behind most of them: a short absolute or contrarian statement (the answer withheld for a beat) and a direct question to the viewer or to a famous guest. Silent text hooks ('One woman...') work on the pages that run on music and cards.\n")
sig = rd("signals_findings.md") + rd("_signals_tables.md")
tabs = rd("_study_tables.md").replace("\n## ", "\n### ").replace("# Study tables", "### Study tables", 1)
mt = rd("_moves_tables.md").replace("\n#### ", "\n#### ")
out = head + moves + "\n" + "\n".join(hook) + "\n" + sig + "\n\n## Appendix A: edit-move tables\n\n" + mt + "\n\n## Appendix B: all other tables\n\n" + tabs
(R / "full.md").write_text(out)
print(len(out.splitlines()), "lines")
