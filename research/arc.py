"""The intensity ("high") curve of each reel, from signals that can be measured: voice loudness and pitch energy, words per second,
music loudness, caption changes, cuts and zoom punches, in 0.5 s steps. Marks where the peak lands, how fast it ramps, how many peaks there are,
whether the last line sits on the peak, and names the arc shape.   usage: arc.py [shortcode ...]   (all analysed reels when none given; research venv)"""
import os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import json
import numpy as np
from multiprocessing import Pool
from lib import *

STEP = 0.5
W = dict(voice=0.22, pitch=0.14, words=0.16, music=0.14, captions=0.12, cuts=0.12, zoom=0.10)

def rank01(x):
    x = np.asarray(x, float)
    if len(x) < 2 or np.ptp(x) < 1e-9: return np.full(len(x), 0.5)
    return (np.argsort(np.argsort(x)) + 0.5) / len(x)

def smooth(x, sigma=1.2):
    k = np.exp(-0.5 * (np.arange(-4, 5) / sigma) ** 2); k /= k.sum()
    return np.convolve(np.pad(x, 4, mode="edge"), k, mode="valid")

def bins_rms(y, sr, n):
    hop = int(sr * STEP); out = np.full(n, -90.0)
    for i in range(n):
        seg = y[i * hop:(i + 1) * hop]
        if len(seg): out[i] = 20 * np.log10(np.sqrt(np.mean(seg ** 2)) + 1e-9)
    return out

