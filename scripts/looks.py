#!/usr/bin/env python3
"""Clipkit's colour looks, made by us from the numbers below (see docs/integrations/luts.md for the why).

Writes `crates/engine/src/export/looks/<name>.cube` (what an export is drawn with) and `apps/web/src/lib/lutLooks.ts`
(what the browser's preview imitates them with). Run after a change: `python3 scripts/looks.py`. `--check` only says
whether the files on disk are the ones this makes, and whether every look keeps skin like skin.
`--review VIDEO OUT SECOND... [--reference PICTURE]` makes a page in OUT with a before and after clip of every look
(4 seconds from each SECOND of VIDEO), drawn with the filters the export uses (`export/looks.rs`).

Everything is done on Rec.709 pictures as they are stored (gamma-encoded R, G, B from 0 to 1). For each colour:

1. tone      v' = black + (white - black) * S(v ** gamma), S(x) = x - contrast * sin(2 pi x) / (2 pi), on each of
             R, G and B (as film does: nothing can leave 0..1, and contrast brings a little colour with it).
2. colour    saturation about the luma (y = 0.2126 R + 0.7152 G + 0.0722 B); greens and blues may be muted or turned a
             little (by their hue).
3. toning    a tint for the shadows, the middle and the highlights, weighted (1-y)^2, 4y(1-y) and y^2. A tint has no
             luma of its own (it is taken out), and fades to nothing at pure black and pure white.
4. skin      colours that look like skin (hue about 8 to 38 degrees, saturation 0.2 to 0.68, not near black) are mixed
             back toward the colour with the tone only, by the look's `skin` share. The result is clipped to 0..1.

Strength is not in the files: the engine blends each point toward "no change" by it.
"""

import colorsys
import html
import math
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CUBES = ROOT / "crates/engine/src/export/looks"
PREVIEW = ROOT / "apps/web/src/lib/lutLooks.ts"
#: Points along each side of a cube. ffmpeg interpolates between them; at 17 that is within 5 of 255 of the formulas
#: everywhere and within 4 for 99 colours in 100, at a seventh of the size of 33.
SIZE = 17

PLAIN = dict(black=0.0, white=1.0, gamma=1.0, contrast=0.0, sat=1.0, shadows=(0, 0, 0), mids=(0, 0, 0), highs=(0, 0, 0),
             greens=(1.0, 0.0), blues=(1.0, 0.0), skin=0.0, mono=None)

#: greens / blues: (saturation share, push): a push turns greens toward olive (more red) and blues toward teal (more green).
LOOKS = {
    # A warm negative film: soft blacks and whites, cream highlights.
    "warm_film": dict(black=0.03, white=0.97, contrast=0.18, sat=0.96, shadows=(0.020, 0.004, -0.016), mids=(0.020, 0.002, -0.026),
                      highs=(0.045, 0.016, -0.050), greens=(0.85, 0.05), skin=0.5),
    # Teal shadows against orange light; skin stays on the warm side.
    "teal_orange": dict(contrast=0.22, sat=1.05, shadows=(-0.065, 0.014, 0.070), highs=(0.070, 0.014, -0.075), blues=(1.0, 0.12), skin=0.75),
    # Brighter middle, a touch more colour and contrast, neutral whites.
    "clean": dict(gamma=0.88, contrast=0.10, sat=1.07, highs=(-0.004, 0.0, 0.006), skin=0.4),
    # Darker, muted, cool shadows.
    "moody": dict(black=-0.012, white=0.95, gamma=1.15, contrast=0.24, sat=0.76, shadows=(-0.024, 0.0, 0.034), highs=(0.012, 0.002, -0.014),
                  greens=(0.8, 0.0), skin=0.6),
    # Black and white, mixed a little toward red so that faces stay light.
    "mono": dict(contrast=0.28, mono=(0.32, 0.58, 0.10)),
    # A faded print: lifted blacks, yellowed light, green-blue shadows.
    "vintage": dict(black=0.075, white=0.94, contrast=0.12, sat=0.72, shadows=(-0.014, 0.018, 0.028), mids=(0.018, 0.006, -0.018),
                    highs=(0.046, 0.032, -0.056), greens=(0.85, 0.10), blues=(0.8, 0.10), skin=0.4),
    # The "cinematic vlog" grade, after the founder's reference: deep blacks, teal-grey shadows, amber light, olive greens.
    "cinema": dict(black=-0.015, white=0.92, gamma=1.12, contrast=0.28, sat=0.92, shadows=(-0.040, 0.014, 0.020), mids=(0.030, 0.008, -0.040),
                   highs=(0.044, 0.024, -0.078), greens=(0.70, 0.12), blues=(0.74, 0.18), skin=0.6),
}

