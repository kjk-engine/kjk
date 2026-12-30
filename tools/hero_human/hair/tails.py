"""Bastila's two ponytails beside the nape, the ringed metal bands that hold them, and the hair above the bands that moves with them.

The hair of each half of the head runs to its own tie (`parting.half`). The game moves the free hair as one strand for each side. A tail
hangs free, its band follows it a little, and the hair of the head around the band gives way still less (`give`). All lengths are in millimetres.
"""
import numpy as np
from PIL import Image
from scipy.interpolate import CubicSpline

import layers
import strands
from layers import ramp
from mesh import LOCK, TAIL, project, quads, tris, unit
from parting import AXIS, RING, TIE

# The middle of the tail on her left side, from the tie to the tip. It leans back over the collar, so that its whole thickness lies outside the back of her clothes.
HANG = np.array([(38, -80, -57), (41, -96, -66), (45, -117, -80.5), (49, -139, -90.5), (52, -160, -97), (53, -181, -102), (52, -200, -104.5), (50.5, -218, -104.5)], float)
# How thick the tail is along the way, as a share of its length, and the radius there.
THICK = ([0, .08, .20, .40, .58, .76, .90, 1], [10.5, 11.5, 15, 17.5, 15.5, 10.5, 5.5, 1.5])
FLAT = .82  # the tail is a little flatter from front to back
BAND = 21.  # the height of the band
INSIDE = RING-1.3  # the most that the hair in the band reaches from the middle
RIM = -.36*BAND-.2  # the height of the band's upper rim
CONE = 3.5  # how fast the hair opens above the band, in millimetres outwards for each millimetre up
# How much of the tail's swing the band and the hair around it take, how far from the tie that hair ends, and how far from the parting it stays.
GIVE, REACH, APART = .33, 82., (5., 16.)
OFF = 3.5, 12.  # hair closer to the skin than the first number does not move, and hair farther away than the second one moves freely


def hang(sign):
    """The middle of a tail, its direction, and the two directions across it: sideways and away from the back."""
    steps = np.linalg.norm(np.diff(HANG, axis=0), axis=1)
    way = CubicSpline(np.r_[0, np.cumsum(steps)]/steps.sum(), HANG*[sign, 1, 1])
    def at(t):
        t = np.asarray(t, float)
        p, along = way(t), unit(way(t, 1))
        side = unit(np.array([1., 0, 0])-along*along[..., :1])
        return p, side, np.cross(side, along)
    return at


def around(at, t, a, r):
    """Places on the tail at the angle `a` and `r` times its thickness, with the way out of it."""
    p, side, out = at(t)
    a = np.broadcast_to(a, np.shape(t))[..., None]
    size = (np.interp(t, *THICK)*r)[..., None]
    n = unit(side*np.cos(a)*FLAT+out*np.sin(a))
    return p+side*np.cos(a)*size+out*np.sin(a)*size*FLAT, n


def loose(t):
    """How far the tail follows the wind at each place. In the band it moves as the band does."""
    return GIVE+(1-GIVE)*ramp(.10, .55, t)


