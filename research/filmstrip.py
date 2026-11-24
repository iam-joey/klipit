"""Filmstrip of the edit moves of one reel, for looking at: row 1 the first 1.5 s (10 frames), row 2 five frames around each of three
cuts, row 3 the first caption line coming in (6 frames) and the last 1.5 s (5 frames).   usage: filmstrip.py <shortcode> ..."""
import os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import json
import numpy as np, cv2
from lib import *
import moves

def strip(code):
    db = connect(); r = db.execute("SELECT page, duration, height, width FROM reels WHERE shortcode=?", (code,)).fetchone()
    d = ANALYSIS / code; M = json.load(open(d / "moves.json")); V = json.load(open(d / "visual.json"))
    dur = r["duration"]; N = int(dur * 30)
    tr = [t for t in M["transitions"] if t["type"] not in ("unknown",)]
    nonhard = [t for t in tr if t["type"] != "hard_cut"][:2]; hard = [t for t in tr if t["type"] == "hard_cut"][:1]
    pickt = sorted(nonhard + hard + [t for t in tr if t not in nonhard + hard][:3 - len(nonhard + hard)], key=lambda t: t["t"])[:3]
    win = {"open": (0, 46), "end": (max(0, N - 45), N + 3)}
    for k, t in enumerate(pickt): win[f"t{k}"] = (int(round(t["t"] * 30)) - 6, int(round(t["t"] * 30)) + 8)
    ev = [e for e in V["events"] if e["start"] >= 0.45 and e["conf"] > 0.5][:1]
    if ev: win["cap"] = (max(0, int(round((ev[0]["start"] - 0.4) * 30))), int(round((ev[0]["start"] + 0.35) * 30)))
    fr, _ = moves.stream(str(reel_path(r["page"], code)), dur, win)
    portrait = r["height"] > r["width"]; ch = 120 if portrait else 68
    def cell(img, label):
        h, w = img.shape[:2]; im = cv2.resize(img, (int(w * ch / h), ch)); cv2.putText(im, label, (2, 11), cv2.FONT_HERSHEY_SIMPLEX, 0.36, (0, 255, 255), 1, cv2.LINE_AA); return im
    def pick(lst, n, lo=None):
        if not lst: return []
        ix = np.linspace(0, len(lst) - 1, n).round().astype(int); return [lst[i] for i in ix]
    rows = []
    rows.append([cell(f, f"{i/30:.2f}s") for i, f in pick(fr["open"], 10)])
    row2 = []
    for k, t in enumerate(pickt):
        row2 += [cell(f, f"T{k+1} {i/30 - t['t']:+.2f}") for i, f in pick(fr[f"t{k}"], 5)]
    rows.append(row2)
    row3 = [cell(f, f"C {i/30:.2f}") for i, f in pick(fr.get("cap", []), 5)] + [cell(f, f"E{i/30 - dur:+.2f}") for i, f in pick(fr["end"], 5)]
    rows.append(row3)
    Wd = max(sum(c.shape[1] + 2 for c in row) for row in rows if row)
    img = np.zeros((sum(max(c.shape[0] for c in row) + 3 for row in rows if row), Wd, 3), np.uint8); y = 0
    for row in rows:
        if not row: continue
        x = 0
        for c in row: img[y:y + c.shape[0], x:x + c.shape[1]] = c; x += c.shape[1] + 2
        y += max(c.shape[0] for c in row) + 3
    out = ANALYSIS / "_strips"; out.mkdir(exist_ok=True)
    cv2.imwrite(str(out / f"{code}.jpg"), img, [cv2.IMWRITE_JPEG_QUALITY, 80])
    json.dump(dict(open=M["open"]["type"], end=M["end"]["type"], card=(M["card"] or {}).get("card"), transitions=[(t["t"], t["type"]) for t in pickt], cap_in=[c["type"] for c in M["cap_in"]][:1], caption_row="first caption event (C) then ending (E)"), open(out / f"{code}.json", "w"))
    return out / f"{code}.jpg"

if __name__ == "__main__":
    for c in sys.argv[1:]: print(strip(c))
