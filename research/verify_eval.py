"""Compare the automatic edit-move labels with what reviewers saw on the filmstrips (blind): precision and recall per move.   usage: verify_eval.py"""
import os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import json, glob
from collections import Counter, defaultdict
from lib import *
V = {}
for f in glob.glob(str(ANALYSIS / "_verify_*.json")): V.update(json.load(open(f)))
conf = defaultdict(Counter)
n = 0
for code, v in V.items():
    old = json.load(open(ANALYSIS / "_strips" / f"{code}.json")); n += 1
    M = json.load(open(ANALYSIS / code / "moves.json"))       # the labels as classified now; the reviewers saw the same frames
    tmap = {round(t["t"], 3): t["type"] for t in M["transitions"]}
    a = dict(open=M["open"]["type"], end=M["end"]["type"], card=(M["card"] or {}).get("card"), cap_in=[c["type"] for c in M["cap_in"]][:1],
             transitions=[(t, tmap.get(round(t, 3), "unknown")) for t, _ in old["transitions"]])
    conf["open"][(a["open"], v["open"])] += 1
    conf["end"][(a["end"], v["end"])] += 1
    conf["card"][(a["card"] or "none", v["card"])] += 1
    for k, (t, lab) in enumerate(a["transitions"][:3]):
        conf["transition"][(lab, v.get(f"t{k+1}"))] += 1
    if a["cap_in"]: conf["caption_in"][(a["cap_in"][0], v["cap_in"])] += 1
MERGE = {"transition": {"dissolve": "gradual", "whip_slide": "gradual", "wipe": "gradual", "scale_in_card": "gradual", "blur_cut": "gradual", "other_transition": "gradual", "glitch": "gradual", "other": "gradual"},
         "end": {"hard_cut_to_black": "hard_cut_to_card", "other": "hard_end"},
         "caption_in": {"fade": "gradual", "pop_scale": "gradual", "slide_up": "gradual", "slide_down": "gradual", "slide_side": "gradual", "typewriter": "gradual", "typewriter_or_wipe": "gradual", "cannot_see": "unknown"}}
def report(kind, merge=None):
    mm = MERGE.get(kind, {}); merge = lambda x, mm=mm: mm.get(x, x)
    c = conf[kind]; auto = Counter(); seen = Counter(); hit = Counter()
    for (a, s), k in c.items():
        a, s = merge(a), merge(s); auto[a] += k; seen[s] += k
        if a == s: hit[a] += k
    print(f"\n{kind}: {sum(c.values())} compared; overall agreement {100*sum(hit.values())/max(1,sum(c.values())):.0f}%")
    print("label | auto said | precision | reviewer saw | recall")
    for lab in sorted(set(auto) | set(seen), key=lambda x: -(auto[x] + seen[x])):
        print(f"{lab} | {auto[lab]} | {100*hit[lab]/auto[lab]:.0f}% | {seen[lab]} | {100*hit[lab]/seen[lab]:.0f}%" if auto[lab] and seen[lab] else f"{lab} | {auto[lab]} | {'-' if not auto[lab] else str(round(100*hit[lab]/auto[lab]))+'%'} | {seen[lab]} | {'-' if not seen[lab] else str(round(100*hit[lab]/seen[lab]))+'%'}")
    return conf
print(n, "reels verified")
for k in ("open", "transition", "caption_in", "end", "card"): report(k)
if len(sys.argv) > 1:
    for k in sys.argv[1:]:
        print("\nconfusions", k, [(a, s, c) for (a, s), c in conf[k].most_common() if a != s][:25])
