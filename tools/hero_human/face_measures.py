"""Face measures: named distances, heights and angles that a person would use to describe a face.

Every measure is a function of a few places on the head. The slider builder turns each measure into a
direction in the space of scanned heads.
"""
from __future__ import annotations

from functools import lru_cache

import numpy as np

import common as c

# Extra places on the template, in millimetres. "front" looks along the face, "side" from the character's left.
FRONT = {
    "trichion": (0, 358), "forehead": (0, 340), "forehead_l": (32, 340), "glabella": (0, 317), "browridge_l": (30, 316),
    "nasion": (0, 304), "rhinion": (0, 285), "bridge_l": (8, 288), "bridge_mid_l": (10, 277), "pronasale": (0, 268), "tip_l": (8, 266),
    "ala_l": (17, 262), "cheekbone_f_l": (45, 275), "infraorbital_l": (30, 283), "cheek_f_l": (42, 245), "nasolabial_l": (27, 245),
    "philtrum": (0, 247), "labiomental": (0, 215), "pogonion": (0, 202), "chin_l": (15, 200), "chin_wide_l": (27, 203), "menton": (0, 191.5),
    "under_lid_l": (31, 290), "above_lid_l": (31, 311),
}
SIDE = {
    "temple_l": (322, 62), "zygion_l": (285, 58), "cranium_l": (345, -10), "gonion_l": (222, 38), "jaw_mid_l": (208, 62),
    "cheek_s_l": (245, 72), "hollow_l": (238, 85), "neck_l": (170, 5),
}


@lru_cache(maxsize=1)
def places():
    """Returns the names, and for each place the template points it averages and their weights."""
    g = c.gnm()
    v = g.template * 1000
    skin = np.nonzero(g.group("skin_exterior") & ~g.group("ears"))[0]
    names, idx, wgt = [], [], []

    def add(name, i, w):
        names.append(name)
        idx.append(np.asarray(i, np.int64))
        wgt.append(np.asarray(w, np.float64) / np.sum(w))

    lm = np.loadtxt(c.SOURCES / "gnm/gnm/shape/data/landmarks/head_sparse_68.txt")
    for k, row in enumerate(lm):
        add(f"l{k}", row[::2].astype(int), row[1::2])

    def patch(p3, r):
        d = np.linalg.norm(v[skin] - p3, axis=1)
        near = np.argsort(d)[:40]
        w = np.exp(-((d[near] / r) ** 2))
        w[w < 0.02] = 0
        if w.sum() == 0:
            w[0] = 1
        return skin[near], w

    f = np.concatenate([g.quads[:, [0, 1, 2]], g.quads[:, [0, 2, 3]]])
    fs = f[np.all(np.isin(f, skin), axis=1)]

    def ray(axis, a, b):
        """The outermost skin point where the two other coordinates equal `a` and `b`."""
        o = [k for k in range(3) if k != axis]
        t = v[fs][:, :, o]
        d0, d1, d2 = t[:, 1] - t[:, 0], t[:, 2] - t[:, 0], np.array([a, b]) - t[:, 0]
        den = d0[:, 0] * d1[:, 1] - d0[:, 1] * d1[:, 0]
        ok = np.abs(den) > 1e-9
        den = np.where(ok, den, 1)
        s = (d2[:, 0] * d1[:, 1] - d2[:, 1] * d1[:, 0]) / den
        u = (d0[:, 0] * d2[:, 1] - d0[:, 1] * d2[:, 0]) / den
        hit = np.nonzero(ok & (s >= -1e-6) & (u >= -1e-6) & (s + u <= 1 + 1e-6))[0]
        x = v[fs[hit]][:, :, axis]
        d = (1 - s[hit] - u[hit]) * x[:, 0] + s[hit] * x[:, 1] + u[hit] * x[:, 2]
        k = d.argmax()
        p = np.zeros(3)
        p[axis], p[o[0]], p[o[1]] = d[k], a, b
        return p

    for n, (x, y) in FRONT.items():
        add(n, *patch(ray(2, x, y), 4.0))
    for n, yz in SIDE.items():
        add(n, *patch(ray(0, *yz), 6.0))
    add("vertex", *patch(v[skin[v[skin][:, 1].argmax()]] * [0, 1, 1], 10.0))
    add("occiput", *patch(_back(v, skin), 10.0))
    ear = np.nonzero(g.group("ears") & (v[:, 0] > 0))[0]
    add("ear_top_l", ear[np.argsort(-v[ear][:, 1])[:6]], np.ones(6))
    add("ear_bottom_l", ear[np.argsort(v[ear][:, 1])[:6]], np.ones(6))
    add("ear_out_l", ear[np.argsort(-v[ear][:, 0])[:6]], np.ones(6))
    back = ear[np.argsort(v[ear][:, 2])[:6]]
    add("ear_back_l", back, np.ones(6))
    eye = np.nonzero(g.group("left_eye") & g.group("eye_interiors"))[0]
    add("eyeball_l", eye, np.ones(len(eye)))
    # The mirror places on the character's right side.
    for n in [n for n in names if n.endswith("_l")]:
        k = names.index(n)
        add(n[:-2] + "_r", g.mirror[idx[k]], wgt[k])
    return names, idx, wgt


