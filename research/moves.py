"""Edit moves of one reel, measured frame by frame at 30 fps: how the reel opens (the first 1.6 s), every transition between shots,
how it ends (the last 1.8 s and the logo card), and how caption lines enter and leave. Results go to the database (reels columns and
the moves table) and to analysis/<code>/moves.json.   usage: moves.py <shortcode> ...   (research venv)"""
import os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import json, random
from collections import Counter
import numpy as np, cv2
from lib import *

FPS = 30
W = 240

# ------------------------------------------------------------ frame stream with windows
def stream(path, dur, windows):
    """windows: {name: (a, b)} frame index ranges; returns {name: [(index, bgr)]}. The last window may be given as ('end', n) and is cut to what exists."""
    p = subprocess.Popen([FFMPEG, "-v", "error", "-i", path, "-an", "-vf", f"setparams=color_primaries=bt709,fps={FPS},scale={W}:-2", "-pix_fmt", "bgr24", "-f", "rawvideo", "-"], stdout=subprocess.PIPE)
    info = probe_size(path)
    H = int(round(W * info[1] / info[0] / 2) * 2); fs = W * H * 3
    out = {k: [] for k in windows}
    i = 0
    while True:
        buf = p.stdout.read(fs)
        if len(buf) < fs: break
        img = np.frombuffer(buf, np.uint8).reshape(H, W, 3)
        for k, (a, b) in windows.items():
            if a <= i < b: out[k].append((i, img.copy()))
        i += 1
    p.wait()
    return out, i

def probe_size(path):
    r = run([FFPROBE, "-v", "error", "-select_streams", "v", "-show_entries", "stream=width,height:stream_side_data=rotation", "-of", "json", path])
    s = json.loads(r.stdout)["streams"][0]
    return s["width"], s["height"]

def luma(img): return float(cv2.cvtColor(img, cv2.COLOR_BGR2GRAY).mean()) / 255
def sharp(img):
    g = cv2.cvtColor(img, cv2.COLOR_BGR2GRAY).astype(np.float32)
    return float(cv2.Laplacian(g, cv2.CV_32F).var())

def bbox(img, thr=16):
    g = cv2.cvtColor(img, cv2.COLOR_BGR2GRAY)
    m = g > thr
    if m.mean() < 0.002: return (0.5, 0.5, 0.0, 0.0)
    cols = np.where(m.mean(axis=0) > 0.02)[0]; rows = np.where(m.mean(axis=1) > 0.02)[0]
    if len(cols) == 0 or len(rows) == 0: return (0.5, 0.5, 0.0, 0.0)
    h, w = g.shape
    x0, x1, y0, y1 = cols[0] / w, (cols[-1] + 1) / w, rows[0] / h, (rows[-1] + 1) / h
    return ((x0 + x1) / 2, (y0 + y1) / 2, x1 - x0, y1 - y0)

def ease_of(p):
    """p: progress samples at 25%, 50%, 75% of the move (0 to 1)."""
    a, b, c = p
    if max(a, b, c) > 1.06: return "overshoot"
    if b > 0.68 and a > 0.35: return "ease_out"
    if b < 0.32 and c < 0.65: return "ease_in"
    if a < 0.2 and c > 0.8: return "ease_in_out"
    return "linear"

def progress_curve(vals, start, end):
    """normalised progress of a series from its start value to its end value; returns (frames to reach 95%, ease label)."""
    v = np.asarray(vals, float); span = end - start
    if abs(span) < 1e-6: return 0, "linear"
    p = (v - start) / span
    idx = np.where(p >= 0.95)[0]; n = int(idx[0]) + 1 if len(idx) else len(p)
    n = max(n, 1)
    q = [float(p[min(len(p) - 1, int(round(f * (n - 1))))]) for f in (0.25, 0.5, 0.75)] if n > 3 else [0.25, 0.5, 0.75]
    return n, ease_of(q)

