"""Tests an outfit on all bodies and in every frame of the 20 clips.

    python check.py h_m [bodies|clips|all|quick|leaves] [levels]

`levels` is one detail level such as 0, or several such as 0,1,2. Several levels in one run take little more time than one.

A garment covers a part of the skin. The test looks from 14 sides at 512 x 512 points and counts how much of this skin can
be seen. It counts two things as seen. The first is skin that shows through the garment. The second is a hole, which is a
place where the skin is left out because the garment should cover it, but where the garment is open. The limit is 0.1 % of
the covered skin that the same cameras see without the garment.

The test also counts places where an inner layer comes through an outer layer of the same garment, such as trousers through the back of a
tunic. This number stands for itself and has the same limit. An inner layer is a triangle that no camera sees on the base body while
another part lies over it. It comes through where it is in front, although it lies less than 15 mm above the other part. The other part
must also lie over the same layer at most `REACH` away on the base body. Farther away, two limbs only pass each other, like a sleeve in
front of a vest. Loose cloth does not count, because the game moves it with its own simulation.

The last test looks at parts that sit on another part, such as a buckle on a belt. Each of them moves on its own bones, so a buckle can float in
front of its belt. The test measures how far such a part stands off the part below it, on average over its points, and takes away the distance that
it has on the base body. In pictures of a buckle, a bar, a stud and a back plate everything looked right up to 3 mm, and from about 7 mm on
the part floated. So the garment fails when a part stands off more than `FLOATS` in half of the frames, or more than `JUMPS` in any frame.

The same part looks at every stiff plate and measures how far its points stand off the cloth or the skin below it, again less the distance on
the base body. The outermost tenth of its points is left out. A knee guard on one bone alone stood off by up to 8 cm in a bent knee and
looked like an open hoop. So the garment fails when a plate stands off more than `STANDS` in half of the frames or in any frame. It also
fails when a plate grows or shrinks by more than 25 % on a body.

The numbers go to `check.json` beside the other files of the outfit. `quick` only tests the 24 bodies and the 48 frames that were the
worst in this file, and writes nothing. It is meant for the time while a garment gets its form. The full test comes after that.
"""
from __future__ import annotations

import sys
import time

import numpy as np
import scipy.sparse as sp
import scipy.sparse.csgraph as cg
from scipy.spatial import cKDTree

import arms_out
import bind
import bound
import parts as pt
from common import BUILD, core, read_json, say, write_json
from only_one import one_of
from render import camera, sheet
from render_cpu import Numbers, Tally, above, below, nb

LIMIT = 0.001
VIEWS = [(yaw, 0) for yaw in (0, 90, 180, 270)] + [(0, 89.9), (0, -89.9)] + [(yaw, p) for yaw in (45, 135, 225, 315) for p in (35.3, -35.3)]
SIZE = 512
RIM = 0.025              # The skin is drawn up to this far inside the edge of the garment, in metres.
TUCK = 0, 0.004, 0.008   # The game moves covered skin inward by this much at each detail level, in metres (`Tuck` in dressing.rs).
ROOM = 0.05              # A part belongs above another one up to this distance on the base body, in metres.
REACH = 0.12             # An inner layer can only come through a part that lies above it at most this far away on the base body, in metres.
OPEN = 8e-4              # Open skin below this area, in square metres, does not count as an opening of the garment.
FLOATS = 0.003           # A part may stand off the part that it sits on by this much in half of the frames, in metres.
JUMPS = 0.010            # It may stand off by this much in a single frame, in metres.
STANDS = 0.020, 0.045    # A stiff plate may stand off the cloth or the skin by this much in half of the frames, and by this much in any frame, in metres.


def cameras(x):
    lo, hi = x.min(0), x.max(0)
    mid, wide = (lo + hi) / 2, float(np.linalg.norm(hi - lo)) * 1.02
    return [camera(y, p, mid, wide)[0] for y, p in VIEWS]


