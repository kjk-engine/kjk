"""Bastila's hair: MakeHuman's ponytail01 fitted to her head in front of the crown, and the parting of `parting.py` and the two ponytails of `tails.py` behind it."""
import numpy as np
from scipy.interpolate import CubicSpline, PchipInterpolator, RegularGridInterpolator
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
        # In front of the ear they start under other hair.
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


def pull(tie, sign):
    """How far the end of a strand moves to reach its tie. `tie` is one move for both sides, or a dictionary with one for each side."""
    return tie[sign] if isinstance(tie, dict) else tie


def over_ears(hair, rng, tie=TIE, fit=None, before=(), most=None):
    """Thin strands that sag over the top of each ear. Each takes a slightly different way, so the hair ends there in a soft edge.
    `before` holds places in front of the way, so that the strands start under other hair. `most` is how high they lie at most."""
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
            p += pull(tie, sign)*ramp(.5,1,j)[:, None]
            if fit is not None:
                p = lifted(hair, p, 2.5, (2.,))
            d, q, n = hair.closest(p)
            high = (.8+rng.uniform(1.,3.))*ramp(0,.2,(j-first)/(last-first))+.4
            p += n*np.maximum(high-d, 0)[:, None]
            if most is not None:
                p = smooth(p-n*(np.clip(d-most-high, 0, 14)*ramp(.80,.55,j))[:, None], 1.)
            # The top of the ear faces up. Strands that took their light from it shone as a bright patch in the dark hair around them.
            face = unit(n+[sign*.4,.2,0]) if most is None else unit(head_normal(p)+[sign*.3,0,0])
            along = np.gradient(p, axis=0)
            width = rng.uniform(7,12) if not soft else rng.uniform(5,8)
            card = f'free{rng.integers(3,7)}' if not soft else f'lock{rng.integers(2)}'
            layers.ribbon(hair, p, unit(np.cross(along, face)), face, width, card, across=2 if not soft else 1, part=int(soft), curl=.08, strand=(first*.4, last))


# The lower edge of the hair from her left temple over the top of the ear to the hair behind it.
EAR_EDGE = [(70,24,67),(76,15,57),(81,6,44),(86,-1,30),(90,-4,15),(92,-10,1),(90,-20,-12),(82,-34,-27),(69,-51,-43),(48,-68,-56),(26,-80,-64)]


def drape(hair, s, rng, count, tie=TIE, fit=None, bare=False, calm=False):
    """Strands that start under the hair at the temple, run back along the lower edge of the hair and touch the top of the ear. Each lies at another height, so the edge is uneven and soft.
    `bare` means that no hair covers their start, so there their hairs start one after another. With `calm` the light falls on them as on
    the side of the head, and not as on the ear below them."""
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
            low = rng.uniform(-9,0) if not soft else rng.uniform(-3,3 if calm else 6)
            bow = np.sin(np.pi*np.clip(j*1.1, 0, 1))**.8
            # In front of the ear they spread out farther down and cover the hairline there.
            p[:,1] += -low*bow-deep*ramp(-.02,.16,j)*ramp(.42,.12,j)*1.15+layers.blend(m, 3, rng, 1.5)*bow
            p[:,0] += rng.uniform(0,2.5)*bow-.12*low*bow
            p = p*[sign,1,1]+pull(tie, sign)*ramp(.5,1,j)[:, None]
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
            if calm:
                face = unit(head_normal(p)+[sign*.3,0,0])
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
            p += np.array([0,-.75,.45])*(rng.uniform(-9,2)*bow**1.2)[:, None]
            p[:,1] += layers.blend(m, 2, rng, 1.6)*bow
            p = p*[sign,1,1]
            d, q, n = hair.closest(p)
            # The rim is thin, so the outer side of the ear is the side away from the head.
            face = unit(n*.5+[sign*1.,.1,.1])
            high = 1.+rng.uniform(.6,2.6)*bow
            p += face*np.clip(high-d, 0, 12)[:, None]
            layers.ribbon(hair, p, unit(np.cross(np.gradient(p, axis=0), face)), face, rng.uniform(4,8)*(1-.4*j), 'lock1' if rng.random() < .3 else f'fly{rng.integers(1,4)}', across=1, part=1,
                          strand=(.1+first*.3, .8*last))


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


