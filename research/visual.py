"""Visual measurements for one reel: scene scores and cuts, frames at 4 fps, shot types (Apple Vision faces),
colour stats, layout (bars, blurred background, fixed background), zoom/shake motion, on-screen text (Apple Vision OCR)
and the caption style derived from it.   usage: visual.py <shortcode> [--keep-frames]"""
import os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import json, re, shutil, difflib, statistics as st
from collections import Counter
import numpy as np, cv2
from lib import *

SAMPLE_FPS = 4

def probe(path):
    r = run([FFPROBE, "-v", "error", "-show_entries", "stream=codec_type,width,height,r_frame_rate,duration:format=duration", "-of", "json", path])
    d = json.loads(r.stdout)
    v = next(s for s in d["streams"] if s["codec_type"] == "video")
    num, den = (v["r_frame_rate"].split("/") + ["1"])[:2]
    return dict(width=v["width"], height=v["height"], fps=float(num) / float(den or 1),
                duration=float(d["format"].get("duration") or v.get("duration") or 0),
                has_audio=any(s["codec_type"] == "audio" for s in d["streams"]))

def scene_scores(path, crop=None):
    c = f"crop=iw*{crop[2]:.3f}:ih*{crop[3]:.3f}:iw*{crop[0]:.3f}:ih*{crop[1]:.3f}," if crop else ""
    r = run([FFMPEG, "-v", "error", "-i", path, "-an", "-vf", "setparams=color_primaries=bt709," + c + "scale=320:-2,select='gte(scene,0)',metadata=print:file=-", "-f", "null", "-"])
    ts, sc, t = [], [], None
    for line in r.stdout.splitlines():
        m = re.search(r"pts_time:([\d.]+)", line)
        if m: t = float(m.group(1))
        m = re.search(r"scene_score=([\d.]+)", line)
        if m and t is not None: ts.append(t); sc.append(float(m.group(1)))
    return np.array(ts), np.array(sc)

def find_cuts(ts, sc):
    """Hard cuts = scene-score peaks well above their surroundings (dark footage scores low, so the test is relative)."""
    cuts = []
    n = len(sc)
    for i in range(1, n):
        s = sc[i]
        if s < 0.12: continue
        lo, hi = max(1, i - 15), min(n, i + 16)
        around = np.concatenate([sc[lo:i], sc[i + 1:hi]])
        med = float(np.median(around)) if len(around) else 0
        mad = float(np.median(np.abs(around - med))) * 1.4826 if len(around) else 0
        if s >= 0.5 or (s > med + 5 * max(mad, 0.01) and s >= 2.5 * med + 0.05 and s >= 0.15) or (s >= 0.28 and s >= 3 * med + 0.1):
            cuts.append((float(ts[i]), float(s)))
    merged = []
    for t, s in cuts:                       # a flash or double frame is one cut
        if merged and t - merged[-1][0] < 0.2:
            if s > merged[-1][1]: merged[-1] = (t, s)
        else: merged.append((t, s))
    return [m for m in merged if m[0] >= 0.4]     # the first frames are a start-up, not a cut

def find_fades(times, luma):
    """Soft transitions the scene score misses: a quick fall to (or rise from) black between two 4 fps samples."""
    out = []
    for i in range(1, len(luma)):
        a, b = luma[i - 1], luma[i]
        if a > 0.06 and b < 0.35 * a and a - b > 0.05: out.append((times[i], "to_dark"))
        elif b > 0.06 and a < 0.35 * b and b - a > 0.05 and times[i] > 0.6: out.append((times[i], "from_dark"))
    return out

def intro_reveal(imgs):
    """Does the picture start as a small window that grows to full frame (scale-up reveal)? Share of the frame that is not black, first vs ~1 s in."""
    def area(im):
        g = cv2.cvtColor(cv2.resize(im, (96, 96)), cv2.COLOR_BGR2GRAY)
        ys, xs = np.where(g > 18)
        return 0.0 if len(xs) < 20 else float((xs.max() - xs.min() + 1) * (ys.max() - ys.min() + 1)) / (96 * 96)
    if len(imgs) < 5: return 0.0, 0.0
    return area(imgs[0]), area(imgs[min(4, len(imgs) - 1)])

