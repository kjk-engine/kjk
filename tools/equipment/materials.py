"""The materials of the garments, and the wear on them.

Every function gets the canvas, the dots that it paints and the settings of the look. Colours are given as the screen shows
them, from 0 to 1, and are turned into linear light here. No light is painted into the colours.
"""
from __future__ import annotations

import numpy as np
import torch

from canvas import T, ramp

F0 = {"steel": (0.60, 0.575, 0.54), "iron": (0.50, 0.485, 0.47), "aluminium": (0.80, 0.80, 0.81), "brass": (0.80, 0.67, 0.36), "titanium": (0.48, 0.45, 0.41), "dark": (0.17, 0.17, 0.18)}
GRIME, DUST, SOIL = (0.060, 0.050, 0.040), (0.24, 0.20, 0.155), (0.17, 0.148, 0.12)


def lin(c) -> np.ndarray:
    """A colour as the screen shows it, in linear light. It can also be written as #rrggbb."""
    if isinstance(c, str):
        c = [int(c[k : k + 2], 16) / 255 for k in (1, 3, 5)]
    return np.asarray(c, float) ** 2.2


# ------------------------------------------------------------------ hard things


def shell(c, i, p):
    """Hard painted plates: a satin lacquer over a grey ground coat, over metal. Its colour is even, and hands and cloth have made its
    shine uneven. So the light shows the wear, and no clouds lie on the colour."""
    big, mid, small = c.noise(i, 0.12, 3), c.noise(i, 0.02, 4, 4), c.noise(i, 0.004, 5, 3)
    c.fill(i, lin(p["colour"]), p.get("rough", 0.42) - 0.12, 0.0)
    c.tint(i, 0.965 + 0.05 * big + 0.02 * (small - 0.5))
    wiped = torch.maximum(c.streaks(i, 0.006, 0.09, 70, 8), c.streaks(i, 0.005, 0.07, 20, 9))
    c.roughen(i, (mid - 0.5) * 0.14 + (small - 0.5) * 0.05 + 0.10 * ramp(wiped, 0.62, 0.92))


def chips(c, i, p, under=(0.16, 0.16, 0.165), metal="steel"):
    """Paint that came off along edges and in small flakes. First the grey ground coat shows, and then the metal."""
    wear = p.get("wear", 0.5)
    e = c.edge(0.0018, 26.0, 170.0)[i]
    if not wear:
        c.tint(i, 1 - 0.10 * e)
        return torch.zeros_like(e)
    wide = c.edge(0.005, 10.0, 70.0)[i]
    big, mid, small = c.noise(i, 0.075, 21, 3, 2.0), c.noise(i, 0.0085, 22, 3), c.noise(i, 0.0026, 23, 2)
    # Long stretches of an edge stay whole, and some places have lost much paint.
    q = e * (0.16 + 0.50 * wear) + wide * 0.10 + (big - 0.5) * 1.10 + (mid - 0.5) * 0.62 + (small - 0.5) * 0.30
    spots = ramp(c.noise(i, 0.0060, 24, 3, 2.2) + (c.noise(i, 0.09, 25, 3, 2.0) - 0.5) * 1.0, 1.24, 1.28) * wear
    gone = torch.maximum(ramp(q, 0.62, 0.67) * ramp(e + wide, 0.05, 0.3), spots)
    bare = ramp(q, 0.78, 0.86) * ramp(e, 0.2, 0.6)
    # The paint is thin along the whole edge, so it looks a little darker there.
    c.tint(i, 1 - 0.10 * e * (1 - gone))
    c.mix(i, gone, under, 0.62, 0.0)
    c.mix(i, bare, np.array(F0[metal]) * 0.75, 0.40, 1.0)
    c.height[i] -= 0.00022 * gone
    return gone


def scratches(c, i, p, seed=40, bright=0.10):
    """Long fine scratches in some main directions, and a few deep ones."""
    wear = p.get("wear", 0.5)
    out = torch.zeros(len(i), device=i.device)
    for k, (angle, wide, long, high) in enumerate(((78, 0.0011, 0.045, 0.90), (62, 0.0012, 0.030, 0.92), (110, 0.0012, 0.035, 0.92), (15, 0.0013, 0.028, 0.94), (-35, 0.0012, 0.040, 0.93))):
        n = c.streaks(i, wide, long, angle, seed + k)
        out = torch.maximum(out, ramp(n + 0.10 * (c.noise(i, 0.06, seed + 9 + k) - 0.5), high, 0.985))
    out = out * wear
    c.tint(i, 1 - 0.35 * out)
    c.roughen(i, 0.18 * out)
    c.height[i] -= 0.00007 * out
    return out


def grime(c, i, p, amount=0.7, colour=GRIME):
    """Dirt that stays in the hollows and along the edges of things that lie on top."""
    big, mid, small = c.noise(i, 0.05, 61), c.noise(i, 0.011, 62), c.noise(i, 0.003, 63, 2)
    low = (ramp(1 - c.near[i], 0.10, 0.75) * 1.0 + c.hollow[i] * 0.85).clamp(0, 1.4)
    # A little dirt stays along both sides of a panel gap.
    c.tint(i, 1 - 0.16 * amount * p.get("dirt", 1.0) * ramp(c.gap[i], 0.0035, 0.0) * ramp(mid + 0.5 * (big - 0.5), 0.3, 0.7))
    m = ramp(low * (0.55 + 0.75 * big) + (mid - 0.5) * 0.35 * ramp(low, 0.03, 0.3) + (small - 0.5) * 0.15 * ramp(low, 0.03, 0.3), 0.18, 0.95) * amount * p.get("dirt", 1.0)
    c.mix(i, m, colour, 0.80, 0.0)
    return m