# How high the surface of the hair may stand over the skin, by row and by the share of the way to the tie. It rises in a straight slope from the forehead
# to the clasp and lies close to the head at the sides, like the hair of the original model.
LOW_ROWS, LOW_PLACES = [0,3,5,7,9,11,13], [0,.04,.085,.17,.25,.33,.42,.5,1]
LOW = [[0,6.5,10,14,17.5,20,19,17,15], [0,6,9.5,13,16,18,17.5,16,14], [0,5,7.5,10,12,13.5,13.5,13,12], [0,3.5,5,6.5,8,9,10,10,10],
       [0,2.6,3.6,4.6,5.6,7,8,9,9], [0,2,3,4,5,6,7,8,8], [0,2,3,4,5,6,7,8,8]]


def lowered(hair, s):
    """The same surface, pressed down to the heights of `LOW`. The rows behind the ears stay as they are."""
    rows, places = s.p.shape[:2]
    a, t = np.meshgrid(np.minimum(abs(s.first+s.step*np.arange(rows)), 13), np.linspace(0, 1, places), indexing='ij')
    most = RegularGridInterpolator((LOW_ROWS, LOW_PLACES), np.array(LOW, float))(np.stack([a, t], -1))
    d, q, n = hair.closest(s.p)
    soft = np.minimum(1.5, .25*most+1e-3)
    high = -soft*np.logaddexp(-d/soft, -most/soft)
    move = gaussian_filter(np.minimum(high-d, 0)*ramp(14.5, 12.5, abs(s.first+s.step*np.arange(rows)))[:, None], (.8, 1.), mode='nearest')*ramp(0, .02, t)
    n = np.stack([gaussian_filter(x, (1.5, 2.), mode='nearest') for x in np.moveaxis(n, -1, 0)], -1)
    return layers.Sheet(s.p+unit(n)*move[..., None], s.first, head_normal, s.step)


def smooth(p, much):
    return np.stack([gaussian_filter1d(x, much, mode='nearest') for x in p.T], 1)


def laid(hair, p, high, turns=6):
    """Moves the points of a strand to the height `high` over the skin."""
    for _ in range(turns):
        d, q, n = hair.closest(p)
        p = smooth(p+n*(high-d)[:, None], .7)
    d, q, n = hair.closest(p)
    return p+n*np.maximum(high-d, 0)[:, None], n


# A broad lock comes out of the hair over her left eye, crosses the hairline and ends in the hair of her right temple. These are its lower and its upper edge.
# A thin strand crosses the bare skin close under it. Sideways and up, from the root to the tip.
SWEEP = [[(46,94),(43,81),(35,69),(21,61.5),(5,58.5),(-11,56),(-28,51.5),(-43,45),(-55,36.5),(-65,24),(-72,8)],
         [(37,107),(32,97),(22,88.5),(8,82),(-9,76.5),(-27,70),(-44,61.5),(-58,49),(-68,34),(-75,15)]]
ACROSS = [(45,88),(42,76),(36,66.5),(26,59.5),(11,54.5),(-8,49.8),(-26,44.8),(-42,38),(-55,29.5),(-65,18),(-72,6)]
# The rows of the hairline that the broad lock covers. No short hairs stand in front of it there, because they would show under the lock.
COVERED = (-8.8, 1.4)


def bare(a):
    """The share of the short hairs that stay in front of the hairline."""
    return np.maximum(ramp(COVERED[1], COVERED[1]+1.6, a), ramp(COVERED[0], COVERED[0]-.8, a))


def on_forehead(points, m):
    return layers.even(np.array([(x, y, 104-.0085*x*x) for x, y in points], float), m)


