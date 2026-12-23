# /// script
# dependencies = ["resvg-py", "pillow"]
# ///
"""Draws Koma, who runs while things load. `uv run assets/mascot/draw.py` writes a strip of frames per pose."""

import io
import math
import sys
from pathlib import Path

import resvg_py
from PIL import Image

SIZE = 400
OUT = 320

INK = "#2a1a2b"
HAIR, HAIR_DARK, HAIR_LIGHT = "#ff6b4f", "#dd4437", "#ffa287"
SKIN, SKIN_DARK = "#ffe3d2", "#f8bfa6"
CREAM, CREAM_DARK = "#fff4e4", "#e5cdbf"
SHORTS, SHORTS_DARK = "#5a57a6", "#434084"
SCARF, SCARF_DARK = "#ffc957", "#ee9f35"
COVER, COVER_DARK = "#35c2b0", "#1f9488"
IRIS, IRIS_DARK = "#2fb3a6", "#175f6b"
LINE = 5


def path(d, fill="none", stroke=INK, width=LINE, more=""):
    return (
        f'<path d="{d}" fill="{fill}" stroke="{stroke}" stroke-width="{width}" '
        f'stroke-linejoin="round" stroke-linecap="round" {more}/>'
    )


def flat(d, fill, more=""):
    return f'<path d="{d}" fill="{fill}" {more}/>'


def ellipse(x, y, rx, ry, fill, stroke=INK, width=LINE, turn=0):
    return (
        f'<ellipse cx="{x}" cy="{y}" rx="{rx}" ry="{ry}" fill="{fill}" stroke="{stroke}" '
        f'stroke-width="{width}" transform="rotate({turn} {x} {y})"/>'
    )


def group(inside, x=0.0, y=0.0, turn=0.0, scale=1.0):
    return f'<g transform="translate({x:.2f} {y:.2f}) rotate({turn:.2f}) scale({scale})">{inside}</g>'


def limb(points, width, fill, shade=None):
    """A rounded limb through its joints, outlined."""
    d = "M" + " L".join(f"{x:.1f} {y:.1f}" for x, y in points)
    bend = path(d, stroke=INK, width=width + 2 * LINE) + path(d, stroke=fill, width=width)
    if shade:
        low = "M" + " L".join(f"{x - width * 0.2:.1f} {y + width * 0.12:.1f}" for x, y in points)
        bend += path(low, stroke=shade, width=width * 0.45)
    return bend


def reach(x, y, angle, length):
    """From a joint downwards: 0 hangs, positive swings to the right."""
    angle = math.radians(angle)
    return x + math.sin(angle) * length, y + math.cos(angle) * length


# --- The head, around its middle. `side` faces right, otherwise it faces us.


def eye(x, y, rx, ry, mood, left):
    if mood in ("closed", "happy"):
        bend = 9 if mood == "closed" else -11
        return path(f"M{x - rx} {y + 4} Q{x} {y + 4 + bend} {x + rx} {y + 4}", width=5.5)
    big = 1.0 if mood != "worried" else 0.92
    ry *= big
    clip = f"eye{int(x * 10)}{int(y * 10)}"
    shape = f'<ellipse cx="{x}" cy="{y}" rx="{rx}" ry="{ry}"'
    outer = x - rx - 5 if left else x + rx + 5
    inner = x + rx - 1 if left else x - rx + 1
    return (
        f'<clipPath id="{clip}">{shape}/></clipPath>{shape} fill="{IRIS}"/>'
        f'<g clip-path="url(#{clip})">'
        + f'<rect x="{x - rx}" y="{y - ry}" width="{rx * 2}" height="{ry * 0.95}" fill="{IRIS_DARK}"/>'
        + f'<ellipse cx="{x}" cy="{y + 1}" rx="{rx * 0.5}" ry="{ry * 0.5}" fill="{INK}"/>'
        + f'<ellipse cx="{x}" cy="{y + ry * 0.75}" rx="{rx * 0.6}" ry="{ry * 0.3}" fill="#8df0dc"/>'
        + "</g>"
        + f'<ellipse cx="{x + rx * 0.3}" cy="{y - ry * 0.42}" rx="{rx * 0.4}" ry="{ry * 0.29}" fill="#fff"/>'
        + f'<circle cx="{x - rx * 0.38}" cy="{y + ry * 0.38}" r="{rx * 0.19}" fill="#fff"/>'
        + path(f"M{outer} {y - ry * 0.42} Q{x} {y - ry * 1.42} {inner} {y - ry * 0.68}", width=7)
    )