#: Skin from very light to very deep, as sRGB. Each look must keep their hue (`skin_report`).
SKIN = [(246, 208, 184), (232, 183, 150), (208, 155, 115), (173, 120, 84), (125, 82, 56), (78, 50, 36)]
#: The most a look may turn a skin colour, in degrees, and what it may do to its saturation.
MOST_TURN, SATURATION = 8.0, (0.65, 1.35)


def luma(c):
    return 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]


def clamp(x, low=0.0, high=1.0):
    return min(high, max(low, x))


def smooth(low, high, x):
    t = clamp((x - low) / (high - low))
    return t * t * (3 - 2 * t)


def tone(look, y):
    x = clamp(y) ** look["gamma"]
    x -= look["contrast"] * math.sin(2 * math.pi * x) / (2 * math.pi)
    return look["black"] + (look["white"] - look["black"]) * x


def near(hue, centre, half, edge):
    """1 within `half` degrees of `centre`, falling to 0 `edge` further."""
    away = abs((hue - centre + 180) % 360 - 180)
    return 1 - smooth(half, half + edge, away)


def skinness(c):
    h, s, v = colorsys.rgb_to_hsv(*c)
    return near(h * 360, 23, 15, 16) * smooth(0.10, 0.20, s) * (1 - smooth(0.68, 0.86, s)) * smooth(0.08, 0.24, v)


def apply(params, c):
    look = {**PLAIN, **params}
    if look["mono"]:
        y = sum(w * v for w, v in zip(look["mono"], c))
        return [clamp(tone(look, y))] * 3
    toned = [clamp(tone(look, v)) for v in c]
    ty = luma(toned)
    h, s, _ = colorsys.rgb_to_hsv(*c)
    chroma = max(c) - min(c)
    green = near(h * 360, 110, 30, 30) * smooth(0.05, 0.2, s)
    blue = near(h * 360, 220, 25, 30) * smooth(0.05, 0.2, s)
    sat = look["sat"] * (1 + green * (look["greens"][0] - 1)) * (1 + blue * (look["blues"][0] - 1))
    out = [ty + (v - ty) * sat for v in toned]
    out[0] += green * look["greens"][1] * chroma * 0.5
    out[1] += blue * look["blues"][1] * chroma * 0.5
    ends = smooth(0.0, 0.12, ty) * (1 - smooth(0.88, 1.0, ty))
    z = clamp(ty)
    for tint, weight in ((look["shadows"], (1 - z) ** 2), (look["mids"], 4 * z * (1 - z)), (look["highs"], z * z)):
        lift = luma(tint)
        out = [v + (t - lift) * weight * ends for v, t in zip(out, tint)]
    keep = look["skin"] * skinness(c)
    return [clamp(o + (t - o) * keep) for o, t in zip(out, toned)]


def cube(name):
    n = SIZE - 1
    lines = [f'TITLE "Clipkit {name}"', "# Clipkit's own look, made by scripts/looks.py. Red changes fastest.", f"LUT_3D_SIZE {SIZE}"]
    for b in range(SIZE):
        for g in range(SIZE):
            for r in range(SIZE):
                lines.append(" ".join(f"{v:.5f}" for v in apply(LOOKS[name], (r / n, g / n, b / n))))
    return "\n".join(lines) + "\n"


