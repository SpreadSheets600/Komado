"""Draws the pictures behind pages that have no artwork: one grey per pixel, bright where the accent is.

Run with `uv run --with pillow assets/pixels/draw.py` after a change.
"""

import math
import random
from pathlib import Path

from PIL import Image, ImageDraw

WIDTH, HEIGHT = 72, 44
# Drawn larger, so that round things get grey edges.
ZOOM = 8


class Picture:
    def __init__(self) -> None:
        self.image = Image.new("L", (WIDTH * ZOOM, HEIGHT * ZOOM), 0)
        self.pen = ImageDraw.Draw(self.image)

    def box(self, x: float, y: float, w: float, h: float, shade: int) -> None:
        self.pen.rectangle((x * ZOOM, y * ZOOM, (x + w) * ZOOM - 1, (y + h) * ZOOM - 1), fill=shade)

    def disc(self, x: float, y: float, r: float, shade: int) -> None:
        self.pen.ellipse(((x - r) * ZOOM, (y - r) * ZOOM, (x + r) * ZOOM, (y + r) * ZOOM), fill=shade)

    def shape(self, points: list[tuple[float, float]], shade: int) -> None:
        self.pen.polygon([(x * ZOOM, y * ZOOM) for x, y in points], fill=shade)

    def stamp(self, rows: list[str], x: int, y: int, shade: int, size: int = 1) -> None:
        for down, row in enumerate(rows):
            for across, cell in enumerate(row):
                if cell != " ":
                    self.box(x + across * size, y + down * size, size, size, shade)

    def save(self, name: str) -> None:
        small = self.image.resize((WIDTH, HEIGHT), Image.Resampling.BOX)
        # A few shades only, or it looks like a small photograph.
        small.point(lambda v: round(v / 255 * 5) * 51).save(Path(__file__).with_name(f"{name}.png"), optimize=True)


CAT = [
    "  #   #        ",
    "  ## ##        ",
    "  #####        ",
    "  #####      ##",
    "  ######      #",
    "   #######    #",
    "   ########  ##",
    "   ######### # ",
    "   ########### ",
    "   ## #### ##  ",
]


def library() -> None:
    p, dice = Picture(), random.Random(4)
    for shelf, floor in enumerate((24, 40)):
        x = 14 + shelf * -6
        while x < WIDTH:
            wide, high = dice.choice((2, 3, 3, 4)), dice.randint(8, 12)
            if dice.random() < 0.12:
                x += 2
                continue
            shade = dice.choice((102, 153, 204, 255))
            p.box(x, floor - high, wide, high, shade)
            if wide > 2:
                p.box(x + 1, floor - high + 2, wide - 2, 1, 51)
                p.box(x + 1, floor - 3, wide - 2, 1, 51)
            x += wide
            if dice.random() < 0.3:
                x += 1
        p.box(8 - shelf * 6, floor, WIDTH, 2, 255)
    p.box(44, 10, 20, 14, 0)
    p.stamp(CAT, 46, 14, 255)
    p.save("library")


