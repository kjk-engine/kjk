"""Builds the face sliders: `python face_sliders.py [female male]`.

A slider changes one trait of the face. Its two ends are the most likely changes, among scanned heads, that move this
trait and keep the other traits. A mask keeps each change inside its own part of the face. The eyelids are then laid
back onto the eyeballs, and the teeth move as rigid pieces.

Writes `hero/face_sliders_<gender>.npz` with the movement of every head point for every slider end.
"""
from __future__ import annotations

import sys
from dataclasses import dataclass

import numpy as np
from scipy.sparse import coo_matrix, diags, identity
from scipy.sparse.linalg import splu

import common as c
import expressions as ex
import face_measures as ms
from base_faces import symmetric
from face_space import space


@dataclass
class Slider:
    id: str
    label: str
    group: str
    # How far each trait moves at the end of the slider, in standard deviations of real people.
    to: dict
    # The part of the face that may move: (place, full strength up to mm, no movement from mm). Empty means the whole head.
    region: tuple = ()
    free: tuple = ()  # traits that may follow
    gain: float = 1.0
    down: float = 1.0  # strength of the lower end compared to the upper end


EYE = (("eyeball_l", 24, 44),)
BROW = (("browridge_l", 26, 52), ("above_lid_l", 16, 34), ("glabella", 16, 38))
NOSE = (("pronasale", 26, 46), ("rhinion", 20, 40), ("nasion", 14, 32), ("ala_l", 14, 30))
TIP = (("pronasale", 17, 36), ("ala_l", 11, 24))
MOUTH = (("l62", 26, 50), ("l54", 15, 36))
CHIN = (("pogonion", 24, 54), ("menton", 22, 50))
JAW = (("gonion_l", 34, 74), ("jaw_mid_l", 30, 64), ("menton", 24, 60))
CHEEK = (("cheekbone_f_l", 26, 56), ("cheek_f_l", 24, 54), ("zygion_l", 24, 54), ("hollow_l", 26, 52))
EAR = (("ear_out_l", 38, 62), ("ear_top_l", 20, 40), ("ear_bottom_l", 20, 40))

