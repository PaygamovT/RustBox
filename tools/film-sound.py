"""The sound of the film: python tools/film-sound.py target/film/en.json target/film/en.wav

Everything is made here, so nobody's rights are needed. The music is what plays on the computer in
the film: it changes with "next" and gets louder with the finger on the phone's volume slider.
Needs numpy."""
import json
import sys
import wave

import numpy as np

RATE = 48000
film = json.load(open(sys.argv[1], encoding="utf8"))
LENGTH = film["length"]
N = int(LENGTH * RATE)
rng = np.random.default_rng(5)
music, effects, room = np.zeros((N, 2)), np.zeros((N, 2)), np.zeros((N, 2))


def seconds(d):
    return np.arange(int(d * RATE)) / RATE


def put(bus, start, sound, gain=1.0, pan=0.0):
    """Mix a mono sound into a stereo bus; `pan` from -1 to 1."""
    i = int(start * RATE)
    sound = sound[: max(0, N - i)]
    left, right = np.cos((pan + 1) * np.pi / 4), np.sin((pan + 1) * np.pi / 4)
    bus[i : i + len(sound), 0] += sound * gain * left
    bus[i : i + len(sound), 1] += sound * gain * right


def fft_filter(x, low=0.0, high=None, soft=0.25):
    """Keep the band from `low` to `high` Hz, with soft edges (`soft` in octaves)."""
    f = np.fft.rfftfreq(len(x), 1 / RATE)
    f[0] = 1e-3
    gain = np.ones_like(f)
    if low:
        gain *= 1 / (1 + (low / f) ** (2 / soft))
    if high:
        gain *= 1 / (1 + (f / high) ** (2 / soft))
    return np.fft.irfft(np.fft.rfft(x, axis=0) * (gain if x.ndim == 1 else gain[:, None]), len(x), axis=0)


def hz(note):
    return 440 * 2 ** ((note - 69) / 12)


# ---- instruments


def keys(note, d, bright=1.0):
    """An electric piano: a sine whose overtones fade fast."""
    t = seconds(d + 0.6)
    f = hz(note)
    tine = 0.35 * bright * np.exp(-t * 7) * np.sin(2 * np.pi * f * 3 * t)
    body = np.sin(2 * np.pi * f * t + (1.1 * bright * np.exp(-t * 3.2)) * np.sin(2 * np.pi * f * t) + tine)
    env = np.minimum(t / 0.006, 1) * np.exp(-t * 1.25) * np.clip((d + 0.6 - t) / 0.6, 0, 1)
    return body * env


def pad(note, d):
    """Slow strings: three detuned saws without their edge."""
    t = seconds(d + 0.9)
    x = sum(2 * ((hz(note) * k * t + p) % 1) - 1 for k, p in ((0.997, 0.1), (1.0, 0.45), (1.0035, 0.8))) / 3
    env = np.minimum(t / 0.5, 1) ** 1.5 * np.clip((d + 0.9 - t) / 0.9, 0, 1) ** 1.5
    return fft_filter(x, 160, 1900, 0.7) * env


def pluck(note, d=0.5):
    t = seconds(d)
    f = hz(note)
    overtones = ((1, 1.0, 0), (2, 0.55, 9), (3, 0.34, 14), (4, 0.2, 20), (6, 0.12, 30), (8, 0.06, 42))
    x = sum(a * np.sin(2 * np.pi * f * k * t) * np.exp(-t * fade) for k, a, fade in overtones)
    return x * np.minimum(t / 0.003, 1) * np.exp(-t * 7.5)


def bass(note, d):
    t = seconds(d)
    f = hz(note)
    x = np.tanh(1.5 * (np.sin(2 * np.pi * f * t) + 0.25 * np.sin(4 * np.pi * f * t)))
    return x * np.minimum(t / 0.012, 1) * np.clip((d - t) / 0.06, 0, 1) * np.exp(-t * 0.9)


def kick():
    t = seconds(0.32)
    return np.sin(2 * np.pi * (46 * t + 9.5 * (1 - np.exp(-t * 32)) / 3.2)) * np.exp(-t * 11) * np.minimum(t / 0.002, 1)


def noise(d):
    return rng.standard_normal(int(d * RATE))


def hat(d=0.05):
    t = seconds(d + 0.05)
    return fft_filter(noise(d + 0.05)[: len(t)], 7000, 15000) * np.exp(-t / d * 2.4)