def global_scale(frames):
    """cumulative scale change of the picture across frames (optical flow, partial affine)."""
    s = 1.0; prev = None
    for _, f in frames:
        g = cv2.cvtColor(f, cv2.COLOR_BGR2GRAY)
        if prev is not None and float(np.abs(g.astype(np.float32) - prev.astype(np.float32)).mean()) < 22:
            pts = cv2.goodFeaturesToTrack(prev, 120, 0.01, 6)
            if pts is not None and len(pts) >= 10:
                nxt, st, _ = cv2.calcOpticalFlowPyrLK(prev, g, pts, None); ok = st.ravel() == 1
                if ok.sum() >= 10:
                    M, inl = cv2.estimateAffinePartial2D(pts[ok], nxt[ok], method=cv2.RANSAC, ransacReprojThreshold=1.5)
                    if M is not None: s *= float(np.hypot(M[0, 0], M[1, 0]))
        prev = g
    return s

# ------------------------------------------------------------ opening
def opening(frames):
    """Classify how the picture arrives in the first ~2.5 s (the first non-empty frame is the start state)."""
    if len(frames) < 12: return dict(type="unknown")
    n = len(frames)
    fin = cv2.cvtColor(frames[-1][1], cv2.COLOR_BGR2GRAY)
    thr = int(np.clip(0.3 * np.percentile(fin, 98), 4, 16))
    bb = np.array([bbox(f, thr) for _, f in frames]); L = np.array([luma(f) for _, f in frames]); S = np.array([sharp(f) for _, f in frames])
    nonempty = np.where(bb[:, 2] * bb[:, 3] > 0.002)[0]
    lead = int(nonempty[0]) if len(nonempty) else n
    if lead >= n - 6: return dict(type="unknown")
    bb, L, S = bb[lead:], L[lead:], S[lead:]; n = len(bb)
    end = slice(n - 4, n)
    cxF, cyF, wF, hF = bb[end].mean(axis=0); LF = L[end].mean(); SF = S[end].mean()
    cx0, cy0, w0, h0 = bb[:2].mean(axis=0); L0 = L[:2].mean(); S0 = S[:2].mean()
    res = dict(type="hard_start", ms=0, ease=None, origin=None, lead_ms=int(lead * 1000 / FPS), w0=float(w0 / (wF + 1e-9)), h0=float(h0 / (hF + 1e-9)), L0=float(L0), LF=float(LF))
    if LF < 0.012 or wF < 0.2:
        res["type"] = "unknown"; return res
    frames = frames[lead:]
    t95 = lambda series, a, b: progress_curve(series, a, b)
    rw, rh = w0 / (wF + 1e-9), h0 / (hF + 1e-9)
    if (rw < 0.8 or rh < 0.8) and max(rw, rh) < 1.0 + 0.05:
        # the picture rectangle grows; its shape tells the move: much taller growth than wide = opens from a band
        ar = rh / (rw + 1e-9)
        if ar < 0.62:
            f, ease = t95(bb[:, 3] / (hF + 1e-9), rh, 1.0); res.update(type="vertical_open", ms=int(f * 1000 / FPS), ease=ease, origin="middle" if abs(cy0 - cyF) < 0.12 else ("top" if cy0 < cyF else "bottom"))
        elif ar > 1.6:
            f, ease = t95(bb[:, 2] / (wF + 1e-9), rw, 1.0); res.update(type="horizontal_open", ms=int(f * 1000 / FPS), ease=ease, origin="middle" if abs(cx0 - cxF) < 0.12 else ("left" if cx0 < cxF else "right"))
        elif rw < 0.8 and rh < 0.8:
            area = np.sqrt(bb[:, 2] * bb[:, 3]) / (np.sqrt(wF * hF) + 1e-9)
            f, ease = t95(area, float(np.sqrt(rw * rh)), 1.0)
            dx, dy = cx0 - cxF, cy0 - cyF
            if abs(dx) < 0.1 and abs(dy) < 0.1: origin = "centre"
            else: origin = ("top" if dy < -0.08 else "bottom" if dy > 0.08 else "") + ("_left" if dx < -0.08 else "_right" if dx > 0.08 else "")
            res.update(type="scale_up", ms=int(f * 1000 / FPS), ease=ease, origin=origin.strip("_"))
        else:
            res.update(type="partial", ms=0)
        return res
    # edge-anchored slide: whole picture shifts
    if abs(cx0 - cxF) > 0.12 and wF > 0.5 and abs(w0 - wF) < 0.25:
        f, ease = t95(bb[:, 0], cx0, cxF); res.update(type="slide_in", ms=int(f * 1000 / FPS), ease=ease, origin="left" if cx0 < cxF else "right"); return res
    if abs(cy0 - cyF) > 0.12 and hF > 0.5 and abs(h0 - hF) < 0.25:
        f, ease = t95(bb[:, 1], cy0, cyF); res.update(type="slide_in", ms=int(f * 1000 / FPS), ease=ease, origin="top" if cy0 < cyF else "bottom"); return res
    # full rectangle from the start: look at brightness, flash, blur, zoom
    first = L[:8]
    if L.max() > 0.8 and L[:8].max() > 1.5 * LF and L[:8].max() > 0.75:
        k = int(np.argmax(L[:12])); res.update(type="flash", ms=int((np.where(L[k:] < 1.15 * LF)[0][:1].tolist() or [6])[0] * 1000 / FPS)); return res
    if L0 < 0.03 and LF > 0.1 and rw > 0.9 and rh > 0.9:
        f, ease = t95(L, L0, LF); res.update(type="fade_up", ms=int(f * 1000 / FPS), ease=ease); return res
    return res

