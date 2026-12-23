# /// script
# dependencies = ["resvg-py", "pillow", "numpy"]
# ///
"""Draws the cat at the keyboard, in squares. `uv run assets/mascot/draw.py` writes a strip of frames per pose."""

import io
import math
import sys
from pathlib import Path

import numpy as np
import resvg_py
from PIL import Image

SIZE = 400
# Squares along each side, and how many dots of the drawing decide the colour of one.
SQUARES = 64
DOTS = 8

INK = "#2a1a2b"
FUR, STRIPE, FUR_LIGHT = "#f7a145", "#d9752b", "#ffc27a"
CREAM, CREAM_DARK = "#fff3e2", "#ecd3b9"
SHIRT, SHIRT_DARK, COLLAR = "#8fcbee", "#639fcb", "#c4e6fa"
CASE, CASE_DARK, CASE_LIGHT = "#ee5a5f", "#b93c4c", "#ff8d85"
KEY, KEY_DOWN = "#fffaf1", "#ffd45e"
PINK, PINK_DARK = "#ff9aa0", "#c9505f"
EYE = "#b7e07a"
TEAL = "#35c2b0"
WHITE, DROP, SPRING = "#ffffff", "#8fdcff", "#d8d3e0"
COLORS = (
    *(INK, FUR, STRIPE, FUR_LIGHT, CREAM, CREAM_DARK, SHIRT, SHIRT_DARK, COLLAR, CASE, CASE_DARK, CASE_LIGHT),
    *(KEY, KEY_DOWN, PINK, PINK_DARK, EYE, TEAL, WHITE, DROP, SPRING),
)
# As thick as a square.
LINE = 6


def path(d, fill="none", stroke=INK, width=LINE):
    return (
        f'<path d="{d}" fill="{fill}" stroke="{stroke}" stroke-width="{width}" '
        'stroke-linejoin="round" stroke-linecap="round"/>'
    )


def flat(d, fill):
    return f'<path d="{d}" fill="{fill}"/>'


def ellipse(x, y, rx, ry, fill, width=LINE):
    return f'<ellipse cx="{x}" cy="{y}" rx="{rx}" ry="{ry}" fill="{fill}" stroke="{INK}" stroke-width="{width}"/>'


def box(x, y, w, h, r, fill, width=LINE):
    return (
        f'<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="{r}" fill="{fill}" '
        f'stroke="{INK}" stroke-width="{width}"/>'
    )


def group(inside, x=0.0, y=0.0, turn=0.0, scale=1.0, opacity=1.0):
    return (
        f'<g opacity="{opacity:.2f}" transform="translate({x:.2f} {y:.2f}) rotate({turn:.2f}) scale({scale:.3f})">'
        f"{inside}</g>"
    )


def mirrored(inside):
    return f'{inside}<g transform="scale(-1 1)">{inside}</g>'


def wave(at, times=1, shift=0.0):
    return math.sin((at * times + shift) * 2 * math.pi)


# --- The cat, facing us. The head is drawn around its middle.


def ear(flat_down):
    """The left one. It lies down when `flat_down` goes to 1."""
    tilt = -34 * flat_down
    return group(
        path("M-34 20 C-40 -14 -34 -44 -24 -58 C-4 -48 16 -30 26 -8 Z", FUR)
        + flat("M-22 8 C-26 -12 -23 -30 -18 -39 C-6 -31 4 -20 10 -6 Z", PINK),
        -54 - 8 * flat_down,
        -48 + 14 * flat_down,
        tilt,
    )


def eye(lid, wide):
    """The right one. `lid` is how far it is shut, from 0 to 1."""
    x, y, rx, ry = 36, -2, 17, 18
    if lid >= 1:
        return path(f"M{x - 16} {y + 2} Q{x} {y + 13} {x + 16} {y + 2}", width=6)
    pupil = (11, 14) if wide else (7.5, 13)
    top = y - ry + 2 * ry * lid
    return (
        f'<clipPath id="lid"><rect x="0" y="{top:.1f}" width="90" height="60"/></clipPath><g clip-path="url(#lid)">'
        + ellipse(x, y, rx, ry, EYE)
        + ellipse(x, y + 1, *pupil, INK, width=0)
        + ellipse(x + 5, y - 5, 4.5, 5, WHITE, width=0)
        + "</g>"
        + (path(f"M{x - rx - 1} {top:.1f} H{x + rx + 1}", width=6) if lid else "")
    )