def preview(name):
    """The look as the browser can draw it: how far each of red, green and blue moves at each lightness, and how much colour is kept."""
    look = LOOKS[name]
    if look.get("mono"):
        saturate = 0.0
    else:
        colours = [(0.7, 0.3, 0.3), (0.3, 0.6, 0.3), (0.3, 0.4, 0.7), (0.6, 0.6, 0.3), (0.3, 0.6, 0.6), (0.6, 0.3, 0.6), (0.75, 0.55, 0.45)]
        saturate = sum((max(out) - min(out)) / (max(c) - min(c)) for c in colours for out in [apply(look, c)]) / len(colours)
    tables = [[], [], []]
    for step in range(33):
        v = step / 32
        out = apply(look, (v, v, v))
        y = luma(out)
        for channel in range(3):
            # (The browser adds this first and changes the colour after, which changes the tint with it: undone here.)
            tables[channel].append(y - v + ((out[channel] - y) / saturate if saturate else 0.0))
    return tables, saturate


def preview_file():
    lines = [
        "// Made by scripts/looks.py: the export's lookup table looks (crates/engine/src/export/looks) as near as the preview's SVG filter draws them.",
        'import type { LookTable } from "./studioFrame";',
        "",
        "const none = Array.from({ length: 17 }, (_, i) => i / 16);",
        "",
        "export const LUT_LOOKS: Record<string, LookTable> = {",
    ]
    for name in LOOKS:
        tables, saturate = preview(name)
        balance = ", ".join("[" + ", ".join(f"{v:.4f}".replace("-0.0000", "0.0000") for v in table) + "]" for table in tables)
        lines.append(f"  {name}: {{ curve: none, saturate: {saturate:.3f}, cast: [0, 0, 0], contrast: 1, blends: true, balance: [{balance}] }},")
    lines.append("};")
    return "\n".join(lines) + "\n"


def skin_report():
    """What each look does to the skin colours, and the ones that go too far."""
    wrong, rows = [], []
    for name, look in LOOKS.items():
        lumas = []
        worst_turn, shares = 0.0, []
        for rgb in SKIN:
            c = [v / 255 for v in rgb]
            out = apply(look, c)
            lumas.append(luma(out))
            if look.get("mono"):
                continue
            h0, s0, _ = colorsys.rgb_to_hsv(*c)
            h1, s1, _ = colorsys.rgb_to_hsv(*out)
            worst_turn = max(worst_turn, abs((h1 - h0 + 0.5) % 1 - 0.5) * 360)
            shares.append(s1 / s0)
        low, high = (min(shares), max(shares)) if shares else (0, 0)
        rows.append(f"{name:12} turns skin at most {worst_turn:4.1f} deg, saturation x{low:.2f} to x{high:.2f}, luma {min(lumas):.2f} to {max(lumas):.2f}")
        if worst_turn > MOST_TURN or (shares and (low < SATURATION[0] or high > SATURATION[1])) or lumas != sorted(lumas, reverse=True):
            wrong.append(name)
        ramp = [luma(apply(look, (i / 64,) * 3)) for i in range(65)]
        if any(b < a - 1e-9 for a, b in zip(ramp, ramp[1:])):
            wrong.append(f"{name} (greys out of order)")
    return rows, wrong


#: What to look at in each look's clip.
CHECKS = {
    "warm_film": ("Warm film", "Do the faces look sunny and natural (not orange), and are the whites a soft cream?"),
    "teal_orange": ("Teal and orange", "Do the shadows and walls turn teal while the faces stay a believable warm skin?"),
    "clean": ("Clean bright", "Is it brighter and crisper than the original without the face or the window blowing out?"),
    "moody": ("Moody", "Is it darker and quieter but still easy to see the eyes and the face?"),
    "mono": ("Black and white", "Is there a full range from black to white, with the face clearly the lighter thing?"),
    "vintage": ("Vintage", "Does it read as an old print (faded blacks, yellowed light) without looking washed out or sick?"),
    "cinema": ("Cinematic vlog", "Next to your reference still: are the blacks, the amber light and the teal shadows the same feel?"),
}
SECONDS = 4


