"""Fit and cut MakeHuman's ponytail01 on Bastila's head."""
import numpy as np
from scipy.interpolate import CubicSpline, PchipInterpolator
from scipy.ndimage import gaussian_filter, gaussian_filter1d
from scipy.spatial import cKDTree

import layers
import mesh
import strands
from mesh import Hair, Obj, c, load_head, project, quads, sample, sat, tris, unit

# The keys mark selected rows of the existing cap. The values give the new
# positions of vertices along each row, from the forehead to the gold band.
STATIONS = [0, 1, 2, 4, 6, 8, 9, 10, 11, 12, 13, 14, 16]
SCULPT = {
    0: [(0,62,110),(0,75,107),(0,88,103),(0,110,80),(0,122,40),
        (0,119,-4),(0,105,-45),(0,74,-80),(0,32,-99),(0,-5,-99),
        (0,-38,-94),(0,-63,-92),(0,-83,-89)],
    3: [(28,60,105),(33,72,100),(40,82,93),(51,100,66),(56,104,30),
        (56,97,-14),(53,83,-49),(47,57,-78),(41,22,-91),(33,-9,-95),
        (24,-40,-93),(17,-65,-91),(11,-83,-84)],
    5: [(50,50,92),(55,58,87),(62,64,80),(74,70,59),(83,71,26),
        (85,65,-10),(80,54,-41),(69,35,-65),(58,9,-79),(46,-18,-84),
        (32,-46,-85),(22,-67,-84),(15,-83,-78)],
    7: [(64,34,76),(68,39,72),(74,43,66),(85,44,49),(92,40,24),
        (94,32,-3),(91,20,-27),(82,5,-49),(69,-13,-65),(53,-34,-73),
        (36,-55,-75),(24,-71,-76),(16,-83,-73)],
    9: [(71,12,60),(74,16,56),(78,18,51),(86,18,38),(92,12,20),
        (93,3,1),(90,-10,-16),(81,-26,-34),(68,-41,-50),(52,-55,-60),
        (35,-67,-66),(23,-76,-68),(16,-83,-69)],
    10: [(74,-8,47),(76,-4,44),(79,-1,40),(86,1,30),(91,-2,17),
         (91,-9,4),(87,-21,-11),(77,-36,-30),(64,-50,-46),(49,-62,-56),
         (33,-72,-63),(22,-79,-66),(15,-83,-67)],
    12: [(77,-19,-7),(77,-26,-16),(72,-41,-31),(60,-56,-45),
         (46,-68,-53),(30,-77,-58),(20,-81,-60),(13,-83,-62)],
    15: [(62,-56,-3),(60,-62,-11),(54,-70,-24),(45,-78,-37),
         (34,-83,-45),(23,-85,-50),(15,-85,-53),(9,-83,-57)],
    18: [(0,-88,-47),(0,-90,-50),(0,-92,-53),(0,-94,-54),
         (0,-93,-55),(0,-91,-55),(0,-87,-55),(0,-83,-55)],
}


def cap(obj):
    rows = obj.rows(1, 2943)
    rows[10] = [2683,2859,2684,2685,2686,2687]+rows[10]
    rows[-11] = [2773,2867,2774,2775,2776,2777]+rows[-11]
    # Interpolate the edits across the original mesh, including its asymmetry.
    delta = np.zeros_like(obj.v)
    for sign, split, end in [(1,10,18), (-1,11,19)]:
        for i in [0,6]:
            keys = [k for k in SCULPT if i or k <= 10]
            edits = []
            for key in keys:
                src = np.array(rows[sign*min(key, 18)])
                if sign < 0 and key >= 10:
                    src = np.array(rows[-key-1 if key != 18 else 18])
                idx = np.array(STATIONS)
                target = np.array(SCULPT[key], float)*[sign,1,1]
                if key > 10:
                    idx = np.array([0,2,3,4,5,6,8,10])
                original = obj.v[src[idx]]
                move = CubicSpline(idx, target-original)(np.arange(len(src)))
                edits.append(move if i == 0 else move[-11:])
            limits = [k if sign > 0 else (k*1.1 if k <= 10 else k+1) for k in keys]
            field = CubicSpline(limits, edits)
            for k in range(0, split+1) if not i else range(0, end+1):
                ids = rows[k*sign if k != 19 else 18]
                delta[ids if not i else ids[-11:]] = field(k)
    # Smooth the attachment at the nape.
    target = obj.v + delta
    for step in range(2):
        before = target.copy()
        for row in rows.values():
            for k in row[1:-1]:
                target[k] += .28*(before[list(obj.graph[k])].mean(0)-before[k])
    return rows, target-obj.v


def head_normal(p):
    return unit((p-[0, 16, 20])*[1.24, 1, .95])


def cap_normals(p):
    n = unit(np.cross(np.gradient(p, axis=0), np.gradient(p, axis=1)))
    if np.median(project(n, head_normal(p))) < 0:
        n *= -1
    return n


def length(p):
    d = np.linalg.norm(np.diff(p, axis=1), axis=-1)
    t = np.pad(np.cumsum(d, axis=1), ((0,0),(1,0)))
    return t/np.maximum(t[:, -1:], .001)


# The ponytail sits a little to her right.
TIE = np.array([-24., 0, 0])


