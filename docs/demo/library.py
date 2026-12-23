"""Makes Koda's demo library: songs, covers and lyrics that belong to nobody else, for screenshots.

    python docs/demo/library.py <folder>      (needs numpy, Pillow and ffmpeg)
"""
import math, random, subprocess, sys, time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw

RATE = 44100
# artist, album, year, genre, palette, cover, bpm, root note, titles
ALBUMS = [
    ("Marea Alta", "Litoral", 2025, "Indie", ("#0b3954", "#ff7a59", "#ffd9a0"), "sun", 104, 45, ["Faro encendido", "Sal en la ventana", "Muelle 9", "Bajamar"]),
    ("Violeta Norte", "Jardín eléctrico", 2026, "Electrónica", ("#1b0f3b", "#ff4fa3", "#7de2ff"), "discs", 122, 41, ["Neón de invierno", "Polen", "Raíces de cobre", "Invernadero"]),
    ("Kilómetro Cero", "Ruta nocturna", 2024, "Synthwave", ("#120d24", "#f6416c", "#ffb84d"), "road", 98, 43, ["Peaje", "Luces largas", "Área de servicio", "Última salida"]),
    ("Ciervo Azul", "Bosque abierto", 2023, "Folk", ("#10312b", "#e8c07d", "#5fb49c"), "hills", 86, 48, ["Claro del bosque", "Musgo", "Leña", "Río arriba"]),
    ("Club Ámbar", "Pista dos", 2026, "House", ("#2b0d06", "#ff9f1c", "#fff1d0"), "arcs", 124, 38, ["Sudor y neón", "Pista dos", "Cabina", "Cierre a las seis"]),
    ("Lina Solar", "Mediodía", 2025, "Pop", ("#f25f3a", "#ffe28a", "#23395b"), "rays", 112, 50, ["Mediodía", "Helado de mango", "Sombra corta", "Siesta"]),
    ("Órbita Lenta", "Satélites", 2022, "Ambient", ("#05070f", "#8fb8ff", "#e9efff"), "rings", 72, 40, ["Apogeo", "Señal débil", "Cara oculta", "Reentrada"]),
    ("Los Andenes", "Último tren", 2024, "Rock", ("#ddd3c2", "#b3261e", "#1d1d22"), "bars", 132, 40, ["Último tren", "Andén 4", "Billete de vuelta", "Vía muerta"]),
    ("Palma Roja", "Trópico", 2026, "Afrobeat", ("#073b2b", "#f94144", "#f9c74f"), "leaves", 108, 45, ["Trópico", "Lluvia de las tres", "Patio", "Guayaba"]),
    ("Nube Cobre", "Mapas de humo", 2023, "Lo-fi", ("#3a2a2d", "#d98e73", "#f3dcc7"), "flow", 78, 43, ["Mapas de humo", "Café frío", "Ventana al patio", "Tinta"]),
]
LYRICS = """Dejé la luz encendida
por si vuelves a pasar
La noche viene tranquila
y el mar no quiere hablar
Cuento las olas despacio
una por cada ciudad
donde dijimos mañana
y mañana es un lugar
Faro encendido
dime que sí
todo el camino
termina aquí
Guardo tu nombre en la arena
lejos de donde rompe el mar
Si la marea lo encuentra
lo volveré a dibujar""".splitlines()
LISTS = {"Domingo sin prisa": (3, 9, 6), "Para conducir": (2, 7, 0), "Viernes": (4, 1, 8), "Concentración": (6, 9)}


def rgb(code):
    return tuple(int(code[i : i + 2], 16) for i in (1, 3, 5))


