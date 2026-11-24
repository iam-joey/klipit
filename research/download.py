"""Download reels with the bundled yt-dlp (public reels, no login), politely, and record the outcome in the database.
usage: download.py [--pilot | --all] [--sleep 3] [--limit N]"""
import argparse, json, random, shutil, time
import os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from lib import *

FORMAT = "bv*[height<=1080]+ba/b[height<=1080]/b"

def read_info(db, shortcode, info_path):
    d = json.load(open(info_path))
    comments = d.get("comments") or []
    texts = " ".join((c.get("text") or "") for c in comments).lower()
    update(db, shortcode,
        ig_caption=d.get("description") or "", ig_likes=d.get("like_count"), ig_comment_count=d.get("comment_count"),
        ig_timestamp=d.get("timestamp"), width=d.get("width"), height=d.get("height"), fps=d.get("fps"),
        duration=d.get("duration"), vcodec=d.get("vcodec"), acodec=d.get("acodec"), ig_views=d.get("view_count"),
        ig_track=json.dumps({k: d[k] for k in ("track", "artist", "album", "music", "original_audio") if d.get(k)}) if any(d.get(k) for k in ("track", "artist", "album", "music")) else None,
        comments_sampled=len(comments), comments_ask_music=sum(1 for c in comments if any(w in (c.get("text") or "").lower() for w in ("song", "music", "track", "audio name", "name of the"))))

def fetch(db, row, tries=3):
    page, code = row["page"], row["shortcode"]
    out = REELS / page; out.mkdir(parents=True, exist_ok=True)
    mp4 = out / f"{code}.mp4"
    if mp4.exists() and (out / f"{code}.info.json").exists():
        return "ok"
    err = ""
    for attempt in range(tries):
        r = run([YTDLP, "--no-playlist", "--no-progress", "-f", FORMAT, "--merge-output-format", "mp4", "--write-info-json",
                 "--write-comments", "--extractor-args", "instagram:comment_count=30", "-o", str(out / "%(id)s.%(ext)s"), row["url"]], timeout=300)
        if r.returncode == 0 and mp4.exists():
            read_info(db, code, out / f"{code}.info.json")
            return "ok"
        err = (r.stderr or r.stdout).strip().splitlines()[-1:] or ["unknown"]
        err = err[0][:300]
        low = err.lower()
        if any(w in low for w in ("login", "private", "not available", "unavailable", "age-restricted", "removed", "empty media")):
            return "blocked:" + err   # no point retrying
        time.sleep(10 * 3 ** attempt + random.random() * 5)   # back off: 10s, 30s, 90s
    return "failed:" + err

def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--pilot", action="store_true"); ap.add_argument("--all", action="store_true")
    ap.add_argument("--reparse", action="store_true", help="re-read info.json of the downloaded reels into the database")
    ap.add_argument("--reverse", action="store_true", help="work from the last page backwards (a second downloader meets the first in the middle)")
    ap.add_argument("--retry-blocked", action="store_true")
    ap.add_argument("--sleep", type=float, default=3.0); ap.add_argument("--limit", type=int)
    a = ap.parse_args()
    db = connect()
    if a.reparse:
        for r in db.execute("SELECT * FROM reels WHERE dl_status='ok'").fetchall():
            read_info(db, r['shortcode'], REELS / r['page'] / f"{r['shortcode']}.info.json")
        return
    q = "SELECT * FROM reels" + (" WHERE pilot=1" if a.pilot else "") + " ORDER BY tab, rank"
    skip_pages = {"primeflax"}   # every reel tried on this page needs a login; recorded as blocked, not retried
    for r in db.execute("SELECT shortcode FROM reels WHERE page IN (%s) AND dl_status IS NOT 'ok'" % ",".join("?" * len(skip_pages)), list(skip_pages)).fetchall():
        update(db, r["shortcode"], dl_status="blocked", dl_error="page needs a login (empty media response on every reel tried); skipped")
    todo = [r for r in db.execute(q) if r["page"] not in skip_pages and (r["dl_status"] is None or (r["dl_status"] == "ok" and not reel_path(r["page"], r["shortcode"]).exists()) or (a.retry_blocked and r["dl_status"] in ("blocked", "failed")))]
    if a.reverse: todo.reverse()
    if a.limit: todo = todo[:a.limit]
    for i, row in enumerate(todo, 1):
        st = fetch(db, row)
        ok = st == "ok"
        update(db, row["shortcode"], dl_status="ok" if ok else st.split(":")[0], dl_error=None if ok else st.split(":", 1)[1])
        print(f"[{i}/{len(todo)}] {row['page']} #{row['rank']} {row['shortcode']} {st[:120]}", flush=True)
        time.sleep(a.sleep + random.random() * a.sleep)

if __name__ == "__main__":
    main()
