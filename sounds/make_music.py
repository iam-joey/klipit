"""Generate the starter music beds (no recordings and no samples, so no licence questions: everything is synthesised here).

Usage: make_music.py <out_dir>

Writes each bed as an .m4a (AAC, 48 kHz stereo) and tracks.json, the library list the engine reads. Needs ffmpeg and nothing else
(standard library only). Each bed is a whole number of bars, so that it loops without a seam, and is about 45 to 55 seconds long.
These are stand-ins for the real thing (the styles the reel study found: slowed/phonk/funk, hip-hop, pop/dance, piano and strings),
made to test mixing, ducking and beat finding; they are CC0.

  slowed-night   66 BPM  half-time phonk, slowed and washed in reverb, 808 slides, a lone cowbell
  phonk-cowbell  130 BPM drift phonk: cowbell tune, hard kick, 808 bass
  funk-baile     130 BPM Brazilian funk, the "tamborzao" kick and clap pattern, a bass line
  boom-bap-dust  88 BPM  boom-bap with a dusty electric piano
  dance-floor    124 BPM four on the floor, offbeat hats, stabs
  sad-piano      72 BPM  slow piano arpeggios over a soft pad
  strings-rise   60 BPM  cinematic string swells over a low drone and a slow pulse
  dark-drone     70 BPM  a low minor drone, a slow heartbeat, a cold bell: for serious lines
  bouncy-pluck   108 BPM light plucked tune over a swung bounce: for jokes and banter

Each bed is also tagged with the moods of a clip it fits (hype, inspiring, emotional, serious, chill, funny), in MOODS below.
"""
import json
import math
import random
import subprocess
import sys
from pathlib import Path

SR = 48000
rng = random.Random(11)


def midi(n):
    return 440.0 * 2 ** ((n - 69) / 12)


def noise(n):
    return [rng.uniform(-1, 1) for _ in range(n)]


def n_of(sec):
    return int(sec * SR)


# ---- one-shots (mono lists) ----
def kick(hard=1.0):
    out = []
    ph = 0.0
    for i in range(n_of(0.4)):
        t = i / SR
        f = 45 + 110 * math.exp(-t * 28)
        ph += 2 * math.pi * f / SR
        out.append(math.sin(ph) * math.exp(-t * 9) * hard + (0.3 * math.exp(-t * 400) if t < 0.01 else 0))
    return out


def sub808(note, sec, drive=2.0, slide_from=None):
    out = []
    ph = 0.0
    f1 = midi(note)
    f0 = midi(slide_from) if slide_from else f1
    for i in range(n_of(sec)):
        t = i / SR
        f = f1 + (f0 - f1) * math.exp(-t * 14)
        ph += 2 * math.pi * f / SR
        env = min(1.0, t / 0.004) * math.exp(-t * (2.2 if sec > 0.6 else 5)) * min(1.0, (sec - t) / 0.03)
        out.append(math.tanh(math.sin(ph) * drive) * env)
    return out


def snare():
    out = []
    for i in range(n_of(0.25)):
        t = i / SR
        out.append((rng.uniform(-1, 1) * math.exp(-t * 20) * 0.7 + math.sin(2 * math.pi * 190 * t) * math.exp(-t * 30) * 0.5))
    return out


def clap():
    out = [0.0] * n_of(0.3)
    for k, at in enumerate([0, 0.012, 0.026, 0.045]):
        for i in range(n_of(0.2 if k == 3 else 0.02)):
            j = n_of(at) + i
            t = i / SR
            out[j] += rng.uniform(-1, 1) * math.exp(-t * (22 if k == 3 else 150)) * 0.6
    return out


def hat(sec=0.05):
    prev = 0.0
    out = []
    for i in range(n_of(sec)):
        t = i / SR
        x = rng.uniform(-1, 1)
        out.append((x - prev) * math.exp(-t * (400 if sec < 0.1 else 25)) * 0.5)
        prev = x
    return out


