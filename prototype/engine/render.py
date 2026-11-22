"""Render vertical clips from clips.json.

Usage: render.py <project_dir> [clip_id_prefix ...] [--sfx] [--broll] [--out=<folder>]

Reads  clips.json, work/words.json (word timings), work/shots.json (cuts + faces).
Writes out/<clip id>.mp4 and work/ov/<clip id>/ (caption overlay frames).

The clip spec decides everything; this file only draws it:
  keep      source ranges that stay (gaps between them are cut out)
  speaker   who is talking from each source time on (picks the face in a two-shot)
  zooms     [source time, zoom]; a zoom holds until the next one or a camera cut
  style     caption look; layout is "full" (9:16 crop on the speaker) or "band"
"""
import hashlib
import json
import shutil
import subprocess
import sys
import wave
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw, ImageFilter, ImageFont

FPS = 25
OW, OH = 1080, 1920
BAND, BAND_Y = 1080, 430          # square picture and its top edge in the band layout
TITLE_TOP = 1085                  # full layout: hook title sits under the chin
CAP_Y = 1420                      # full layout: caption centre
TITLE_SECONDS = 4.0

# gaming layout: zoomed facecam on top, game below, countdown timer kept as a chip
GAME_FACE_SRC = (1000, 520, 0, 560)      # w, h, x, y in the source
GAME_FACE_Y, GAME_FACE_H = 290, 562
GAME_SRC = (1150, 1080, 770, 0)          # game only: starts right of the players' facecam
GAME_Y, GAME_H = 852, 1014
GAME_CHIP_SRC = (440, 140, 0, 0)         # the countdown timer, top left of the source
GAME_CHIP = (414, 132)
GAME_CAP_Y = 792                         # captions sit on the players' chests

WHITE = (255, 255, 255, 255)
BLACK = (0, 0, 0, 255)
YELLOW = (255, 226, 61, 255)
INK = (14, 14, 18, 255)
RED = (225, 29, 46, 255)

FONTS = {
    "hn_bold": ("/System/Library/Fonts/HelveticaNeue.ttc", 1),
    "hn_med": ("/System/Library/Fonts/HelveticaNeue.ttc", 10),
    "av_heavy": ("/System/Library/Fonts/Avenir Next.ttc", 8),
    "av_bold": ("/System/Library/Fonts/Avenir Next.ttc", 0),
    "av_demi": ("/System/Library/Fonts/Avenir Next.ttc", 2),
    "futura_cx": ("/System/Library/Fonts/Supplemental/Futura.ttc", 4),
    "georgia_b": ("/System/Library/Fonts/Supplemental/Georgia Bold.ttf", 0),
}
_font_cache = {}


def font(name, size):
    key = (name, size)
    if key not in _font_cache:
        path, index = FONTS[name]
        _font_cache[key] = ImageFont.truetype(path, size, index=index)
    return _font_cache[key]


def snap(t):
    return round(t * FPS) / FPS


def norm(token):
    return "".join(ch for ch in token.lower() if ch.isalnum() or ch == "%")


# ---------------------------------------------------------------- timeline ---

def build_segments(clip, shots):
    """Split the kept source ranges at camera cuts and zoom changes."""
    keeps = [(snap(a), snap(b)) for a, b in clip["keep"]]
    cuts = [snap(s["start"]) for s in shots[1:]]
    zooms = [(snap(t), z) for t, z in clip.get("zooms", [])]
    zones = [(snap(t), z) for t, z in clip.get("face_zones", [])]
    points = set(cuts) | {t for t, _ in zooms} | {t for t, _ in zones}
    segs, out = [], 0.0
    for a, b in keeps:
        pts = sorted({a, b} | {p for p in points if a < p < b})
        for s, e in zip(pts[:-1], pts[1:]):
            mid = (s + e) / 2
            shot = next(sh for sh in shots if sh["start"] - 1e-6 <= mid < sh["end"] + 1e-6)
            zoom = 1.0
            for t, z in zooms:
                if t <= s + 1e-6 and t >= snap(shot["start"]) - 1e-6:
                    zoom = z
            speaker = "guest"
            for t, who in clip["speaker"]:
                if t <= mid:
                    speaker = who
            face = None
            for t, z in zones:
                if t <= s + 1e-6:
                    face = z
            segs.append({"s": s, "e": e, "out": out, "shot": shot, "zoom": zoom, "speaker": speaker,
                         "face": face})
            out += e - s
    return keeps, segs, out