# ------------------------------------------------------------ transitions
def transition(win, cut_i):
    """win: frames [(i, img)] around a cut; classify the way the picture changes. The change region is where frame-to-frame
    differences stand well above the shot's own motion; a single big step is a hard cut, a spread-out one is a transition."""
    if len(win) < 10: return dict(type="unknown")
    imgs = [f for _, f in win]; idx = [i for i, _ in win]; nF = len(imgs)
    f32 = [f.astype(np.float32) for f in imgs]
    delta = np.array([float(np.abs(f32[j + 1] - f32[j]).mean()) for j in range(nF - 1)])
    order = np.argsort(delta)[::-1]
    base = float(np.median(np.sort(delta)[:max(4, nF // 2)])) + 0.3
    pk = int(order[0]); peak = float(delta[pk])
    lo = hi = pk
    while lo > 0 and delta[lo - 1] > max(2.2 * base, 0.18 * peak) and pk - lo < 8: lo -= 1
    while hi < nF - 2 and delta[hi + 1] > max(2.2 * base, 0.18 * peak) and hi - pk < 10: hi += 1
    m = hi - lo + 1                       # steps in the change region
    pre = imgs[max(0, lo - 1)]; post = imgs[min(nF - 1, hi + 2)]
    A, B = pre.astype(np.float32), post.astype(np.float32)
    dAB = float(np.abs(A - B).mean()) + 1e-6
    region = list(range(max(0, lo), min(nF, hi + 2)))
    L = np.array([luma(imgs[j]) for j in region]); S = np.array([sharp(imgs[j]) for j in region])
    base_L = 0.5 * (luma(pre) + luma(post)); base_S = 0.5 * (sharp(pre) + sharp(post)) + 1e-6
    mid = region[len(region) // 2]
    err = float(np.abs(f32[mid] - 0.5 * (A + B)).mean()) / dAB
    wmax = max((imgs[j].reshape(-1, 3).mean(axis=0)[2] - imgs[j].reshape(-1, 3).mean(axis=0)[0]) / 255 for j in region)
    wbase = 0.5 * ((pre.reshape(-1, 3).mean(axis=0)[2] - pre.reshape(-1, 3).mean(axis=0)[0]) + (post.reshape(-1, 3).mean(axis=0)[2] - post.reshape(-1, 3).mean(axis=0)[0])) / 255
    feat = dict(m=m, pk=float(peak / base), dAB=dAB, err=err, Lmin=float(L.min() / (min(luma(pre), luma(post)) + 1e-6)), Lmax=float(L.max()), Lpre=luma(pre), Lpost=luma(post), Smin=float(S.min() / base_S), Smax=float(S.max() / base_S), dwarm=float(wmax - wbase))
    res = dict(type="hard_cut", ms=0, steps=m, peak=peak, base=base, feat=feat)
    if peak < 3.0 * base and dAB < 12: return dict(res, type="soft_change", ms=int(m * 1000 / FPS))
    if L.min() < 0.8 * min(luma(pre), luma(post)) and min(luma(pre), luma(post)) > 0.05 and m >= 1:
        res.update(type="dip_to_black", ms=int((L < 0.12).sum() * 1000 / FPS)); return res
    bright = L > max(0.8, 1.4 * base_L)
    if bright.any() and L.max() > 0.65:
        k = int(np.argmax(L)); mb = imgs[region[k]].reshape(-1, 3).mean(axis=0)
        warm = float((mb[2] - mb[0]) / 255)
        res.update(type="light_leak" if warm > 0.2 else "flash", ms=int(bright.sum() * 1000 / FPS), peak_luma=float(L.max()), warm=warm); return res
    ws = np.array([(imgs[j].reshape(-1, 3).mean(axis=0)[2] - imgs[j].reshape(-1, 3).mean(axis=0)[0]) / 255 for j in region])
    wb = 0.5 * ((pre.reshape(-1, 3).mean(axis=0)[2] - pre.reshape(-1, 3).mean(axis=0)[0]) + (post.reshape(-1, 3).mean(axis=0)[2] - post.reshape(-1, 3).mean(axis=0)[0])) / 255
    if ws.max() - wb > 0.12 and L.max() > 1.1 * base_L and m >= 2:
        res.update(type="light_leak", ms=int(m * 1000 / FPS)); return res
    if m >= 3:
        # a gradual change (dissolve, slide or wipe, blur slide, scale-in card): the subtype cannot be told apart reliably from small frames
        g = [cv2.cvtColor(imgs[j], cv2.COLOR_BGR2GRAY).astype(np.float32) for j in range(max(0, lo - 1), min(nF, hi + 3))]
        shifts = [cv2.phaseCorrelate(g[j], g[j + 1])[0] for j in range(len(g) - 1)]
        dx = np.mean([s_[0] for s_ in shifts]) / W
        res.update(type="gradual", ms=int(m * 1000 / FPS), blurred=bool((S < 0.5 * base_S).any()), dx=float(dx), blend_err=err)
    return res

# ------------------------------------------------------------ ending
def ending(frames, card_start_idx):
    """How the reel ends. card_start_idx: frame index where a logo/black card starts (None when the reel ends on its picture)."""
    n = len(frames)
    if n < 10: return dict(type="unknown")
    L = np.array([luma(f) for _, f in frames])
    diff = np.array([float(np.abs(frames[j][1].astype(np.float32) - frames[j - 1][1].astype(np.float32)).mean()) for j in range(1, n)])
    res = dict(type="hard_end", ms=0)
    if card_start_idx is not None:
        k = [j for j, (i, _) in enumerate(frames) if i >= card_start_idx]
        j0 = k[0] if k else n - 1
        w = diff[max(0, j0 - 6):j0 + 4]
        steps = int((w > max(3.0, 0.2 * (w.max() if len(w) else 0))).sum())
        res.update(type="hard_cut_to_card" if steps <= 4 else "fade_to_card", ms=int(max(0, steps - 1) * 1000 / FPS)); return res
    Lbefore = float(np.percentile(L[:max(3, n // 3)], 75)); Lend = float(L[-3:].mean())
    if Lbefore > 0.1 and Lend < 0.05:
        ramp = np.where(L > 0.05)[0]; last_bright = int(ramp[-1]) if len(ramp) else 0
        steps = int((np.diff(L[max(0, last_bright - 12):last_bright + 2]) < -0.02).sum())
        res.update(type="hard_cut_to_black" if steps <= 2 else "fade_to_black", ms=int(max(0, steps - 1) * 1000 / FPS))
    elif diff[-int(0.6 * FPS):].max() < 0.35 and diff[:int(0.8 * FPS)].mean() > 1.5: res.update(type="freeze_frame", ms=600)
    return res

def card_motion(frames):
    """the logo / handle card at the end: how its content arrives."""
    if len(frames) < 8: return dict(card="none")
    L = np.array([luma(f) for _, f in frames]); S = np.array([sharp(f) for _, f in frames]); bb = np.array([bbox(f, 24) for _, f in frames])
    LF = L[-4:].mean(); area = np.sqrt(bb[:, 2] * bb[:, 3]); aF = area[-4:].mean()
    if max(np.percentile(cv2.cvtColor(f, cv2.COLOR_BGR2GRAY), 99.5) for _, f in frames[::3]) < 14: return dict(card="black")
    n = len(frames)
    pulse = float(np.std(L[n // 3:])) / (LF + 1e-6)
    if L[:3].mean() < 0.4 * LF:
        f, ease = progress_curve(L, L[:3].mean(), LF); return dict(card="fade_in", card_ms=int(f * 1000 / FPS), card_ease=ease)
    if aF > 0 and area[:3].mean() < 0.7 * aF:
        f, ease = progress_curve(area, area[:3].mean(), aF); return dict(card="scale_in", card_ms=int(f * 1000 / FPS), card_ease=ease)
    if pulse > 0.08: return dict(card="pulse_glow", pulse=pulse)
    return dict(card="static")

# ------------------------------------------------------------ caption lines
def edge_energy(crop):
    g = cv2.cvtColor(crop, cv2.COLOR_BGR2GRAY).astype(np.float32)
    return np.abs(cv2.Sobel(g, cv2.CV_32F, 1, 0)) + np.abs(cv2.Sobel(g, cv2.CV_32F, 0, 1))

def caption_enter(win, box, entering=True):
    """win: frames around the moment a caption line appears (entering) or goes (not entering). box: x, y, w, h normalised."""
    if len(win) < 8: return dict(type="unknown")
    imgs = [f for _, f in win]; H, Wd = imgs[0].shape[:2]
    x, y, w, h = box; mx, my = 0.08, 0.5 * h + 0.03
    x0, x1, y0, y1 = int(max(0, (x - mx) * Wd)), int(min(Wd, (x + w + mx) * Wd)), int(max(0, (y - my) * H)), int(min(H, (y + h + my) * H))
    if x1 - x0 < 8 or y1 - y0 < 6: return dict(type="unknown")
    E = [edge_energy(f[y0:y1, x0:x1]) for f in imgs]
    ref = E[0] if entering else E[-1]
    fin = E[-1] if entering else E[0]
    base = float(np.mean(ref)); top = float(np.mean(fin))
    if top < 1.2 * base + 1: return dict(type="unknown")
    thr = base + 0.5 * (top - base) / 1.0
    series = np.array([float(np.mean(e)) for e in E])
    prog = (series - base) / (top - base + 1e-6) if entering else (series - base) / (top - base + 1e-6)
    if not entering: prog = prog[::-1]; E = E[::-1]
    # frames where the line is partly there
    part = np.where((prog > 0.1) & (prog < 0.9))[0]
    first = np.where(prog >= 0.1)[0]; full = np.where(prog >= 0.9)[0]
    if len(first) == 0 or len(full) == 0: return dict(type="unknown")
    ms = int(max(0, full[0] - first[0]) * 1000 / FPS)
    # geometry of the new edges at the first partial frame and at the end
    def geom(e):
        m = e > (np.percentile(e, 80) * 0.5 + 8)
        ys, xs = np.where(m)
        if len(xs) < 10: return None
        return xs.min(), xs.max(), ys.min(), ys.max(), xs.mean(), ys.mean()
    gF = geom(E[-1]); jm = int(first[0]) + max(0, (int(full[0]) - int(first[0])) // 2)
    gM = geom(E[jm]) if gF else None
    over = float(prog.max())
    # only an instant appearance can be called with confidence at this frame size; slower ones are "gradual" (fade, pop, slide are not told apart)
    return dict(type="cut" if ms <= 100 else "gradual", ms=ms, over=over)

# ------------------------------------------------------------ one reel
def analyze(code):
    db = connect()
    row = db.execute("SELECT page, duration FROM reels WHERE shortcode=?", (code,)).fetchone()
    path = str(reel_path(row["page"], code)); d = ANALYSIS / code
    V = json.load(open(d / "visual.json")); dur = row["duration"]
    N = int(dur * FPS)
    cuts = [c[0] for c in V["cuts"]] + [t for t, kind in V.get("fades", [])]
    cuts = sorted(set(round(c, 3) for c in cuts))
    # evenly thinned to 40 cuts
    pick = cuts if len(cuts) <= 40 else [cuts[int(i * (len(cuts) - 1) / 39)] for i in range(40)]
    events = [e for e in V["events"] if e["start"] >= 0.45 and e["end"] - e["start"] >= 0.5 and e["conf"] > 0.5]
    random.Random(code).shuffle(events)
    cap_ev = sorted(events[:8], key=lambda e: e["start"])
    win = {"open": (0, int(2.5 * FPS)), "end": (max(0, N - int(3.0 * FPS)), N + 5)}
    for k, c in enumerate(pick): win[f"cut{k}"] = (max(0, int(round(c * FPS)) - 9), int(round(c * FPS)) + 14)
    for k, e in enumerate(cap_ev):
        win[f"ce{k}"] = (max(0, int(round((e["start"] - 0.4) * FPS))), int(round((e["start"] + 0.35) * FPS)))
        win[f"cx{k}"] = (max(0, int(round((e["end"] - 0.35) * FPS))), int(round((e["end"] + 0.35) * FPS)))
    fr, nf = stream(path, dur, win)
    wb = V["summary"].get("window_box")      # a clip playing in a window over a fixed background: look inside the window
    if wb:
        for k in list(fr):
            if k.startswith("cut") or k == "open":
                H_, W_ = fr[k][0][1].shape[:2] if fr[k] else (0, 0)
                if H_: fr[k] = [(i, f[int(wb[1] * H_):int(round((wb[1] + wb[3]) * H_)), int(wb[0] * W_):int(round((wb[0] + wb[2]) * W_))]) for i, f in fr[k]]
    out = dict(frames=nf)
    out["open"] = opening(fr["open"])
    # first caption line: how it arrives in the opening (a line already on screen in frame 0 is "already_on_screen")
    first_ev = min([e for e in V["events"] if e["conf"] > 0.5] or [None], key=lambda e: e["start"] if e else 0) if V["events"] else None
    if first_ev is not None:
        out["first_caption_start"] = first_ev["start"]; out["first_caption_text"] = first_ev["text"][:60]
        if first_ev["start"] <= 0.3: out["first_caption"] = "already_on_screen"
    out["transitions"] = []
    for k, c in enumerate(pick):
        w = fr.get(f"cut{k}", [])
        t = transition(w, int(round(c * FPS))); t["t"] = c; out["transitions"].append(t)
    endf = fr["end"]
    last = V["shots"][-1] if V["shots"] else None
    card = None; card_i = None
    if last and last["shot_type"] in ("card", "black") and last["length"] <= 4.5:
        card_i = int(round(last["start"] * FPS)); cf = [(i, f) for i, f in endf if i >= card_i]
        card = card_motion(cf); out["card_start"] = last["start"]; out["card_len"] = last["length"]
    e1 = ending(endf[-int(max(1.8, (last["length"] + 0.5) if card_i is not None else 1.8) * FPS):], card_i)
    out["end"] = e1; out["card"] = card
    out["cap_in"] = []; out["cap_out"] = []
    for k, e in enumerate(cap_ev):
        out["cap_in"].append(dict(caption_enter(fr[f"ce{k}"], (e["x"], e["y"], e["w"], e["h"]), True), t=e["start"], text=e["text"][:40]))
        out["cap_out"].append(dict(caption_enter(fr[f"cx{k}"], (e["x"], e["y"], e["w"], e["h"]), False), t=e["end"]))
    json.dump(out, open(d / "moves.json", "w"), default=float)
    # database
    tr = Counter(t["type"] for t in out["transitions"] if t["type"] != "unknown")
    ci = Counter(c["type"] for c in out["cap_in"] if c["type"] != "unknown"); co = Counter(c["type"] for c in out["cap_out"] if c["type"] != "unknown")
    o = out["open"]
    vals = dict(open_move=o["type"], open_ms=o.get("ms"), open_ease=o.get("ease"), open_origin=o.get("origin"), open_start_ratio=o.get("w0"),
                open_first_caption=out.get("first_caption"), end_move=e1["type"], end_move_ms=e1.get("ms"),
                end_card_motion=(card or {}).get("card"), end_card_ms=(card or {}).get("card_ms"), end_card_ease=(card or {}).get("card_ease"),
                trans_n=sum(tr.values()), trans_types=dict(tr), trans_dominant=(tr.most_common(1)[0][0] if tr else None),
                trans_nonhard=sum(v for k, v in tr.items() if k != "hard_cut"),
                cap_in_types=dict(ci), cap_in_dominant=(ci.most_common(1)[0][0] if ci else None),
                cap_in_ms=(float(np.median([c["ms"] for c in out["cap_in"] if c["type"] not in ("unknown", "cut")])) if any(c["type"] not in ("unknown", "cut") for c in out["cap_in"]) else None),
                cap_out_types=dict(co), cap_out_dominant=(co.most_common(1)[0][0] if co else None))
    update(db, code, **vals)
    db.execute("DELETE FROM moves WHERE shortcode=?", (code,))
    rows = [(code, "open", 0.0, o["type"], o.get("ms"), o.get("ease"), o.get("origin"))]
    rows += [(code, "transition", t["t"], t["type"], t.get("ms"), t.get("ease"), t.get("direction")) for t in out["transitions"]]
    rows += [(code, "end", dur, e1["type"], e1.get("ms"), None, None)]
    if card: rows.append((code, "card", out.get("card_start"), card["card"], card.get("card_ms"), card.get("card_ease"), None))
    rows += [(code, "caption_in", c["t"], c["type"], c.get("ms"), None, None) for c in out["cap_in"]]
    rows += [(code, "caption_out", c["t"], c["type"], c.get("ms"), None, None) for c in out["cap_out"]]
    db.executemany("INSERT INTO moves (shortcode, kind, t, type, ms, ease, detail) VALUES (?,?,?,?,?,?,?)", rows)
    db.commit()
    return out

def ensure_table():
    db = connect()
    db.execute("CREATE TABLE IF NOT EXISTS moves (shortcode TEXT, kind TEXT, t REAL, type TEXT, ms INTEGER, ease TEXT, detail TEXT)")
    db.execute("CREATE INDEX IF NOT EXISTS i_moves ON moves(shortcode)"); db.commit()

if __name__ == "__main__":
    ensure_table()
    for c in sys.argv[1:]:
        o = analyze(c)
        print(c, "open", o["open"], "| end", o["end"], "| card", o["card"], "| trans", Counter(t["type"] for t in o["transitions"]), "| cap_in", Counter(c["type"] for c in o["cap_in"]), "| cap_out", Counter(c["type"] for c in o["cap_out"]))
