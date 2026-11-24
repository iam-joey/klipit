"""Read the content classifications (analysis/_content_*.json: topic, angle, opening, closing, emotion) into the database as c_* columns."""
import os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import json, glob
from lib import *
db = connect(); n = 0
for f in sorted(glob.glob(str(ANALYSIS / "_content_[A-Z].json"))):
    for code, j in json.load(open(f)).items():
        update(db, code, **{f"c_{k}": v for k, v in j.items()}); n += 1
print(n, "content rows")