def crop_for(seg, layout, W, H):
    people = seg["shot"]["people"]
    if not people:
        cx, cy = W / 2, H * 0.4
    elif len(people) == 1:
        cx, cy = people[0]["cx"], people[0]["cy"]
    else:
        p = people[0] if seg["speaker"] == "host" else people[-1]
        cx, cy = p["cx"], p["cy"]
    ch = H / seg["zoom"]
    cw = ch if layout == "band" else ch * 9 / 16
    cw, ch = int(cw / 2) * 2, int(ch / 2) * 2
    x = min(max(cx - cw / 2, 0), W - cw)
    y = min(max(cy - (cy / H) * ch, 0), H - ch)   # the face keeps its place when zooming
    return cw, ch, int(x), int(y)


SWEARS = ("motherfuck", "fuck", "shit", "bitch", "dick", "pussy", "nigga")


def mask_swears(text):
    """f***: keep the first letter of a swear, star the rest of it."""
    low = text.lower()
    for stem in SWEARS:
        i = low.find(stem)
        if i >= 0:
            text = text[:i + 1] + "*" * (len(stem) - 1) + text[i + len(stem):]
            low = text.lower()
    return text


def clip_words(clip, words, keeps):
    """Words inside the kept ranges, with fixes applied and times on the output clock."""
    fixes = {f"{float(k):.2f}": v for k, v in clip.get("fixes", {}).items()}
    out, offset = [], 0.0
    for a, b in keeps:
        for w in words:
            if not (a - 0.02 <= w["s"] < b):
                continue
            text = fixes.get(f"{w['s']:.2f}", w["w"])
            if not text:
                continue
            # the transcriber splits "$10,000" and "50%" into two tokens; join them back
            if out and text[0] in "-'" and len(text) > 1:         # "stick" + "-up.", "y" + "'all"
                out[-1]["text"] += text
                out[-1]["t1"] = min(w["e"], b) - a + offset
                continue
            text = mask_swears(text)
            if out and (text == "%" or (text[0] == "," and text[1:2].isdigit())) and out[-1]["text"][-1].isdigit():
                out[-1]["text"] += text
                out[-1]["t1"] = min(w["e"], b) - a + offset
                continue
            speaker = "guest"
            for t, who in clip["speaker"]:
                if t <= w["s"] + 0.05:
                    speaker = who
            out.append({
                "text": text,
                "t0": max(0.0, w["s"] - a) + offset,
                "t1": min(w["e"], b) - a + offset,
                "speaker": speaker,
            })
        offset += b - a
    return out


def group_words(ws, max_words, max_chars, gap=0.5):
    groups, cur = [], []
    for w in ws:
        if cur:
            last = cur[-1]
            chars = sum(len(x["text"]) + 1 for x in cur) + len(w["text"])
            if (len(cur) >= max_words or chars > max_chars or w["t0"] - last["t1"] > gap
                    or last["text"][-1] in ".?!,"
                    or w["speaker"] != last["speaker"]):
                groups.append(cur)
                cur = []
        cur.append(w)
    if cur:
        groups.append(cur)
    timed = []
    for i, g in enumerate(groups):
        t0 = max(0.0, g[0]["t0"] - 0.04)
        t1 = g[-1]["t1"] + 0.4
        if i + 1 < len(groups):
            t1 = min(t1, max(groups[i + 1][0]["t0"] - 0.04, t0 + 0.2))
        timed.append({"words": g, "t0": snap(t0), "t1": snap(t1)})
    return timed


# ----------------------------------------------------------------- drawing ---

