"""Read the hand-made judgements (analysis/_judgements_*.json, from looking at the contact sheets) into per-reel judgement.json and the database."""
import os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import json, glob
from lib import *
db = connect()
n = 0
for f in sorted(glob.glob(str(ANALYSIS / "_judgements_*.json")), key=lambda f: ("pilot" not in f, f)):
    for code, j in json.load(open(f)).items():
        json.dump(j, open(adir(code) / "judgement.json", "w"), indent=1)
        update(db, code, **{f"j_{k}": v for k, v in j.items()})
        n += 1
print(n, "judgements")
