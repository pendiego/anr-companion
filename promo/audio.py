"""python3 promo/audio.py -> target/promo/sound.wav (12.075 s, 48 kHz stereo). Needs numpy and ffmpeg.

Music: "Rising Forest" by Diego Nava, Mixkit Stock Music Free License. Downloaded, never committed.
Everything else is synthesized here.
"""

import pathlib
import re
import subprocess
import urllib.request

import numpy as np

SR, LENGTH = 48_000, 12.075
N = round(SR * LENGTH)
OUT = pathlib.Path("target/promo")
TRACK = OUT / "src/rising-forest.mp3"
DROP = 0.048 + 5 * 0.4838  # beat 5; the f72 cut leads it by two frames
TRACK_DROP = 46.468  # attack of the kick that opens the drop, in the MP3

rng = np.random.default_rng(72)


def ffmpeg(*args, data=None):
    return subprocess.run(["ffmpeg", "-hide_banner", *args], input=data, capture_output=True, check=True)


def music():
    """The five beats before the track's big drop, then the drop. The track is 124 BPM as published."""
    if not TRACK.exists():
        TRACK.parent.mkdir(parents=True, exist_ok=True)
        request = urllib.request.Request("https://assets.mixkit.co/music/471/471.mp3", headers={"User-Agent": "Mozilla/5.0"})
        TRACK.write_bytes(urllib.request.urlopen(request).read())
    out = ffmpeg("-ss", str(TRACK_DROP - DROP), "-t", str(LENGTH), "-i", str(TRACK), "-ac", "2", "-ar", str(SR), "-f", "f32le", "-").stdout
    return np.frombuffer(out, np.float32).reshape(-1, 2)[:N].astype(float)


def lowpass(x, hz):
    f = np.fft.rfft(x)
    f *= 1 / (1 + (np.fft.rfftfreq(len(x), 1 / SR) / hz) ** 4)
    return np.fft.irfft(f, len(x))


def seconds(d):
    return np.arange(round(d * SR)) / SR


def whoosh(rise, fall, low, high):
    """Noise whose band sweeps up to the peak and falls away after it."""
    n = round((rise + fall) * SR)
    size, hop = 2048, 512
    window = np.hanning(size)
    noise, out = rng.standard_normal((n + size, 2)), np.zeros((n + size, 2))
    freq = np.fft.rfftfreq(size, 1 / SR)[:, None]
    for i in range(0, n, hop):
        u = i / SR / rise
        level = u**2.6 if u < 1 else np.exp(-(u - 1) * rise / fall * 5)
        centre = low * (high / low) ** min(u, 1) * (0.55 if u > 1 else 1)
        band = np.exp(-((np.log2(np.maximum(freq, 1) / centre)) ** 2) / 1.1)
        out[i : i + size] += np.fft.irfft(np.fft.rfft(noise[i : i + size] * window[:, None], axis=0) * band, axis=0) * window[:, None] * level
    out = out[:n] / np.abs(out).max()
    return out * np.minimum(1, np.arange(n)[::-1] / 480)[:, None]


def impact(high=78, low=42, decay=6):
    t = seconds(0.7)
    pitch = low + (high - low) * np.exp(-t * 22)
    body = np.sin(2 * np.pi * np.cumsum(pitch) / SR) * np.exp(-t * decay)
    air = lowpass(rng.standard_normal(len(t)), 900) * np.exp(-t * 30)
    return (body + 1.2 * air) * np.minimum(1, t / 0.004) * np.minimum(1, (t[-1] - t) / 0.05)


def click():
    t = seconds(0.09)
    def tap(at, hz, gain):
        u = np.maximum(t - at, 0)
        return gain * (t >= at) * (np.sin(2 * np.pi * hz * u) * np.exp(-u * 420) + 0.5 * rng.standard_normal(len(t)) * np.exp(-u * 1100))
    return tap(0.001, 2100, 1) + tap(0.058, 2900, 0.5)