def render_block(lines, stroke=0, shadow=True, glow=0, box=None, line_gap=8, align="center"):
    """lines: list of lines; a line is a list of (text, font, fill, alpha[, glowing]).

    Returns a tight RGBA image. `box` = (fill, pad_x, pad_y, radius) draws a label
    behind each line. Words with alpha 0 keep their space but are not drawn.
    """
    measured = []
    for line in lines:
        asc = max(f.getmetrics()[0] for _, f, *_ in line)
        desc = max(f.getmetrics()[1] for _, f, *_ in line)
        widths = []
        for i, (text, f, *_rest) in enumerate(line):
            widths.append(f.getlength(text + (" " if i < len(line) - 1 else "")))
        measured.append((sum(widths), asc, desc, widths))
    pad = stroke + (glow * 3 if glow else 0) + 28
    box_px, box_py = (box[1], box[2]) if box else (0, 0)
    width = int(max(m[0] for m in measured)) + 2 * (pad + box_px)
    height = int(sum(m[1] + m[2] + 2 * box_py for m in measured) + line_gap * (len(lines) - 1)) + 2 * pad
    text_layer = Image.new("RGBA", (width, height), (0, 0, 0, 0))
    under = Image.new("RGBA", (width, height), (0, 0, 0, 0))
    glow_layer = Image.new("RGBA", (width, height), (0, 0, 0, 0))
    td, ud, gd = ImageDraw.Draw(text_layer), ImageDraw.Draw(under), ImageDraw.Draw(glow_layer)
    y = pad
    for line, (lw, asc, desc, widths) in zip(lines, measured):
        x = (width - lw) / 2 if align == "center" else pad + box_px
        if box:
            ud.rounded_rectangle([x - box_px, y, x + lw + box_px, y + asc + desc + 2 * box_py],
                                 radius=box[3], fill=box[0])
        base = y + box_py + asc
        for (text, f, fill, alpha, *rest), w in zip(line, widths):
            if alpha > 0:
                colour = fill[:3] + (int(255 * alpha),)
                if shadow and not box:
                    ud.text((x + 3, base + 5), text, font=f, fill=(0, 0, 0, int(190 * alpha)), anchor="ls",
                            stroke_width=stroke, stroke_fill=(0, 0, 0, int(190 * alpha)))
                if glow and rest and rest[0]:
                    gd.text((x, base), text, font=f, fill=colour, anchor="ls")
                td.text((x, base), text, font=f, fill=colour, anchor="ls",
                        stroke_width=stroke, stroke_fill=(0, 0, 0, int(255 * alpha)))
            x += w
        y += asc + desc + 2 * box_py + line_gap
    if shadow and not box:
        under = under.filter(ImageFilter.GaussianBlur(5))
    img = under
    if glow:
        halo = glow_layer.filter(ImageFilter.GaussianBlur(glow))
        img = Image.alpha_composite(img, halo)
        img = Image.alpha_composite(img, halo)
    return Image.alpha_composite(img, text_layer)


def wrap(tokens, f, max_w):
    lines, cur = [], []
    for tok in tokens:
        if cur and f.getlength(" ".join(t[0] for t in cur + [tok])) > max_w:
            lines.append(cur)
            cur = []
        cur.append(tok)
    if cur:
        lines.append(cur)
    return lines


def accent_flags(line, accents):
    """Which words of a title line belong to an accent phrase."""
    toks = line.split()
    flags = [False] * len(toks)
    for phrase in accents:
        p = phrase.split()
        for i in range(len(toks) - len(p) + 1):
            if [norm(t) for t in toks[i:i + len(p)]] == [norm(t) for t in p]:
                for j in range(i, i + len(p)):
                    flags[j] = True
    return list(zip(toks, flags))


WITH_SFX = False
WITH_BROLL = False
OUT_DIR = None          # set by --out=<folder>; default is <project>/out


def pop_scale(tt):
    """Entrance pop: small, slight overshoot, then rest."""
    if tt < 0.035:
        return 0.86
    if tt < 0.075:
        return 1.04
    return 1.0


# ------------------------------------------------------------------ styles ---

