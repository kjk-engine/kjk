"""Lowers the bottom of the female buttocks and blends it into the back of the thigh.

`sculpt_female_low_back.py` runs this as its last step. Before it, the buttock ended at the height of the crotch
in a ledge about 40 mm high, and the thigh below was a flat wall.

The step has three parts. First the skin of the underside slides down the body, so that the buttock gets longer
without stretched skin. Next the old ledge near the inner thigh is smoothed. The mesh has many points close together
there, and without this they keep a hard corner about 35 mm from the middle. Last, the back surface moves to the
depths in TARGET, which fill the hollow below the buttock and make the hamstring fuller.

Nothing moves above TOP, below BOTTOM, at the front, at the crotch or at the outer side of the hip.
All shapes are in metres in the MHR bind pose: Y up, +Z to the front.
"""
import numpy as np

TOP, BOTTOM = 905.0, 540.0  # mm above the floor
SLIDE = 32.0  # how far the underside slides down, in mm
SLIDE_AT = (905.0, 845.0, 834.0, 765.0)  # the slide grows from the first height to the second and fades from the third to the fourth

# Where the back surface should be: depth z in mm for each height y (mm) and distance from the middle |x| (mm).
# Seen from the side this is one round arc from the waistband into a full hamstring, with no flat part and no fold.
# The hamstring is fullest between 750 and 650 mm and runs out above the knee.
Y = [900, 885, 870, 855, 840, 825, 810, 795, 780, 765, 750, 735, 720, 700, 680, 660, 640, 620, 600, 580, 560, 540]
TARGET = {
    30: [-118.5, -119.7, -115.8, -105.4, -91.7, -78.2, -66.8, -56.5, -45.0, None, None, None, None, None, None, None, None, None, None, None, None, None],
    45: [-120.5, -121.1, -117.7, -112.8, -107.9, -101.8, -93.3, -83.6, -73.0, -62.0, -53.0, -44.0, -36.0, -25.5, -16.1, None, None, None, None, None, None, None],
    60: [-118.9, -119.6, -116.5, -112.5, -108.8, -103.8, -97.0, -89.9, -82.9, -76.6, -72.0, -67.8, -63.9, -58.0, -50.0, -39.3, -30.3, -23.9, -19.6, None, None, None],
    75: [-117.0, -117.7, -114.8, -111.5, -108.8, -105.2, -100.0, -94.4, -88.9, -84.2, -81.2, -78.5, -76.1, -72.6, -68.0, -60.7, -53.5, -47.8, -42.9, -41.3, -40.4, -40.1],
    90: [-111.3, -112.1, -109.3, -106.4, -104.4, -102.2, -98.6, -94.6, -90.5, -86.8, -84.6, -82.5, -80.7, -78.0, -74.6, -69.3, -63.9, -59.4, -54.2, -51.8, -50.1, -49.4],
    105: [-101.7, -102.3, -99.9, -97.8, -97.0, -96.0, -93.8, -91.0, -88.2, -85.8, -84.6, -83.2, -82.0, -80.0, -77.4, -73.1, -68.4, -64.2, -59.1, -56.3, -54.4, -54.1],
    120: [-90.3, -90.6, -89.1, -87.8, -87.4, -87.2, -86.0, -84.2, -82.5, -81.2, -80.9, -80.1, -79.4, -78.0, -75.9, -72.0, -68.1, -64.2, -60.2, -57.8, -56.9, -59.1],
    135: [-78.3, -78.5, -77.6, -76.9, -76.7, -76.5, -75.7, -74.6, -73.7, -73.0, -72.9, -72.6, -71.9, -70.3, -68.3, -65.0, -61.4, -58.2, -54.9, -53.3, -53.6, -57.1],
}

# The smoothing of the old ledge works between these distances from the middle, heights and depths, in mm.
# It fades in from the first number to the second and out from the third to the fourth.
RELAX_X = (12.0, 28.0, 66.0, 96.0)
RELAX_Y = (776.0, 800.0, 842.0, 868.0)
RELAX_Z = (-14.0, -40.0)
RELAX_ROUNDS = 25  # before the depths are set
POLISH_ROUNDS = 7  # and once more at the end, so that no ridge stays beside the cleft

