"""Bastila's hair behind the crown: a parting down the back of the head, and the hair that runs from it and from the hairline to a tie on each side of the nape.
The ponytails under the two ties are in `tails.py`.

The hair of each half of the head runs to its own tie. Two `Sheet`s hold the surface of a half, and their rows go once around the tie.
Rows 18 to 0 start on the hairline, from the middle of the nape over the ear to the middle of the forehead, as in `bastila.surface`.
Rows 0 to `LAST` start on the parting, from the crown down to the nape. All lengths are in millimetres.
"""
import numpy as np
from scipy.interpolate import PchipInterpolator

import layers
from layers import ramp
from mesh import project, unit

LAST = -12
MIDDLE = np.array([0., 16, -5])  # the middle of the skull
# The tie on her left side, and the way in which the hair goes through it. The other side mirrors both.
TIE = np.array([38., -80, -57])
AXIS = unit(np.array([.05, -1, -.48]))
RING = 10.5  # the radius of the hair in the tie
# The place around the tie at which each row arrives, in degrees from the front over the outer side.
AROUND = PchipInterpolator([LAST, -8, -4, 0, 2, 5, 8, 10, 12, 14, 16, 18], [290, 235, 200, 172, 157, 132, 105, 80, 50, 15, -20, -60])
# How far each row follows the old cap before it turns to its tie.
# How high the hair stands over the skin at each row, halfway to its tie. Over the ears it lies close, so that the head stays narrow.
HIGH = PchipInterpolator([0, 3, 6, 8, 10, 12, 14, 18], [12, 11, 8, 5.5, 4.5, 4.5, 6.5, 8])
LEAVE = PchipInterpolator([0, 2, 4, 6, 8, 10, 12, 14, 16, 18], [.36, .38, .40, .42, .44, .46, .30, .12, .03, .0])
# The hairline of the nape between the ties, on her left side.
NAPE = PchipInterpolator([14, 15, 16, 17, 18], np.array([(67, -38, -4), (60, -54, -9), (45, -63, -18), (24, -68, -34), (0, -70, -42)], float))


def line(hair, count=60, wander=.7):
    """The parting on the skin, from the crown to the nape."""
    y = np.linspace(84, NAPE(18)[1], 3*count)
    back = np.interp(-y, [-90, -70, -50, -30, -10, 10, 30, 45, 60, 70], [-48, -65, -74, -78, -78, -73, -62, -49, -42, -42])
    q = layers.even(hair.closest(np.stack([0*y, y, back-2], 1))[1], count)
    k = np.linspace(0, 1, count)
    # A comb never draws a line that is quite straight.
    q[:, 0] = wander*(np.sin(9*k+.6)+.6*np.sin(21*k+2))*np.sin(np.pi*k)**.5
    return hair.closest(q)[1]


def ring(rows, sign, along=0., radius=RING):
    """Places on the edge of the hair in the tie."""
    m = np.array([sign, 1., 1.])
    out = unit(np.array([1., 0, 0])-AXIS*AXIS[0])
    front = np.cross(out, AXIS)
    front *= np.sign(front[2])
    angle = np.radians(AROUND(rows))[:, None]
    return (TIE+along*AXIS+radius*(np.sin(angle)*out+np.cos(angle)*front))*m