def title_item(clip, style, duration):
    lines, accents = clip["title"], clip.get("title_accent", [])
    if style in ("band_plain", "gaming_bold"):
        f = font("hn_bold", 60 if style == "band_plain" else 58)
        block = render_block([[(t, f, YELLOW if a else WHITE, 1) for t, a in accent_flags(l, accents)] for l in lines],
                             stroke=0, shadow=False, line_gap=14)
        cy = (BAND_Y if style == "band_plain" else GAME_FACE_Y) - 40 - block.height // 2 + 28
        return {"t0": 0.0, "t1": duration + 1, "offsets": [0], "make": lambda tt: (block, OW // 2, cy, 1.0)}
    if style == "speaker_colour":
        f = font("av_heavy", 58)
        block = render_block([[(t, f, RED if a else INK, 1) for t, a in accent_flags(l, accents)] for l in lines],
                             shadow=False, box=(WHITE, 26, 12, 22), line_gap=-4)
    elif style == "bold_keyword":
        f = font("futura_cx", 74)
        block = render_block([[(t.upper(), f, RED if a else INK, 1) for t, a in accent_flags(l, accents)]
                              for l in lines], shadow=False, box=(YELLOW, 24, 6, 14), line_gap=-2)
    elif style == "minimal":
        f = font("georgia_b", 60)
        block = render_block([[(t, f, WHITE, 1) for t, _ in accent_flags(l, accents)] for l in lines],
                             stroke=2, line_gap=10)
    else:  # glow
        f = font("av_heavy", 72)
        block = render_block([[(t, f, YELLOW if a else WHITE, 1, True) for t, a in accent_flags(l, accents)]
                              for l in lines], glow=14, line_gap=6)
    cy = TITLE_TOP + block.height // 2 - 28
    return {"t0": 0.12, "t1": TITLE_SECONDS, "offsets": [0, 0.04, 0.08],
            "make": lambda tt: (block, OW // 2, cy, pop_scale(tt))}


def caption_items(clip, style, ws):
    keywords = {norm(k) for k in clip.get("keywords", [])}
    items = []

    def is_kw(text):
        return norm(text) in keywords

    if style == "speaker_colour":
        f = font("av_heavy", 66)
        for g in group_words(ws, 4, 22):
            fill = WHITE if g["words"][0]["speaker"] == "host" else YELLOW
            lines = wrap([(w["text"], f, fill, 1) for w in g["words"]], f, 900)
            block = render_block(lines, stroke=7)
            items.append({"t0": g["t0"], "t1": g["t1"], "offsets": [0, 0.04, 0.08],
                          "make": lambda tt, b=block: (b, OW // 2, CAP_Y, pop_scale(tt))})
    elif style == "band_plain":
        f = font("av_bold", 58)
        for g in group_words(ws, 3, 18):
            block = render_block([[(w["text"], f, WHITE, 1) for w in g["words"]]], stroke=6)
            items.append({"t0": g["t0"], "t1": g["t1"], "offsets": [0],
                          "make": lambda tt, b=block: (b, OW // 2, BAND_Y + BAND - 110, 1.0)})
    elif style == "bold_keyword":
        f = font("futura_cx", 104)
        for g in group_words(ws, 3, 16):
            used, toks = False, []
            for w in g["words"]:
                kw = is_kw(w["text"]) and not used
                used = used or kw
                toks.append((w["text"].upper(), f, YELLOW if kw else WHITE, 1))
            block = render_block(wrap(toks, f, 940), stroke=9, line_gap=-6)
            items.append({"t0": g["t0"], "t1": g["t1"], "offsets": [0, 0.04, 0.08],
                          "make": lambda tt, b=block: (b, OW // 2, CAP_Y, pop_scale(tt))})
    elif style == "gaming_bold":
        f = font("futura_cx", 88)
        for g in group_words(ws, 3, 14):
            used, toks = False, []
            for w in g["words"]:
                kw = is_kw(w["text"]) and not used
                used = used or kw
                toks.append((w["text"].upper(), f, YELLOW if kw else WHITE, 1))
            block = render_block([toks], stroke=9)
            if block.width > OW - 40:
                block = block.resize((OW - 40, int(block.height * (OW - 40) / block.width)), Image.LANCZOS)
            items.append({"t0": g["t0"], "t1": g["t1"], "offsets": [0, 0.04, 0.08], "kw": used,
                          "make": lambda tt, b=block: (b, OW // 2, GAME_CAP_Y, pop_scale(tt))})
    elif style == "minimal":
        f = font("hn_med", 46)
        for g in group_words(ws, 3, 18):
            block = render_block([[(w["text"], f, WHITE, 1) for w in g["words"]]], stroke=1)
            items.append({"t0": g["t0"], "t1": g["t1"], "offsets": [0],
                          "make": lambda tt, b=block: (b, OW // 2, CAP_Y - 40, 1.0)})
    else:  # glow: small white words, one big glowing keyword per phrase, revealed word by word
        small, big = font("av_demi", 52), font("av_heavy", 108)
        for g in group_words(ws, 4, 20):
            used, layout = False, []          # layout: lines of (word index, is keyword)
            for i, w in enumerate(g["words"]):
                kw = is_kw(w["text"]) and not used
                used = used or kw
                if kw or not layout or layout[-1][0][1]:
                    layout.append([(i, kw)])
                else:
                    layout[-1].append((i, kw))
            reveal = [snap(w["t0"]) - g["t0"] for w in g["words"]]
            reveal[0] = 0.0
            cache = {}

            def make(tt, g=g, layout=layout, reveal=reveal, cache=cache):
                state = tuple(0 if tt < r - 1e-6 else (1 if tt < r + 0.04 - 1e-6 else 2) for r in reveal)
                if state not in cache:
                    lines = []
                    for line in layout:
                        row = []
                        for i, kw in line:
                            alpha = (0, 0.45, 1)[state[i]]
                            row.append((g["words"][i]["text"], big if kw else small,
                                        YELLOW if kw else WHITE, alpha, kw))
                        lines.append(row)
                    cache[state] = render_block(lines, glow=16, line_gap=-2)
                return cache[state], OW // 2, CAP_Y, 1.0

            offsets = sorted({0.0} | {r for r in reveal} | {r + 0.04 for r in reveal})
            items.append({"t0": g["t0"], "t1": g["t1"], "offsets": offsets, "make": make})
    return items


# ----------------------------------------------------------------- overlay ---

def write_overlay(items, duration, folder):
    """Composite the items into PNG frames, one per change, and a concat list."""
    if folder.exists():
        shutil.rmtree(folder)
    folder.mkdir(parents=True)
    times = {0.0, snap(duration)}
    for it in items:
        for off in it["offsets"]:
            times.add(snap(it["t0"] + off))
        times.add(snap(it["t1"]))
    times = sorted(t for t in times if 0 <= t <= snap(duration))
    seen, entries = {}, []
    for a, b in zip(times[:-1], times[1:]):
        canvas = Image.new("RGBA", (OW, OH), (0, 0, 0, 0))
        for it in items:
            if it["t0"] - 1e-6 <= a < it["t1"] - 1e-6:
                block, cx, cy, scale = it["make"](a - it["t0"])
                if scale != 1.0:
                    block = block.resize((max(2, int(block.width * scale)), max(2, int(block.height * scale))),
                                         Image.LANCZOS)
                canvas.alpha_composite(block, (int(cx - block.width / 2), int(cy - block.height / 2)))
        digest = hashlib.md5(canvas.tobytes()).hexdigest()
        if digest not in seen:
            seen[digest] = f"{len(seen):04d}.png"
            canvas.save(folder / seen[digest], compress_level=1)
        if entries and entries[-1][0] == seen[digest]:
            entries[-1][1] += b - a
        else:
            entries.append([seen[digest], b - a])
    lines = ["ffconcat version 1.0"]
    for name, d in entries:
        lines += [f"file '{name}'", f"duration {d:.3f}"]
    lines.append(f"file '{entries[-1][0]}'")
    (folder / "list.txt").write_text("\n".join(lines) + "\n")
    return len(seen), len(entries)


# ----------------------------------------------------------- sound effects ---

SFX_SR = 48000
# level of each sound against its own -6 dBFS peak; the voice sits at -14 LUFS
SFX_GAIN_DB = {"impact": -7, "boom": -5, "whoosh": -11, "pop": -14, "ding": -9, "fail": -6, "riser": -11}
SFX_MIN_GAP = 0.6


def out_time(src_t, keeps):
    """Source seconds -> clip seconds, or None when that moment was cut out."""
    offset = 0.0
    for a, b in keeps:
        if a - 0.05 <= src_t <= b + 0.05:
            return max(0.0, src_t - a) + offset
        offset += b - a
    return None


def build_sfx(demo, clip, keeps, duration, items, folder):
    """Place sounds on visual events and tagged beats; write one mixed track.

    Automatic: a thump as the clip opens, a whoosh over every jump cut, a soft pop
    on every third highlighted word. Tagged: clip["sfx"]["beats"] = [[source
    seconds, sound]]. A riser is placed so it ends on its beat. Beats win when two
    cues are closer than SFX_MIN_GAP.
    """
    sounds = {}
    for path in (Path(__file__).resolve().parent.parent.parent / "sounds" / "sfx").glob("*.wav"):
        with wave.open(str(path), "rb") as w:
            sounds[path.stem] = np.frombuffer(w.readframes(w.getnframes()), dtype="<i2").astype(np.float32) / 32768
    cues = []                                           # (clip seconds, sound, priority)
    for src_t, name in clip["sfx"].get("beats", []):
        tt = out_time(src_t, keeps)
        if tt is not None and name in sounds:
            if name == "riser":
                tt = max(0.0, tt - len(sounds[name]) / SFX_SR)
            cues.append((tt, name, 2))
    if clip["sfx"].get("auto", True):
        cues.append((0.0, "impact", 1))
        offset = 0.0
        for a, b in keeps[:-1]:
            offset += b - a
            cues.append((max(0.0, offset - 0.2), "whoosh", 1))
        kw_groups = [it for it in items if it.get("kw")]
        cues += [(it["t0"], "pop", 0) for it in kw_groups[2::3]]
    cues.sort(key=lambda c: (-c[2], c[0]))
    placed = []
    for tt, name, pr in cues:
        if all(abs(tt - p[0]) >= SFX_MIN_GAP for p in placed):
            placed.append((tt, name))
    track = np.zeros(int(duration * SFX_SR) + 1, dtype=np.float32)
    for tt, name in placed:
        snd = sounds[name] * 10 ** (SFX_GAIN_DB.get(name, -10) / 20)
        i = int(tt * SFX_SR)
        snd = snd[:max(0, len(track) - i)]
        track[i:i + len(snd)] += snd
    path = folder / "sfx.wav"
    with wave.open(str(path), "wb") as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(SFX_SR)
        w.writeframes((np.clip(track, -1, 1) * 32767).astype("<i2").tobytes())
    return path, sorted(placed)


# ------------------------------------------------------------------ render ---

def render(demo, clip, words, shots_doc):
    W, H = shots_doc["width"], shots_doc["height"]
    layout, style = clip["layout"], clip["style"]
    keeps, segs, duration = build_segments(clip, shots_doc["shots"])
    s0 = keeps[0][0]
    span = keeps[-1][1] - s0

    ws = clip_words(clip, words, keeps)
    items = [title_item(clip, style, duration)] + caption_items(clip, style, ws)
    folder = demo / "work" / "ov" / clip["id"]
    frames, entries = write_overlay(items, duration, folder)
    sfx_path, sfx_cues = (None, [])
    if WITH_SFX and clip.get("sfx"):
        sfx_path, sfx_cues = build_sfx(demo, clip, keeps, duration, items, folder)

    parts, n = [], len(segs)
    if n > 1:
        parts.append("[0:v]split=%d%s" % (n, "".join(f"[v{i}]" for i in range(n))))
    for i, seg in enumerate(segs):
        a, b = round((seg["s"] - s0) * FPS), round((seg["e"] - s0) * FPS)
        src = f"[v{i}]" if n > 1 else "[0:v]"
        chain = f"{src}trim=start_frame={a}:end_frame={b},setpts=PTS-STARTPTS"
        if layout == "gaming":
            # one composed frame per segment: game below, zoomed facecam above, money chip
            fw, fh, fx, fy = seg["face"] or GAME_FACE_SRC
            gw, gh, gx, gy = GAME_SRC
            parts.append(chain + f",split={3 if GAME_CHIP_SRC else 2}[g{i}][f{i}]" + (f"[c{i}]" if GAME_CHIP_SRC else ""))
            parts.append(f"[g{i}]crop={gw}:{gh}:{gx}:{gy},scale={OW}:{GAME_H}:flags=lanczos,setsar=1,"
                         f"pad={OW}:{OH}:0:{GAME_Y}:black[gp{i}]")
            parts.append(f"[f{i}]crop={fw}:{fh}:{fx}:{fy},scale={OW}:{GAME_FACE_H}:flags=lanczos,setsar=1[fp{i}]")
            if GAME_CHIP_SRC:
                cw, ch, cx, cy = GAME_CHIP_SRC
                parts.append(f"[c{i}]crop={cw}:{ch}:{cx}:{cy},scale={GAME_CHIP[0]}:{GAME_CHIP[1]}:flags=lanczos,"
                             f"pad={GAME_CHIP[0] + 6}:{GAME_CHIP[1] + 6}:3:3:black[cp{i}]")
                parts.append(f"[gp{i}][fp{i}]overlay=0:{GAME_FACE_Y}[gf{i}]")
                parts.append(f"[gf{i}][cp{i}]overlay=0:{GAME_Y}[s{i}]")
            else:
                parts.append(f"[gp{i}][fp{i}]overlay=0:{GAME_FACE_Y}[s{i}]")
            continue
        cw, ch, x, y = crop_for(seg, layout, W, H)
        size = f"{OW}:{BAND}" if layout == "band" else f"{OW}:{OH}"
        parts.append(chain + f",crop={cw}:{ch}:{x}:{y},scale={size}:flags=lanczos,setsar=1[s{i}]")
    parts.append("".join(f"[s{i}]" for i in range(n)) + f"concat=n={n}:v=1:a=0[cat]")
    base = "[cat]"
    if layout == "gaming":
        pass
    elif layout == "band":
        parts.append(f"{base}pad={OW}:{OH}:0:{BAND_Y}:black[pad]")
        base = "[pad]"
    else:
        parts.append(f"{base}unsharp=5:5:0.5[sharp]")
        base = "[sharp]"
    if style == "glow":
        parts.append(f"{base}eq=brightness=-0.07:saturation=0.9,vignette=PI/4.2[dim]")
        base = "[dim]"
    # B-roll: stock footage covers the picture for a few seconds; voice and captions carry on
    broll = []
    if WITH_BROLL and layout in ("band", "full"):
        root = Path(__file__).resolve().parent.parent
        first_input = 2 + (1 if sfx_path else 0)
        tw, th, ty = (OW, BAND, BAND_Y) if layout == "band" else (OW, OH, 0)
        for cue in clip.get("broll", []):
            t0 = out_time(cue["at"], keeps)
            path = Path(cue["file"]) if Path(cue["file"]).is_absolute() else root / cue["file"]
            if t0 is None or not path.exists():
                continue
            t0 = snap(t0)
            t1 = snap(min(t0 + cue["dur"], duration - 1.0))     # the clip ends on the speaker
            if t1 - t0 < 1.0:
                continue
            j = len(broll)
            parts.append(f"[{first_input + j}:v]trim=start={cue.get('skip', 0):.2f}:duration={t1 - t0:.3f},"
                         f"setpts=PTS-STARTPTS+{t0:.3f}/TB,fps={FPS},"
                         f"scale={tw}:{th}:force_original_aspect_ratio=increase:flags=lanczos,"
                         f"crop={tw}:{th},setsar=1,format=yuv420p[b{j}]")
            parts.append(f"{base}[b{j}]overlay=0:{ty}:enable='between(t,{t0:.3f},{t1:.3f})':eof_action=pass[bb{j}]")
            base = f"[bb{j}]"
            broll.append((t0, t1, path))
    parts.append(f"[1:v]fps={FPS},format=rgba[ov]")
    parts.append(f"{base}[ov]overlay=0:0:eof_action=pass,format=yuv420p[vout]")

    m = len(keeps)
    if m > 1:
        parts.append("[0:a]asplit=%d%s" % (m, "".join(f"[a{i}]" for i in range(m))))
    for i, (a, b) in enumerate(keeps):
        src = f"[a{i}]" if m > 1 else "[0:a]"
        d = b - a
        parts.append(f"{src}atrim=start={a - s0:.3f}:end={b - s0:.3f},asetpts=PTS-STARTPTS,"
                     f"afade=t=in:d=0.01,afade=t=out:st={d - 0.012:.3f}:d=0.012[k{i}]")
    voice = "[voice]" if sfx_path else "[aout]"
    parts.append("".join(f"[k{i}]" for i in range(m)) + f"concat=n={m}:v=0:a=1,"
                 f"loudnorm=I=-14:TP=-1.5:LRA=11,aresample=48000{voice}")
    if sfx_path:
        # effects are mixed after the voice is levelled, so they never duck it
        parts.append("[2:a]aresample=48000[fx]")
        parts.append("[voice][fx]amix=inputs=2:duration=first:normalize=0,alimiter=limit=0.9[aout]")

    out = (OUT_DIR or demo / "out") / f"{clip['id']}{'-sfx' if sfx_path else ''}{'-broll' if broll else ''}.mp4"
    cmd = ["ffmpeg", "-y", "-v", "error", "-ss", f"{s0:.3f}", "-t", f"{span + 0.5:.3f}", "-i", str(demo / "work/src.mp4"),
           "-f", "concat", "-safe", "0", "-i", str(folder / "list.txt"),
           *(["-i", str(sfx_path)] if sfx_path else []),
           *[arg for _, _, path in broll for arg in ("-i", str(path))],
           "-filter_complex", ";".join(parts), "-map", "[vout]", "-map", "[aout]",
           "-r", str(FPS), "-t", f"{duration:.3f}", "-c:v", "h264_videotoolbox", "-b:v", "6500k",
           "-c:a", "aac", "-b:a", "160k", "-movflags", "+faststart", str(out)]
    run = subprocess.run(cmd, capture_output=True, text=True)
    if run.returncode != 0:
        print(run.stderr[-3000:])
        raise SystemExit(f"ffmpeg failed for {clip['id']}")
    shown = [f"{s['s']:.2f}-{s['e']:.2f} {s['speaker']} z{s['zoom']}" for s in segs]
    print(f"{clip['id']}: {duration:.1f}s, {n} segments, {len(ws)} words, {frames} overlay frames -> {out.name}")
    print("   " + " | ".join(shown))
    if broll:
        print("   b-roll: " + ", ".join(f"{path.name}@{a:.1f}-{b:.1f}s" for a, b, path in broll))
    if sfx_cues:
        print("   sounds: " + ", ".join(f"{name}@{tt:.1f}s" for tt, name in sfx_cues))


def main():
    demo = Path(sys.argv[1])
    global WITH_SFX
    global WITH_BROLL
    WITH_BROLL = "--broll" in sys.argv
    WITH_SFX = "--sfx" in sys.argv
    only = [a for a in sys.argv[2:] if not a.startswith("--")]
    global OUT_DIR
    for a in sys.argv[2:]:
        if a.startswith("--out="):
            OUT_DIR = Path(a.split("=", 1)[1]).expanduser()
            OUT_DIR.mkdir(parents=True, exist_ok=True)
    spec = json.loads((demo / "clips.json").read_text())
    words = json.loads((demo / "work/words.json").read_text())
    shots_doc = json.loads((demo / "work/shots.json").read_text())
    global FPS, GAME_FACE_SRC, GAME_FACE_Y, GAME_FACE_H, GAME_SRC, GAME_Y, GAME_H
    global GAME_CHIP_SRC, GAME_CHIP, GAME_CAP_Y
    FPS = round(shots_doc["fps"])
    g = spec.get("gaming")          # measured once per source video
    if g:
        GAME_FACE_SRC, GAME_FACE_Y, GAME_FACE_H = tuple(g["face_src"]), g["face_y"], g["face_h"]
        GAME_SRC, GAME_Y, GAME_H = tuple(g["game_src"]), g["game_y"], g["game_h"]
        GAME_CHIP_SRC = tuple(g["chip_src"]) if g.get("chip_src") else None
        GAME_CHIP = tuple(g["chip"]) if g.get("chip") else None
        GAME_CAP_Y = g["cap_y"]
    (demo / "out").mkdir(exist_ok=True)
    for clip in spec["clips"]:
        if only and not any(clip["id"].startswith(p) for p in only):
            continue
        render(demo, clip, words, shots_doc)


if __name__ == "__main__":
    main()
