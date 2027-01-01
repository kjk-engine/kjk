"""Makes the woman and the man that the character creator starts from, and places their heads on the approved bodies.

Every slider counts from these two faces, so they must look good. `FACES` says how large each part of them is. The script starts
from an average face and changes it until it has these measures.

It writes `hero/base_<gender>.npz` with the identity numbers, the placement and the placed shape. `hero/average_<gender>.npz` holds
the same for the average face. The face bones and the placement on the body come from the average faces, so they stay the same when
`FACES` changes.
"""
from __future__ import annotations

from functools import lru_cache

import numpy as np
from scipy.linalg import lu_factor, lu_solve

import common as c
from face_space import space


# The measures of the base faces, in millimetres and degrees. `face_measures.py` says how each one is taken.
FACES = {
    "female": dict(
        head_width=139.3, head_height=105.5, head_depth=189.5, face_length=108.4, forehead_width=133.8, forehead_slope=9.0,
        brow_height=22.4, brow_tilt=-1.0, brow_arch=8.3, brow_ridge=10.3, brow_spacing=18.7, eye_width=27.1, eye_open=8.6,
        eye_spacing=61.2, eye_depth=2.8, eye_tilt=3.5, eye_height=49.7, upper_lid_fold=7.9, under_eye=5.4, nose_length=48.7,
        nose_width=26.2, nose_bridge_width=-7.7, nose_bridge=13.0, nose_bump=-0.1, nose_projection=12.7, nose_tip_up=51.3,
        nose_tip_width=-3.6, nostril_width=27.0, cheekbone_width=135.6, cheekbone_front=26.0, cheek_fullness=100.6, mouth_width=49.6,
        mouth_height=41.6, upper_lip=6.4, lower_lip=7.9, lip_projection=4.3, mouth_corners=0.4, cupid_bow=0.8, philtrum_length=12.5,
        jaw_width=101.2, jaw_taper=89.4, chin_width=-14.1, chin_length=22.4, chin_projection=-0.5, ear_size=52.6, ear_out=14.2,
        neck_width=102.8,
    ),
    "male": dict(
        head_width=146.1, head_height=110.5, head_depth=202.4, face_length=114.4, forehead_width=138.9, forehead_slope=8.3,
        brow_height=18.5, brow_tilt=-1.5, brow_arch=7.5, brow_ridge=14.9, brow_spacing=18.6, eye_width=27.2, eye_open=7.8,
        eye_spacing=62.2, eye_depth=1.8, eye_tilt=1.6, eye_height=53.5, upper_lid_fold=10.9, under_eye=5.4, nose_length=49.2,
        nose_width=30.4, nose_bridge_width=-8.5, nose_bridge=16.5, nose_bump=0.1, nose_projection=14.9, nose_tip_up=44.1,
        nose_tip_width=-4.8, nostril_width=31.5, cheekbone_width=143.0, cheekbone_front=27.3, cheek_fullness=105.1, mouth_width=52.9,
        mouth_height=46.4, upper_lip=5.2, lower_lip=7.0, lip_projection=3.4, mouth_corners=-0.2, cupid_bow=0.8, philtrum_length=14.4,
        jaw_width=120.9, jaw_taper=105.1, chin_width=-15.1, chin_length=25.9, chin_projection=1.8, ear_size=59.9, ear_out=13.0,
        neck_width=124.9,
    ),
}
# How the average faces differ from the mean of their gender, in millimetres and degrees.
WANTED = {
    "female": dict(
        eye_open=2.2, eye_width=1.6, eye_tilt=1.2, upper_lip=1.3, lower_lip=1.7, lip_projection=0.7, cupid_bow=0.5, mouth_corners=0.6,
        nose_width=-1.6, nostril_width=-1.8, nose_length=0.0, philtrum_length=-1.0, jaw_taper=-3.5, jaw_width=-4.0, cheek_fullness=-1.5,
        brow_ridge=-1.0, brow_height=0.8, cheekbone_front=1.5, neck_width=-4.0,
    ),
    "male": dict(
        eye_open=1.7, eye_width=1.3, brow_ridge=1.0, brow_height=-0.8, jaw_width=3.0, cheek_fullness=-3.0, chin_projection=2.0, lower_lip=1.0,
        upper_lip=0.6, mouth_corners=0.5, cheekbone_front=1.5, nostril_width=-1.5, nose_width=-1.5, nose_bridge=-0.5, nose_projection=0.0,
        ear_out=-3.0, eye_height=0.0,
    ),
}
# How far to move from the average of all people toward what is typical for the gender.
TYPICAL = {"female": 1.0, "male": 0.5}