SLIDERS = [
    Slider("head_size", "Head size", "Head", {}),
    Slider("head_width", "Head width", "Head", {"head_width": 2.6, "forehead_width": 2.2}, free=("cheekbone_width", "ear_out", "neck_width", "jaw_width")),
    Slider("head_height", "Crown height", "Head", {"head_height": 3.2}, (("vertex", 80, 150),), free=("forehead_slope",)),
    Slider("head_depth", "Head depth", "Head", {"head_depth": 2.8}, (("occiput", 90, 160), ("vertex", 60, 120)), free=("forehead_slope", "head_height")),
    Slider("face_length", "Face length", "Head", {"face_length": 2.6}, free=("nose_length", "philtrum_length", "chin_length", "mouth_height", "eye_height", "ear_size", "cheek_fullness")),
    Slider("face_width", "Face width", "Head", {"cheekbone_width": 2.4, "jaw_taper": 2.0, "jaw_width": 1.8}, free=("ear_out", "neck_width", "cheek_fullness", "head_width", "forehead_width")),
    Slider("face_fat", "Face fullness", "Head", {"cheek_fullness": 2.6, "jaw_taper": 2.2, "under_eye": 0.8}, free=("neck_width", "jaw_width", "chin_width", "chin_projection", "cheekbone_front")),
    Slider("face_gender", "Feminine to masculine", "Head", {}),
    Slider("forehead_slope", "Forehead slope", "Forehead and brows", {"forehead_slope": 3.0}, (("trichion", 46, 90), ("forehead", 46, 90)), free=("head_height", "head_depth")),
    Slider("forehead_width", "Temple width", "Forehead and brows", {"forehead_width": 2.6}, (("temple_l", 34, 74),), free=("head_width",)),
    Slider("brow_ridge", "Brow ridge", "Forehead and brows", {"brow_ridge": 2.8}, BROW, free=("forehead_slope", "nose_bridge", "upper_lid_fold")),
    Slider("brow_height", "Brow height", "Forehead and brows", {"brow_height": 3.0}, (("l24", 22, 44), ("l22", 16, 36), ("l26", 16, 36)), free=("upper_lid_fold",)),
    Slider("brow_tilt", "Brow tilt", "Forehead and brows", {"brow_tilt": 3.4}, (("l24", 22, 44), ("l22", 16, 36), ("l26", 16, 36))),
    Slider("brow_arch", "Brow arch", "Forehead and brows", {"brow_arch": 3.4}, (("l24", 22, 44), ("l22", 16, 36), ("l26", 16, 36)), free=("brow_height",)),
    Slider("brow_spacing", "Brow spacing", "Forehead and brows", {"brow_spacing": 4.0}, (("l22", 20, 42), ("glabella", 18, 40))),
    Slider("eye_size", "Eye size", "Eyes", {"eye_width": 3.8, "eye_open": 3.8}, EYE, free=("brow_height",)),
    Slider("eye_width", "Eye length", "Eyes", {"eye_width": 4.2}, EYE),
    Slider("eye_open", "Eye opening", "Eyes", {"eye_open": 4.4}, EYE),
    Slider("eye_spacing", "Eye spacing", "Eyes", {"eye_spacing": 2.6}, (("eyeball_l", 34, 62),), free=("brow_spacing", "nose_bridge_width")),
    Slider("eye_height", "Eye height", "Eyes", {"eye_height": 3.6}, (("eyeball_l", 34, 62),), free=("brow_height", "head_height")),
    Slider("eye_depth", "Eye depth", "Eyes", {"eye_depth": 3.4, "brow_ridge": 2.0}, (("eyeball_l", 24, 46),), free=("upper_lid_fold", "under_eye", "nose_bridge", "cheekbone_front")),
    Slider("eye_tilt", "Eye tilt", "Eyes", {"eye_tilt": 4.2}, EYE),
    Slider("lid_fold", "Upper lid fullness", "Eyes", {"upper_lid_fold": 3.2}, (("above_lid_l", 15, 30),)),
    Slider("eye_bags", "Lower lid fullness", "Eyes", {"under_eye": 3.4}, (("under_lid_l", 16, 34),), free=("eye_depth",)),
    Slider("nose_length", "Nose length", "Nose", {"nose_length": 2.6}, NOSE, free=("philtrum_length",)),
    Slider("nose_width", "Nose width", "Nose", {"nose_width": 2.8, "nostril_width": 2.8}, NOSE),
    Slider("nose_bridge_width", "Bridge width", "Nose", {"nose_bridge_width": 3.2}, NOSE),
    Slider("nose_bridge", "Bridge height", "Nose", {"nose_bridge": 2.6}, NOSE, free=("nose_bump",)),
    Slider("nose_bump", "Nose profile", "Nose", {"nose_bump": 3.6}, NOSE, free=("nose_bridge_width",)),
    Slider("nose_projection", "Nose depth", "Nose", {"nose_projection": 2.6}, NOSE, free=("nose_bridge_width",)),
    Slider("nose_tip_up", "Nose tip angle", "Nose", {"nose_tip_up": 2.8}, NOSE, free=("nose_length",)),
    Slider("nose_tip_width", "Nose tip width", "Nose", {"nose_tip_width": 3.8}, TIP),
    Slider("cheekbone_width", "Cheekbone width", "Cheeks", {"cheekbone_width": 2.6}, CHEEK, free=("ear_out",)),
    Slider("cheekbone_front", "Cheekbone strength", "Cheeks", {"cheekbone_front": 3.2}, CHEEK, free=("eye_depth", "under_eye")),
    Slider("cheek_fullness", "Cheek fullness", "Cheeks", {"cheek_fullness": 2.6}, CHEEK, free=("jaw_taper",)),
    Slider("mouth_width", "Mouth width", "Mouth", {"mouth_width": 2.8}, MOUTH),
    Slider("mouth_height", "Mouth height", "Mouth", {"mouth_height": 2.6}, (("l62", 32, 62),), free=("philtrum_length", "chin_length")),
    Slider("upper_lip", "Upper lip", "Mouth", {"upper_lip": 3.8}, MOUTH, free=("philtrum_length", "cupid_bow")),
    Slider("lower_lip", "Lower lip", "Mouth", {"lower_lip": 3.8}, MOUTH, free=("chin_length",)),
    Slider("lip_projection", "Lip depth", "Mouth", {"lip_projection": 3.6}, MOUTH),
    Slider("mouth_corners", "Mouth corners", "Mouth", {"mouth_corners": 3.8}, MOUTH),
    Slider("cupid_bow", "Cupid's bow", "Mouth", {"cupid_bow": 4.2}, (("l51", 16, 32),)),
    Slider("philtrum_length", "Upper lip length", "Mouth", {"philtrum_length": 2.8}, (("philtrum", 28, 56), ("l62", 22, 46)), free=("mouth_height",)),
    Slider("jaw_width", "Jaw width", "Jaw and chin", {"jaw_width": 2.4, "jaw_taper": 1.6}, JAW, free=("neck_width", "cheek_fullness")),
    Slider("jaw_taper", "Jawline fullness", "Jaw and chin", {"jaw_taper": 2.6}, JAW, free=("cheek_fullness",)),
    Slider("chin_width", "Chin width", "Jaw and chin", {"chin_width": 3.2}, CHIN),
    Slider("chin_length", "Chin length", "Jaw and chin", {"chin_length": 2.8}, CHIN, free=("face_length", "mouth_height")),
    Slider("chin_projection", "Chin depth", "Jaw and chin", {"chin_projection": 2.6}, CHIN),
    Slider("ear_size", "Ear size", "Ears", {"ear_size": 3.6}, EAR),
    Slider("ear_out", "Ear angle", "Ears", {"ear_out": 3.0}, EAR),
]
HEAD_SIZE = 0.08
GENDER_STEP = 1.1


