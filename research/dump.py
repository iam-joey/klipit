"""Compact text of every reel of a page (words, on-screen text and the measured numbers) for reading and classifying.   usage: dump.py <page> [--sample]"""
import os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from lib import *
import board

def g(r, k, n=1):
    v = r[k]
    return "-" if v is None else (f"{v:.{n}f}" if isinstance(v, float) else str(v))

def main():
    db = connect(); page = sys.argv[1]
    sample = {r["shortcode"] for r in board.sample_ranks(db, page)}
    for r in db.execute("SELECT * FROM reels WHERE page=? AND dl_status='ok' ORDER BY rank", (page,)).fetchall():
        c = lambda s, n: (s or "").replace("\n", " ").replace("|", "/")[:n]
        print(f"## {r['shortcode']} #{r['rank']} {r['views_text']} {g(r,'duration',0)}s {r['width']}x{r['height']}{' [ON BOARD]' if r['shortcode'] in sample else ''}")
        print(f"  ig: {c(r['ig_caption'], 110)}")
        print(f"  said({g(r,'speech_lang')}): {c(r['transcript_text'], 170)} ... {c((r['ending_spoken'] or ''), 70)}")
        print(f"  screen: hook[{c(r['hook_onscreen'], 80)}] end[{c(r['end_text'], 50)}] title_bar[{c(r['title_bar_text'], 40)}]")
        print(f"  nums: cuts {g(r,'n_cuts')} ({g(r,'cuts_per_s',2)}/s) shot {g(r,'avg_shot_s')}s th {g(r,'frac_talking_head',2)} card {g(r,'frac_card',2)} broll {g(r,'frac_broll',2)} punch {g(r,'n_punch')} | cap wps {g(r,'caption_words_per_screen',0)} ev/s {g(r,'text_events_per_s')} anim {g(r,'caption_anim')} pos {g(r,'caption_pos_top',1)}/{g(r,'caption_pos_middle',1)}/{g(r,'caption_pos_bottom',1)} caps {g(r,'caption_caps',1)} col {g(r,'caption_color')} acc {g(r,'caption_accent_colors')} | desat {g(r,'frac_desaturated',2)} dark {g(r,'frac_dark',2)} warm {g(r,'warm_mean',2)} lbox {g(r,'letterbox',2)} stack {g(r,'stacked_layout')} static {g(r,'static_area',2)} reveal {g(r,'intro_reveal')} enddark {g(r,'end_dark')} | music {g(r,'music_present')} bed {g(r,'music_vs_voice_db')}dB lift {g(r,'cuts_on_beat_lift')} song [{c(r['song_title'],40)} - {c(r['song_artist'],25)}]")

if __name__ == "__main__":
    main()
