"""Generate the starter sound-effect set (no recordings, so no licence questions).

Usage: make_sfx.py <out_dir>

The starter set is the folder sounds/sfx: these files and labels.json, which gives each its kind and loudness.

Writes 48 kHz mono 16-bit WAVs, each peaking at -6 dBFS:
  impact  (kind hit) short low thump for an opener or a hard cut
  boom    longer low hit for a punchline
  whoosh  air sweep to cover a jump cut
  pop     tiny blip for a highlighted word
  ding    bell for a discovery or a "correct" moment
  fail    two falling notes for a bust or a loss
  riser   rising noise that ends on its peak, placed just before a payoff
"""
import sys
import wave
from pathlib import Path

import numpy as np

SR = 48000
rng = np.random.default_rng(7)


def t(dur):
    return np.arange(int(dur * SR)) / SR


def sweep(f0, f1, dur):
    """Sine whose pitch glides from f0 to f1 (exponential glide)."""
    tt = t(dur)
    freq = f0 * (f1 / f0) ** (tt / dur)
    return np.sin(2 * np.pi * np.cumsum(freq) / SR)


def band(x, lo, hi):
    """Band-pass by zeroing FFT bins, with soft edges."""
    spec = np.fft.rfft(x)
    f = np.fft.rfftfreq(len(x), 1 / SR)
    mask = 1 / (1 + (lo / np.maximum(f, 1e-6)) ** 6) / (1 + (f / hi) ** 6)
    return np.fft.irfft(spec * mask, len(x))


def fade(x, a=0.002, r=0.01):
    na, nr = int(a * SR), int(r * SR)
    x = x.copy()
    x[:na] *= np.linspace(0, 1, na)
    x[-nr:] *= np.linspace(1, 0, nr)
    return x


def save(folder, name, x):
    x = fade(x) / (np.max(np.abs(x)) + 1e-9) * 10 ** (-6 / 20)
    with wave.open(str(folder / f"{name}.wav"), "wb") as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(SR)
        w.writeframes((x * 32767).astype("<i2").tobytes())
    print(f"{name}.wav  {len(x) / SR:.2f}s")


def main():
    folder = Path(sys.argv[1])
    folder.mkdir(parents=True, exist_ok=True)

    tt = t(0.35)
    impact = sweep(170, 48, 0.35) * np.exp(-tt / 0.07)
    impact += 0.5 * band(rng.standard_normal(len(tt)), 200, 4000) * np.exp(-tt / 0.025)
    save(folder, "impact", np.tanh(1.6 * impact))

    tt = t(0.95)
    boom = sweep(115, 36, 0.95) * np.exp(-tt / 0.30)
    boom += 0.35 * band(rng.standard_normal(len(tt)), 60, 1800) * np.exp(-tt / 0.02)
    save(folder, "boom", np.tanh(2.0 * boom))

    tt = t(0.5)
    n = rng.standard_normal(len(tt))
    mix = tt / 0.5                                  # low air first, bright air later
    whoosh = band(n, 250, 1400) * (1 - mix) + band(n, 1400, 7000) * mix
    whoosh *= np.sin(np.pi * np.clip(tt / 0.5, 0, 1) ** 0.7) ** 2
    save(folder, "whoosh", whoosh)

    tt = t(0.09)
    save(folder, "pop", sweep(420, 950, 0.09) * np.exp(-tt / 0.022))

    tt = t(0.9)
    ding = sum(a * np.sin(2 * np.pi * f * tt) * np.exp(-tt / d)
               for f, a, d in ((1318.5, 1.0, 0.25), (2637.0, 0.4, 0.18), (3955.5, 0.2, 0.10)))
    save(folder, "ding", ding)

    def note(f0, f1, dur):
        tt = t(dur)
        freq = f0 * (f1 / f0) ** (tt / dur) * (1 + 0.006 * np.sin(2 * np.pi * 5.5 * tt))
        phase = 2 * np.pi * np.cumsum(freq) / SR
        tone = sum(np.sin(k * phase) / k for k in range(1, 9))      # brassy
        env = np.minimum(tt / 0.02, 1) * np.exp(-tt / (dur * 0.9))
        return band(tone, 80, 1400) * env

    fail = np.concatenate([note(233, 222, 0.36), np.zeros(int(0.05 * SR)), note(196, 170, 0.55)])
    save(folder, "fail", fail)

    tt = t(1.6)
    rise = (tt / 1.6) ** 2.2
    riser = band(rng.standard_normal(len(tt)), 500, 9000) * rise + 0.3 * sweep(200, 1300, 1.6) * rise
    x = fade(riser, a=0.01, r=0.012)
    x = x / (np.max(np.abs(x)) + 1e-9) * 10 ** (-6 / 20)
    with wave.open(str(folder / "riser.wav"), "wb") as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(SR)
        w.writeframes((x * 32767).astype("<i2").tobytes())
    print(f"riser.wav  {len(x) / SR:.2f}s")


if __name__ == "__main__":
    main()
