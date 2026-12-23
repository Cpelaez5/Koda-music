"""Frames captures of Koda for the README and the website's preview: a soft light of Koda's own
colour, windows and phones with round corners that never eat into the capture.

    python docs/demo/frame.py <folder with web/img captures> <output folder>
"""
import sys
from pathlib import Path

from PIL import Image, ImageDraw, ImageFilter

SIDE = 2000
INK = (14, 14, 17)


def rounded(size, radius):
    big = Image.new("L", (size[0] * 4, size[1] * 4), 0)
    ImageDraw.Draw(big).rounded_rectangle((0, 0, big.width - 1, big.height - 1), radius * 4, fill=255)
    return big.resize(size, Image.LANCZOS)


def backdrop(size):
    """Koda's aqua coming from two corners, the same in every picture."""
    lights = [(45, 212, 191), (56, 120, 214), (45, 212, 191)]
    w, h = size[0] // 8, size[1] // 8
    canvas = Image.new("RGB", (w, h), INK)
    for (x, y, r, power), colour in zip(((0.04, 0.05, 0.4, 0.6), (0.98, 0.95, 0.42, 0.5), (0.8, -0.1, 0.22, 0.28)), lights):
        spot = Image.new("L", (w, h), 0)
        ImageDraw.Draw(spot).ellipse([(x - r) * w, y * h - r * w, (x + r) * w, y * h + r * w], fill=round(255 * power))
        canvas.paste(colour, (0, 0), spot.filter(ImageFilter.GaussianBlur(w * 0.11)))
    return canvas.resize(size, Image.BICUBIC)


def device(capture, width, phone):
    """Window: a margin of Koda's own colour carries the corner. Phone: a black rim does."""
    rim = round(width * (0.026 if phone else 0.006))
    inner = capture.convert("RGB").resize((width - 2 * rim, round((width - 2 * rim) * capture.height / capture.width)), Image.LANCZOS)
    size = (width, inner.height + 2 * rim)
    radius = round(width * (0.115 if phone else 0.012))
    body = Image.new("RGBA", size, (0, 0, 0, 255) if phone else (*INK, 255))
    if phone:
        body.paste(inner, (rim, rim), rounded(inner.size, radius - rim))
    else:
        body.paste(inner, (rim, rim))
    line = Image.new("L", size, 0)
    ImageDraw.Draw(line).rounded_rectangle((0, 0, size[0] - 1, size[1] - 1), radius, outline=46, width=2)
    body.paste((255, 255, 255), (0, 0), line)
    body.putalpha(rounded(size, radius))
    return body


def place(canvas, body, at):
    shade = Image.new("L", canvas.size, 0)
    shade.paste(body.getchannel("A").point(lambda v: v * 0.62), (at[0], at[1] + 26))
    canvas.paste((0, 0, 0), (0, 0), shade.filter(ImageFilter.GaussianBlur(34)))
    canvas.paste(body, at, body)


def window(capture, phone=None, height=None):
    body = device(capture, 1720 if phone is None else 1640, False)
    size = (SIDE, height or body.height + 250)
    canvas = backdrop(size)
    place(canvas, body, ((SIDE - body.width) // 2 - (70 if phone else 0), (size[1] - body.height) // 2 if height is None else 110))
    if phone is not None:
        small = device(phone, 400, True)
        place(canvas, small, (SIDE - 400 - 70, size[1] - small.height - 60))
    return canvas


def phones(captures):
    bodies = [device(c, 430, True) for c in captures]
    size = (SIDE, bodies[0].height + 200)
    canvas = backdrop(size)
    gap = (SIDE - 430 * len(bodies)) // (len(bodies) + 1)
    for i, body in enumerate(bodies):
        place(canvas, body, (gap + i * (430 + gap), 100))
    return canvas


if __name__ == "__main__":
    src, out = Path(sys.argv[1]), Path(sys.argv[2])
    out.mkdir(parents=True, exist_ok=True)
    get = lambda name: Image.open(src / f"{name}.webp") if (src / f"{name}.webp").exists() else None
    made = {"inicio": window(get("pc-home"), get("ph-home"))}
    for name, shot in {"biblioteca": "pc-albums", "juntos": "pc-jam", "pantalla-completa": "pc-big", "efectos": "pc-effects", "estadisticas": "pc-stats"}.items():
        if get(shot):
            made[name] = window(get(shot))
    row = [c for c in map(get, ("ph-library", "ph-big", "ph-jam", "ph-effects")) if c]
    if len(row) > 2:
        made["android"] = phones(row)
    for name, image in made.items():
        image.save(out / f"{name}.webp", quality=88, method=6)
        print(name, image.size)
    made["inicio"].resize((1200, round(1200 * made["inicio"].height / SIDE)), Image.LANCZOS).crop((0, 0, 1200, 630)).save(src / "portada.jpg", quality=88)
