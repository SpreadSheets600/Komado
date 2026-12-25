import math
import sys
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw, ImageFont

HERE = Path(__file__).parent
ASSETS = HERE.parent
FONT = ASSETS / "fonts/Jersey20-Regular.ttf"
GROUND, INK, PAPER = (13, 12, 11), (24, 18, 22), (255, 246, 232)
TEXT, MUTED = (245, 241, 240), (190, 180, 174)
ORANGE, BLUE, GREEN, YELLOW, PINK, SAND = (
    (233, 116, 65),
    (72, 170, 240),
    (140, 214, 120),
    (240, 206, 60),
    (240, 128, 150),
    (236, 214, 164),
)
KANA = {
    "ko": "####### ......# ......# ......# ......# ......# ####### ......#",
    "ma": "######## .......# ......#. .....#.. .#..#... ..##.... ...#.... ....#...",
    "do": ".#...#.# .#..#.#. .#...... .###.... .#..##.. .#...... .#...... .#......",
    "ka": "...#.... ...#.... .####### ...#...# ...#...# ..#....# .#.....# #....##.",
    "ta": "..#..... ..###### .#.....# #.#...#. ...#.#.. ....#... ..##.... ##......",
}
BUTTONS = {
    "windows": ("Windows", BLUE, "#####.##### " * 5 + "........... " + "#####.##### " * 5),
    "linux": (
        "Linux",
        YELLOW,
        (
            "....###.... ...#####... ...#.#.#... ...#####... ..##...##.. .##.....##. "
            ".##.....##. .##.....##. ..##...##.. ..#######.. .###...###."
        ),
    ),
    "macos": (
        "macOS",
        PINK,
        (
            "......##... .....##.... .....#..... .###...###. ########### ########... "
            "########... ########### .#########. .#########. ..###.###.."
        ),
    ),
    "android": (
        "Android",
        GREEN,
        (
            ".#.......#. ..#.....#.. ..#######.. .#########. ###.###.### ########### "
            "........... ########### ########### ########### .#########."
        ),
    ),
}


def chance(x, y):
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