def lifted(hair, p, gap, soft, turns=10):
    """Lifts points off the ear in one smooth movement. The folds of the ear would push single points in different directions."""
    p = p.copy()
    for _ in range(turns):
        d, _, n = hair.closest(p)
        near = c.smoothstep(66,76,abs(p[...,0]))*c.smoothstep(-72,-50,p[...,1])*c.smoothstep(34,18,p[...,1])*c.smoothstep(48,36,p[...,2])
        side = unit(n*.5+np.sign(p[...,:1])*[1.,0,0])
        push = side*(np.clip(gap-d, 0, 5)*near)[..., None]
        p += 1.6*gaussian_filter(push, (*soft, 0), mode='nearest')
    return p


def surface(obj, crown=1., tie=TIE, fit=None):
    """The MakeHuman cap on the head as one sheet. Its rows run from the hairline to the band."""
    rows, delta = cap(obj)
    p = obj.v+delta
    grid = np.array([layers.even(p[rows[k if k > -18 else 18]], 49) for k in range(-18, 19)])
    a = np.arange(-18, 19)[:, None]
    t = np.linspace(0, 1, 49)[None]
    n = layers.Sheet(grid, -18, head_normal).n
    # The hair over the forehead stands up in a soft roll. It fades out to the sides without an edge.
    roll = PchipInterpolator([0,.035,.075,.12,.17,.23,.31,.40,.50,.62,1], [0,1,4,8,10,9,6,4,3,1,0])(t)
    roll = gaussian_filter1d(roll, .8, axis=1, mode='nearest')
    roll = roll*np.cos(np.clip(a/7.5, -1, 1)*np.pi/2)**1.5
    body = 4.5*np.sin(np.pi*np.clip(t*1.05, 0, 1))**.8*c.smoothstep(13, 8, abs(a))
    # The hair behind the ears is full, so that no step shows below the rolls.
    body = body+5*np.sin(np.pi*np.clip(t*.95+.03, 0, 1))*c.smoothstep(9.5, 12.5, abs(a))*c.smoothstep(18, 14.5, abs(a))
    # Large rolls at the sides turn slowly around the head on their way to the band.
    turn = abs(a)/2.7+1.15*t+.35*np.sin(5*t+a*.2)
    waves = (abs(np.sin(np.pi*turn))**.75-.62)*7*np.sin(np.pi*np.clip(t*.98+.02, 0, 1))**.7
    waves = waves*c.smoothstep(4.5, 7.5, abs(a))*c.smoothstep(12, 9.6, abs(a))
    waves = waves*(.45+.55*crown)
    body = body*(.6+.4*crown)
    if crown == 1:
        # Soft, separate waves run up from the forehead, and the outline is not quite even.
        env = np.sin(np.pi*np.clip(t/.66, 0, 1))**.8*c.smoothstep(10.5, 6.5, abs(a))
        ridge = np.sin(2*np.pi*(a/3.3+.55*t+.16*np.sin(a*.9)))+.55*np.sin(2*np.pi*(a/1.9-.5*t)+1.3)
        body = body+env*(1.25*ridge+layers.blend(37, 9, np.random.default_rng(64), 1.1)[:, None])
    grid = grid+n*((roll*crown+body+waves)[..., None])
    grid[..., 2] += 2*(roll/12)*crown
    if crown == 1:
        # The strands of the crown start a little to her left and run together at the clasp.
        s = layers.Sheet(grid, -18, head_normal)
        clasp = np.exp(-np.square((t-.36)/.17))
        near = c.smoothstep(10.5, 2, abs(a))
        rows_ = a*(1-.52*clasp*near)+1.5*near*(1-c.smoothstep(0, .33, t))*c.smoothstep(.0, .06, t)
        grid = s.at(rows_, np.broadcast_to(t, rows_.shape))
    grid = grid+tie*c.smoothstep(.5, 1, t)[..., None]
    return layers.Sheet(grid if fit is None else fit(grid), -18, head_normal)


