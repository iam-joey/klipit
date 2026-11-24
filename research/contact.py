"""Contact sheet for one reel: up to 16 frames across its length (plus the frame after every cut when there are few),
each labelled with its time and the cuts marked.   usage: contact.py <shortcode> [rows x cols default 4x4]"""
import os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import json, shutil
import numpy as np, cv2
from lib import *

def make(code, n=16, cols=4, keep=False):
    db = connect(); row = db.execute("SELECT page FROM reels WHERE shortcode=?", (code,)).fetchone()
    path = str(reel_path(row["page"], code)); out = adir(code)
    cuts = json.load(open(out / "cuts.json"))["cuts"] if (out / "cuts.json").exists() else []
    r = run([FFPROBE, "-v", "error", "-show_entries", "format=duration", "-of", "csv=p=0", path]); dur = float(r.stdout.strip())
    times = [dur * (i + 0.5) / n for i in range(n)]
    tmp = out / "_cs"; shutil.rmtree(tmp, ignore_errors=True); tmp.mkdir()
    imgs = []
    for i, t in enumerate(times):
        f = tmp / f"{i}.jpg"
        run([FFMPEG, "-v", "error", "-y", "-ss", f"{t:.2f}", "-i", path, "-frames:v", "1", "-vf", "setparams=color_primaries=bt709,scale=-2:400", "-q:v", "3", str(f)])
        im = cv2.imread(str(f))
        if im is None: im = np.zeros((400, 225, 3), np.uint8)
        c = sum(1 for x in cuts if x <= t)
        cv2.rectangle(im, (0, 0), (150, 26), (0, 0, 0), -1)
        cv2.putText(im, f"{t:4.1f}s  shot {c+1}", (4, 19), cv2.FONT_HERSHEY_SIMPLEX, 0.55, (0, 255, 255), 1, cv2.LINE_AA)
        imgs.append(im)
    shutil.rmtree(tmp, ignore_errors=True)
    h, w = imgs[0].shape[:2]
    imgs = [cv2.resize(i, (w, h)) for i in imgs]
    rows = [np.hstack(imgs[i:i + cols]) for i in range(0, len(imgs), cols)]
    sheet = np.vstack(rows)
    cv2.imwrite(str(out / "contact.png"), sheet, [cv2.IMWRITE_PNG_COMPRESSION, 6])
    return out / "contact.png"

if __name__ == "__main__":
    print(make(sys.argv[1]))