def cup(x, y, turn=0, thin=1.0):
    return group(
        ellipse(0, 0, 21 * thin, 29, CREAM)
        + ellipse(0, 0, 12 * thin, 19, HAIR_DARK, width=0)
        + ellipse(-1, -2, 8 * thin, 14, HAIR, width=0),
        x,
        y,
        turn,
    )


def cat_ear(x, y, turn):
    return group(
        path("M-19 6 Q-13 -24 -2 -32 Q14 -22 19 6 Z", CREAM) + flat("M-9 1 Q-6 -15 -1 -20 Q7 -13 9 1 Z", HAIR), x, y, turn
    )


def head_side(sway=0.0, mood="open", mouth="open"):
    """`sway` lifts the hair behind, from -1 to 1."""
    s = sway * 9
    behind = path(
        f"M10 -84 C-46 -92 -88 -52 -90 -6 C-94 14 -112 {24 - s} -130 {24 - s * 1.6} "
        f"C-116 {38 - s} -106 {40 - s} -98 {38 - s} C-104 {52 - s} -116 {58 - s} -128 {60 - s * 1.5} "
        f"C-104 {72 - s} -84 {68 - s * 0.7} -72 58 C-70 70 -78 {80 - s * 0.6} -84 {84 - s * 0.6} "
        "C-50 88 -20 78 10 60 Z",
        HAIR_DARK,
    )
    face = path(
        "M-46 -30 C-52 10 -48 44 -18 60 C-2 68 20 74 34 72 C54 66 68 46 70 22 C74 8 72 -14 66 -36 Z", SKIN
    )
    blush = ellipse(4, 40, 11, 6, "#ff9d8c", width=0) + ellipse(59, 38, 7, 5, "#ff9d8c", width=0)
    eyes = eye(17, 15, 15.5, 21, mood, True) + eye(55, 15, 10.5, 19.5, mood, False)
    brows = path("M2 -24 Q14 -36 27 -31", width=4) + path("M48 -31 Q57 -35 65 -27", width=4)
    lips = {
        "open": path("M30 40 Q38 44 47 39 Q46 56 37 56 Q30 54 30 40 Z", "#a8323c", width=4)
        + flat("M34 51 Q39 47 43 51 Q40 55 37 55 Z", "#ff8f8a"),
        "smile": path("M31 43 Q38 50 46 42", width=4.5),
    }[mouth]
    fringe = path(
        f"M-58 26 C-70 -44 -36 -92 18 -88 C58 -86 80 -54 76 -8 C72 -16 68 -24 64 -28 "
        f"C62 -16 58 -8 52 -2 C48 -14 44 -22 38 -28 C34 -12 24 0 12 6 C12 -8 8 -18 4 -24 "
        f"C-2 -4 -14 8 -30 14 C-34 30 -36 44 -44 58 C-54 50 -58 38 -58 26 Z",
        HAIR,
    )
    shine = flat("M-34 -44 C-16 -64 16 -70 44 -56 C26 -60 -8 -54 -28 -32 Z", HAIR_LIGHT)
    tuft = path(f"M6 -84 C0 -106 {-18 - s} {-116 + s} {-34 - s} {-108 + s} C{-20 - s} -106 -14 -98 -12 -84 Z", HAIR)
    band = path("M-40 -4 C-46 -62 -22 -96 16 -98 C32 -98 44 -92 52 -84", stroke=INK, width=19) + path(
        "M-40 -4 C-46 -62 -22 -96 16 -98 C32 -98 44 -92 52 -84", stroke=CREAM, width=9.5
    )
    return (
        behind
        + tuft
        + face
        + blush
        + eyes
        + lips
        + fringe
        + shine
        + brows
        + band
        + cat_ear(-22, -84, -30)
        + cat_ear(34, -96, 8)
        + cup(-42, 12, 4)
    )


def hair_front():
    return path(
        "M0 -86 C-58 -88 -90 -48 -88 4 C-88 34 -96 54 -110 66 C-96 70 -84 68 -76 64 "
        "C-76 82 -84 94 -94 102 C-74 104 -56 98 -48 88 C-46 98 -48 106 -52 112 C-34 108 -20 100 -14 88 "
        "H14 C20 100 34 108 52 112 C48 106 46 98 48 88 C56 98 74 104 94 102 C84 94 76 82 76 64 "
        "C84 68 96 70 110 66 C96 54 88 34 88 4 C90 -48 58 -88 0 -86 Z",
        HAIR_DARK,
    )