def extract_frames(path, outdir):
    shutil.rmtree(outdir, ignore_errors=True); outdir.mkdir(parents=True)
    run([FFMPEG, "-v", "error", "-y", "-i", path, "-an", "-vf", f"setparams=color_primaries=bt709,fps={SAMPLE_FPS},scale=720:-2", "-q:v", "3", str(outdir / "f%04d.jpg")])
    return sorted(outdir.glob("f*.jpg"))

def vscan(files):
    r = subprocess.run([str(BIN / "vscan")], input="\n".join(map(str, files)), capture_output=True, text=True)
    return [json.loads(l) for l in r.stdout.splitlines() if l.strip()]

# ---------- colour and layout ----------
def colour_name(bgr):
    b, g, r = [float(x) for x in bgr]
    h, s, v = cv2.cvtColor(np.uint8([[[b, g, r]]]), cv2.COLOR_BGR2HSV)[0, 0]
    h, s, v = h * 2.0, s / 255.0, v / 255.0
    if v < 0.22: return "black"
    if s < 0.18: return "white" if v > 0.75 else "grey"
    if h < 15 or h >= 345: return "red"
    if h < 40: return "orange"
    if h < 70: return "yellow"
    if h < 160: return "green"
    if h < 200: return "teal"
    if h < 260: return "blue"
    if h < 310: return "purple"
    return "pink"

def frame_stats(img):
    small = cv2.resize(img, (180, int(180 * img.shape[0] / img.shape[1])))
    gray = cv2.cvtColor(small, cv2.COLOR_BGR2GRAY).astype(np.float32) / 255
    hsv = cv2.cvtColor(small, cv2.COLOR_BGR2HSV)
    hue, sat, val = hsv[..., 0] * 2.0, hsv[..., 1] / 255.0, hsv[..., 2] / 255.0
    lit = gray > 0.1
    b, g, r = [small[..., i].astype(np.float32) / 255 for i in range(3)]
    warm = float((r[lit] - b[lit]).mean()) if lit.any() else 0.0
    shadow = (gray < 0.45) & (sat > 0.15); hi = (gray > 0.4) & (sat > 0.15)
    teal = float(((hue > 150) & (hue < 210))[shadow].mean()) if shadow.any() else 0.0
    orange = float(((hue > 5) & (hue < 50))[hi].mean()) if hi.any() else 0.0
    rows = gray.mean(axis=1); rstd = gray.std(axis=1)
    def bar(seq, sd):
        k = 0
        for m, s in zip(seq, sd):
            if m < 0.06 and s < 0.03: k += 1
            else: break
        return k / len(seq)
    cols = gray.mean(axis=0); cstd = gray.std(axis=0)
    h = gray.shape[0]
    lap = cv2.Laplacian(gray, cv2.CV_32F)
    top, mid, bot = lap[: int(h * .22)].var(), lap[int(h * .3): int(h * .7)].var(), lap[int(h * .78):].var()
    band_lum = (gray[: int(h * .22)].mean() + gray[int(h * .78):].mean()) / 2
    band_ratio = float(max(top, bot) / mid) if mid > 1e-5 else 1.0
    blurred_bg = bool(mid > 1e-5 and band_ratio < 0.3 and band_lum > 0.08 and bar(rows, rstd) < 0.05)
    return dict(luma=float(gray.mean()), p5=float(np.percentile(gray, 5)), p95=float(np.percentile(gray, 95)),
                sat=float(sat.mean()), warm=warm, teal_shadow=teal, orange_hi=orange,
                bar_top=bar(rows, rstd), bar_bottom=bar(rows[::-1], rstd[::-1]),
                bar_left=bar(cols, cstd), bar_right=bar(cols[::-1], cstd[::-1]), blurred_bg=blurred_bg,
                dark_frac=float((gray < 0.08).mean()), band_ratio=band_ratio, band_lum=float(band_lum))