def sweep(hair, s, rng):
    """The broad lock on the hairline."""
    m, rows = 22, 7
    k = np.linspace(0, 1, m)
    low, top = (on_forehead(points, m) for points in SWEEP)
    grid = []
    for w in np.linspace(0, 1, rows):
        # Its middle stands higher than its edges. Its root and its upper edge come out from under the hair.
        high = 1.3+2.6*np.sin(np.pi*w)**.8-1.2*w
        p, _ = laid(hair, low+(top-low)*w, high)
        grid.append(rest(s, p, high+.4, ramp(0, .20, k))[0])
    grid = np.stack([gaussian_filter(x, (.7, 1.), mode='nearest') for x in np.moveaxis(np.array(grid), -1, 0)], -1)
    lock = layers.Sheet(grid, 0, head_normal)
    layers.shell(hair, lock, .7, 5.4, 'shell1', across=5, along=16, drop=.5, sink=.05, end=.97)
    for i, a in enumerate(np.linspace(.75, 5.4, 7)):
        layers.lock(hair, lock, a+rng.normal(0, .1), rng.uniform(7, 9.5), 0, rng.uniform(.93, 1), f'free{(3,4,0,5,3,6,4)[i]}', rng, across=2, along=15, lift=.5+.25*(i%3), dome=.9,
                    drift=rng.normal(0, .25), wave=.35, rise=.1, end_lift=.4, narrow=.8, shape=.7, skip=.08)
    for a in rng.uniform(.5, 5.6, 7):
        t = rng.uniform(0, .25)
        layers.lock(hair, lock, a, rng.uniform(4, 6), t, min(1, t+rng.uniform(.6, .8)), f'lock{rng.integers(2)}', rng, across=1, along=12, lift=rng.uniform(1.2, 1.7), dome=0,
                    drift=rng.normal(0, .5), wave=.6, rise=.2, end_lift=.3, shape=.2, part=1)


def across(hair, s, rng):
    """The thin strand on the bare forehead, with a few single hairs beside it."""
    m = 15
    k = np.linspace(0, 1, m)
    base = on_forehead(ACROSS, m)
    # Width, card, part, how far it strays, how much of the way it goes. The first card is closed, so that the skin does not show through the strand.
    for i, (width, card, part, stray, share) in enumerate([(7,'free4',0,0,1.),(5,'lock0',1,.6,.97),(4,'fly3',1,1.8,1.)]):
        p = np.stack([np.interp(k*share, k, x) for x in base.T], 1)
        p[:, 1] += stray*layers.blend(m, 3, rng, .9)*ramp(.05, .3, k)+.8*rng.normal()*(i > 0)
        # The strand bows off the forehead, and its shadow falls on the skin.
        p, n = laid(hair, p, 1.6+.25*i+3.1*np.sin(np.pi*np.clip(k*1.05, 0, 1))**1.2)
        # Its root comes out from under the hair, and its tip runs into the hair of the temple.
        p = smooth(rest(s, p, 1.7+.25*i, ramp(0, .12, k)*np.maximum(ramp(.30, .16, k), ramp(.80, .92, k)))[0], 1.)
        # The light comes from above, and the original's strand is dark. So it takes its light as if it faced a little downwards, and its cards show their darker upper part.
        layers.ribbon(hair, p, np.cross(np.gradient(p, axis=0), n), unit(n+np.array([0,-.9,0])), width*(.55+.45*ramp(0, .15, k))*(1-.72*k**2), card, part=part, curl=.10,
                      strand=(.12, .95), flip=i%2 == 1, span=(.08, .62))


# Pointed strands that hang from the hairline beside her left eye. The first number is the width at the root.
BESIDE_EYE = [(10.5, [(41,75,97),(47,63,94),(52,49,93),(55.5,31,95),(58,11,94),(59,-9,92),(58.5,-27,89),(57,-43,87)]),
              (12, [(52,68,89),(57,55,87),(61.5,39,85),(64.5,19,85),(66,-3,84),(66,-24,81),(64.5,-43,79),(62,-59,78)]),
              (9.0, [(59,58,80),(64,44,77),(67.5,26,76),(69.5,7,76),(70,-9,74),(69,-22,72)])]