def head_front(mood="open", mouth="smile", droop=0.0):
    face = path("M-64 -30 C-70 14 -60 46 -30 64 C-14 74 14 74 30 64 C60 46 70 14 64 -30 Z", SKIN)
    blush = ellipse(-42, 40, 11, 6, "#ff9d8c", width=0) + ellipse(42, 40, 11, 6, "#ff9d8c", width=0)
    eyes = eye(-31, 16, 16, 22, mood, True) + eye(31, 16, 16, 22, mood, False)
    worried = mood == "worried"
    brows = (
        path("M-48 -22 Q-36 -32 -20 -36", width=4.5) + path("M48 -22 Q36 -32 20 -36", width=4.5)
        if worried
        else path("M-45 -25 Q-32 -33 -20 -27", width=4) + path("M45 -25 Q32 -33 20 -27", width=4)
    )
    lips = {
        "smile": path("M-9 44 Q0 52 9 44", width=4.5),
        "cat": path("M-11 44 Q-5 51 0 45 Q5 51 11 44", width=4.5),
        "wave": path("M-13 49 Q-8 42 -4 48 Q0 54 4 48 Q8 42 13 49", width=4.5),
        "open": path("M-11 42 Q0 46 11 42 Q10 58 0 58 Q-10 58 -11 42 Z", "#a8323c", width=4)
        + flat("M-6 53 Q0 48 6 53 Q3 57 0 57 Q-3 57 -6 53 Z", "#ff8f8a"),
        "asleep": ellipse(0, 48, 5, 4 + droop, "#a8323c", width=3.5),
    }[mouth]
    fringe = path(
        "M-72 40 C-88 -46 -50 -88 0 -88 C50 -88 88 -46 72 40 C64 28 58 8 57 -12 C54 -4 49 0 44 1 "
        "C43 -10 39 -20 34 -26 C30 -12 24 -4 14 1 C13 -11 9 -21 4 -28 C-1 -14 -8 -4 -20 2 "
        "C-20 -10 -23 -18 -28 -25 C-33 -13 -40 -5 -48 0 C-50 -5 -52 -9 -55 -13 C-57 8 -64 28 -72 40 Z",
        HAIR,
    )
    shine = flat("M-50 -40 C-28 -66 28 -68 52 -38 C30 -54 -24 -54 -44 -28 Z", HAIR_LIGHT)
    tuft = path("M-6 -84 C-8 -104 8 -118 28 -114 C16 -108 10 -98 12 -84 Z", HAIR)
    curve = "M-74 0 C-80 -66 -44 -100 0 -100 C44 -100 80 -66 74 0"
    band = path(curve, stroke=INK, width=19) + path(curve, stroke=CREAM, width=9.5)
    return (
        tuft
        + face
        + blush
        + eyes
        + lips
        + fringe
        + shine
        + brows
        + band
        + cat_ear(-46, -86, -26)
        + cat_ear(46, -86, 26)
        + cup(-77, 12, 6, 0.8)
        + cup(77, 12, -6, 0.8)
    )


# --- The body.


def book(turn=0.0, x=0.0, y=0.0):
    return group(
        path("M-26 -33 H24 Q28 -33 28 -29 V29 Q28 33 24 33 H-26 Z", COVER)
        + flat("M-26 -33 H-17 V33 H-26 Z", COVER_DARK)
        + ellipse(6, -3, 13, 13, CREAM, width=0)
        + flat("M0 -11 L16 -3 L0 5 Z", HAIR)
        + path("M-6 21 H18", stroke=CREAM, width=4.5),
        x,
        y,
        turn,
    )


def shoe(x, y, turn):
    return group(
        path("M-11 -10 H10 C12 0 26 0 28 11 Q28 15 23 15 H-11 Q-15 15 -15 9 Z", CREAM)
        + flat("M-14 9 H27 Q28 15 23 15 H-11 Q-14 15 -14 9 Z", HAIR)
        + path("M4 -4 L10 -7 M8 1 L14 -2", width=3),
        x,
        y,
        turn,
    )


