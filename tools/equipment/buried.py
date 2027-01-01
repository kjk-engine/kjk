"""Lists the parts of a garment that come through a part which lies on them, such as a shirt that comes through the tunic above it.

    python buried.py b_f            looks at every frame of the 20 clips
    python buried.py b_f 4          looks at every fourth frame, which is four times as fast
    python buried.py b_f h_m i_m    one garment after another

It needs no graphics card and 1 GB of memory, so it runs without the queue. Set `CUDA_VISIBLE_DEVICES=-1` for it. With every fourth frame it takes
about 15 seconds for a garment.

This is a report and not a test. It has no limit, and `rebuild.py` does not run it. Look at each pair that it lists in a picture, for example with
`clay.py b_f out.jpg 0 1.2 0 0.8 0,0 --frame "ja:BOTH_A7_KICK_S 0.5500"`, and decide whether it looks wrong.

`check.py` also looks for inner layers that come through outer ones. But there, an inner layer is a triangle that no camera sees on the base body.
A large triangle that reaches out from below another part does not belong to them, so a fault at such a place stays unseen. This program
does not ask what is hidden. It takes a point for every `STEP` x `STEP` on the outer side of each part. For each other part near the point, it
looks for the nearest place on the outer side of that part. Both sides have to face the same way and lie at most `NEAR` apart.

On the base body it finds out which of the two parts is the upper one. That is the part whose points mostly lie above the other one. A point is a
fault when the lower part lies more than `DEEP` above the upper one there. Points that a third part covers do not count. Loose cloth does not count
either, because the game moves it with its own simulation.

Parts that only lie side by side cut into each other in every step, and nobody sees it. So these pairs do not count:
- two parts of which neither is clearly the upper one. At least `ORDER` of the points must agree,
- two parts of one kind, whose names differ only in a number, in `_l` and `_r` or in `_edge`, such as `yoke_1_l` and `yoke_2_l`,
- the sole and the heel of a boot with everything that they touch.

The program lists a pair when the area of its faults is larger than `REST` on the base body in its resting pose, or larger than `MOVE` in any frame.
It uses detail level 0 only. The coarse triangles of the other levels cut into each other nearly everywhere, by less than a millimetre.
The numbers also go to `buried.json` beside the other files of the garment.
"""
from __future__ import annotations

import json
import re
import sys

import numpy as np
from scipy.spatial import cKDTree

import check
import clips
from common import BUILD, core, say
from render_cpu import above, nb

NEAR = 0.012             # Two sides belong together up to this distance, in metres.
DEEP = 0.0003            # The lower part has to lie this far above the upper one, in metres.
STEP = 0.006             # The distance between two points, in metres.
MOST = 40                # The most points on one triangle.
MANY = 24                # So many near triangles of the other part take part in the search, besides the nearest one of the base body.
ORDER = 0.8              # So much of the shared area has to agree on which of two parts is the upper one.
REST, MOVE = 1.5, 20.0   # From how many square centimetres on a pair is listed: on the base body, and in any frame.