def snap():
    t = seconds(0.22)
    x = fft_filter(noise(0.22), 900, 6500, 0.5)
    bursts = sum(np.where(t >= s, np.exp(-(t - s) * 95), 0) for s in (0, 0.011, 0.021)) + 1.2 * np.where(t >= 0.03, np.exp(-(t - 0.03) * 24), 0)
    return x * bursts * 0.5


# ---- music: two songs, each as long as it plays in the film

switch, end = film["next"] + 0.03, film["end"] + 0.35


def first_song(start, stop):
    """Quiet: chords, a bass, brushes."""
    bar = 60 / 92 * 4
    chords = [(38, [57, 60, 64, 65]), (43, [55, 59, 64, 65]), (36, [55, 59, 62, 64]), (45, [55, 60, 64, 67])]
    k = 0
    while start + k * bar < stop:
        at, (low, notes) = start + k * bar, chords[k % 4]
        for i, n in enumerate(notes):
            put(music, at + i * 0.016, keys(n, bar * 0.95), 0.17, -0.3 + 0.2 * i)
            put(music, at + bar * 0.625 + i * 0.01, keys(n, bar * 0.3, 0.6), 0.06, 0.3 - 0.2 * i)
        put(music, at, bass(low, bar * 0.55), 0.12)
        put(music, at + bar * 0.625, bass(low, bar * 0.3), 0.09)
        for b in range(8):
            put(music, at + b * bar / 8, hat(0.05), 0.07 if b % 2 else 0.04, 0.25)
        put(music, at, kick(), 0.2)
        put(music, at + bar / 2, kick(), 0.16)
        k += 1


def second_song(start, stop):
    """Brighter: a line of plucked notes over a steady beat; twelve bars, then the last chord."""
    bars = 12
    bar = (stop - start) / bars
    step = bar / 16
    chords = [(41, [60, 64, 65, 69]), (43, [59, 62, 67, 71]), (40, [59, 62, 64, 67]), (45, [60, 64, 67, 71])]
    line = [0, 2, 3, 1, 4, 2, 5, 3, 0, 2, 4, 1, 5, 3, 4, 2]
    for k in range(bars):
        at, (low, notes) = start + k * bar, chords[k % 4]
        ladder = notes + [notes[0] + 12, notes[1] + 12]
        for i, n in enumerate(notes):
            put(music, at, pad(n, bar), 0.2, (-0.7, 0.5, -0.4, 0.7)[i])
        for s in range(16):
            if k < 1 and s % 2:
                continue
            put(music, at + s * step + (0.012 if s % 2 else 0), pluck(ladder[line[(s + 5 * (k % 2)) % 16]] + (12 if k % 4 == 3 and s > 11 else 0)), 0.15 if s % 4 else 0.19, 0.55 * np.sin(s * 1.7 + k))
        for s, d in ((0, 3), (3, 2.5), (6, 2), (10, 3), (14, 1.8)):
            put(music, at + s * step, bass(low - (12 if low > 43 else 0) + 12 * (s == 14), d * step), 0.115)
        for b in range(4):
            if k >= 1:
                put(music, at + b * bar / 4, kick(), 0.24)
            put(music, at + (b + 0.5) * bar / 4, hat(0.07), 0.1, 0.3)
            if k >= 2:
                put(music, at + (b + 0.25) * bar / 4, hat(0.03), 0.05, -0.3)
                put(music, at + (b + 0.75) * bar / 4 + 0.01, hat(0.03), 0.06, -0.2)
                if b % 2:
                    put(music, at + b * bar / 4, snap(), 0.2, 0.05)


first_song(film["wake"], switch)
music[int(switch * RATE) :] = 0
fade = int(0.03 * RATE)
music[int(switch * RATE) - fade : int(switch * RATE)] *= np.linspace(1, 0, fade)[:, None]
second_song(switch, end)
stop = int(end * RATE)
music[stop:] *= np.exp(-np.arange(N - stop) / RATE * 9)[:, None]
for i, n in enumerate([41, 53, 57, 60, 64, 67, 72]):
    put(music, end, keys(n, 3.9, 0.8), 0.2 if i else 0.2, (-0.5, 0.4, -0.2, 0.2, -0.4, 0.5, 0)[i])
    put(music, end, pad(n, 2.6), 0.08, (0.5, -0.4, 0.2, -0.2, 0.4, -0.5, 0)[i])