def head(lid=0.42, mouth="calm", ears=0.0, wide=False):
    skull = path(
        "M0 -72 C44 -74 84 -48 90 -2 C94 32 76 62 40 70 C16 75 -16 75 -40 70 C-76 62 -94 32 -90 -2 "
        "C-84 -48 -44 -74 0 -72 Z",
        FUR,
    )
    marks = (
        flat("M-7 -70 H7 L4 -40 Q0 -34 -4 -40 Z", STRIPE)
        + mirrored(flat("M18 -68 Q28 -66 32 -62 L22 -42 Q17 -40 16 -46 Z", STRIPE))
        + mirrored(flat("M88 -10 Q92 0 90 8 L66 6 Q60 2 66 -2 Z M88 20 Q86 30 82 36 L64 26 Q60 20 67 19 Z", STRIPE))
    )
    muzzle = flat("M0 6 C10 12 40 18 46 40 C46 62 20 70 0 70 C-20 70 -46 62 -46 40 C-40 18 -10 12 0 6 Z", CREAM)
    nose = path("M-9 20 H9 Q8 29 0 32 Q-8 29 -9 20 Z", PINK, width=4)
    lips = {
        "calm": path("M0 32 V38 M-16 40 Q-8 48 0 38 Q8 48 16 40", width=4.5),
        "sing": path("M-10 42 Q0 38 10 42 Q9 58 0 58 Q-9 58 -10 42 Z", PINK_DARK, width=4)
        + path("M0 32 V38 M-18 38 Q-9 45 0 38 Q9 45 18 38", width=4.5),
        "wavy": path("M0 32 V37 M-18 46 Q-12 37 -6 43 Q0 49 6 43 Q12 37 18 46", width=4.5),
    }[mouth]
    whiskers = mirrored(path("M52 34 L92 26 M52 44 L90 48", width=3.5))
    brows = mirrored(path("M24 -32 Q34 -42 50 -34", width=4.5)) if wide else ""
    return (
        ear(ears)
        + f'<g transform="scale(-1 1)">{ear(ears)}</g>'
        + skull
        + marks
        + muzzle
        + mirrored(eye(lid, wide))
        + brows
        + nose
        + lips
        + whiskers
    )


def body(breath=0.0):
    """In a shirt, as one dresses for a concert."""
    shirt = path(
        f"M146 {214 - breath} C112 226 96 262 92 330 H308 C304 262 288 226 254 {214 - breath} Z", SHIRT
    ) + flat("M146 222 C120 236 104 270 100 326 H126 C126 280 136 246 158 224 Z", SHIRT_DARK)
    collar = path("M152 206 Q200 236 248 206 L262 226 L226 250 L200 230 L174 250 L138 226 Z", COLLAR)
    buttons = ellipse(200, 256, 4, 4, CREAM, width=3) + ellipse(200, 280, 4, 4, CREAM, width=3)
    return shirt + collar + buttons


def tail(sway):
    d = f"M292 322 C350 318 372 {270 + sway * 8} {352 + sway * 14} {222 - sway * 6}"
    tip = f"M{357 + sway * 13} {243 - sway * 5} Q{356 + sway * 14} {232 - sway * 6} {352 + sway * 14} {222 - sway * 6}"
    return path(d, width=34) + path(d, stroke=FUR, width=24) + path(tip, stroke=CREAM, width=24)


KEYS = 13
LEFT, WIDTH = 46, 308


def key_x(ix):
    return LEFT + WIDTH * (ix + 0.5) / KEYS