def pulled(hair, s, rng, tie=TIE, start=0., loose=228, fit=None, under=1.8, high=(4.2,6.4), root=(.005,.02), skip=.04, pieces=46, broad=(1.8,2.8), halo=0, late=.03, ears=0):
    """Covers the sheet: a closed layer, broad locks, thin pieces, fine hairs at the hairline, and flyaways. `under` is how deep the closed layer lies, and `high` is how far
    the thin pieces stand off. The broad locks start between the two places `root`, and `skip`
    leaves out the part of their pictures where the hairs start one after another. `pieces` is the number of thin pieces, `broad` the height of the broad locks,
    and `halo` the number of short fine hairs that stand off all around the outline. The thin pieces start behind the place `late`.
    `ears` is the number of strands along the top of each ear for a style without a side sweep."""
    for lo, hi, card, flip in [(-18,-9,'shell0',False),(-9,0,'shell1',False),(0,9,'shell0',True),(9,18,'shell1',True)]:
        layers.shell(hair, s, lo, hi, card, across=18, along=34, drop=under, sink=.06, flip=flip, start=start)
    # Broad locks lie side by side like roof tiles.
    for a in np.r_[np.arange(-10.6, 10.7, 1.15)]:
        side = np.sign(a)*ramp(0, 1.2, abs(a))
        # On her right the sweep covers the hair above the ear, so the locks start under it there.
        low = bool(halo or ears) and abs(a) > 7.8
        layers.lock(hair, s, a+rng.normal(0,.15), rng.uniform(18,32), rng.uniform(*root)+(.12+.04*rng.random())*(bool(halo) and low and a < 0), rng.uniform(.86,1), f'root{rng.integers(5)}', rng,
                    across=4, along=40 if abs(a) < 7 else 28, lift=rng.uniform(*broad), dome=3., tilt=-1.3*side+.15*rng.normal(), drift=rng.normal(0,.45)-.6*side*ramp(3,6,abs(a)),
                    wave=.55, rise=.12, bunch=1.4, skip=.16 if low else skip)
    for a in np.r_[np.arange(-17.4, -11, 1.2), np.arange(11.4, 18, 1.2)]:
        layers.lock(hair, s, a, rng.uniform(14,20), rng.uniform(.01,.03), .98, f'root{rng.integers(5)}', rng, across=2, along=10,
                    lift=rng.uniform(.8,2), dome=1.4, wave=.3, rise=.3, skip=.04)
    over_ears(hair, rng, tie, fit, [(48,58,94),(60,45,82)] if halo else ())
    if halo or ears:
        drape(hair, s, np.random.default_rng(79), ears or 26, tie, fit, bool(ears))
    on_ears(hair, np.random.default_rng(77), 13, fit=fit)
    # Strands from the temples cover the upper edge of the ears.
    for sign in (-1, 1):
        for a in np.linspace(9.4, 11.6, 9):
            layers.lock(hair, s, sign*a, rng.uniform(9,15), rng.uniform(.0,.05)+.10*(bool(halo) and sign < 0), rng.uniform(.75,1), f'free{rng.integers(7)}', rng, across=2, along=18,
                        lift=rng.uniform(1.5,4), dome=1.4, drift=sign*rng.uniform(0,.5), wave=.5, rise=.2, fall=.3)
    for _ in range(pieces):
        a = rng.uniform(-10.5, 10.5)
        t = rng.uniform(late,.5)
        layers.lock(hair, s, a, rng.uniform(9,17), t, min(1, t+rng.uniform(.38,.6)), f'free{rng.integers(3,7)}', rng, across=2, along=12,
                    lift=rng.uniform(*high), dome=1.2, tilt=rng.normal(0,.5), drift=rng.normal(0,.9), wave=.5, rise=.25, fall=.3, end_lift=.5, root_lift=.65)
    layers.flyaways(hair, s, rng, loose, (-11, 11), (.02,.75), width=(6,10), points=9)
    if halo:
        layers.flyaways(hair, s, rng, halo, (-13, 13), (.04,.80), reach=(9,24), lift=(1.4,3.2), arc=(1,4), width=(3.5,7), points=6, wild=.8)


ramp = layers.ramp


# The way of the hair that lies over the top of her left ear, from the temple to the band.
OVER_EAR = [(73,24,56),(79,18,44),(86,11,28),(92,4,12),(93.5,-5,-4),(90,-17,-17),(82,-33,-31),(68,-52,-46),(48,-69,-57),(24,-81,-65)]


def over_ears(hair, rng, tie=TIE, fit=None, before=()):
    """Thin strands that sag over the top of each ear. Each takes a slightly different way, so the hair ends there in a soft edge.
    `before` holds places in front of the way, so that the strands start under other hair."""
    way = np.array([*before, *OVER_EAR], float)
    base = layers.even(way if fit is None else fit(way), 120)
    for sign in (-1, 1):
        for k in range(21):
            soft = 9 <= k < 15
            behind = k >= 15  # These cover the edge of the hair behind the ear.
            m = 20
            first, last = rng.uniform(0,.12), rng.uniform(.72,1)
            j = np.linspace(first, last, m)
            p = np.stack([np.interp(j, np.linspace(0,1,120), q) for q in base.T], 1)*[sign,1,1]
            low = rng.uniform(-2,3) if not soft else rng.uniform(1,10)
            p[:,1] -= low*np.sin(np.pi*np.clip(j*1.15, 0, 1))**1.3
            if behind:
                p[:,1] -= rng.uniform(4,20)*ramp(.36,.56,j)*ramp(1,.72,j)
                p[:,2] += 5*ramp(.42,.56,j)*ramp(1,.72,j)
            p[:,1] += layers.blend(m, 3, rng, .8)
            p += tie*ramp(.5,1,j)[:, None]
            if fit is not None:
                p = lifted(hair, p, 2.5, (2.,))
            d, q, n = hair.closest(p)
            high = (.8+rng.uniform(1.,3.))*ramp(0,.2,(j-first)/(last-first))+.4
            p += n*np.maximum(high-d, 0)[:, None]
            face = unit(n+[sign*.4,.2,0])
            along = np.gradient(p, axis=0)
            width = rng.uniform(7,12) if not soft else rng.uniform(5,8)
            card = f'free{rng.integers(3,7)}' if not soft else f'lock{rng.integers(2)}'
            layers.ribbon(hair, p, unit(np.cross(along, face)), face, width, card, across=2 if not soft else 1, part=int(soft), curl=.08, strand=(first*.4, last))


# The lower edge of the hair from her left temple over the top of the ear to the hair behind it.
EAR_EDGE = [(70,24,67),(76,15,57),(81,6,44),(86,-1,30),(90,-4,15),(92,-10,1),(90,-20,-12),(82,-34,-27),(69,-51,-43),(48,-68,-56),(26,-80,-64)]