class SliderBuilder:
    def __init__(self, gender: str) -> None:
        self.g = g = c.gnm()
        self.s = space()
        b = np.load(c.HERO / f"base_{gender}.npz")
        self.gender = gender
        self.z0 = b["identity"]
        self.scale, self.turn = float(b["scale"]), b["turn"]
        self.move = b["move"]
        self.v0 = g.shape(self.z0)
        self.j0 = g.joint_places(self.z0)
        names, _, _ = ms.places()
        self.places = dict(zip(names, ms.place_matrix(self.v0)))
        self.now = self.s.measure(self.z0)
        self.spread = dict(zip(self.s.names, self.s.spread))
        self.lids = LidLay(self.v0, self.j0[2:4])
        self.upper, self.lower = g.group("upper_teeth_and_gums"), g.group("lower_teeth_and_gums")
        self.tongue = g.group("tongue")
        self.even = Even(self.v0)
        self.inside = self.upper | self.lower | self.tongue | g.group("eyes")
        from neck import tube_rows

        rows = tube_rows()
        # The neck keeps its shape under face sliders, so it fits the body.
        self.neck = np.ones(len(self.v0))
        for r, row in enumerate(rows):
            self.neck[row] = c.smoothstep(4, 22, np.array(float(r)))

    def mask(self, region) -> np.ndarray:
        m = np.zeros(len(self.v0))
        for name, near, far in region:
            for n in {name, name[:-2] + "_r" if name.endswith("_l") else name}:
                d = np.linalg.norm(self.v0 - self.places[n], axis=1) * 1000
                m = np.maximum(m, 1 - c.smoothstep(near, far, d))
            if name.startswith("l") and name[1:].isdigit():
                p = self.places[name] * [-1, 1, 1]
                d = np.linalg.norm(self.v0 - p, axis=1) * 1000
                m = np.maximum(m, 1 - c.smoothstep(near, far, d))
        return m if region else np.ones(len(self.v0))

    def end(self, sl: Slider, sign: int):
        """The movement of all head points and of the two eye centres at one end of a slider."""
        g = self.g
        k = sign * (sl.down if sign < 0 else 1.0)
        if sl.id == "head_size":
            pivot = self.j0[1]
            return (self.v0 - pivot) * HEAD_SIZE * k, (self.j0[2:4] - pivot) * HEAD_SIZE * k
        if sl.id == "face_gender":
            of = [self.s.z[self.s.label[:, 0] == i].mean(0) for i in (0, 1)]
            z = self.z0 + symmetric(of[1] - of[0]) * GENDER_STEP * 2.0 * k
            m = self.mask(())
        else:
            m = self.mask(sl.region)
            want = {n: float(self.now[n]) + k * x * self.spread[n] for n, x in sl.to.items()}
            hold = [n for n in self.s.names if n not in want and n not in sl.free]
            still = (1 - m) ** 2 if sl.region else None
            z = self.s.solve(self.z0, want, hold, 0.5, still, 0.004, steps=3)
        d = np.tensordot(z - self.z0, g.identity, 1)
        d = 0.5 * (d + d[g.mirror] * [-1, 1, 1])
        d *= (m * self.neck)[:, None] * sl.gain
        return self.settle(self.even(d))

    def settle(self, d: np.ndarray):
        """Moves the eyeballs and the teeth as rigid pieces and lays the lids back onto the eyeballs."""
        d = d.copy()
        eyes = self.lids.eye_moves(d)
        d = self.lids.lay(d, eyes)
        g = self.g
        for k, s in enumerate(("left_eye", "right_eye")):
            d[g.group(s) & g.group("eyes")] = eyes[k]
        lip_u, lip_l = g.group("upper_lip"), g.group("lower_lip")
        up = d[lip_u].mean(0) * [0, 1, 1]
        low = d[lip_l].mean(0) * [0, 1, 1]
        both = 0.5 * (up + low)
        # Both rows of teeth keep their bite, so they move together.
        d[self.upper | self.lower | self.tongue] = both
        return d, eyes


