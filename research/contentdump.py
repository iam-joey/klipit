"""Text dump for content classification: what is said and shown at the start and end of each reel.   usage: contentdump.py page [page ...] > file"""
import os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from lib import *
db = connect()
c = lambda s, n: (s or "").replace("\n", " ").replace("|", "/")[:n]
for page in sys.argv[1:]:
    for r in db.execute("SELECT * FROM reels WHERE page=? AND dl_status='ok' ORDER BY rank", (page,)).fetchall():
        print(f"## {r['shortcode']} {page} #{r['rank']} {r['views_text']} {r['duration']:.0f}s lang={r['speech_lang'] or '-'} words={r['n_words'] or 0}")
        print(f"  IG caption: {c(r['ig_caption'], 200)}")
        print(f"  FIRST LINE: {c(r['first_line'], 160)}")
        print(f"  START (first 3 s said): {c(r['hook_spoken'], 120)} || on screen: {c(r['hook_onscreen'], 90)}")
        print(f"  TRANSCRIPT: {c(r['transcript_text'], 650)}")
        print(f"  LAST LINE: {c(r['last_line'], 160)}")
        print(f"  END on screen: {c(r['end_text'], 70)} | dark/logo end: {r['end_dark']} | title bar: {c(r['title_bar_text'], 40)}")