def seen(tri, first, last):
    """How often each triangle from `first` to `last` is in front."""
    t = tri[(tri >= first) & (tri < last)] - first
    return np.bincount(t, minlength=last - first)


def moving(name: str, level: int):
    """How far each point of a light mesh follows the moving cloth, from 0 to 1. The files of the guides tell it.

    A file with another number of points belongs to an older light mesh. Without it the test would take the cloth for a stiff part and give
    wrong numbers, so the test ends there."""
    with np.load(BUILD / name / "light.npz") as z:
        out, at = np.zeros(len(z["v"])), z[f"k{level}"]
    for path in sorted((BUILD / name).glob("cloth*.npz")):
        with np.load(path) as z:
            if "share" not in z.files:
                continue
            if len(z["share"]) != len(out):
                raise SystemExit(f"{name}: {path.name} is for {len(z['share'])} points, and the light meshes have {len(out)}. Run the step `guides` first.")
            out = np.maximum(out, z["share"])
    return out[at]


class Check:
    def __init__(self, name: str, level: int = 0, first: Check | None = None) -> None:
        self.name, self.level, self.b, self.r = name, level, bound.Bound(name, level), Numbers()
        b = self.b
        self.f, self.skin_f, self.shape = b.f, b.skin.f, b.shape
        self.under = ((b.point < 0) & (b.deep_by > 0.002))[self.f].all(1)
        self.v, self.body = b.shape([])
        if level:
            # The game leaves out the same skin at every level, which is the skin below the first level.
            first = first or Check(name, 0)
            self.cover, self.hidden, self.spots = first.cover, first.hidden, first.spots
        else:
            self.find_cover()
        # At the smaller levels the game moves the skin below the garment inward, so that flat triangles do not cut through each other.
        self.depth = TUCK[level] * below(self.body, core.normals(self.body, self.skin_f), self.v, self.f) if TUCK[level] else None
        # The plates of the smallest model have no inner side, and the game draws it from both sides.
        self.layers = self.find_layers()
        self.tally = Tally(self.f, self.skin_f, self.cover, self.hidden, self.under, len(VIEWS), SIZE, level == 2, self.layers)

    def find_layers(self):
        """Which triangles lie below another part of the garment, which ones may lie above, the part of each triangle, and the table that
        tells for each triangle which parts lie above its own part at most `REACH` away."""
        v, f = self.v, self.f
        part = self.b.point[f[:, 0]] + 1              # the tight suit is part 0
        count, corners = int(part.max()) + 1, v[f]
        way = core.unit(np.cross(corners[:, 1] - corners[:, 0], corners[:, 2] - corners[:, 0]))
        area = np.linalg.norm(np.cross(corners[:, 1] - corners[:, 0], corners[:, 2] - corners[:, 0]), axis=1) / 2
        lo, hi = v.min(0), v.max(0)
        cams = [camera(y, p, (lo + hi) / 2, float(np.linalg.norm(hi - lo)) * 1.02)[0] for y, p in VIEWS + [(y, p) for y in range(0, 360, 30) for p in (-60, -20, 20, 60)]]
        shown = np.zeros(len(f))
        for i in range(0, len(cams), 8):
            shown += seen(self.r.numbers([(v, f)], cams[i : i + 8], 1024)[0], 0, len(f))
        over = above(corners, way, part, shown > 0, count, ROOM)
        inner = over.any(1) & (shown == 0)
        near, middle = np.zeros((len(f), count), bool), corners.mean(1)
        for p_ in range(count):
            mine = np.nonzero(part == p_)[0]
            for k in np.nonzero(over[mine[inner[mine]]].any(0))[0] if len(mine) else ():
                lower = mine[inner[mine] & over[mine, k]]
                near[mine, k] = np.isfinite(cKDTree(middle[lower]).query(middle[mine], distance_upper_bound=REACH)[0])
        # A small place that can be seen in the middle of an inner layer has already come through on the base body. It counts as inner too.
        # The top of a rivet or of a buckle is no such place, because it is a large share of its part.
        point = np.unique(np.round(v, 5), axis=0, return_inverse=True)[1].ravel()
        e = np.sort(np.stack([f[:, [0, 1]], f[:, [1, 2]], f[:, [2, 0]]], 1).reshape(-1, 2), 1)
        code = np.sort(point[e], 1) @ np.array([len(v), 1])
        turn = np.argsort(code, kind="stable")
        k = np.nonzero(code[turn][1:] == code[turn][:-1])[0]
        a_, b_ = turn[k] // 3, turn[k + 1] // 3
        flat_ = (part[a_] == part[b_]) & ((way[a_] * way[b_]).sum(1) > 0.5)
        a_, b_ = a_[flat_], b_[flat_]
        same = ~inner[a_] & ~inner[b_]
        who = cg.connected_components(sp.coo_matrix((np.ones(same.sum()), (a_[same], b_[same])), (len(f), len(f))), directed=False)[1]
        rim = np.zeros(len(f))                        # how many neighbours of each patch are inner
        for p_, q_ in ((a_, b_), (b_, a_)):
            np.add.at(rim, who[p_[~inner[p_] & inner[q_]]], 1)
        size = np.bincount(who, area, len(f))[who]
        inner |= (size < OPEN) & (size < 0.1 * np.bincount(part, area, count)[part]) & (rim[who] > 2) & ~inner
        loose = moving(self.name, self.level)[f].max(1) > 0.1
        return inner & ~loose, ~inner & ~loose & (shown > 0), part, near

    def find_cover(self) -> None:
        """Which skin the garment covers, and which skin is left out in the game."""
        f, x = self.skin_f, self.body
        lo, hi = x.min(0), x.max(0)
        cams = [camera(y, p, (lo + hi) / 2, float(np.linalg.norm(hi - lo)) * 1.02)[0] for y, p in VIEWS + [(y, p) for y in range(0, 360, 30) for p in (-60, -20, 20, 60)]]
        # One looks behind a narrow piece of cloth that hangs down, so an outfit can name parts that cover no skin: "no_cover": ["skirt"]
        # stands for all parts whose names begin with `skirt`.
        gone = tuple(pt.load(self.name).get("no_cover", ()))
        g = self.f[~np.array([n.startswith(gone) for n in self.b.parts] + [False])[self.b.point[self.f[:, 0]]]] if gone else self.f
        shown, bare = np.zeros(len(f)), np.zeros(len(f))
        for i in range(0, len(cams), 8):
            tri, _ = self.r.numbers([(self.v, g), (x, f)], cams[i : i + 8], 1024)
            shown += seen(tri, len(g), len(g) + len(f))
            tri, _ = self.r.numbers([(x, f)], cams[i : i + 8], 1024)
            bare += seen(tri, 0, len(f))
        area = np.linalg.norm(np.cross(x[f[:, 1]] - x[f[:, 0]], x[f[:, 2]] - x[f[:, 0]]), axis=1) / 2
        e = np.stack([f[:, [0, 1]], f[:, [1, 2]], f[:, [2, 0]]], 1).reshape(-1, 2)
        code = np.sort(e, 1) @ np.array([len(x), 1])
        order = np.argsort(code, kind="stable")
        k = np.nonzero(code[order][1:] == code[order][:-1])[0]
        a, b = order[k] // 3, order[k + 1] // 3

        def patches(label):
            same = label[a] == label[b]
            return cg.connected_components(sp.coo_matrix((np.ones(same.sum()), (a[same], b[same])), (len(f), len(f))), directed=False)[1]

        # 0 is open, 1 is covered, and 2 is skin that no camera sees even without the garment, such as deep in an armpit or in
        # the mouth. That skin goes with most of the skin around it.
        state = np.where(shown > 0.05 * bare, 0, np.where(bare > 0, 1, 2))
        who = patches(state)
        vote = np.zeros((who.max() + 1, 2))
        for p, q in ((a, b), (b, a)):
            on = (state[p] == 2) & (state[q] < 2)
            np.add.at(vote, (who[p[on]], state[q[on]]), 1)
        cover = np.where(state == 2, vote[who, 1] > vote[who, 0], state == 1)
        # Small open places inside the covered skin are faults of the garment and not openings. They are filled first. After that,
        # small covered places inside open skin count as open. In one step, a covered triangle in the middle of a small open place
        # would become an opening of its own.
        for kind in (False, True):
            who = patches(cover)
            small = (cover == kind) & (np.bincount(who, area)[who] < OPEN)
            if not kind:
                self.spots = float(area[small].sum())
            cover = cover ^ small
        self.cover = cover
        ee = np.unique(np.sort(e, 1), axis=0)
        long = np.linalg.norm(x[ee[:, 0]] - x[ee[:, 1]], axis=1)
        g = sp.coo_matrix((np.r_[long, long], (np.r_[ee[:, 0], ee[:, 1]], np.r_[ee[:, 1], ee[:, 0]])), (len(x), len(x))).tocsr()
        start = np.unique(f[~cover])
        far = cg.dijkstra(g, indices=start, min_only=True) if len(start) else np.full(len(x), np.inf)
        self.hidden = cover & (far[f].min(1) > RIM)
        say(f"  {1e4 * area[cover].sum():.0f} of {1e4 * area.sum():.0f} cm2 of skin are covered, and {1e4 * area[self.hidden].sum():.0f} cm2 are left out in the game; small open spots: {1e4 * self.spots:.2f} cm2")

    def tucked(self, y):
        """The skin of several bodies as the game draws it at this level: bodies x points x 3, on the graphics card."""
        from contact import tensor, torch, vertex_normals

        return y if self.depth is None else y - vertex_normals(y, tensor(self.skin_f, torch.long)) * tensor(self.depth)[None, :, None]

    @staticmethod
    def enclosed(empty, outside):
        """The empty places of a picture that have no way to the real background."""
        from scipy.ndimage import label

        who, n = label(empty)
        open_ = np.zeros(n + 1, bool)
        open_[np.unique(who[outside & empty])] = True
        return ~open_[who] & empty

    def one(self, x, body, keep=False):
        """Five shares: covered skin that can be seen, holes, suit that comes through plates, skin that is left out and would stick out
        past the outline, and inner layers that come through outer ones. The fourth one cannot be seen in the game and has no limit. With `keep` it also gives the pictures,
        which it then counts in a second and slower way."""
        if not keep:
            return self.many([x], [body])[0]
        from contact import tensor, torch

        long = lambda a, t: tensor(a, t)  # noqa: E731
        cams = cameras(np.concatenate([x[self.f].reshape(-1, 3)[::7], body[::7]]))
        n, fs = len(self.f), self.skin_f
        drawn = np.nonzero(~self.hidden)[0]
        # One entry more at the end stands for pixels that show nothing, whose number is -1.
        no = lambda k: np.zeros(k, bool)  # noqa: E731
        alone, _ = self.r.numbers([(body, fs)], cams, SIZE)
        base = max(int(long(np.r_[self.cover, False], torch.bool)[long(alone, torch.long)].sum()), 1)
        game, front = self.r.numbers([(x, self.f), (body, fs[drawn])], cams, SIZE)
        full, _ = self.r.numbers([(x, self.f), (body, fs)], cams, SIZE)
        g, front, full_ = long(game, torch.long), long(front, torch.bool), long(full, torch.long)
        if self.level == 2:
            # The plates of the smallest model have no inner side, and the game draws it from both sides.
            front = torch.ones_like(front)
        skin = long(np.r_[no(n), self.cover[drawn], False], torch.bool)[g]
        lost = long(np.r_[no(n), self.hidden, False], torch.bool)[full_]
        hole, past = lost & (g >= 0) & (g < n) & ~front, lost & (g < 0)
        if past.any():
            # Where the picture is empty, skin that is left out either sticks out past the outline of the garment, which nobody
            # can see, or the camera looks right through the garment. In the second case garment lies all around the empty place.
            closed = torch.zeros_like(past)
            for i in torch.nonzero(past.any(2).any(1)).ravel().tolist():
                closed[i] = tensor(self.enclosed(game[i] < 0, full[i] < 0), torch.bool)
            hole, past = hole | (past & closed), past & ~closed
        through = long(np.r_[self.under, no(len(drawn) + 1)], torch.bool)[g] & front
        inner, outer, part, near = self.layers
        order, layer = np.r_[np.nonzero(~inner)[0], np.nonzero(inner)[0]], np.zeros(game.shape, bool)
        for i, cam in enumerate(cams):
            back = -core.unit(np.linalg.inv(cam)[:3, 2]) * Tally.PUSH
            back = back if (cam @ np.r_[back, 0])[2] > 0 else -back
            pushed, face = self.r.numbers([(x, self.f[~inner]), (x + back, self.f[inner])], [cam], SIZE)
            p, o = game[i], order[np.maximum(pushed[0], 0)]
            on = (p >= 0) & (p < n) & (pushed[0] >= 0)
            t = np.where(on, p, 0)
            layer[i] = on & inner[t] & front[i].cpu().numpy() & outer[o] & (face[0] | (self.level == 2)) & near[t, part[o]]
        self.layer = layer
        out = int(skin.sum()) / base, int(hole.sum()) / base, int(through.sum()) / max(int((g >= 0).sum()), 1), int(past.sum()) / base, int(layer.sum()) / base
        return out, (game, full, *(q.cpu().numpy() for q in (skin, hole, through)))

    def many(self, xs, bodies) -> list:
        """The shares of `one` for several poses."""
        few = self.f.ravel()[::7]
        got = self.tally([(x, y, cameras(np.concatenate([x[few], y[::7]]).astype(float))) for x, y in zip(xs, bodies)])
        return [(n[1] / max(n[0], 1), n[2] / max(n[0], 1), n[3] / max(n[4], 1), n[5] / max(n[0], 1), n[6] / max(n[0], 1)) for n in got]

    def bodies(self, others=(), only=None):
        """The shares on every body, or on those that `only` names. With more tests of the same outfit in `others` it gives a list for
        each of them."""
        from contact import tensor

        got, tests = [b for b in bind.bodies(self.b.side) if only is None or b[0] in only], (self, *others)
        rows = [[] for _ in tests]
        names, total = [n for n, _ in got], self.b.table([p for _, p in got])
        still = [(tensor(c.b.v), tensor(c.b.move)) for c in tests] + [(tensor(self.b.skin.v), tensor(np.stack([self.b.skin.moves()[n] for n in self.b.names])))]
        for i in range(0, len(got), Tally.BATCH):
            w = tensor(total[i : i + Tally.BATCH])
            *xs, body = (v + (w @ m.reshape(len(m), -1)).reshape(len(w), -1, 3) for v, m in still)
            for c, row, x in zip(tests, rows, xs):
                row += [(n, *r) for n, r in zip(names[i : i + Tally.BATCH], c.many(x.cpu().numpy(), c.tucked(body).cpu().numpy()))]
        return rows if others else rows[0]

    def posed(self, parts=(), only=None):
        """The drawn points and the skin in the frames of the clips, one after the other. `only` picks frames by their names."""
        for names, xs, ys in self.frames((self,), parts, only):
            for n, x, y in zip(names, xs[0], ys[0]):
                yield n, x.astype(float), y.astype(float)

    def frames(self, tests, parts=(), only=None):
        """The frames in groups: their names, and the drawn points and the skin for each test of the same outfit."""
        import clips
        import motion as mo
        from contact import tensor

        m = arms_out.poses(self.b.name)
        names = [f"{c} {p.split('@')[1]}" for c, p in clips.frames(self.b.side)]
        parts, own = list(parts), []
        for b in (c.b for c in tests):
            x, body = b.shape(parts)
            own.append((tensor(x), tensor(b.weight), b.place))
        y0, wb = [c.tucked(tensor(body)[None])[0] for c in tests], tensor(m.w)
        joints = mo.joints_of(m.gender, parts) if parts and hasattr(m, "gender") else None
        some = [i for i, n in enumerate(names) if only is None or n in only]
        for k in range(0, len(some), Tally.BATCH):
            now = some[k : k + Tally.BATCH]
            bones = np.stack([m.bones(i) if joints is None else m.bones(i, joints) for i in now])
            yield [names[i] for i in now], [mo.skin(x0, w, place(bones)).cpu().numpy() for x0, w, place in own], [mo.skin(y, wb, bones).cpu().numpy() for y in y0]

    def clips(self, parts=(), only=None, others=()):
        """The shares in the frames of the clips, as in `bodies`."""
        tests = (self, *others)
        rows = [[] for _ in tests]
        for names, xs, ys in self.frames(tests, parts, only):
            for c, row, x, y in zip(tests, rows, xs, ys):
                row += [(n, *r) for n, r in zip(names, c.many(x, y))]
        return rows if others else rows[0]

    def faults(self, x, body, views=4):
        """Pictures from the views with the most faults. Skin that shows is red, a hole is yellow, suit above a plate is blue, and an inner layer
        that has come through is green."""
        _, (game, full, skin, hole, through) = self.one(x, body, True)
        cams = cameras(np.concatenate([x[self.f].reshape(-1, 3)[::7], body[::7]]))
        fs = np.concatenate([self.f, self.skin_f + len(x)])
        drawn = np.concatenate([np.arange(len(self.f)), len(self.f) + np.nonzero(~self.hidden)[0]])
        n = core.unit(np.cross(*(np.concatenate([x, body])[fs[drawn]][:, k] - np.concatenate([x, body])[fs[drawn]][:, 0] for k in (1, 2))))
        paint = np.r_[self.b.paint[self.f[:, 0]], np.tile([[0.75, 0.55, 0.45]], (len(self.skin_f), 1))][drawn]
        out = []
        for i in np.argsort(-(skin.sum((1, 2)) + hole.sum((1, 2)) + self.layer.sum((1, 2))))[:views]:
            to = core.unit(np.linalg.inv(cams[i])[:3, 2])
            g = game[i]
            c = paint[g] * (0.25 + 0.75 * np.abs(n[g] @ to))[..., None]
            c[g < 0] = 0.3
            for m, k in ((through[i], (0.2, 0.4, 1)), (skin[i], (1, 0, 0)), (hole[i], (1, 1, 0)), (self.layer[i], (0, 1, 0))):
                c[m] = k
            out.append((255 * np.clip(c, 0, 1)).astype(np.uint8)[::-1])
        return out