def beside_eye(hair, s, rng):
    m = 11
    k = np.linspace(0, 1, m)
    for width, points in BESIDE_EYE:
        base = layers.even(np.array(points, float), m)
        for i, (card, wide, stray, share) in enumerate([('free3', 1., 0, 1.), ('lock0', .75, .5, .92), ('lock1', .8, 1.3, .84), ('fly2', .6, 2.6, .97)]):
            p = np.stack([np.interp(k*share, k, x) for x in base.T], 1)
            p += np.array([.35,0,.9])*(stray*layers.blend(m, 3, rng, .9)*ramp(.1, .5, k))[:, None]
            d, q, n = hair.closest(p)
            high = 1.4+.3*i+4.2*ramp(.12, .6, k)
            p = p+n*(high-d)[:, None]*np.maximum(ramp(.5, .2, k), d < high)[:, None]
            p = rest(s, p, 1.5+.3*i, ramp(.34, .16, k))[0]
            p = smooth(p, 1.)
            face = unit(n*(1-ramp(.1, .6, k))[:, None]+np.array([.62,.05,.78])*(.3+ramp(.1, .6, k))[:, None])
            side = unit(np.cross(np.gradient(p, axis=0), face))
            hair.tress = mesh.LOCK
            layers.ribbon(hair, p, side, face, width*wide*(.6+.4*ramp(0, .2, k))*(1-.80*k**1.5), card, across=2 if i == 0 else 1, part=int(i > 0), swing=.75*ramp(.30, .95, k), curl=.12, span=(.12, 1) if i == 0 else (0, 1))
            hair.tress = 0


def temple(hair, s, rng):
    """A long lock hangs in front of each ear and ends in a point under the jaw. It comes out from under the hair above the temple, and a few thin strands lie around it."""
    right = np.array([(-60,62,82),(-67,48,75),(-74,30,66),(-80,7,58),(-82,-17,53),(-82,-41,50),(-79,-66,49),(-74,-94,51),(-68,-124,56)], float)
    left = right*[-1,1,1]+[.5,-1,0]
    # Outwards, forwards at the temple, forwards at the tip, width, card, part, share of the way.
    full = [(.3,-9,-3,28,'root1',0,.97),(1.0,-15,-8,24,'root3',0,.86),(1.6,-4,0,19,'free3',0,1.),(2.1,-18,-11,17,'free4',0,.74),(2.5,-10,-4,14,'free0',0,.92)]
    thin = [(1.2,1,3,8,'free5',0,.97),(2.6,-14,-10,9,'free6',0,.97),(1.0,4,6,7,'lock1',1,.74),(2.9,-22,-19,9,'free5',0,.66)]
    for path in (right, left):
        m = 14
        # All locks of one side share a slight wave, and each adds a little of its own.
        turn = rng.uniform(0, 6.3)
        sign = np.sign(path[0,0])
        for out, start, front, width, card, part, share in full+thin:
            slim = width < 10
            base = layers.even(path, 200)
            p = base[np.linspace(0, share*199, m).astype(int)].copy()
            k = np.linspace(0, 1, m)
            loose = ramp(24, -30, p[:,1])
            grow = loose*ramp(.12,.9,k)
            stray = 1.7 if slim else .8
            p[:,0] += sign*out*(.4+.6*grow)+sign*layers.blend(m,3,rng,stray)*grow
            p[:,2] += start*ramp(34, 6, p[:,1])+(front-start)*grow+layers.blend(m,3,rng,1.6*stray)*grow+2.2*np.sin(p[:,1]/21+turn)*grow
            d, q, n = hair.closest(p)
            # It keeps clear of the cheek and the jaw.
            low = .9+.5*out*ramp(34, 10, p[:,1])+3.2*ramp(10, -30, p[:,1])
            p += n*np.where(p[:,1] > -112, np.maximum(low, d*(1-ramp(30, 20, p[:,1])))-d, 0)[:, None]
            # The locks at the back come over the hair above the ear and not out from under it.
            p = rest(s, p, .8+.4*out, ramp(-16, -4, p[:,1])*ramp(76, 64, p[:,2]))[0] if start < -8 else p
            p = smooth(p, 1.4)
            # The light falls on it as on the hair around it, and lower down as on a strand that hangs free.
            face = unit(n*(1-loose)[:, None]+np.array([sign*.92,.05,.38])*loose[:, None])
            hang = unit(np.array([-sign*.36,0,.93])+rng.normal(0,.08+.1*slim,3))
            side = unit(np.cross(np.gradient(p, axis=0), face))
            side = unit(side*np.where(project(side, hang) < 0, -1, 1)[:, None]*(1-loose)[:, None]+hang*loose[:, None])
            hair.tress = mesh.LOCK
            layers.ribbon(hair, p, side, face, width*(.60+.40*ramp(0,.2,k))*(1-.84*k**2.1), card, across=1 if slim else 3, part=part, swing=ramp(.36,.85,k), curl=.12, flip=rng.random() < .5,
                          span=(0,1) if part else (.12,1))
            hair.tress = 0