def half(hair, cap, line, sign, places=61, turns=45):
    """The two surfaces of one half of the head: the hair from the hairline, and the hair from the parting. `cap` is the old surface, `line` the parting, and `sign` is 1 on her left side."""
    rows = np.arange(LAST, 19)
    m = np.array([sign, 1., 1.])
    ends = ring(rows, sign, 2.)
    grid = np.zeros((len(rows), places, 3))
    high = np.zeros((len(rows), places))
    held = np.zeros((len(rows), places))
    for i, a in enumerate(rows):
        if a >= 0:
            t = np.linspace(0, float(LEAVE(a)), 40)
            first = cap.at(np.full(40, sign*a), t)
            if a > 13:
                # Below the ears the old cap ends too low.
                root = NAPE(a)*m
                first = hair.closest(first+(root-first[0]))[1] if a > 15 else first+(root-first[0])*ramp(1, 0, np.linspace(0, 1, 40))[:, None]
            start, way = first[-1], unit(first[-1]-first[-6]) if a <= 15 else unit(ends[i]-first[-1])
        else:
            at = ((-a-.6)/(-LAST-.6))**1.2*(len(line)-1)
            start = np.array([np.interp(at, np.arange(len(line)), q) for q in line.T])
            first = start[None]
            way = unit(.5*np.array([sign*1., 0, 0])+1.*unit(ends[i]-start))
        # A curve around the head from there to the tie.
        size = np.linalg.norm(ends[i]-start)
        k = np.linspace(0, 1, 50)[:, None]
        curve = ((2*k**3-3*k**2+1)*start+(k**3-2*k**2+k)*way*size*1.1+(3*k**2-2*k**3)*ends[i]+(k**3-k**2)*(AXIS*m)*min(size, 60)*.9)
        path = np.concatenate([first[:-1], curve]) if len(first) > 1 else curve
        done = len(first)-1
        d = np.r_[0, np.cumsum(np.linalg.norm(np.diff(path, axis=0), axis=1))]
        # Places inside the head go out to its surface, along the line from the middle of the skull.
        grid[i] = layers.even(path, places)
        along = np.linspace(0, d[-1], places)
        left = d[done]
        held[i] = ramp(left+18, left-6, along) if a >= 0 else 0
        held[i, 0] = 1
        if a >= 0:
            d0 = float(hair.closest(start[None])[0][0])
            low = float(HIGH(a))
            high[i] = low+(max(min(d0, 20), 1)-low)*ramp(left+60, left, along)
            high[i] = np.minimum(high[i], .4+along*.55) if a > 11 else high[i]
        else:
            high[i] = .6+(11.5-1.5*ramp(-7, LAST, a))*ramp(0, 42, along)
    free = (1-held)[..., None]
    for turn in range(turns):
        move = np.zeros_like(grid)
        move[:, 1:-1] = .5*(grid[:, :-2]+grid[:, 2:])-grid[:, 1:-1]
        across = np.zeros_like(grid)
        across[1:-1] = .5*(grid[:-2]+grid[2:])-grid[1:-1]
        end = ramp(1, .75, np.linspace(0, 1, places))[None, :, None]
        grid += free*(.6*move+.3*across*end)
        grid[:, -1] = ends
        d, q, n = hair.closest(grid)
        grid += free*n*np.maximum(high-d, 0)[..., None]
        # The hair does not stand far off the head either. Near the tie it leaves the skin.
        limit = high*1.2+1.5+60*ramp(.45, .8, np.linspace(0, 1, places))[None]
        grid -= free*n*(.5*np.clip(d-limit, 0, 8)*(d < 45))[..., None]
        # The halves meet at the parting and do not cross it.
        x = sign*grid[..., 0]
        side = np.minimum(np.linspace(0, 1, places)*70, 2.4)[None]*np.ones((len(rows), 1))
        back = (rows < 0)[:, None]
        grid[..., 0] += sign*np.where(back, np.maximum(side-x, 0), 0)*free[..., 0]
        grid[:, -1] = ends
    # The hair from the parting begins beside the part of row 0 that lies behind the crown.
    first = -LAST
    d = np.r_[0, np.cumsum(np.linalg.norm(np.diff(grid[first], axis=0), axis=1))]
    rest = grid[first][d > .33*d[-1]]
    front = np.stack([layers.even(g, places) for g in grid[first:]])
    back = np.stack([layers.even(g, places) for g in [*grid[:first], rest]])
    axis = (TIE*m)[None, None]
    def outward(p):
        away = p-axis-project(p-axis, AXIS*m)[..., None]*(AXIS*m)
        near = ramp(55, 15, np.linalg.norm(p-axis, axis=-1))[..., None]
        return unit(unit((p-MIDDLE)*[1.2, 1, .95])*(1-near)+unit(away)*near)
    return layers.Sheet(front, 0, outward), layers.Sheet(back, LAST, outward)