def _back(v, skin):
    s = skin[(np.abs(v[skin][:, 0]) < 6) & (v[skin][:, 1] > 290) & (v[skin][:, 1] < 345)]
    return v[s[v[s][:, 2].argmin()]]


def place_matrix(arrays: np.ndarray) -> np.ndarray:
    """Places of every array of head points: `(..., points, 3)` to `(..., places, 3)`."""
    names, idx, wgt = places()
    return np.stack([np.tensordot(arrays[..., i, :], w, axes=([-2], [0])) for i, w in zip(idx, wgt)], -2)


# Eyes, brows and mouth in the 68 landmarks: 36 to 41 is the character's right eye, 42 to 47 the left one.
def measures(p: np.ndarray) -> dict:
    """All measures of a face, in millimetres and degrees, from its places `(..., places, 3)` in metres."""
    names, _, _ = places()
    at = {n: k for k, n in enumerate(names)}
    P = p * 1000

    def q(n):
        return P[..., at[n if isinstance(n, str) else f"l{n}"], :]

    def half(l, r):
        """Average of a left place and a mirrored right place."""
        return 0.5 * (q(l) + q(r) * [-1, 1, 1])

    X, Y, Z = 0, 1, 2
    eye_in, eye_out = half(42, 39), half(45, 36)
    up, lo = 0.5 * (half(43, 38) + half(44, 37)), 0.5 * (half(47, 40) + half(46, 41))
    b_in, b_mid, b_out = half(22, 21), half(24, 19), half(26, 17)
    corner = half(54, 48)
    s = lambda n: half(n + "_l", n + "_r")  # noqa: E731
    eye = 0.5 * (eye_in + eye_out)
    face = q("pogonion")
    deg = np.degrees
    m = {
        # Head
        "head_width": 2 * s("cranium")[..., X],
        "head_height": q("vertex")[..., Y] - eye[..., Y],
        "head_depth": q("glabella")[..., Z] - q("occiput")[..., Z],
        "face_length": q("nasion")[..., Y] - q("menton")[..., Y],
        "forehead_width": 2 * s("temple")[..., X],
        "forehead_slope": q("glabella")[..., Z] - q("trichion")[..., Z],
        # Brow
        "brow_height": b_mid[..., Y] - eye[..., Y],
        "brow_tilt": deg(np.arctan2((b_out - b_in)[..., Y], (b_out - b_in)[..., X])),
        "brow_arch": b_mid[..., Y] - 0.5 * (b_in + b_out)[..., Y],
        "brow_ridge": s("browridge")[..., Z] - s("eyeball")[..., Z],
        "brow_spacing": 2 * b_in[..., X],
        # Eyes
        "eye_width": np.linalg.norm(eye_out - eye_in, axis=-1),
        "eye_open": up[..., Y] - lo[..., Y],
        "eye_spacing": 2 * eye[..., X],
        "eye_depth": s("cheekbone_f")[..., Z] - s("eyeball")[..., Z],
        "eye_tilt": deg(np.arctan2((eye_out - eye_in)[..., Y], np.linalg.norm((eye_out - eye_in)[..., [0, 2]], axis=-1))),
        "eye_height": eye[..., Y] - q("philtrum")[..., Y],
        "upper_lid_fold": s("above_lid")[..., Z] - s("eyeball")[..., Z],
        "under_eye": s("under_lid")[..., Z] - s("eyeball")[..., Z],
        # Nose
        "nose_length": q("nasion")[..., Y] - q("l33")[..., Y],
        "nose_width": 2 * s("ala")[..., X],
        "nose_bridge_width": s("bridge")[..., Z] - q("rhinion")[..., Z],
        "nose_bridge": q("nasion")[..., Z] - eye_in[..., Z],
        "nose_bump": q("rhinion")[..., Z] - 0.5 * (q("nasion") + q("pronasale"))[..., Z],
        "nose_projection": q("pronasale")[..., Z] - q("philtrum")[..., Z],
        "nose_tip_up": deg(np.arctan2(q("pronasale")[..., Y] - q("l33")[..., Y], q("pronasale")[..., Z] - q("l33")[..., Z])),
        "nose_tip_width": s("tip")[..., Z] - q("pronasale")[..., Z],
        "nostril_width": 2 * half(35, 31)[..., X],
        # Cheeks
        "cheekbone_width": 2 * s("zygion")[..., X],
        "cheekbone_front": s("cheekbone_f")[..., Z] - s("hollow")[..., Z],
        "cheek_fullness": s("hollow")[..., X] + s("cheek_f")[..., Z] - 0.5 * q("philtrum")[..., Z],
        # Mouth
        "mouth_width": 2 * corner[..., X],
        "mouth_height": q("l62")[..., Y] - q("menton")[..., Y],
        "upper_lip": 0.5 * (q("l50") + q("l52"))[..., Y] - q("l62")[..., Y],
        "lower_lip": q("l66")[..., Y] - q("l57")[..., Y],
        "lip_projection": 0.5 * (q("l51") + q("l57"))[..., Z] - 0.5 * (q("philtrum") + q("labiomental"))[..., Z],
        "mouth_corners": corner[..., Y] - 0.5 * (q("l62") + q("l66"))[..., Y],
        "cupid_bow": 0.5 * (q("l50") + q("l52"))[..., Y] - q("l51")[..., Y],
        "philtrum_length": q("l33")[..., Y] - q("l51")[..., Y],
        # Jaw and chin
        "jaw_width": 2 * s("gonion")[..., X],
        "jaw_taper": 2 * s("jaw_mid")[..., X],
        "chin_width": s("chin_wide")[..., Z] - q("pogonion")[..., Z],
        "chin_length": q("labiomental")[..., Y] - q("menton")[..., Y],
        "chin_projection": face[..., Z] - q("labiomental")[..., Z] + 0.5 * (face[..., Z] - q("philtrum")[..., Z]),
        # Ears and neck
        "ear_size": s("ear_top")[..., Y] - s("ear_bottom")[..., Y],
        "ear_out": s("ear_back")[..., X] - s("zygion")[..., X],
        "neck_width": 2 * s("neck")[..., X],
    }
    return m


