"""Print a short text digest of one reel from the database, to read next to its contact sheet.  usage: digest.py <shortcode>"""
import os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import json
from lib import *
db = connect()
for code in sys.argv[1:]:
    r = db.execute("SELECT * FROM reels WHERE shortcode=?", (code,)).fetchone()
    f = lambda k, n=2: "-" if r[k] is None else (round(r[k], n) if isinstance(r[k], float) else r[k])
    print(f"== {r['page']} #{r['rank']} {code} {r['views_text']} {f('duration',1)}s {r['width']}x{r['height']} {f('speech_lang')} ==")
    print("caption(IG):", (r["ig_caption"] or "").replace("\n", " ")[:160])
    print("spoken:", (r["transcript_text"] or "")[:260])
    print("hook on-screen:", r["hook_onscreen"], "| end on-screen:", r["end_text"])
    print(f"cuts {f('n_cuts')} ({f('cuts_per_s')}/s, avg {f('avg_shot_s')}s) fades {f('n_fades')} th {f('frac_talking_head')} broll {f('frac_broll')} card {f('frac_card')} punch {f('n_punch')} maxzoom {f('max_zoom')} shake {f('shake_rms')} | desat {f('frac_desaturated')} dark {f('frac_dark')} warm {f('warm_mean')} letterbox {f('letterbox')} blurbg {f('blurred_bg')} static {f('static_area')} intro_reveal {f('intro_reveal')}")
    print(f"captions: wps {f('caption_words_per_screen')} ev/s {f('text_events_per_s')} pos T/M/B {f('caption_pos_top',1)}/{f('caption_pos_middle',1)}/{f('caption_pos_bottom',1)} caps {f('caption_caps')} h {f('caption_height',3)} colour {f('caption_color')} accents {f('caption_accent_colors')} bg {f('caption_bg_color')} face {f('caption_rel_face')} title_bar {f('title_bar_text')}")
    print(f"music: present {f('music_present')} vs voice {f('music_vs_voice_db',1)}dB swell {f('music_swell_db',1)} only {f('music_only_s',1)}s intro {f('music_only_intro_s',1)} outro {f('music_only_outro_s',1)} bpm {f('bpm',0)} beatreg {f('beat_regularity')} onbeat {f('cuts_on_beat_frac')} lift {f('cuts_on_beat_lift')} song: {r['song_title']} - {r['song_artist']} ({r['song_source']}) | IG track {r['ig_track']}")
    print("comments asking music:", r["comments_ask_music"], "/", r["comments_sampled"], "likes", r["ig_likes"])
