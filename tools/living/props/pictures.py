"""Flat pictures on the props: painted marks, labels, playing cards, screens
and a sign. All of them are drawn here, and their marks mean nothing.

A picture is rows from the bottom to the top of red, green, blue and alpha,
from 0 to 1. `sheet()` lays all of them on one picture for Blender."""
import math
import random

import numpy as np


class Canvas:
    """A picture `wide` x `high` units large, drawn with soft edges."""

    def __init__(self, wide, high, dots, back=(0, 0, 0, 0)):
        self.dots = dots
        self.rows, self.columns = int(round(high * dots)), int(round(wide * dots))
        self.y, self.x = np.mgrid[0:self.rows, 0:self.columns].astype(float)
        self.x, self.y = (self.x + 0.5) / dots, (self.y + 0.5) / dots
        self.wide, self.high = wide, high
        self.seen = np.zeros((self.rows, self.columns, 4)) + back

    def fill(self, distance, colour, share=1.0):
        """Paints where `distance` (in units, under 0 inside) is."""
        cover = np.clip(0.5 - distance * self.dots, 0, 1)[..., None] * share
        self.seen[..., :3] = self.seen[..., :3] * (1 - cover) + np.array(colour[:3]) * cover
        self.seen[..., 3:] = self.seen[..., 3:] * (1 - cover) + cover
        return self

    def line(self, a, b, width, colour, share=1.0):
        ax, ay, bx, by = *a, *b
        span = max((bx - ax) ** 2 + (by - ay) ** 2, 1e-12)
        t = np.clip(((self.x - ax) * (bx - ax) + (self.y - ay) * (by - ay)) / span, 0, 1)
        return self.fill(np.hypot(self.x - ax - t * (bx - ax), self.y - ay - t * (by - ay)) - width / 2, colour, share)

    def disc(self, x, y, r, colour, share=1.0):
        return self.fill(np.hypot(self.x - x, self.y - y) - r, colour, share)

    def ring(self, x, y, r, width, colour, start=-180, end=180, share=1.0):
        angle = np.degrees(np.arctan2(self.y - y, self.x - x))
        inside = (angle >= start) & (angle <= end)
        distance = np.abs(np.hypot(self.x - x, self.y - y) - r) - width / 2
        return self.fill(np.where(inside, distance, 9), colour, share)

    def rect(self, x0, y0, x1, y1, colour, share=1.0, soft=0.0):
        """`soft` rounds the corners."""
        dx = np.abs(self.x - (x0 + x1) / 2) - (x1 - x0) / 2 + soft
        dy = np.abs(self.y - (y0 + y1) / 2) - (y1 - y0) / 2 + soft
        return self.fill(np.hypot(np.maximum(dx, 0), np.maximum(dy, 0)) + np.minimum(np.maximum(dx, dy), 0) - soft, colour, share)

    def frame(self, x0, y0, x1, y1, width, colour, share=1.0):
        for a, b in (((x0, y0), (x1, y0)), ((x1, y0), (x1, y1)), ((x1, y1), (x0, y1)), ((x0, y1), (x0, y0))):
            self.line(a, b, width, colour, share)
        return self

    def glyph(self, number, x, y, tall, width, colour, share=1.0):
        """One invented sign with its lower left corner at x, y."""
        u = tall / 4
        for kind, *at in GLYPHS[number % len(GLYPHS)]:
            if kind == "l":
                self.line((x + at[0] * u, y + at[1] * u), (x + at[2] * u, y + at[3] * u), width, colour, share)
            elif kind == "d":
                self.disc(x + at[0] * u, y + at[1] * u, width * 0.8, colour, share)
            else:
                self.ring(x + at[0] * u, y + at[1] * u, at[2] * u, width, colour, at[3], at[4], share)
        return self

    def words(self, seed, x, y, length, tall, width, colour, share=1.0):
        """A row of small signs."""
        pick, end = random.Random(seed), x + length
        while x < end:
            if pick.random() < 0.82:
                self.glyph(pick.randrange(len(GLYPHS)), x, y, tall, width, colour, share)
            x += tall * 0.86
        return self