def calendar() -> None:
    p, dice = Picture(), random.Random(9)
    p.disc(50, 15, 12, 255)
    for x, y, r in ((46, 11, 2.4), (54, 18, 3.2), (52, 8, 1.4)):
        p.disc(x, y, r, 153)
    for _ in range(16):
        p.box(dice.randint(8, 70), dice.randint(1, 20), 1, 1, 204)
    x = 4
    while x < WIDTH:
        wide, high = dice.randint(5, 10), dice.randint(8, 19)
        p.box(x, HEIGHT - high, wide, high, 102)
        for wx in range(x + 1, x + wide - 1, 2):
            for wy in range(HEIGHT - high + 2, HEIGHT - 1, 3):
                if dice.random() < 0.45:
                    p.box(wx, wy, 1, 1, 255)
        if dice.random() < 0.4:
            p.box(x + wide // 2, HEIGHT - high - 4, 1, 4, 102)
        x += wide + dice.choice((0, 0, 1))
    p.save("calendar")


def activity() -> None:
    p = Picture()
    p.disc(58, 14, 9, 153)
    p.shape([(4, 30), (24, 12), (32, 20), (40, 14), (62, 30)], 51)
    p.box(0, 27, WIDTH, 1, 102)
    for x in range(6, WIDTH, 22):
        p.box(x, 5, 1, 25, 102)
        p.box(x - 3, 7, 7, 1, 102)
    # A train with lit windows, over a bridge.
    for car in range(3):
        x = 4 + car * 23
        p.box(x, 20, 22, 9, 255)
        p.box(x + 1, 29, 20, 1, 153)
        for window in range(4):
            p.box(x + 2 + window * 5, 22, 3, 3, 51)
        p.box(x + 22, 26, 1, 2, 153)
    p.box(0, 31, WIDTH, 2, 204)
    for x in range(2, WIDTH, 14):
        p.box(x, 33, 3, 11, 102)
    p.save("activity")


def downloads() -> None:
    p, dice = Picture(), random.Random(7)
    pieces = [["##", "##"], ["####"], ["###", " # "], ["## ", " ##"], ["#  ", "###"]]
    for x, y, piece, shade in ((44, 2, 2, 255), (58, 8, 0, 204), (28, 6, 3, 153), (50, 18, 1, 255), (18, 17, 4, 102)):
        p.stamp(pieces[piece], x, y, shade, 3)
    level = [2, 2, 3, 3, 3, 2, 4, 4, 3, 5, 5, 4, 3, 3, 4, 5, 5, 4, 4, 5, 6, 6, 5, 5]
    for column, high in enumerate(level):
        for row in range(high):
            p.box(column * 3, HEIGHT - (row + 1) * 3, 3, 3, dice.choice((102, 153, 153, 204)))
            p.box(column * 3 + 2, HEIGHT - (row + 1) * 3, 1, 3, 51)
    p.save("downloads")


def browse() -> None:
    p = Picture()
    p.disc(52, 15, 13, 102)
    p.shape([(4, 40), (22, 14), (26, 14), (46, 40)], 153)
    p.shape([(16, 21), (22, 14), (26, 14), (32, 21), (28, 20), (24, 23), (20, 20)], 255)
    # A gate in the water.
    p.shape([(38, 16), (41, 18), (65, 18), (68, 16), (68, 18), (65, 20), (41, 20), (38, 18)], 255)
    p.box(42, 24, 22, 2, 255)
    p.box(45, 20, 3, 20, 255)
    p.box(58, 20, 3, 20, 255)
    p.box(52, 20, 2, 4, 255)
    for x, y, wide in ((0, 40, 72), (10, 42, 20), (40, 42, 28)):
        p.box(x, y, wide, 1, 153)
    p.save("browse")


def extensions() -> None:
    p = Picture()
    crab = ["  #     #  ", "   #   #   ", "  #######  ", " ## ### ## ", "###########", "# ####### #", "# #     # #", "   ## ##   "]
    squid = ["   ##   ", "  ####  ", " ###### ", "## ## ##", "########", "  #  #  ", " # ## # ", "# #  # #"]
    for column in range(5):
        p.stamp(squid, 6 + column * 14, 2, 255 if column != 2 else 102)
        p.stamp(crab, 4 + column * 14, 13, 153 if column % 2 else 204)
    ship = ["     #     ", "    ###    ", " ######### ", "###########", "###########"]
    p.stamp(ship, 42, 37, 255)
    for y in (24, 28, 32):
        p.box(47, y, 1, 2, 255)
    for x in (8, 24, 58):
        p.box(x, 31, 8, 3, 102)
        p.box(x + 1, 30, 6, 1, 102)
    p.save("extensions")


def settings() -> None:
    p = Picture()

    def gear(x: float, y: float, r: float, teeth: int, shade: int, turn: float) -> None:
        points = []
        for step in range(teeth * 4):
            angle = (step + turn) / (teeth * 4) * math.tau
            reach = r if step % 4 < 2 else r * 0.78
            points.append((x + math.cos(angle) * reach, y + math.sin(angle) * reach))
        p.shape(points, shade)
        p.disc(x, y, r * 0.42, 0)
        p.disc(x, y, r * 0.2, shade)

    gear(50, 16, 15, 10, 204, 0)
    gear(27, 30, 11, 8, 153, 1.4)
    gear(64, 38, 9, 7, 255, 0.6)
    p.save("settings")


for draw in (library, calendar, activity, downloads, browse, extensions, settings):
    draw()
