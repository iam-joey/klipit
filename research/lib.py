"""Shared paths and database helpers for the reel study (research only; nothing here ships in the app)."""
import json, os, re, sqlite3, subprocess, sys, time
from pathlib import Path

ROOT = Path(os.environ.get("REEL_STUDY_ROOT", Path.home() / "clipkit-research"))
SHEET = ROOT / "sheet"
REELS = ROOT / "reels"
ANALYSIS = ROOT / "analysis"
TOOLS = ROOT / "tools"
REPORT = ROOT / "report"
DB = ROOT / "library.sqlite"
REPO = Path(__file__).resolve().parent
APP_TOOLS = Path.home() / "clipkit/work/app/Clipkit.app/Contents/Resources/tools"
FFMPEG = str(APP_TOOLS / "ffmpeg")
FFPROBE = str(APP_TOOLS / "ffprobe")
YTDLP = str(APP_TOOLS / "yt-dlp/yt-dlp")
CLIPKIT = str(Path.home() / "clipkit/target/release/clipkit")
VENV_PY = str(TOOLS / "venv/bin/python")
BIN = TOOLS / "bin"          # compiled swift helpers

# tab file -> (page, note on what the page makes)
TABS = {
    "tab_0": ("quinlanwalther", ""),
    "tab_202611241": ("aurelianmind1", ""),
    "tab_202611242": ("prime.thinkers", "B-roll + captions"),
    "tab_202611243": ("rajshamani.edits", "podcast clips"),
    "tab_202611244": ("novxy.hq", "B-roll + captions"),
    "tab_202611245": ("cuzimroy", "talking head"),
    "tab_202611246": ("draxium.7", "template"),
    "tab_202611251": ("viapreneurs", ""),
    "tab_202611252": ("ventormen", ""),
    "tab_202611253": ("glazemind", ""),
    "tab_202611254": ("visuals.codex", ""),
    "tab_202611261": ("nathanazareth", "B-roll edits"),
    "tab_202611262": ("primeflax", ""),
    "tab_202611271": ("hardknockseffects", ""),
    "tab_202611281": ("cortexarchive", "edits + hooks"),
}

def connect():
    db = sqlite3.connect(DB, timeout=60)
    db.row_factory = sqlite3.Row
    db.execute("PRAGMA journal_mode=WAL")
    return db

def _col_type(v):
    if isinstance(v, bool): return "INTEGER"
    if isinstance(v, int): return "INTEGER"
    if isinstance(v, float): return "REAL"
    return "TEXT"

def update(db, shortcode, **vals):
    """Set measured values on a reel row, adding columns as new measurements appear."""
    vals = {k: v for k, v in vals.items() if v is not None}   # a missing value must not decide a column's type
    if not vals: return
    have = {r["name"] for r in db.execute("PRAGMA table_info(reels)")}
    for k, v in vals.items():
        if k not in have:
            try: db.execute(f'ALTER TABLE reels ADD COLUMN "{k}" {_col_type(v)}')
            except sqlite3.OperationalError: pass   # another worker added it first
    clean = {k: (json.dumps(v) if isinstance(v, (list, dict)) else (int(v) if isinstance(v, bool) else v)) for k, v in vals.items()}
    sets = ", ".join(f'"{k}"=?' for k in clean)
    for attempt in range(8):
        try:
            db.execute(f"UPDATE reels SET {sets} WHERE shortcode=?", [*clean.values(), shortcode]); db.commit(); return
        except sqlite3.OperationalError as e:
            if "locked" not in str(e): raise
            time.sleep(1 + attempt)

def replace_rows(db, table, shortcode, rows):
    db.execute(f"DELETE FROM {table} WHERE shortcode=?", (shortcode,))
    if rows:
        keys = list(rows[0].keys())
        db.executemany(
            f"INSERT INTO {table} (shortcode,{','.join(keys)}) VALUES (?,{','.join('?'*len(keys))})",
            [[shortcode, *[r[k] for k in keys]] for r in rows])
    db.commit()

def run(cmd, **kw):
    return subprocess.run(cmd, capture_output=True, text=True, **kw)

def reel_path(page, shortcode):
    return REELS / page / f"{shortcode}.mp4"

def adir(shortcode):
    d = ANALYSIS / shortcode
    d.mkdir(parents=True, exist_ok=True)
    return d

def parse_views(s):
    s = (s or "").strip().lower().replace(",", "")
    m = re.match(r"^([\d.]+)\s*([kmb]?)$", s)
    if not m: return None
    n = float(m.group(1)) * {"": 1, "k": 1e3, "m": 1e6, "b": 1e9}[m.group(2)]
    return int(n)
