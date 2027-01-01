"""The canvas on which the materials of an outfit are painted.

    c = Canvas("h_m", level=0, size=2048)

Every dot of the texture knows its place on the body, the direction of the fine surface there, the part it belongs to and
its place on the chart of that part. Noise is read from the place on the body and not from the picture. It therefore
crosses the edges of the texture pieces without a seam, it never repeats, and all detail levels get the same marks.

All lengths are in metres and all colours are linear. The pictures have their first row at the top, as in the game.
"""
from __future__ import annotations

import numpy as np
import torch

import build
import charts
import fine
import onto_body
import outlines
import parts as pt
import solids
from common import BUILD, core, say

DEV = "cuda" if torch.cuda.is_available() else "cpu"
KEEP = 1.2e9              # how many bytes of noise a canvas keeps for the next look


def T(a, kind=torch.float32) -> torch.Tensor:
    return torch.as_tensor(np.asarray(a), dtype=kind, device=DEV)


def ramp(x, a: float, b: float):
    """0 below a, 1 above b, and a soft step between them. `a` may be larger than `b`."""
    t = ((x - a) / (b - a)).clamp(0, 1)
    return t * t * (3 - 2 * t)


def unit(v):
    return v / v.norm(dim=-1, keepdim=True).clamp_min(1e-12)


_VOLUME = {}


def _volume(seed: int):
    k = seed % 5
    if k not in _VOLUME:
        _VOLUME[k] = T(np.random.default_rng(900 + k).random((64, 64, 64), np.float32))
    return _VOLUME[k]


def raw_noise(q, seed: int, turn: bool = True):
    """Soft noise from 0 to 1 with grains of the size 1. Without `turn` it stays sharp along its first direction."""
    rng = np.random.default_rng(seed)
    if turn:
        q = q @ T(np.linalg.qr(rng.normal(size=(3, 3)))[0])
    vol, out = _volume(seed), torch.empty(len(q), device=DEV)
    shift = T(rng.uniform(0, 64, 3))
    for i in range(0, len(q), 1 << 20):
        p = q[i : i + (1 << 20)] + shift
        f = torch.floor(p)
        t = p - f
        t = t * t * (3 - 2 * t)
        a = f.long() & 63
        b = (a + 1) & 63
        at = lambda x, y, z: vol[x[:, 0], y[:, 1], z[:, 2]]  # noqa: E731
        c00, c10 = torch.lerp(at(a, a, a), at(b, a, a), t[:, 0]), torch.lerp(at(a, b, a), at(b, b, a), t[:, 0])
        c01, c11 = torch.lerp(at(a, a, b), at(b, a, b), t[:, 0]), torch.lerp(at(a, b, b), at(b, b, b), t[:, 0])
        out[i : i + (1 << 20)] = torch.lerp(torch.lerp(c00, c10, t[:, 1]), torch.lerp(c01, c11, t[:, 1]), t[:, 2])
    return out


def noise(p, size: float, seed: int, octaves: int = 3, gain: float = 1.6):
    """Noise from 0 to 1 with grains of `size` metres."""
    out, total, w = 0.0, 0.0, 1.0
    for o in range(octaves):
        out = out + w * raw_noise(p / size * 2**o, seed * 17 + o)
        total += w
        w *= 0.55
    return ((out / total - 0.5) * gain + 0.5).clamp(0, 1)


def raster(uv, f, size: int):
    """For each dot of the texture the triangle that covers it (-1 for none), and the shares of its corners."""
    from render import renderer

    # A camera that looks at the flat texture. Row 0 of the answer is the top of the picture, where v is 1.
    m = np.eye(4)
    m[0, 0], m[1, 1], m[2, 2] = 2, 2, 0.1
    m[0, 3], m[1, 3] = -1, -1
    ids = renderer().numbers([(np.c_[uv, 0 * uv[:, 0]], f)], [m], size)[0][0][::-1].copy()
    y, x = np.nonzero(ids >= 0)
    t = T(ids[y, x], torch.long)
    p = torch.stack([T((x + 0.5) / size), T(1 - (y + 0.5) / size)], 1)
    a, b, c = (T(uv[f[:, k]])[t] for k in range(3))
    d1, d2, q = b - a, c - a, p - a
    det = d1[:, 0] * d2[:, 1] - d1[:, 1] * d2[:, 0]
    det = torch.where(det.abs() < 1e-14, torch.full_like(det, 1e-14), det)
    s = (q[:, 0] * d2[:, 1] - q[:, 1] * d2[:, 0]) / det
    r = (d1[:, 0] * q[:, 1] - d1[:, 1] * q[:, 0]) / det
    return ids >= 0, t, torch.stack([1 - s - r, s, r], 1).clamp(0, 1)