# ---------- motion ----------
def motion(path, cut_times, fps_m=12):
    """Global zoom (scale) and shake per consecutive frame pair, within shots, from sparse optical flow."""
    W = 256
    pr = probe(path); H = int(round(W * pr["height"] / pr["width"] / 2) * 2)
    p = subprocess.Popen([FFMPEG, "-v", "error", "-i", path, "-an", "-vf", f"setparams=color_primaries=bt709,fps={fps_m},scale={W}:{H},format=gray", "-f", "rawvideo", "-"], stdout=subprocess.PIPE)
    prev, out, i = None, [], 0
    while True:
        buf = p.stdout.read(W * H)
        if len(buf) < W * H: break
        cur = np.frombuffer(buf, np.uint8).reshape(H, W)
        t = i / fps_m
        if prev is not None:
            crossing = any(t - 1.0 / fps_m < c <= t + 1e-6 for c in cut_times)
            s, tx, ty = 1.0, 0.0, 0.0
            ok = False
            if not crossing:
                pts = cv2.goodFeaturesToTrack(prev, 150, 0.01, 7)
                if pts is not None and len(pts) >= 12:
                    nxt, status, _ = cv2.calcOpticalFlowPyrLK(prev, cur, pts, None)
                    good = status.ravel() == 1
                    if good.sum() >= 12:
                        M, inl = cv2.estimateAffinePartial2D(pts[good], nxt[good], method=cv2.RANSAC, ransacReprojThreshold=1.5)
                        if M is not None and inl is not None and inl.sum() >= 8:
                            s = float(np.hypot(M[0, 0], M[1, 0])); tx, ty = float(M[0, 2]) / W, float(M[1, 2]) / W; ok = True
            out.append((t, s, tx, ty, ok, crossing))
        prev = cur; i += 1
    p.wait()
    return out

def shot_motion(mo, start, end):
    seg = [m for m in mo if start <= m[0] < end and m[4]]
    if len(seg) < 3: return dict(zoom=1.0, zoom_dir=0, punch=0, shake=0.0)
    ls = np.log([m[1] for m in seg]); cum = float(np.exp(ls.sum()))
    # a punch-in: one 1/12 s step scales by 3% or more (and the next steps do not undo it)
    punch = int(sum(1 for x in ls if abs(x) > 0.03))
    tx = np.array([m[2] for m in seg]); ty = np.array([m[3] for m in seg])
    k = 5
    def hp(a): return a - np.convolve(a, np.ones(k) / k, mode="same")
    shake = float(np.sqrt((hp(tx) ** 2 + hp(ty) ** 2).mean())) * 100 if len(seg) > k else 0.0
    return dict(zoom=cum, zoom_dir=1 if cum > 1.04 else (-1 if cum < 0.96 else 0), punch=punch, shake=shake)

# ---------- text ----------
def norm(s): return re.sub(r"[^\w]+", "", s.lower())
def script_of(s): return "hi" if re.search(r"[ऀ-ॿ]", s) else "latin"