def weather(c, i, p, amount=0.4):
    """Dust and mud that rise from the feet, blotches, and faint runs of dirty water below edges."""
    dirt = p.get("dirt", 1.0)
    high = c.pos[i, 1]
    big, mid, small = c.noise(i, 0.12, 71, 4), c.noise(i, 0.022, 72, 4), c.noise(i, 0.004, 73, 2)
    leg = ramp(high, 0.60, 0.04)
    m = ramp(leg * 0.95 + (mid - 0.5) * 0.45 + (small - 0.5) * 0.30 + (big - 0.5) * 0.25, 0.42, 1.15) * amount * dirt
    c.mix(i, m, DUST, 0.85, 0.0)
    runs = ramp(c.streaks(i, 0.003, 0.10, 90, 75), 0.74, 0.96) * ramp(mid, 0.45, 0.8) * 0.18 * dirt
    c.mix(i, runs, np.array(GRIME) * 1.6, 0.70, None)


def stains(c, i, p):
    """Old plates that nobody has polished. Grey rubs and brown dirt sit in the grain of the lacquer and cover whole faces in torn
    patches of 1 to 6 centimetres. They are dull, so the light shows them too. `stained` says how much, and the legs have more."""
    much = p.get("stained", 0.0)
    if not much:
        return
    leg = 0.75 + 0.75 * ramp(c.pos[i, 1], 0.95, 0.15)
    grain, small = c.noise(i, 0.0020, 111, 2, 2.0), c.noise(i, 0.0055, 112, 2, 1.8)
    worn = torch.maximum(c.streaks(i, 0.0035, 0.060, 84, 113), c.streaks(i, 0.0045, 0.045, 63, 114))
    broad = c.noise(i, 0.16, 115, 2, 1.8)
    for size, seed, colour, amount, low in ((0.060, 116, (0.24, 0.265, 0.28), 0.44, 0.42), (0.040, 117, (0.235, 0.195, 0.14), 0.40, 0.50)):
        patch = c.noise(i, size, seed, 3, 1.7, flow=0.6 * size) + 0.30 * (broad - 0.5) + 0.34 * (worn - 0.5)
        m = ramp(patch + 0.40 * (grain - 0.5) + 0.16 * (small - 0.5), low, low + 0.66)
        c.mix(i, (amount * much * leg * m).clamp(0, 0.8), colour, 0.62, None)


def soil(c, i, p):
    """Traces of long use on hard plates. A thin dull film of dirt lies along their edges, where no cloth or hand wipes it off, and
    things that brushed against the plate have left short dark rubs."""
    dirt = p.get("dirt", 1.0)
    big, mid, small = c.noise(i, 0.07, 91, 4), c.noise(i, 0.014, 92, 4), c.noise(i, 0.0035, 93, 3)
    film = ramp(0.75 * ramp(c.inward[i], 0.030, 0.0) + 0.55 * (big - 0.5) + 0.60 * (mid - 0.5) + 0.25 * (small - 0.5), 0.22, 1.0)
    c.mix(i, 0.32 * film * dirt, SOIL, 0.60, None)
    rubs = torch.maximum(c.streaks(i, 0.0024, 0.030, 12, 94), c.streaks(i, 0.0020, 0.022, -28, 95))
    c.mix(i, 0.34 * dirt * ramp(rubs, 0.68, 0.92) * ramp(c.noise(i, 0.05, 96, 3, 2.0), 0.58, 0.85), (0.10, 0.095, 0.085), 0.50, None)


def rubbed(c, i, p):
    """Old paint that straps, walls and weather have rubbed pale. The pale places lie along the edges and in torn patches with streaks that
    run up and down. `rubbed` from 0 to 1 says how much, and `rubbed_colour` gives them another colour."""
    much = p.get("rubbed", 0.0)
    if not much:
        return
    patch, broad, small = c.noise(i, 0.045, 121, 4, 2.2), c.noise(i, 0.12, 122, 3, 2.0), c.noise(i, 0.0035, 123, 3, 2.0)
    streak = torch.maximum(c.streaks(i, 0.0026, 0.055, 88, 124), c.streaks(i, 0.0020, 0.032, 72, 125))
    border = 0.7 * ramp(c.inward[i], 0.022, 0.0) + 0.6 * c.edge(0.004, 10.0, 70.0)[i]
    where = 0.42 * patch + 0.30 * broad + 0.24 * border
    pale = lin(p.get("rubbed_colour", (0.72, 0.70, 0.58)))
    # A thin haze lies around the worn places. In their middle, many short streaks show the pale ground.
    c.mix(i, much * 0.16 * ramp(where, 0.42, 0.66), pale, 0.62, 0.0)
    c.mix(i, much * 0.85 * ramp(where + 0.42 * (streak - 0.55) + 0.30 * (small - 0.5), 0.60, 0.72), pale, 0.62, 0.0)