# The way of the lock behind her left ear, from the hair over the ear to the collar.
BEHIND_EAR = [(87,14,14),(90,2,2),(90,-16,-9),(86,-36,-18),(79,-56,-24),(72,-76,-25),(67,-96,-22),(63,-112,-16),(61,-126,-9)]


def behind_ear(hair, rng):
    """A full lock on each side comes out of the hair over the ear, hangs down behind the ear and ends in a point above the collar."""
    base = layers.even(np.array(BEHIND_EAR, float), 200)
    # Outwards, backwards, width, card, share of the way.
    plan = [(.0, 0, 24, 'root1', .96), (1.2, 6, 19, 'root3', .86), (.8, -6, 18, 'root0', .90), (2.2, 2, 15, 'free4', 1.), (2.6, -4, 10, 'free6', .93), (1.6, 10, 11, 'free3', .72), (2., -10, 9, 'free5', .80)]
    for sign in (-1, 1):
        for out, back, width, card, share in plan:
            m = 14
            k = np.linspace(0, 1, m)
            p = base[np.linspace(0, share*199, m).astype(int)]*[sign,1,1]
            grow = ramp(.05, .5, k)*(1-.75*k**2)
            p[:,2] -= back*grow+layers.blend(m, 4, rng, 1.3)*ramp(.2, 1, k)
            p[:,0] += sign*(out+layers.blend(m, 4, rng, .9)*ramp(.2, 1, k))
            d, q, n = hair.closest(p)
            above = p[:,1] > -75
            p += n*(above*np.maximum(3.+out-d, 0))[:, None]
            p = np.stack([gaussian_filter1d(x, 1.2, mode='nearest') for x in p.T], 1)
            face = unit(head_normal(p)*(1-ramp(.3, .8, k))[:, None]+np.array([sign*1.,.05,-.12])*(.4+ramp(.3, .8, k))[:, None])
            hair.tress = mesh.LOCK
            layers.ribbon(hair, p, np.cross(np.gradient(p, axis=0), face), face, width*(.62+.38*ramp(0, .25, k))*(1-.82*k**2.2), card, across=2, part=0, swing=.6*ramp(.30, .95, k), curl=.14, span=(.10, 1))
            hair.tress = 0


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
    if s is not None:
        clasp(hair, s)


