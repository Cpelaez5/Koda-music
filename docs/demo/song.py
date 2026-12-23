"""The songs of the website's demo, made here from nothing: free to publish.

    python docs/demo/song.py web/songs      (needs numpy, Pillow and ffmpeg)
"""
import math
import subprocess
import sys
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

import numpy as np

RATE = 44100
BEAT = TOTAL = 0
rng = np.random.default_rng(7)


def hz(note):
    return 440 * 2 ** ((note - 69) / 12)


def smooth(x, cutoff):
    """A gentle low-pass, done on the whole sound at once."""
    f = np.fft.rfft(x)
    f *= 1 / np.sqrt(1 + (np.fft.rfftfreq(len(x), 1 / RATE) / cutoff) ** 4)
    return np.fft.irfft(f, len(x))


def saw(note, secs, cents=0.0):
    t = np.arange(int(secs * RATE)) / RATE
    f = hz(note) * 2 ** (cents / 1200)
    top = max(1, min(24, int(12000 / f)))
    return sum(np.sin(math.tau * f * k * t + k * 0.7) / k for k in range(1, top + 1)) * 0.6


def shape(x, attack, release):
    n = len(x)
    a, r = int(attack * RATE), int(release * RATE)
    e = np.ones(n)
    e[:a] = np.linspace(0, 1, a)
    e[n - r :] *= np.linspace(1, 0, r)
    return x * e


def put(track, at, sound, gain=1.0, pan=0.0):
    i = int(at * RATE)
    sound = sound[: TOTAL - i]
    track[0, i : i + len(sound)] += sound * gain * math.cos((pan + 1) * math.pi / 4) * 1.41
    track[1, i : i + len(sound)] += sound * gain * math.sin((pan + 1) * math.pi / 4) * 1.41


def echo(track, secs, back, wet):
    out, d = track.copy(), int(secs * RATE)
    for n in range(1, 6):
        side = track[::-1] if n % 2 else track
        out[:, d * n :] += side[:, : TOTAL - d * n] * wet * back ** (n - 1)
    return out


t = np.arange(int(0.34 * RATE)) / RATE
kick = np.sin(math.tau * (47 * t + 7.5 * (1 - np.exp(-t * 32)))) * np.exp(-t * 9) * np.minimum(1, (0.34 - t) * 30)
t = np.arange(int(0.22 * RATE)) / RATE
clap = rng.normal(0, 1, len(t)) * (np.exp(-t * 26) + 0.6 * np.exp(-(((t - 0.012) * 300) ** 2)))
clap = clap - smooth(clap, 900)
t = np.arange(int(0.07 * RATE)) / RATE
hat = rng.normal(0, 1, len(t))
hat = (hat - smooth(hat, 6500)) * np.exp(-t * 70)



def begin(bpm, bars):
    """An empty song: its tracks, and how much the kick pushes the rest down."""
    global BEAT, TOTAL, duck
    BEAT = 60 / bpm
    TOTAL = int(bars * 4 * BEAT * RATE)
    duck = np.ones(TOTAL)
    return [np.zeros((2, TOTAL)) for _ in range(5)]


def push(at, depth, speed=9):
    i = int(at * RATE)
    hole = 1 - depth * np.exp(-np.arange(max(0, min(int(BEAT * RATE), TOTAL - i))) / RATE * speed)
    duck[i : i + len(hole)] = np.minimum(duck[i : i + len(hole)], hole)


def pluck(note, secs, decay, bright=3):
    """Wood and metal: a marimba, a kalimba or a soft key, by its decay."""
    t = np.arange(int(secs * RATE)) / RATE
    f = math.tau * hz(note) * t
    return (np.sin(f) + 0.45 * np.sin(2 * f) * np.exp(-t * 9) + 0.3 * np.sin(bright * 1.32 * f) * np.exp(-t * 30)) * np.exp(-t * decay) * np.minimum(1, t * 400) * np.minimum(1, (secs - t) * 60)


def shaker(secs, cutoff):
    x = rng.normal(0, 1, int(secs * RATE))
    return shape((x - smooth(x, cutoff)), secs * 0.35, secs * 0.6)