@nb.njit(nogil=True, cache=False, parallel=True)
def heights(x, f, own, w, rows_s, rows_c, near, height):
    """For each row how high its sample lies above the nearest of its candidate triangles. It is negative below them and `nan` far from them."""
    for r in nb.prange(len(rows_s)):
        s = rows_s[r]
        t = own[s]
        q = np.zeros(3); a = np.zeros(3); e1 = np.zeros(3); e2 = np.zeros(3); n = np.zeros(3); g = np.zeros(3); m = np.zeros(3)
        for k in range(3):
            q[k] = w[s, 0] * x[f[t, 0], k] + w[s, 1] * x[f[t, 1], k] + w[s, 2] * x[f[t, 2], k]
            e1[k] = x[f[t, 1], k] - x[f[t, 0], k]
            e2[k] = x[f[t, 2], k] - x[f[t, 0], k]
        m[0], m[1], m[2] = e1[1] * e2[2] - e1[2] * e2[1], e1[2] * e2[0] - e1[0] * e2[2], e1[0] * e2[1] - e1[1] * e2[0]
        ml = np.sqrt(m[0] ** 2 + m[1] ** 2 + m[2] ** 2) + 1e-15
        best, up, same = 1e9, 0.0, 0.0
        for c in rows_c[r]:
            if c < 0:
                break
            for k in range(3):
                a[k] = x[f[c, 0], k]
                e1[k] = x[f[c, 1], k] - a[k]
                e2[k] = x[f[c, 2], k] - a[k]
                g[k] = q[k] - a[k]
            # the nearest point of a triangle (Ericson, Real-Time Collision Detection)
            d1 = e1[0] * g[0] + e1[1] * g[1] + e1[2] * g[2]
            d2 = e2[0] * g[0] + e2[1] * g[1] + e2[2] * g[2]
            aa = e1[0] * e1[0] + e1[1] * e1[1] + e1[2] * e1[2]
            bb = e2[0] * e2[0] + e2[1] * e2[1] + e2[2] * e2[2]
            ab = e1[0] * e2[0] + e1[1] * e2[1] + e1[2] * e2[2]
            d3, d4, d5, d6 = d1 - aa, d2 - ab, d1 - ab, d2 - bb
            vc, vb, va = d1 * d4 - d3 * d2, d5 * d2 - d1 * d6, d3 * d6 - d5 * d4
            if d1 <= 0 and d2 <= 0:
                u, v = 0.0, 0.0
            elif d3 >= 0 and d4 <= d3:
                u, v = 1.0, 0.0
            elif d6 >= 0 and d5 <= d6:
                u, v = 0.0, 1.0
            elif vc <= 0 and d1 >= 0 and d3 <= 0:
                u, v = d1 / (d1 - d3 + 1e-18), 0.0
            elif vb <= 0 and d2 >= 0 and d6 <= 0:
                u, v = 0.0, d2 / (d2 - d6 + 1e-18)
            elif va <= 0 and d4 - d3 >= 0 and d5 - d6 >= 0:
                v = (d4 - d3) / (d4 - d3 + d5 - d6 + 1e-18)
                u = 1 - v
            else:
                z = 1 / (va + vb + vc + 1e-24)
                u, v = vb * z, vc * z
            dd = 0.0
            for k in range(3):
                dd += (g[k] - u * e1[k] - v * e2[k]) ** 2
            if dd < best:
                n[0], n[1], n[2] = e1[1] * e2[2] - e1[2] * e2[1], e1[2] * e2[0] - e1[0] * e2[2], e1[0] * e2[1] - e1[1] * e2[0]
                nl = np.sqrt(n[0] ** 2 + n[1] ** 2 + n[2] ** 2) + 1e-15
                best, up, same = dd, 0.0, 0.0
                for k in range(3):
                    up += (g[k] - u * e1[k] - v * e2[k]) * n[k] / nl
                    same += n[k] * m[k] / nl / ml
        height[r] = up if best < near * near and same > 0.3 else np.nan


def points(c: check.Check) -> tuple:
    """The points on the outer sides, and each pair of a point and another part that lie near each other on the base body."""
    v, f = c.v, np.asarray(c.f, np.int64)
    part = c.b.point[f[:, 0]] + 1                      # the tight suit is part 0
    p = v[f]
    cross = np.cross(p[:, 1] - p[:, 0], p[:, 2] - p[:, 0])
    area, way = np.linalg.norm(cross, axis=1) / 2, core.unit(cross)
    skin = core.normals(c.body, c.skin_f)[cKDTree(c.body).query(p.mean(1))[1]]
    outer = ((way * skin).sum(1) > 0.2) & (check.moving(c.name, 0)[f].max(1) <= 0.1)
    count = int(part.max()) + 1
    many = np.clip(np.ceil(area / STEP**2), 1, MOST).astype(int) * (outer & (area > 1e-9))
    own = np.repeat(np.arange(len(f)), many)
    w = np.random.default_rng(1).dirichlet((1, 1, 1), len(own))
    size = (area / np.maximum(many, 1))[own]
    q = np.einsum("nk,nkd->nd", w, p[own])
    over = above(p, way, part, outer, count, check.ROOM)
    ss, bs, cs = [], [], []
    for b in range(count):
        tri = np.nonzero(outer & (part == b))[0]
        if not len(tri):
            continue
        if len(tri) == 1:                              # the search for the nearest place needs two triangles
            tri = np.repeat(tri, 2)
        lo, hi = p[tri].min((0, 1)) - NEAR, p[tri].max((0, 1)) + NEAR
        i = np.nonzero((part[own] != b) & ((q > lo) & (q < hi)).all(1))[0]
        if not len(i):
            continue
        used, new = np.unique(f[tri], return_inverse=True)
        at, near, _, _ = core.B.Surface(v[used], new.reshape(-1, 3), 8).closest(q[i])
        third = over[own[i]].copy()
        third[:, b] = False
        third[np.arange(len(i)), part[own[i]]] = False
        ok = (np.linalg.norm(q[i] - at, axis=1) < NEAR) & ~third.any(1)
        i, near = i[ok], near[ok]
        if not len(i):
            continue
        k = min(MANY, len(tri))
        cand = np.full((len(i), MANY + 1), -1)
        cand[:, 0], cand[:, 1 : 1 + k] = tri[near], tri[cKDTree(p[tri].mean(1)).query(q[i], k=k)[1].reshape(len(i), -1)]
        ss.append(i)
        bs.append(np.full(len(i), b))
        cs.append(cand)
    return f, own, w, size, part, np.concatenate(ss), np.concatenate(bs), np.concatenate(cs)