def run(at):
    """One moment of a stride, `at` from 0 to 1."""
    turn = at * 2 * math.pi
    bob = -abs(math.sin(turn)) * 13
    hip_x, hip_y = 190, 288 + bob

    def leg(phase, shade):
        swing = math.sin(turn + phase)
        thigh = 8 + 52 * swing
        # The knee folds while the leg comes forward.
        fold = 22 + 74 * max(0.0, math.cos(turn + phase)) ** 1.2 + 12 * (1 - abs(swing))
        knee = reach(hip_x + 2, hip_y, thigh, 34)
        ankle = reach(*knee, thigh - fold, 31)
        skin = SKIN_DARK if shade else SKIN
        sock = limb([knee, ankle], 13, skin) + limb([reach(*ankle, thigh - fold + 180, 9), ankle], 13, CREAM)
        cloth = SHORTS_DARK if shade else SHORTS
        cuff = reach(hip_x + 2, hip_y, thigh, 22)
        foot = shoe(*reach(*ankle, thigh - fold, 7), -(thigh - fold) * 0.9)
        return foot + sock + limb([(hip_x + 2, hip_y), cuff], 25, cloth)

    def arm(phase, shade):
        swing = math.sin(turn + phase)
        upper = 48 * swing - 8
        shoulder = (194 + (6 if shade else -6), 230 + bob)
        elbow = reach(*shoulder, upper, 27)
        hand = reach(*elbow, upper + 88, 23)
        sleeve = CREAM_DARK if shade else CREAM
        held = book(12 - upper * 0.4, hand[0] + 8, hand[1] - 14) if shade else ""
        return held + ellipse(*reach(*elbow, upper + 88, 28), 9, 9, SKIN) + limb([shoulder, elbow, hand], 19, sleeve)

    s = math.sin(turn * 2 + 0.6)
    flow = 7 * s
    tails = path(
        f"M176 214 C150 {206 + flow} 128 {226 - flow} 96 {212 + flow * 1.4} L88 {236 + flow * 1.6} "
        f"C122 {250 - flow} 150 {234 + flow} 182 236 Z",
        SCARF_DARK,
    ) + path(
        f"M176 210 C152 {216 - flow} 140 {244 + flow} 108 {248 - flow * 1.3} L114 {272 - flow * 1.5} "
        f"C146 {266 + flow} 166 {248 - flow} 186 234 Z",
        SCARF,
    )
    trunk = path("M172 222 C162 246 162 270 166 290 Q190 302 216 290 C220 266 218 242 212 222 Z", CREAM) + flat(
        "M173 226 C164 250 164 270 168 289 Q176 293 184 294 C176 270 176 248 182 226 Z", CREAM_DARK
    )
    collar = path("M168 214 Q194 232 220 212 Q224 226 214 232 Q192 244 172 232 Q164 224 168 214 Z", SCARF)
    body = group(tails, 0, bob) + arm(math.pi, True) + leg(math.pi, True) + leg(0, False)
    return (
        body
        + group(trunk, 0, bob)
        + arm(0, False)
        + group(collar, 0, bob)
        + group(head_side(sway=s), 196, 142 + bob * 1.15, 4 + 2 * math.sin(turn * 2))
    )


def sitting(shade=True):
    legs = path("M128 338 C120 306 150 292 200 296 C250 292 280 306 272 338 C262 356 138 356 128 338 Z", SHORTS)
    shins = limb([(146, 340), (214, 350)], 17, SKIN) + limb([(254, 340), (186, 350)], 17, SKIN)
    feet = shoe(236, 350, 8) + group(shoe(0, 0, -8), 164, 350, 0).replace("scale(1.0)", "scale(-1 1)", 1)
    trunk = path("M164 226 C146 256 146 290 152 318 Q200 334 248 318 C254 290 254 256 236 226 Z", CREAM) + flat(
        "M166 230 C148 258 148 290 154 317 Q162 320 172 322 C162 290 164 256 178 230 Z", CREAM_DARK
    )
    collar = path("M160 216 Q200 238 240 216 Q246 230 234 237 Q200 252 166 237 Q154 230 160 216 Z", SCARF)
    return legs + feet + shins + trunk + collar


def open_book(x, y, lift=0.0):
    return group(
        path(f"M0 -26 Q-32 -40 -58 -30 V28 Q-32 18 0 32 Q32 18 58 28 V-30 Q32 -40 0 -26 Z", COVER)
        + path("M0 -26 V32", width=4)
        + ellipse(29, -3, 12, 12, CREAM, width=0)
        + flat("M24 -10 L38 -3 L24 4 Z", HAIR)
        + path(f"M-46 -14 Q-28 -20 -12 -14 M-46 -2 Q-28 -8 -12 -2", stroke=CREAM, width=4),
        x,
        y + lift,
    )


def arms(hands, sleeve=CREAM):
    (lx, ly), (rx, ry) = hands
    return (
        limb([(168, 246), (146, 284), (lx, ly + 8)], 19, sleeve)
        + limb([(232, 246), (254, 284), (rx, ry + 8)], 19, sleeve)
        + ellipse(lx + 5, ly + 1, 10, 9, SKIN)
        + ellipse(rx - 5, ry + 1, 10, 9, SKIN)
    )


