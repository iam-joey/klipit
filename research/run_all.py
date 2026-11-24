"""Run the measurement stages over reels, one after another, skipping what is already done.
usage: run_all.py (--pilot | --all | CODE ...) [--stages visual,speech,audio,contact] [--force] [--keep-frames]
Run with the research venv: ~/clipkit-research/tools/venv/bin/python -I run_all.py --pilot"""
import os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import argparse, time, traceback, subprocess
from lib import *
import visual, speech, audio, contact

def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("codes", nargs="*"); ap.add_argument("--pilot", action="store_true"); ap.add_argument("--all", action="store_true")
    ap.add_argument("--stages", default="visual,speech,audio,contact"); ap.add_argument("--force", action="store_true")
    ap.add_argument("--keep-frames", action="store_true"); ap.add_argument("--page")
    ap.add_argument("--loop", action="store_true", help="keep taking newly downloaded reels until the downloader has finished"); ap.add_argument("--shard", default="0/1")
    a = ap.parse_args()
    db = connect()
    if a.codes: rows = [db.execute("SELECT * FROM reels WHERE shortcode=?", (c,)).fetchone() for c in a.codes]
    else:
        q = "SELECT * FROM reels WHERE dl_status='ok'" + (" AND pilot=1" if a.pilot else "") + (" AND page=?" if a.page else "") + " ORDER BY tab, rank"
        rows = db.execute(q, ([a.page] if a.page else [])).fetchall()
    stages = a.stages.split(",")
    k, n = map(int, a.shard.split("/"))
    import zlib
    def todo_rows():
        rs = db.execute("SELECT * FROM reels WHERE dl_status='ok' ORDER BY tab, rank").fetchall()
        return [r for r in rs if zlib.crc32(r["shortcode"].encode()) % n == k and needs(r["shortcode"], stages)]
    def needs(code, stages):
        d = ANALYSIS / code
        for st in stages:
            if st == "audio" and not (d / "visual.json").exists(): continue   # the cuts come first
            if not DONE[st](d): return True
        return False
    if a.loop:
        idle = 0; tried = set()
        while True:
            rows = [r for r in todo_rows() if r["shortcode"] not in tried]
            if not rows:
                if subprocess.run(["pgrep", "-f", "download.py"], capture_output=True).returncode != 0:
                    idle += 1
                    if idle >= 3: break
                time.sleep(30); continue
            idle = 0
            tried.update(r["shortcode"] for r in rows[:20]); process(db, rows[:20], stages, a)
        return
    process(db, rows, stages, a)

DONE = {"visual": lambda d: (d / "visual.json").exists(), "speech": lambda d: (d / "transcript.json").exists() or (d / "no_speech").exists(),
        "audio": lambda d: (d / "music.json").exists(), "contact": lambda d: (d / "contact.jpg").exists()}

def process(db, rows, stages, a):
    for i, r in enumerate(rows, 1):
        code = r["shortcode"]; d = ANALYSIS / code
        t = {}
        for st in stages:
            if st == "audio" and not (d / "visual.json").exists(): continue
            if DONE[st](d) and not a.force: continue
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