put(music, end, kick(), 0.5)

# the volume that the finger sets; the end card is no longer the computer's sound
points = np.array([[t, v] for t, v, _ in film["volume"]])
level = np.interp(np.arange(N) / RATE, points[:, 0], points[:, 1]) / 100
smooth = int(0.03 * RATE)
level = np.convolve(np.pad(level, smooth, mode="edge"), np.ones(smooth) / smooth, mode="same")[smooth:-smooth]
music *= (level**1.15)[:, None]

# ---- effects: each one has a cause in the picture


def tap(low=170):
    t = seconds(0.09)
    return np.sin(2 * np.pi * (low * t + 2.2 * (1 - np.exp(-t * 90)))) * np.exp(-t * 60) + 0.3 * fft_filter(noise(0.09), 1500, 5000) * np.exp(-t * 420)


def sweep(d, low, high):
    """Air: noise whose band rises and falls."""
    t = seconds(d)
    x = noise(d)[: len(t)]
    parts = np.linspace(0, 1, 9)
    shape = np.sin(np.pi * t / d) ** 1.6
    out = np.zeros_like(t)
    for k, p in enumerate(parts):
        centre = low * (high / low) ** (1 - abs(2 * p - 1))
        out += fft_filter(x, centre * 0.7, centre * 1.4, 0.5) * np.exp(-(((t / d - p) * 9) ** 2))
    return out * shape


def click():
    t = seconds(0.03)
    return fft_filter(noise(0.03), 1800, 7000) * np.exp(-t * 330)


for i, at in enumerate(film["taps"]):
    put(effects, at + 0.02, tap((165, 178, 158)[i % 3]), 0.34, 0.2)
for at, d in film["slides"]:
    put(effects, at, tap(150), 0.12, 0.2)
    if d < 0.4:
        put(effects, at, sweep(0.34, 500, 2300), 0.16, 0.3)
for i, (at, d) in enumerate(film["moves"]):
    put(effects, at - 0.04, sweep(d + 0.12, (220, 260, 200)[i % 3], (900, 1150, 780)[i % 3]), 0.15, (-0.2, 0.2)[i % 2])
for at in film["clicks"]:
    put(effects, at + 0.01, click(), 0.3, -0.3)
    put(effects, at + 0.09, click(), 0.17, -0.3)
# the widget lands on the page
t = seconds(0.12)
put(effects, film["clicks"][0] + 0.06, np.sin(2 * np.pi * (310 * t + 2100 * t**2)) * np.exp(-t * 34), 0.2, -0.1)
# the fan of a computer that builds
t = seconds(5.9)
fan = fft_filter(noise(5.9), 180, 900, 0.8) * np.interp(t, [0, 1.6, 4.6, 5.9], [0, 1, 1, 0]) ** 1.5
put(effects, 13.0, fan, 0.05, -0.4)

# ---- a room around it all, and the level


def reverb(x, d=1.5):
    t = seconds(d)
    impulse = np.stack([rng.standard_normal(len(t)), rng.standard_normal(len(t))], 1) * np.exp(-t * 4.4)[:, None]
    impulse = fft_filter(impulse, 250, 5200, 0.8)
    size = 2 ** int(np.ceil(np.log2(len(x) + len(t))))
    wet = np.fft.irfft(np.fft.rfft(x, size, axis=0) * np.fft.rfft(impulse, size, axis=0), size, axis=0)[: len(x)]
    return wet / np.sqrt((impulse**2).sum(0).mean())


mix = music + 0.16 * reverb(music) + effects + 0.10 * reverb(effects)
mix = fft_filter(mix, 32, 17000)
tail = int(0.8 * RATE)
mix[-tail:] *= np.linspace(1, 0, tail)[:, None] ** 1.5
mix /= np.abs(mix).max()
mix = np.tanh(1.35 * mix) / np.tanh(1.35) * 0.84
with wave.open(sys.argv[2], "wb") as f:
    f.setnchannels(2)
    f.setsampwidth(2)
    f.setframerate(RATE)
    f.writeframes((mix * 32767).astype("<i2").tobytes())
print(f"{sys.argv[2]}: {LENGTH} s, peak {20 * np.log10(np.abs(mix).max()):.1f} dB")
