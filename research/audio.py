"""Music measurements for reels: Demucs splits voice from music, then music-bed level against the voice, music-only
stretches, tempo and beat times (librosa), whether the cuts land on the beat, and what song it is (SongRec fingerprint
against Shazam).  Research only; Demucs and SongRec are never shipped.   usage: audio.py <shortcode> [<shortcode> ...]"""
import os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import json, shutil, time
import numpy as np
from lib import *

os.environ.setdefault("TORCH_HOME", str(TOOLS / "torch-home"))
SONGREC = str(TOOLS / "songrec-lite/target/release/songrec-lite")
HOP = 0.1

_model = None
def load_model():
    global _model
    if _model is None:
        import torch
        from demucs.pretrained import get_model
        _model = get_model("htdemucs").eval()
    return _model

def separate(wav_path):
    import torch, soundfile as sf
    from demucs.apply import apply_model
    m = load_model()
    x, sr = sf.read(str(wav_path), dtype="float32", always_2d=True)   # 44.1 kHz stereo (made by ffmpeg)
    wav = torch.from_numpy(x.T)
    ref = wav.mean(0); mean, std = ref.mean(), ref.std() + 1e-8
    wav = (wav - mean) / std
    with torch.no_grad():
        try:
            dev = "mps" if torch.backends.mps.is_available() else "cpu"
            src = apply_model(m, wav[None], device=dev, split=True, overlap=0.25, progress=False)[0]
        except Exception:
            src = apply_model(m, wav[None], device="cpu", split=True, overlap=0.25, progress=False)[0]
    src = src * std + mean
    names = m.sources
    vocals = src[names.index("vocals")].mean(0).numpy()
    music = sum(src[i] for i, n in enumerate(names) if n != "vocals").mean(0).numpy()
    return vocals, music, sr

def db_frames(y, sr, hop=HOP):
    n = int(sr * hop); k = len(y) // n
    if k == 0: return np.array([-90.0])
    r = np.sqrt((y[: k * n].reshape(k, n) ** 2).mean(axis=1) + 1e-12)
    return 20 * np.log10(r + 1e-9)

def pow_mean_db(d):
    return float(10 * np.log10(np.mean(10 ** (np.asarray(d) / 10)))) if len(d) else None

def songrec(wav16, tag):
    r = run([SONGREC, str(wav16)], timeout=90)
    try: j = json.loads(r.stdout.strip().splitlines()[-1])
    except Exception: j = {"status": "error", "error": (r.stderr or "no output")[-200:]}
    j["source"] = tag
    return j

def realign(code):
    """Cuts were measured again: redo only the cut-on-beat numbers from the beats already found."""
    db = connect(); out = ANALYSIS / code
    mj = out / "music.json"
    if not mj.exists(): return
    res = json.load(open(mj)); beats = res.get("beats") or []
    cj = out / "cuts.json"
    if not cj.exists() or len(beats) <= 3: return
    cuts = json.load(open(cj))["cuts"]
    upd = on_beat_stats(db, code, cuts, beats)
    res.update(upd); json.dump(res, open(mj, "w"), default=float)
    db.execute("UPDATE reels SET cuts_on_beat_frac=NULL, cuts_on_beat_lift=NULL, median_cut_to_beat_s=NULL, cuts_beat_aligned=0 WHERE shortcode=?", (code,))   # a measure that is now missing must not keep its old value
    update(db, code, **upd)

def on_beat_stats(db, code, cuts, beats):
    res = {}
    b = np.array(beats); tol = 0.08
    d = [float(np.min(np.abs(b - c))) for c in cuts]
    on = [x <= tol for x in d]
    ibi = float(np.median(np.diff(b)))
    chance = min(1.0, 2 * tol / ibi)
    res["cuts_on_beat_frac"] = float(np.mean(on)) if on else None
    res["cuts_on_beat_chance"] = chance
    res["cuts_on_beat_lift"] = (float(np.mean(on)) / chance) if on else None
    res["cuts_beat_aligned"] = int(len(cuts) >= 4 and bool(on) and np.mean(on) >= 0.5 and np.mean(on) / chance >= 1.5)
    res["median_cut_to_beat_s"] = float(np.median(d)) if d else None
    db.execute("UPDATE cuts SET on_beat=NULL WHERE shortcode=?", (code,))
    for k, c in enumerate(cuts):
        db.execute("UPDATE cuts SET on_beat=? WHERE shortcode=? AND ABS(start-?)<0.02", (int(on[k]), code, c))
    db.commit()
    return res