def marea():
    pads, bass, lead, drums, kicks = begin(112, 32)
    BARS = 32
    # Am9, Fmaj9, C, G: four bars, going round.
    CHORDS = [(45, [57, 64, 67, 71, 72]), (41, [57, 60, 64, 67, 72]), (48, [55, 60, 64, 67, 74]), (43, [55, 59, 62, 67, 74])]
    ARP = [0, 2, 4, 1, 3, 2, 4, 3]
    for bar in range(BARS):
        at = bar * 4 * BEAT
        low, chord = CHORDS[bar % 4]
        full = bar >= 8 and not 20 <= bar < 22
        for i, note in enumerate(chord):
            voice = sum(shape(saw(note, 4 * BEAT + 0.25, c), 0.12, 0.3) for c in (-9, 0, 8))
            put(pads, at, smooth(voice, 700 + 50 * min(bar, 24)), 0.05, (i - 2) * 0.35)
        for s in range(16):
            when = at + s * BEAT / 4
            if bar >= 4 and s % 2 == 0:
                note = chord[ARP[(s // 2 + bar) % 8]] + 12
                put(lead, when, smooth(shape(saw(note, 0.2), 0.004, 0.15), 1700 + 90 * min(bar, 24)), 0.13, 0.5 if s % 4 else -0.5)
            if full and s not in (0, 4, 8, 12) and s % 2 == 0:
                put(bass, when, smooth(shape(saw(low - 12 + 12 * (s % 8 == 6), 0.2), 0.004, 0.06), 420), 0.42)
            if bar >= 6 and s % 4 == 2:
                put(drums, when, hat, 0.13, 0.15)
            if full and s % 2:
                put(drums, when, hat, 0.045, -0.25)
        if bar < 8:
            put(bass, at, smooth(shape(saw(low - 12, 4 * BEAT), 0.05, 0.4), 200), 0.3)
        for beat in range(4):
            when = at + beat * BEAT
            if bar >= 4 and not 20 <= bar < 22:
                put(kicks, when, kick, 0.72)
                push(when, 0.62)
            if full and beat % 2:
                put(drums, when, clap, 0.13)

    return pads * duck + bass * duck + echo(lead, BEAT * 0.75, 0.5, 0.36) * (0.5 + 0.5 * duck) + drums + kicks


def house():
    """Pista dos: 124 beats, stabs off the beat and a round bass."""
    pads, bass, lead, drums, kicks = begin(124, 34)
    chords = [(36, [60, 63, 67, 70, 74]), (41, [60, 63, 65, 68, 72]), (44, [60, 63, 67, 68, 72]), (43, [59, 62, 65, 67, 74])]
    groove = [0, None, 0, 12, None, 0, None, 10, 0, None, 12, None, 0, 7, None, 10]
    for bar in range(34):
        at = bar * 4 * BEAT
        low, chord = chords[bar // 2 % 4]
        gap = 16 <= bar < 18
        full = bar >= 4 and not gap
        for s in range(16):
            when = at + s * BEAT / 4 + (0.014 if s % 2 else 0)
            if s in (3, 6, 11, 14) and bar >= 2:
                for i, note in enumerate(chord):
                    put(lead, when, smooth(shape(saw(note, 0.17, 6 * (i - 2)), 0.003, 0.12), 900 + 80 * min(bar, 26)), 0.12, (i - 2) * 0.35)
            if full and groove[s] is not None:
                put(bass, when, smooth(shape(saw(low + groove[s], 0.16), 0.004, 0.05), 340), 0.62)
            if s % 4 == 2:
                put(drums, when, shape(np.tile(hat, 1), 0.001, 0.02), 0.2, 0.1)
                if full:
                    put(drums, when, shaker(0.16, 7000), 0.1, -0.2)
            if full and s % 2:
                put(drums, when, hat, 0.05, 0.35)
        for i, note in enumerate(chord[:4]):
            put(pads, at, smooth(shape(saw(note - 12, 4 * BEAT + 0.1, 5), 0.2, 0.3), 480), 0.035, (i - 1.5) * 0.4)
        if bar >= 18:
            for k, step in enumerate((0, 3, 6, 10, 12)):
                put(lead, at + step * BEAT / 4, pluck(chord[(k * 2 + bar) % 5] + 12, 0.5, 7), 0.16, 0.5 if k % 2 else -0.5)
        for beat in range(4):
            if not gap:
                put(kicks, at + beat * BEAT, kick, 0.8)
                push(at + beat * BEAT, 0.7)
            if full and beat % 2:
                put(drums, at + beat * BEAT, clap, 0.15)
    return (pads + bass) * duck + echo(lead, BEAT * 0.75, 0.4, 0.26) * (0.4 + 0.6 * duck) + drums + kicks


def neon():
    """Neón de invierno: half-time at 140, with a bass that talks."""
    pads, bass, lead, drums, kicks = begin(140, 38)
    chords = [(33, [57, 60, 64, 69]), (33, [57, 60, 64, 71]), (29, [57, 60, 65, 69]), (31, [55, 59, 62, 67])]
    speech = [[3, 3, 6, 2], [4, 1.5, 6, 6], [3, 6, 3, 8], [2, 4, 6, 3]]
    boom = np.concatenate([kick, np.zeros(400)])
    for bar in range(38):
        at = bar * 4 * BEAT
        low, chord = chords[bar // 2 % 4]
        drop = 8 <= bar < 20 or bar >= 24
        for i, note in enumerate(chord):
            put(pads, at, smooth(sum(shape(saw(note, 4 * BEAT + 0.2, c), 0.15, 0.3) for c in (-11, 0, 9)), 900 if drop else 500 + 170 * (bar % 24)), 0.045, (i - 1.5) * 0.45)
        for s in range(16):
            if s % 2 == 0:
                put(lead, at + s * BEAT / 4, pluck(chord[(s // 2 * 3 + bar) % 4] + 12, 0.4, 9, 4), 0.11 if drop else 0.17, 0.6 if s % 4 else -0.6)
            if drop and s % 2 == 0:
                put(drums, at + s * BEAT / 4, hat, 0.09, 0.2)
        if drop:
            t = np.arange(int(4 * BEAT * RATE)) / RATE
            raw = saw(low, 4 * BEAT) + saw(low, 4 * BEAT, 14) + 0.7 * np.sign(np.sin(math.tau * hz(low) * t))
            dark, bright = smooth(raw, 130), smooth(raw, 1500)
            speed = np.repeat([v / (2 * BEAT) for v in speech[bar % 4]], len(t) // 4 + 1)[: len(t)]
            mouth = (0.5 - 0.5 * np.cos(math.tau * np.cumsum(speed) / RATE)) ** 1.6
            put(bass, at, shape(np.tanh((dark * (1 - mouth) + bright * mouth) * 1.4), 0.004, 0.03), 0.42)
            put(bass, at, shape(np.sin(math.tau * hz(low) * t), 0.01, 0.03), 0.3)
            for when in (0, 2.5) if bar % 2 else (0, 0.75, 2.75):
                put(kicks, at + when * BEAT, boom, 0.85)
                push(at + when * BEAT, 0.75, 11)
            put(drums, at + 2 * BEAT, clap, 0.34)
            push(at + 2 * BEAT, 0.5, 14)
        elif bar in (6, 7, 22, 23):
            for s in range(8 if bar % 2 == 0 else 16):
                put(drums, at + s * 4 * BEAT / (8 if bar % 2 == 0 else 16), clap, 0.04 + 0.01 * s)
    return pads * duck + bass * duck + echo(lead, BEAT * 0.75, 0.55, 0.4) * (0.4 + 0.6 * duck) + drums + kicks


def tropic():
    """Trópico: 104 beats, wooden melodies and a bass that answers the drums."""
    pads, bass, lead, drums, kicks = begin(104, 28)
    chords = [(41, [57, 60, 64, 67]), (43, [59, 62, 65, 69]), (40, [55, 59, 62, 67]), (45, [57, 60, 64, 71])]
    melody = [(0, 0), (3, 2), (6, 3), (8, 1), (11, 2), (14, 3)]
    answer = [(0, 0), (2, 1), (5, 3), (7, 2), (10, 1), (12, 0)]
    for bar in range(28):
        at = bar * 4 * BEAT
        low, chord = chords[bar % 4]
        full = bar >= 4 and bar not in (14, 15)
        for i, note in enumerate(chord):
            put(pads, at, smooth(shape(saw(note, 4 * BEAT + 0.2, 4 * (i - 1)), 0.2, 0.4), 620), 0.04, (i - 1.5) * 0.4)
            if bar >= 2:
                for s in (4, 7, 12, 15):
                    put(lead, at + s * BEAT / 4, pluck(note + 12, 0.25, 16), 0.06, (i - 1.5) * 0.4)
        for step, k in melody if bar % 2 == 0 else answer:
            put(lead, at + step * BEAT / 4, pluck(chord[k] + (24 if bar % 4 == 3 else 12), 0.8, 6), 0.2, 0.35 if step % 4 else -0.35)
        for s in range(16):
            put(drums, at + s * BEAT / 4 + (0.012 if s % 2 else 0), shaker(0.09, 5200), 0.07 if s % 4 == 2 else 0.035, 0.3)
        if full:
            for s, up in ((0, 0), (3, 0), (6, 12), (10, 7), (11, 0), (14, 12)):
                t = np.arange(int(0.42 * RATE)) / RATE
                f = hz(low + up) * (1 + 0.5 * np.exp(-t * 45))
                put(bass, at + s * BEAT / 4, np.sin(math.tau * np.cumsum(f) / RATE) * np.exp(-t * 6) * np.minimum(1, (0.42 - t) * 40), 0.62)
            for s in (0, 4, 8, 12):
                put(kicks, at + s * BEAT / 4, kick, 0.5)
                push(at + s * BEAT / 4, 0.35)
            for s in (3, 6, 11, 14):
                put(drums, at + s * BEAT / 4, pluck(86 if s % 2 else 81, 0.07, 45, 5), 0.17, -0.3)
            put(drums, at + 3 * BEAT, clap, 0.13)
    return (pads + bass) * duck + echo(lead, BEAT * 0.75, 0.35, 0.22) + drums + kicks


# file, how it is made, title, artist, and the cover it borrows from the demo library
SONGS = [("faro", marea, "Faro encendido", "Marea Alta", 0), ("pista", house, "Pista dos", "Club Ámbar", 4),
         ("neon", neon, "Neón de invierno", "Violeta Norte", 1), ("tropico", tropic, "Trópico", "Palma Roja", 8)]


def make(n, folder):
    name, compose, title, artist, album = SONGS[n]
    mix = compose()
    mix = np.tanh(mix / np.abs(mix).max() * 1.9)
    mix *= min(0.17 / np.sqrt((mix**2).mean()), 0.92)
    fade = int(0.02 * RATE)
    mix[:, :fade] *= np.linspace(0, 1, fade)
    end = int(2.2 * RATE)
    mix[:, -end:] *= np.linspace(1, 0, end) ** 1.5
    pcm = (np.clip(mix, -0.97, 0.97).T * 32767).astype("<i2").tobytes()
    subprocess.run(["ffmpeg", "-y", "-loglevel", "error", "-f", "s16le", "-ar", str(RATE), "-ac", "2", "-i", "-", "-b:a", "128k", "-metadata", f"title={title}", "-metadata", f"artist={artist}", str(folder / f"{name}.mp3")], input=pcm, check=True)
    from library import ALBUMS, cover
    cover(ALBUMS[album][5], ALBUMS[album][4], album).resize((640, 640)).save(folder / f"{name}.webp", quality=84, method=6)
    return name, round(TOTAL / RATE, 1), round(float(np.sqrt((mix**2).mean())), 3), round(float(np.abs(mix).max()), 2)


if __name__ == "__main__":
    to = Path(sys.argv[1])
    to.mkdir(parents=True, exist_ok=True)
    with ProcessPoolExecutor(4) as pool:
        for done in pool.map(make, range(len(SONGS)), [to] * len(SONGS)):
            print(*done)
