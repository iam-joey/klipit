"""Run the measurement stages over reels, one after another, skipping what is already done.
usage: run_all.py (--pilot | --all | CODE ...) [--stages visual,speech,audio,contact] [--force] [--keep-frames]
Run with the research venv: ~/clipkit-research/tools/venv/bin/python -I run_all.py --pilot"""
import os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import argparse, time, traceback
from lib import *
import visual, speech, audio, contact

def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("codes", nargs="*"); ap.add_argument("--pilot", action="store_true"); ap.add_argument("--all", action="store_true")
    ap.add_argument("--stages", default="visual,speech,audio,contact"); ap.add_argument("--force", action="store_true")
    ap.add_argument("--keep-frames", action="store_true"); ap.add_argument("--page")
    a = ap.parse_args()
    db = connect()
    if a.codes: rows = [db.execute("SELECT * FROM reels WHERE shortcode=?", (c,)).fetchone() for c in a.codes]
    else:
        q = "SELECT * FROM reels WHERE dl_status='ok'" + (" AND pilot=1" if a.pilot else "") + (" AND page=?" if a.page else "") + " ORDER BY tab, rank"
        rows = db.execute(q, ([a.page] if a.page else [])).fetchall()
    stages = a.stages.split(",")
    for i, r in enumerate(rows, 1):
        code = r["shortcode"]; d = ANALYSIS / code
        t = {}
        for st in stages:
            done = {"visual": (d / "visual.json").exists(), "speech": (d / "transcript.json").exists(), "audio": (d / "music.json").exists(), "contact": (d / "contact.png").exists()}[st]
            if done and not a.force: continue
            t0 = time.time()
            try:
                if st == "visual": visual.analyze(code, a.keep_frames)
                elif st == "speech": speech.transcribe(code)
                elif st == "audio": audio.analyze(code)
                elif st == "contact": contact.make(code)
                update(db, code, **{f"t_{st}_s": time.time() - t0})
            except Exception as e:
                traceback.print_exc()
                update(db, code, analysis_error=f"{st}: {type(e).__name__}: {e}"[:300])
            t[st] = round(time.time() - t0, 1)
        print(f"[{i}/{len(rows)}] {r['page']} #{r['rank']} {code} {t}", flush=True)

if __name__ == "__main__":
    main()