def beside(a: str, b: str) -> bool:
    """Whether two parts only lie side by side, as far as their names tell it."""
    kind = [re.sub(r"(_\d+|_[lr]|_edge)+$", "", x) for x in (a, b)]
    return kind[0] == kind[1] or bool({"sole", "heel"} & set(kind))


def report(name: str, every: int = 1) -> list[dict]:
    """The pairs of a garment that are worth a look, the worst one first."""
    c = check.Check(name, 0)
    with np.load(BUILD / name / "light.npz") as z:
        names = ["suit"] + [str(x) for x in z["names"]]
    f, own, w, size, part, s, b, cand = points(c)
    a, n, height = part[own[s]], len(names), np.zeros(len(s))          # `a` is the part of the point, and `b` is the other part
    whole = np.bincount(part[own], size, n)
    look = lambda x: heights(np.ascontiguousarray(x, float), f, own, w, s, cand, NEAR, height)  # noqa: E731
    look(c.v)
    pair, size = a * n + b, size[s]
    up, down = (np.bincount(pair[on], size[on], n * n) for on in (height > 0, height <= 0))
    clear = (up > ORDER * (up + down)) & ~np.array([beside(x, y) for x in names for y in names])          # `a` is the upper part
    s, b, cand, pair, size, height = (x[clear[pair]] for x in (s, b, cand, pair, size, height))
    area = lambda: np.bincount(pair[height < -DEEP], size[height < -DEEP], n * n) * 1e4  # noqa: E731
    rest, frames = area(), [f"{x} {y.split('@')[1]}" for x, y in clips.frames(c.b.side)][::every]
    rows = np.zeros((len(frames), n * n), np.float32)
    at = {x: i for i, x in enumerate(frames)}
    for frame, x, _ in c.posed(only=frames if every > 1 else None):
        look(x)
        rows[at[frame]] = area()
    most = rows.max(0)
    found = [{"lower": names[i % n], "upper": names[i // n], "rest": round(float(rest[i]), 1),
              "often": round(float(np.percentile(rows[:, i], 90)), 1), "most": round(float(most[i]), 1), "frame": frames[int(rows[:, i].argmax())], "of": round(1e4 * float(whole[i // n]))} for i in np.argsort(-most) if rest[i] > REST or most[i] > MOVE]
    say(f"{name}: {len(found)} pairs are worth a look, from {len(frames)} frames")
    for x in found:
        say(f"  {x['lower'] + ' through ' + x['upper']:<44} {x['rest']:5.1f} cm2 on the base body, {x['often']:5.1f} in one frame of ten, "
            f"{x['most']:5.1f} of {x['of']} at most in {x['frame']}")
    (BUILD / name / "buried.json").write_text(json.dumps(found, indent=1) + "\n", encoding="utf-8", newline="\n")
    return found


if __name__ == "__main__":
    words = sys.argv[1:]
    if not words:
        raise SystemExit(__doc__)
    step = next((int(x) for x in words if x.isdigit()), 1)
    for word in words:
        if not word.isdigit():
            report(word, step)