def drape(hair, s, rng, count, tie=TIE, fit=None, bare=False):
    """Strands that start under the hair at the temple, run back along the lower edge of the hair and touch the top of the ear. Each lies at another height, so the edge is uneven and soft.
    `bare` means that no hair covers their start, so there their hairs start one after another."""
    way = np.array(EAR_EDGE, float)
    base = layers.even(way if fit is None else fit(way), 120)
    for sign in (-1, 1):
        for k in range(count):
            # The strands that hang lowest are the finest ones.
            m, deep = 18, rng.uniform(-1,17)*rng.random()**.6
            soft = k%5 >= 3 or deep > 8
            first, last = rng.uniform(0,.24 if bare else .10), rng.uniform(.55,.98)
            j = np.linspace(first, last, m)
            p = np.stack([np.interp(j, np.linspace(0,1,120), q) for q in base.T], 1)
            # The highest strands lie farthest outside, and the lowest ones close to the ear.
            low = rng.uniform(-9,0) if not soft else rng.uniform(-3,6)
            bow = np.sin(np.pi*np.clip(j*1.1, 0, 1))**.8
            # In front of the ear they spread out farther down and cover the hairline there.
            p[:,1] += -low*bow-deep*ramp(-.02,.16,j)*ramp(.42,.12,j)*1.15+layers.blend(m, 3, rng, 1.5)*bow
            p[:,0] += rng.uniform(0,2.5)*bow-.12*low*bow
            p = p*[sign,1,1]+tie*ramp(.5,1,j)[:, None]
            d, q, n = hair.closest(p)
            face = unit(n*.6+[sign*.9,.25,.05])
            high = .5+(.8+rng.uniform(.3,1.8))*ramp(0,.15,(j-first)/(last-first))
            p += face*np.clip(high-d, 0, 12)[:, None]
            # In front of the ear the hair above it stands off the head, and the strands lie on that hair.
            p, top, _ = rest(s, p, rng.uniform(.8,2.4), ramp(.50,.36,j))
            p = np.stack([gaussian_filter1d(x, 1.5, mode='nearest') for x in p.T], 1)
            if bare:
                # At the temple they lie under the hair of the hairline, and the light falls on them as on that hair.
                _, _, over = rest(s, p, 0)
                p = p-top*((over+1.6)*ramp(.34,.16,j))[:, None]
                d, _, n = hair.closest(p)
                p = p+n*np.clip(.35-d, 0, 6)[:, None]
                p = np.stack([gaussian_filter1d(x, .8, mode='nearest') for x in p.T], 1)
                face = unit(top+(face-top)*ramp(.12,.42,j)[:, None])
            layers.ribbon(hair, p, unit(np.cross(np.gradient(p, axis=0), face)), face, (rng.uniform(5,8) if soft else rng.uniform(7,11))*(1-.3*j), f'lock{int(rng.random() < .5)}' if soft else f'free{rng.integers(3,7)}',
                          across=1, part=int(soft), strand=(0 if bare else .05+first*.3, .9*last))


# The way of the finest strands over the rim of her left ear, from the hair above it to the hair behind it.
ON_EAR = [(84,12,40),(89,3,27),(94,-7,14),(96,-17,3),(95,-28,-8),(88,-40,-20),(76,-52,-33),(60,-64,-46)]


def on_ears(hair, rng, count=13, fit=None):
    """A few fine strands lie on the rim of each ear, so the hair does not end there in a cut line."""
    path = np.array(ON_EAR, float) if fit is None else fit(np.array(ON_EAR, float))
    base = layers.even(path, 80)
    for sign in (-1, 1):
        for _ in range(count):
            m = 13
            first, last = rng.uniform(0,.38), rng.uniform(.60,1)
            j = np.linspace(first, last, m)
            p = np.stack([np.interp(j, np.linspace(0,1,80), q) for q in base.T], 1)
            bow = np.sin(np.pi*np.clip((j-first)/(last-first), 0, 1))
            # Each strand sags a different way down over the rim.
            p += np.array([0,-.75,.45])*(rng.uniform(-9,6)*bow**1.2)[:, None]
            p[:,1] += layers.blend(m, 2, rng, 1.6)*bow
            p = p*[sign,1,1]
            d, q, n = hair.closest(p)
            # The rim is thin, so the outer side of the ear is the side away from the head.
            face = unit(n*.5+[sign*1.,.1,.1])
            high = 1.+rng.uniform(.6,2.6)*bow
            p += face*np.clip(high-d, 0, 12)[:, None]
            layers.ribbon(hair, p, unit(np.cross(np.gradient(p, axis=0), face)), face, rng.uniform(4,8)*(1-.4*j), 'lock1' if rng.random() < .3 else f'fly{rng.integers(1,4)}', across=1, part=1,
                          strand=(.1+first*.3, .8*last))


# The side sweep runs from her left temple over the forehead and the right temple to the top of the right ear.
# These are the places of its lower and its upper edge.
SWEEP_LOW = [(67,32,74),(57,46,90),(45,55,101),(28,60,108),(8,58,112),(-12,53,112),(-31,46,106),(-47,37,95),(-60,27,82),(-70,18,68),(-79,9,52),(-87,1,34),(-91,-8,14),(-90,-18,-4)]
SWEEP_HIGH = [(66,40,74),(58,54,87),(46,66,97),(30,77,102),(9,85,103),(-12,88,100),(-32,82,96),(-49,71,87),(-62,58,75),(-73,45,62),(-82,36,44),(-89,27,24),(-92,16,4),(-91,3,-14)]