# The base mesh has a crease below the buttock. After the slide it is a thin line in the skin just below the briefs, where the
# slope changes by up to 7 degrees within 8 mm. This takes it out and keeps the round form.
EVEN = ((14.0, 30.0, 125.0, 150.0), (735.0, 760.0, 822.0, 850.0), (-14.0, -40.0))
EVEN_REACH = 11.0  # mm of height over which the depth is evened out

# How much of the skin at the back follows the pelvis at each height, in place of the thigh. Before, this share fell from
# 50% to 12% within 80 mm, and the skin folded in there when the leg stretched back.
PELVIS_Y = [680, 700, 720, 740, 760, 780, 800, 820, 840, 860, 880, 900, 930]
PELVIS = [0.05, 0.09, 0.13, 0.18, 0.24, 0.305, 0.37, 0.43, 0.48, 0.525, 0.56, 0.585, 0.61]


def ss(t):
    t = np.clip(t, 0, 1)
    return t * t * (3 - 2 * t)


def slide(P):
    """How far (mm) each point slides down."""
    x, y, z = np.abs(P[:, 0]) * 1000, P[:, 1] * 1000, P[:, 2] * 1000
    a, b, c, d = SLIDE_AT
    return SLIDE * ss((a - y) / (a - b)) * ss((y - d) / (c - d)) * ss((x - 3) / 24) * ss((158 - x) / 62) * ss((-z - 4) / 46)


class Fill:
    """How far (mm, + is forward) the back surface moves after the slide."""

    def __init__(s, V, F, height, blur, spline):
        import warnings
        warnings.simplefilter("ignore")
        s.xs, s.ys = np.arange(0, 186.0, 3.0), np.arange(521.0, 931.0, 3.0)
        s.rear = height(V * 1000, F, s.xs, s.ys)
        Z = blur(blur(s.rear, 1.2, 0), 1.2, 1)
        step = {x: np.array([np.nan if v is None else v for v in t]) - np.interp(Y, s.ys, Z[:, int(round(x / 3))]) for x, t in TARGET.items()}
        step[30] = np.where(np.isfinite(step[30]), step[30], 0.8 * step[45])  # lower down, the inner thigh follows its neighbour
        c = {}
        for x, d in step.items():
            d[0] = d[-1] = 0
            c[x] = np.where((s.ys >= Y[-1]) & (s.ys <= Y[0]), spline(Y, np.nan_to_num(d), s.ys), 0)
        zero = np.zeros(len(s.ys))
        xk = [-30, -15, 0, 15, *TARGET, 156, 186]
        rows = [c[30], 0.35 * c[30], zero, 0.35 * c[30], *c.values(), zero, zero]
        D = np.stack([np.interp(s.xs, xk, r) for r in np.array(rows).T])
        full = np.c_[D[:, :0:-1], D]
        s.D = blur(blur(full, 1.8, 0), 2.2, 1)[:, len(s.xs) - 1:]
        # Past the edge of the leg the nearest known depth stands in, so that the depth test below has a value everywhere.
        R = Z.copy()
        for r in R:
            g = np.isfinite(r)
            if g.any():
                r[~g] = np.interp(s.xs[~g], s.xs[g], r[g])
        s.R = np.nan_to_num(R)

    def sample(s, D, P):
        gi = np.clip(np.abs(P[:, 0]) * 1000 / 3, 0, len(s.xs) - 1.001)
        gj = np.clip((P[:, 1] * 1000 - s.ys[0]) / 3, 0, len(s.ys) - 1.001)
        i, j = gi.astype(int), gj.astype(int)
        u, v = gi - i, gj - j
        return (D[j, i] * (1 - u) + D[j, i + 1] * u) * (1 - v) + (D[j + 1, i] * (1 - u) + D[j + 1, i + 1] * u) * v

    def __call__(s, P):
        y, z = P[:, 1] * 1000, P[:, 2] * 1000
        near = ss((s.sample(s.R, P) + 75 - z) / 65)  # only the back surface moves, not the front of the thigh
        return s.sample(s.D, P) * near * ss((TOP - y) / 20) * ss((y - BOTTOM) / 40) * ss((-z + 6) / 30)


