"""Review boards: one image per page (and per orientation) with 8 frames of each reel in the review sample
(the top 5 and a spread of mid and low ranks), cut out of the contact sheets.   usage: board.py [page ...]"""
import os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import numpy as np, cv2
from lib import *

def sample_ranks(db, page):
    rs = db.execute("SELECT shortcode, rank, views_text, width, height, duration FROM reels WHERE page=? AND dl_status='ok' ORDER BY rank", (page,)).fetchall()
    if len(rs) <= 10: return rs
    pick = list(rs[:5]); rest = rs[5:]
    for q in (0.15, 0.35, 0.55, 0.75, 1.0):
        pick.append(rest[min(len(rest) - 1, int(round(q * (len(rest) - 1))))])
    return pick

def row_for(r):
    sheet = cv2.imread(str(ANALYSIS / r["shortcode"] / "contact.jpg"))
    if sheet is None: return None
    h, w = sheet.shape[:2]; ch, cw = h // 4, w // 4
    cells = [sheet[(i // 4) * ch:(i // 4 + 1) * ch, (i % 4) * cw:(i % 4 + 1) * cw] for i in (1, 3, 5, 7, 9, 11, 13, 15)]
    portrait = r["height"] > r["width"]
    th = 150 if portrait else 105
    cells = [cv2.resize(c, (int(c.shape[1] * th / c.shape[0]), th)) for c in cells]
    row = np.hstack(cells)
    label = np.zeros((th, 170, 3), np.uint8)
    cv2.putText(label, f"#{r['rank']} {r['views_text']}", (4, 20), cv2.FONT_HERSHEY_SIMPLEX, 0.5, (0, 255, 255), 1, cv2.LINE_AA)
    cv2.putText(label, r["shortcode"][:11], (4, 40), cv2.FONT_HERSHEY_SIMPLEX, 0.42, (255, 255, 255), 1, cv2.LINE_AA)
    cv2.putText(label, f"{r['duration']:.0f}s {r['width']}x{r['height']}", (4, 58), cv2.FONT_HERSHEY_SIMPLEX, 0.42, (200, 200, 200), 1, cv2.LINE_AA)
    return portrait, np.hstack([label, row])

def main():
    db = connect()
    out = ANALYSIS / "_boards"; out.mkdir(exist_ok=True)
    pages = sys.argv[1:] or [r[0] for r in db.execute("SELECT DISTINCT page FROM reels ORDER BY tab")]
    for page in pages:
        rows = {True: [], False: []}
        for r in sample_ranks(db, page):
            x = row_for(r)
            if x: rows[x[0]].append(x[1])
        for portrait, rs in rows.items():
            if not rs: continue
            W = max(r.shape[1] for r in rs)
            rs = [np.hstack([r, np.zeros((r.shape[0], W - r.shape[1], 3), np.uint8)]) for r in rs]
            img = np.vstack([np.vstack([r, np.full((3, W, 3), 80, np.uint8)]) for r in rs])
            f = out / f"{page}_{'portrait' if portrait else 'landscape'}.jpg"
            cv2.imwrite(str(f), img, [cv2.IMWRITE_JPEG_QUALITY, 78]); print(f, img.shape)

if __name__ == "__main__":
    main()