def keyboard(down=(), loose=None):
    """Seen a little from above. `down` are the keys being held, and `loose` is one that jumped out."""
    out = box(26, 292, 348, 74, 16, CASE_DARK) + box(26, 286, 348, 66, 16, CASE)
    out += f'<rect x="38" y="292" width="324" height="5" rx="2.5" fill="{CASE_LIGHT}"/>'
    each = WIDTH / KEYS
    for ix in range(KEYS):
        x = LEFT + each * ix
        if ix == loose:
            out += f'<rect x="{x:.1f}" y="304" width="{each:.1f}" height="40" fill="{INK}"/>'
            continue
        held = ix in down
        out += (
            f'<rect x="{x:.1f}" y="{306 if held else 304}" width="{each:.1f}" height="{38 if held else 40}" '
            f'fill="{KEY_DOWN if held else KEY}" stroke="{INK}" stroke-width="3" stroke-linejoin="round"/>'
        )
    for ix in range(1, KEYS):
        if ix % 7 not in (3, 0):
            out += f'<rect x="{LEFT + each * ix - 6:.1f}" y="303" width="12" height="22" rx="3" fill="{INK}"/>'
    return out


def arm(side, x, y):
    """From the shoulder to a paw at a place on the keys. `side` is -1 for the left one."""
    shoulder = 200 + side * 78, 250
    elbow = 200 + side * 116, 292 + (y - 300) * 0.35
    d = f"M{shoulder[0]} {shoulder[1]} Q{elbow[0]} {elbow[1]:.1f} {x + side * 6:.1f} {y - 8:.1f}"
    paw = ellipse(x, y, 20, 16, CREAM) + path(f"M{x - 6} {y + 5} V{y + 13} M{x + 6} {y + 5} V{y + 13}", width=3.5)
    return path(d, width=40) + path(d, stroke=SHIRT, width=30) + paw


def note(x, y, turn, color, double, opacity, scale):
    one = "M0 0 V-34"
    flag = f"{one} H22 V-6" if double else f"{one} Q14 -30 16 -16"
    heads = [(-7, 1)] + ([(15, -5)] if double else [])
    dots = "".join(ellipse(a, b, 9, 7, color) for a, b in heads)
    line = path(flag, width=12) + path(flag, stroke=color, width=5)
    return group(dots + line + "".join(ellipse(a, b, 8, 6, color, width=0) for a, b in heads), x, y, turn, scale, opacity)


# --- What it does. `at` goes from 0 to 1 and round again.


def play(at):
    """Two bars: the paws take turns, and wander over the keys."""
    beat = at * 4
    left, right = abs(wave(beat, 0.5)), abs(wave(beat, 0.5, 0.25))
    low, high = 3 + 1.4 * wave(at), 9 + 1.4 * wave(at, 1, 0.3)
    lx, rx = key_x(low), key_x(high)
    down = [round(key) for key, lifted in ((low, left), (high, right)) if lifted < 0.45]
    nod = wave(at, 4)
    music = ""
    notes = [(56, "#ffd45e", True), (330, TEAL, False), (76, "#ff8d85", False), (316, "#8fcbee", True)]
    for ix, (x, color, double) in enumerate(notes):
        t = (at + ix / 4) % 1
        shown = min(1, 6 * t, 4 * (1 - t))
        music += note(x + 10 * wave(t), 210 - 130 * t, 12 * wave(t, 1, 0.2), color, double, shown, 0.7 + 0.5 * t)
    return (
        tail(wave(at, 2))
        + body()
        + group(head(0.42, "sing" if at % 0.5 > 0.3 else "calm"), 200, 140 + 4 * nod, 5 * wave(at, 2))
        + keyboard(down)
        + arm(-1, lx, 318 - 34 * left)
        + arm(1, rx, 318 - 34 * right)
        + music
    )


def wait(at):
    """Paws on the keys, ready whenever you are."""
    breath = 2.5 * wave(at)
    lid = 1.0 if 0.5 < at < 0.6 else 0.3
    return (
        tail(wave(at))
        + body(breath)
        + group(head(lid), 200, 142 - breath, 1.5 * wave(at, 1, 0.25))
        + keyboard()
        + arm(-1, key_x(4), 316)
        + arm(1, key_x(8), 316)
    )