def plate(c, i, p):
    shell(c, i, p)
    stains(c, i, p)
    rubbed(c, i, p)
    soil(c, i, p)
    scratches(c, i, p)
    weather(c, i, p)
    chips(c, i, p)
    grime(c, i, p)


def steel(c, i, p):
    """Brushed metal with a thin dark film in the hollows."""
    lines, big, mid = c.streaks(i, 0.0011, 0.05, p.get("angle", 0), 81), c.noise(i, 0.05, 82), c.noise(i, 0.010, 83)
    c.fill(i, np.array(F0[p.get("metal", "steel")]) * p.get("tone", 0.8), p.get("rough", 0.36), 1.0)
    if "colour" in p:
        c.base[i] = T(lin(p["colour"])).expand(len(i), 3).clone()
    c.tint(i, 0.86 + 0.18 * big + 0.10 * (lines - 0.5))
    c.roughen(i, (lines - 0.5) * 0.14 + (mid - 0.5) * 0.16)
    e = c.edge(0.002, 25, 150)[i]
    c.tint(i, 1 + 0.25 * e)
    c.roughen(i, -0.08 * e)
    scratches(c, i, {"wear": 0.5}, 85)
    grime(c, i, p, 0.8)


def dark(c, i, p):
    """The inside of slots: black and matt."""
    c.fill(i, p.get("linear", (0.030, 0.030, 0.032)), 0.70, 0.0)
    c.tint(i, 0.7 + 0.6 * c.noise(i, 0.006, 88))


def glass(c, i, p):
    c.fill(i, lin(p.get("colour", (0.2, 0.02, 0.02))), 0.12, 0.0)


# ------------------------------------------------------------------ soft things


def folds(c, i, deep: float, where=None, seed: int = 100, size: float = 1.0):
    """Creases of thick cloth. They run around the limb where it bends, and they meet at sharp angles.

    On the tight suit each limb has its own pattern, because each has its own chart. The creases run out before the next limb begins, or
    there would be a step in the cloth. A loose layer such as a skirt is one piece of cloth, whichever limb is below it."""
    x, y = c.xy[i, 0], c.xy[i, 1]
    w1, w2 = c.noise(i, 0.055 * size, seed, 2) - 0.5, c.noise(i, 0.075 * size, seed + 1, 2) - 0.5
    out, suit = torch.zeros(len(i), device=i.device), c.part[i] < 0
    for k, (angle, wide, long, share) in enumerate(((14, 0.017, 0.085, 1.0), (-22, 0.021, 0.075, 0.9), (4, 0.010, 0.060, 0.45))):
        a = np.radians(angle)
        s, t = -np.sin(a) * x + np.cos(a) * y + 0.030 * size * w1, np.cos(a) * x + np.sin(a) * y + 0.03 * size * w2
        q = torch.stack([s / (wide * size), t / (long * size), c.part[i] * 3.1 + c.limb[i] * 5.7 * suit], 1)
        from canvas import raw_noise

        n = raw_noise(q, seed + 10 + k, turn=False)
        ridge = 1 - (2 * n - 1).abs()                     # a sharp crest with soft valleys
        some = ramp(c.noise(i, 0.05 * size, seed + 20 + k, 2), 0.32, 0.72)
        out = torch.maximum(out, ridge.clamp(0, 1) ** 1.6 * some * share)
    if where is not None:
        out = out * where
    if bool(suit.any()):
        out = torch.where(suit, out * ramp(c.to_next_limb()[i], 0.001, 0.018), out)
    c.height[i] += deep * out
    return out


def bends(c, i):
    """Where a tight suit creases: at the elbows, the armpits, the waist, the crotch and the backs of the knees. From 0 to 1."""
    import charts

    out = torch.full((len(i),), 0.35, device=i.device)
    limb = c.limb[i]
    for k, name in enumerate(charts.LIMBS):
        for sign in (1,) if name == "trunk" else (1, -1):
            j = torch.nonzero(limb == k + (len(charts.LIMBS) if sign < 0 else 0))[:, 0]
            if not len(j):
                continue
            t = T(c.charts[name, sign].place(c.source[i[j]].cpu().numpy().astype(float))[1])
            if name == "trunk":
                a = torch.maximum(ramp((t - 50).abs(), 26, 6), torch.maximum(ramp(t, 24, 8), ramp((t - 85).abs(), 24, 6)))
            elif name in ("upperarm", "thigh"):
                a = torch.maximum(ramp(t, 60, 95), ramp(t, 45, 5))
            else:
                a = torch.maximum(ramp(t, 40, 5), ramp(t, 70, 100))
            out[j] = 0.25 + 0.75 * a
    return out