def crest(hair, cap, places=41, tip=.86):
    """The hair of the middle of the forehead. It runs back over the crown, through the clasp, and ends in a pointed tuft that lies over the top of the parting."""
    rows = np.arange(-5, 5.1, .5)
    t = np.linspace(0, tip, places)[None]*np.ones((len(rows), 1))
    a = rows[:, None]*(1-.22*ramp(.34, .50, t)-.76*ramp(.46, .84, t))
    p = cap.at(a, t)
    d, q, n = hair.closest(p)
    # Behind the clasp it comes down to the hair on both sides of the parting. Its edges sink into that hair, so that no gap shows,
    # and its tip lies down in the parting.
    low = np.minimum(d, 17.5-13.5*ramp(.58, tip, t)-8.*(ramp(3., 5, abs(rows))[:, None]*ramp(.80, .60, t)))
    p = p+(q+n*low[..., None]-p)*ramp(.36, .48, t)[..., None]
    return layers.Sheet(p, -5, lambda g: unit((g-MIDDLE)*[1.2, 1, .95]), .5)


def even_rows(s, lo, hi, gap):
    """Rows of a surface that lie about `gap` millimetres apart halfway along the hair."""
    a = np.linspace(lo, hi, 200)
    wide = np.maximum(s._read(s.wide, a, np.full(200, .45))[:, 0], .5)
    way = np.r_[0, np.cumsum(.5*(wide[1:]+wide[:-1])*np.diff(a))]
    return np.interp(np.linspace(0, way[-1], max(int(way[-1]/gap), 2)), way, a)