def inside(P, zone):
    """How strongly each point belongs to a zone, from 0 to 1."""
    x, y, z = np.abs(P[:, 0]) * 1000, P[:, 1] * 1000, P[:, 2] * 1000
    (a, b, c, d), (e, f, g, h), deep = zone
    return ss((x - a) / (b - a)) * ss((d - x) / (d - c)) * ss((y - e) / (f - e)) * ss((h - y) / (h - g)) * ss((z - deep[0]) / (deep[1] - deep[0]))


class Relax:
    """Smooths a zone on the dense mesh, and gives every other point the same movement."""

    def __init__(s, V, F, rounds):
        from scipy.spatial import cKDTree
        much = inside(V, (RELAX_X, RELAX_Y, RELAX_Z))
        E = np.unique(np.sort(np.concatenate([F[:, [0, 1]], F[:, [1, 2]], F[:, [2, 0]]]), axis=1), axis=0)
        E = E[(much[E] > 0).any(1)]
        count = np.maximum(np.bincount(E.ravel(), minlength=len(V)), 1)[:, None]
        W = V.copy()
        for _ in range(rounds):
            total = np.zeros_like(W)
            np.add.at(total, E[:, 0], W[E[:, 1]])
            np.add.at(total, E[:, 1], W[E[:, 0]])
            W += 0.5 * much[:, None] * (total / count - W)
        s.D = W - V
        s.tree = cKDTree(V)

    def __call__(s, P):
        far, i = s.tree.query(P, k=8)
        w = np.maximum(1 - far / np.maximum(far[:, -1:], 1e-9), 0) ** 2 / np.maximum(far, 1e-5) ** 2
        w /= w.sum(1, keepdims=True)
        return (s.D[i] * w[..., None]).sum(1)


class Even:
    """Evens out the depth of the back surface along its height. It works in millimetres and not from point to point, because
    the points lie close together at a crease."""

    def __init__(s, V, F, height):
        s.xs, s.ys = np.arange(0, 160.0, 1.5), np.arange(EVEN[1][0] - 40, EVEN[1][3] + 40, 1.0)
        Z = height(V * 1000, F, s.xs, s.ys)
        k = np.exp(-0.5 * (np.arange(-40, 41) / EVEN_REACH) ** 2)
        side = np.exp(-0.5 * (np.arange(-4, 5) / 1.5) ** 2)

        def blur(A):
            A = np.apply_along_axis(np.convolve, 0, A, k, "same")
            return np.apply_along_axis(np.convolve, 1, A, side, "same")

        # Twice, with the rest of the first time added back: this keeps the round form.
        known = np.isfinite(Z)
        share = np.maximum(blur(known.astype(float)), 1e-9)
        first = blur(np.where(known, Z, 0)) / share
        rest = blur(np.where(known, Z - first, 0)) / share
        s.D = np.where(known, first + rest - Z, 0)

    def __call__(s, P):
        gi = np.clip(np.abs(P[:, 0]) * 1000 / 1.5, 0, len(s.xs) - 1.001)
        gj = np.clip(P[:, 1] * 1000 - s.ys[0], 0, len(s.ys) - 1.001)
        i, j = gi.astype(int), gj.astype(int)
        u, v = gi - i, gj - j
        d = (s.D[j, i] * (1 - u) + s.D[j, i + 1] * u) * (1 - v) + (s.D[j + 1, i] * (1 - u) + s.D[j + 1, i + 1] * u) * v
        out = np.zeros_like(P)
        out[:, 2] = d * inside(P, EVEN) / 1000
        return out