def leaves(b: bound.Bound) -> dict:
    """How far each part stands off the part that it sits on, in all frames of the clips, in metres more than on the base body."""
    import clips
    import motion as mo
    from contact import closest_bary, tensor, torch

    with np.load(BUILD / b.name / "parts.npz") as z:
        seat = {"on": z["on"]} if "on" in z.files else {}
    with np.load(BUILD / b.name / "bind.npz") as z:
        plate = z["plate"]
    m, loose, rows = arms_out.poses(b.name), moving(b.name, 0), []
    names = [f"{c} {p.split('@')[1]}" for c, p in clips.frames(b.side)]
    bones = tensor(b.place(np.stack([m.bones(i) for i in range(len(names))])))
    for k, part in enumerate(b.parts):
        base = bind.under_part(seat, b.parts, k)
        # The parts of one plate move together. The game moves loose cloth with its own simulation.
        if base < 0 or plate[k] >= 0 and plate[k] == plate[base] or loose[np.isin(b.point, (k, base))].any():
            continue
        own, f = np.nonzero(b.point == k)[0], b.f[(b.point[b.f] == base).all(1)]
        own = own[:: len(own) // 60 + 1]
        # Only the triangles near the part are looked at. A part that goes further away has failed anyway.
        f = f[cKDTree(b.v[own]).query(b.v[f].mean(1))[0] < 0.1] if len(own) and len(f) else f[:0]
        if not len(f):
            continue
        used, f = np.unique(f, return_inverse=True)
        f, far = tensor(f.reshape(-1, 3), torch.long), []
        (x0, w0), (x1, w1) = ((tensor(b.v[i]), tensor(b.weight[i])) for i in (own, used))
        still = tensor(np.tile(np.eye(3, 4), (1, bones.shape[1], 1, 1)))
        for now in (still, *bones.split(64)):
            p, corners = mo.skin(x0, w0, now), mo.skin(x1, w1, now)[:, f]
            # The nearest triangle is one of the 16 with the nearest middles.
            some = torch.cdist(p, corners.mean(2)).topk(min(16, len(f)), largest=False)[1]
            a, b_, c = (corners[torch.arange(len(p), device=p.device)[:, None, None], some, i] for i in range(3))
            u, v, w = closest_bary(p[:, :, None], a, b_, c)
            far.append((u[..., None] * a + v[..., None] * b_ + w[..., None] * c - p[:, :, None]).norm(dim=-1).amin(2).mean(1).cpu())
        far = torch.cat(far).numpy()
        far = far[1:] - far[0]
        i = int(far.argmax())
        rows.append({"part": part, "on": b.parts[base], "middle": float(np.median(far)), "most": float(far[i]), "frame": names[i]})
    rows.sort(key=lambda r: -max(r["middle"] / FLOATS, r["most"] / JUMPS))
    wrong = [r for r in rows if r["middle"] > FLOATS or r["most"] > JUMPS]
    say(f"  parts that sit on another part: {len(wrong)} of {len(rows)} leave it" + "".join(
        f"\n    {r['part']} on {r['on']}: {1000 * r['middle']:.1f} mm in half of the frames, at most {1000 * r['most']:.1f} mm in {r['frame']}" for r in (wrong or rows[:2])))
    return {"over": len(wrong), "of": len(rows), "rows": rows}


def stands(b: bound.Bound) -> dict:
    """How far each stiff plate stands off what is soft below it, in every second frame of the clips, in metres more than on the base body."""
    import clips
    import motion as mo
    from contact import tensor

    with np.load(BUILD / b.name / "bind.npz") as z:
        plate = z["plate"]
    m, soft = arms_out.poses(b.name), np.nonzero(np.isin(b.point, [-1, *np.nonzero(plate < 0)[0]]))[0][::2]
    names = [f"{c} {p.split('@')[1]}" for c, p in clips.frames(b.side)][::2]
    own = {k: q[:: len(q) // 600 + 1] for k in range(len(b.parts)) if plate[k] == k and len(q := np.nonzero(b.point == k)[0])}
    (x0, w0), (y0, w1), far = (tensor(b.v), tensor(b.weight)), (tensor(b.skin.v), tensor(m.w)), {k: [] for k in own}
    for i in [None, *range(0, len(m.poses), 2)]:
        now = np.tile(np.eye(3, 4), (len(m.names), 1, 1)) if i is None else m.bones(i)
        x, y = (mo.skin(q, w, tensor(k)[None])[0].cpu().numpy() for q, w, k in ((x0, w0, b.place(now)), (y0, w1, now)))
        tree = cKDTree(np.concatenate([x[soft], y]))
        for k, q in own.items():
            far[k].append(tree.query(x[q])[0])
    rows = []
    for k, d in far.items():
        d = np.quantile(np.array(d[1:]) - d[0], 0.9, axis=1)
        rows.append({"part": b.parts[k], "middle": float(np.median(d)), "most": float(d.max()), "frame": names[int(d.argmax())], "growth": float(b.growth[k])})
    rows.sort(key=lambda r: -max(r["middle"] / STANDS[0], r["most"] / STANDS[1]))
    wrong = [r for r in rows if r["middle"] > STANDS[0] or r["most"] > STANDS[1] or r["growth"] > 0.25]
    say(f"  stiff plates: {len(wrong)} of {len(rows)} stand off the body or grow too much" + "".join(
        f"\n    {r['part']}: {1000 * r['middle']:.0f} mm in half of the frames, at most {1000 * r['most']:.0f} mm in {r['frame']}, growth {100 * r['growth']:.0f} %" for r in (wrong or rows[:2])))
    return {"over": len(wrong), "of": len(rows), "rows": rows}


def tell(what: str, rows) -> dict:
    a = np.array([r[1:] for r in rows])
    total = a[:, 0] + a[:, 1]
    bad = int((total > LIMIT).sum())
    k = np.argsort(-total)[:6]
    say(f"  {what}: {bad} of {len(rows)} are over the limit. Skin that shows is at most {100 * a[:, 0].max():.3f} %, holes at most {100 * a[:, 1].max():.3f} %, suit through plates at most {100 * a[:, 2].max():.3f} %, skin past the outline at most {100 * a[:, 3].max():.3f} %")
    say("    worst: " + ", ".join(f"{rows[i][0]} {100 * total[i]:.3f} %" for i in k))
    layers, high = a[:, 4], np.argsort(-a[:, 4])[:4]
    many = int((layers > LIMIT).sum())
    say(f"    inner layers through outer ones: {many} of {len(rows)} are over the limit. Worst: " + ", ".join(f"{rows[i][0]} {100 * layers[i]:.3f} %" for i in high))
    return {"layers_over": many, "worst_layers": float(layers.max()), "over": bad, "of": len(rows), "worst_skin": float(a[:, 0].max()), "worst_hole": float(a[:, 1].max()), "worst_suit": float(a[:, 2].max()), "worst_past": float(a[:, 3].max()), "rows": [[r[0], *(round(float(x), 6) for x in r[1:])] for r in rows]}


def main() -> None:
    # Two tests run at once on a computer, and each one takes four processor cores at most, so that other programs keep some.
    nb.set_num_threads(max(1, min(4, nb.get_num_threads() // 2)))
    with one_of(2, "test"):
        run()


def run() -> None:
    name, what = sys.argv[1], sys.argv[2] if len(sys.argv) > 2 else "all"
    if what == "show":
        # python check.py h_m show out.png "run 0.3000" "walk 0.1000"
        c = Check(name, 0)
        sheet([c.faults(x, y) for _, x, y in c.posed(only=sys.argv[4:])], sys.argv[3])
        return
    if what == "leaves":
        b = bound.Bound(name, 0)
        leaves(b), stands(b)
        return
    levels = [int(x) for x in sys.argv[3].split(",")] if len(sys.argv) > 3 else [0]
    first = Check(name, 0)
    tests = [Check(name, k, first) if k else first for k in levels]
    path = BUILD / name / "check.json"
    out = read_json(path) if path.is_file() else {}
    for k in ("bodies", "clips"):
        if what in (k, "all", "quick"):
            t, only = time.time(), None
            if what == "quick":
                worst = {}
                for r in (r for level in levels for r in out.get(f"{k} {level}", {}).get("rows", [])):
                    worst[r[0]] = max(worst.get(r[0], 0), r[1] + r[2], *r[5:])
                only = set(sorted(worst, key=worst.get)[-24 if k == "bodies" else -48 :]) or None
            rows = getattr(tests[0], k)(others=tests[1:], only=only)
            for level, r in zip(levels, rows if len(levels) > 1 else [rows]):
                say(f"  Level {level}")
                out[f"{k} {level}"] = tell(k, r)
            say(f"    {time.time() - t:.0f} s")
    if what in ("clips", "all", "quick"):
        out["leaves"], out["plates"] = leaves(first.b), stands(first.b)
    if what != "quick":
        write_json(path, out)


if __name__ == "__main__":
    main()