def gathered(hair, halves, top, rng):
    """Covers both halves and the crest with closed layers, broad locks, thin pieces and single hairs."""
    # At the forehead the closed layer starts a centimetre behind the hairline, where it is hidden.
    layers.shell(hair, top, -5, 5, 'shell1', across=6, along=16, drop=1.6, sink=.12, start=.07, end=.985)
    for a in np.arange(-4.5, 4.6, 1.):
        side = np.sign(a)*ramp(0, 1.2, abs(a))
        layers.lock(hair, top, a+rng.normal(0, .12), rng.uniform(17, 27), rng.uniform(0, .05), rng.uniform(.80, 1)-.05*abs(a)/4.5, f'root{rng.integers(5)}', rng, across=3, along=18, narrow=.45,
                    lift=rng.uniform(1.6, 2.6), dome=2.6, tilt=-1.2*side+.15*rng.normal(), drift=rng.normal(0, .3), wave=.5, rise=.16, fall=.22, end_lift=0, bunch=1.3)
    # The tuft: thin locks that end one after another.
    for a in np.linspace(-3.6, 3.6, 13):
        layers.lock(hair, top, a+rng.normal(0, .15), rng.uniform(9, 14), rng.uniform(.30, .46), rng.uniform(.82, 1), f'free{rng.integers(7)}', rng, across=2, along=12, narrow=.5,
                    lift=rng.uniform(2.2, 3.4), dome=.7, drift=rng.normal(0, .4)-.25*a, wave=.5, rise=.3, fall=.2, end_lift=.3, root_lift=.5, skip=.08)
    for _ in range(22):
        t = rng.uniform(.18, .55)
        layers.lock(hair, top, rng.uniform(-4.4, 4.4), rng.uniform(8, 15), t, min(1, t+rng.uniform(.38, .6)), f'free{rng.integers(3, 7)}', rng, across=2, along=8,
                    lift=rng.uniform(3., 4.8), dome=1.1, tilt=rng.normal(0, .5), drift=rng.normal(0, .5), wave=.5, rise=.25, fall=.3, end_lift=.2, root_lift=.65)
    for sign, (s, behind) in halves.items():
        for sheet, lo, hi, card, flip in [(behind, LAST, -5, 'shell0', False), (behind, -5, 0, 'shell1', False), (s, 0, 5, 'shell1', False), (s, 5, 11, 'shell0', True), (s, 11, 18, 'shell1', True)]:
            layers.shell(hair, sheet, lo, hi, card, across=6, along=18, drop=1.8, sink=.10, flip=flip, start=.05 if 0 <= lo < 11 else 0)
        for a in np.arange(4.6, 10.7, 1.15):
            low = a > 7.8
            layers.lock(hair, s, a+rng.normal(0, .15), rng.uniform(18, 30), rng.uniform(0, .035), rng.uniform(.9, 1), f'root{rng.integers(5)}', rng,
                        across=3, along=22, lift=rng.uniform(1.6, 2.7), dome=2.8, tilt=-1.3+.15*rng.normal(), drift=rng.normal(0, .4)-.5*ramp(3, 6, a),
                        wave=.5, rise=.12, bunch=1.3, skip=.16 if low else 0)
        # These come out from under the crest.
        for a in np.arange(.2, 5.6, .68):
            layers.lock(hair, s, a, rng.uniform(20, 30), rng.uniform(.25, .31), rng.uniform(.93, 1), f'root{rng.integers(5)}', rng, across=2, along=14,
                        lift=rng.uniform(1.4, 2.4), dome=1.5, tilt=.2*rng.normal(), drift=rng.normal(0, .35), wave=.4, rise=.15, skip=.10)
        # And these start on the parting. They lie over one another from the crown down to the nape.
        for a in even_rows(behind, LAST+.2, -.2, 9.):
            layers.lock(hair, behind, a+rng.normal(0, .08), rng.uniform(16, 25), rng.uniform(0, .012), rng.uniform(.93, 1), f'root{rng.integers(5)}', rng, across=2, along=13,
                        lift=rng.uniform(1.1, 2.3), dome=1.3, tilt=.3*rng.normal(), drift=rng.normal(0, .3), wave=.4, rise=.22, bunch=1.35, skip=.05)
        for a in np.arange(11.4, 17.9, .95):
            layers.lock(hair, s, a, rng.uniform(12, 18), rng.uniform(.01, .03), .98, f'root{rng.integers(5)}', rng, across=2, along=10,
                        lift=rng.uniform(.8, 1.8), dome=1.2, wave=.3, rise=.3, skip=.04)
        # Strands from the temples cover the upper edge of the ears.
        for a in np.linspace(9.4, 11.6, 9):
            layers.lock(hair, s, a, rng.uniform(9, 15), rng.uniform(.0, .05), rng.uniform(.75, 1), f'free{rng.integers(7)}', rng, across=2, along=12,
                        lift=rng.uniform(1.5, 3.6), dome=1.4, drift=rng.uniform(0, .5), wave=.5, rise=.2, fall=.3)
        for _ in range(36):
            a = rng.uniform(LAST+.5, 10.5)
            t = rng.uniform(.03, .45) if a < 0 else rng.uniform(.30 if a < 4.4 else .18, .55)
            layers.lock(hair, behind if a < 0 else s, a, rng.uniform(8, 15), t, min(1, t+rng.uniform(.34, .55)), f'free{rng.integers(3, 7)}', rng, across=2, along=8,
                        lift=rng.uniform(2.8, 4.8), dome=1.1, tilt=rng.normal(0, .5), drift=rng.normal(0, .7), wave=.5, rise=.25, fall=.3, end_lift=.4, root_lift=.6)
        for sheet, rows, count in [(s, (0, 11), 20), (behind, (LAST+.5, 0), 15)]:
            layers.flyaways(hair, sheet, rng, count, rows, (.02, .70), width=(6, 10), points=6)
            layers.flyaways(hair, sheet, rng, count, rows, (.04, .75), reach=(9, 24), lift=(1.4, 3.2), arc=(1, 4), width=(3.5, 7), points=5, wild=.8)
    layers.flyaways(hair, top, rng, 34, (-4.5, 4.5), (.04, .8), reach=(9, 30), lift=(1.4, 3.2), arc=(1, 4), width=(3.5, 7), points=5, wild=.7)