def rest(s, p, gap, share=1.):
    """Lifts points off the hair under them, so that they lie at least `gap` above it. Also gives that hair's normal and the height before."""
    a, t = np.meshgrid(np.linspace(-13, 13, 420), np.linspace(0, .6, 260), indexing='ij')
    top, n = s.at(a, t).reshape(-1, 3), s.normal(a, t).reshape(-1, 3)
    d, i = cKDTree(top).query(p, k=6)
    w = 1/np.maximum(d, .5)**2
    w /= w.sum(-1, keepdims=True)
    out = unit((n[i]*w[..., None]).sum(-2))
    high = (w*project(p[..., None, :]-top[i], n[i])).sum(-1)
    return p+out*(np.maximum(0, gap-high)*share)[..., None], out, high


def fringe(hair, s, rng):
    """The hair that falls to the side over the forehead."""
    low, high = (layers.even(np.array(q, float), 61) for q in (SWEEP_LOW, SWEEP_HIGH))
    # The lower edge wanders a little.
    low += unit(high-low)*(layers.blend(61, 9, rng, 1.5)*ramp(0, 6, np.arange(61)))[:, None]
    u = np.linspace(0, 1, 13)[:, None]
    p = low[None]*(1-u[..., None])+high[None]*u[..., None]
    for _ in range(3):
        _, q, n = hair.closest(p)
        p = q+n*6*np.sin(np.pi*.5*u)[..., None]
    _, q, n = hair.closest(p)
    t = np.linspace(0, 1, q.shape[1])[None]
    # It is thin at both ends, and its lower edge lies on the skin. Its upper edge lies in the fold under the hair over the forehead.
    thick = .3+(.3+6.6*np.sin(np.pi*np.clip(u*.8, 0, 1))**1.35)*np.sin(np.pi*(.10+.80*t))**.6
    p = q+n*thick[..., None]
    side = ramp(.42, .62, t)*np.ones_like(u)
    p, out, high = rest(s, p, 1.5+2.4*np.sin(np.pi*np.clip(u*.85+.08, 0, 1)), side)
    n = unit(n+out*side[..., None])
    # The hair over the forehead and at the side rolls over the upper part of the sweep, so the sweep comes out from under it everywhere.
    under = np.maximum(ramp(.58, .90, u)*ramp(.95, .82, t), ramp(.09, .02, t))
    p = p-out*(under*(3.2+np.maximum(0, high)))[..., None]
    p = np.stack([gaussian_filter(x, (.9, 1.6), mode='nearest') for x in np.moveaxis(p, -1, 0)], -1)
    w = layers.Sheet(p, 0, lambda g: n)
    rows = len(p)-1
    # The closed layer ends some millimetres above the lower edge. Below it there are only thin pieces and single hairs, so no rim shows.
    layers.shell(hair, w, 2.6, rows*.96, 'shell1', across=9, along=30, drop=.9, start=.0, end=.66, bunch=1)
    for a in np.linspace(2.5, rows*.95, 11):
        layers.lock(hair, w, a, rng.uniform(11,16), rng.uniform(0,.04), rng.uniform(.80,1), f'root{rng.integers(3,5)}', rng, across=3, along=24,
                    lift=rng.uniform(.6,1.5), dome=1.2, tilt=.4, drift=rng.normal(0,.5), wave=.35, rise=.1, fall=.3, end_lift=.5, skip=.04)
    for j in range(34):
        # Every third piece lies at the lower edge.
        a, t0 = rng.uniform(.5, 2.6) if j%3 == 0 else rng.uniform(1.5, rows), rng.uniform(0,.5)
        layers.lock(hair, w, a, rng.uniform(7,13), t0, min(1, t0+rng.uniform(.36,.55)), f'free{rng.integers(3,7)}', rng, across=2, along=16,
                    lift=rng.uniform(.4,1.0) if a < 2.6 else rng.uniform(1.0,3.0), dome=.9 if a > 2.6 else .4, drift=rng.normal(0,1.2), wave=.7, rise=.2, fall=.35, end_lift=.4)
    # Along the lower edge fine hairs lie on the skin. They run almost the same way as the sweep and go under its lowest strands.
    # At her left temple, where the sweep grows out of the skin, some start up to 13 millimetres in front of it.
    step = float(np.linalg.norm(w.at(np.zeros(9), np.linspace(.1,.9,9))-w.at(np.ones(9), np.linspace(.1,.9,9)), axis=1).mean())
    for j in range(84):
        t0 = .70*rng.random()**1.5
        far = (3.4+9*ramp(.20,.02,t0))*rng.random()**2.2+.8*rng.random()
        long = rng.uniform(20,36)*ramp(-.05,.18,t0)+rng.uniform(10,16)+1.2*far
        k = np.linspace(0, 1, 6)
        tt = np.minimum(t0+long*k/w.length(0), 1)
        up = -far+(far+rng.uniform(1.5,5))*k**.9
        edge = w.at(np.zeros(6), tt)
        path = np.where((up > 0)[:, None], w.at(np.maximum(up, 0)/step, tt), edge+(edge-w.at(np.ones(6), tt))*(np.maximum(-up, 0)/step)[:, None])
        d, q, nn = hair.closest(path)
        path = q+nn*np.where(up < 1, np.clip(d, .3, .35+.5*k), np.maximum(d, .5)+.5)[:, None]
        path = np.stack([gaussian_filter1d(x, .7, mode='nearest') for x in path.T], 1)
        _, _, nn = hair.closest(path)
        card = 'baby' if j%3 else 'lock1'
        layers.ribbon(hair, path, np.cross(np.gradient(path, axis=0), nn), nn, rng.uniform(2.5,5) if card == 'baby' else rng.uniform(3,6), card, flip=rng.random() < .5, strand=(.0, .5))
    # Longer single hairs follow the lower edge.
    for _ in range(46):
        a, t0 = rng.uniform(-.8, 1.4), rng.uniform(0,.75)
        k = np.linspace(0, 1, 8)
        tt = np.minimum(t0+rng.uniform(.14,.34)*k, 1)
        aa = a+rng.normal(-.1,.6)*k
        path = w.at(np.maximum(aa, 0), tt)+(w.at(np.zeros(8),tt)-w.at(np.ones(8),tt))*np.maximum(-aa,0)[:, None]
        d, q, nn = hair.closest(path)
        path = path+nn*(np.maximum(.4-d, 0)+.3+rng.uniform(.4,1.4)*np.sin(np.pi*k))[:, None]
        layers.ribbon(hair, path, np.cross(np.gradient(path, axis=0), nn), nn, rng.uniform(4,7), f'fly{rng.integers(1,4)}', strand=(t0, tt[-1]))
    layers.flyaways(hair, w, rng, 38, (1, rows), (.0,.75), reach=(30,70), lift=(.8,1.8), arc=(.5,2.2), width=(6,10), wild=.15)
    return w