def cowbell(note):
    out = []
    f1, f2 = midi(note), midi(note) * 1.4983
    for i in range(n_of(0.35)):
        t = i / SR
        sq = lambda f: 1.0 if math.sin(2 * math.pi * f * t) > 0 else -1.0
        out.append((sq(f1) + sq(f2)) * 0.25 * math.exp(-t * 9) * min(1.0, t / 0.002))
    return out


def pluck(note, sec=2.2, bright=1.0):
    f = midi(note)
    out = []
    for i in range(n_of(sec)):
        t = i / SR
        v = 0.0
        for h in range(1, 7):
            v += math.sin(2 * math.pi * f * h * t * (1 + 0.0004 * h * h)) / h ** 1.5 * math.exp(-(1.2 + h * 1.3 / bright) * t)
        out.append(v * min(1.0, t / 0.003) * min(1.0, (sec - t) / 0.05))
    return out


def pad(notes, sec, attack=0.6, release=0.8, warm=6, vibrato=0.0):
    """Stereo (left, right): detuned saws built from `warm` harmonics."""
    left, right = [], []
    for i in range(n_of(sec)):
        t = i / SR
        env = min(1.0, t / attack) * min(1.0, (sec - t) / release)
        vib = 1 + vibrato * math.sin(2 * math.pi * 5.2 * t)
        l = r = 0.0
        for note in notes:
            f = midi(note) * vib
            for h in range(1, warm + 1):
                l += math.sin(2 * math.pi * f * 0.998 * h * t) / h
                r += math.sin(2 * math.pi * f * 1.002 * h * t) / h
        left.append(l * env / len(notes) * 0.5)
        right.append(r * env / len(notes) * 0.5)
    return left, right


class Mix:
    def __init__(self, bpm, bars):
        self.step = 60 / bpm / 4
        self.n = n_of(self.step * 16 * bars)
        self.l = [0.0] * self.n
        self.r = [0.0] * self.n

    def put(self, sound, step, gain=1.0, pan=0.0):
        """Adds a mono sound at a 16th-note step; what runs past the end wraps to the start, so the bed loops."""
        start = int(step * self.step * SR)
        gl, gr = gain * (1 - max(pan, 0)), gain * (1 + min(pan, 0))
        n = self.n
        for i, v in enumerate(sound):
            j = (start + i) % n
            self.l[j] += v * gl
            self.r[j] += v * gr

    def put_stereo(self, sound, step, gain=1.0):
        start = int(step * self.step * SR)
        n = self.n
        for i, (a, b) in enumerate(zip(*sound)):
            j = (start + i) % n
            self.l[j] += a * gain
            self.r[j] += b * gain

    def save(self, path, peak=0.85):
        top = max(max(map(abs, self.l)), max(map(abs, self.r)), 1e-9)
        import array

        data = array.array("h")
        for a, b in zip(self.l, self.r):
            data.append(int(max(-1, min(1, a / top * peak)) * 32767))
            data.append(int(max(-1, min(1, b / top * peak)) * 32767))
        import wave

        with wave.open(str(path), "wb") as w:
            w.setnchannels(2)
            w.setsampwidth(2)
            w.setframerate(SR)
            w.writeframes(data.tobytes())


def drums(m, bars, kicks, claps, hats, hat_gain=0.35, open_hat=None):
    k, c, h = kick(), clap(), hat()
    for bar in range(bars):
        for s in kicks:
            m.put(k, bar * 16 + s, 1.0)
        for s in claps:
            m.put(c, bar * 16 + s, 0.8)
        for s in hats:
            m.put(h, bar * 16 + s, hat_gain * (0.6 if s % 4 else 1.0), pan=0.2 if s % 8 < 4 else -0.2)
        if open_hat:
            oh = hat(0.2)
            for s in open_hat:
                m.put(oh, bar * 16 + s, hat_gain * 0.8)