def sleep(at):
    """Dropped off in the middle of a song."""
    breath = wave(at)
    back = path(f"M206 330 C210 {240 - breath * 3} 262 {212 - breath * 4} 306 246 C340 274 346 306 344 334 Z", SHIRT) + flat(
        f"M222 326 C230 {262 - breath * 3} 262 {238 - breath * 3} 296 256 C326 278 334 304 334 328 Z", SHIRT_DARK
    )
    out = tail(0.4 * breath) + back + keyboard(down=(3, 4, 5, 6))
    out += group(head(1.0), 160, 246 - breath * 2, -10)
    out += path("M296 292 Q262 322 232 322", width=38) + path("M296 292 Q262 322 232 322", stroke=SHIRT, width=28)
    out += ellipse(226, 323, 20, 14, CREAM) + path("M214 326 H220 M214 319 H220", width=3)
    for shift in (0, 0.5):
        t = (at + shift) % 1
        z = "M-9 -9 H9 L-9 9 H9"
        out += group(
            path(z, width=11) + path(z, stroke="#ffd45e", width=5),
            262 + 40 * t + 6 * wave(t),
            150 - 92 * t,
            8,
            0.8 + t,
            min(1, 4 * t, 3.4 * (1 - t)),
        )
    return out


def worry(at):
    """A wrong note: a key has sprung out."""
    shake = 1.8 * wave(at, 3)
    jump = abs(wave(at, 0.5))
    x = key_x(6)
    spring = "M0 0 " + " ".join(f"L{8 if ix % 2 else -8} {-(ix + 1) * (4 + 4 * jump):.1f}" for ix in range(6)) + (
        f" L0 {-7 * (4 + 4 * jump):.1f}"
    )
    out = tail(0.5 * wave(at)) + body()
    out += group(head(0.0, "wavy", ears=1.0, wide=True), 200 + shake, 138)
    out += keyboard(loose=6)
    out += group(path(spring, width=4.5, stroke=SPRING), x, 326)
    top = 326 - 7 * (4 + 4 * jump)
    out += group(box(-12, -38, 24, 40, 3, KEY), x, top, 10 * wave(at, 1, 0.1))
    out += arm(-1, key_x(2), 312) + arm(1, key_x(10), 312)
    drop = "M0 -17 C10 -2 13 4 13 9 A13 13 0 0 1 -13 9 C-13 4 -10 -2 0 -17 Z"
    return out + group(path(drop, DROP), 306, 78 + 36 * at, 0, 1, min(1, 6 * at, 5 * (1 - at)))


POSES = {"play": (play, 24), "wait": (wait, 16), "sleep": (sleep, 16), "worry": (worry, 16)}


def frame(inside):
    """Each square has the colour most of it is drawn in. Lines count for more, or thin ones would break."""
    svg = (
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {SIZE} {SIZE}" shape-rendering="crispEdges">{inside}</svg>'
    )
    wide = SQUARES * DOTS
    drawn = Image.open(io.BytesIO(bytes(resvg_py.svg_to_bytes(svg_string=svg, width=wide, height=wide))))
    dots = np.asarray(drawn.convert("RGBA")).astype(int)
    colors = np.array([[int(color[at : at + 2], 16) for at in (1, 3, 5)] for color in COLORS])
    nearest = (((dots[:, :, None, :3] - colors) ** 2) * (3, 6, 1)).sum(-1).argmin(-1)
    nearest[dots[..., 3] < 128] = len(COLORS)
    votes = np.stack(
        [(nearest == ix).reshape(SQUARES, DOTS, SQUARES, DOTS).sum((1, 3)) for ix in range(len(COLORS) + 1)], -1
    ).astype(float)
    votes[..., COLORS.index(INK)] *= 1.2
    filled = np.array([(*color, 255) for color in colors] + [(0, 0, 0, 0)], dtype=np.uint8)
    return Image.fromarray(filled[votes.argmax(-1)])


def main():
    folder = Path(sys.argv[1]) if len(sys.argv) > 1 else Path(__file__).parent
    for name, (draw, count) in POSES.items():
        strip = Image.new("RGBA", (SQUARES * count, SQUARES))
        for ix in range(count):
            strip.paste(frame(draw(ix / count)), (SQUARES * ix, 0))
        strip.quantize(255, method=Image.Quantize.FASTOCTREE, dither=Image.Dither.NONE).save(
            folder / f"{name}.png", optimize=True
        )


if __name__ == "__main__":
    main()