def tail(hair, sign, rng):
    """One tail: a closed core, broad locks around it that end at different places, thin pieces on top, and single hairs."""
    at = hang(sign)
    turn = lambda k, much: much*sign*k  # noqa: E731  the hair winds a little around the tail
    for j in range(3):
        a = np.linspace(j*2*np.pi/3, (j+1)*2*np.pi/3, 6)[:, None]
        # The core ends in a point, so that nobody can look into it from below.
        t = np.linspace(.0, .88, 14)[None]*np.ones((6, 1))
        p, n = around(at, t, a+turn(t, .5), .80*(1-.93*ramp(.58, .88, t)))
        layers.add(hair, p, n, strands.place(f'shell{j%2}', .05+.9*(np.arange(6)/5)[:, None], .04+.88*t/.88), t, swing=loose(t), depth=.5)
    # The locks lie in two rings. The outer ring covers the gaps of the inner one.
    for ring, (count, high, ends) in enumerate([(9, .92, (.90, 1.0)), (11, 1.04, (.80, 1.03))]):
        for j in range(count):
            a0 = 2*np.pi*(j+.5*ring+.35*rng.random())/count
            k = np.linspace(0, 1, 12)
            t = .0+(rng.uniform(*ends))*k
            bend = layers.blend(12, 3, rng, 1.)
            a = a0+turn(t, .5+rng.normal(0, .12))+.16*bend*ramp(0, .4, k)
            # Each lock is a wave of its own, so the outline swells and narrows unevenly.
            r = high*(1+.07*layers.blend(12, 4, rng, 1.)*ramp(.05, .3, k)+.10*rng.uniform(-.6, 1.)*np.sin(np.pi*k))
            p, n = around(at, t, a, r)
            wide = np.interp(t, *THICK)*2*np.pi/count*1.55
            side = np.cross(np.gradient(p, axis=0), n)
            layers.ribbon(hair, p, side, n, np.clip(wide, 5, 26)*(1-.55*k**3), f'{"root" if ring == 0 else "free"}{rng.integers(5)}', across=2, part=0, strand=(0, t[-1]), swing=loose(t), curl=.10,
                          flip=rng.random() < .5, span=(.12, 1))
    for _ in range(13):
        t0 = rng.uniform(.02, .55)
        k = np.linspace(0, 1, 8)
        t = np.minimum(t0+rng.uniform(.32, .5)*k, 1.02)
        a = rng.uniform(0, 2*np.pi)+turn(t, .5)+.25*layers.blend(8, 3, rng, 1.)*k
        p, n = around(at, t, a, 1.10+.05*rng.random()+.10*np.sin(np.pi*k)*rng.random())
        layers.ribbon(hair, p, np.cross(np.gradient(p, axis=0), n), n, rng.uniform(6, 11)*(1-.4*k), f'free{rng.integers(3, 7)}', part=0, strand=(t0, t[-1]), swing=loose(t), curl=.08)
    for _ in range(16):
        t0 = rng.uniform(.03, .7)
        k = np.linspace(0, 1, 6)
        t = np.minimum(t0+rng.uniform(.15, .34)*k, 1.04)
        a = rng.uniform(0, 2*np.pi)+rng.normal(0, .5)*k
        p, n = around(at, t, a, 1.08)
        p = p+n*(rng.uniform(1, 7)*np.sin(np.pi*k*rng.uniform(.5, 1)))[:, None]
        layers.ribbon(hair, p, np.cross(np.gradient(p, axis=0), n), n, rng.uniform(4, 7), f'fly{rng.integers(4)}', part=0, strand=(t0, t[-1]), swing=loose(t))


def band(hair, sign, rings=5, around_=16):
    """The band: rings of grey steel, one over the other, and a ring of gold at the lower end."""
    m = np.array([sign, 1., 1.])
    axis = AXIS*m
    side = unit(np.array([1., 0, 0])-axis*axis[0])
    out = np.cross(side, axis)
    top, pitch = RIM+.2, BAND/(rings+.55)
    y, r, gold = [RIM], [-1.8], [0]
    for k in range(rings):
        last = k == rings-1
        high, wide = (1.9, pitch*1.5) if last else (1.35, pitch)
        for u in ((0, .1, .5, .9) if not last else (0, .12, .5, .88, 1)):
            y.append(top+k*pitch+u*wide)
            r.append(-.1+high*np.sqrt(max(1-(2*u-1)**2, 0)))
            gold.append(int(last))
    y, r, gold = np.array([*y, y[-1]+.1]), np.array([*r, -1.8]), np.array([*gold, 1])
    a = np.linspace(0, 2*np.pi, around_+1)[:, None]
    ring = np.cos(a)[..., None]*side+np.sin(a)[..., None]*out
    # The band narrows a little toward its middle, as if it were pulled tight.
    size = RING+1.1-.5*np.sin(np.pi*(y-y[0])/np.ptp(y))
    p = TIE*m+axis*y[None, :, None]+ring*(size+r)[None, :, None]
    slope = np.gradient(r)/np.maximum(np.hypot(np.gradient(y), np.gradient(r)), 1e-6)
    n = unit(ring*np.sqrt(np.maximum(1-slope**2, .05))[None, :, None]-axis*slope[None, :, None])
    # See `metal_picture`.
    uv = np.stack(np.broadcast_arrays(np.where(gold > 0, .80, .30)[None], np.full_like(a, .5)), -1)
    layers.add(hair, p, n, uv, .05, swing=GIVE, part=2, depth=1.)


def cut_across(item, at):
    """Adds points to a strip at the given places along it, such as 2.4 for a place between the third and the fourth point."""
    rows, cols = item['grid']
    k = np.sort(np.r_[np.arange(cols), at])
    j = np.minimum(k.astype(int), cols-2)
    w = (k-j)[None, :, None]
    flipped = not np.array_equal(item['f'], tris(quads(np.arange(rows*cols).reshape(rows, cols))))
    for key in ('v', 'uv', 'n', 'depth', 'strand', 'swing', 'tress'):
        q = item[key].reshape(rows, cols, -1)
        new = (q[:, j]*(1-w)+q[:, j+1]*w).astype(q.dtype)
        item[key] = new.reshape(rows*len(k), *item[key].shape[1:])
    item['n'] = unit(item['n'])
    f = tris(quads(np.arange(rows*len(k)).reshape(rows, len(k))))
    item['f'] = f[:, ::-1] if flipped else f
    item['part'] = np.full(len(f), item['part'][0], np.uint8)
    item['grid'] = rows, len(k)


