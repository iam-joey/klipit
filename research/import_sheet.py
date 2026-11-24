"""Build library.sqlite from the sheet CSVs: one row per reel plus the child tables."""
import csv, re, sys
import os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from lib import *

SCHEMA = """
CREATE TABLE IF NOT EXISTS reels (
  shortcode TEXT PRIMARY KEY, page TEXT, tab TEXT, rank INTEGER, url TEXT,
  views_text TEXT, views INTEGER, posted TEXT, category TEXT,
  sheet_hook TEXT, sheet_captions TEXT, sheet_cuts TEXT, sheet_length TEXT, sheet_notes TEXT,
  sheet_music TEXT, sheet_opening TEXT, sheet_closing TEXT,
  also_on TEXT, pilot INTEGER DEFAULT 0, dl_status TEXT, dl_error TEXT
);
CREATE TABLE IF NOT EXISTS cuts (shortcode TEXT, idx INTEGER, start REAL, end REAL, length REAL,
  shot_type TEXT, face_frac REAL, face_count INTEGER, sat REAL, luma REAL, warm REAL, on_beat INTEGER, zoom REAL, shake REAL);
CREATE TABLE IF NOT EXISTS captions (shortcode TEXT, start REAL, end REAL, text TEXT, lang TEXT, x REAL, y REAL, w REAL, h REAL, height_frac REAL, caps INTEGER, color TEXT, words INTEGER);
CREATE TABLE IF NOT EXISTS words (shortcode TEXT, idx INTEGER, start REAL, end REAL, word TEXT);
CREATE TABLE IF NOT EXISTS hooks (shortcode TEXT PRIMARY KEY, spoken TEXT, onscreen TEXT, ending_spoken TEXT, ending_onscreen TEXT);
CREATE TABLE IF NOT EXISTS beats (shortcode TEXT, t REAL);
CREATE INDEX IF NOT EXISTS i_cuts ON cuts(shortcode); CREATE INDEX IF NOT EXISTS i_cap ON captions(shortcode);
CREATE INDEX IF NOT EXISTS i_words ON words(shortcode);
"""

def main():
    db = connect(); db.executescript(SCHEMA)
    n = 0
    for tab, (page, _) in TABS.items():
        for r in csv.DictReader(open(SHEET / f"{tab}.csv", newline="", encoding="utf-8")):
            m = re.search(r"/(?:reel|reels|p)/([\w-]+)", r["Reel link"])
            if not m: continue
            g = lambda k: (r.get(k) or "").strip()
            cur = db.execute("""INSERT INTO reels (shortcode,page,tab,rank,url,views_text,views,posted,category,sheet_hook,sheet_captions,sheet_cuts,sheet_length,sheet_notes,sheet_music,sheet_opening,sheet_closing)
              VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)
              ON CONFLICT(shortcode) DO NOTHING""",
              (m.group(1), page, tab, int(g("Rank") or 0), g("Reel link"), g("Views"), parse_views(g("Views")), g("Posted (UTC)"), g("Category"),
               g("Hook (first 3s)"), g("Captions/text style"), g("Cuts & pacing"), g("Length"), g("Notes"), g("Music"), g("Opening edit"), g("Closing edit")))
            if cur.rowcount == 0:   # same reel listed on two pages (a cross-post)
                db.execute("UPDATE reels SET also_on = coalesce(also_on || ',', '') || ? WHERE shortcode=?", (f"{page}#{g('Rank')}", m.group(1)))
            n += 1
    # Pilot: the top-ranked reel and the lowest-ranked one of each page (a hit against a weak one).
    db.execute("UPDATE reels SET pilot=0")
    for (page,) in db.execute("SELECT DISTINCT page FROM reels").fetchall():
        for order in ("ASC", "DESC"):
            db.execute(f"UPDATE reels SET pilot=1 WHERE shortcode=(SELECT shortcode FROM reels WHERE page=? AND also_on IS NULL ORDER BY rank {order} LIMIT 1)", (page,))
    db.commit()
    print(n, "reels")
    for r in db.execute("SELECT page, count(*) c, min(rank), max(rank), max(views) FROM reels GROUP BY page ORDER BY tab"):
        print(tuple(r))

if __name__ == "__main__":
    main()