def creased(c, i, deep: float, where, seed: int):
    """Fine creases of cloth that sits close. They run around the limb and are about 7 mm wide and 7 cm long. They are read from the place in space
    and not from a chart, so they have no step where a chart is cut open, such as at the back of a leg."""
    import charts
    from canvas import raw_noise

    x, count = c.pos[i], len(charts.LIMBS)
    w1, w2 = c.noise(i, 0.05, seed, 2) - 0.5, c.noise(i, 0.07, seed + 1, 2) - 0.5
    along, side, arm = x[:, 1].clone(), x[:, 0].clone(), torch.zeros(len(i), dtype=torch.bool, device=i.device)
    for k in range(2 * count):          # legs and trunk stand upright, and an arm has a direction of its own
        j = torch.nonzero((c.limb[i] == k) & (c.part[i] < 0))[:, 0] if "arm" in charts.LIMBS[k % count] else []
        if len(j) > 9:
            q = x[j] - x[j].mean(0)
            way = torch.linalg.eigh(q.T @ q)[1][:, 2]
            along[j], side[j], arm[j] = q @ way, q @ torch.linalg.cross(way, T([0.0, 0.0, 1.0])), True
    out = torch.zeros(len(i), device=i.device)
    for k, (slope, wide, long, share) in enumerate(((0.16, 0.0072, 0.075, 1.0), (-0.22, 0.0084, 0.065, 0.9), (0.04, 0.0050, 0.050, 0.5))):
        q = torch.stack([(along + slope * side + 0.022 * w1) / wide, (side + 0.03 * w2) / long, x[:, 2] / long], 1)
        wave = lambda q: (1 - (2 * raw_noise(q, seed + 10 + k, turn=False) - 1).abs()).clamp(0, 1) ** 1.6  # noqa: B023, E731
        off = T([0.45, 0.0, 0.0])
        # Where the noise is flat, a crease would grow into a pale spot, so it is left out where it is still high on both of its sides.
        ridge = wave(q) * (1 - 0.95 * ramp(torch.minimum(wave(q + off), wave(q - off)), 0.40, 0.75))
        out = torch.maximum(out, ridge * ramp(c.noise(i, 0.05, seed + 20 + k, 2), 0.32, 0.72) * share)
    out = out * where
    if bool(arm.any()):
        out = torch.where(arm, out * ramp(c.to_next_limb()[i], 0.001, 0.018), out)
    c.height[i] += deep * out
    return out