# Lines (from, to), dots, and arcs (middle, radius, from and to degrees) on a
# grid of 3 by 4.
GLYPHS = [
    [("a", 1.5, 2.6, 1.2, -180, 0), ("l", 1.5, 0, 1.5, 1.4), ("d", 1.5, 3.4)],
    [("l", 0.3, 0.4, 2.7, 0.4), ("l", 0.3, 3.6, 2.7, 3.6), ("a", 1.5, 2, 0.7, -180, 180)],
    [("l", 0.4, 0, 0.4, 4), ("a", 0.4, 2, 1.6, -90, 90), ("d", 1.1, 2)],
    [("l", 0.2, 0.2, 1.5, 2.2), ("l", 1.5, 2.2, 2.8, 0.2), ("l", 0.4, 3.6, 2.6, 3.6)],
    [("a", 1.5, 1.3, 1.2, 0, 180), ("l", 0.3, 1.3, 0.3, 0), ("l", 1.5, 4, 1.5, 3.1), ("d", 2.6, 0.2)],
    [("l", 0.3, 4, 0.3, 1.2), ("l", 0.3, 1.2, 2.6, 1.2), ("l", 1.5, 2.6, 2.6, 2.6), ("d", 1.5, 0.2)],
    [("a", 1.5, 2, 1.3, -60, 180), ("d", 1.5, 2), ("l", 0.2, 0.2, 1.2, 0.2)],
    [("l", 0.4, 0.2, 2.6, 3.8), ("d", 0.6, 3.3), ("d", 2.4, 0.7)],
    [("l", 0.3, 0, 0.3, 2.4), ("l", 1.5, 1.2, 1.5, 4), ("l", 2.7, 0, 2.7, 2.4)],
    [("a", 0.3, 3.8, 2.2, -90, 0), ("a", 2.7, 0.2, 1.4, 90, 180), ("d", 0.5, 0.4)],
    [("l", 0.3, 2, 2.7, 2), ("a", 1.5, 2, 1.8, 40, 140), ("a", 1.5, 2, 1.8, -140, -40)],
    [("l", 0.3, 3.7, 1.5, 2.6), ("l", 1.5, 2.6, 2.7, 3.7), ("l", 0.3, 2.1, 1.5, 1), ("l", 1.5, 1, 2.7, 2.1), ("d", 1.5, 0.1)],
]
WHITE, DARK, YELLOW, RED = (0.78, 0.76, 0.7), (0.06, 0.06, 0.065), (0.75, 0.52, 0.1), (0.55, 0.11, 0.06)
PAPER = [(0.62, 0.57, 0.44), (0.5, 0.2, 0.1), (0.13, 0.3, 0.32), (0.58, 0.42, 0.12), (0.22, 0.3, 0.16), (0.6, 0.58, 0.55)]


def stencil(kind, colour):
    """A painted mark for the side of a crate, one unit wide and half high."""
    c = Canvas(1.0, 0.5, 512)
    if kind == 0:
        c.ring(0.2, 0.25, 0.13, 0.03, colour, -150, 150).disc(0.2, 0.25, 0.05, colour)
        c.words(4, 0.42, 0.27, 0.5, 0.11, 0.018, colour).words(9, 0.42, 0.13, 0.32, 0.07, 0.012, colour)
    elif kind == 1:
        for k in range(3):
            c.line((0.1 + k * 0.09, 0.1), (0.2 + k * 0.09, 0.25), 0.032, colour).line((0.2 + k * 0.09, 0.25), (0.1 + k * 0.09, 0.4), 0.032, colour)
        c.words(17, 0.5, 0.17, 0.4, 0.16, 0.024, colour)
    elif kind == 2:
        c.frame(0.08, 0.08, 0.42, 0.42, 0.02, colour).glyph(6, 0.17, 0.14, 0.22, 0.03, colour)
        c.words(23, 0.5, 0.3, 0.4, 0.09, 0.015, colour).rect(0.5, 0.1, 0.88, 0.2, colour, 0.9)
    else:
        c.glyph(3, 0.1, 0.1, 0.32, 0.042, colour).glyph(10, 0.4, 0.1, 0.32, 0.042, colour).glyph(5, 0.68, 0.1, 0.32, 0.042, colour)
    return c.seen


def stripes(a, b, count=5, lean=1.0):
    c = Canvas(1.0, 0.25, 512, (*a, 1))
    share = (c.x * count + c.y * count * lean) % 1
    return c.fill((np.abs(share - 0.5) - 0.25) / count, b).seen


def label(seed, paper):
    """A label that goes round a tin: a band, signs and a round picture."""
    pick = random.Random(seed)
    c = Canvas(1.0, 0.5, 400, (*PAPER[paper], 1))
    ink, other = (DARK, WHITE) if sum(PAPER[paper]) > 1.2 else (WHITE, YELLOW)
    c.rect(0, 0, 1, 0.06, ink).rect(0, 0.42, 1, 0.47, other)
    for half in (0.0, 0.5):
        c.disc(half + 0.13, 0.24, 0.1, other).glyph(pick.randrange(12), half + 0.085, 0.17, 0.14, 0.02, ink)
        c.words(seed + 1, half + 0.26, 0.25, 0.2, 0.1, 0.016, ink).words(seed + 2, half + 0.26, 0.13, 0.18, 0.045, 0.008, ink)
    return c.seen