def even_normals(P, N, V, dense, reach=0.005):
    """New lighting directions for the points `P` in the zone of EVEN, taken from the dense mesh `V` with the directions `dense`.
    The coarse mesh has narrow and wide triangles side by side there, and its own directions show the old crease as a line."""
    from scipy.spatial import cKDTree
    much = inside(P, EVEN)
    on = np.nonzero(much > 0)[0]
    far, i = cKDTree(V).query(P[on], k=60)
    new = (dense[i] * np.exp(-0.5 * (far / reach) ** 2)[..., None]).sum(1)
    new /= np.linalg.norm(new, axis=1, keepdims=True)
    out = N.copy()
    out[on] += much[on, None] * (new - N[on])
    return out / np.linalg.norm(out, axis=1, keepdims=True)


class Fold:
    """The whole step as one movement of space."""

    def __init__(s, V, F, height, blur, spline):
        low = s.down(V)
        s.relax = Relax(low, F, RELAX_ROUNDS)
        s.polish = s.even = None
        s.fills = []
        for _ in range(3):  # the later passes only correct the few millimetres that the blur in Fill leaves
            s.fills.append(Fill(s(V), F, height, blur, spline))
        s.polish = Relax(s(V), F, POLISH_ROUNDS)
        s.even = Even(s(V), F, height)

    @staticmethod
    def down(P):
        Q = P.copy()
        Q[:, 1] -= slide(P) / 1000
        return Q

    def __call__(s, P):
        Q = s.down(P)
        Q += s.relax(Q)
        for fill in s.fills:
            Q[:, 2] += fill(Q) / 1000
        for last in (s.polish, s.even):
            if last:
                Q = Q + last(Q)
        return Q


def share_pelvis(V, idx, w, bones):
    """New weights for the skin at the back of the hip and thigh, with the pelvis share of PELVIS. `V` is the shape after the step.

    The thigh's bones keep their shares of the rest, and no point gets a new bone.
    """
    names = [str(b).lower() for b in bones]
    x, y, z = V[:, 0] * 1000, V[:, 1] * 1000, V[:, 2] * 1000
    much = ss((np.abs(x) - 12) / 30) * ss((160 - np.abs(x)) / 45) * ss((-z - 5) / 40) * ss((930 - y) / 50) * ss((y - 680) / 30)
    pelvis = idx == names.index("pelvis_g")
    thigh = np.zeros(idx.shape, bool)
    for side, on in (("l", x > 0), ("r", x < 0)):
        thigh |= np.isin(idx, [i for i, n in enumerate(names) if n.startswith(f"{side}thigh")]) & on[:, None]
    p, t = (w * pelvis).sum(1), (w * thigh).sum(1)
    use = (much > 0) & (p > 0) & (t > 0) & (p + t > 0.8)
    new = np.where(use, p + much * (np.interp(y, PELVIS_Y, PELVIS) * (p + t) - p), p)
    out = w.astype(np.float64).copy()
    out = np.where(pelvis & use[:, None], out * (new / np.maximum(p, 1e-9))[:, None], out)
    out = np.where(thigh & use[:, None], out * ((p + t - new) / np.maximum(t, 1e-9))[:, None], out)
    return out.astype(w.dtype)


def stretch(A, B, F):
    """The largest and smallest stretch of each triangle, as singular values."""
    def frame(V):
        a, b = V[F[:, 1]] - V[F[:, 0]], V[F[:, 2]] - V[F[:, 0]]
        n = np.cross(a, b)
        x = a / np.maximum(np.linalg.norm(a, axis=1, keepdims=True), 1e-12)
        y = np.cross(n, x)
        y /= np.maximum(np.linalg.norm(y, axis=1, keepdims=True), 1e-12)
        return np.stack([np.stack([(a * x).sum(1), (b * x).sum(1)], 1), np.stack([(a * y).sum(1), (b * y).sum(1)], 1)], 1)
    M = frame(A)
    ok = np.abs(np.linalg.det(M)) > 1e-10
    v = np.ones((len(F), 2))
    v[ok] = np.linalg.svd(frame(B)[ok] @ np.linalg.inv(M[ok]), compute_uv=False)
    return v[:, 0], v[:, 1]
