"""Find camera cuts and face positions in a source video.

Usage: analyze.py <video> <yunet.onnx> <out.json>

Writes: fps, size, cuts (seconds, frame-accurate) and per-shot face clusters
(each cluster = one person: median centre x/y and face height, share of samples).
"""
import json
import subprocess
import sys

import cv2
import numpy as np

video, model, out = sys.argv[1:4]

probe = json.loads(subprocess.run(
    ["ffprobe", "-v", "error", "-select_streams", "v:0", "-show_entries",
     "stream=width,height,r_frame_rate:format=duration", "-of", "json", video],
    capture_output=True, text=True).stdout)
st = probe["streams"][0]
W, H = st["width"], st["height"]
num, den = st["r_frame_rate"].split("/")
fps = float(num) / float(den)
duration = float(probe["format"]["duration"])

# ---- pass 1: cuts, from tiny grey frames at full frame rate -----------------
tw, th = 64, 36
raw = subprocess.run(
    ["ffmpeg", "-v", "error", "-i", video, "-vf", f"scale={tw}:{th},format=gray",
     "-f", "rawvideo", "-"], capture_output=True).stdout
frames = np.frombuffer(raw, dtype=np.uint8).reshape(-1, th, tw).astype(np.int16)
diff = np.abs(frames[1:] - frames[:-1]).mean(axis=(1, 2))  # diff[i] = change into frame i+1
cuts = []
for i in range(len(diff)):
    lo, hi = max(0, i - 12), min(len(diff), i + 13)
    around = np.delete(diff[lo:hi], i - lo)
    # a cut is a spike far above the local motion level
    if diff[i] > 12 and diff[i] > 4 * (np.median(around) + 1.0):
        t = (i + 1) / fps
        if not cuts or t - cuts[-1] > 0.3:
            cuts.append(round(t, 3))

# ---- pass 2: faces at 5 fps, 640 px wide ------------------------------------
dw = 640
dh = int(round(H * dw / W / 2) * 2)
det = cv2.FaceDetectorYN.create(model, "", (dw, dh), 0.6, 0.3, 50)
step = 5.0
raw = subprocess.run(
    ["ffmpeg", "-v", "error", "-i", video, "-vf", f"fps={step},scale={dw}:{dh}",
     "-pix_fmt", "bgr24", "-f", "rawvideo", "-"], capture_output=True).stdout
fr = np.frombuffer(raw, dtype=np.uint8).reshape(-1, dh, dw, 3)
samples = []  # (t, [(cx, cy, h, score)])
sx, sy = W / dw, H / dh
for i, img in enumerate(fr):
    _, faces = det.detect(np.ascontiguousarray(img))
    row = []
    if faces is not None:
        for f in faces:
            x, y, w, h = f[:4]
            if h * sy < H * 0.08:  # ignore tiny background faces
                continue
            row.append((float((x + w / 2) * sx), float((y + h / 2) * sy), float(h * sy), float(f[-1])))
    samples.append((i / step, row))

# ---- per-shot face clusters -------------------------------------------------
bounds = [0.0] + cuts + [duration]
shots = []
for a, b in zip(bounds[:-1], bounds[1:]):
    rows = [r for t, r in samples if a + 0.1 <= t < b - 0.1]
    pts = [p for r in rows for p in r]
    clusters = []
    for p in sorted(pts, key=lambda p: p[0]):
        for c in clusters:
            if abs(np.median([q[0] for q in c]) - p[0]) < 0.6 * p[2] + 40:
                c.append(p)
                break
        else:
            clusters.append([p])
    people = []
    for c in clusters:
        share = len(c) / max(1, len(rows))
        if share < 0.3:
            continue
        people.append({
            "cx": round(float(np.median([q[0] for q in c])), 1),
            "cy": round(float(np.median([q[1] for q in c])), 1),
            "h": round(float(np.median([q[2] for q in c])), 1),
            "share": round(share, 2),
        })
    people.sort(key=lambda p: p["cx"])
    shots.append({"start": round(a, 3), "end": round(b, 3), "people": people})

json.dump({"fps": fps, "width": W, "height": H, "duration": duration, "cuts": cuts, "shots": shots},
          open(out, "w"), indent=1)
print(f"{len(cuts)} cuts, {len(shots)} shots")
for s in shots:
    desc = " | ".join(f"x={p['cx']:.0f} y={p['cy']:.0f} h={p['h']:.0f} ({p['share']:.0%})" for p in s["people"])
    print(f"{s['start']:7.2f}-{s['end']:7.2f} ({s['end']-s['start']:5.1f}s) faces: {desc or 'none'}")