def tag(seed, paper):
    """A paper stuck on a box, with a row of bars."""
    pick = random.Random(seed)
    c = Canvas(0.6, 0.4, 500, (*PAPER[paper], 1))
    c.words(seed, 0.04, 0.28, 0.4, 0.07, 0.012, DARK).words(seed + 5, 0.04, 0.2, 0.3, 0.04, 0.007, DARK)
    x = 0.05
    while x < 0.52:
        w = pick.choice((0.006, 0.012, 0.02))
        c.rect(x, 0.04, x + w, 0.15, DARK)
        x += w + pick.choice((0.008, 0.014))
    return c.seen


def card(seed, colour):
    c = Canvas(0.6, 0.9, 420).rect(0.0, 0.0, 0.6, 0.9, (0.8, 0.77, 0.68), soft=0.05)
    c.rect(0.05, 0.05, 0.55, 0.85, colour, soft=0.03).rect(0.08, 0.3, 0.52, 0.6, (0.82, 0.8, 0.72), soft=0.02)
    return c.glyph(seed, 0.2, 0.34, 0.22, 0.035, colour).glyph(seed, 0.09, 0.7, 0.09, 0.016, WHITE).glyph(seed, 0.42, 0.1, 0.09, 0.016, WHITE).seen


def card_back():
    """Mostly pale, so that a fan of cards shows in somebody's hand."""
    c = Canvas(0.6, 0.9, 420).rect(0, 0, 0.6, 0.9, (0.8, 0.77, 0.68), soft=0.05).rect(0.06, 0.06, 0.54, 0.84, (0.46, 0.09, 0.06), soft=0.03)
    c.rect(0.085, 0.085, 0.515, 0.815, (0.78, 0.74, 0.64), soft=0.03)
    for k in range(1, 4):
        c.ring(0.3, 0.45, 0.055 * k, 0.014, (0.46, 0.09, 0.06))
    return c.seen


def terminal(seed, ink, second, wide=1.0, high=0.62):
    """A lit screen: a row of signs, a graph, bars and a round map."""
    pick = random.Random(seed)
    c = Canvas(wide, high, 640, (*(np.array(ink) * 0.055), 1))
    dim = np.array(ink) * 0.55
    c.rect(0.03, high - 0.09, wide - 0.03, high - 0.03, dim).words(seed, 0.05, high - 0.08, wide * 0.5, 0.04, 0.009, (0.01, 0.02, 0.02))
    left = wide * 0.42
    x, y, r = left / 2 + 0.03, high * 0.44, min(high * 0.27, left / 2)
    c.ring(x, y, r, 0.006, dim).ring(x, y, r * 0.63, 0.005, dim).ring(x, y, r * 0.82, r * 0.3, ink, 20, 75, 0.7)
    c.disc(x + r * 0.3, y - r * 0.25, 0.014, second).disc(x - r * 0.45, y + r * 0.3, 0.012, ink)
    points = [(left + 0.1 + (wide - left - 0.15) * k / 14, high * (0.5 + 0.13 * math.sin(k * 0.9 + seed) + 0.05 * pick.random())) for k in range(15)]
    for a, b in zip(points, points[1:]):
        c.line(a, b, 0.009, second)
    c.line((left + 0.06, high * 0.34), (wide - 0.04, high * 0.34), 0.004, dim)
    for k in range(4):
        y = high * (0.26 - 0.06 * k)
        c.words(seed + 3 + k, left + 0.09, y, (wide - left) * pick.uniform(0.3, 0.6), min(0.03, high * 0.036), 0.006, ink)
    # The lines that a cheap screen is drawn in.
    c.seen[..., :3] *= (0.8 + 0.2 * (np.arange(c.rows) % 4 < 2))[:, None, None]
    return c.seen


def sign():
    """The food stand's sign: four large signs and a bowl between two lines."""
    warm, cold = (1.0, 0.5, 0.13), (0.16, 0.85, 0.78)
    c = Canvas(3.6, 0.8, 380, (0.035, 0.02, 0.016, 1))
    for n, glyph in enumerate((1, 4, 10, 3)):
        c.glyph(glyph, 1.2 + n * 0.56, 0.18, 0.44, 0.06, warm)
    c.ring(0.6, 0.42, 0.25, 0.055, cold, -180, 0).line((0.29, 0.43), (0.91, 0.43), 0.055, cold)
    for k in range(3):
        x = 0.46 + k * 0.14
        c.line((x, 0.51), (x + 0.03, 0.57), 0.03, warm).line((x + 0.03, 0.57), (x, 0.65), 0.03, warm)
    return c.line((0.1, 0.07), (3.5, 0.07), 0.028, cold).line((0.1, 0.73), (3.5, 0.73), 0.028, cold).seen