def temple(hair, s, rng, sweep):
    """Loose locks at both temples that hang in front of the ears in long thin curves. On her right they are the lowest hair of the sweep, which
    leaves it at the temple and falls down. On her left they come out from under the hair above the temple."""
    right = np.array([(-70,17,70),(-76,2,62),(-80,-16,56),(-79,-40,51),(-76,-64,49),(-73,-90,50),(-70,-118,53),(-65,-142,58)], float)
    left = np.array([(62,57,83),(68,46,75),(75,28,66),(81,4,59),(83,-18,55),(82,-40,53),(78,-62,53),(75,-86,56),(75,-110,60)], float)
    # Outwards, forwards at the temple, forwards at the tip, width, card, part, share of the way.
    # Together the full locks make a soft curtain that is about 25 millimetres wide and reaches the front edge of the ear.
    full = [(.2,-9,-6,9,'free0',0,.62),(.5,-5,-3,8,'free1',0,.74),(.3,-12,-9,10,'free2',0,.55),(.4,-7,-2,8,'free1',0,.66),(.8,-17,-14,10,'free0',0,.60),
            (1.0,-14,-10,9,'free2',0,.72),(.7,-22,-19,10,'free1',0,.48),(1.2,-19,-15,8,'free0',0,.66),(.9,-25,-21,9,'free2',0,.42)]
    thin = [(1.2,1,2,8,'lock0',1,1),(1.0,-5,-5,9,'lock0',1,.88),(.8,4,6,7,'lock1',1,.72),(1.6,8,12,7,'lock1',1,.95),(2.2,-12,-15,9,'lock0',1,.92),(.4,2,7,8,'lock0',1,.60),
            (2.0,-22,-23,9,'lock0',1,.66),(1.6,-27,-25,8,'lock1',1,.52),(1.4,-2,4,8,'lock0',1,.80),(1.9,-17,-19,9,'lock0',1,.78),(2.4,-8,-11,9,'lock0',1,.70),
            (1.8,-20,-16,8,'lock1',1,.96),(1.3,-10,-7,8,'lock0',1,1),(2.1,-15,-21,8,'lock1',1,.60)]
    for path, plan in [(right, full+thin), (left, full[:3]+full[4:]+thin[:3]+thin[4:])]:
        m = 21
        # All locks of one side share a slight wave, and each adds one of its own.
        turn = rng.uniform(0, 6.3)
        sign = np.sign(path[0,0])
        for out, start, front, width, card, part, share in plan:
            if sign < 0:
                # The lock lies in the sweep first. Each one leaves it at another place.
                a, t0 = rng.uniform(.2,3.2), rng.uniform(.24,.38)
                on = sweep.at(np.linspace(a, .3*a, 6), np.linspace(t0, .52, 6))
                base = layers.even(np.concatenate([on, path]), 200)
            else:
                base = layers.even(path, 200)
            p = base[np.linspace(0, share*199, m).astype(int)].copy()
            k = np.linspace(0, 1, m)
            loose = ramp(24, -30, p[:,1])
            grow = loose*ramp(.12,.9,k)
            p[:,0] += sign*out*grow+sign*layers.blend(m,3,rng,2.4)*grow
            # Each lock hangs in a bow of its own.
            p[:,2] += start*ramp(34, 6, p[:,1])+(front-start)*grow+layers.blend(m,3,rng,3.8)*grow+rng.uniform(-3,6)*np.sin(np.pi*k)*loose+2.6*np.sin(p[:,1]/19+turn)*grow
            d, q, n = hair.closest(p)
            near = p[:,1] > -70
            low = .8+(.8+1.2*rng.random()+1.2*(part == 1))*ramp(34, 10, p[:,1])
            p += n*(near*(np.maximum(low, d*(1-ramp(30, 20, p[:,1])))-d))[:, None]
            if sign < 0:
                # In the sweep it lies among the upper strands.
                on_top, _, _ = rest_on(sweep, p, .5+1.1*rng.random())
                p = p+(on_top-p)*ramp(20, 30, p[:,1])[:, None]
            # The locks at the back come over the hair above the ear and not out from under it.
            p = rest(s, p, .6+1.4*rng.random(), ramp(-16, -4, p[:,1])*ramp(76, 64, p[:,2]))[0] if start < -9 else p
            p = np.stack([gaussian_filter1d(x, 1.4, mode='nearest') for x in p.T], 1)
            # The light falls on it as on the hair around it, and lower down as on a strand that hangs free.
            face = unit(n*(1-loose)[:, None]+np.array([sign*.80,.05,.60])*loose[:, None])
            hang = unit(np.array([-sign*.60,0,.80])+rng.normal(0,.2,3))
            side = unit(np.cross(np.gradient(p, axis=0), face))
            side = unit(side*np.where(project(side, hang) < 0, -1, 1)[:, None]*(1-loose)[:, None]+hang*loose[:, None])
            layers.ribbon(hair, p, side, face, width*(.55+.45*ramp(0,.15,k))*(1-.62*k**1.4), card, across=2 if part == 0 else 1, part=part, swing=ramp(.4,1,k)*.6, curl=.12*rng.choice([-1,1]))