def curvature(v, f, n):
    """How sharply the surface bends at each point, in 1/m. Edges that stick out are positive."""
    e = np.concatenate([f[:, [0, 1]], f[:, [1, 2]], f[:, [2, 0]]])
    d = v[e[:, 1]] - v[e[:, 0]]
    k = ((n[e[:, 1]] - n[e[:, 0]]) * d).sum(1) / np.maximum((d * d).sum(1), 1e-9)
    many = np.bincount(e.ravel(), minlength=len(v))
    out = (np.bincount(e[:, 0], k, len(v)) + np.bincount(e[:, 1], k, len(v))) / np.maximum(many, 1)
    for _ in range(2):
        s = np.bincount(e[:, 0], out[e[:, 1]], len(v)) + np.bincount(e[:, 1], out[e[:, 0]], len(v))
        out = 0.5 * out + 0.5 * s / np.maximum(many, 1)
    return out


def directions(count: int):
    i = np.arange(count) + 0.5
    z, a = 1 - 2 * i / count, np.pi * (1 + 5**0.5) * i
    r = np.sqrt(1 - z * z)
    return np.stack([r * np.cos(a), r * np.sin(a), z], 1)


def openness(pos, nor, others, count: int = 128, cell: float = 0.0028, bias: float = 0.0035, reach: float = 0.03):
    """How much light from all sides reaches each point, from 0 to 1. Gives two answers.

    `others` are points that lie densely on everything that can take light. In the second answer only things nearer than
    `reach` metres take light."""
    p = pos + nor * 0.0015
    wide, near, total = (torch.zeros(len(pos), device=DEV) for _ in range(3))
    for d in directions(count):
        d = T(d)
        w = (nor @ d).clamp_min(0)
        x = unit(torch.linalg.cross(d, T([0.0, 0, 1.0]) if abs(float(d[2])) < 0.9 else T([1.0, 0, 0])))
        y = torch.linalg.cross(d, x)
        u, v, h = others @ x, others @ y, others @ d
        u0, v0 = u.min() - cell, v.min() - cell
        wide_ = int((u.max() - u0) / cell) + 3
        high = int((v.max() - v0) / cell) + 3
        grid = torch.full((wide_ * high,), -1e9, device=DEV)
        grid.scatter_reduce_(0, ((u - u0) / cell).long() * high + ((v - v0) / cell).long(), h, "amax")
        a = ((p @ x - u0) / cell).long().clamp(0, wide_ - 1) * high + ((p @ y - v0) / cell).long().clamp(0, high - 1)
        over = grid[a] - p @ d
        lit = (over < bias + 0.004 * (1 - w)).float()
        wide += w * lit
        near += w * (lit + (1 - lit) * (over / reach).clamp(0, 1) ** 2)
        total += w
    return wide / total.clamp_min(1e-6), near / total.clamp_min(1e-6)


def loose_points(name: str, count: int) -> np.ndarray:
    """How far each point of the light meshes follows the moving cloth, from 0 to 1. `guides.py` and its relatives have worked it out."""
    out = np.zeros(count)
    for path in sorted((BUILD / name).glob("cloth*.npz")):
        with np.load(path) as z:
            if "share" in z.files and len(z["share"]) == count:
                out = np.maximum(out, z["share"])
    return out


class Dots:
    """The dots of the texture of one detail level: where each of them lies on the light mesh, and the axes of the normal map there."""

    def __init__(self, name: str, level: int, size: int) -> None:
        self.name, self.size = name, size
        with np.load(BUILD / name / "light.npz") as z:
            l = {k: z[k] for k in ("names", "material", "v", "n", "point_part", f"k{level}", f"f{level}", f"uv{level}")}
        at, f, uv = l[f"k{level}"], l[f"f{level}"], l[f"uv{level}"].astype(float)
        self.names, self.material = [str(x) for x in l["names"]], [str(x) for x in l["material"]]
        self.seen, self.tri, share = raster(uv, f, size)
        self.n = len(self.tri)
        ft = T(f, torch.long)[self.tri]
        get = lambda a: (T(a)[ft] * share[..., None]).sum(1)  # noqa: E731
        v = l["v"][at].astype(float)
        self.pos, self.nor = get(v), unit(get(l["n"][at]))
        self.part = T(l["point_part"][at], torch.long)[ft[:, 0]]
        self.loose = get(loose_points(name, len(l["v"]))[at][:, None])[:, 0]
        # The axes in which the game reads the normal map.
        p, q = T(v)[ft], T(uv)[ft]
        d1, d2, e1, e2 = p[:, 1] - p[:, 0], p[:, 2] - p[:, 0], q[:, 1] - q[:, 0], q[:, 2] - q[:, 0]
        det = (e1[:, 0] * e2[:, 1] - e1[:, 1] * e2[:, 0])[:, None]
        det = torch.where(det.abs() < 1e-12, torch.full_like(det, 1e-12), det)
        self.pu, self.pv = (d1 * e2[:, 1:] - d2 * e1[:, 1:]) / det, (d2 * e1[:, :1] - d1 * e2[:, :1]) / det
        self.index = torch.full((size, size), -1, dtype=torch.long, device=DEV)
        self.index[T(self.seen, torch.bool)] = torch.arange(self.n, device=DEV)

    def image(self, v: torch.Tensor, fill: float = 0.0) -> torch.Tensor:
        out = torch.full((self.size, self.size, *v.shape[1:]), fill, device=DEV)
        out[self.index >= 0] = v.float()
        return out

    def turned(self, want: torch.Tensor) -> torch.Tensor:
        """Directions in space as a normal map for the game's axes, with green pointing up the picture."""
        n = self.nor
        a, b = torch.linalg.cross(self.pv, n), torch.linalg.cross(n, self.pu)
        sign = torch.sign((a * self.pu).sum(1, keepdim=True))
        a, b = a * sign, b * sign
        k = torch.maximum(a.norm(dim=1), b.norm(dim=1)).clamp_min(1e-12)[:, None]
        a, b = a / k, b / k
        aa, ab, bb = (a * a).sum(1), (a * b).sum(1), (b * b).sum(1)
        fa, fb, z = (want * a).sum(1), (want * b).sum(1), (want * n).sum(1)
        det = (aa * bb - ab * ab).clamp_min(1e-6)
        return unit(torch.stack([(fa * bb - fb * ab) / det, (fb * aa - fa * ab) / det, z.clamp_min(0.12)], 1))


