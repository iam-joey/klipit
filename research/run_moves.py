"""Run the edit-moves measurement over all analysed reels in parallel.   usage: run_moves.py [--strips]"""
import os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from multiprocessing import Pool
import traceback
from lib import *
import moves

def one(code):
    try:
        moves.analyze(code); return code, None
    except Exception as e:
        return code, f"{type(e).__name__}: {e}"

if __name__ == "__main__":
    moves.ensure_table()
    db = connect()
    codes = [r[0] for r in db.execute("SELECT shortcode FROM reels WHERE dl_status='ok' AND n_cuts IS NOT NULL ORDER BY tab, rank")]
    bad = []
    with Pool(4) as p:
        for i, (c, err) in enumerate(p.imap_unordered(one, codes, chunksize=2), 1):
            if err: bad.append((c, err))
            if i % 100 == 0: print(i, flush=True)
    print("done", len(codes), "errors", len(bad)); [print(b) for b in bad[:10]]
