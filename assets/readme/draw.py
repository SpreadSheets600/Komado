# /// script
# dependencies = ["pillow", "numpy"]
# ///
"""Draws the README's banner: the cat before the waves of src/waves.rs. `uv run assets/readme/draw.py`"""

import math
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw, ImageFont

HERE = Path(__file__).parent
WIDE, HIGH = 480, 150
# Dots of the banner along a square.
DOT = 3
GROUND, ACCENT = np.array([13, 12, 11.0]), np.array([233, 116, 65.0])
TEXT, MUTED = (245, 241, 240), (190, 180, 174)


def chance(x, y):
    """As pixel::chance has it."""
    n = (x.astype(np.uint32) * np.uint32(0x9E3779B1)) ^ (y.astype(np.uint32) * np.uint32(0x85EBCA77))
    n = (n ^ (n >> 15)) * np.uint32(0x2C1B3C6D)
    n = (n ^ (n >> 12)) * np.uint32(0x297A2D39)
    return ((n ^ (n >> 15)) >> 8) / (1 << 24)


def noise(x, y):
    left, top = np.floor(x), np.floor(y)
    across, down = x - left, y - top

    def corner(dx, dy):
        turn = np.floor(chance((left + dx).astype(np.int64), (top + dy).astype(np.int64)) * 8) * math.pi / 4
        return np.cos(turn) * (across - dx) + np.sin(turn) * (down - dy)

    u, v = (t * t * t * (t * (t * 6 - 15) + 10) for t in (across, down))
    above = corner(0, 0) + (corner(1, 0) - corner(0, 0)) * u
    below = corner(0, 1) + (corner(1, 1) - corner(0, 1)) * u
    return (above + (below - above) * v) * 1.5


def folds(x, y):
    return sum(np.abs(noise(x * 3**i, y * 3**i)) * 0.3**i for i in range(3))


def order(size=8):
    if size == 1:
        return np.zeros((1, 1))
    half = order(size // 2)
    return np.block([[4 * half, 4 * half + 2], [4 * half + 3, 4 * half + 1]])


def waves(turn):
    y, x = np.mgrid[0:HIGH, 0:WIDE].astype(float)
    # Around a circle, so that the last picture is followed by the first.
    dx, dy = 0.16 * math.cos(turn), 0.16 * math.sin(turn)
    x, y = x / 260 + 20, y / 260 + 20
    push = folds(x + dx, y + dy)
    height = (folds(x + push, y + push) - 0.12) / 0.42
    height += np.linspace(-0.55, 0.25, WIDE)[None, :]
    shade = np.clip(np.floor(height * 3 + (np.tile(order(), (HIGH // 8 + 1, WIDE // 8 + 1))[:HIGH, :WIDE] + 0.5) / 64), 0, 3)
    return Image.fromarray((GROUND + (ACCENT - GROUND) * 0.42 * shade[..., None] / 3).astype(np.uint8))


def main():
    strip = Image.open(HERE.parent / "mascot/play.png").convert("RGBA")
    cats = [strip.crop((ix * 64, 0, ix * 64 + 64, 64)) for ix in range(strip.width // 64)]
    display = ImageFont.truetype(str(HERE.parent / "fonts/Jersey20-Regular.ttf"), 80)
    small = ImageFont.truetype(str(HERE.parent / "fonts/Jersey20-Regular.ttf"), 20)
    frames = []
    for ix, cat in enumerate(cats):
        # The waves are slower than the paws.
        frame = waves(math.tau * (ix // 3 * 3) / len(cats))
        draw = ImageDraw.Draw(frame)
        draw.fontmode = "1"
        draw.text((36, 24), "Komado", TEXT, display)
        draw.text((38, 100), "Watch anime. Read manga.", MUTED, small)
        cat = cat.resize((128, 128), Image.Resampling.NEAREST)
        frame.paste(cat, (WIDE - 164, HIGH - 134), cat)
        frames.append(frame)
    # One set of colours for all, so that squares that stay the same cost nothing.
    whole = Image.new("RGB", (WIDE, HIGH * len(frames)))
    for ix, frame in enumerate(frames):
        whole.paste(frame, (0, HIGH * ix))
    colors = whole.quantize(48, dither=Image.Dither.NONE)
    frames = [frame.quantize(palette=colors, dither=Image.Dither.NONE) for frame in frames]
    frames = [frame.resize((WIDE * DOT, HIGH * DOT), Image.Resampling.NEAREST) for frame in frames]
    out = HERE / "banner.gif"
    frames[0].save(out, save_all=True, append_images=frames[1:], duration=70, loop=0, optimize=True)
    print(out, out.stat().st_size // 1024, "KB")


main()