def review(video, out, starts, reference):
    out.mkdir(parents=True, exist_ok=True)
    cut = [arg for start in starts for arg in ("-ss", start, "-t", str(SECONDS), "-i", video)]
    joined = "".join(f"[{i}:v]scale=640:360,setsar=1,fps=30,format=yuv420p[v{i}];" for i in range(len(starts)))
    joined += "".join(f"[v{i}]" for i in range(len(starts))) + f"concat=n={len(starts)}:v=1:a=0[in]"
    encode = ["-an", "-c:v", "libx264", "-crf", "20", "-preset", "medium", "-pix_fmt", "yuv420p", "-color_primaries", "bt709",
              "-color_trc", "bt709", "-colorspace", "bt709", "-movflags", "+faststart", "-y"]
    cards = []
    for name, (title, check) in CHECKS.items():
        table = f"lut3d=file={name}.cube:interp=tetrahedral"
        draw = f"scale=in_color_matrix=bt709:in_range=tv,format=gbrp,{table},scale=out_color_matrix=bt709:out_range=tv,format=yuv420p"
        graph = f"{joined};[in]split[a][b];[b]{draw}[after];[a][after]hstack,pad=iw:ih:0:0[out]"
        # (Run among the tables, so that their names need no escaping in the filter.)
        subprocess.run(["ffmpeg", "-v", "error", *cut, "-filter_complex", graph, "-map", "[out]", *encode, str(out.resolve() / f"{name}.mp4")],
                       check=True, cwd=CUBES)
        extra = ""
        if name == "cinema" and reference:
            shutil.copyfile(reference, out / "reference.png")
            extra = '<figure><img src="reference.png" alt="Your reference vlog"><figcaption>Your reference vlog</figcaption></figure>'
        cards.append(f'''<section><h2>{html.escape(title)} <code>{name}</code></h2>
<video src="{name}.mp4" controls muted loop playsinline preload="metadata"></video>
<p class="sides"><span>Before</span><span>After</span></p>{extra}
<p><b>Check:</b> {html.escape(check)}</p></section>''')
    (out / "index.html").write_text(f'''<!DOCTYPE html>
<html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>Colour looks</title>
<style>body{{font:16px/1.5 system-ui,sans-serif;max-width:1000px;margin:0 auto;padding:24px;background:#111;color:#eee}}
video,img{{width:100%;border-radius:8px}}figure{{margin:12px 0;max-width:640px}}section{{margin:40px 0}}code{{color:#999;font-size:14px}}
.sides{{display:flex;margin:4px 0;color:#999}}.sides span{{flex:1;text-align:center}}</style>
<h1>Colour looks</h1>
<p>Each clip is the same footage, original on the left, the look at full strength on the right. In the app a slider takes it from 0 to 100.</p>
{"".join(cards)}
</html>
''')
    print(f"wrote {out / 'index.html'}")


def main():
    if "--review" in sys.argv:
        args = sys.argv[sys.argv.index("--review") + 1:]
        reference = None
        if "--reference" in args:
            reference = args[args.index("--reference") + 1]
            del args[args.index("--reference"):args.index("--reference") + 2]
        video, out, *starts = args
        return review(str(Path(video).resolve()), Path(out), starts, reference)
    rows, wrong = skin_report()
    print("\n".join(rows))
    if wrong:
        sys.exit(f"not skin safe: {', '.join(wrong)}")
    made = {CUBES / f"{name}.cube": cube(name) for name in LOOKS}
    made[PREVIEW] = preview_file()
    if "--check" in sys.argv:
        stale = [str(path.relative_to(ROOT)) for path, text in made.items() if not path.exists() or path.read_text() != text]
        if stale:
            sys.exit(f"run scripts/looks.py: {', '.join(stale)} is not what it makes")
        return
    CUBES.mkdir(parents=True, exist_ok=True)
    for path, text in made.items():
        path.write_text(text)
        print(f"wrote {path.relative_to(ROOT)} ({len(text) // 1024} KB)")


if __name__ == "__main__":
    main()