AWAY = 0.05              # A plate that lies flush in another one counts as this far from any edge, in metres (`Canvas.flush`).
LIMBS = "top", "trunk", "shoulder", "upperarm", "forearm", "hand", "thigh", "shin", "boot", "foot"          # from the trunk outwards


def drawn_flat(p) -> bool:
    """Whether the details of a part are drawn in its own plane and not on a chart (`solids.plane`)."""
    return p.kind == "solid" and p.p["shape"] == "slab" and "at" in p.p


def stripe(d: dict, charts: dict, sign: int, surface, src, suit) -> tuple:
    """A stripe sewn along a limb, such as on trousers. Its lines on several charts are joined into one curve in space, so it keeps its
    width and has no break where one chart ends and the next one begins.

    It returns the dots near the stripe, how far they lie inside it, and their places across and along it, in metres."""
    from scipy.interpolate import PchipInterpolator

    knots = []
    for q in sorted([d, *d.get("also", [])], key=lambda q: LIMBS.index(q["on"])):
        ch = charts[q["on"], 1 if q["on"] in ("trunk", "top") else sign]
        on = np.nonzero(ch.on & (surface[:, 0] * sign > -0.02))[0]
        turn = 0 if q["on"] in pt.FLAT else 360
        for u, t in q["line"]:
            far = ch.metres((ch.u[on] - u + 180) % 360 - 180 if turn else np.abs(ch.u[on]) - u, ch.t[on] - t)
            far = (far**2).sum(1)
            if far.min() > 0.03**2:
                # The chart does not reach this place. The next chart goes on with the line.
                print(f"  the stripe {d['name']} leaves out the place {u}, {t} on {q['on']}, because the chart ends {1000 * far.min() ** 0.5:.0f} mm before it")
                continue
            knots.append(surface[on[np.argsort(far)[:5]]].mean(0))
    knots = np.array(knots)
    way = np.r_[0, np.cumsum(np.linalg.norm(np.diff(knots, axis=0), axis=1))]
    at = np.arange(0, way[-1], 0.002)
    line = PchipInterpolator(way, knots)(at)
    # The curve lies a little inside the surface between its knots. So it is laid on the surface, and then its small bends are taken out.
    tree = core.B.cKDTree(surface)
    wide = np.exp(-0.5 * (np.arange(-20, 21) / 7.0) ** 2)
    for _ in range(3):
        line = surface[tree.query(line, k=6)[1]].mean(1)
        long = np.pad(line, ((20, 20), (0, 0)), "reflect", reflect_type="odd")
        line = np.stack([np.convolve(long[:, k], wide / wide.sum(), "valid") for k in range(3)], 1)
    away, k = core.B.cKDTree(line).query(src[suit], distance_upper_bound=d["width"] / 2000 + 0.03, workers=-1)
    i = np.nonzero(np.isfinite(away))[0]
    k = k[i]
    step = np.gradient(line, axis=0)
    step /= np.linalg.norm(step, axis=1, keepdims=True)
    gap = src[suit[i]] - line[k]
    along = (gap * step[k]).sum(1)
    across = np.sqrt(np.maximum((gap**2).sum(1) - along**2, 0))
    beyond = np.where((k == 0) & (along < 0) | (k == len(line) - 1) & (along > 0), np.abs(along), 0)
    return suit[i], d["width"] / 2000 - np.hypot(across, beyond), np.stack([across, at[k] + along], 1)