def gauge():
    c = Canvas(1, 1, 256, (0.7, 0.67, 0.58, 1))
    for k in range(9):
        a = math.radians(-40 + k * 32.5)
        c.line((0.5 + 0.34 * math.cos(a), 0.5 + 0.34 * math.sin(a)), (0.5 + 0.43 * math.cos(a), 0.5 + 0.43 * math.sin(a)), 0.03, DARK)
    return c.ring(0.5, 0.5, 0.39, 0.06, RED, -40, 20).line((0.5, 0.5), (0.27, 0.72), 0.035, DARK).disc(0.5, 0.5, 0.06, DARK).seen


def rug():
    """A woven pattern for a mat."""
    c = Canvas(2.0, 1.0, 300, (0.23, 0.12, 0.08, 1))
    for x in (0.08, 0.18, 1.82, 1.92):
        c.line((x, 0), (x, 1), 0.035, (0.5, 0.36, 0.17))
    for k in range(9):
        x = 0.36 + k * 0.16
        for y in (0.25, 0.5, 0.75):
            c.fill(np.abs(c.x - x) + np.abs(c.y - y) - 0.07, (0.5, 0.36, 0.17) if (k + int(y * 4)) % 2 else (0.15, 0.24, 0.24))
    return c.seen


def bands(back, *lines, across=False):
    """Broad woven lines along a cloth, or `across` it: (place, width,
    colour)."""
    c = Canvas(1.0, 1.0, 256, (*back, 1))
    for place, width, colour in lines:
        c.line(*(((place, -0.1), (place, 1.1)) if across else ((-0.1, place), (1.1, place))), width, colour)
    return c.seen


PICTURES = {
    "mark0": lambda: stencil(0, WHITE), "mark1": lambda: stencil(1, YELLOW), "mark2": lambda: stencil(2, WHITE), "mark3": lambda: stencil(3, DARK),
    "hazard": lambda: stripes((0.62, 0.42, 0.06), (0.05, 0.05, 0.05)), "redwhite": lambda: stripes((0.62, 0.6, 0.55), RED, 4),
    **{f"label{n}": (lambda n=n: label(n * 11, n)) for n in range(6)}, **{f"tag{n}": (lambda n=n: tag(n * 7 + 1, (0, 5, 3)[n])) for n in range(3)},
    "card0": lambda: card(0, (0.45, 0.09, 0.06)), "card1": lambda: card(6, (0.1, 0.24, 0.3)), "card2": lambda: card(9, (0.38, 0.27, 0.07)), "card3": lambda: card(2, (0.12, 0.22, 0.1)),
    "cardback": card_back, "sign": sign, "gauge": gauge, "rug": rug,
    "screen0": lambda: terminal(3, (0.3, 0.95, 0.8), (1.0, 0.62, 0.2)), "screen1": lambda: terminal(8, (1.0, 0.6, 0.18), (0.4, 0.95, 0.85), 0.62, 0.9), "screen2": lambda: terminal(12, (0.35, 0.8, 1.0), (0.95, 0.9, 0.6), 0.6, 0.4),
    "awning": lambda: bands((0.36, 0.10, 0.06), *[((k + 0.5) / 7, 1 / 14, (0.47, 0.38, 0.25)) for k in range(7)], across=True),
    "blanket": lambda: bands((0.16, 0.2, 0.17), (0.12, 0.05, (0.45, 0.33, 0.14)), (0.22, 0.02, (0.45, 0.33, 0.14)), (0.78, 0.02, (0.4, 0.12, 0.07)), (0.88, 0.05, (0.4, 0.12, 0.07))),
}
SIDE, GAP = 4096, 8


def sheet():
    """All pictures on one, and where each lies: left, bottom, width and
    height from 0 to 1."""
    out, places = np.zeros((SIDE, SIDE, 4)), {}
    drawn = sorted(((name, draw()) for name, draw in PICTURES.items()), key=lambda one: -one[1].shape[0])
    x = y = tall = 0
    for name, seen in drawn:
        rows, columns = seen.shape[:2]
        if x + columns + 2 * GAP > SIDE:
            x, y, tall = 0, y + tall, 0
        around = np.pad(seen, ((GAP, GAP), (GAP, GAP), (0, 0)), mode="edge")
        out[y:y + rows + 2 * GAP, x:x + columns + 2 * GAP] = around
        places[name] = ((x + GAP) / SIDE, (y + GAP) / SIDE, columns / SIDE, rows / SIDE)
        x, tall = x + columns + 2 * GAP, max(tall, rows + 2 * GAP)
    if y + tall > SIDE:
        raise ValueError("the pictures do not fit one sheet")
    return out, places


if __name__ == "__main__":
    import sys

    from PIL import Image

    out, places = sheet()
    seen = out[::-1, :, :3] * out[::-1, :, 3:] + 0.25 * (1 - out[::-1, :, 3:])
    Image.fromarray((seen * 255).astype(np.uint8)).resize((1400, 1400), Image.LANCZOS).save(sys.argv[1])
    print(places)