def analyze(code):
    import soundfile as sf, librosa
    db = connect(); row = db.execute("SELECT page, duration FROM reels WHERE shortcode=?", (code,)).fetchone()
    path = reel_path(row["page"], code); out = adir(code); dur = row["duration"]
    stems = out / "stems"; stems.mkdir(exist_ok=True)
    tmp = stems / "_mix44.wav"
    r = run([FFMPEG, "-v", "error", "-y", "-i", str(path), "-vn", "-ac", "2", "-ar", "44100", "-c:a", "pcm_s16le", str(tmp)])
    if r.returncode != 0 or not tmp.exists() or tmp.stat().st_size < 1000:
        update(db, code, music_status="no_audio"); return None
    t0 = time.time()
    vocals, music, sr = separate(tmp)
    sep_s = time.time() - t0
    mix, _ = sf.read(str(tmp), dtype="float32", always_2d=True); mix = mix.mean(1)
    # keep the stems (mono, 22.05 kHz) for listening and for the song lookup
    def down(y): return librosa.resample(y, orig_sr=sr, target_sr=22050)
    v22, m22 = down(vocals), down(music)
    sf.write(str(stems / "voice.wav"), np.clip(v22, -1, 1), 22050, subtype="PCM_16")
    sf.write(str(stems / "music.wav"), np.clip(m22, -1, 1), 22050, subtype="PCM_16")
    tmp.unlink()

    dv, dm, dx = db_frames(vocals, sr), db_frames(music, sr), db_frames(mix, sr)
    n = min(len(dv), len(dm)); dv, dm = dv[:n], dm[:n]
    v_ref = np.percentile(dv, 95)
    speech = dv > max(-45.0, v_ref - 25) if v_ref > -50 else np.zeros(n, bool)
    active = dm > -50.0
    res = dict(sep_seconds=sep_s, mix_db=float(pow_mean_db(dx)), voice_db=pow_mean_db(dv[speech]) if speech.any() else None,
               speech_frac_audio=float(speech.mean()), music_db_p90=float(np.percentile(dm, 90)), music_active_frac=float(active.mean()))
    res["music_present"] = int(res["music_active_frac"] > 0.3 and res["music_db_p90"] > -45)
    if speech.any() and active[speech].any():
        res["music_db_under_speech"] = pow_mean_db(dm[speech])
        res["music_vs_voice_db"] = res["music_db_under_speech"] - res["voice_db"]
    if (~speech).any() and active[~speech].any():
        res["music_db_no_speech"] = pow_mean_db(dm[~speech & active]) if (~speech & active).any() else None
        if res.get("music_db_under_speech") is not None and res["music_db_no_speech"] is not None:
            res["music_swell_db"] = res["music_db_no_speech"] - res["music_db_under_speech"]   # how much the bed rises when the voice stops
    # music-only stretches (no voice, music playing), gaps up to 0.3 s bridged, kept if 0.6 s or longer
    only = (~speech) & (dm > -45.0)
    stretches, i = [], 0
    while i < n:
        if only[i]:
            j = i
            while j < n and (only[j] or (j + 3 <= n and only[j:j + 3].any())): j += 1
            if (j - i) * HOP >= 0.6: stretches.append((round(i * HOP, 2), round(j * HOP, 2)))
            i = j
        else: i += 1
    res["music_only_s"] = float(sum(b - a for a, b in stretches)); res["music_only_frac"] = res["music_only_s"] / (n * HOP)
    res["music_only_stretches"] = stretches
    first_speech = float(np.argmax(speech) * HOP) if speech.any() else None
    last_speech = float((n - np.argmax(speech[::-1])) * HOP) if speech.any() else None
    res["music_only_intro_s"] = max([b - a for a, b in stretches if a < 0.5] or [0.0]); res["music_only_outro_s"] = max([b - a for a, b in stretches if b > n * HOP - 0.6] or [0.0])
    res["first_speech_s"], res["last_speech_s"] = first_speech, last_speech

    # tempo and beats from the music stem
    beats = []
    if res["music_present"] and len(m22) > 22050 * 2:
        env = librosa.onset.onset_strength(y=m22, sr=22050)
        tempo, bt = librosa.beat.beat_track(onset_envelope=env, sr=22050, units="time")
        beats = [round(float(b), 3) for b in bt]
        res["bpm"] = float(np.atleast_1d(tempo)[0]); res["n_beats"] = len(beats)
        if len(beats) > 3:
            ibi = np.diff(beats); res["beat_regularity"] = float(1 - min(1, np.std(ibi) / np.mean(ibi)))
            fr = librosa.frames_to_time(np.arange(len(env)), sr=22050)
            at = np.interp(beats, fr, env); res["beat_strength"] = float(at.mean() / (env.mean() + 1e-9))
    # do the cuts land on the beat?
    cj = out / "cuts.json"
    if cj.exists() and len(beats) > 3:
        res.update(on_beat_stats(db, code, json.load(open(cj))["cuts"], beats))
    # which song? try the loudest 12 s of the music stem, then the original mix
    song = []
    if res["music_present"] or res["music_active_frac"] > 0.15:
        win = int(12 / HOP)
        if n > win:
            e = np.convolve(10 ** (dm / 10), np.ones(win), "valid"); s0 = int(np.argmax(e)); a, b = int(s0 * HOP * 22050), int((s0 + win) * HOP * 22050)
        else: a, b = 0, len(m22)
        for tag, y in (("music_stem", m22[a:b]), ("mix", librosa.resample(mix, orig_sr=sr, target_sr=22050)[a:b])):
            w = stems / "_probe.wav"; sf.write(str(w), np.clip(y, -1, 1), 22050, subtype="PCM_16")
            j = songrec(w, tag); w.unlink(); song.append(j)
            if j.get("status") == "match": break
            time.sleep(2.5)
        found = next((j for j in song if j.get("status") == "match"), None)
        res["song_status"] = found["status"] if found else song[-1].get("status")
        if found: res.update(song_title=found["title"], song_artist=found["artist"], song_source=found["source"], song_shazam_key=str(found.get("key")), song_genre=found.get("genre"))
    else:
        res["song_status"] = "skipped_no_music"
    res["beats"] = beats
    json.dump(dict(res, song_attempts=song), open(out / "music.json", "w"), default=float)
    flat = {k: v for k, v in res.items() if k not in ("beats",)}
    update(db, code, music_status="ok", **flat)
    replace_rows(db, "beats", code, [dict(t=b) for b in beats])
    db.commit()
    return res

if __name__ == "__main__":
    if sys.argv[1] == "--realign":
        for c in sys.argv[2:]: realign(c)
        sys.exit()
    for c in sys.argv[1:]:
        r = analyze(c)
        print(c, None if r is None else {k: (round(v, 2) if isinstance(v, float) else v) for k, v in r.items() if k not in ("beats", "music_only_stretches")})