def work(args):
    import soundfile as sf, librosa
    code, dur, words, caps, cut_times, shots, ll_start, ll_end = args
    d = ANALYSIS / code
    n = max(4, int(np.ceil(dur / STEP)))
    sig = {}
    sf_ok = (d / "stems" / "voice.wav").exists()
    if sf_ok:
        v, sr = sf.read(str(d / "stems" / "voice.wav"), dtype="float32"); m, _ = sf.read(str(d / "stems" / "music.wav"), dtype="float32")
        vdb = bins_rms(v, sr, n); mdb = bins_rms(m, sr, n)
        speaking = vdb > max(-45.0, np.percentile(vdb, 95) - 25)
        if speaking.sum() >= 4:
            sig["voice"] = np.where(speaking, vdb, np.nan)
            f0 = librosa.yin(v, fmin=70, fmax=420, sr=sr, frame_length=2048)
            ft = librosa.times_like(f0, sr=sr, hop_length=512)
            semis = 12 * np.log2(np.maximum(f0, 1) / np.nanmedian(f0[np.isfinite(f0)]))
            pit = np.full(n, np.nan)
            for i in range(n):
                sel = (ft >= i * STEP) & (ft < (i + 1) * STEP)
                if speaking[i] and sel.any(): pit[i] = np.mean(np.abs(semis[sel])) + 0.5 * np.std(semis[sel])
            sig["pitch"] = pit
        if np.percentile(mdb, 90) > -50: sig["music"] = mdb
    if words:
        wc = np.zeros(n)
        for w in words: wc[min(n - 1, int(w[0] / STEP))] += 1
        if len(words) >= 5: sig["words"] = wc / STEP
    cap = np.zeros(n)
    for s in caps: cap[min(n - 1, int(s / STEP))] += 1
    if cap.sum() >= 2: sig["captions"] = cap / STEP
    cu = np.zeros(n)
    for t in cut_times: cu[min(n - 1, int(t / STEP))] += 1
    if cu.sum() >= 1: sig["cuts"] = cu / STEP
    zm = np.zeros(n)
    for s in shots:
        if s["punch"] or s["zoom_dir"] == 1:
            a, b = int(s["start"] / STEP), max(int(s["start"] / STEP) + 1, int(s["end"] / STEP))
            zm[a:min(n, b)] += (s["punch"] + (1 if s["zoom_dir"] == 1 else 0)) / max(1, b - a)
    if zm.sum() > 0: sig["zoom"] = zm
    if not sig: return code, None
    comp, wsum = np.zeros(n), 0.0
    for k, x in sig.items():
        x = np.asarray(x, float); ok = np.isfinite(x)
        if ok.sum() < 3: continue
        r = np.full(n, np.nan); r[ok] = rank01(x[ok])
        r = np.where(ok, r, 0.35)                       # a silent stretch is quiet, not unknown
        comp += W[k] * smooth(r, 1.0 if k in ("cuts", "captions", "zoom") else 0.8); wsum += W[k]
    comp /= wsum
    s = smooth(comp, 1.2)
    lo, hi = float(s.min()), float(s.max())
    arc = (s - lo) / (hi - lo + 1e-9)
    rng = hi - lo
    pk = int(np.argmax(arc)); peak_t = (pk + 0.5) * STEP
    from scipy.signal import find_peaks
    peaks, _ = find_peaks(np.pad(arc, 1), prominence=0.32, distance=max(2, int(4 / STEP)))
    t = np.arange(n) * STEP
    slope = float(np.corrcoef(t, arc)[0, 1]) if n > 3 and np.std(arc) > 1e-6 else 0.0
    half = np.where(arc >= 0.5)[0]; t_half = float(half[0] * STEP) if len(half) else None
    ramp = max(0.0, peak_t - (t_half if t_half is not None else 0))
    frac = peak_t / dur
    last_third = float(arc[int(n * 2 / 3):].mean())
    if rng < 0.2 or (len(peaks) == 0 and rng < 0.26): shape = "flat"
    elif len(peaks) >= 3: shape = "rollercoaster"
    elif frac <= 0.25 and last_third < 0.7: shape = "instant_spike"
    elif frac >= 0.6 and slope >= 0.3: shape = "slow_build"
    elif frac >= 0.6: shape = "late_spike"
    else: shape = "mid_climax"
    a0, a1 = (ll_start, ll_end) if ll_start is not None else (max(0, dur - 3), dur)
    in_last = arc[int(a0 / STEP):int(np.ceil(a1 / STEP)) + 1]
    payoff = int((a0 - 1.0 <= peak_t <= a1 + 1.0) or (len(in_last) and in_last.max() >= 0.9))
    dec = [float(arc[int(i * n / 20):max(int(i * n / 20) + 1, int((i + 1) * n / 20))].mean()) for i in range(20)]
    return code, dict(arc_peak_t=peak_t, arc_peak_frac=frac, arc_time_to_half_s=t_half, arc_ramp_s=ramp, arc_n_peaks=int(len(peaks)), arc_range=rng, arc_slope=slope,
                      arc_payoff_at_peak=payoff, arc_shape=shape, arc_open_intensity=float(arc[:int(3 / STEP)].mean()), arc_end_intensity=float(arc[-int(3 / STEP):].mean()),
                      arc_signals=",".join(sorted(sig)), arc_curve=[round(x, 2) for x in dec])

def main():
    db = connect()
    codes = sys.argv[1:] or [r[0] for r in db.execute("SELECT shortcode FROM reels WHERE dl_status='ok' AND n_cuts IS NOT NULL")]
    jobs = []
    for c in codes:
        r = db.execute("SELECT duration, last_line_start, last_line_end FROM reels WHERE shortcode=?", (c,)).fetchone()
        words = [(w[0], w[1]) for w in db.execute("SELECT start, end FROM words WHERE shortcode=?", (c,))]
        caps = [x[0] for x in db.execute("SELECT start FROM captions WHERE shortcode=?", (c,))]
        v = json.load(open(ANALYSIS / c / "visual.json")); cuts = [x[0] for x in v["cuts"]]
        jobs.append((c, r["duration"], words, caps, cuts, v["shots"], r["last_line_start"], r["last_line_end"]))
    with Pool(4) as p:
        for i, (code, res) in enumerate(p.imap_unordered(work, jobs, chunksize=4), 1):
            if res: update(db, code, **res)
            if i % 100 == 0: print(i, flush=True)

if __name__ == "__main__":
    main()
