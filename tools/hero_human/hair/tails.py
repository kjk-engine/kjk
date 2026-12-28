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
from mesh import TAIL, unit
from parting import AXIS, RING, TIE

# The middle of the tail on her left side, from the tie to the tip. It leans back over the collar, so that its whole thickness lies outside the back of her clothes.
HANG = np.array([(38, -80, -57), (41, -96, -66), (45, -117, -80.5), (49, -139, -90.5), (52, -160, -97), (53, -181, -102), (52, -200, -104.5), (50.5, -218, -104.5)], float)
# How thick the tail is along the way, as a share of its length, and the radius there.
THICK = ([0, .08, .20, .40, .58, .76, .90, 1], [10.5, 11.5, 15, 17.5, 15.5, 10.5, 5.5, 1.5])
FLAT = .82  # the tail is a little flatter from front to back
BAND = 21.  # the height of the band
# How much of the tail's swing the band and the hair around it take, how far from the tie that hair ends, and how far from the parting it stays.
GIVE, REACH, APART = .33, 82., (5., 16.)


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
    """How far the tail follows the wind at each place. Under the band it starts with the band's own share."""
    return GIVE+(1-GIVE)*ramp(.02, .52, t)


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


def band(hair, sign, rings=5, around_=22):
    """The band: rings of grey steel, one over the other, and a ring of gold at the lower end."""
    m = np.array([sign, 1., 1.])
    axis = AXIS*m
    side = unit(np.array([1., 0, 0])-axis*axis[0])
    out = np.cross(side, axis)
    top, pitch = -.36*BAND, BAND/(rings+.55)
    y, r, gold = [top-.2], [-1.8], [0]
    for k in range(rings):
        last = k == rings-1
        high, wide = (1.9, pitch*1.5) if last else (1.35, pitch)
        for u in ((0, .12, .34, .66, .88) if not last else (0, .1, .3, .7, .9, 1)):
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


def metal_picture():
    """The colours of the metal. The band takes its steel at 0.30 of the width and its gold at 0.80. The edges are gold, because the other fittings use the corner."""
    a = np.full((16, 16, 3), (214, 160, 84), np.uint8)
    a[:, 2:9] = (172, 174, 178)
    return Image.fromarray(a)


def give(hair):
    """Lets the hair around each band follow the tail a little. The share falls to zero at `REACH` from the tie, and near the parting, so that the two sides never touch."""
    for item in hair.items:
        if item['tress'].any():
            continue
        v = item['v']
        share = np.zeros(len(v))
        for sign in (-1, 1):
            far = np.linalg.norm(v-TIE*[sign, 1, 1], axis=1)
            share = np.maximum(share, GIVE*ramp(REACH, 14, far)*ramp(*APART, sign*v[:, 0]))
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