def pulled(c, i, deep: float, seed: int, wide: float = 0.0065):
    """Creases of a jacket that has been worn for years. On the chest and the back they fan out from the armpits, and they end after about
    20 cm. On the sleeves they wind around the arm at about 30 degrees. They are `wide` metres wide. The numbers go from 0 in a valley to 1 on a crest."""
    import charts
    from canvas import raw_noise

    x, count = c.pos[i], len(charts.LIMBS)
    names, left = c.limb[i] % count, c.limb[i] >= count
    of = lambda *a: torch.isin(names, torch.tensor([charts.LIMBS.index(n) for n in a], device=i.device))  # noqa: E731
    out, some = torch.full((len(i),), 0.5, device=i.device), ramp(c.noise(i, 0.06, seed + 5, 2), 0.25, 0.65)

    def lay(j, q, much):
        n = raw_noise(q, seed, turn=False) * 0.7 + raw_noise(q * T([1.9, 1.3, 1.3]), seed + 1, turn=False) * 0.3
        out[j] = 0.5 + (ramp(n, 0.25, 0.75) - 0.5) * much * (0.35 + 0.65 * some[j])

    for sleeve in (of("upperarm", "forearm") & left, of("upperarm", "forearm") & ~left):
        j = torch.nonzero(sleeve)[:, 0]
        if len(j) < 99:
            continue
        p = x[j]
        out_there = torch.sign(p[:, 0].mean())
        way = torch.linalg.eigh((p - p.mean(0)).T @ (p - p.mean(0)))[1][:, 2]
        way = way * torch.sign(way[0]) * out_there                     # from the shoulder to the hand
        v = p @ way
        v = v - v.min()
        # The middle of the sleeve, for every 4 cm of its length, because an arm is a little bent.
        bins = int(v.max() / 0.04) + 1
        k = (v / v.max() * (bins - 1)).round().long()
        mid = torch.zeros((bins, 3), device=i.device).index_add_(0, k, p) / torch.bincount(k, minlength=bins).clamp(min=1)[:, None]
        at = v / v.max() * (bins - 1)
        low = at.floor().long().clamp(max=max(bins - 2, 0))
        q = p - torch.lerp(mid[low], mid[(low + 1).clamp(max=bins - 1)], (at - low)[:, None])
        e1 = torch.linalg.cross(way, T([0.0, 0.0, 1.0]))
        e1 = e1 / e1.norm()
        e2 = torch.linalg.cross(way, e1)
        turn = torch.atan2(q @ e2, q @ e1) + 10.0 * out_there * v      # a crease follows this line around the arm
        lay(j, torch.stack([torch.cos(turn) * 0.055 / wide, torch.sin(turn) * 0.055 / wide, v / 0.10], 1), 0.45 + 0.55 * ramp(v, 0.42, 0.30))
        near = p[v < 0.10]
        inner = near @ T([-float(out_there), -1.0, 0.0])
        pit = near[inner > torch.quantile(inner[:: max(1, len(inner) // 100000)], 0.97)].mean(0)
        t = torch.nonzero(of("trunk") & (torch.sign(x[:, 0]) == out_there))[:, 0]
        d = x[t] - pit
        far, angle = d[:, :2].norm(dim=1), torch.atan2(d[:, 1], -d[:, 0] * out_there)
        fan = torch.stack([angle * 0.09 / wide, far / 0.12, torch.sign(d[:, 2]) * 9.0 + float(out_there)], 1)
        lay(t, fan, ramp(far, 0.02, 0.05) * ramp(far, 0.24, 0.09))
    c.height[i] += deep * out
    return out


def pale_of(p):
    """The colour of worn places in cloth and leather."""
    return lin(p["faded_colour"]) if "faded_colour" in p else lin(p["colour"]) * 2.3 + 0.012


def faded(c, i, p, seed=190, even=0.25):
    """Where the sun and long wear have made cloth and leather paler: the thighs, the knees and the seat of trousers, and the
    shoulders and the upper back of shirts and vests. `faded` from 0 to 1 says how much, and `faded_colour` is the colour of worn places.
    `seat` from 0 to 1 makes the seat of trousers paler than the rest, for trousers that were sat in for years.
    `even` from 0 to 1 says how evenly it lies. Leather is rubbed in patches, and cloth fades softly."""
    much = p.get("faded", 0.0)
    if not much:
        return
    y, n = c.pos[i, 1], c.fine[i]
    legs = ramp(n[:, 2], 0.15, 0.85) * ramp(y, 0.42, 0.60) * ramp(y, 0.94, 0.76)
    seat = ramp(-n[:, 2], 0.35, 0.9) * ramp(y, 0.76, 0.84) * ramp(y, 0.98, 0.90)
    hams = 0.6 * ramp(-n[:, 2], 0.35, 0.9) * ramp(y, 0.56, 0.66) * ramp(y, 0.90, 0.80)
    back = ramp(-n[:, 2], 0.2, 0.8) * ramp(y, 1.12, 1.34)
    top = ramp(n[:, 1], 0.45, 0.85) * ramp(y, 1.25, 1.35)
    place = torch.stack([legs, seat, hams, back, top]).amax(0)
    big, mid, worn = c.noise(i, 0.07, seed, 4, 1.8), c.noise(i, 0.012, seed + 1, 4, 1.8), c.streaks(i, 0.0028, 0.03, 90, seed + 2)
    m = place * (even + (1 - even) * ramp(0.50 * big + 0.35 * mid + 0.25 * worn, 0.36, 0.72))
    if p.get("seat"):
        m = m * (1 + p["seat"] * seat)
    c.mix(i, (much * m).clamp(0, 1), pale_of(p), None, None)


def dyed(c, i, p, seed=198):
    """Cloth keeps its dark dye where nothing rubs it: at the crotch, on the outer and the inner side of the legs, behind the knees and below
    the belt. `dyed` from 0 to 1 says how much darker trousers are there."""
    much = p.get("dyed", 0.0)
    if not much:
        return
    x, y, n = c.pos[i, 0].abs(), c.pos[i, 1], c.fine[i]
    crotch = ramp(x, 0.11, 0.02) * ramp(y, 0.62, 0.77) * ramp(y, 1.00, 0.85)
    outer = n[:, 0] * torch.sign(c.pos[i, 0])          # 1 on the outer side of a leg, and -1 on its inner side
    sides = torch.maximum(ramp(outer, 0.15, 1.0), 0.6 * ramp(-outer, 0.25, 1.0)) * ramp(y, 0.38, 0.60)
    knees = 0.7 * ramp(-n[:, 2], 0.0, 0.7) * ramp((y - 0.49).abs(), 0.11, 0.02)
    belt = 0.6 * ramp(y, 0.88, 0.97) * ramp(n[:, 2], -0.4, 0.3)
    m = torch.stack([crotch, sides, knees, belt]).amax(0) * ramp(y, 1.06, 1.02) * (0.82 + 0.18 * ramp(c.noise(i, 0.09, seed, 2), 0.25, 0.75))
    c.tint(i, 1 - 0.75 * much * m)


def soiled(c, i, p, colour=(0.115, 0.066, 0.038), seed=195):
    """Brown earth that is rubbed into the knees and the shins of trousers. `soiled` from 0 to 1 says how much."""
    much = p.get("soiled", 0.0)
    if not much:
        return
    y, n = c.pos[i, 1], c.fine[i]
    place = ramp(y, 0.64, 0.50) * (0.55 + 0.45 * ramp(n[:, 2], -0.2, 0.7))
    big, mid, small = c.noise(i, 0.08, seed, 4, 1.8), c.noise(i, 0.018, seed + 1, 4, 1.8), c.noise(i, 0.0035, seed + 2, 2)
    m = place * (0.30 + 0.70 * ramp(0.50 * big + 0.40 * mid + 0.15 * small, 0.36, 0.68))
    c.mix(i, (0.75 * much * m).clamp(0, 1), colour, 0.88, None)


def cloth(c, i, p, deep=0.0020, seed=100, size=1.0, where=None):
    """Strong woven cloth. The game draws the threads. Here every bundle of threads gets its own shade, as in canvas. `valleys` (0 to 1) says how much
    darker the valleys of the large folds are than the cloth around them.
    `creases` adds fine short creases where the body bends, for trousers that sit close. A usual value is 1, and denim has up to 2. With `faded` their crests are worn pale. `threads` makes the bundles of threads
    stronger, and the usual value is 1. Denim has about 3. `crests` says how much lighter the crests of the folds are, and the usual value is 1. For `faded` see the function with this name."""
    big, mid, grain, fine = c.noise(i, 0.10, seed + 30), c.noise(i, 0.018, seed + 31, 4), c.noise(i, 0.0022, seed + 32, 2, 2.2), c.streaks(i, 0.0016, 0.007, 0, seed + 33)
    c.fill(i, lin(p["colour"]), p.get("rough", 0.86), 0.0)
    laid = c.suit_folds(i) if where is not None else None
    if laid is None:
        f = folds(c, i, p.get("folds", 1.0) * deep, where, seed, size)
    else:
        c.height[i] += p.get("folds", 1.35) * laid
        f = ramp(laid, -0.002, 0.004)
    warp, weft = c.streaks(i, 0.0016, 0.05, 90, seed + 36), c.streaks(i, 0.0016, 0.05, 0, seed + 37)
    much = 0.09 * p.get("threads", 1.0)
    c.tint(i, (0.90 + 0.10 * big + 0.10 * mid) * (0.90 + 0.12 * grain + 0.08 * fine) * (1 + much * (warp - 0.5) + much * (weft - 0.5)))
    if p.get("creases"):
        thin = creased(c, i, 0.0009 * p["creases"], bends(c, i), seed + 50)
        c.tint(i, 1 + p["creases"] * (0.55 * thin - 0.10))
    # The crests are rubbed a little lighter, and the valleys keep the dye.
    c.tint(i, 1 + p["crests"] * (0.26 * f - 0.12) if "crests" in p else 0.88 + 0.26 * f)
    if p.get("valleys"):
        # The sun and washing fade the crests of large folds, and dirt darkens the valleys between them.
        # A deep fold lies in shadow already, so its dye is only a little darker. Otherwise it would look like a hole.
        c.tint(i, 1 + p["valleys"] * (c.rise(i) / 0.0028).clamp(-1, 0.4) * (0.3 + 0.7 * ramp(c.near[i], 0.15, 0.75)))
    c.roughen(i, (mid - 0.5) * 0.10 - 0.06 * f)
    c.height[i] += 0.00010 * (grain - 0.5) + 0.00008 * (fine - 0.5)
    fade = ramp(c.noise(i, 0.045, seed + 35, 4, 2.0), 0.62, 0.9) * p.get("wear", 0.5)
    c.mix(i, 0.16 * fade, lin(p["colour"]) * 1.7 + 0.015, None, None)
    faded(c, i, p, even=0.72)
    if p.get("creases") and p.get("faded"):          # the sharp crests of the fine creases are the first places that wear pale
        c.mix(i, 0.8 * p["faded"] * min(1.0, p["creases"]) * ramp(thin, 0.42, 0.85), pale_of(p), None, None)
    grime(c, i, p, 0.55)


def suit(c, i, p):
    cloth(c, i, p, 0.0034, where=bends(c, i))
    dyed(c, i, p)
    soiled(c, i, p)
    weather(c, i, {"dirt": 0.6 * p.get("dirt", 1.0)}, 0.35)


def scarf(c, i, p):
    """A soft wound cloth. Its folds are long and run around the neck."""
    cloth(c, i, p, 0.0075, 140, 1.5)


def glove(c, i, p):
    """A worn work glove of leather: seams with stitches, creases at the joints, rubbed knuckles and a smooth palm.

    `seams` says how strong all of this is. The usual value is 1. With 0 the glove is thin plain leather, for a garment whose original
    clearly shows something else. `thread` is the colour of the stitches. Without it they are paler than the leather. All places come from
    the joints of the hand (`glove_lines.py`). The mean brightness stays that of the plain glove."""
    seams = p.get("seams", 1.0)
    thin_glove(c, i, p)
    if seams <= 0:
        return
    for k in torch.unique(c.part[i]).tolist():
        if k >= 0 and c.names[k] in ("glove_l", "glove_r"):
            sewn_glove(c, i[c.part[i] == k], p, seams, k)


def thin_glove(c, i, p):
    """Thin worn leather with creases at the knuckles."""
    cell, mid = c.noise(i, 0.0030, 151, 2), c.noise(i, 0.02, 152)
    crease = ramp((cell - 0.5).abs(), 0.10, 0.0)
    c.fill(i, lin(p["colour"]), p.get("rough", 0.55), 0.0)
    f = folds(c, i, 0.0011, None, 153, 0.5)
    c.tint(i, (0.78 + 0.34 * mid) * (1 - 0.25 * crease) * (0.90 + 0.2 * f))
    c.roughen(i, (mid - 0.5) * 0.20 + 0.08 * crease)
    c.height[i] -= 0.00012 * crease
    grime(c, i, p, 0.6)


def sewn_glove(c, i, p, seams: float, part: int):
    """The seams, the creases and the wear of one glove, over the plain leather."""
    import glove_lines

    f = glove_lines.form(c, part)
    at = torch.searchsorted(f["dots"], i)
    height, gap, sewn, stitch, hole, worn, sleek, line, low = (f[k][at] for k in ("height", "gap", "sewn", "stitch", "hole", "worn", "sleek", "line", "low"))
    bright = lambda: ((c.base[i] * (1 - 0.35 * c.line[i, None])).clamp(0, 1) ** (1 / 2.2)).mean()          # as the screen shows it  # noqa: E731
    plain = bright()
    # The game draws the narrow grooves from their distance. A weaker glove has narrower ones, and its creases run out first.
    away = gap + (0.0010 - 0.0004 * sewn) * (1 - seams)
    ground = ramp(away, 0.0003, -0.0003)
    c.height[i] += seams * height - torch.clamp(0.0012 * ground - c.cut[i], min=0)
    c.cut[i] = torch.maximum(c.cut[i], 0.0012 * ground)
    c.gap[i] = torch.minimum(c.gap[i], away)
    c.line[i] = torch.maximum(c.line[i], (0.25 + 0.55 * sewn) * ground)
    # The hollows of this relief, as `settle` works them out for the drawn details.
    crest, low = ramp(-low, 0.00010, 0.00070) * seams, (seams * low / 0.0008).clamp(0, 1.3)
    c.hollow[i] = torch.maximum(c.hollow[i], low)
    beside = ramp(away, 0.0014, 0.0) * seams
    c.shade[i] = torch.minimum(c.shade[i], 1 - 0.5 * torch.maximum(low.clamp(0, 1), beside))
    big, mid, small = c.noise(i, 0.030, 154, 3, 2.0), c.noise(i, 0.009, 155, 3, 1.8), c.noise(i, 0.0028, 156, 2)
    # The dye is uneven, and it is darker where the leather is never touched. On the crests and the knuckles it is rubbed away.
    c.tint(i, 1 + seams * (0.42 * (big - 0.5) + 0.26 * (mid - 0.5)))
    c.tint(i, 1 - seams * (0.45 * low.clamp(0, 1) + 0.28 * sewn * ramp(gap, 0.0024, 0.0) + 0.42 * line).clamp(0, 0.72))
    rub = (ramp(0.75 * worn + 0.55 * (mid - 0.5) + 0.35 * (small - 0.5), 0.12, 0.80) * 0.75 + 0.55 * crest * ramp(mid + 0.4 * small, 0.35, 0.9)).clamp(0, 1) * (1 - low.clamp(0, 1)) * seams
    c.mix(i, 0.75 * rub, pale_of(p), None, None)
    c.roughen(i, seams * (0.10 * rub - (0.16 - 0.10 * (mid - 0.5)) * sleek * (1 - 0.5 * low.clamp(0, 1)) + 0.06 * (big - 0.5)))
    c.tint(i, 1 - 0.10 * seams * sleek)
    # Dirt dulls the leather beside the grooves, or their edges would shine.
    c.mix(i, 0.8 * beside, None, 0.85, None)
    # The threads are paler than the leather, and dirt lies between them.
    c.tint(i, 1 - 0.45 * seams * hole)
    dye = lin(p["colour"])
    thread = lin(p["thread"]) if "thread" in p else 1.4 * dye + np.array((0.135, 0.112, 0.081)) * min(1.0, float(dye.mean()) / 0.05) ** 0.35
    c.mix(i, seams * stitch * (0.88 + 0.3 * (mid - 0.5)), thread, 0.72, None)
    c.base[i] *= (plain / bright().clamp_min(1e-6)) ** 2.2


def leather(c, i, p):
    """Thick leather with fine creases and worn edges.

    `folds` from 0 to 1 gives it creases where the body bends, for trousers and long cuffs. `stains` from 0 to 1 gives it
    dark blotches from oil and sweat, and pale places where it is rubbed, for work clothes. `grain` says how strong the fine
    creases are. The usual value is 1, and smooth leather has less. `dry` is the colour of the
    pale places of `stains`, for leather with a strong colour that would turn grey there. `clouds` from 0 to 1 gives it large soft dark
    clouds, about 15 cm wide. `creases` gives a jacket the creases of years, at the armpits and along the sleeves, with dark valleys and
    crests in the colour `dry`. A usual value is 1. For `faded` see the function with this name.
    """
    cell, mid = c.noise(i, 0.0035, 161, 2), c.noise(i, 0.03, 162)
    crease = p.get("grain", 1.0) * ramp((cell - 0.5).abs(), 0.10, 0.0)
    c.fill(i, lin(p["colour"]), p.get("rough", 0.58), 0.0)
    c.tint(i, (0.70 + 0.5 * mid) * (1 - 0.3 * crease))
    c.roughen(i, (mid - 0.5) * 0.22 * p.get("grain", 1.0))
    c.height[i] -= 0.00012 * crease
    if p.get("folds"):
        f = folds(c, i, 0.0030 * p["folds"], bends(c, i), 164, 1.2)
        c.tint(i, 0.92 + 0.20 * f)
        c.roughen(i, -0.06 * f)
    if p.get("stains"):
        big, small = c.noise(i, 0.075, 165, 4, 2.0), c.noise(i, 0.016, 166, 4, 1.8)
        wet = ramp(0.75 * big + 0.40 * small, 0.58, 0.95) * p["stains"]
        dry = ramp(0.75 * big + 0.40 * small, 0.52, 0.20) * p["stains"]
        c.mix(i, 0.55 * wet, lin(p["colour"]) * 0.38, None, None)
        c.mix(i, 0.30 * dry, lin(p["dry"]) if "dry" in p else lin(p["colour"]) * 1.45 + 0.02, None, None)
        c.roughen(i, 0.10 * dry - 0.06 * wet)
    if p.get("clouds"):
        dark = ramp(0.85 * c.noise(i, 0.16, 167, 3, 2.2) + 0.15 * c.noise(i, 0.03, 168, 3), 0.44, 0.74) * p["clouds"]
        c.mix(i, 0.75 * dark, lin(p["colour"]) * 0.26, None, None)
    if p.get("creases"):
        f = pulled(c, i, 0.0016 * p["creases"], 169)
        c.mix(i, (0.80 * p["creases"] * ramp(f, 0.50, 0.05)).clamp(0, 1), lin(p["colour"]) * 0.26, None, None)
        c.mix(i, (0.20 * p["creases"] * ramp(f, 0.62, 0.95)).clamp(0, 1), lin(p["dry"]) if "dry" in p else lin(p["colour"]) * 1.45 + 0.02, None, None)
    faded(c, i, p)
    e = c.edge(0.002, 25, 140)[i]
    c.mix(i, 0.4 * e * c.noise(i, 0.012, 163), lin(p["colour"]) * 2.2 + 0.02, None, None)
    grime(c, i, p, 0.6)


def hide(c, i, p):
    """Rough hide with short strands, such as the leather piece at the back of armor M2. The strands run down and outward from the middle line
    of the body. They follow the place in space, so a part without a chart can have them too.

    `lean` is the angle between the strands and the straight way down, in degrees. The usual value is 35. `long` is their length in
    millimetres, and the usual value is 16. `strands` says how strong they are, and the usual value is 1."""
    from canvas import raw_noise

    x, y, much = c.pos[i, 0], c.pos[i, 1], p.get("strands", 1.0)
    side, mid = torch.where(x < 0, -1.0, 1.0), c.noise(i, 0.03, 201)
    # A slow wobble bends the strands a little, so they do not lie like the teeth of a comb.
    bent = 0.007 * (c.noise(i, 0.028, 202, 2) - 0.5)
    hair = torch.zeros(len(i), device=i.device)
    for k, (turn, wide, long, share) in enumerate(((0, 0.0017, 1.0, 1.0), (11, 0.0021, 0.8, 0.9), (-10, 0.0014, 0.7, 0.9))):
        a = np.radians(p.get("lean", 35) + turn)
        across, along = np.cos(a) * x.abs() + np.sin(a) * y + bent, np.sin(a) * x.abs() - np.cos(a) * y
        n = raw_noise(torch.stack([across / wide, along / (long * p.get("long", 16) / 1000), 3.7 * side], 1), 203 + k, turn=False)
        hair = torch.maximum(hair, share * ramp(n, 0.45, 0.95))
    c.fill(i, lin(p["colour"]), p.get("rough", 0.9), 0.0)
    c.tint(i, (0.80 + 0.40 * mid) * (1 + much * (1.1 * hair - 0.42)))
    c.roughen(i, -0.08 * much * hair)
    c.height[i] += 0.00030 * much * hair
    grime(c, i, p, 0.5)


def webbing(c, i, p):
    """A woven belt with a rib along its length."""
    c.fill(i, lin(p["colour"]), 0.85, 0.0)
    y = c.xy[i, 1]
    rib = 0.5 + 0.5 * torch.cos(y / 0.0052 * 2 * np.pi)
    n = c.streaks(i, 0.0022, 0.0035, 90, 171)
    c.height[i] += 0.0005 * rib + 0.0002 * n
    c.tint(i, 0.7 + 0.3 * rib + 0.25 * (n - 0.5))
    grime(c, i, p, 0.6)


def rubber(c, i, p):
    mid, grain = c.noise(i, 0.02, 181), c.noise(i, 0.0016, 182, 2)
    c.fill(i, lin(p["colour"]), p.get("rough", 0.62), 0.0)
    c.tint(i, 0.8 + 0.45 * mid)
    c.roughen(i, (mid - 0.5) * 0.18)
    c.height[i] += 0.00006 * grain
    weather(c, i, p, 0.5)
    grime(c, i, {"dirt": p.get("dirt", 0.7)}, 0.5, DUST)


KINDS = {"plate": plate, "paint": plate, "steel": steel, "dark": dark, "glass": glass, "suit": suit, "cloth": cloth, "scarf": scarf, "glove": glove, "leather": leather,
         "hide": hide, "webbing": webbing, "rubber": rubber, "ribbed": rubber}

# What the game draws over each material from its small repeating pictures (docs/TEXTURE-MAPS.md, "Fine surface of cloth, leather, paint
# and metal"). The number goes into the alpha of the `_rm` map. A material that is not named here is hard: fine scratches.
HARD, GRAIN, FINE_CLOTH, COARSE_CLOTH = 1.0, 2 / 3, 1 / 3, 0.0
FAMILIES = {"glove": GRAIN, "leather": GRAIN, "hide": GRAIN, "rubber": GRAIN, "ribbed": GRAIN, "suit": FINE_CLOTH, "cloth": FINE_CLOTH, "scarf": COARSE_CLOTH, "webbing": COARSE_CLOTH}


def of_worn(name: str, file: str = "worn"):
    """A material of `worn.py` or `finery.py`. These files need this one, so they are loaded when somebody paints with them."""
    def lay(c, i, p):
        import importlib

        getattr(importlib.import_module(file), name)(c, i, p)

    return lay


KINDS.update({x: of_worn(x) for x in ("woven", "worn_leather", "worn_steel")})
KINDS.update({x: of_worn(x, "finery") for x in ("clouded", "old_gold", "gem", "pearls")})
FAMILIES.update(woven=FINE_CLOTH, worn_leather=GRAIN, clouded=FINE_CLOTH)


def family(kind: str, p: dict) -> float:
    """The number of a material. A look can choose the other weave for a cloth with "weave": "fine" or "coarse"."""
    return {"fine": FINE_CLOTH, "coarse": COARSE_CLOTH}[p["weave"]] if "weave" in p else FAMILIES.get(kind, HARD)