class Lips:
    """Finds the edges of the lips as a viewer in front of the face sees them.

    The landmarks of the inner lips lie on the red of the lips. A shut mouth measures 6 mm open between them.
    """

    def __init__(self) -> None:
        g = c.gnm()
        t = g.template * 1000
        f = g.quads[:, [0, 1, 2, 0, 2, 3]].reshape(-1, 3)
        middle = t[f].mean(1)
        mouth = t[g.group("teeth")].mean(0)
        f = f[(np.abs(middle[:, 0]) < 45) & (np.abs(middle[:, 1] - mouth[1]) < 32) & (middle[:, 2] > 95)]
        inner = g.group("teeth") | g.group("gums") | g.group("tongue")
        self.ids, f = np.unique(f, return_inverse=True)
        self.f, self.inner = f.reshape(-1, 3), inner[self.ids]

    def seen(self, v: np.ndarray, x: np.ndarray, low: float, high: float, step: float = 0.1):
        """The lower and the upper edge of the opening in the columns `x`, in mm. A shut column gives two equal numbers."""
        p, y, out = v[self.ids], np.arange(low, high, step), []
        t = p[self.f]
        teeth = self.inner[self.f].all(1)
        for column in x:
            # The plane of the column cuts each triangle in a short line.
            side = t[..., 0] - column - 1e-6
            cut = (side.min(1) < 0) & (side.max(1) > 0)
            q, d = t[cut], side[cut]
            # The corner that lies alone on its side of the plane.
            alone = np.where((d > 0).sum(1) == 1, d.argmax(1), d.argmin(1))
            n = np.arange(len(q))
            ends = []
            for k in (1, 2):
                other = (alone + k) % 3
                w = d[n, alone] / (d[n, alone] - d[n, other])
                ends.append(q[n, alone] + (q[n, other] - q[n, alone]) * w[:, None])
            m, r = ends
            w = (y - m[:, 1:2]) / np.where(np.abs(r[:, 1:2] - m[:, 1:2]) < 1e-9, 1e-9, r[:, 1:2] - m[:, 1:2])
            z = np.where((w >= 0) & (w <= 1), m[:, 2:3] + w * (r[:, 2:3] - m[:, 2:3]), -np.inf)
            first = z.argmax(0)
            d = z.max(0)
            a = teeth[cut][first] & np.isfinite(d)
            # The mouth's lining is a hole when it lies far behind the lips around it.
            hole = a | (d < np.maximum.accumulate(d) - 4) & (d < np.maximum.accumulate(d[::-1])[::-1] - 4)
            k = np.nonzero(hole)[0]
            out.append((y[k[0]], y[k[-1]] + step) if len(k) else (np.nan, np.nan))
        return np.array(out)


@lru_cache(maxsize=1)
def lips() -> Lips:
    return Lips()


if __name__ == "__main__":
    g = c.gnm()
    names, idx, wgt = places()
    p = place_matrix(g.template)
    for n, k in zip(names[68:], range(68, len(names))):
        print(n, (p[k] * 1000).round(1))
    d = np.load(c.HERO / "identity_samples.npz")
    B = place_matrix(g.identity.astype(np.float64))
    allp = p + np.tensordot(d["z"], B, 1)
    m = measures(allp)
    lab = d["label"]
    print(f"{'measure':18s} mean    std | women  men")
    for n, x in m.items():
        print(f"{n:18s} {x.mean():6.1f} {x.std():5.2f} | {x[lab[:,0]==0].mean():6.1f} {x[lab[:,0]==1].mean():6.1f}")