def cinch(hair):
    """Pulls the hair at each tie together until it fits inside the band. The strips get points at both ends of the band, so that none cuts the metal on its way in or out."""
    top, low = RIM-1.8, RIM+BAND+2.7
    planes = np.array([top-9, top-4, top-1, top, top+1, top+4, .5*(top+low), low, low+4, low+11])
    for item in hair.items:
        if item['grid'] is None or item['part'][0] == 2 or (item['tress'] == LOCK).any():
            continue
        for sign in (-1, 1):
            axis = AXIS*[sign, 1, 1]

            def place():
                off = item['v']-TIE*[sign, 1, 1]
                y = project(off, axis)
                out = off-y[:, None]*axis
                return y, out, np.maximum(np.linalg.norm(out, axis=1), 1e-6)
            # Hair that comes in from the side first goes up, over the upper end of the band. The second time, only the way through the band is left.
            for aside in (True, False):
                y, out, r = place()
                near = (r < 60) & (y > top-28) & (y < low+28)
                if not near.any():
                    break
                rows, cols = item['grid']
                y, near = y.reshape(rows, cols).mean(0), near.reshape(rows, cols).any(0)
                with np.errstate(divide='ignore', invalid='ignore'):
                    share = (planes[:, None]-y[:-1])/np.diff(y)
                new = [j+share[i, j] for i, j in np.argwhere((share > .06) & (share < .94) & near[:-1] & near[1:])]
                if new:
                    cut_across(item, new)
                y, out, r = place()
                # Below the band the hair spreads out again. The order of the layers stays as it was.
                most = INSIDE+.55*np.maximum(y-low, 0)
                x = r/most
                tight = np.where(x > .7, .7+.3*(1-np.exp(-(x-.7)/.3)), x)*most
                inward = (r-tight)*ramp(low+28, low+12, y)*ramp(30, 20, r)*(y >= top-.05)
                up = np.maximum(y-top+np.maximum(r-INSIDE, 0)/CONE, 0)*ramp(60, 34, r)*(r > INSIDE)
                # All points across a strip take the same way, or its triangles would run through the metal.
                mean = lambda q: np.tile(q.reshape(item['grid']).mean(0), item['grid'][0])  # noqa: E731, B023
                rise = aside & (mean(y) < low) & ((mean(y) < top) | (mean(up) < mean(inward)) | (mean(r) > 20))
                item['v'] = item['v']-np.where(rise[:, None], up[:, None]*axis, out*(inward/r)[:, None])
            # Wide strips turn into the band at a different height on each side. Their last points outside come closer until no edge cuts the rim.
            edge = np.unique(np.sort(np.concatenate([item['f'][:, k] for k in ([0, 1], [1, 2], [2, 0])]), axis=1), axis=0)
            for _ in range(20):
                y, out, r = place()
                a, b = np.where(y[edge[:, :1]] < y[edge[:, 1:]], edge, edge[:, ::-1]).T
                over = (y[a] < RIM) & (y[b] >= RIM) & (r[b] < 20) & (r[a] < 40)
                a, b = a[over], b[over]
                at = out[a]+(out[b]-out[a])*((RIM-y[a])/(y[b]-y[a]))[:, None]
                late = np.unique(a[np.linalg.norm(at, axis=1) > INSIDE+.3])
                if not len(late):
                    break
                item['v'][late] -= .25*out[late]


def metal_picture():
    """The colours of the metal. The band takes its steel at 0.30 of the width and its gold at 0.80. The edges are gold, because the other fittings use the corner."""
    a = np.full((16, 16, 3), (214, 160, 84), np.uint8)
    a[:, 2:9] = (172, 174, 178)
    return Image.fromarray(a)


def give(hair):
    """Lets the hair around each band follow the tail a little. The share falls to zero at `REACH` from the tie, and near the parting, so that the two sides never touch.

    Hair that lies on the head does not move at all. It would sink into the skin, and the skin would show in its place.
    """
    for item in hair.items:
        if item['tress'].any():
            continue
        v = item['v']
        share = np.zeros(len(v))
        for sign in (-1, 1):
            far = np.linalg.norm(v-TIE*[sign, 1, 1], axis=1)
            share = np.maximum(share, GIVE*ramp(REACH, 14, far)*ramp(*APART, sign*v[:, 0]))
        if share.any():
            share *= ramp(*OFF, hair.closest(v)[0])
        item['swing'] = np.maximum(item['swing'], share)
        item['tress'] = TAIL*(item['swing'] > 0).astype(np.uint8)


def tails(hair, rng):
    """Both tails with their bands. This comes after all the hair of the head."""
    give(hair)
    hair.tress = TAIL
    for sign in (-1, 1):
        tail(hair, sign, rng)
        band(hair, sign)
    hair.tress = 0
    cinch(hair)