class Canvas(Dots):
    def __init__(self, name: str, level: int = 0, size: int = 2048) -> None:
        super().__init__(name, level, size)
        self.o = pt.load(name, more=True)
        self.side = self.o["side"]
        with np.load(BUILD / name / "parts.npz") as z:
            m = {k: z[k] for k in ("v", "f", "part", "point_part", "deep", "source", "face")}
        # What the fine mesh tells about each dot: the nearest points of the same part that look the same way.
        n = core.normals(m["v"], m["f"])
        used = np.unique(m["f"])
        key = lambda x, y, k: np.c_[x, 0.006 * y, 0.5 * k]  # noqa: E731
        tree = core.B.cKDTree(key(m["v"][used], n[used], m["point_part"][used]))
        far, near = tree.query(key(self.pos.cpu().numpy(), self.nor.cpu().numpy(), self.part.cpu().numpy()), k=5, workers=-1)
        near, w = T(used, torch.long)[T(near, torch.long)], 1 / (T(far) + 3e-4) ** 2
        w = (w / w.sum(1, keepdim=True))[..., None]
        read = lambda a: (T(a)[near] * w).sum(1)  # noqa: E731
        self.fine = unit(read(n))
        # Between the fine points the place moves on with the dot. Without this step, drawn lines would be jagged.
        away = self.pos[:, None] - T(m["v"])[near]
        turn = T(n)[near]
        away = away - (away * turn).sum(2, keepdim=True) * turn
        self.source = ((T(m["source"])[near] + away) * w).sum(1)
        self.deep, self.bend = read(m["deep"][:, None])[:, 0], read(curvature(m["v"], m["f"], n)[:, None])[:, 0]
        self.calm(self.o.get("cut", {}).get("calm", 0) / 1000)
        self.inward = self.deep           # how far a dot lies from the edge of its part, in metres; 1 on the suit
        under = np.zeros(len(m["v"]))
        under[m["f"][m["face"] == 2].ravel()] = 1.0
        self.face_top = read(under[:, None])[:, 0] < 0.5
        self.mesh = m
        body = T(onto_body.skin(self.side).v)
        some = self.pos[:: max(1, self.n // 900000)]
        # Loose cloth moves away, so its shade must not stay on the layers below it. The game draws that shade itself. The fixed parts shade
        # each other, and a loose layer is only shaded by its own folds.
        fixed = self.loose[:: max(1, self.n // 900000)] < 0.1
        self.open, self.near = openness(self.pos, self.fine, torch.cat([some[fixed], body]))
        for k in torch.unique(self.part[self.loose > 0]).tolist():
            i = torch.nonzero((self.part == k) & (self.loose > 0))[:, 0]
            mine = self.pos[self.part == k]
            own = openness(self.pos[i], self.fine[i], mine[:: max(1, len(mine) // 400000)])
            for a, b in zip((self.open, self.near), own):
                a[i] += self.loose[i] * (b - a[i])
        self._places()
        self.first_kinds = list(self.kinds), self.kind.clone()
        self.fresh()

    def calm(self, wide: float) -> None:
        """Evens out the surface beside the seams of the layers in `sewn`, up to `wide` metres away. It takes the surface from beyond this strip.
        The groove of such a seam is cut into the fine mesh along its triangles, so its edges look torn from near."""
        import cut

        for name in self.o["cut"].get("sewn", ()) if wide else ():
            e, v = cut.seams(self, name) if name in self.names else ((), None)
            if not len(e):
                continue
            i = torch.nonzero(self.part == self.names.index(name))[:, 0]
            k = np.linspace(0, 1, 5)[None, :, None]
            line = core.B.cKDTree((v[e[:, 0]][:, None] * (1 - k) + v[e[:, 1]][:, None] * k).reshape(-1, 3))
            far = T(line.query(self.pos[i].cpu().numpy(), distance_upper_bound=2 * wide, workers=-1)[0])
            sound, much = torch.ones(self.n, device=DEV), ramp(far, wide, 0.7 * wide)
            sound[i] = (far > wide).float()
            whole = self.blur(sound, wide)
            even = torch.stack([self.blur(self.fine[:, x] * sound, wide) for x in range(3)], 1)[i]
            much = much * (whole[i] > 1e-3)
            self.fine[i] = unit(self.fine[i] * (1 - much[:, None]) + unit(even / whole[i].clamp_min(1e-3)[:, None]) * much[:, None])
            self.bend[i] *= 1 - much

    def rise(self, i: torch.Tensor, reach: float = 0.035) -> torch.Tensor:
        """How far the dots `i` lie above the same cloth without its folds, in metres. Crests are positive and valleys negative."""
        if not hasattr(self, "risen"):
            self.risen = {}
        m, out, part = self.mesh, torch.zeros(len(i), device=DEV), self.part[i]
        for k in torch.unique(part).tolist():
            if k not in self.risen:
                v, f, _, _ = build.tidy(m["v"], m["f"][(m["part"] == k) & (m["face"] == 0)], [])
                if not len(f):
                    self.risen[k] = None
                    continue
                n = core.normals(v, f)
                self.risen[k] = core.B.cKDTree(np.c_[v, 0.006 * n]), ((v - build.fine.fair(v, f, reach)) * n).sum(1)
            if self.risen[k] is None:
                continue
            tree, high = self.risen[k]
            j = part == k
            far, near = tree.query(np.c_[self.pos[i[j]].cpu().numpy(), 0.006 * self.fine[i[j]].cpu().numpy()], k=4, workers=-1)
            w = 1 / (far + 5e-4) ** 2
            out[j] = T((high[near] * w).sum(1) / w.sum(1))
        return out

    def uncovered(self) -> torch.Tensor:
        """`near` with the loose layers where they hang at rest. It tells which places a picture of the original can show."""
        some = self.pos[:: max(1, self.n // 900000)]
        return openness(self.pos, self.fine, torch.cat([some, T(onto_body.skin(self.side).v)]))[1]

    def fresh(self) -> "Canvas":
        """Takes all paint away, so that another look can be painted."""
        z = lambda k=None, x=0.0: torch.full((self.n,) if k is None else (self.n, k), x, device=DEV)  # noqa: E731
        self.base, self.rough, self.metal, self.height = z(3, 0.5), z(x=0.6), z(), z()
        self.cut = z()                    # how deep the panel gaps, slots and screws are, which the game draws itself (`maps.GAPS`)
        self.gap = z(x=1.0)               # how far a dot lies from the edge of the nearest of them, in metres; below 0 it lies inside
        self.line = z()                   # how dark the ground of them is
        self.coat, self.glow, self.hollow, self.shade, self.bump = z(), z(3), z(), z(x=1.0), z()
        self.family = z(x=1.0)            # what the game draws over each dot (materials.family)
        self.kinds, self.kind = list(self.first_kinds[0]), self.first_kinds[1].clone()
        return self

    def flush(self, look: dict) -> None:
        """Makes some plates a part of the plate below them for this look (`flush.py`). The next look without them gets them back."""
        import flush

        to = flush.pairs(self.names, flush.of(look))
        if to == self.__dict__.get("flat", {}):
            return
        what = "part", "fine", "bend", "inward", "open", "near"
        if not hasattr(self, "raised"):
            self.raised = {k: getattr(self, k) for k in what} | {"kind": self.first_kinds[1]}
            self.slopes = {}
        for k in what:
            setattr(self, k, self.raised[k])
        kind, self.flat = self.raised["kind"].clone(), to
        self.kept = {}                    # some noise belongs to the number of the part
        if to:
            old = self.raised["part"].cpu().numpy()
            for k, whole in to.items():
                there = kind[self.raised["part"] == whole]
                kind[self.raised["part"] == k] = there.mode().values if len(there) else 0
            for k in what[1:]:
                setattr(self, k, self.raised[k].clone())
            for k in to:
                self.inward[self.raised["part"] == k] = AWAY
            mark = tuple(sorted(to.items()))
            if mark not in self.slopes:
                self.slopes[mark] = flush.slopes(self.pos.cpu().numpy(), self.nor.cpu().numpy(), old, to, flush.edges(self.names, self.parts, to))
            for i, flat, w, _ in self.slopes[mark]:
                i, flat, w = T(i, torch.long), T(flat, torch.long), T(w)
                for k in ("bend", "open", "near"):
                    getattr(self, k)[i] = (getattr(self, k)[flat] * w).sum(1)
                self.fine[i] = unit((self.fine[flat] * w[..., None]).sum(1))
            self.part = T(flush.merged(old, to), torch.long)
        # The kinds that a detail of this look has added have higher numbers, and `fresh` has taken them away before.
        self.first_kinds = self.first_kinds[0], kind
        self.kind = kind.clone()

    def border(self, reach: float) -> torch.Tensor:
        """How close a dot lies to another material, from 0 (further away than `reach` metres) to 1 (at the border)."""
        out = torch.zeros(self.n, device=DEV)
        for k in range(len(self.kinds)):
            i = self.kind == k
            if bool(i.any()):
                out[i] = 1 - self.blur(i.float(), 0.5 * reach)[i]
        return (2.2 * out).clamp(0, 1)

    def to_next_limb(self) -> torch.Tensor:
        """How far each dot lies from the lines where the suit goes over from one limb to the next one, in metres. 1 is far away."""
        if not hasattr(self, "beside"):
            m, s = self.mesh, build.plain(self.o, self.name)
            limb = charts.parts_of(s, self.side)[core.B.cKDTree(s.v).query(m["source"].astype(float), workers=-1)[1]]
            e = np.concatenate([m["f"][:, [0, 1]], m["f"][:, [1, 2]], m["f"][:, [2, 0]]])
            e = e[(limb[e[:, 0]] != limb[e[:, 1]]) & (m["point_part"][e] < 0).all(1)]
            self.beside = torch.ones(self.n, device=DEV)
            if len(e):
                far = core.B.cKDTree(m["v"][e].mean(1)).query(self.pos.cpu().numpy(), workers=-1, distance_upper_bound=0.05)[0]
                self.beside = T(far).clamp(max=1.0)
        return self.beside

    def suit_folds(self, i: torch.Tensor):
        """The folds that `suit_folds.py` has laid, in metres for the dots `i`, or None."""
        path = BUILD / self.name / "folds.npz"
        if not path.is_file():
            return None
        if not hasattr(self, "laid"):
            with np.load(path) as z:
                mine = "place" in z.files              # the places on our body in place of those on the plain form
                self.laid = core.B.cKDTree(np.c_[z["place" if mine else "at"], 0.01 * z["n"]]), z["high"], self.pos if mine else self.source
        tree, high, dots = self.laid
        far, near = tree.query(np.c_[dots[i].cpu().numpy(), 0.01 * self.fine[i].cpu().numpy()], k=6, workers=-1)
        w = 1 / (far + 5e-4) ** 2
        return T((high[near] * w).sum(1) / w.sum(1) * (far[:, 0] < 0.012))

    def add_kind(self, name: str) -> int:
        if name not in self.kinds:
            self.kinds.append(name)
        return self.kinds.index(name)

    def _places(self) -> None:
        """The place of each dot on the chart of its part, and the material of each dot."""
        o, side = self.o, self.side
        s = build.plain(o, self.name)
        self.charts = charts.every(s, side)
        # The numbers of the parts come from the finished mesh, because a robe has layers of cloth before the parts of its outfit file.
        number = {n: k for k, n in enumerate(self.names)}
        self.parts = {p.name: (number.get(p.name, len(number) + k), p) for k, p in enumerate(pt.make(o, self.charts))}
        self.xy = torch.zeros(self.n, 2, device=DEV)
        src, part = self.source.cpu().numpy().astype(float), self.part.cpu().numpy()
        near = core.B.cKDTree(s.v).query(src, workers=-1)[1]
        limb = charts.parts_of(s, side)[near]
        self.limb = T(limb, torch.long)
        self.at = {}
        for k, name in enumerate(charts.LIMBS):
            for sign in (1,) if name == "trunk" else (1, -1):
                i = np.nonzero((part < 0) & (limb == k + (len(charts.LIMBS) if sign < 0 else 0)))[0]
                ch = self.charts[name, sign]
                self.xy[T(i, torch.long)] = T(ch.metres(*ch.place(src[i])))
        for name, (k, p) in self.parts.items():
            i = np.nonzero(part == k)[0]
            if len(i):
                ch = pt.chart_of(p, self.charts)
                if drawn_flat(p):
                    self.xy[T(i, torch.long)] = T(solids.plane(p.p, p.sign, src[i].astype(float)))
                    continue
                self.xy[T(i, torch.long)] = T(p.metres(ch, *ch.place(src[i])))
        # Zones are drawn on the suit. Their borders are as sharp as the texture.
        kinds = sorted(set(self.material) | {"suit"})
        self.kinds = kinds
        self.kind = T([kinds.index(x) for x in self.material] + [kinds.index("suit")], torch.long)[self.part]
        self.zones, self.deep = {}, {}
        suit = np.nonzero(part < 0)[0]
        # A zone of the suit's own material only changes the form of the suit, so it comes first and never hides another zone.
        # A stripe is sewn on top of the other zones, so the stripes come last.
        for name, (k, p) in sorted(self.parts.items(), key=lambda q: (bool(q[1][1].p.get("stripe")), q[1][1].p["material"] != "suit")):
            if p.p["thick"] > 0:
                continue
            ch = pt.chart_of(p, self.charts)
            if p.p.get("stripe"):
                i, d, at = stripe(next(x for x in o["parts"] if x["name"] == p.p["name"]), self.charts, p.sign, s.v, src, suit)
            else:
                i = suit[ch.on[near[suit]]]
                u, t = ch.place(src[i])
                d, at = p.inside(ch, u, t), p.metres(ch, u, t)
            # At a bent elbow the numbers of the chart run unevenly over the suit. A sewn patch has a clean border there too.
            deep, spot = torch.full((self.n,), -0.02, device=DEV), torch.zeros(self.n, 2, device=DEV)
            deep[T(i, torch.long)], spot[T(i, torch.long)] = T(d).clamp(-0.02, 0.02), T(at)
            smooth = self.blur(deep, 0.006)
            i = torch.nonzero(smooth > -0.018)[:, 0]
            i = i[self.part[i] < 0]
            d = torch.where(smooth[i] > 0.014, torch.maximum(deep[i], smooth[i]), smooth[i])
            self.zones[name] = i, d
            self.deep[name] = smooth
            hit = i[d > 0]
            self.kind[hit] = kinds.index(p.p["material"])
            self.xy[hit] = spot[hit]

    def stripes(self) -> list:
        """The sewn stripes of the suit with their dots, such as a piping."""
        return [(n, i[(d > 0) & (self.kind[i] == self.kinds.index(p.p["material"]))]) for n, (_, p) in self.parts.items() if p.p["thick"] <= 0 and p.p.get("stripe") for i, d in [self.zones[n]]]

    # -- choosing dots ----------------------------------------------------------------------------------------------------

    def of(self, *names) -> torch.Tensor:
        """The dots of some materials or parts. A part named without _l or _r means both sides."""
        out = torch.zeros(self.n, dtype=torch.bool, device=DEV)
        for q in names:
            if q in self.kinds:
                out |= self.kind == self.kinds.index(q)
            for k, name in enumerate(self.names):
                if name == q or name in (q + "_l", q + "_r"):
                    out |= self.part == k
        return torch.nonzero(out)[:, 0]

    def place(self, name: str, i: torch.Tensor, on: str | None = None):
        """The places of dots on the chart of a part, in metres, and the function that turns chart places into metres."""
        if on:
            # The trunk has one chart for both sides, so the right band of a collar takes it too.
            ch = self.charts[on, -1 if name.endswith("_r") and (on, -1) in self.charts else 1]
            return T(ch.metres(*ch.place(self.source[i].cpu().numpy().astype(float)))), lambda q: ch.metres(q[:, 0], q[:, 1])
        k, p = self.parts[name]
        if drawn_flat(p):
            return self.xy[i], lambda q: q / 100
        ch = pt.chart_of(p, self.charts)
        return self.xy[i], lambda q: ch.metres(q[:, 0], q[:, 1])

    def rim(self, name: str, i: torch.Tensor, e=None, at=None) -> tuple:
        """For a layer of cloth, which has no outline in the outfit file: how far dots lie from its open edge, and where along this edge.
        `e` can name other lines on the layer, such as its seams, as pairs of points, and `at` the places of the points on them."""
        import layout
        import sheets

        m = self.mesh
        at = m["v"] if at is None else at
        if e is None:
            e = layout.rim_of(m["f"][(m["part"] == self.names.index(name)) & (m["face"] == 0)])
            # An edge below a cover is no hem.
            e = e[(np.abs(m["deep"][e]) < 1e-4).all(1)]
        after = dict(zip(e[:, 0].tolist(), e[:, 1].tolist()))
        starts = [a for a in after if a not in set(after.values())]
        spots, runs, run = [], [], 0.0
        while after:
            a = next((x for x in starts if x in after), None)
            a = next(iter(after)) if a is None else a
            while a in after:
                b = after.pop(a)
                p, q = at[a], at[b]
                long = float(np.linalg.norm(q - p))
                k = np.arange(0, 1, 0.0003 / max(long, 0.0003))[:, None]
                spots.append(p + k * (q - p))
                runs.append(run + k[:, 0] * long)
                run, a = run + long, b
        dots = self.pos[i].cpu().numpy()
        far, near = core.B.cKDTree(np.concatenate(spots)).query(dots, workers=-1)
        # The two fronts of a tunic lie above each other. The edge of one front must not draw its hem on the other one, so a dot whose way
        # along the cloth is much longer than the straight way keeps the long way.
        mine = m["f"][(m["part"] == self.names.index(name)) & (m["face"] == 0)]
        used = np.unique(mine)
        way = sheets.along(m["v"], mine, np.unique(e), 0.05)[used]
        way = way[core.B.cKDTree(m["v"][used]).query(dots, workers=-1)[1]]
        return T(np.where(way > 1.5 * far + 0.006, way, far)), T(np.concatenate(runs)[near])

    # -- pictures ------------------------------------------------------------------------------------------------------------

    def blur(self, v: torch.Tensor, metres: float) -> torch.Tensor:
        """Softens a value inside each piece of the texture."""
        dots = metres * self.per_metre()
        r = max(1, int(np.ceil(2.5 * dots)))
        k = torch.exp(-0.5 * (torch.arange(-r, r + 1, device=DEV) / max(dots, 1e-3)) ** 2)
        k = k / k.sum()

        def soft(a):
            a = torch.nn.functional.conv2d(a[None, None], k[None, None, None, :], padding=(0, r))
            return torch.nn.functional.conv2d(a, k[None, None, :, None], padding=(r, 0))[0, 0]

        return (soft(self.image(v)) / soft((self.index >= 0).float()).clamp_min(1e-4))[self.index >= 0]

    def per_metre(self) -> float:
        """How many dots of the texture a metre has."""
        if not hasattr(self, "_per"):
            area = torch.linalg.cross(self.pu, self.pv).norm(dim=1)
            self._per = float(1 / (area.median().sqrt() / self.size))
        return self._per

    def slope(self, h: torch.Tensor) -> torch.Tensor:
        """The gradient of a height along the surface, for each dot. Steps to another piece of the texture are left out."""
        idx = self.index
        out = torch.zeros(self.n, 3, device=DEV)
        du = dv = None
        for axis in (1, 0):
            a, b = torch.roll(idx, -1, axis)[idx >= 0], torch.roll(idx, 1, axis)[idx >= 0]
            fa = (a >= 0) & (self.part[a.clamp_min(0)] == self.part) & ((self.pos[a.clamp_min(0)] - self.pos).norm(dim=1) < 0.006)
            fb = (b >= 0) & (self.part[b.clamp_min(0)] == self.part) & ((self.pos[b.clamp_min(0)] - self.pos).norm(dim=1) < 0.006)
            d = (h[a.clamp_min(0)] - h) * fa + (h - h[b.clamp_min(0)]) * fb
            d = d / (fa.float() + fb.float()).clamp_min(1) * self.size
            if axis == 1:
                du = d
            else:
                dv = -d            # rows run down and v runs up
        n = self.nor
        r1, r2 = torch.linalg.cross(self.pv, n), torch.linalg.cross(n, self.pu)
        det = (self.pu * r1).sum(1)
        det = torch.where(det.abs() < 1e-12, torch.full_like(det, 1e-12), det)
        out = (du[:, None] * r1 + dv[:, None] * r2) / det[:, None]
        return out

    def settle(self) -> None:
        """Works out edges and hollows from the relief that has been cut so far."""
        # The game darkens the gaps between panels itself. In the coarse map of the hollows they would be twice as wide.
        whole = self.height + self.cut
        wide, soft = self.blur(whole, 0.004), self.blur(whole, 0.0012)
        self.hollow = ((wide - whole) / 0.0009).clamp(0, 1.5)
        self.bump = ((soft - wide) / 0.0005).clamp(0, 1.0)
        self.shade = 1 - 0.5 * self.hollow.clamp(0, 1)

    def edge(self, soft: float = 0.0012, low: float = 60.0, high: float = 260.0) -> torch.Tensor:
        """How much a dot lies on an edge that sticks out, from 0 to 1."""
        return torch.maximum(ramp(self.blur(self.bend.clamp(-50, 500), soft), low, high), 0.8 * self.bump)

    def wanted(self, strength: float = 1.0) -> torch.Tensor:
        """The direction of the finished surface at each dot, with its relief. The game draws the gaps between panels itself."""
        g = self.slope(self.height + self.cut) * strength
        size = g.norm(dim=1, keepdim=True)
        g = g * (1.6 / size.clamp_min(1.6))
        return unit(self.fine - g)

    def normals(self, strength: float = 1.0) -> torch.Tensor:
        return self.turned(self.wanted(strength))

    # -- painting ------------------------------------------------------------------------------------------------------------------

    def noise(self, i, size: float, seed: int, octaves: int = 3, gain: float = 1.6, flow: float = 0.0):
        """Noise from 0 to 1 with grains of `size` metres. `flow` pushes the grains around by this many metres, so that they get torn
        and drawn out edges instead of round ones."""
        def work():
            p = self.pos[i]
            if flow:
                p = p + flow * 2 * (torch.stack([noise(p, size * 0.8, seed + 300 + k, 3) for k in range(3)], 1) - 0.5)
            return noise(p, size, seed, octaves, gain)

        return self.once(i, (size, seed, octaves, gain, flow), work)

    def once(self, i, what: tuple, work):
        """The answer of `work` for the dots `i`. All looks of a garment have the same dots, and every look asks for the same noise. So the
        answers are kept, up to `KEEP` bytes."""
        if not torch.is_tensor(i) or i.dtype != torch.long:
            return work()
        if not hasattr(i, "mark"):
            i.mark = len(i), *(torch.stack([i.sum(), (i * i % 1000003).sum(), (i * torch.arange(1, len(i) + 1, device=i.device) % 1000033).sum()]).tolist() if len(i) else ())
        kept = self.__dict__.setdefault("kept", {})
        key = (i.mark, *what)
        if key not in kept:
            out = work()
            if 4 * (sum(map(len, kept.values())) + len(out)) > KEEP:
                return out
            kept[key] = out
        return kept[key].clone()             # somebody may change the answer

    def streaks(self, i, wide: float, long: float, angle: float, seed: int):
        """Noise that is drawn out into lines on the chart. `angle` is in degrees from the direction around the limb."""
        def work():
            a = np.radians(angle)
            x, y = self.xy[i, 0], self.xy[i, 1]
            q = torch.stack([(-np.sin(a) * x + np.cos(a) * y) / wide, (np.cos(a) * x + np.sin(a) * y) / long, self.part[i] * 7.3], 1)
            return raw_noise(q, seed, turn=False)

        return self.once(i, ("streaks", wide, long, angle, seed), work)

    def fill(self, i, base, rough: float, metal: float = 0.0, coat: float = 0.0) -> None:
        self.base[i], self.rough[i], self.metal[i], self.coat[i] = T(base), rough, metal, coat

    def mix(self, i, mask, base=None, rough=None, metal=None, coat=None) -> None:
        """Lays another surface over this one where the mask is 1."""
        m = mask.clamp(0, 1)
        for a, v in ((self.rough, rough), (self.metal, metal), (self.coat, coat)):
            if v is not None:
                a[i] = a[i] * (1 - m) + v * m
        if base is not None:
            v = base if torch.is_tensor(base) else T(base)
            self.base[i] = self.base[i] * (1 - m[:, None]) + v * m[:, None]

    def tint(self, i, factor) -> None:
        self.base[i] *= factor[:, None] if torch.is_tensor(factor) and factor.ndim == 1 else factor

    def roughen(self, i, amount) -> None:
        self.rough[i] = (self.rough[i] + amount).clamp(0.05, 1)


def spread(img: np.ndarray, seen: np.ndarray) -> np.ndarray:
    """Fills the empty space between the pieces with the nearest colour, so that smaller sizes do not pull in black."""
    import cv2

    _, near = cv2.distanceTransformWithLabels((~seen).astype(np.uint8), cv2.DIST_L2, 5, labelType=cv2.DIST_LABEL_PIXEL)
    y, x = np.nonzero(seen)
    order = np.zeros(near.max() + 1, np.int64)
    order[near[y, x]] = np.arange(len(y))
    i = order[near]
    return img[y[i], x[i]]


def distance(xy: torch.Tensor, line: np.ndarray, closed: bool) -> torch.Tensor:
    return T(outlines.distance(xy.cpu().numpy(), line, closed))