def sideburns(hair, rng, count=(30, 38)):
    """Fine short hairs on the skin in front of the ears. They grow down and back, stand close together under the hair, and thin out toward the face."""
    # Two lines on her left side: the upper one lies under the hair, and the lower one is where the last hairs end.
    top = layers.even(np.array([(68,34,71),(73,26,64),(77,18,56),(80,13,46),(81,10,38)], float), 50)
    low = layers.even(np.array([(75,12,65),(77,3,61),(78,-6,55),(80,-14,50),(81,-16,43)], float), 50)
    for sign, many in zip((-1, 1), count):
        for _ in range(many):
            u, v = rng.random()**.75, rng.random()**1.7
            root = np.array([np.interp(u*49, np.arange(50), q) for q in top.T])*(1-v)+np.array([np.interp(u*49, np.arange(50), q) for q in low.T])*v
            long = rng.uniform(12,22)*(1-.45*v)
            k = np.linspace(0, 1, 5)
            way = np.array([.12, -1, -.45+rng.normal(0,.22)])
            p = (root+unit(way)*(long*k)[:, None]+np.array([0,0,-1.])*(rng.uniform(0,4)*k**2)[:, None])*[sign,1,1]
            d, q, n = hair.closest(p)
            p = q+n*(.3+rng.uniform(.2,.9)*np.sin(np.pi*k*.8))[:, None]
            card = 'baby' if v > .35 or rng.random() < .4 else f'edge{rng.integers(2)}'
            layers.ribbon(hair, p, np.cross(np.gradient(p, axis=0), n), n, rng.uniform(4,7), card, flip=rng.random() < .5, strand=(0,.3))


def rest_on(sweep, p, gap):
    """Lifts points until they lie `gap` above the sweep."""
    a, t = np.meshgrid(np.linspace(0, len(sweep.p)-1, 60), np.linspace(.1, .8, 160), indexing='ij')
    top, n = sweep.at(a, t).reshape(-1, 3), sweep.normal(a, t).reshape(-1, 3)
    d, i = cKDTree(top).query(p)
    high = project(p-top[i], n[i])
    return p+n[i]*np.maximum(0, gap-high)[:, None], n[i], high


def tail(hair, obj, rng, shift=TIE, fly=60):
    """MakeHuman's ponytail under the band, with its own strips and thin pieces around it."""
    # The tail hangs clear of the neck and the back.
    places = np.linspace(0,1,40)
    way = tail_line(places)+shift
    thick = np.interp(places,[0,.12,.35,.7,1],[15,23,28,23,9])
    away = np.zeros(40)
    for _ in range(12):
        d = hair.closest(way-np.stack([0*away,0*away,away],1), body=True)[0]
        away += np.maximum(0, thick+5-d)*ramp(.05,.25,places)
    away = np.maximum(gaussian_filter1d(away,3,mode='nearest'),0)
    line = lambda t: tail_line(t)-np.stack([0*t,0*t,np.interp(t,places,away)],-1)
    for index in [0,2,*range(12,48)]:
        faces, tex = obj.cut(index)
        pairs, indices = np.unique(np.c_[faces.ravel(), tex.ravel()], axis=0, return_inverse=True)
        f = tris(indices.reshape(-1,4))
        v = obj.v[pairs[:,0]]
        uv = obj.tex[pairs[:,1]]
        x, y, z = v.T
        t = sat((736-y)/299)
        dx = np.interp(y,[437,510,580,640,700,721,736],[0,2,-1,-3,0,0,0])
        dz = np.interp(y,[437,510,580,640,700,721,736],[-77,-84,-82,-81,-71,-63,-58])
        radius = np.interp(y,[437,565,650,700,721,736],[1.0,1.12,1.16,1.18,.90,.82])
        center = line(t)+shift
        p = center+np.stack([(x-dx)*radius, .08*(z-dz), (z-dz)*radius], 1)
        n = unit(p-center)
        swing = c.smoothstep(.08,1,t)
        if index < 3:
            s = .025+.94*uv[:,0]
            hair.add(p, f, strands.place('shell0' if index else 'shell1', s, sat(1.02-uv[:,1]*2.05)), n, .3, t, swing)
        else:
            u = np.isin(pairs[:,0], obj.strip(index)[0]).astype(float)
            p = p+n*rng.uniform(.3,2.2)
            hair.add(p, f, strands.place(f'{"root" if t.min() < .1 else "free"}{index%7}', u, (t-t.min())/np.ptp(t)), n, .81, t, swing)
    for _ in range(fly):
        t0 = rng.uniform(0,.75)
        k = np.linspace(0,1,9)
        t = np.minimum(t0+rng.uniform(.14,.35)*k, 1.03)
        a = rng.uniform(0,2*np.pi)+rng.normal(0,.5)*k
        r = np.interp(t,[0,.12,.35,.7,1],[15,23,28,23,9])+rng.uniform(.5,2)+rng.uniform(1,7)*np.sin(np.pi*k)
        n = np.stack([np.sin(a),0*a,np.cos(a)],1)
        p = line(t)+shift+n*r[:, None]
        side = np.stack([np.cos(a),0*a,-np.sin(a)],1)*np.cos(1.1)+n*np.sin(1.1)*rng.choice([-1,1])
        layers.ribbon(hair, p, side, n, rng.uniform(4,7), f'fly{rng.choice(4)}', strand=(t0,t[-1]), swing=c.smoothstep(.08,1,t))