def bass_line(m, bars, line, sound_for):
    """line: list of (step in 8 bars, note, steps long)."""
    cache = {}
    for bar0 in range(0, bars, 8):
        for step, note, length, *slide in line:
            key = (note, length, slide[0] if slide else None)
            if key not in cache:
                cache[key] = sound_for(note, length * m.step, slide[0] if slide else None)
            m.put(cache[key], bar0 * 16 + step, 0.9)


# ---- the beds ----
def slowed_night():
    bpm, bars = 66, 14
    m = Mix(bpm, bars)
    drums(m, bars, [0, 7, 10], [4, 12], [2, 6, 10, 14], hat_gain=0.25)
    bass_line(m, bars, [(0, 33, 6, 40), (8, 31, 6, 38)], lambda n, s, f: sub808(n, s, 2.4, f))
    bells = cowbell(81)
    for bar in range(0, bars, 2):
        m.put(bells, bar * 16 + 3, 0.35)
        m.put(bells, bar * 16 + 11, 0.25)
    chords = [(57, 60, 64), (55, 59, 62)]
    for bar in range(0, bars, 2):
        m.put_stereo(pad(chords[(bar // 2) % 2], m.step * 32, 1.2, 1.5, 4), bar * 16, 0.5)
    return m, "washed"


def phonk_cowbell():
    bpm, bars = 130, 28
    m = Mix(bpm, bars)
    drums(m, bars, [0, 3, 6, 10, 12], [4, 12], list(range(0, 16, 2)), hat_gain=0.3)
    bass_line(m, bars, [(0, 34, 6, 41), (6, 34, 2), (8, 36, 6, 43), (14, 34, 2)], lambda n, s, f: sub808(n, s, 3.0, f))
    cb = {n: cowbell(n) for n in (82, 79, 77, 75)}
    tune = [(0, 82), (3, 82), (6, 79), (8, 77), (10, 79), (12, 75), (14, 77)]
    for bar in range(bars):
        if bar % 8 >= 2:
            for s, n in tune:
                m.put(cb[n], bar * 16 + s, 0.28 if bar % 8 < 6 else 0.34, pan=0.15)
    return m, None


def funk_baile():
    bpm, bars = 130, 28
    m = Mix(bpm, bars)
    # the tamborzao: kick and clap in groups of 3 + 3 + 2 sixteenths
    drums(m, bars, [0, 3, 6, 8, 11, 14], [2, 5, 10, 13], list(range(1, 16, 2)), hat_gain=0.3)
    bass_line(m, bars, [(0, 36, 3), (3, 36, 3), (6, 39, 2), (8, 34, 3), (11, 34, 3), (14, 39, 2)], lambda n, s, f: sub808(n, s, 2.0))
    stab = pad([60, 63, 67], 0.25, 0.005, 0.1, 5)
    for bar in range(bars):
        if bar % 8 >= 4:
            for s in (2, 10):
                m.put_stereo(stab, bar * 16 + s, 0.25)
    return m, None


def boom_bap():
    bpm, bars = 88, 20
    m = Mix(bpm, bars)
    sn = snare()
    k = kick(0.9)
    h = hat()
    for bar in range(bars):
        for s in (0, 7, 10):
            m.put(k, bar * 16 + s, 1.0)
        for s in (4, 12):
            m.put(sn, bar * 16 + s, 0.8)
        for s in range(0, 16, 2):
            m.put(h, bar * 16 + s, 0.25 if s % 4 else 0.38, pan=-0.15)
    bass_line(m, bars, [(0, 33, 6), (8, 36, 6)], lambda n, s, f: sub808(n, s, 1.6))
    chords = [(57, 60, 64, 67), (53, 57, 60, 64), (55, 59, 62, 65), (52, 56, 59, 64)]
    cache = {c: [pluck(n, 2.5, 0.8) for n in c] for c in chords}
    for bar in range(bars):
        for note_sound, off in zip(cache[chords[(bar // 2) % 4]], (0, 0.4, 0.8, 1.2)):
            m.put(note_sound, bar * 16 + (0 if bar % 2 == 0 else 8) + off, 0.22, pan=0.1)
    return m, None


def dance_floor():
    bpm, bars = 124, 24
    m = Mix(bpm, bars)
    drums(m, bars, [0, 4, 8, 12], [4, 12], [2, 6, 10, 14], hat_gain=0.35, open_hat=[2, 6, 10, 14])
    bass_line(m, bars, [(2, 33, 2), (6, 33, 2), (10, 36, 2), (14, 31, 2)], lambda n, s, f: sub808(n, s, 1.8))
    chords = [(57, 60, 64), (53, 57, 60), (55, 59, 62), (52, 55, 59)]
    for bar in range(bars):
        if bar % 8 >= 2:
            ch = chords[(bar // 2) % 4]
            stab = pad(ch, m.step * 1.5, 0.01, 0.15, 7)
            for s in (3, 6, 11, 14):
                m.put_stereo(stab, bar * 16 + s, 0.28)
    return m, None


def sad_piano():
    bpm, bars = 72, 16
    m = Mix(bpm, bars)
    prog = [(45, (57, 60, 64, 67)), (41, (53, 57, 60, 64)), (48, (55, 60, 64, 67)), (43, (55, 59, 62, 67))]
    notes = {}
    for bass, ch in prog:
        for n in (bass, *ch):
            notes.setdefault(n, pluck(n, 3.0, 1.0))
    for bar in range(bars):
        bass, ch = prog[(bar // 2) % 4]
        if bar % 2 == 0:
            m.put(notes[bass], bar * 16, 0.5)
        for i, s in enumerate((0, 2, 4, 6, 8, 10, 12, 14)):
            m.put(notes[ch[(0, 1, 2, 3, 2, 1, 2, 3)[i]]], bar * 16 + s, 0.34, pan=0.1)
        if bar % 2 == 0:
            m.put_stereo(pad(ch[:3], m.step * 32, 1.5, 1.5, 3), bar * 16, 0.3)
    return m, "washed"


def strings_rise():
    bpm, bars = 60, 12
    m = Mix(bpm, bars)
    prog = [(40, (52, 55, 59, 64)), (36, (52, 55, 60, 64)), (38, (50, 54, 57, 62)), (43, (50, 55, 59, 62))]
    for bar in range(0, bars, 2):
        bass, ch = prog[(bar // 2) % 4]
        m.put_stereo(pad(ch, m.step * 36, 2.2, 2.0, 8, 0.004), bar * 16, 0.5)
        m.put(sub808(bass, m.step * 32, 1.0), bar * 16, 0.5)
    kick_soft = kick(0.6)
    for bar in range(bars):
        if bar >= 4:
            m.put(kick_soft, bar * 16, 0.5)
            if bar >= 8:
                m.put(kick_soft, bar * 16 + 8, 0.4)
    return m, "washed"


def dark_drone():
    bpm, bars = 70, 16
    m = Mix(bpm, bars)
    # a low minor second against the root, held for four bars at a time, with a heartbeat that comes in from the fifth bar
    chords = [(38, 45, 50, 53), (38, 44, 50, 53), (36, 43, 48, 51), (38, 45, 50, 53)]
    for bar in range(0, bars, 4):
        ch = chords[(bar // 4) % 4]
        m.put_stereo(pad(ch, m.step * 70, 2.5, 2.5, 5, 0.003), bar * 16, 0.5)
        m.put(sub808(ch[0] - 12, m.step * 48, 1.2), bar * 16, 0.5)
    k = kick(0.7)
    bell = cowbell(88)
    for bar in range(bars):
        if bar >= 4:
            m.put(k, bar * 16, 0.55)
            m.put(k, bar * 16 + 3, 0.3)
        if bar >= 8 and bar % 2 == 1:
            m.put(bell, bar * 16 + 10, 0.12, pan=-0.3)
        if bar >= 8:
            m.put(k, bar * 16 + 8, 0.45)
    return m, "washed"


def bouncy_pluck():
    bpm, bars = 108, 16
    m = Mix(bpm, bars)
    h, c, k = hat(), clap(), kick(0.7)
    for bar in range(bars):
        for st in (0, 8):
            m.put(k, bar * 16 + st, 0.8)
        m.put(c, bar * 16 + 4, 0.5)
        m.put(c, bar * 16 + 12, 0.5)
        for st in range(0, 16, 2):
            # a swung hat: the off-beats a little late
            m.put(h, bar * 16 + st + (0.35 if st % 4 else 0), 0.22, pan=0.2)
    bass = [(0, 36, 4), (6, 36, 2), (8, 43, 4), (14, 41, 2)]
    bass_line(m, bars, bass, lambda n, s, f: sub808(n, s, 1.4))
    tune = [(0, 72), (2, 76), (4, 79), (6, 76), (8, 74), (10, 77), (12, 81), (14, 77)]
    notes = {n: pluck(n, 0.5, 1.6) for _, n in tune}
    for bar in range(bars):
        if bar % 8 >= 1:
            for st, n in tune:
                m.put(notes[n], bar * 16 + st + (0.35 if st % 4 else 0), 0.2, pan=-0.15)
    return m, None


BEDS = [
    ("slowed-night", "Slowed Night", "slowed-phonk", 66, slowed_night),
    ("phonk-cowbell", "Cowbell Drift", "slowed-phonk", 130, phonk_cowbell),
    ("funk-baile", "Baile Beat", "slowed-phonk", 130, funk_baile),
    ("boom-bap-dust", "Dusty Boom Bap", "hip-hop", 88, boom_bap),
    ("dance-floor", "Dance Floor", "pop-dance", 124, dance_floor),
    ("sad-piano", "Sad Piano", "piano-strings", 72, sad_piano),
    ("strings-rise", "Strings Rise", "cinematic", 60, strings_rise),
    ("dark-drone", "Dark Drone", "cinematic", 70, dark_drone),
    ("bouncy-pluck", "Bouncy Pluck", "pop-dance", 108, bouncy_pluck),
]

# The moods of a clip each bed fits. The study found love and sadness use soft piano and slow tracks, hype uses drift phonk and funk,
# and serious lines want strings or a drone; the rest follow the feel of the bed.
MOODS = {
    "slowed-night": ["emotional", "chill"],
    "phonk-cowbell": ["hype"],
    "funk-baile": ["hype", "funny"],
    "boom-bap-dust": ["chill", "inspiring"],
    "dance-floor": ["inspiring", "funny"],
    "sad-piano": ["emotional"],
    "strings-rise": ["serious", "inspiring"],
    "dark-drone": ["serious"],
    "bouncy-pluck": ["funny", "inspiring"],
}


def main():
    out = Path(sys.argv[1])
    out.mkdir(parents=True, exist_ok=True)
    tracks = []
    for id_, title, family, bpm, make in BEDS:
        print("making", id_, flush=True)
        mix, wash = make()
        wav = out / f"{id_}.wav"
        mix.save(wav)
        filters = "lowpass=f=9000"
        if wash:
            # slowed-and-reverb: a long soft echo
            filters += ",aecho=0.8:0.6:90|230|420:0.35|0.25|0.15"
        subprocess.run(["ffmpeg", "-v", "error", "-y", "-i", str(wav), "-af", filters + ",alimiter=limit=0.89", "-c:a", "aac", "-b:a", "128k", str(out / f"{id_}.m4a")], check=True)
        wav.unlink()
        tracks.append({
            "id": id_, "title": title, "family": family, "moods": MOODS[id_], "bpm": bpm,
            "licence": "CC0 1.0 (public domain dedication)",
            "source": "Synthesised for Clipkit by sounds/make_music.py: no samples or recordings",
            "file": f"{id_}.m4a",
        })
    (out / "tracks.json").write_text(json.dumps({"tracks": tracks}, indent=2) + "\n")


main()