def read(at):
    """Reads, breathes, and blinks once."""
    breath = math.sin(at * 2 * math.pi) * 2.5
    mood = "closed" if 0.45 < at < 0.6 else "open"
    head = 200, 140 + breath
    return (
        group(hair_front(), *head)
        + sitting()
        + group(head_front(mood, "smile"), *head)
        + open_book(200, 284, breath)
        + arms([(148, 302 + breath), (252, 302 + breath)])
    )


def sleep(at):
    """Asleep on a pile of books."""
    breath = math.sin(at * 2 * math.pi)
    pile = (
        path("M96 330 H306 Q312 330 312 336 V356 H96 Q88 356 88 343 Q88 330 96 330 Z", SHORTS)
        + flat("M104 338 H309 V349 H104 Z", CREAM)
        + path("M112 304 H296 Q302 304 302 310 V330 H112 Q104 330 104 317 Q104 304 112 304 Z", COVER)
        + flat("M120 311 H299 V322 H120 Z", CREAM)
    )
    back = path(f"M232 330 C236 {262 - breath * 3} 296 {240 - breath * 4} 330 292 C346 318 348 340 346 356 H232 Z", CREAM)
    back += flat(f"M250 354 C262 {300 - breath * 2} 296 {276 - breath * 3} 328 296 C342 320 345 340 343 354 Z", CREAM_DARK)
    head = group(hair_front() + head_front("closed", "asleep", breath * 1.5), 188, 226 - breath * 1.5, -14)
    sleeves = limb([(300, 320), (238, 318), (150, 310)], 21, CREAM) + ellipse(140, 309, 10, 9, SKIN)

    def z(shift, size):
        t = (at + shift) % 1
        return group(
            path("M-9 -9 H9 L-9 9 H9", stroke=INK, width=10) + path("M-9 -9 H9 L-9 9 H9", stroke=SCARF, width=5),
            292 + 34 * t + 6 * math.sin(t * 6),
            150 - 84 * t,
            8,
            size * (0.5 + t * 0.7),
        ).replace("<g ", f'<g opacity="{min(1, 4 * t, 3.4 * (1 - t)):.2f}" ', 1)

    return back + pile + head + sleeves + z(0, 1.1) + z(0.5, 1.1)


def worry(at):
    """Something did not work: she trembles, and a drop of sweat runs down."""
    shake = math.sin(at * 4 * math.pi) * 1.6
    legs = "".join(
        limb([(x, 300), (x + d, 336)], 14, SKIN) + limb([(x + d, 328), (x + d, 336)], 14, CREAM) for x, d in ((180, -2), (220, 2))
    )
    feet = shoe(220, 346, 0) + group(shoe(0, 0, 0), 180, 346).replace("scale(1.0)", "scale(-1 1)", 1)
    shorts = path("M156 288 H244 L250 316 H206 L200 306 L194 316 H150 Z", SHORTS)
    trunk = path("M166 226 C152 250 150 276 152 296 Q200 308 248 296 C250 276 248 250 234 226 Z", CREAM)
    collar = path("M160 216 Q200 238 240 216 Q246 230 234 237 Q200 252 166 237 Q154 230 160 216 Z", SCARF)
    t = at
    drop = group(
        path("M0 -16 C10 -2 12 4 12 9 A12 12 0 0 1 -12 9 C-12 4 -10 -2 0 -16 Z", "#8fdcff"),
        284,
        74 + 34 * t,
    ).replace("<g ", f'<g opacity="{min(1, 6 * t, 5 * (1 - t)):.2f}" ', 1)
    head = group(head_front("worried", "wave"), 200 + shake, 138)
    hold = book(0, 200, 270) + arms([(172, 274), (228, 274)])
    return group(hair_front(), 200 + shake, 138) + legs + feet + shorts + trunk + collar + head + hold + drop


POSES = {"run": (run, 12), "read": (read, 12), "sleep": (sleep, 16), "worry": (worry, 12)}


def frame(inside):
    svg = f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {SIZE} {SIZE}">{inside}</svg>'
    data = resvg_py.svg_to_bytes(svg_string=svg, width=OUT, height=OUT)
    return Image.open(io.BytesIO(bytes(data))).convert("RGBA")


def main():
    folder = Path(sys.argv[1]) if len(sys.argv) > 1 else Path(__file__).parent
    for name, (draw, count) in POSES.items():
        strip = Image.new("RGBA", (OUT * count, OUT))
        for ix in range(count):
            strip.paste(frame(draw(ix / count)), (OUT * ix, 0))
        strip.quantize(255, method=Image.Quantize.FASTOCTREE, dither=Image.Dither.NONE).save(
            folder / f"{name}.png", optimize=True
        )


if __name__ == "__main__":
    main()