def build_tracks(frames_ocr, times):
    """Link OCR lines across frames into on-screen text events (same text, same place)."""
    tracks, active = [], []
    for fi, (fr, t) in enumerate(zip(frames_ocr, times)):
        used = set(); nxt = []
        for line in fr.get("text", []):
            if line["c"] < 0.3 or not norm(line["t"]): continue
            bx = line["b"]; cx, cy = bx[0] + bx[2] / 2, bx[1] + bx[3] / 2
            best, bs = None, 0.0
            for a in active:
                if id(a) in used: continue
                sim = difflib.SequenceMatcher(None, norm(a["last"]), norm(line["t"])).ratio()
                d = abs(a["cx"] - cx) + abs(a["cy"] - cy)
                if sim > 0.55 and d < 0.25 and sim > bs: best, bs = a, sim
            if best is None:
                best = dict(t0=t, frames=[], texts=[], boxes=[], words=[], conf=[], wc=[]); tracks.append(best)
            used.add(id(best))
            best.update(last=line["t"], cx=cx, cy=cy, t1=t, fi_last=fi)
            best["frames"].append(fi); best["texts"].append(line["t"]); best["boxes"].append(bx); best["words"].append(line["w"]); best["conf"].append(line["c"]); best["wc"].append(len(line["t"].split()))
            nxt.append(best)
        active = [a for a in active if id(a) not in used and fi - a["fi_last"] <= 1] + nxt
    out = []
    for tr in tracks:
        if len(tr["frames"]) == 1 and max(tr["conf"]) < 0.5: continue
        text = Counter(tr["texts"]).most_common(1)[0][0]
        bx = np.median(np.array(tr["boxes"]), axis=0).tolist()
        mid = tr["frames"][len(tr["frames"]) // 2]
        out.append(dict(start=tr["t0"], end=tr["t1"] + 1.0 / SAMPLE_FPS, text=text, box=bx, frames=tr["frames"], mid=mid,
                        words=tr["words"][len(tr["frames"]) // 2], conf=float(np.mean(tr["conf"])), wc=tr["wc"], hts=[b[3] for b in tr["boxes"]]))
    return out

EMOJI = re.compile("[\U0001F300-\U0001FAFF\u2600-\u27BF\u2B50\u2B55\u2764]")

def animation_kind(ev):
    """How one caption event behaves on screen, from its frames (4 per second): builds up word by word, pops (size changes as it lands), single words, or a whole phrase."""
    wc, hts = ev["wc"], ev["hts"]
    dur = ev["end"] - ev["start"]
    if len(wc) >= 3 and wc[-1] - wc[0] >= 2 and all(b >= a for a, b in zip(wc, wc[1:])): return "build_up"
    if len(hts) >= 3 and abs(hts[0] / (np.median(hts[1:]) + 1e-9) - 1) > 0.25: return "pop"
    if np.median(wc) <= 2 and dur < 1.0: return "word"
    return "phrase"

def word_colours(img, words, W, H):
    """Fill colour of each word (the pixel cluster that is not the background around it) and the background colour."""
    out = []
    for w in words:
        x, y, bw, bh = w["b"]
        x0, y0, x1, y1 = int(max(0, x * W)), int(max(0, y * H)), int(min(W, (x + bw) * W)), int(min(H, (y + bh) * H))
        if x1 - x0 < 3 or y1 - y0 < 3: continue
        crop = img[y0:y1, x0:x1].reshape(-1, 3).astype(np.float32)
        if len(crop) > 3000: crop = crop[np.random.RandomState(0).choice(len(crop), 3000, replace=False)]
        if len(crop) < 8: continue
        _, lab, cen = cv2.kmeans(crop, 2, None, (cv2.TERM_CRITERIA_EPS + cv2.TERM_CRITERIA_MAX_ITER, 10, 1.0), 2, cv2.KMEANS_PP_CENTERS)
        # background = the cluster most present in the outer ring of the crop
        crop_img = img[y0:y1, x0:x1].astype(np.float32)
        ring = np.concatenate([crop_img[0].reshape(-1, 3), crop_img[-1].reshape(-1, 3)])
        d = [np.linalg.norm(ring - c, axis=1).mean() for c in cen]
        bgi = int(np.argmin(d))
        out.append((colour_name(cen[1 - bgi]), colour_name(cen[bgi]), float(np.linalg.norm(cen[0] - cen[1]))))
    return out

def style_event(ev, img, faces, W, H):
    b = ev["box"]; cx, cy = b[0] + b[2] / 2, b[1] + b[3] / 2
    letters = [c for c in ev["text"] if c.isalpha()]
    caps = (sum(c.isupper() for c in letters) / len(letters)) if letters else 0.0
    cols = word_colours(img, ev["words"], W, H) if img is not None else []
    contrast = [c for c in cols if c[2] > 60]
    fill = Counter(c[0] for c in contrast).most_common()
    bg = Counter(c[1] for c in contrast).most_common(1)
    rel = "none"
    if faces:
        f = max(faces, key=lambda f: f["b"][2] * f["b"][3])["b"]
        ox = max(0, min(b[0] + b[2], f[0] + f[2]) - max(b[0], f[0])); oy = max(0, min(b[1] + b[3], f[1] + f[3]) - max(b[1], f[1]))
        if ox * oy > 0.3 * b[2] * b[3]: rel = "over_face"
        elif f[1] - 0.05 < cy < f[1] + f[3] + 0.05 and (b[0] + b[2] < f[0] + 0.02 or b[0] > f[0] + f[2] - 0.02): rel = "beside_face"
        elif cy < f[1]: rel = "above_face"
        else: rel = "below_face"
    short = min(W, H)
    return dict(x=b[0], y=b[1], w=b[2], h=b[3], height_frac=b[3], height_short=b[3] * H / short,
                pos="top" if cy < 0.33 else ("middle" if cy < 0.67 else "bottom"), caps=caps, rel_face=rel,
                color=fill[0][0] if fill else None, colors=[c for c, _ in fill], bg_color=bg[0][0] if bg else None,
                words=len(ev["text"].split()), lang=script_of(ev["text"]))

def analyze(code, keep_frames=False):
    db = connect()
    row = db.execute("SELECT * FROM reels WHERE shortcode=?", (code,)).fetchone()
    path = str(reel_path(row["page"], code)); out = adir(code)
    pr = probe(path); dur = pr["duration"]
    ts, sc = scene_scores(path)
    cuts = find_cuts(ts, sc)
    cut_times = [c[0] for c in cuts]
    frames = extract_frames(path, out / "frames")
    times = [i / SAMPLE_FPS for i in range(len(frames))]
    ocr = vscan(frames)
    json.dump(ocr, open(out / "ocr.json", "w"))
    imgs = [cv2.imread(str(f)) for f in frames]
    H, W = imgs[0].shape[:2]
    stats = [frame_stats(i) for i in imgs]
    mo = motion(path, cut_times)

    # fixed (never-changing) area: low temporal std at thumbnail size, over the whole reel
    thumbs = np.stack([cv2.resize(cv2.cvtColor(i, cv2.COLOR_BGR2GRAY), (48, 48)).astype(np.float32) for i in imgs]) if len(imgs) > 3 else None
    static_frac = float((thumbs.std(axis=0) < 5).mean()) if thumbs is not None else 0.0
    static_nonblack = float(((thumbs.std(axis=0) < 5) & (thumbs.mean(axis=0) > 25)).mean()) if thumbs is not None else 0.0
    # Template-style reels play the video inside a window over a fixed background: look for cuts in that window only
    window = None
    if thumbs is not None and static_frac > 0.3:
        dyn = thumbs.std(axis=0) >= 5
        cf, rf = dyn.mean(axis=0), dyn.mean(axis=1)
        if dyn.sum() > 20:
            xs, ys = np.where(cf > 0.4 * cf.max())[0], np.where(rf > 0.4 * rf.max())[0]
            x0, x1, y0, y1 = xs.min() / 48, (xs.max() + 1) / 48, ys.min() / 48, (ys.max() + 1) / 48
            if (x1 - x0) * (y1 - y0) < 0.6 and x1 - x0 > 0.2 and y1 - y0 > 0.1:
                window = (x0, y0, x1 - x0, y1 - y0)
                ts2, sc2 = scene_scores(path, window)
                if len(sc2) > 2:
                    cuts = [c for c in find_cuts(ts2, sc2) if c[1] >= (0.3 if static_nonblack > 0.15 else 0.0)]; cut_times = [c[0] for c in cuts]; ts, sc = ts2, sc2

    fades = [f for f in find_fades(times, [x["luma"] for x in stats]) if all(abs(f[0] - c) > 0.4 for c in cut_times)]
    reveal0, reveal1 = intro_reveal(imgs)
    # a video framed inside a taller canvas (black bars, or a blurred/zoomed copy above and below): persistent strong horizontal edges
    prof = np.zeros(int(round(180 * H / W)) - 1)
    for im in imgs:
        g = cv2.cvtColor(cv2.resize(im, (180, len(prof) + 1)), cv2.COLOR_BGR2GRAY).astype(np.float32)
        prof += np.abs(np.diff(g, axis=0)).mean(axis=1)
    prof /= max(1, len(imgs)); base = float(np.median(prof)) + 1.0
    n = len(prof); top_e = [i for i in range(int(n * .08), int(n * .45)) if prof[i] > 4 * base and prof[i] >= prof[max(0, i - 2):i + 3].max()]
    bot_e = [i for i in range(int(n * .55), int(n * .92)) if prof[i] > 4 * base and prof[i] >= prof[max(0, i - 2):i + 3].max()]
    framed = (top_e[-1] / n, bot_e[0] / n) if H > W and top_e and bot_e else None
    framed_band_lum = float(np.mean([np.mean([cv2.cvtColor(im, cv2.COLOR_BGR2GRAY)[:int(framed[0] * H)].mean(), cv2.cvtColor(im, cv2.COLOR_BGR2GRAY)[int(framed[1] * H):].mean()]) for im in imgs[::8]]) / 255) if framed else 0.0
    # shots (a fall to black also starts a new shot)
    edges = [0.0] + sorted(cut_times + [t for t, _ in fades]) + [dur]
    shots = []
    for k in range(len(edges) - 1):
        a, b = edges[k], edges[k + 1]
        if b - a < 0.05: continue
        idx = [i for i, t in enumerate(times) if a <= t < b] or [min(range(len(times)), key=lambda i: abs(times[i] - (a + b) / 2))]
        face_h = [max([f["b"][3] for f in ocr[i].get("faces", [])] or [0]) for i in idx]
        face_a = [max([f["b"][2] * f["b"][3] for f in ocr[i].get("faces", [])] or [0]) for i in idx]
        nfaces = [len(ocr[i].get("faces", [])) for i in idx]
        luma = float(np.mean([stats[i]["luma"] for i in idx])); sat = float(np.mean([stats[i]["sat"] for i in idx]))
        ntext = float(np.mean([len(ocr[i].get("text", [])) for i in idx]))
        fh = float(np.median(face_h))
        if np.mean([stats[i]["p95"] for i in idx]) < 0.06: typ = "black"
        elif luma < 0.2 and fh < 0.08 and ntext > 0 and np.mean([stats[i]["dark_frac"] for i in idx]) > 0.6: typ = "card"   # text/logo on black
        elif fh >= 0.10: typ = "talking_head"
        elif fh > 0: typ = "face_small"
        else: typ = "broll"
        m = shot_motion(mo, a, b)
        shots.append(dict(idx=len(shots), start=a, end=b, length=b - a, shot_type=typ, face_frac=float(np.median(face_a)), face_h=fh,
                          face_count=int(np.median(nfaces)), sat=sat, luma=luma, warm=float(np.mean([stats[i]["warm"] for i in idx])),
                          zoom=m["zoom"], zoom_dir=m["zoom_dir"], punch=m["punch"], shake=m["shake"], on_beat=None))
    lens = [s["length"] for s in shots]

    # text events
    # scene text (sponsor boards, signs, shirts) is many lines at once; keep only the biggest two lines of such a frame
    clutter = [len(f.get("text", [])) > 4 for f in ocr]
    ocr_clean = []
    for f in ocr:
        lines = f.get("text", [])
        if len(lines) > 4: lines = sorted(lines, key=lambda l: l["b"][3] * l["c"], reverse=True)[:2]
        ocr_clean.append(dict(f, text=lines))
    tracks = build_tracks(ocr_clean, times)
    events = []
    for ev in tracks:
        faces = ocr[ev["mid"]].get("faces", [])
        stl = style_event(ev, imgs[ev["mid"]], faces, W, H)
        events.append(dict(start=ev["start"], end=ev["end"], text=ev["text"], conf=ev["conf"], anim=animation_kind(ev), emoji=bool(EMOJI.search(ev["text"])), **stl))
    # a fixed title bar: the same text in about the same place for most of the reel
    title = [e for e in events if e["end"] - e["start"] >= 0.6 * dur and dur > 3]
    body = [e for e in events if e not in title]

    # per-frame words on screen (the caption "wps")
    wps = []
    for i, fr in enumerate(ocr):
        t = times[i]
        ws = sum(len(e["text"].split()) for e in body if e["start"] <= t < e["end"])
        if ws: wps.append(ws)
    ev_dur = [e["end"] - e["start"] for e in body]
    nonblack = [s for s in stats if s["luma"] > 0.04]
    last = shots[-1] if shots else None

    def share(key, pred):
        return float(np.mean([pred(e[key]) for e in body])) if body else None
    def tsum(kind): return float(sum(s["length"] for s in shots if s["shot_type"] == kind)) / dur if dur else 0

    summ = dict(
        width=pr["width"], height=pr["height"], aspect=round(pr["width"] / pr["height"], 3), fps=pr["fps"], duration=dur, has_audio=int(pr["has_audio"]),
        framed_top=framed[0] if framed else None, framed_bottom=framed[1] if framed else None, framed_band_luma=float(np.mean([np.mean([cv2.cvtColor(im, cv2.COLOR_BGR2GRAY)[:int(framed[0] * H)].mean(), cv2.cvtColor(im, cv2.COLOR_BGR2GRAY)[int(framed[1] * H):].mean()]) for im in imgs[::8]]) / 255) if framed else None, window_box=[round(float(v), 3) for v in window] if window else None, n_cuts=len(cuts), n_fades=len(fades), intro_area0=reveal0, intro_area1=reveal1, intro_reveal=int(reveal0 < 0.5 and reveal1 > reveal0 + 0.25), cuts_per_s=len(cuts) / dur if dur else 0, n_shots=len(shots), avg_shot_s=float(np.mean(lens)) if lens else dur,
        median_shot_s=float(np.median(lens)) if lens else dur, min_shot_s=min(lens) if lens else dur, max_shot_s=max(lens) if lens else dur,
        first_cut_s=cut_times[0] if cut_times else None, cuts_first3s=sum(1 for c in cut_times if c < 3), cuts_last3s=sum(1 for c in cut_times if c > dur - 3),
        shot_len_cv=float(np.std(lens) / np.mean(lens)) if lens and np.mean(lens) else 0,
        frac_talking_head=tsum("talking_head"), frac_face_small=tsum("face_small"), frac_broll=tsum("broll"), frac_card=tsum("card"), frac_black=tsum("black"),
        n_zoom_shots=sum(1 for s in shots if s["zoom_dir"] == 1), n_zoom_out_shots=sum(1 for s in shots if s["zoom_dir"] == -1), n_punch=sum(s["punch"] for s in shots),
        punch_per_s=sum(s["punch"] for s in shots) / dur if dur else 0, max_zoom=max([s["zoom"] for s in shots] or [1]), shake_rms=float(np.mean([s["shake"] for s in shots])) if shots else 0,
        luma_mean=float(np.mean([s["luma"] for s in stats])), sat_mean=float(np.mean([s["sat"] for s in stats])),
        frac_desaturated=float(np.mean([s["sat"] < 0.1 for s in nonblack])) if nonblack else 0,
        frac_dark=float(np.mean([s["luma"] < 0.2 for s in stats])), crushed_blacks=float(np.mean([s["p5"] < 0.03 for s in nonblack])) if nonblack else 0,
        warm_mean=float(np.mean([s["warm"] for s in nonblack])) if nonblack else 0, teal_shadow=float(np.mean([s["teal_shadow"] for s in nonblack])) if nonblack else 0,
        orange_hi=float(np.mean([s["orange_hi"] for s in nonblack])) if nonblack else 0,
        letterbox=float(np.median([s["bar_top"] + s["bar_bottom"] for s in stats])), pillarbox=float(np.median([s["bar_left"] + s["bar_right"] for s in stats])),
        blurred_bg=float(np.mean([s["blurred_bg"] for s in stats])) if framed else 0.0,   # a blur layout needs the clip framed inside a taller canvas; a foreground overlay is not one
        stacked_layout=int(bool(framed) and framed_band_lum > 0.06), stack_bg_blurred=int(bool(framed) and framed_band_lum > 0.06 and float(np.median([s["band_ratio"] for s in stats])) < 0.5), static_area=static_frac, static_area_nonblack=static_nonblack,
        scene_text_frames=float(np.mean(clutter)) if clutter else 0, emoji_ocr_events=sum(1 for e in body if e["emoji"]),
        caption_anim=Counter(e["anim"] for e in body).most_common(1)[0][0] if body else None,
        caption_anim_word=share("anim", lambda v: v == "word"), caption_anim_phrase=share("anim", lambda v: v == "phrase"),
        caption_anim_build=share("anim", lambda v: v == "build_up"), caption_anim_pop=share("anim", lambda v: v == "pop"),
        band_ratio=float(np.median([s["band_ratio"] for s in stats])),
        text_frames=float(np.mean([bool(f.get("text")) for f in ocr])), n_text_events=len(body), text_events_per_s=len(body) / dur if dur else 0,
        caption_words_per_screen=float(np.median(wps)) if wps else 0, caption_event_s=float(np.median(ev_dur)) if ev_dur else 0,
        caption_pos_top=share("pos", lambda v: v == "top"), caption_pos_middle=share("pos", lambda v: v == "middle"), caption_pos_bottom=share("pos", lambda v: v == "bottom"),
        caption_caps=float(np.mean([e["caps"] for e in body])) if body else None, caption_height=float(np.median([e["height_short"] for e in body])) if body else None,
        caption_color=Counter(c for e in body for c in e["colors"][:1]).most_common(1)[0][0] if any(e["colors"] for e in body) else None,
        caption_accent_colors=[c for c, n in Counter(c for e in body for c in e["colors"][1:]).most_common(3)],
        caption_bg_color=Counter(e["bg_color"] for e in body if e["bg_color"]).most_common(1)[0][0] if any(e["bg_color"] for e in body) else None,
        caption_rel_face=Counter(e["rel_face"] for e in body).most_common(1)[0][0] if body else None,
        caption_lang=Counter(e["lang"] for e in body).most_common(1)[0][0] if body else None,
        title_bar_text=title[0]["text"] if title else None, title_bar_pos=title[0]["pos"] if title else None,
        end_shot_type=last["shot_type"] if last else None, end_shot_len=last["length"] if last else None,
        end_luma=stats[-1]["luma"] if stats else None, end_dark=int(bool(stats) and np.mean([s["luma"] for s in stats[-3:]]) < 0.06),
        end_text=" ".join(e["text"] for e in events if e["end"] > dur - 1.5)[:200],
        start_luma=stats[0]["luma"] if stats else None, start_black=int(bool(stats) and stats[0]["luma"] < 0.04),
        hook_onscreen=" | ".join(e["text"] for e in events if e["start"] < 3 and e["end"] - e["start"] >= 0.5)[:300],
    )
    json.dump(dict(summary=summ, shots=shots, cuts=cuts, fades=fades, events=events, title=[t["text"] for t in title], per_frame=stats, motion_steps=len(mo)), open(out / "visual.json", "w"), default=float)
    json.dump(dict(cuts=cut_times, fades=fades, scores=[round(float(x), 3) for x in sc.tolist()], times=[round(float(x), 3) for x in ts.tolist()]), open(out / "cuts.json", "w"))
    update(db, code, **{k: v for k, v in summ.items() if v is not None})
    replace_rows(db, "cuts", code, [dict(idx=s["idx"], start=s["start"], end=s["end"], length=s["length"], shot_type=s["shot_type"], face_frac=s["face_frac"],
                                           face_count=s["face_count"], sat=s["sat"], luma=s["luma"], warm=s["warm"], on_beat=None, zoom=s["zoom"], shake=s["shake"]) for s in shots])
    replace_rows(db, "captions", code, [dict(start=e["start"], end=e["end"], text=e["text"], lang=e["lang"], x=e["x"], y=e["y"], w=e["w"], h=e["h"], height_frac=e["height_frac"],
                                              caps=int(e["caps"] > 0.8), color=e["color"], words=e["words"]) for e in events])
    if not keep_frames: shutil.rmtree(out / "frames", ignore_errors=True)
    return summ

if __name__ == "__main__":
    code = sys.argv[1]
    s = analyze(code, "--keep-frames" in sys.argv)
    print(json.dumps({k: (round(v, 3) if isinstance(v, float) else v) for k, v in s.items()}, indent=0)[:3000])