class LidLay:
    """Keeps the eyelids on the eyeballs when the face changes."""

    def __init__(self, v0, eyes) -> None:
        g = c.gnm()
        self.v0, self.eyes = v0, eyes
        self.near, self.radius, self.ring = [], [], []
        socket = g.group("eye_sockets")
        skin = g.group("skin")
        for k, s in enumerate("lr"):
            ring = ex.lid_ring(s)
            d = np.sqrt(((v0[:, None] - v0[ring][None]) ** 2).sum(2)).min(1) * 1000
            side = (v0[:, 0] > 0) == (k == 0)
            w = np.where(skin & side, 1 - c.smoothstep(1.2, 7.5, d), 0.0)
            w = np.where(socket & side, 1.0, w)
            self.near.append(w)
            self.radius.append(np.linalg.norm(v0 - eyes[k], axis=1))
            self.ring.append(ring)

    def eye_moves(self, d) -> np.ndarray:
        """An eyeball follows the average movement of the skin around the eye."""
        return np.array([d[ring].mean(0) for ring in self.ring])

    def lay(self, d, eyes) -> np.ndarray:
        d = d.copy()
        for w, r0, e, m in zip(self.near, self.radius, self.eyes, eyes):
            k = np.nonzero(w > 0)[0]
            p = self.v0[k] + d[k] - (e + m)
            r = np.linalg.norm(p, axis=1)
            want = (1 - w[k]) * r + w[k] * r0[k]
            d[k] = p * (want / r)[:, None] + (e + m) - self.v0[k]
        return d


class Even:
    """Evens out a movement over the skin: a little where people can see it, and fully inside the mouth and the nostrils."""

    def __init__(self, v0, stiff=2.0) -> None:
        g = c.gnm()
        self.ids = np.nonzero(g.group("skin"))[0]
        at = np.full(len(v0), -1)
        at[self.ids] = np.arange(len(self.ids))
        q = at[g.quads]
        q = q[np.all(q >= 0, axis=1)]
        e = np.unique(np.sort(np.concatenate([q[:, [k, (k + 1) % 4]] for k in range(4)]), axis=1), axis=0)
        p = v0[self.ids]
        n = len(p)
        w = 1.0 / np.maximum(np.linalg.norm(p[e[:, 0]] - p[e[:, 1]], axis=1), 2e-4)
        a = coo_matrix((np.r_[w, w], (np.r_[e[:, 0], e[:, 1]], np.r_[e[:, 1], e[:, 0]])), (n, n)).tocsr()
        lap = identity(n) - diags(1 / np.asarray(a.sum(1)).ravel()) @ a
        seen = g.group("skin_exterior")[self.ids] & ~g.group("mouth_sock")[self.ids] & ~g.group("eye_sockets")[self.ids]
        # Points inside the nostrils count as hidden: they face away from every outside view.
        seen &= ~self._nostrils(v0, p)
        keep = np.where(seen, 1.0, 0.004)
        self.keep = diags(keep)
        self.solve = splu((self.keep + stiff * lap.T @ lap).tocsc()).solve

    @staticmethod
    def _nostrils(v0, p):
        """Skin in the nose that lies clearly above the nostril's rim and behind the nose's surface."""
        g = c.gnm()
        f = np.concatenate([g.quads[:, [0, 1, 2]], g.quads[:, [0, 2, 3]]])
        f = f[np.all((g.group("skin") & ~g.group("mouth_sock") & ~g.group("eye_sockets"))[f], axis=1)]
        n = c.smooth_normals(v0, f)[np.nonzero(g.group("skin"))[0]]
        nose = g.group("nose_region")[np.nonzero(g.group("skin"))[0]]
        tip = v0[np.nonzero(g.group("nose_region"))[0]][:, 2].max()
        return nose & (p[:, 2] < tip - 0.004) & (np.abs(p[:, 0]) < 0.018) & (n[:, 2] < -0.05)

    def __call__(self, d):
        d = d.copy()
        d[self.ids] = self.solve(self.keep @ d[self.ids])
        return d