def tick():
    t = seconds(0.02)
    return (rng.standard_normal(len(t)) * np.exp(-t * 700) + 0.4 * np.sin(2 * np.pi * rng.uniform(2600, 4200) * t) * np.exp(-t * 350)) * rng.uniform(0.6, 1)


def shimmer():
    t = seconds(1.9)
    out = np.zeros((len(t), 2))
    for hz in (1479.98, 1975.53, 2217.46, 2959.96, 3951.07, 5919.91):
        for side in (0, 1):
            wobble = 1 + 0.5 * np.sin(2 * np.pi * rng.uniform(3, 7) * t + rng.uniform(0, 6.28))
            out[:, side] += np.sin(2 * np.pi * hz * rng.uniform(0.998, 1.002) * t) * wobble * 900 / hz
    return out * (np.minimum(1, t / 0.03) * np.exp(-t * 2.6))[:, None]


def add(mix, sound, at, db, peak=0.0):
    """Place `sound` so its sample at `peak` seconds lands on `at`."""
    sound = sound if sound.ndim == 2 else np.repeat(sound[:, None], 2, 1)
    sound = sound / np.abs(sound).max() * 10 ** (db / 20)
    i = round((at - peak) * SR)
    sound = sound[max(0, -i) :]
    i = max(0, i)
    n = min(len(sound), N - i)
    mix[i : i + n] += sound[:n]


mix = np.zeros((N, 2))
track = music()
mix[: len(track)] += track * 10 ** (-3 / 20)

add(mix, impact(70, 40, 5), 0.10, -9)
for at, rise, fall, db in ((2.402, 0.50, 0.28, -10), (3.370, 0.36, 0.25, -12), (5.305, 0.62, 0.35, -9), (10.043, 0.55, 0.45, -9)):
    add(mix, whoosh(rise, fall, 300, 3800), at, db, peak=rise)
for at in (6.240, 8.175):
    add(mix, impact(), at, -7)
    add(mix, whoosh(0.16, 0.30, 700, 5200), at, -15, peak=0.16)
for at in (2.33, 3.83):
    add(mix, click(), at, -11)
for at in np.arange(4.04, 5.0, 0.032):
    add(mix, tick(), at + rng.uniform(-0.004, 0.004), -31)
add(mix, shimmer(), 10.05, -17)

# Master to -14 LUFS and -1 dBTP. The limiter runs at 4x so inter-sample peaks count; two passes settle the gain.
fade = np.minimum(1, np.arange(N)[::-1] / (0.060 * SR))[:, None]
gain = 0.0
for _ in range(6):
    chain = f"volume={gain:.3f}dB,aresample=192000,alimiter=limit={10 ** (-1.3 / 20):.4f}:attack=2:release=60:level=0,aresample={SR}"
    done = ffmpeg("-f", "f32le", "-ar", str(SR), "-ac", "2", "-i", "-", "-af", chain, "-f", "f32le", "-", data=mix.astype(np.float32).tobytes()).stdout
    master = np.frombuffer(done, np.float32).reshape(-1, 2)
    master = np.vstack([master, np.zeros((max(0, N - len(master)), 2))])[:N] * fade
    ffmpeg("-y", "-f", "f32le", "-ar", str(SR), "-ac", "2", "-i", "-", "-c:a", "pcm_s24le", str(OUT / "sound.wav"), data=master.astype(np.float32).tobytes())
    report = ffmpeg("-i", str(OUT / "sound.wav"), "-af", "ebur128=peak=true", "-f", "null", "-").stderr.decode().split("Summary:")[1]
    loudness, peak = (float(re.search(rf"{key}:\s+(-?[\d.]+)", report)[1]) for key in ("I", "Peak"))
    if abs(loudness + 14) < 0.1:
        break
    gain += -14 - loudness
print(f"master: {loudness} LUFS, {peak} dBTP, {len(master) / SR:.3f} s")
assert abs(loudness + 14) <= 0.2 and peak <= -1 and len(master) == N