def clasp(hair, s):
    # A shallow barrette with a raised rim crosses the crown.
    u = np.linspace(-1,1,49)[:,None]
    z = np.array([-5,-4.8,-4.1,-3.6,0,3.6,4.1,4.8,5,5,-5,-5])
    raise_by = np.array([-1,1,1.6,.6,1,.6,1.6,1,-1,-5,-5,-1])
    p = s.at(*np.broadcast_arrays(u*2.5, .30-z*.0020))
    p[...,1] += raise_by*1.1+5.8-3.*u**2
    p[...,1] += .72*np.cos(u*26)*np.exp(-.09*z*z)
    p[...,2] += 1.06*np.cos(u*15)*np.sin(z*.31)
    f = tris(quads(np.arange(p.size//3).reshape(p.shape[:2])))
    hair.add(p, f, np.zeros((*p.shape[:2],2)), cap_normals(p), 1, .4, part=2)


def build(refresh=False):
    import parting
    import scalp
    import tails
    import tied

    base = load_head('bastila','female',refresh)
    hair = Hair('bastila','female',base,[0,1615,0])
    obj = Obj('ponytail01')
    # Each step has random numbers of its own, so that a change to one leaves the others as they are.
    rng = [np.random.default_rng(70+k) for k in range(8)]
    s = lowered(hair, tied.combed(hair, surface(obj, tie=np.zeros(3)), np.random.default_rng(81), most=24., steep=.60))
    line = parting.line(hair)
    halves = {sign: parting.half(hair, s, line, sign) for sign in (-1, 1)}
    parting.gathered(hair, halves, parting.crest(hair, s), rng[0])
    # The strands over the ears end at the two ties.
    ends = {sign: (parting.TIE-[25,-81,-65])*[sign,1,1] for sign in (-1, 1)}
    hair.care = 4.
    over_ears(hair, rng[7], ends, before=[(48,58,94),(60,45,82)], most=4.)
    hair.care = 7.
    drape(hair, s, np.random.default_rng(79), 26, ends, calm=True)
    hair.care = 4.
    on_ears(hair, np.random.default_rng(77), 13)
    hair.care = 1.
    back = [layers.Hairline(hair, nape, np.linspace(nape.first+1, 18, 90)) for _, _, nape in halves.values()]
    middle = [layers.Hairline(hair, half, np.linspace(-1, parting.LAST, 120)) for _, half, _ in halves.values()]
    front = layers.Hairline(hair, s, np.linspace(-11.2, 11.2, 200))
    hair.care = 1.5
    tied.front_edge(hair, s, rng[1])
    layers.hairline(hair, front, rng[2], slant=18, thin=1.8, keep=bare)
    hair.care = 1.
    for edge in back:
        layers.fringe(hair, edge, rng[3], gap=2.2, width=8, before=(.5,8), reach=(12,22), height=1.4, slant=0, turn=14)
    for edge in middle:
        layers.fringe(hair, edge, rng[3], gap=2.4, width=7, before=(-.6,.6), reach=(12,24), height=1.2, slant=0, turn=12, points=5)
    hair.care = 2.
    temple(hair, s, rng[4])
    hair.care = 3.
    sweep(hair, s, np.random.default_rng(86))
    beside_eye(hair, s, np.random.default_rng(85))
    hair.care = 8.
    across(hair, s, np.random.default_rng(84))
    hair.care = 1.6
    behind_ear(hair, np.random.default_rng(83))
    sideburns(hair, np.random.default_rng(78))
    hair.care = 2.6
    tails.tails(hair, rng[5])
    hair.care = 1.
    clasp(hair, s)
    parting.clear_ears(hair)
    scalp.grow(hair, [front, *back, *middle], [s.part(-9, 9), *(sheet for half in halves.values() for sheet in half)], rng[6], dense=(1,9), before=3, strength=(.2,.65), partings=middle,
               fine=[(layers.Hairline(hair, s, np.linspace(lo, hi, 80)),13,number,.55,16) for lo, hi, number in ((COVERED[1]+.8,11.2,600),(-11.2,COVERED[0]-.4,130))])
    hair.export([obj.source], 'Bastila', 'bastila',
                'The cap follows Bastila\u2019s head in front of the crown. The parting, the two ponytails, the hairline, the strands, the loose pieces, the colours, the UVs and the metal bands are new.', count=15000)
    tails.metal_picture().save(mesh.ROOT/'bastila/metal.png')
    # The picture already has the colour of her target, so the tint only sets the brightness.
    # With more light through the hair, the crown is far brighter than the original's when the sun stands behind her.
    (mesh.ROOT/'bastila/hair_rm.txi').write_text('hair_shader 1\nhair_rough 0.30\nhair_shine 0.78\nhair_through 0.4\nhair_root 0.34\nhair_inside 0.74\n'
                                                 'hair_vary 3.0\nhair_flow 1\nhair_tint 0.295 0.216 0.155\n', encoding='ascii')


if __name__ == '__main__':
    build()