def stretch(v0, v1, f) -> np.ndarray:
    """The largest and the smallest stretch of every triangle between two shapes."""

    def frame(v):
        a, b = v[f[:, 1]] - v[f[:, 0]], v[f[:, 2]] - v[f[:, 0]]
        n = np.cross(a, b)
        area = np.linalg.norm(n, axis=1)
        x = a / np.maximum(np.linalg.norm(a, axis=1, keepdims=True), 1e-12)
        y = np.cross(n / np.maximum(area, 1e-18)[:, None], x)
        return np.stack([np.stack([(a * x).sum(1), (b * x).sum(1)], 1), np.stack([(a * y).sum(1), (b * y).sum(1)], 1)], 1), n

    a, n0 = frame(v0)
    b, n1 = frame(v1)
    s = np.linalg.svd(b @ np.linalg.inv(a + np.eye(2) * 1e-12), compute_uv=False)
    flipped = (n0 * n1).sum(1) < 0
    return s[:, 0], s[:, 1], flipped


def build(gender: str) -> None:
    b = SliderBuilder(gender)
    g = c.gnm()
    skin = g.group("skin")
    q = g.quads[np.all(skin[g.quads], axis=1)]
    f = np.concatenate([q[:, [0, 1, 2]], q[:, [0, 2, 3]]])
    big = np.linalg.norm(np.cross(b.v0[f[:, 1]] - b.v0[f[:, 0]], b.v0[f[:, 2]] - b.v0[f[:, 0]]), axis=1) > 2e-8
    f = f[big]
    hidden = np.ones(len(b.v0), bool)
    hidden[b.even.ids] = b.even.keep.diagonal() < 0.5
    out = ~np.any(hidden[f], axis=1)
    names, moves, eyes = [], [], []
    print(f"{gender}: slider, trait at both ends in standard deviations, largest move in mm, largest and smallest stretch, flipped triangles")
    for sl in SLIDERS:
        line = []
        for sign, tag in ((-1, "neg"), (1, "pos")):
            d, e = b.end(sl, sign)
            names.append(f"face:{sl.id}:{tag}")
            moves.append(d)
            eyes.append(e)
            hi, lo, flip = stretch(b.v0, b.v0 + d, f)
            m = ms.measures(ms.place_matrix(b.v0 + d))
            got = " ".join(f"{(float(m[n]) - float(b.now[n])) / b.spread[n]:+.1f}" for n in sl.to)
            line.append(f"{got} | {np.linalg.norm(d[skin], axis=1).max()*1000:.1f} | {hi[out].max():.2f} {lo[out].min():.2f} (inside {hi.max():.2f}) | {int(flip.sum())}")
        print(f"  {sl.id:18s} {line[0]:62s} || {line[1]}", flush=True)
    turn = b.scale * b.turn.T
    np.savez(
        c.HERO / f"face_sliders_{gender}.npz", names=np.array(names), moves=(np.array(moves) @ turn).astype(np.float32),
        eyes=(np.array(eyes) @ turn).astype(np.float64),
    )


def table() -> list[dict]:
    """The sliders for the bank's list."""
    return [
        {"id": s.id, "label": s.label, "tab": "face", "group": s.group, "neg": f"face:{s.id}:neg", "pos": f"face:{s.id}:pos", "min": -1.0, "max": 1.0, "default": 0.0}
        for s in SLIDERS
    ]


if __name__ == "__main__":
    for gender in sys.argv[1:] or c.GENDERS:
        build(gender)