def symmetric(z: np.ndarray) -> np.ndarray:
    """The nearest identity whose left and right side are equal."""
    g = c.gnm()
    v = np.tensordot(z, g.identity, 1)
    v = 0.5 * (v + v[g.mirror] * [-1, 1, 1])
    b, solver = _solver()
    return lu_solve(solver, b @ v.ravel())


@lru_cache(maxsize=1)
def _solver():
    b = c.gnm().identity.reshape(len(c.gnm().identity), -1).astype(np.float64)
    return b, lu_factor(b @ b.T + 1e-9 * np.eye(len(b)))


def average_identity(gender: str) -> np.ndarray:
    s = space()
    k = 0 if gender == "female" else 1
    of = [s.z[s.label[:, 0] == i].mean(0) for i in (0, 1)]
    # Bastila, Carth and most KOTOR heads lean toward this group, so it counts half.
    group = s.z[(s.label[:, 0] == k) & (s.label[:, 1] == 2)].mean(0)
    z = symmetric(0.5 * of[k] + 0.5 * group + TYPICAL[gender] * (of[k] - of[1 - k]))
    now = s.measure(z)
    want = {n: float(now[n]) + x for n, x in WANTED[gender].items()}
    return symmetric(s.solve(z, want, hold=[n for n in s.names if n not in want], hold_weight=0.2))


def base_identity(gender: str, average: np.ndarray) -> np.ndarray:
    return symmetric(space().solve(average, FACES[gender], hold_weight=0.25))


def place(gender: str, v: np.ndarray, rounds: int = 60):
    """Fits the head to the body's old head with one scale, turn and move."""
    b = c.body(gender)
    g = c.gnm()
    ring_y = b["v"][b["loop"]][:, 1].max()
    old = c.Surface(b["v"], b["f"][b["head_faces"]])
    skin = g.group("skin_exterior")
    top = v[skin][:, 1].max()
    use = np.nonzero(skin & (v[:, 1] > top - 0.215) & ~g.group("ears") & ~g.group("eye_sockets"))[0]
    k, r = 1.0, np.eye(3)
    old_top = b["v"][:, 1].max()
    t = np.array([0.0, old_top - top, b["bones"]["head_g"][2] - g.joints[1, 2]])
    for i in range(rounds):
        p = k * v[use] @ r.T + t
        q, _, _ = old.closest(p)
        d = np.linalg.norm(q - p, axis=1)
        w = 1.0 / (1.0 + (d / max(np.median(d) * 1.5, 1e-3)) ** 2)
        k, r, t = c.similarity(v[use], q, w)
        # No sideways move or turn: both shapes are symmetric.
        a = np.arctan2(r[2, 1], r[1, 1])
        r = np.array([[1, 0, 0], [0, np.cos(a), -np.sin(a)], [0, np.sin(a), np.cos(a)]])
        ms, mq = (w / w.sum()) @ v[use], (w / w.sum()) @ q
        t = mq - k * r @ ms
        t[0] = 0.0
    return k, r, t, float(np.median(d)), ring_y


# The old male head was 13% smaller than an average man's. Heads grow around the point where the neck starts.
SMALLEST_SCALE = {"female": 0.97, "male": 0.955}


def main() -> None:
    c.HERO.mkdir(parents=True, exist_ok=True)
    g = c.gnm()
    for gender in c.GENDERS:
        average = average_identity(gender)
        v = g.shape(average)
        k, r, t, err, ring_y = place(gender, v)
        small = SMALLEST_SCALE[gender]
        if k < small:
            pivot = c.body(gender)["bones"]["head_g"] * [0, 1, 1]
            t = pivot - (small / k) * (pivot - t)
            k = small
        b = c.body(gender)
        for name, z in (("average", average), ("base", base_identity(gender, average))):
            w, j = k * g.shape(z) @ r.T + t, k * g.joint_places(z) @ r.T + t
            np.savez(c.HERO / f"{name}_{gender}.npz", identity=z, scale=k, turn=r, move=t, placed=w, joints=j)
        print(
            f"{gender}: scale {k:.4f}, tilt {np.degrees(np.arctan2(r[2, 1], r[1, 1])):.1f} deg, move {t.round(4)}, "
            f"median gap {err*1000:.1f} mm, new top {w[:,1].max():.3f}, old top {b['v'][:,1].max():.3f}, ring {ring_y:.3f}, "
            f"eyes {j[2].round(4)}, head bone {b['bones']['head_g'].round(4)}"
        )


if __name__ == "__main__":
    main()
