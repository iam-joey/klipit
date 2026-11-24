"""Write the tables of report/pilot.md from the database; the written findings come from report/pilot_findings.md (made by hand).
usage: report.py"""
import os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import statistics as st
from lib import *

def f(v, n=1, pct=False, none="-"):
    if v is None: return none
    if pct: return f"{v*100:.0f}%"
    return f"{v:.{n}f}" if isinstance(v, float) else str(v)

def table(head, rows):
    out = ["| " + " | ".join(head) + " |", "|" + "|".join("---" for _ in head) + "|"]
    out += ["| " + " | ".join(r) + " |" for r in rows]
    return "\n".join(out)

def main():
    db = connect()
    rows = db.execute("SELECT * FROM reels WHERE pilot=1 ORDER BY tab, rank").fetchall()
    ok = [r for r in rows if r["dl_status"] == "ok"]
    parts = []
    findings = REPORT / "pilot_findings.md"
    parts.append(findings.read_text() if findings.exists() else "# Reel study pilot\n")
    parts.append("\n## Table 1. Edit measurements per reel\n")
    parts.append("Rank 1 = the page's top reel, the other is its last-ranked one. Cuts are hard cuts the scene detector found (soft dissolves are not counted); TH = share of time with a face large enough to count as a talking head; punches = quick scale jumps of 3% or more between 1/12 s steps; words/screen = median words of on-screen text at once.\n")
    parts.append(table(["page", "rank", "views", "len s", "size", "cuts", "cuts/s", "avg shot s", "TH", "B-roll", "punches", "text events/s", "words/screen", "caption colour", "text position T/M/B", "template (mine)"],
        [[r["page"], str(r["rank"]), r["views_text"], f(r["duration"]), f"{r['width']}x{r['height']}", str(r["n_cuts"]), f(r["cuts_per_s"], 2), f(r["avg_shot_s"]), f(r["frac_talking_head"], pct=True),
          f(r["frac_broll"] + r["frac_face_small"] if r["frac_broll"] is not None else None, pct=True), str(r["n_punch"]), f(r["text_events_per_s"]), f(r["caption_words_per_screen"], 0),
          f(r["caption_color"]), "/".join(f(r[k], pct=True) if r[k] is not None else "-" for k in ("caption_pos_top", "caption_pos_middle", "caption_pos_bottom")), (r["j_template"] or "")[:60]] for r in ok]))
    parts.append("\n## Table 2. Look, layout and speech\n")
    parts.append("Desat = share of frames with almost no colour; dark = share of frames darker than 20% luma; letterbox = black bar share of the height (or width for pillarbox); static = share of the frame that never changes (a template background); hook = first 3 s of speech.\n")
    parts.append(table(["page", "rank", "desat", "dark", "warm", "teal-orange", "letterbox", "static", "scale-up intro", "lang", "words/s", "hook (spoken, 3 s)"],
        [[r["page"], str(r["rank"]), f(r["frac_desaturated"], pct=True), f(r["frac_dark"], pct=True), f(r["warm_mean"], 2), f"{f(r['teal_shadow'], 2)}/{f(r['orange_hi'], 2)}", f(r["letterbox"], pct=True), f(r["static_area"], pct=True),
          "yes" if r["intro_reveal"] else "", r["speech_lang"] or r["speech_status"] or "-", f(r["words_per_s"]), (r["hook_spoken"] or "").replace("|", "/")[:70]] for r in ok]))
    parts.append("\n## Table 3. Music\n")
    parts.append("Bed vs voice = loudness of the music stem against the voice stem while someone talks (negative = bed under the voice). Swell = how much louder the music gets when the voice stops. On beat = cuts within 80 ms of a beat; lift = that share divided by what chance would give (above about 1.5 means the editor cut to the beat). Song = what SongRec (Shazam) named from the separated music stem.\n")
    parts.append(table(["page", "rank", "bed vs voice dB", "swell dB", "music-only s", "BPM", "cuts on beat", "lift", "song (SongRec)"],
        [[r["page"], str(r["rank"]), f(r["music_vs_voice_db"]), f(r["music_swell_db"]), f(r["music_only_s"]), f(r["bpm"], 0), f(r["cuts_on_beat_frac"], pct=True), f(r["cuts_on_beat_lift"]),
          (f"{r['song_title']} - {r['song_artist']}" + (" (mix)" if r["song_source"] == "mix" else "")) if r["song_title"] else (r["song_status"] or "-")] for r in ok]))
    parts.append("\n## Table 4. Hooks and endings\n")
    parts.append(table(["page", "rank", "hook type (mine)", "on-screen text first 3 s (OCR)", "ending type (mine)", "ending text (OCR)"],
        [[r["page"], str(r["rank"]), (r["j_hook_type"] or "")[:60], (r["hook_onscreen"] or "").replace("|", "/")[:70], (r["j_ending_type"] or "")[:60], (r["end_text"] or "").replace("|", "/")[:50]] for r in ok]))
    parts.append("\n## Table 5. Judgement from the contact sheets (my reading)\n")
    parts.append(table(["page", "rank", "topic", "B-roll", "caption style", "energy", "polish"],
        [[r["page"], str(r["rank"]), (r["j_topic"] or "")[:40], (r["j_broll"] or "")[:110], (r["j_caption_style"] or "")[:110], (r["j_energy"] or "")[:50], (r["j_polish"] or "")[:30]] for r in ok]))
    bad = [r for r in rows if r["dl_status"] != "ok"]
    parts.append("\n## Reels that could not be downloaded\n")
    parts.append(table(["page", "rank", "reel", "reason"], [[r["page"], str(r["rank"]), r["shortcode"], (r["dl_error"] or "")[:140]] for r in bad]))
    (REPORT / "pilot.md").write_text("\n".join(parts) + "\n")
    print(REPORT / "pilot.md")

if __name__ == "__main__":
    main()