def dither(height, shades=3):
    high, wide = height.shape
    grid = np.tile(order(), (high // 8 + 1, wide // 8 + 1))[:high, :wide]
    return np.clip(np.floor(height * shades + (grid + 0.5) / 64), 0, shades) / shades


def waves(wide, high, turn=0.0, accent=ORANGE, strength=0.42, lift=(-0.55, 0.25), at=(20, 20)):
    y, x = np.mgrid[0:high, 0:wide].astype(float)
    dx, dy = 0.16 * math.cos(turn), 0.16 * math.sin(turn)
    x, y = x / 260 + at[0], y / 260 + at[1]
    push = folds(x + dx, y + dy)
    height = (folds(x + push, y + push) - 0.12) / 0.42 + np.linspace(*lift, wide)[None, :]
    ground, accent = np.array(GROUND, float), np.array(accent, float)
    return Image.fromarray((ground + (accent - ground) * strength * dither(height)[..., None]).astype(np.uint8))


def bigger(image, times):
    return image.resize((image.width * times, image.height * times), Image.Resampling.NEAREST)


def cats(name):
    strip = Image.open(ASSETS / f"mascot/{name}.png").convert("RGBA")
    return [strip.crop((x, 0, x + 64, 64)) for x in range(0, strip.width, 64)]


def shape(size, points):
    mask = Image.new("1", size)
    ImageDraw.Draw(mask).polygon(points, fill=1)
    return mask


def stepped(wide, high, steps=(4, 2, 1, 1)):
    mask = Image.new("1", (wide, high), 1)
    draw = ImageDraw.Draw(mask)
    for row, cut in enumerate(steps):
        for y in (row, high - 1 - row):
            draw.line((0, y, cut - 1, y), fill=0)
            draw.line((wide - cut, y, wide - 1, y), fill=0)
    return mask


def letters(text, size, color):
    font = ImageFont.truetype(str(FONT), size)
    left, top, right, bottom = font.getbbox(text)
    out = Image.new("RGBA", (right - left, bottom - top))
    draw = ImageDraw.Draw(out)
    draw.fontmode = "1"
    draw.text((-left, -top), text, color, font)
    return out


def bitmap(rows, color):
    rows = rows.split()
    out = Image.new("RGBA", (max(map(len, rows)), len(rows)))
    for y, row in enumerate(rows):
        for x, dot in enumerate(row):
            if dot == "#":
                out.putpixel((x, y), (*color, 255))
    return out


def kana(names, color, times):
    glyphs = [bigger(bitmap(KANA[name], color), times) for name in names]
    out = Image.new("RGBA", (sum(g.width + times for g in glyphs), max(g.height for g in glyphs)))
    x = 0
    for glyph in glyphs:
        out.paste(glyph, (x, 0))
        x += glyph.width + times
    return out


def outlined(image, color, width=1):
    out = Image.new("RGBA", (image.width + 2 * width, image.height + 2 * width))
    ink = Image.new("RGBA", image.size, (*color, 255))
    for dx in range(2 * width + 1):
        for dy in range(2 * width + 1):
            out.paste(ink, (dx, dy), image)
    out.paste(image, (width, width), image)
    return out


def tag(text, color, size=20):
    words = letters(text, size, INK)
    high = words.height + 8
    lean = high // 3
    wide = words.width + 12 + lean
    out = Image.new("RGBA", (wide, high))
    body = shape(out.size, [(lean, 0), (wide - 1, 0), (wide - 1 - lean, high - 1), (0, high - 1)])
    out.paste(Image.new("RGBA", out.size, (*color, 255)), mask=body)
    out.paste(words, (6 + lean // 2, 4), words)
    return outlined(out, INK)


def bubble(text, tail=1):
    words = letters(text, 20, INK)
    wide, high = words.width + 16, words.height + 12
    out = Image.new("RGBA", (wide, high + 8))
    white = Image.new("RGBA", (wide, high), (255, 255, 255, 255))
    out.paste(white, mask=stepped(wide, high, (5, 3, 2, 1, 1)))
    at = wide // 2 + tail * wide // 5
    points = [(at - 5, high - 1), (at + 5, high - 1), (at + tail * 7, high + 7)]
    out.paste(Image.new("RGBA", out.size, (255, 255, 255, 255)), mask=shape(out.size, points))
    out.paste(words, (8, 6), words)
    return outlined(out, INK)


def lay(page, sprite, at, dot):
    sprite = bigger(sprite, dot)
    page.paste(sprite, (at[0] * dot, at[1] * dot), sprite)


def cut(page, picture, points, dot, border=2):
    low = (page.width // dot, page.height // dot)
    whole = shape(low, points)
    ring = Image.new("L", low)
    ring.paste(255, mask=whole)
    inside = np.array(ring) > 0
    for _ in range(border):
        around = np.pad(inside, 1)
        inside = inside & around[:-2, 1:-1] & around[2:, 1:-1] & around[1:-1, :-2] & around[1:-1, 2:]
    page.paste(INK, (0, 0), bigger(whole, dot))
    left, top, right, bottom = whole.getbbox()
    mask = bigger(Image.fromarray(inside), dot).crop((left * dot, top * dot, right * dot, bottom * dot))
    page.paste(picture.resize(mask.size, Image.Resampling.LANCZOS), (left * dot, top * dot), mask)


def part(shot, points, dot, left, top, wide):
    across = max(x for x, _ in points) - min(x for x, _ in points) + 1
    down = max(y for _, y in points) - min(y for _, y in points) + 1
    return shot.crop((left, top, left + wide, top + round(wide * down / across)))


def focus(wide, high, middle, accent):
    y, x = np.mgrid[0:high, 0:wide].astype(float)
    x, y = x - middle[0], (y - middle[1]) * 1.1
    around = np.floor((np.arctan2(y, x) / math.tau + 0.5) * 90)
    reach = 50 + chance(around, around * 7 + 3) * 60
    light = np.array(accent, float) * (
        1 - 0.22 * dither(np.linspace(0, 1, high)[:, None].repeat(wide, 1), 1)[..., None]
    )
    light[(np.hypot(x, y) > reach) & (around % 2 == 0)] = INK
    return Image.fromarray(light.astype(np.uint8))


def rounded(page, dot):
    page = page.convert("RGBA")
    page.putalpha(bigger(stepped(page.width // dot, page.height // dot), dot).convert("L"))
    return page


def framed(page, shot, at, wide, dot, border=1, color=INK):
    shot = shot.resize((wide * dot, round(shot.height * wide * dot / shot.width / dot) * dot), Image.Resampling.LANCZOS)
    high = shot.height // dot
    size = (wide + 2 * border, high + 2 * border)
    page.paste(color, ((at[0] - border) * dot, (at[1] - border) * dot), bigger(stepped(*size), dot))
    page.paste(shot, (at[0] * dot, at[1] * dot), bigger(stepped(wide, high), dot))


def save(image, name, quality=88):
    out = HERE / name
    image.save(out, quality=quality, method=6)
    print(name, image.size, out.stat().st_size // 1024, "KB")


def loop(frames, name, dot, pace, colors=64):
    whole = Image.new("RGB", (frames[0].width, frames[0].height * len(frames)))
    for ix, frame in enumerate(frames):
        whole.paste(frame, (0, frame.height * ix))
    palette = whole.quantize(colors, dither=Image.Dither.NONE)
    frames = [bigger(frame.quantize(palette=palette, dither=Image.Dither.NONE), dot) for frame in frames]
    out = HERE / name
    frames[0].save(out, save_all=True, append_images=frames[1:], duration=pace, loop=0, optimize=True)
    print(name, frames[0].size, out.stat().st_size // 1024, "KB")


def banner():
    wide, high, lean = 480, 190, 34
    playing = cats("play")
    title = letters("Komado", 80, TEXT)
    lines = [letters(text, 20, MUTED) for text in ("Anime, manga and novels.", "One window for all of it.")]
    name = kana(("ko", "ma", "do"), ORANGE, 2)
    frames = []
    for ix, cat in enumerate(playing):
        turn = math.tau * (ix // 3 * 3) / len(playing)
        frame = waves(wide, high, turn)
        for n, accent in enumerate((GREEN, BLUE, YELLOW, PINK, SAND)):
            left = 260 + n * 56
            for color, grow in ((INK, 3), (None, 0)):
                points = [
                    (left + lean - grow, -1),
                    (left + lean + 50 + grow, -1),
                    (left + 50 + grow, high),
                    (left - grow, high),
                ]
                fill = color or waves(wide, high, turn + n * 1.7, accent, 0.85, (0.12, 0.2), (3 + n * 5, 7 + n * 3))
                frame.paste(fill, mask=shape((wide, high), points))
        frame.paste(name, (38, 33), name)
        frame.paste(title, (36, 57), title)
        for row, line in enumerate(lines):
            frame.paste(line, (38, 120 + row * 20), line)
        cat = bigger(cat, 2)
        frame.paste(cat, (312, high - 134), cat)
        frames.append(frame)
    loop(frames, "banner.gif", 3, 70)


def asleep():
    wide, high = 480, 84
    frames = []
    sleeping = cats("sleep")
    words, more = (
        letters("Leave it alone, and it sleeps too.", 20, TEXT),
        letters("Nothing moves, and memory goes back.", 20, MUTED),
    )
    for ix, cat in enumerate(sleeping):
        frame = waves(wide, high, math.tau * (ix // 3 * 3) / len(sleeping), BLUE, 0.3)
        frame.paste(cat, (34, high - 68), cat)
        frame.paste(words, (116, 26), words)
        frame.paste(more, (116, 46), more)
        frames.append(frame)
    loop(frames, "asleep.gif", 3, 110, 48)


def buttons():
    for file, (name, color, icon) in BUTTONS.items():
        wide, high = 116, 30
        out = Image.new("RGBA", (wide, high))
        shade = tuple(c * 2 // 3 for c in color)
        out.paste(Image.new("RGBA", out.size, (*shade, 255)), mask=stepped(wide, high, (3, 1, 1)))
        out.paste(Image.new("RGBA", (wide, high - 3), (*color, 255)), mask=stepped(wide, high - 3, (3, 1, 1)))
        icon, words = bitmap(icon, INK), letters(name, 20, INK)
        left = (wide - icon.width - 8 - words.width) // 2
        out.paste(icon, (left, (high - 3 - icon.height) // 2), icon)
        out.paste(words, (left + icon.width + 8, 7), words)
        bigger(out, 4).save(HERE / f"{file}.png", optimize=True)


def television():
    wide, high = 320, 180
    out = waves(wide, high, 0.0, ORANGE, 0.5, (-0.2, 0.3))
    cat, title = bigger(cats("play")[2], 2), letters("Komado", 60, TEXT)
    out.paste(cat, (0, high - 144), cat)
    out.paste(title, (130, (high - title.height) // 2), title)
    folder = HERE.parent.parent / "android/src/main/res/drawable-xhdpi"
    folder.mkdir(exist_ok=True)
    out.save(folder / "banner.png", optimize=True)


def home(shots):
    dot, wide, high = 4, 480, 306
    page = bigger(waves(wide, high, 1.2, ORANGE, 0.5, (0.0, 0.1)), dot)
    framed(page, shots["home"], (18, 20), 402, dot)
    framed(page, shots["p-title"], (352, 56), 108, dot, 2)
    save(rounded(page, dot), "home.webp")


def comic(shots):
    dot, wide, high = 4, 450, 886
    page = Image.new("RGB", (wide * dot, high * dot), PAPER)
    tone = dither(np.tile(np.linspace(0.38, -0.05, high)[:, None], (1, wide)), 1)
    page.paste((246, 226, 200), (0, 0), bigger(Image.fromarray(tone > 0), dot))

    watch = [(10, 10), (300, 10), (268, 176), (10, 176)]
    stage = [(307, 10), (439, 10), (439, 176), (275, 176)]
    novel = [(10, 183), (150, 183), (182, 372), (10, 372)]
    read = [(157, 183), (439, 183), (439, 372), (189, 372)]
    together = [(10, 379), (300, 379), (272, 546), (10, 546)]
    find = [(307, 379), (439, 379), (439, 546), (279, 546)]
    keep = [(10, 553), (208, 553), (232, 686), (10, 686)]
    year = [(215, 553), (439, 553), (439, 686), (239, 686)]
    dice = [(10, 693), (312, 693), (280, 875), (10, 875)]
    today = [(319, 693), (439, 693), (439, 875), (287, 875)]

    cut(page, part(shots["player"], watch, dot, 10, 90, 2600), watch, dot)
    cut(page, bigger(focus(165, 167, (96, 100), YELLOW), 4), stage, dot)
    cut(page, part(shots["novel"], novel, dot, 640, 190, 1330), novel, dot)
    cut(page, part(shots["reader"], read, dot, 160, 10, 2580), read, dot)
    cut(page, part(shots["together"], together, dot, 160, 10, 2580), together, dot)
    framed(page, shots["p-together"], (190, 392), 66, dot, 2)
    cut(page, part(shots["find"], find, dot, 470, 170, 1300), find, dot)
    cut(page, part(shots["library"], keep, dot, 480, 490, 1600), keep, dot)
    cut(page, part(shots["year"], year, dot, 540, 200, 2060), year, dot)
    cut(page, part(shots["surprise"], dice, dot, 380, 210, 2300), dice, dot)
    cut(page, part(shots["p-calendar"], today, dot, 0, 172, 780), today, dot)

    lay(page, tag("WATCH", ORANGE), (192, 152), dot)
    lay(page, tag("GET LOST", SAND), (16, 348), dot)
    lay(page, tag("READ", BLUE), (374, 348), dot)
    lay(page, tag("TOGETHER", GREEN), (16, 385), dot)
    lay(page, tag("FIND IT AGAIN", YELLOW), (300, 522), dot)
    lay(page, tag("KEEP", BLUE), (16, 662), dot)
    lay(page, tag("LOOK BACK", ORANGE), (346, 559), dot)
    lay(page, tag("ROLL THE DICE", PINK), (16, 699), dot)
    lay(page, tag("KNOW WHEN", YELLOW), (328, 851), dot)
    lay(page, bigger(cats("play")[2], 2), (305, 60), dot)
    lay(page, bubble("Where were we?", 1), (298, 18), dot)
    lay(page, outlined(kana(("ka", "ta"), PAPER, 3), INK), (282, 118), dot)
    lay(page, outlined(kana(("ka", "ta"), PAPER, 3), INK), (384, 47), dot)
    save(rounded(page, dot), "comic.webp", 86)


def pocket(shots):
    dot, wide, high = 4, 480, 236
    page = bigger(waves(wide, high, 3.4, GREEN, 0.5, (0.0, 0.0), (9, 4)), dot)
    for ix, name in enumerate(("p-library", "p-title2", "p-reader", "p-novel", "p-year")):
        framed(page, shots[name], (16 + ix * 91, 14 + ix % 2 * 14), 84, dot, 2)
    save(rounded(page, dot), "pocket.webp")


def colours(shots):
    wide, high, square = 1280, 520, 20
    names = ("t1", "t4", "t2", "t3", "t5")
    views = [shots[name].crop((0, 0, 2880, 1170)).resize((wide, high), Image.Resampling.LANCZOS) for name in names]
    y, x = np.mgrid[0 : high // square, 0 : wide // square]
    when = chance(x, y) * 0.55 + (y / (high // square)) * 0.45
    frames, paces = [], []
    for old, new in zip(views, views[1:] + views[:1]):
        frames.append(old)
        paces.append(2200)
        for step in range(1, 8):
            there = Image.fromarray(when < step / 8)
            frames.append(Image.composite(new, old, bigger(there, square)))
            paces.append(60)
    frames = [frame.convert("RGBA") for frame in frames]
    mask = bigger(stepped(wide // 4, high // 4), 4).convert("L")
    for frame in frames:
        frame.putalpha(mask)
    out = HERE / "colours.webp"
    frames[0].save(
        out, save_all=True, append_images=frames[1:], duration=paces, loop=0, quality=72, method=6, kmin=7, kmax=8
    )
    print("colours.webp", frames[0].size, out.stat().st_size // 1024, "KB")


def main():
    folder = Path(sys.argv[1])
    wanted = sys.argv[2:]
    shots = {path.stem: Image.open(path).convert("RGB") for path in folder.glob("*.png")}
    for work in (banner, asleep, buttons, television):
        if not wanted or work.__name__ in wanted:
            work()
    for work in (home, comic, pocket, colours):
        if not wanted or work.__name__ in wanted:
            work(shots)


main()