def tail_line(t):
    """The middle of the ponytail from the band to the tip."""
    return np.stack([3*np.sin(t*7)-t*12,-73-299*t*.89,-72-48*t-17*np.sin(t*np.pi)+6*np.sin(9*t)],-1)


def metal(hair, s, shift=TIE):
    # Turn a thin stepped cuff around the base of the ponytail.
    theta = np.linspace(0,2*np.pi,57)[:,None]
    profile = np.array([[-3,1.01],[-2.8,1.055],[-2,1.06],[-1.6,1.02],
                        [1.6,1.02],[2,1.06],[2.8,1.055],[3,1.01],[3,.83],[-3,.83],[-3,1.01]])
    y, r = profile.T
    p = np.stack(np.broadcast_arrays(17*r*np.cos(theta),-84+y,-73+18*r*np.sin(theta)), -1)
    f = tris(quads(np.arange(p.size//3).reshape(p.shape[:2])))
    n = unit(np.stack(np.broadcast_arrays(np.cos(theta), y*0, np.sin(theta)), -1))
    hair.add(p+shift, f, np.zeros((*p.shape[:2],2)), n, 1, .05, part=2)
    if s is None:
        return
    # A shallow barrette with a raised rim crosses the crown.
    u = np.linspace(-1,1,49)[:,None]
    z = np.array([-5,-4.8,-4.1,-3.6,0,3.6,4.1,4.8,5,5,-5,-5])
    raise_by = np.array([-1,1,1.6,.6,1,.6,1.6,1,-1,-5,-5,-1])
    p = s.at(*np.broadcast_arrays(u*3.4, .30-z*.0026))
    p[...,1] += raise_by*1.5+8.6-2.5*u**2
    p[...,1] += .72*np.cos(u*26)*np.exp(-.09*z*z)
    p[...,2] += 1.06*np.cos(u*15)*np.sin(z*.31)
    f = tris(quads(np.arange(p.size//3).reshape(p.shape[:2])))
    hair.add(p, f, np.zeros((*p.shape[:2],2)), cap_normals(p), 1, .4, part=2)


def build(refresh=False):
    base = load_head('bastila','female',refresh)
    hair = Hair('bastila','female',base,[0,1615,0])
    obj = Obj('ponytail01')
    # Each step has random numbers of its own, so that a change to one leaves the others as they are.
    rng = [np.random.default_rng(70+k) for k in range(8)]
    s = surface(obj)
    pulled(hair, s, rng[0], loose=100, high=(3.2,5.4), pieces=72, broad=(1.6,2.7), halo=112, late=.18)
    sweep = fringe(hair, s, rng[1])
    sides = [layers.Hairline(hair, s, np.linspace(lo, hi, 80)) for lo, hi in [(-11.2,-6),(5.6,11.2)]]
    # On her right the sweep and the locks of the temple cover the hairline. On her left single hairs grow in front of it down to the ear.
    seen = layers.Hairline(hair, s, np.linspace(5.6, 8.2, 60))
    back = [layers.Hairline(hair, s, np.linspace(lo, hi, 90)) for lo, hi in [(-18,-11.8),(11.8,18)]]
    front = layers.Hairline(hair, s, np.linspace(-6, 5.6, 80))
    layers.fringe(hair, seen, rng[2], gap=.95, width=6, before=(-1.5,12), reach=(9,17), height=1.0, slant=38, turn=16, points=5, thin=2.6)
    for line in back:
        layers.fringe(hair, line, rng[3], gap=2.2, width=8, before=(.5,8), reach=(12,22), height=1.4, slant=-30, turn=12)
    temple(hair, s, rng[4], sweep)
    sideburns(hair, np.random.default_rng(78))
    tail(hair, obj, rng[5])
    metal(hair, s)
    import scalp
    edge = layers.Hairline(hair, sweep, np.full(150,.5), np.linspace(.02,.55,150), inside=(1,0), grow=(1,.25))
    scalp.grow(hair, [*sides, *back, front, edge], s, rng[6], dense=(4.5,15), before=4, strength=(.12,.5),
               fine=[(edge,15,900,.55,9), (seen,14,520,.5,14)])
    hair.export([obj.source], 'Bastila', 'bastila',
                'The cap follows Bastila\u2019s head. The ponytail sits at the nape. The side sweep, strands, loose pieces, colours, UVs and gold fittings are new.')
    # The picture already has the colour of her target, so the tint only sets the brightness.
    (mesh.ROOT/'bastila/hair_rm.txi').write_text('hair_shader 1\nhair_rough 0.42\nhair_shine 0.62\nhair_root 0.38\nhair_inside 0.85\n'
                                                 'hair_vary 0.7\nhair_flow 1\nhair_tint 0.55 0.55 0.56\n', encoding='ascii')


if __name__ == '__main__':
    build()