def cover(kind, palette, seed, side=1000):
    n, rnd = side * 2, random.Random(seed)
    a, b, c = map(rgb, palette)
    y = np.linspace(0, 1, n)[:, None, None]
    lift = np.array([min(255, v + 34) for v in a])
    image = Image.fromarray((np.array(a) * (1 - y) + lift * y).repeat(n, 1).astype("uint8"))
    d = ImageDraw.Draw(image, "RGBA")

    def ring(x, y, r, color, width=0):
        box = (x - r, y - r, x + r, y + r)
        d.ellipse(box, outline=color, width=width) if width else d.ellipse(box, fill=color)

    if kind == "sun":
        ring(n * 0.5, n * 0.46, n * 0.27, b)
        for i in range(9):
            top = n * (0.5 + i * 0.055)
            d.rectangle((0, top, n, top + n * (0.012 + i * 0.0042)), fill=a)
        d.line([(x, n * 0.86 + math.sin(x / n * 9) * n * 0.012) for x in range(0, n, 8)], fill=c, width=n // 130)
    elif kind == "discs":
        for x, y_, r, color in ((0.36, 0.4, 0.27, b), (0.63, 0.45, 0.24, c), (0.49, 0.68, 0.21, (255, 255, 255))):
            ring(n * x, n * y_, n * r, (*color, 176))
    elif kind == "road":
        ring(n * 0.5, n * 0.4, n * 0.2, c)
        d.rectangle((0, n * 0.52, n, n), fill=a)
        for i in range(-9, 10):
            d.line((n * (0.5 + i * 0.03), n * 0.52, n * (0.5 + i * 0.3), n), fill=b, width=n // 260)
        for i in range(9):
            y_ = n * (0.52 + 0.48 * (i / 8) ** 2.1)
            d.line((0, y_, n, y_), fill=b, width=n // 260)
    elif kind == "hills":
        ring(n * 0.68, n * 0.3, n * 0.11, b)
        for i in range(4):
            mix = tuple(round(c[k] * (1 - i / 4) + a[k] * i / 4) for k in range(3))
            tops = [(x, n * (0.5 + i * 0.12) + math.sin(x / n * (4 + i) + i * 2) * n * 0.06 + math.sin(x / n * 11 + i) * n * 0.018) for x in range(0, n + 9, 8)]
            d.polygon([(0, n), *tops, (n, n)], fill=mix)
    elif kind == "arcs":
        for i in range(7):
            ring(0, n, n * (0.95 - i * 0.13), b if i % 2 == 0 else a)
        ring(n * 0.78, n * 0.22, n * 0.1, c)
    elif kind == "rays":
        for i in range(0, 48, 2):
            t = [math.tau * (i + k) / 48 for k in (0, 1)]
            d.polygon([(n / 2, n * 0.62), *((n / 2 + math.cos(v) * n * 1.4, n * 0.62 + math.sin(v) * n * 1.4) for v in t)], fill=(*b, 235))
        ring(n * 0.5, n * 0.62, n * 0.2, c)
    elif kind == "rings":
        for i in range(8):
            ring(n * 0.5, n * 0.5, n * (0.1 + i * 0.075), (*b, 235 - i * 25), n // 300)
            t = rnd.random() * math.tau
            r = n * (0.1 + i * 0.075)
            ring(n * 0.5 + math.cos(t) * r, n * 0.5 + math.sin(t) * r, n * (0.008 + rnd.random() * 0.02), c)
        ring(n * 0.5, n * 0.5, n * 0.045, c)
    elif kind == "bars":
        for i in range(12):
            h = n * (0.22 + 0.5 * abs(math.sin(i * 0.62 + 0.4)))
            d.rectangle((n * (0.08 + i * 0.07), n * 0.86 - h, n * (0.125 + i * 0.07), n * 0.86), fill=b if i == 7 else c)
    elif kind == "leaves":
        for i in range(11):
            leaf = Image.new("L", (n, n))
            ImageDraw.Draw(leaf).ellipse((n * 0.44, n * 0.08, n * 0.56, n * 0.56), fill=255)
            leaf = leaf.rotate(i * 360 / 11, center=(n / 2, n * 0.56), resample=Image.BICUBIC)
            image.paste(c if i % 3 == 0 else b if i % 3 == 1 else tuple(min(255, v + 70) for v in a), mask=leaf)
    elif kind == "flow":
        for i in range(30):
            points = [(x, n * (0.06 + i * 0.031) + math.sin(x / n * 5 + i * 0.22) * n * 0.05 * math.sin(i / 30 * math.pi)) for x in range(0, n + 9, 8)]
            d.line(points, fill=c if i % 5 == 2 else b, width=n // (150 if i % 5 == 2 else 260))
    image = image.resize((side, side), Image.LANCZOS)
    grain = np.random.default_rng(seed).normal(0, 5, (side, side, 1))
    return Image.fromarray(np.clip(np.asarray(image) + grain, 0, 255).astype("uint8"))


def loop(bpm, root, seed):
    """Eight bars with drums, bass and chords: enough for the visual scenes to have something to follow."""
    rng = np.random.default_rng(seed)
    beat = 60 / bpm
    total = int(beat * 32 * RATE)
    out = np.zeros(total)
    hz = lambda note: 440 * 2 ** ((note - 69) / 12)

    def add(at, sound):
        start = int(at * RATE)
        sound = sound[: total - start]
        out[start : start + len(sound)] += sound

    def tone(note, secs, shape, decay):
        t = np.arange(int(secs * RATE)) / RATE
        wave = sum(np.sin(math.tau * hz(note) * k * t) / k**shape for k in range(1, 7))
        return wave * np.exp(-t * decay) * np.minimum(1, t * 200) * np.minimum(1, (secs - t) * 40)

    t = np.arange(int(0.32 * RATE)) / RATE
    kick = np.sin(math.tau * (48 * t + 9 * (1 - np.exp(-t * 28)))) * np.exp(-t * 11)
    t = np.arange(int(0.18 * RATE)) / RATE
    snare = (rng.normal(0, 0.5, len(t)) + 0.5 * np.sin(math.tau * 190 * t)) * np.exp(-t * 24)
    t = np.arange(int(0.05 * RATE)) / RATE
    hat = np.diff(rng.normal(0, 0.3, len(t) + 1)) * np.exp(-t * 90)
    chords = [[0, 3, 7, 10], [-4, 0, 3, 7], [3, 7, 10, 14], [-2, 2, 5, 10]]
    for b in range(32):
        at = b * beat
        if b % 2 == 0 or bpm > 118:
            add(at, kick * 0.9)
        if b % 2 == 1:
            add(at, snare * 0.45)
        for h in range(2):
            add(at + h * beat / 2, hat * (0.35 if h else 0.2))
        chord = chords[(b // 4 + seed) % 4]
        for h in range(2):
            add(at + h * beat / 2, tone(root + chord[0] - 12 * (h == 0), beat * 0.45, 1.2, 5) * 0.32)
        if b % 4 == 0:
            for note in chord:
                add(at, tone(root + 24 + note, beat * 3.9, 2, 0.7) * 0.11)
        add(at + beat / 2, tone(root + 36 + chord[int(rng.integers(4))], beat, 2.4, 6) * 0.16)
    return (out / np.abs(out).max() * 0.8 * 32767).astype("<i2")


def make(folder):
    songs = []
    jobs = []
    for i, (artist, album, year, genre, palette, kind, bpm, root, titles) in enumerate(ALBUMS):
        place = folder / artist / album
        place.mkdir(parents=True, exist_ok=True)
        cover(kind, palette, i).save(place / "cover.jpg", quality=92)
        for k, title in enumerate(titles):
            file = place / f"{k + 1:02} {title}.mp3"
            secs = 150 + (i * 37 + k * 53) % 95
            songs.append(dict(file=file, title=title, artist=artist, album=album, genre=genre, secs=secs))
            jobs.append((file, bpm + k * 2, root + k, i * 7 + k, secs, place / "cover.jpg", title, artist, album, year, genre, k + 1))

    def render(job):
        file, bpm, root, seed, secs, art, title, artist, album, year, genre, number = job
        tags = dict(title=title, artist=artist, album=album, album_artist=artist, date=year, genre=genre, track=number)
        subprocess.run(
            ["ffmpeg", "-y", "-loglevel", "error", "-stream_loop", "-1", "-f", "s16le", "-ar", str(RATE), "-ac", "1", "-i", str(file.with_suffix(".raw")), "-i", str(art),
             "-t", str(secs), "-map", "0:a", "-map", "1:v", "-c:v", "copy", "-disposition:v", "attached_pic", "-b:a", "128k", "-id3v2_version", "3",
             *(x for k, v in tags.items() for x in ("-metadata", f"{k}={v}")), str(file)], check=True)
        file.with_suffix(".raw").unlink()

    for job in jobs:
        job[0].with_suffix(".raw").write_bytes(loop(job[1], job[2], job[3]).tobytes())
    with ThreadPoolExecutor(4) as pool:
        list(pool.map(render, jobs))
    stamp = lambda s: f"{int(s // 60):02}:{s % 60:05.2f}"
    lines = []
    at = 6.0
    for n, line in enumerate(LYRICS * 2):
        lines.append(f"[{stamp(at)}]{line}")
        at += 3.6 if n % 4 != 3 else 5.0
    songs[0]["file"].with_suffix(".lrc").write_text("\n".join(lines), encoding="utf-8")
    return songs


if __name__ == "__main__":
    began = time.time()
    done = make(Path(sys.argv[1]))
    print(len(done), "songs in", round(time.time() - began), "s")
