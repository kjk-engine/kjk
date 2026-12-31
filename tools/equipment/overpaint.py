"""Brings painted pictures of an outfit onto its texture.

    python overpaint.py views h_m k1_01      draws the outfit and its original from fixed places
    python overpaint.py back h_m             reads the painted pictures and writes build/<name>/detail.npz
    python overpaint.py show h_m out.png     draws the painted detail alone, on grey

    python overpaint.py views h_m k1_02      the same for a look that `looks.py` has found; the pictures lie in build/<name>/paint/k1_02
    python overpaint.py back h_m k1_02       reads these pictures and writes build/<name>/detail_k1_02.npz

`views` writes two pictures for each place into build/<name>/paint: `front_top.png` is the finished mesh with its materials, and
`front_top_original.png` is the original from the same place. A painter paints over the first one, uses the second one as a
reference, and saves the result as `front_top_painted.png`. The form of the picture must stay as it is.

`views` also keeps the garment as the painter saw it, in `dots.npz`. When the body or an outline changes later, `back` finds the place
of each painted dot on the new garment, so nobody has to paint again.

The finished mesh in these pictures looks new, and the painter adds the wear. Only the difference between a painted picture and the
picture below it is used. It is a factor on the colour: scratches, chipped paint, stains, seams and the grain of the cloth. Broad changes
of light are taken out, so no light or shadow gets into the texture. Where no picture shows the surface, such as inside an elbow, the
wear of `materials.py` stays.

A look from `looks.py` has stripes, signs and panel lines that nobody has written down. So its painter also paints the design of the original
onto our mesh, and the hard plates take their whole colour from the painting. The tool knows how much light lay on each dot of the picture
below, because both pictures have the same light. The paint is what is left when this light is taken out. Where no picture shows a plate,
its pattern goes on from the nearest place that is painted.

Some fields of the first look help with clothes:
- `"drawn_as_now": true` says that the colours in the outfit file are still those of the pictures. The tool then only takes the change that the
  painter made. Without the field it guesses from the light in the picture which places had another colour, and dark cloth misleads it.
  A colour that somebody corrects later, because it was wrong in the picture too, also stays as it is written.
- `"goes_on": "evenly"` is explained at `go_on`.
- `"plain_cloth": ["coat", "stripe"]` names materials that have one colour and no pattern. A painter gives the folds of a dark coat bright edges.
  Without the field they count as a pattern or as signs and come out as pale smears.
- `"plain_in": {"k1_04": ["tunic"]}` does the same for one look, but it keeps places that the painter gave another hue, such as a blue
  cuff on a green sleeve. It names parts, materials or one material on one part, such as `tunic/robe`.
- `"darker_in": {"tsl_09": {"tunic/robe": 3}}` makes dark painted fields darker in one look. The painter often makes a dark top below a light
  jacket too bright. The number multiplies the change of the brightness where the painting is clearly darker than the cloth.
- `"even_cloth": true` keeps the brightness and the hue that the outfit file gives to each cloth and each leather. A painter often makes a whole
  hood lighter, and that share goes away. The folds, the seams and the dirt stay. The field also helps when a border between two kinds of cloth
  lies at another height on the other body, because each kind had its own share and left a step there.
- `"follows_cut": true` helps a garment that takes the paintings of the other body, when its cloth has another cut there. The step onto the other
  body then leaves out cloth that only one of them has, such as the back of a skirt below a coat, and it bends each part until all edges meet.
  Without the field a hem can show the last centimetre of the other hem stretched over several centimetres (`onto_parts`, `bent`).

Three fields help with armor whose first look has raised plates that the other looks do not show:
- `"flush": {"k1_04": {"back": ["back_panel"]}}` names, for one look, the plates that belong to the plate below them there (`flush.py`).
- `"take_original": {"k1_06": ["chest_strap"]}` names flush plates that the painter drew all the same. The original counts there (`flush.fill`).
- `"shine_painted_over": true` is for glossy plates with a pattern. The picture below shows our lamps on them as white spots, and a painter
  leaves most of these out where the original has a pattern. Without the field the missing light counts as dark paint (`shine_kept`).
  A list such as `["k1_03"]` names the looks that need it.

The games paint the same pattern on the man and on the woman. So one set of pictures of such a look serves both. When a garment has no
pictures of its own for a look, `back` takes those of the other body and moves every painted dot over to this one, part by part.
"""
from __future__ import annotations

import hashlib
import sys

import cv2
import numpy as np
import torch
from PIL import Image

import flush
import maps
import materials
import onto_body
from canvas import DEV, Canvas, T, ramp, unit
from common import BUILD, core, say, save

SIZE = 1024
BROAD = 0.045            # Changes that are wider than this are light and not paint, in metres.
SHIFT = 14               # A painter may move an edge by this many dots at most. The tool moves it back. A larger move is a mistake.
STRONG = np.log(6.0)     # The strongest change of the brightness, which is white paint that came off down to the dark ground coat.
SOFT = np.log(2.6)       # The strongest change on cloth and other soft things.
TINT = 0.9, 0.85, 0.35   # How much of the painted average hue of a part is taken over, and of its brightness when it gets darker or lighter.
DIRT = 0.9, 0.35         # How much of broad darkening is taken over on plates and on cloth. A painter lightens shade, but only dirt darkens.
FOLDS = 0.45             # How much stays of changes on cloth that are wider than a seam. They are mostly painted light on folds.
BOLD = 0.24, 0.42       # A soft part is plain below this spread of its painted brightness, and it has a pattern of its own above the second one.
FADE = 0.22              # A picture counts less and less this close to its border, in metres. There the next picture takes over.
# How steeply a picture may see a place, as the cosine of the angle, and how much all pictures together must show of it. In the first look
# of a garment the painting only adds detail, so a badly seen place keeps our own wear. In the other looks the painting carries the pattern.
STEEP = {False: (0.25, 0.75), True: (0.15, 0.5)}
ENOUGH = {False: (0.02, 0.25), True: (0.0008, 0.008)}
GO_OUT = 0.12            # So softly the painting on the suit ends where the lower pictures are missing, in metres. A plate goes on by itself.
COVERED = 0.0015, 0.003  # A dot that lies this far below another part in a picture, in metres, begins to be hidden, and is hidden.
OURS = 0.85              # How much the surroundings of our own lines decide there. A painted line is never at exactly the same dot as ours.
GOES_ON = 0.16           # So far the pattern of a plate goes on where no picture shows it, in metres.
EVEN = 0.05              # Changes that are wider than this count as light where a pattern goes on evenly, in metres (`go_on`).
FACING = 0.05            # So far apart two places count there that face at right angles to each other, divided by 1.4, in metres.
SHINE = 0.045            # The most white shine that a matt or half matt plate shows in our pictures in the middle, as a share of white paint.
HIGHLIGHT = 0.06        # Shine above this share of white paint is a highlight, which a painter often leaves out (`shine_kept`).
LOCAL = 0.004            # A painter leaves a highlight out in one place and keeps it in another one, over about this distance, in metres.
AROUND = 0.015           # So far away the darkest dots count that tell the most that can be left of a highlight, in metres.
MORE = 1.5              # A painter draws a highlight at most this many times as strong as it was.
DOUBT = 0.002           # So much difference between the two sides, as the mean of its square, says as much about a place as the whole garment.
OUTWARD = 3.0           # Straight out from the surface the paint reaches this many times as far as along it (`Seen.matches`).
LAMPS = 0.2             # How much more shine the lamps of our pictures give in one colour than in another, at most.
SHARP = 4                # How strongly the picture with the better view of a place wins over the others.
RELIEF = 0.0003          # The depth of a thin painted line that is almost black, in metres.
EYE = 0.05              # A difference between two dark colours is only seen when it is clear beside this share of white.
FAINT = 0.15            # A painted line below this strength gives no relief.
GLOSS = 0.2, 0.05        # A painter may make the shine on a surface this much lighter or darker, as a share of it, without a new colour.
GAIN = 0.72              # The light of the pictures. White paint stays below pure white, so that a painter can also make it lighter.
# For each picture the views that stand side by side in it: the turn and the tilt of the camera, the middle, and the width in metres.
# The two sides of the body are narrow, so they share a picture.
PLACES = {
    "front_top": [(0, 0, (0, 1.16, 0), 0.92)], "back_top": [(180, 0, (0, 1.16, 0), 0.92)],
    "front_low": [(0, 0, (0, 0.46, 0), 0.96)], "back_low": [(180, 0, (0, 0.46, 0), 0.96)],
    "sides_top": [(90, 0, (0, 1.16, 0.05), 0.46), (-90, 0, (0, 1.16, 0.05), 0.46)],
    "sides_low": [(90, 0, (0, 0.46, 0.03), 0.48), (-90, 0, (0, 0.46, 0.03), 0.48)],
}


def folder(name: str, look: dict | None = None):
    """The first look has its pictures in `paint`. A look that `looks.py` has found has a folder of its own in there."""
    return BUILD / name / "paint" / (look["name"] if look and look.get("auto") else "")


def painter_of(name: str, look: dict | None = None) -> str | None:
    """The garment whose painted pictures this look uses: its own, or the same design on the other body, or none."""
    both = [name, name[:-1] + {"m": "f", "f": "m"}[name[-1]]]
    return next((n for n in both if any(folder(n, look).glob("*_painted.png"))), None)


def detail_file(name: str, look: dict | None):
    return BUILD / name / (f"detail_{look['name']}.npz" if look and look.get("auto") else "detail.npz")


def original(o: dict, side: str, texture: str, game: str | None = None):
    """The original on our body, as a mesh with its own texture."""
    import originals
    from render import Mesh

    g = originals.garment(o["game"], o["model"])
    x = onto_body.carry(side, g.v)
    x = onto_body.centre_legs(side, x, g.f) if o.get("centre_legs") else x
    return Mesh(x[g.f].reshape(-1, 3), np.arange(g.f.size).reshape(-1, 3), core.normals(x, g.f)[g.f].reshape(-1, 3), g.uv[g.fuv].reshape(-1, 2), (1, 1, 1),
                texture=originals.picture(game or o["game"], texture)[..., :3], two=True)


def finished(name: str, look: str, level: int = 0):
    from render import Mesh

    read = lambda k: np.asarray(Image.open(BUILD / name / "maps" / look / f"{level}_{k}.png"))  # noqa: E731
    with np.load(BUILD / name / "light.npz") as z:
        at = z[f"k{level}"]
        v, n, f, uv = z["v"][at], z["n"][at], z[f"f{level}"], z[f"uv{level}"]
    return Mesh(v, f, n, uv, (1, 1, 1), texture=read("colour"), rm=read("rm")[..., :3], normal=read("normal"))


def views(name: str, look: str) -> None:
    from render import renderer
    import parts as pt

    o = pt.load(name, more=True)
    d = maps.look_of(o, look)
    to = folder(name, d)
    to.mkdir(parents=True, exist_ok=True)
    maps.make(name, d["name"], (0,), new=True)
    ours, theirs, r = finished(name, d["name"] + "_clean"), original(o, o["side"], d["texture"], d.get("game")), renderer()
    for k, tiles in PLACES.items():
        for end, m in (("", ours), ("_original", theirs)):
            a = [r.look([m], *t, (SIZE // len(tiles), SIZE), ground=(0.5, 0.5, 0.5), gain=GAIN) for t in tiles]
            Image.fromarray(np.concatenate(a, 1)).save(to / f"{k}{end}.png")
    c = Canvas(name, 0, maps.SIZES[0][0])
    save(to / "dots.npz", pos=c.pos.cpu().numpy().astype(np.float32), nor=c.nor.cpu().numpy().astype(np.float16), part=c.part.cpu().numpy().astype(np.int16), names=np.array(c.names),
         skin=onto_body.skin(c.side).v.astype(np.float32), flush=np.array(sorted(flush.of(d)), dtype=str))
    say(f"{name}: {len(PLACES)} pictures of {d['name']} in {to}")


KEPT: dict = {}          # the last answer of `Seen.matches`
HOME: dict = {}          # the canvas of the garment, and of the one that lends it its paintings


def canvas_of(name: str) -> Canvas:
    """An empty canvas. All looks of a garment share it, because it takes about ten seconds to prepare one."""
    if name not in HOME:
        HOME[name] = Canvas(name, 0, maps.SIZES[0][0])
    return HOME[name].fresh()


def moved(w, x: np.ndarray, by: np.ndarray) -> np.ndarray:
    """The same as `Warp.move`. It first works out what the moves of the anchors do to the warp, so millions of points take seconds."""
    wide = lambda q: torch.as_tensor(q, dtype=torch.float64, device=DEV)  # noqa: E731
    at, to, middle, out = wide(w.a), wide(w.inv @ by), wide(w.middle), x.copy()
    for i in range(0, len(x), 25000):
        q = wide(x[i : i + 25000])
        out[i : i + 25000] += (torch.cat([-torch.cdist(q, at), torch.ones_like(q[:, :1]), q - middle], 1) @ to).cpu().numpy()
    return out


class Seen:
    """The garment as it was when its pictures were drawn."""

    def __init__(self, name: str, look: dict | None = None) -> None:
        self.side, path = name[-1], folder(name, look) / "dots.npz"
        self.cut = bool(look and look.get("follows_cut"))
        # The paint of a whole look follows a plate that lies further out now. The first look keeps the reach that it was approved with.
        self.outward = bool(look and look.get("auto"))
        if not path.is_file():
            raise SystemExit(f"{path} is missing. Draw the pictures with `overpaint.py views` first.")
        with np.load(path) as z:
            self.pos, self.nor, self.part, self.names, self.skin = T(z["pos"]), T(z["nor"]), z["part"], [str(x) for x in z["names"]], z["skin"].astype(float)
            drawn = {str(x) for x in z["flush"]} if "flush" in z.files else set()
        self.n = len(self.pos)
        # The plates that lie flush in this look, and those that already did when the pictures were drawn.
        plates = flush.of(look) if look else {}
        self.raw, self.flat, self.drawn = self.part, flush.pairs(self.names, plates) if plates else {}, {p: w for p, w in plates.items() if p in drawn}
        self.part = flush.merged(self.part, self.flat)

    def carry(self, c: Canvas, values: torch.Tensor, sure: torch.Tensor) -> tuple[torch.Tensor, torch.Tensor]:
        """Brings values from the dots of then to the dots of now. The dots move along when the body has another shape now."""
        near, w, close = self.matches(c)
        return (values[near] * w[..., None]).sum(1), (sure[near] * w).sum(1) * close

    def matches(self, c: Canvas) -> tuple[torch.Tensor, torch.Tensor, torch.Tensor]:
        """For each dot of now the four nearest dots of then, how much each of them counts, and whether they are close enough.

        All looks of a garment have the same dots, and the search takes minutes for a woman's garment, so the last answer is kept."""
        import warp

        to = [x.cpu().numpy() for x in (c.pos, c.nor)]
        mark = hashlib.blake2b(" ".join([self.side, c.side, *self.names, "|", *c.names, *["cut"] * self.cut, *["outward"] * self.outward]).encode())
        for x in (self.pos.cpu().numpy(), self.nor.cpu().numpy(), self.part, self.skin, *to, c.part.cpu().numpy()):
            mark.update(np.ascontiguousarray(x))
        if KEPT.get("mark") == mark.digest():
            return KEPT["found"]

        pos, skin = self.pos.cpu().numpy().astype(float), onto_body.skin(c.side).v
        if len(skin) != len(self.skin):
            raise SystemExit("The new body has other points than the body in the paintings, so the paint cannot follow it.")
        if np.abs(skin - self.skin).max() > 1e-5:
            a = warp.anchors_near(self.skin, pos[:: max(1, len(pos) // 20000)], 1800)
            w = warp.Warp(self.skin[a], soft=4e-3)
            pos = moved(w, pos, skin[a] - self.skin[a])
        # A dot belongs to the same part, lies at the same place and looks the same way.
        now = {n: k for k, n in enumerate(c.names)}
        part = np.array([now.get(n, -9) for n in self.names] + [-1])[self.part]
        reach = 0.008
        if self.side != c.side:
            goal, reach = (c.pos.cpu().numpy().astype(float), c.part.cpu().numpy()), 0.024
            pos = onto_parts(pos, part, *goal, self.cut)
            if self.cut:
                still = onto_parts(self.pos.cpu().numpy().astype(float), part, *goal, True)
                pos = bent(closer(still, pos, part, *goal), self.nor.cpu().numpy(), part, *to, goal[1])
        key = lambda x, n, k: np.c_[x, 0.004 * n, 0.5 * k]  # noqa: E731
        tree = core.B.cKDTree(key(pos, self.nor.cpu().numpy(), part))
        outward = self.outward and self.side == c.side
        far, near = tree.query(key(*to, c.part.cpu().numpy()), k=4, workers=-1, distance_upper_bound=OUTWARD * reach if outward else reach)
        gone = np.minimum(far[:, 0], 1.0)
        if outward:
            # When a plate was made thicker or was laid further out, each place still has the same paint. So the way straight out counts
            # only a part. Otherwise the painting of the other body gets mixed in, and it has its lines a little beside ours.
            found = np.nonzero(np.isfinite(far[:, 0]))[0]
            first = near[found, 0]
            straight = ((to[0][found] - pos[first]) * self.nor.cpu().numpy()[first]).sum(1)
            gone[found] = np.sqrt((gone[found] ** 2 - (1 - OUTWARD**-2) * straight**2).clip(0))
        # A place without a dot inside of the reach has an endless distance, and it counts nothing. A dot that finds none at all gets no paint.
        # It would else take everything from the last dot of the list, because that is the number that the search gives for a missing one.
        near, w = T(near.clip(0, len(pos) - 1), torch.long), T(np.where(np.isfinite(far), 1 / (np.minimum(far, 1e6) + 1e-5) ** 2, 0.0))
        w = w / w.sum(1, keepdim=True).clamp_min(1e-12)
        KEPT.update(mark=mark.digest(), found=(near, w, ramp(T(gone), reach, reach / 2)))
        return KEPT["found"]


def onto_parts(x: np.ndarray, part: np.ndarray, goal: np.ndarray, goal_part: np.ndarray, cut: bool = False, count: int = 4000) -> np.ndarray:
    """Moves, turns and stretches the dots of each part until they lie on the same part of the other garment.

    The plates of the man and of the woman have the same outline, but not exactly the same size and place. After this step their edges
    lie on each other, and so do the painted lines beside them. With `cut` a dot that lies more than three times as far from the other
    garment as the usual dot counts nothing, because the other garment may lack that piece of cloth (`"follows_cut"`)."""
    rng, out = np.random.default_rng(3), x.copy()
    for k in np.intersect1d(part, goal_part):
        if k < 0:                       # the suit follows the body
            continue
        mine = np.nonzero(part == k)[0]
        a, b = (q[rng.permutation(len(q))[:count]] for q in (x[mine], goal[goal_part == k]))
        if min(len(a), len(b)) < 200:
            continue
        middle, there = a.mean(0), core.B.cKDTree(b)
        p, m = np.c_[a - middle, np.ones(len(a))], np.r_[np.eye(3), middle[None]]
        firm = np.diag([*(0.15 * (p[:, :3] ** 2).sum(0).mean() * np.ones(3)), 1e-3 * len(a)])       # keeps thin plates from turning over
        for _ in range(40):
            y = p @ m
            far1, i = there.query(y)
            far2, j = core.B.cKDTree(y).query(b)
            use1, use2 = far1 <= min(np.quantile(far1, 0.95), 3 * np.median(far1) if cut else np.inf), far2 <= np.quantile(far2, 0.95)
            q, to = np.r_[p[use1], p[j[use2]]], np.r_[b[i[use1]], b[use2]]
            m = np.linalg.solve(q.T @ q + firm, q.T @ to + firm @ np.r_[np.eye(3), middle[None]])
        out[mine] = np.c_[x[mine] - middle, np.ones(len(mine))] @ m
    return out


def closer(still: np.ndarray, moved_: np.ndarray, part: np.ndarray, goal: np.ndarray, goal_part: np.ndarray) -> np.ndarray:
    """Takes for each part the start that lies closer to the other garment: where it was, or where the skin of the other body took it.

    A sleeve follows the arm. A wide skirt does not follow the knee, and its hem has the same height above the ground on both bodies."""
    out = moved_.copy()
    for k in np.intersect1d(part, goal_part):
        mine, there = part == k, goal[goal_part == k]
        if k >= 0 and mine.any():
            few = there[:: len(there) // 20000 + 1]
            a, b = (np.quantile(core.B.cKDTree(q[mine][:: int(mine.sum()) // 200000 + 1]).query(few, workers=-1)[0], 0.95) for q in (still, moved_))
            if a < b:
                out[mine] = still[mine]
    return out


def bent(x: np.ndarray, nor: np.ndarray, part: np.ndarray, goal: np.ndarray, goal_nor: np.ndarray, goal_part: np.ndarray) -> np.ndarray:
    """Bends each part softly after `onto_parts`, until it reaches all edges of the same part of the other garment.

    One stretch for a whole part cannot turn a straight skirt into a wide one. Then the lowest dots of the skirt lie above the other hem, and
    everything below them shows the same dot again and again. Here 1000 knots move the cloth. The surface decides only how far a knot moves in
    or out. It moves along the cloth only toward places that no dot reaches. The knots first move together over 20 cm, then over 10 and 5 cm,
    and a weak spring holds each of them where it was."""
    tree_of, out = core.B.cKDTree, x.copy()
    facing = lambda p, n: np.c_[p, 0.02 * n]  # noqa: E731
    for k in np.intersect1d(part, goal_part):
        mine, there = np.nonzero(part == k)[0], np.nonzero(goal_part == k)[0]
        if k < 0 or min(len(mine), len(there)) < 200:
            continue
        rng = np.random.default_rng(3)
        a, b = (np.sort(rng.permutation(q)[:120000]) for q in (mine, there))
        goal_tree = tree_of(facing(goal[b], goal_nor[b]))
        if np.quantile(tree_of(facing(x[a], nor[a])).query(facing(goal[b][::10], goal_nor[b][::10]), workers=-1)[0], 0.95) < 0.01:
            continue                    # this part already lies on the other one
        knot = x[np.sort(rng.permutation(a)[:1000])]
        moves, home = np.zeros((len(knot), 3)), tree_of(knot)

        def held(at: np.ndarray, home=home, few=min(12, len(knot))) -> tuple[np.ndarray, np.ndarray]:
            far, j = home.query(at, k=few, workers=-1)
            w = np.exp(-((far / (far[:, -1:] * 0.5 + 1e-6)) ** 2))
            return j, (w / w.sum(1, keepdims=True))[..., None]

        ours, theirs = (np.sort(rng.permutation(len(q))[:5000]) for q in (a, b))
        knots, share = held(x[a])
        for wide in [0.2] * 6 + [0.1] * 6 + [0.05] * 6:
            now = x[a] + (moves[knots] * share).sum(1)
            i = goal_tree.query(facing(now[ours], nor[a][ours]), workers=-1)[1]
            j = tree_of(facing(now, nor[a])).query(facing(goal[b][theirs], goal_nor[b][theirs]), workers=-1)[1]
            at, n = x[a][np.r_[ours, j]], nor[a][np.r_[ours, j]].astype(float)
            d, open_ = np.r_[goal[b][i] - now[ours], goal[b][theirs] - now[j]], np.arange(len(at)) >= len(ours)
            far = np.linalg.norm(d, axis=1)
            use = far < np.where(open_, 0.08, min(0.08, 3 * np.median(far[~open_])))
            at, n, d, open_ = at[use], n[use], d[use], open_[use]
            along = d - (d * n).sum(1, keepdims=True) * n
            long = np.linalg.norm(along, axis=1)
            along = along / np.maximum(long, 1e-9)[:, None] * np.sqrt(open_ * ((long - 0.004) / 0.006).clip(0, 1))[:, None]
            say_so = n[:, :, None] * n[:, None] + along[:, :, None] * along[:, None]
            near = np.exp(-((knot**2).sum(1)[:, None] + (at**2).sum(1) - 2 * knot @ at.T) / (2 * wide**2))
            all_ = near.sum(1)[:, None]
            left = (near @ say_so.reshape(-1, 9)).reshape(-1, 3, 3) + 0.02 * all_[..., None] * np.eye(3)
            moves += 0.8 * np.linalg.solve(left, (near @ (say_so @ d[..., None])[..., 0] - 0.01 * all_ * moves)[..., None])[..., 0]
        for i in range(0, len(mine), 200000):
            knots, share = held(x[mine[i : i + 200000]])
            out[mine[i : i + 200000]] += (moves[knots] * share).sum(1)
    return out


def lined_up(was: np.ndarray, now: np.ndarray) -> np.ndarray:
    """The painted picture with its edges moved back to where they were.

    A painter mostly keeps the edges where they are. So a move counts only at our own edges, and only where the way there and the way
    back agree. Everywhere else the painting stays. Without this rule painted dirt pulled the plates by several dots."""
    grey = lambda a: cv2.createCLAHE(3.0, (8, 8)).apply(cv2.cvtColor(a, cv2.COLOR_RGB2GRAY))  # noqa: E731
    a, b, find = grey(was), grey(now), cv2.DISOpticalFlow_create(cv2.DISOPTICAL_FLOW_PRESET_MEDIUM)
    flow, home = find.calc(a, b, None), find.calc(b, a, None)
    y, x = np.mgrid[: was.shape[0], : was.shape[1]].astype(np.float32)
    wrong = np.linalg.norm(flow + cv2.remap(home, x + flow[..., 0], y + flow[..., 1], cv2.INTER_LINEAR, borderMode=cv2.BORDER_REPLICATE), axis=2)
    soft = cv2.GaussianBlur(was.astype(np.float32).mean(2), (0, 0), 1.2)
    slope = np.hypot(cv2.Sobel(soft, cv2.CV_32F, 1, 0, scale=0.125), cv2.Sobel(soft, cv2.CV_32F, 0, 1, scale=0.125))
    sure = (np.exp(-(wrong**2)) * np.clip((slope - 3) / 8, 0, 1) * (np.abs(flow).max(2) < SHIFT)).astype(np.float32)
    wide = lambda q: cv2.GaussianBlur(q, (0, 0), 20)  # noqa: E731
    flow = wide(flow * sure[..., None]) / (wide(sure) + 0.05)[..., None]
    out = cv2.remap(now, x + flow[..., 0], y + flow[..., 1], cv2.INTER_CUBIC, borderMode=cv2.BORDER_REPLICATE)
    lines = lambda a: cv2.Canny(cv2.GaussianBlur(cv2.cvtColor(a, cv2.COLOR_RGB2GRAY), (0, 0), 1.2), 18, 45) > 0  # noqa: E731
    far = cv2.distanceTransform((~lines(out)).astype(np.uint8), cv2.DIST_L2, 5)[lines(was)]
    say(f"    the painting was moved by {np.abs(flow).max():.1f} dots at most. {100 * (far <= 1).mean():.0f} % of our edges are within 1 dot of a painted edge")
    return out


def light_of(a: np.ndarray) -> np.ndarray:
    """How bright the surface was, before `render.py` squeezed its light into the steps of a screen."""
    y = np.minimum((a.astype(np.float32) / 255) ** 2.2, 0.985)
    a, b = 2.43 * y - 2.51, 0.59 * y - 0.03
    return (-b - np.sqrt(np.maximum(b * b - 0.56 * a * y, 0))) / (2 * a) + 0.004


def diffuse(nor: torch.Tensor) -> torch.Tensor:
    """How much light a matt white surface sends out in our pictures, for each normal. The numbers are the lamps of `render.py`."""
    lamps = ((0.6, 0.75, 0.55), (2.6, 2.5, 2.35), (2.6, 2.5, 2.3)), ((-0.85, 0.35, 0.25), (0.55, 0.62, 0.75), (1.1, 1.3, 1.6)), ((-0.2, 0.5, -0.9), (1.0, 0.95, 0.9), (1.3, 1.2, 1.1))
    up = ((nor[:, 1:2] + 1.25) / 2.6).clamp(0, 1)
    up = up * up * (3 - 2 * up)
    sky, out = T((0.10, 0.095, 0.09)) * (1 - up) + T((0.42, 0.44, 0.48)) * up, 0
    for at, strength, glow in lamps:
        x = (nor @ T(np.array(at) / np.linalg.norm(at)))[:, None]
        sky = sky + T(glow) * torch.exp(3 * (x - 1)) * 0.35
        out = out + 0.96 / np.pi * T(strength) * x.clamp_min(0)
    return (out + 0.55 * 0.85 * sky) * GAIN


def change(was: np.ndarray, now: np.ndarray, wide: float, whole_look: bool = False) -> tuple:
    """The painted detail as the logarithm of a factor on each colour, the same with the broad changes, where the garment is, and for a whole
    look also how much more light comes from each place, and where our own lines are. The factor alone is wrong on dark paint, because most of the light there is shine."""
    lin = light_of if whole_look else lambda a: (a.astype(np.float32) / 255) ** 2.2 + 0.004  # noqa: E731
    seen = (np.abs(was.astype(int) - 128).max(2) > 2).astype(np.float32)
    seen = cv2.erode(seen, np.ones((5, 5)))
    then, new = lin(was), lin(now)
    before = np.log(then)
    d = np.log(new) - before
    more = new - then
    more = np.sign(more) * np.maximum(np.abs(more) - np.where(more > 0, *GLOSS) * then, 0)
    # A painted line is never at exactly the same dot as ours. On our own lines the change of their surroundings counts.
    slope = np.hypot(*(cv2.Sobel(before.mean(2), cv2.CV_32F, *k, ksize=3, scale=0.25) for k in ((1, 0), (0, 1))))
    line = np.clip((cv2.dilate(slope, np.ones((3, 3))) - 0.10) / 0.15, 0, 1) * seen
    free = np.maximum(seen * (1 - line), 1e-4)
    around = cv2.GaussianBlur(d * free[..., None], (0, 0), 4) / np.maximum(cv2.GaussianBlur(free, (0, 0), 4), 1e-4)[..., None]
    d += OURS * line[..., None] * (around - d)
    more *= 1 - OURS * line[..., None]
    soft = lambda a: cv2.GaussianBlur(a, (0, 0), BROAD / wide * was.shape[1] / 2.5)  # noqa: E731
    whole = np.clip(d, -2 * STRONG, 2 * STRONG) if whole_look else np.clip(d, -STRONG, STRONG)
    d = d - soft(d * seen[..., None]) / np.maximum(soft(seen), 1e-3)[..., None]
    # Colours change less than the brightness. A painter likes to change the hue of the light.
    grey = d.mean(2, keepdims=True)
    return np.clip(grey + 0.5 * (d - grey), -STRONG, STRONG), whole, seen, more, line


def gather(name: str, look: dict | None, auto: bool) -> tuple:
    """Reads the painted pictures: the garment as the painter saw it, and for its dots the fine change, the whole change and how sure it is.

    For a whole look the whole change has thirteen numbers. The first three are the factor, and the next three are added to the colour of the
    paint. The next six are the light from the surface below the painting and from the painting itself. The last one tells where our own
    lines are."""
    from render import camera

    c, at_home = Seen(name, look), folder(name, look)
    total, broad, light, both, sharp, weight = (torch.zeros(c.n, *k, device=DEV) for k in ((3,), (3,), (3,), (10 if c.flat else 7,), (), ()))
    lost = unpainted_plates(c, name, look, at_home) if c.flat else {}
    done, most, inner = [], torch.zeros(c.n, device=DEV), torch.zeros(c.n, device=DEV)
    for k, tiles in PLACES.items():
        path = at_home / f"{k}_painted.png"
        if not path.is_file():
            continue
        was = np.asarray(Image.open(at_home / f"{k}.png").convert("RGB"))
        now = Image.open(path).convert("RGB")
        if abs(now.width / now.height - 1) > 0.01:
            raise SystemExit(f"{path.name} is not square. The painter changed the frame.")
        big = max(SIZE, min(now.width, 2 * SIZE))
        was, now = (np.asarray(Image.fromarray(np.asarray(a)).resize((big, big), Image.LANCZOS)) for a in (was, now))
        part, now = big // len(tiles), lined_up(was, now)
        for i, p, mask, there in lost.get(k, []):
            if there is not None:
                now, cut = now.copy(), np.s_[:, i * part : (i + 1) * part]
                now[cut] = flush.fill(now[cut], was[cut], mask, there, sum(q[2] for q in lost[k] if q[0] == i))
        for i, (yaw, pitch, middle, wide) in enumerate(tiles):
            cut = np.s_[:, i * part : (i + 1) * part]
            d, whole, seen, more, line = change(was[cut], now[cut], wide, auto)
            m, eye = camera(yaw, pitch, middle, wide, part / big)
            q = torch.cat([c.pos, torch.ones(c.n, 1, device=DEV)], 1) @ T(m).T
            x, y = (q[:, 0] * 0.5 + 0.5) * part, (0.5 - q[:, 1] * 0.5) * big
            inside = (x > 2) & (x < part - 3) & (y > 2) & (y < big - 3)
            # The nearest thing in each small square of the picture hides everything behind it.
            cell, row = 3, part // 3 + 1
            at = (y / cell).long().clamp(0, big // cell) * row + (x / cell).long().clamp(0, row - 1)
            near = torch.full(((big // cell + 1) * row,), 9.0, device=DEV)
            near.scatter_reduce_(0, at, q[:, 2], "amin")
            face = (c.nor @ T(eye)).clamp_min(0)
            free = ramp((q[:, 2] - near[at]) * 4, 0.012, 0.005)
            if auto:
                # A plate lies only a few millimetres above the leather. Without this step the hidden leather takes the colour of the plate, and
                # `go_on` brings that colour out again beside the plate.
                top = torch.full_like(near, -9).scatter_reduce_(0, at, torch.where(q[:, 2] <= near[at], T(c.part), -9.0), "amax")
                free = free * torch.where(top[at] == T(c.part), 1.0, ramp((q[:, 2] - near[at]) * 4, COVERED[1], COVERED[0]))
            grid = torch.stack([x / part * 2 - 1, y / big * 2 - 1], 1)[None, None]
            take = lambda a, grid=grid: torch.nn.functional.grid_sample(T(a).permute(2, 0, 1)[None], grid, mode="bicubic", align_corners=False)[0, :, 0].T  # noqa: E731
            # A picture that looks straight at the surface counts more.
            border = torch.minimum(torch.minimum(x, part - x), torch.minimum(y, big - y)) * wide / part
            w = inside * free * ramp(face, *STEEP[auto]) * face**3 * take(seen[..., None])[:, 0].clamp(0, 1) * (border / FADE).clamp(0, 1)
            for j, p, mask, there in lost.get(k, []):
                if j == i and there is None:
                    # The mask can lie on something in front of the plate, such as the chest in front of the back.
                    w = w * (1 - T(c.part == c.flat[p]) * take(cv2.dilate(mask, np.ones((9, 9), np.uint8)).astype(np.float32)[..., None])[:, 0].clamp(0, 1))
            # Two paintings never agree on a scratch. Almost everywhere only one of them counts, so nothing gets blurred.
            total += take(d) * w[:, None] ** SHARP
            broad += take(whole) * w[:, None] ** SHARP
            light += take(more) * w[:, None] ** SHARP
            if auto:
                both += take(np.concatenate([*(cv2.GaussianBlur(light_of(a[cut]), (0, 0), 1.2) for a in (was, now)), line[..., None], *([light_of(now[cut])] if c.flat else [])], 2)) * w[:, None] ** SHARP
            sharp += w**SHARP
            weight += w
            # The upper and the lower pictures meet on the thighs. When one of them is missing, the suit fades out there over a longer way.
            much = ramp(w, *ENOUGH[auto])
            most = torch.maximum(most, much)
            inner = torch.maximum(inner, much * ramp((big - y if k.endswith("top") else y) * wide / part, 0.0, GO_OUT))
        done.append(k)
    if not done:
        raise SystemExit(f"There are no painted pictures in {at_home}.")
    sharp = sharp.clamp_min(1e-12)[:, None]
    white = diffuse(c.nor).clamp_min(0.25)
    broad = torch.cat([broad / sharp, light / sharp / white, both[:, :3] / sharp / white, both[:, 3:6] / sharp / white, both[:, 6:7] / sharp, *([both[:, 7:] / sharp / white] if c.flat else [])], 1) if auto else broad / sharp
    sure = ramp(weight, *ENOUGH[auto])
    if auto:
        sure = sure * torch.where(T(c.part < 0, torch.bool), inner / most.clamp_min(1e-6), 1.0)
    return c, total / sharp, broad, sure, done


def unpainted_plates(c: Seen, name: str, look: dict, at_home) -> dict:
    """The flush plates that the painter left as they were in the picture below: for each picture the view, the plate, its mask, and the original
    from the same place in the view that shows the plate best. In the other views there is None, and the plate and its border count nothing there."""
    from render import camera, renderer

    views, out, d = {}, {}, maps.look_of(canvas_of(name).o, look["name"])
    for k, tiles in PLACES.items():
        path = at_home / f"{k}_painted.png"
        if not path.is_file():
            continue
        big = max(SIZE, min(Image.open(path).width, 2 * SIZE))
        for i, (yaw, pitch, middle, wide) in enumerate(tiles):
            part = big // len(tiles)
            m, eye = camera(yaw, pitch, middle, wide, part / big)
            for p in c.flat:
                if c.names[p] in c.drawn or c.names[p][:-2] in c.drawn:
                    continue
                mine = T(c.raw == p, torch.bool) & (c.nor @ T(eye) > 0.05)
                q = torch.cat([c.pos[mine], torch.ones(int(mine.sum()), 1, device=DEV)], 1) @ T(m).T
                x, y = (((q[:, 0] * 0.5 + 0.5) * part).long(), ((0.5 - q[:, 1] * 0.5) * big).long())
                on = ((x >= 0) & (x < part) & (y >= 0) & (y < big)).cpu().numpy()
                mask = np.zeros((big, part), np.uint8)
                mask[y.cpu().numpy()[on], x.cpu().numpy()[on]] = 1
                mask = cv2.morphologyEx(mask, cv2.MORPH_CLOSE, np.ones((5, 5), np.uint8))
                if mask.sum() > 40:
                    views.setdefault(p, []).append((int(mask.sum()), k, i, mask, (yaw, pitch, middle, wide), (part, big)))
    for p, seen in views.items():
        _, k, i, mask, view, size = max(seen, key=lambda x: x[0])
        was, now = (np.asarray(Image.open(at_home / f"{k}{e}.png").convert("RGB").resize((size[1], size[1]), Image.LANCZOS))[:, i * size[0] : (i + 1) * size[0]] for e in ("", "_painted"))
        named = {c.names[p], c.names[p][:-2]} & {*look.get("take_original", {}).get(look["name"], [])}
        if not named and not flush.left_out(now, was, mask):
            continue
        say(f"    {c.names[p]}: {'the outfit file takes this plate from the original' if named else 'the painter left this plate as it was, so the original counts there'}")
        m = original(canvas_of(name).o, c.side, d["texture"], d.get("game"))
        m.plain = True
        there = renderer().look([m], *view, size, ground=(0.5, 0.5, 0.5))
        for _, k_, i_, mask_, _, _ in seen:
            out.setdefault(k_, []).append((i_, p, mask_, there if (k_, i_) == (k, i) else None))
    return out


def shine_kept(c: Seen, shine: torch.Tensor, new: torch.Tensor, zone: torch.Tensor, sure: torch.Tensor) -> tuple[torch.Tensor, torch.Tensor]:
    """The highlight on each dot of the picture below, as a share of white paint, and how much of it the painter has kept, from 0 to 1.

    The lamps of our pictures put white highlights on the plates. A painter keeps them on a plain plate, but where the original has a sign or a
    pattern there is often only the pattern. The change from the picture below is then much too dark: the highlight counts as white paint that
    somebody has painted black. Both sides of a garment have the same pattern, and the lamps do not stand in the middle. So the
    difference between a place and the same place on the other side tells how much of the highlight is left. On a garment with two different sides
    the darkest dots of the neighbourhood tell the most that can be left."""
    usual = torch.zeros(c.n, device=DEV)
    for k in zone.unique().tolist():
        mine = (zone == k) & (sure > 0.6)
        if int(mine.sum()) > 200:
            usual[zone == k] = torch.quantile(shine[mine][:: int(mine.sum()) // 200000 + 1], 0.1)
    # A whole field that is lighter than its plain colour had another colour when the picture was drawn (`older`), and no highlight.
    high = (shine - torch.maximum(usual, T(HIGHLIGHT))).clamp_min(0) * T(c.part >= 0)
    kept = torch.ones(c.n, device=DEV)
    pos, nor = c.pos.cpu().numpy().astype(float), c.nor.cpu().numpy().astype(float)
    # The streaks of a scratched highlight look like our own lines, so lines count here too.
    clear = ((sure > 0.6) & T(c.part >= 0, torch.bool)).cpu().numpy()
    grey, h = new.mean(1).cpu().numpy(), high.cpu().numpy()
    bright = np.nonzero(h > 0.02)[0]
    if len(bright) < 200:
        return high, kept
    look_at = bright[clear[bright]]
    look_at = look_at[:: len(look_at) // 60000 + 1]
    there = np.nonzero(clear)[0]
    flip = np.array([-1, 1, 1])
    far, i = core.B.cKDTree(np.c_[pos[there], 0.02 * nor[there]]).query(np.c_[pos[look_at] * flip, 0.02 * nor[look_at] * flip], k=4, workers=-1)
    w = 1 / (far + 5e-4) ** 2
    w /= w.sum(1, keepdims=True)
    twin = far[:, 0] < 0.004
    dh, dn = h[look_at] - (h[there[i]] * w).sum(1), grey[look_at] - (grey[there[i]] * w).sum(1)
    both, twin = twin, twin & (np.abs(dh) > 0.02)
    # The most that can be left at a dot, because no paint is darker than black.
    most = ((new.min(1).values - shine + high + 0.01) / high.clamp_min(0.02)).clamp(0, 1).cpu().numpy()[look_at]
    whole = float((dh * dn)[twin].sum() / (dh**2)[twin].sum()) if twin.sum() > 500 else 1.0
    whole = float(np.clip(whole, 0, 1))
    tree = core.B.cKDTree(pos[look_at])
    some = look_at[:: len(look_at) // 20000 + 1]
    d, j = tree.query(pos[some], k=min(240, len(look_at)), workers=-1)
    g = np.exp(-0.5 * (d / LOCAL) ** 2)
    a, b = (g * twin[j] * dh[j] * dn[j]).sum(1) / g.sum(1), (g * twin[j] * dh[j] ** 2).sum(1) / g.sum(1)
    # A painter can also draw a highlight a little stronger.
    k = np.clip((a + DOUBT * whole) / (b + DOUBT), 0, MORE)
    # Where the two sides tell nothing, the darkest dots around decide.
    k = k - DOUBT / (b + DOUBT) * (k - np.quantile(np.where(d < 2 * AROUND, most[j], 1.0), 0.1, axis=1)).clip(0)
    # When both sides have a highlight, what is brighter here than over there is light too.
    extra = (g * both[j] * dn[j]).sum(1) / ((g * both[j] * h[look_at][j]).sum(1) + 0.02 * g.sum(1))
    k = np.maximum(k, extra.clip(0, MORE))
    d, j = core.B.cKDTree(pos[some]).query(pos[bright], k=8, workers=-1)
    w = 1 / (d + 0.002) ** 2
    kept[T(bright, torch.long)] = T((k[j] * w).sum(1) / w.sum(1))
    say(f"    highlights on {100 * len(bright) / c.n:.0f} % of the dots: the painter kept {100 * whole:.0f} % of their light, and at most places between {100 * np.quantile(k, 0.1):.0f} and {100 * np.quantile(k, 0.9):.0f} %")
    return high, kept


def painted_over(look: dict) -> bool:
    """Whether `"shine_painted_over"` counts for a look. The field is true for all looks of an outfit, or it lists their names."""
    said = look.get("shine_painted_over", False)
    return look["name"] in said if isinstance(said, list) else said


def without_shine(name: str, c: Seen, look: dict, broad: torch.Tensor, below: torch.Tensor, zone: torch.Tensor, sure: torch.Tensor) -> tuple[torch.Tensor, torch.Tensor | None]:
    """The numbers of `gather` as if the highlights that the painter left out had never been in the picture below. For flush plates also the painted
    colour without any shine. `below` is the plain colour that the garment had in that picture."""
    broad, first, line = broad.clone(), broad, broad[:, 12]
    shine, nor = (broad[:, 6:9] - below).min(1).values.clamp_min(0), c.nor
    # `canvas_of` would wipe the plain colour that `plain` has just painted, and `laid` still needs it.
    slopes = [(T(i, torch.long), T(flat, torch.long), T(w), edge) for i, flat, w, edge in flush.slopes(c.pos.cpu().numpy().astype(float), c.nor.cpu().numpy(), c.raw, c.flat, flush.edges(c.names, HOME[name].parts, c.flat))] if c.flat else []
    if slopes:
        nor = nor.clone()
        for i, flat, w, _ in slopes:
            shine[i], nor[i] = (shine[flat] * w).sum(1), unit((c.nor[flat] * w[..., None]).sum(1))
    high, kept = shine_kept(c, shine, broad[:, 9:12], zone, sure) if painted_over(look) else (torch.zeros_like(shine), torch.ones_like(shine))
    gone = ((1 - kept) * high)[:, None]
    less = (broad[:, 6:9] - gone).clamp_min(0)
    broad[:, :3] += torch.log((broad[:, 6:9] + 0.004) / (less + 0.004))
    broad[:, 3:6] += gone * (1 - OURS * line[:, None])
    broad[:, 6:9] = less
    if not c.flat:
        return broad, None
    left = shine[:, None] - gone
    white = diffuse(c.nor).clamp_min(0.25) / diffuse(nor).clamp_min(0.25)
    paint = first[:, 13:16] * white - left
    # A painter may make the shine that is left a little lighter or darker without a new colour.
    far = paint - below
    calm = below + far.sign() * (far.abs() - torch.where(far > 0, *GLOSS) * left).clamp_min(0)
    for i, flat, w, edge in slopes:
        # The slope of the raised plate is a bright or a dark line in the picture below. Where the painter kept this line, it goes away here.
        same = ramp(torch.log((first[i, 9:12] + 0.004) / (first[i, 6:9] + 0.004)).abs().max(1).values, 0.35, 0.15)[:, None]
        calm[i] = paint[i] - same * (first[i, 6:9] * white[i] - below[i] - shine[i, None])
        # Other such lines the painter has drawn anew, darker or in another colour. A line of the original crosses the edge somewhere. So what
        # stays the same along the edge comes from the edge, and it goes away too.
        n = i.cpu().numpy()
        some, like = (T(x, torch.long) for x in flush.along(c.pos.cpu().numpy()[n].astype(float), c.raw[n], edge))
        over = torch.log((calm[i].clamp_min(0) + 0.01) / ((calm[flat].clamp_min(0) * w[..., None]).sum(1) + 0.01))
        grey = over.mean(1)
        there = grey[some]
        usual = torch.cat([there[x].median(1).values for x in like.split(200000)])
        share = (usual * grey / (grey**2 + 1e-4)).clamp(0, 1)          # goes at most as far as the colour of the flat dots around
        calm[i] = (calm[i].clamp_min(0) + 0.01) * torch.exp(-over * (share * T(edge[2]))[:, None]) - 0.01
    return broad, calm.clamp(0, 0.85)


def go_on(c: Seen, whole: torch.Tensor, sure: torch.Tensor, even: bool = False) -> tuple[torch.Tensor, torch.Tensor]:
    """Continues the painting of each plate into the places that no picture shows, such as the inner side of a shin.

    The plain colour of the look would leave a hard border there. So the pattern goes on behind the last place that is known, turned
    around like a cloth that is folded back. That keeps its lines, its dirt and its colour without a step.

    The painter also paints soft shadows on wide clothes. A shadow from the middle of a sleeve would then lie at its cuff as a patch with hard
    borders. With `"goes_on": "evenly"` in the first look of an outfit only the fine pattern goes on in this way. The broad light and dark goes
    on from the border of the picture, without any step. Then only places that face the same way are neighbours. The inner side of a sleeve lies
    a few millimetres behind the outer side, and in the pictures it is almost black."""
    pos, part = c.pos.cpu().numpy().astype(float), c.part
    if even:
        pos = np.c_[pos, FACING * c.nor.cpu().numpy()]
    whole, sure = whole.clone(), sure.clone()
    known = (sure > 0.6).cpu().numpy()
    for k in np.unique(part[part >= 0]):
        have, open_ = np.nonzero((part == k) & known)[0], np.nonzero((part == k) & ~known)[0]
        if len(have) < 400 or not len(open_):
            continue
        tree = core.B.cKDTree(pos[have])
        far, i = tree.query(pos[open_], k=24, workers=-1)
        w = 1 / (far + 0.002) ** 2
        border = (pos[have[i]] * w[..., None]).sum(1) / w.sum(1, keepdims=True)
        there = T(have[tree.query(2 * border - pos[open_], workers=-1)[1]], torch.long)
        i, s = T(open_, torch.long), ramp(T(far[:, 0]), GOES_ON, GOES_ON / 2)
        mine, new = sure[i, None], whole[there]
        if even:
            few = have[np.random.default_rng(k).permutation(len(have))[: max(400, len(have) // 40)]]          # enough places for what is broad
            local = core.B.cKDTree(pos[few])
            near, j = local.query(pos[few], k=min(200, len(few)), distance_upper_bound=EVEN, workers=-1)
            here, j = np.isfinite(near), np.minimum(j, len(few) - 1)
            broad = (whole[T(few, torch.long), :3].cpu().numpy()[j] * here[..., None]).sum(1) / here.sum(1, keepdims=True)

            def light(at: np.ndarray, count: int, soft: float) -> torch.Tensor:
                out = []
                for n in range(0, len(at), 200000):
                    d, j = local.query(at[n : n + 200000], k=min(count, len(few)), workers=-1)
                    w = 1 / (d + soft) ** 3
                    out.append((broad[j] * w[..., None]).sum(1) / w.sum(1, keepdims=True))
                return T(np.concatenate(out))

            # Right at the border the pattern is the painting itself, so nothing changes there and no step appears. Within a few centimetres
            # everything that is wider than the fine pattern then makes room for the even light.
            at = pos[there.cpu().numpy()]
            soft = light(at, 60, 0.02)
            new[:, :3] += light(pos[open_], 60, 0.02) - soft - ramp(T(far[:, :1]), 0.0, EVEN) * (light(at, 4, 0.002) - soft)
        whole[i] = whole[i] * mine + new * (1 - mine)
        sure[i] = torch.maximum(sure[i], s)
    return whole, sure


def plain(name: str, look: dict, c: Seen, then: bool = False) -> tuple[torch.Tensor, torch.Tensor]:
    """The colour that each dot of the pictures had before anybody painted on it, and the number of its part or stripe.

    The two bodies can have different fields of colour on the same plate. The man's chest plate has a stripe in the middle and the woman's has
    none. A factor that belongs to the dark stripe would make her plate glare there. With `then` the plates that lie flush now still have
    their own colour, unless they already were flush when the pictures were drawn."""
    d = canvas_of(name)
    l = maps.look_of(d.o, look["name"])
    if then:
        l = {**l, "flush": {look["name"]: {w: [p for p, g in c.drawn.items() if g == w] for w in c.drawn.values()}}}
    maps.paint(d, maps.clean(l))
    same = {n: k for k, n in enumerate(d.names)}
    part = np.array([same.get(n, -9) for n in c.names] + [-1])[flush.merged(c.raw, flush.pairs(c.names, c.drawn)) if then else c.part]
    tree = core.B.cKDTree(np.c_[d.pos.cpu().numpy(), 0.5 * d.part.cpu().numpy()])
    at, zone = T(tree.query(np.c_[c.pos.cpu().numpy(), 0.5 * part], workers=-1)[1], torch.long), d.part.long().clone()
    for k, (i, deep) in enumerate(d.zones.values()):
        zone[i[deep > 0]] = len(d.names) + k
    return d.base[at], zone[at]


def back(name: str, look: dict | None = None) -> None:
    if look and look.get("auto"):
        back_whole(name, look)
        return
    who = painter_of(name, look) or name
    c, detail, broad, sure, done = gather(who, look, False)
    now = canvas_of(name)
    # The light of a painting may differ, but over a whole part that does not matter. So its average colour is real.
    wide = broad - detail
    exposure = wide[sure > 0.8].mean(1).median()
    dirt = torch.zeros_like(wide)
    # Left and right get the same change, because a difference between them can only be light.
    pairs, tints = {}, {}
    for k in np.unique(c.part[c.part >= 0]):
        n = c.names[k]
        pairs.setdefault(n[:-2] if n[-2:] in ("_l", "_r") else n, []).append(int(k))
    for n, both in pairs.items():
        all_of = T(np.isin(c.part, both), torch.bool)
        mine = all_of & (sure > 0.8)
        if int(mine.sum()) > 400:
            tint = wide[mine].median(0).values
            light = tint.mean() - exposure
            tint = (TINT[0] * (tint - tint.mean()) + TINT[1 if light < 0 else 2] * light).clamp(-0.7, 0.7)
            tints |= {c.names[k]: tint.cpu().numpy() for k in both}
            if float(tint.abs().max()) > 0.12:
                say(f"    {n}: the colour changes by {', '.join(f'{100 * (float(t.exp()) - 1):+.0f} %' for t in tint)}")
        for k in both:
            one = T(c.part == k, torch.bool)
            if int((one & (sure > 0.8)).sum()) > 400:
                rest = wide[one] - wide[one & (sure > 0.8)].median(0).values
                dark = -torch.relu(-rest.mean(1) - 0.04)
                dirt[one] = (dark[:, None] + (rest - rest.mean(1, keepdim=True)) * ramp(-dark, 0.0, 0.1)[:, None]).clamp(-1.2, 0.3)
    both, sure = c.carry(now, torch.cat([detail, dirt], 1), sure)
    out, dirt = both[:, :3], both[:, 3:]
    out = out * sure[:, None]
    img, broad, known = (now.image(x).cpu().numpy() for x in (out, dirt * sure[:, None], sure[:, None]))
    save(BUILD / name / "detail.npz", detail=maps.spread(img, now.seen).astype(np.float16), sure=maps.spread(known, now.seen).astype(np.float16), dirt=maps.spread(broad, now.seen).astype(np.float16),
         tinted=np.array(list(tints)), tints=np.array(list(tints.values())).reshape(-1, 3))
    say(f"{name}: {len(done)} paintings of {who} cover {100 * float((sure > 0.5).float().mean()):.0f} % of the texture, change {float(out.abs().mean()):.3f}")


def back_whole(name: str, look: dict) -> None:
    """Brings the paintings of a look from `looks.py` onto a garment. Where its own paintings show nothing, those of the other body count."""
    now, whole, sure = canvas_of(name), None, None
    now.flush(look)
    for who in (n for n in (name, name[:-1] + {"m": "f", "f": "m"}[name[-1]]) if any(folder(n, look).glob("*_painted.png"))):
        a, b = laid(now, name, look, who)
        if whole is None:
            whole, sure = a, b
        else:
            w = (1 - sure) * b
            whole, sure = (whole * sure[:, None] + a * w[:, None]) / (sure + w).clamp_min(1e-6)[:, None], torch.maximum(sure, b)
    whole, known = (maps.spread(now.image(x).cpu().numpy(), now.seen).astype(np.float16) for x in (whole, sure[:, None]))
    # Most of the sixteen numbers are the same over whole plates, so the packed file is a third as large.
    save(detail_file(name, look), True, whole=whole, sure=known)
    say(f"{name}, {look['name']}: {100 * float((sure > 0.5).float().mean()):.0f} % of the texture take their colour from the paintings")


def laid(now: Canvas, name: str, look: dict, who: str) -> tuple[torch.Tensor, torch.Tensor]:
    """The paintings of one body on the dots of a garment: sixteen numbers for each dot, as `lay_whole` reads them, and how sure they are."""
    c, _, broad, sure, done = gather(who, look, True)
    shown = 100 * float((sure > 0.5).float().mean())
    then, fields = plain(who, look, c, True) if c.flat else (None, None)
    under, zone = plain(who, look, c)
    if c.flat or painted_over(look):
        broad, paint = without_shine(who, c, look, broad, *((then, fields) if c.flat else (under, zone)), sure)
    if look.get("drawn_as_now"):
        # The colours are those of the pictures, so nobody has to guess them from the light in there. The factor alone tells what is new.
        older_, hue = torch.zeros_like(under), another_hue(zone, under * torch.exp(broad[:, :3]), under, sure)
    else:
        older_, hue = older(zone, broad[:, 6:9], under, sure), another_hue(zone, broad[:, 9:12], under, sure)
    for k in np.unique(c.part[c.part >= 0]):
        mine = T(c.part == k, torch.bool) & (sure > 0.5)
        much = float((older_[mine].abs().max(1).values > 0.3).float().mean()) if int(mine.sum()) > 200 else 0
        if much > 0.03:
            say(f"    {c.names[k]}: {100 * much:.0f} % had another colour when the pictures were drawn")
    if bool(hue.any()):
        say(f"    fields that take another hue from the painting: {', '.join(sorted({zone_names(who)[k] for k in zone[hue.abs().max(1).values > 0].unique().tolist()}))}")
    if c.flat:
        # The picture below still had raised plates of another colour here. So the painting counts as a colour on the plain colour of now.
        mine = T(np.isin(c.part, list(c.flat.values())), torch.bool)
        broad[mine, :3], broad[mine, 3:6] = off(paint, under)[mine], (paint - under)[mine]
        older_[mine], hue[mine], broad[mine, 12] = 0, 0, 0
    broad, sure = go_on(c, torch.cat([broad[:, :6], older_, broad[:, 12:13]], 1), sure, look.get("goes_on") == "evenly")
    broad, sure = c.carry(now, torch.cat([broad, hue, under], 1), sure)
    # On our own lines the painted change came from their surroundings (`change`), so the old colour comes from there too. Otherwise a seam
    # that was yellow in the picture stays yellow, although the painter has painted it red.
    line, broad = broad[:, 9].clamp(0, 1), torch.cat([broad[:, :9], broad[:, 10:]], 1)
    near, changed = now.blur(1 - line, 0.003).clamp_min(1e-4), ramp(broad[:, 6:9].abs().max(1).values, 0.1, 0.3)
    for k in range(3, 9):
        around = now.blur(broad[:, k] * (1 - line), 0.003) / near
        # `change` has already taken the light of the painting away on these lines. It comes back only where the old colour goes away.
        broad[:, k] += OURS * line * (around * changed if k < 6 else around - broad[:, k])
    if who == name:
        broad[:, -3:] = now.base        # `plain` has just painted this canvas. Its borders between two colours are sharper than carried ones.
    say(f"{name}, {look['name']}: {len(done)} paintings of {who} show {shown:.0f} % of its texture")
    return broad, sure


def zone_names(name: str) -> dict:
    d = HOME[name]
    return dict(enumerate([*d.names, *d.zones])) | {-1: "suit"}


def older(zone: torch.Tensor, below: torch.Tensor, now: torch.Tensor, sure: torch.Tensor) -> torch.Tensor:
    """How the plain colours of this look were different when its pictures were drawn, as the logarithm of a factor.

    A painting is a factor on the colour below it. `looks.py` can find a better colour for a plate later, or a detail can go away. Without
    this step the factor for the old colour would then lie on the new one, and a grey patch on an orange strap would turn green.
    The picture shows the old colour with some white shine on it. So only two things count: another hue at a place, because shine has none,
    and another brightness of a whole field of one colour. Metal shows no colour without shine, so `lay_whole` leaves it out."""
    shine = (below - now).min(1).values.clamp_min(0)[:, None]
    # The lamps are not quite white. In a strong highlight on black paint their tint is much more than the light of the paint itself.
    hue = off(now + (below - shine - now - LAMPS * shine).clamp_min(0) + (below - now).clamp_max(0), now)
    hue = (hue - hue.mean(1, keepdim=True)).abs().max(1).values
    out = off(below, now) * ramp(hue, 0.25, 0.45)[:, None]
    for mine, step in steps(zone, below, now, sure):
        if float(step.mean().abs()) > 0.35:
            out[mine] = torch.where(hue[mine, None] > 0.35, out[mine], step)
    return (out * (sure > 0.05)[:, None]).clamp(-3, 3)


def another_hue(zone: torch.Tensor, after: torch.Tensor, now: torch.Tensor, sure: torch.Tensor) -> torch.Tensor:
    """The fields of one colour that the painter gave another hue, as the logarithm of a factor for the whole field.

    `looks.py` reads the colours from the texture of the game. That goes wrong on a thin piping or a small patch. The painter saw them in
    the picture of the original, so the painting decides there, also for cloth and leather, which otherwise keep their colour."""
    out = torch.zeros_like(now)
    for mine, step in steps(zone, after, now, sure):
        if float((step - step.mean()).abs().max()) > 0.3:
            out[mine] = step
    return out.clamp(-2.5, 2.5)


def off(a: torch.Tensor, b: torch.Tensor) -> torch.Tensor:
    return torch.log((a.clamp_min(0) + 0.006) / (b + 0.006))


def steps(zone: torch.Tensor, light: torch.Tensor, now: torch.Tensor, sure: torch.Tensor):
    """For each field of one colour on a part: its dots, and how far the light from it is off its plain colour."""
    q = torch.log(now + 0.006)
    q = torch.round(torch.stack([q.mean(1) * 0.8, (q[:, 0] - q[:, 1]) * 3, (q[:, 2] - q[:, 1]) * 3], 1)).long().clamp(-15, 15) + 16
    field = (((zone + 2) * 32 + q[:, 0]) * 32 + q[:, 1]) * 32 + q[:, 2]
    known = sure > 0.6
    for k, many in zip(*(x.tolist() for x in field[known].unique(return_counts=True))):
        if many < 150:
            continue
        mine = field == k
        a, b = (x[mine & known].median(0).values for x in (light, now))
        yield mine, off(a - (a - b).min().clamp(0, SHINE), b)


def painted(name: str, look: dict) -> bool:
    """Whether this look has painted detail."""
    return detail_file(name, look).is_file() and bool(look.get("painted", 1.0))


def lay_whole(c: Canvas, look: dict) -> None:
    """Gives the plates of a look from `looks.py` the colour of its painting. Cloth keeps its weave and its colour, and takes only what is
    painted on it. The wear of `materials.py` lies over the painting at half its strength, because a painter adds wear too."""
    with np.load(detail_file(c.name, look)) as z:
        a = np.concatenate([z["whole"][..., :3], z["sure"], z["whole"][..., 3:]], 2).astype(np.float32)
    if a.shape[0] != c.size:
        a = cv2.resize(a, (c.size, c.size), interpolation=cv2.INTER_AREA if a.shape[0] > c.size else cv2.INTER_LINEAR)
    a = T(a)[c.index >= 0]
    for n in [*look.get("unpainted", ["glove"]), *look.get("unpainted_in", {}).get(look["name"], [])]:
        # A place without paint takes neither the painting nor its change of colour.
        bare = bare_of_paint(c, n)
        if n in look.get("unpainted_in", {}).get(look["name"], []) and not bool(bare.any()):
            bare = zone_of_suit(c, n)
            if not bool(bare.any()):
                raise SystemExit(f"{c.name}, {look['name']}: `unpainted_in` names {n}, but no part, no material and no zone has this name")
        a[bare, 3] = 0
        a[bare, 10:13] = 0
    d, sure, more, old, hue, lent = a[:, :3], a[:, 3].clamp(0, 1), a[:, 4:7], a[:, 7:10], a[:, 10:13], a[:, 13:]
    worn = c.base.clone()
    keep = c.rough.clone(), c.metal.clone(), c.height.clone(), c.glow.clone(), c.coat.clone()
    maps.paint(c.fresh(), maps.clean(look))
    new = c.base.clone()
    c.rough, c.metal, c.height, c.glow, c.coat = keep
    hard = ((c.family == materials.HARD) & (c.metal < 0.5)).float()[:, None]
    # The factor and the added light belong to the colour that lay below the painting when it was made. Fields with another hue take it whole.
    solid = (c.metal < 0.5).float()[:, None]
    soft = (hard + 1 - solid)[:, 0] < 0.5
    if look.get("even_cloth"):
        hue[soft] = 0
    base, turn = lent if lent.shape[1] else new, torch.exp(hue * solid)
    more = more + base * (torch.exp(old * solid) - turn)
    d = d + (old - hue) * solid
    if look.get("even_cloth"):
        d, more = (x - middle(c, x, base, sure, soft) if x.shape[1] else x for x in (d, more))
    new, lent, worn = new * turn, lent * turn if lent.shape[1] else lent, worn * turn
    around = torch.stack([c.blur(d[:, k], 0.05) for k in range(3)], 1)
    mark = ramp((d - around).mean(1), 0.5, 1.1)[:, None]        # A line or a sign on cloth is much lighter than a painted fold.
    bold = patterned(c, d - around, sure, hard[:, 0] > 0)[:, None]
    if look.get("patterned"):
        # Clothes in several colours, such as a teal shirt below a light blue jacket on one part. They take the painting whole on all their cloth.
        bold = torch.where(hard > 0, bold, 1.0)
    if look.get("plain_cloth"):
        # Cloth in one colour, such as a coat. A painter gives its folds bright edges, and these would count as a pattern or as signs.
        calm = torch.stack([c.kind == k for k, n in enumerate(c.kinds) if n in look["plain_cloth"]]).any(0)[:, None]
        mark, bold = (torch.where(calm, 0.0, x) for x in (mark, bold))
    for name in look.get("plain_in", {}).get(look["name"], []):
        # Paint in another hue stays, such as a blue cuff on a green sleeve. Its light border lies a few millimetres beside it.
        other = ramp((d - d.mean(1, keepdim=True)).abs().amax(1), 0.2, 0.35)
        kept = ramp(torch.maximum(other, 2 * c.blur(other * sure, 0.004)), 0.3, 0.6)[:, None]
        calm = bare_of_paint(c, name)[:, None]
        mark, bold = (torch.where(calm, x * kept, x) for x in (mark, bold))
    most = SOFT + (STRONG - SOFT) * bold
    d = torch.where(hard > 0, d, torch.minimum(torch.maximum(d - (0.7 - 0.6 * bold) * around, -most), most) * (0.6 + 0.4 * bold))
    mark = torch.maximum(mark, bold)
    for name, much in look.get("darker_in", {}).get(look["name"], {}).items():
        dark = d.mean(1, keepdim=True).clamp_max(0)
        d = torch.where(bare_of_paint(c, name)[:, None], d + (much - 1) * dark * ramp(-dark, 0.2, 0.5), d)
    grey = d.mean(1)
    flat = getattr(c, "flat", {})
    if flat:
        # On a flush plate the factor belongs to the paint alone, without any shine. On black paint it is then large for the faintest stroke,
        # and every stroke would become a deep line. So the difference counts there as an eye sees it.
        on = torch.isin(c.part, torch.tensor(list(flat.values()), device=DEV)) & (hard[:, 0] > 0)
        grey[on] = torch.log(((new + more)[on].clamp_min(0) + EYE) / (new[on] + EYE)).mean(1)
    # A painted highlight is never quite the same as ours, and such faint changes must not become bumps on a smooth plate.
    line = grey - c.blur(grey, 0.003)
    c.height += RELIEF * (line.sign() * (line.abs() - FAINT).clamp_min(0)).clamp(-1, 0.4)
    under = new
    if lent.shape[1]:
        # The painting belongs to the other body, so its changes count from the plain colours over there. The usual colour of each plate
        # stays the one of this body.
        under = new.clone()
        for k in c.part[hard[:, 0] > 0].unique():
            mine = (c.part == k) & (hard[:, 0] > 0) & (sure > 0.5)
            if int(mine.sum()) > 400:
                ratio = torch.log(new[mine].median(0).values.clamp_min(1e-3) / lent[mine].median(0).values.clamp_min(1e-3))
                # Only the brightness has limits. With limits for red, green and blue alone, white boots over blue ones would turn light blue.
                under[mine] = lent[mine] * torch.exp(ratio - ratio.mean() + ratio.mean().clamp(-1.1, 1.1))
    painted_on = under * torch.exp(d)
    if more.shape[1]:
        # On dark paint a line of gold is much lighter than the factor says, and a black line on red paint is darker.
        own = under + more
        lighter = torch.where(hard > 0, own, new + mark * more)
        painted_on = torch.where(more > 0, torch.maximum(painted_on, lighter), torch.where(hard > 0, torch.maximum(torch.minimum(painted_on, own), 0.5 * painted_on), painted_on))
    painted_on = painted_on.clamp(0, 0.85) * (worn / new.clamp_min(1e-3)).clamp(0.2, 1.4) ** 0.5
    c.base = (worn * (1 - sure[:, None]) + painted_on * sure[:, None]).clamp(0, 1)
    if look["name"] in look.get("tones", {}):
        toned(c, look["tones"][look["name"]], hard[:, 0] * sure)
    if look["name"] in look.get("lights", {}):
        light_up(c, look["lights"][look["name"]], sure)


def middle(c: Canvas, d: torch.Tensor, base: torch.Tensor, sure: torch.Tensor, soft: torch.Tensor) -> torch.Tensor:
    """How much the painter changed each field of one colour on cloth and leather as a whole. `d` is the painted factor or the light that was added, and
    `base` is the colour below the painting."""
    out, q = torch.zeros_like(d), torch.log(base + 0.006)
    for k in c.part.unique():
        mine = torch.nonzero((c.part == k) & soft)[:, 0]
        known = sure[mine] > 0.6
        if int(known.sum()) < 400:
            continue
        x, y = q[mine], d[mine]
        steps_ = torch.round(torch.stack([x.mean(1) * 0.8, (x[:, 0] - x[:, 1]) * 3, (x[:, 2] - x[:, 1]) * 3], 1))
        _, field, many = steps_[known].unique(dim=0, return_inverse=True, return_counts=True)
        wide = [n for n, m in enumerate(many.tolist()) if m >= max(400, 0.02 * int(known.sum()))] or [int(many.argmax())]
        # A dot on a border has a colour between two fields. It belongs to the nearer one.
        near = torch.cdist(x, torch.stack([x[known][field == n].median(0).values for n in wide])).argmin(1)
        for n in range(len(wide)):
            here = near == n
            if int((here & known).sum()) >= 200:
                out[mine[here]] = y[here & known].median(0).values
    return out


def toned(c: Canvas, tones: dict, much: torch.Tensor) -> None:
    """Makes the painting of the plates darker or brighter, dark places by another factor than bright ones. A painter leaves some shine on
    black paint, so the dark places of a painting are always too bright. `"tones": {"k1_02": {"": [[36, 25], [84, 71], [163, 143]],
    "greave_outer/plate": 0.85}}` says that the brightness 36 (from 0 to 255) becomes 25 on all plates, and that the outer greave also gets
    0.85 times as bright. `tones.py` finds these numbers."""
    light = 255 * (c.base @ T(np.float32([0.2126, 0.7152, 0.0722]))).clamp_min(1e-6) ** (1 / 2.2)
    x, y = np.array(tones[""], np.float32).T
    k = torch.tensor(np.interp(np.arange(256), x, y / x).astype(np.float32), device=DEV)
    low = light.floor().long().clamp(0, 254)
    factor = k[low] + (light - low).clamp(0, 1) * (k[low + 1] - k[low])
    for name, more in tones.items():
        if name:
            factor = torch.where(bare_of_paint(c, name), factor * more, factor)
    c.base *= torch.exp(2.2 * torch.log(factor) * much)[:, None]


def bare_of_paint(c: Canvas, name: str) -> torch.Tensor:
    """The dots of a part or of a material that keep their plain colour. The first look of an outfit file names them with
    `"unpainted": ["glove", "scarf"]`, and without this field it is only the gloves. A painter never meets the edge between a plate and the thin
    cloth below it exactly, so the colour of the plate would lie on the cloth in patches. `"unpainted_in": {"k1_02": ["suit"]}` adds more names
    for one look, for example when the painter gave the suit another colour in one of the pictures. `vest/piping` is one material on one part.
    In that field a name can also be a zone of the suit, such as the sewn stripe of a leg."""
    if "/" in name:
        part, kind = name.split("/")
        return bare_of_paint(c, part) & (c.kind == c.kinds.index(kind)) if kind in c.kinds else torch.zeros(c.n, dtype=torch.bool, device=DEV)
    parts = [k for k, n in enumerate(c.names) if name in (n, n[:-2] if n[-2:] in ("_l", "_r") else n)]
    mine = torch.isin(c.part.long(), T(parts, torch.long))
    return mine | (c.kind == c.kinds.index(name)) if name in c.kinds else mine


def zone_of_suit(c: Canvas, name: str) -> torch.Tensor:
    """The dots of a zone of the suit that show its own material. They have no number of a part, so the zone itself says where it lies."""
    mine = torch.zeros(c.n, dtype=torch.bool, device=DEV)
    for k, n in enumerate(c.names):
        if n in c.zones and name in (n, n[:-2] if n[-2:] in ("_l", "_r") else n):
            i, d = c.zones[n]
            i = i[d > 0]
            mine[i[c.kind[i] == c.kinds.index(c.material[k])]] = True
    return mine


def patterned(c: Canvas, fine: torch.Tensor, sure: torch.Tensor, hard: torch.Tensor) -> torch.Tensor:
    """How far the painting of each soft part is a pattern of its own, from 0 to 1, such as mottled suede or a print.

    A painter adds a little light to the folds of plain cloth, and that light must not lie on the cloth twice. It changes the brightness by at
    most 25 % between the light and the dark places of a part. On mottled leather the difference is 40 to 70 %."""
    grey, out = fine.mean(1), torch.zeros(c.n, device=DEV)
    for k in c.part.unique():
        mine = (c.part == k) & ~hard
        known = grey[mine & (sure > 0.6)]
        if len(known) > 800:
            # Millions of dots are too many for `quantile`, and every tenth one tells the same.
            known = known[:: len(known) // 100000 + 1]
            out[mine] = ramp(torch.quantile(known, 0.9) - torch.quantile(known, 0.1), *BOLD)
    return out


def light_up(c: Canvas, lamp: dict, sure: torch.Tensor) -> None:
    """Lets painted lamps glow, such as the light tubes on a chest plate. The outfit file names them in its first look, for example
    `"lights": {"k1_07": {"in": ["chest_flap"], "glow": [0.2, 0.7, 1.0], "strength": 1.0}}`. A dot on one of these parts belongs to a lamp when it
    is bright and has nearly the hue of `glow`. It shines in its painted colour, so the bright middle and the dark rim of a tube stay."""
    those = [k for k, n in enumerate(c.names) if n in lamp["in"] or (n[-2:] in ("_l", "_r") and n[:-2] in lamp["in"])]
    mine = torch.isin(c.part.long(), T(those, torch.long))
    # The hue is what is left of a colour without its grey.
    hue = lambda a: (a - a.min(-1, keepdim=True).values) / (a - a.min(-1, keepdim=True).values).norm(dim=-1, keepdim=True).clamp_min(1e-6)  # noqa: E731
    most = c.base.max(1).values
    rich = (most - c.base.min(1).values) / most.clamp_min(1e-6)
    m = mine * sure * ramp(hue(c.base) @ hue(T(materials.lin(lamp["glow"]))), 0.88, 0.95) * ramp(most, 0.08, 0.25) * ramp(rich, 0.35, 0.55)
    # The middle of a bright tube is almost white. It lies between dots with the right hue.
    m = torch.maximum(m, mine * sure * ramp(most, 0.4, 0.6) * ramp(c.blur(m, 0.002), 0.12, 0.35))
    c.glow = torch.maximum(c.glow, (c.base * lamp.get("strength", 1.0) * m[:, None]).clamp(0, 1))
    c.rough = c.rough * (1 - m) + 0.25 * m          # The tube is smooth glass.
    lit = m > 0.5
    say(f"    lamps: {int(lit.sum())} dots of {', '.join(sorted({c.names[k] for k in c.part[lit].long().unique().tolist()}))} glow")


def lay_on(c: Canvas, look: dict) -> None:
    """Puts the painted detail over the look as if it was new, wherever a picture showed the surface. Elsewhere the canvas stays as it is.

    Dark places get a little rougher, and light ones smoother. Thin dark lines become low relief, so that a painted seam or scratch
    catches the light. Where dark spots lie on a painted plate, the paint has come off. There the ground coat shows, and metal at edges."""
    if not painted(c.name, look):
        return
    if look.get("auto"):
        lay_whole(c, look)
        return
    with np.load(BUILD / c.name / "detail.npz") as z:
        a = np.concatenate([z["detail"], z["sure"], z["dirt"]], 2).astype(np.float32)
        tints = {str(k): v for k, v in zip(z["tinted"], z["tints"])}
    if a.shape[0] != c.size:
        a = cv2.resize(a, (c.size, c.size), interpolation=cv2.INTER_AREA if a.shape[0] > c.size else cv2.INTER_LINEAR)
    a = T(a)[c.index >= 0]
    # Near the border to another material the painting is left out, because a painter never meets it exactly. So every border stays clean.
    keep = (1 - c.border(0.008))[:, None] * look.get("painted", 0.45)
    d, sure, dirt = a[:, :3] * keep, a[:, 3].clamp(0, 1), a[:, 4:] * keep * 0.4
    # The average colour that a painter gave to a part counts for the whole part, also where no picture showed it.
    tint = T(np.array([tints.get(n, np.zeros(3)) for n in c.names] + [np.zeros(3)]))[c.part.long()] * look.get("painted", 1.0)
    c.base *= torch.exp(tint)
    worn = {k: getattr(c, k) for k in ("base", "rough", "metal", "height")}
    maps.paint(c.fresh(), maps.clean(look))
    hard = ((c.family == materials.HARD) & (c.metal < 0.5)).float()
    d = torch.where(hard[:, None] > 0, d, d.clamp(-SOFT, SOFT))
    # Wide changes on cloth are light on painted folds. Seams, weave and stains stay.
    wide = torch.stack([c.blur(d[:, k], 0.006) for k in range(3)], 1)
    part = torch.stack([c.blur(d[:, k], 0.03) for k in range(3)], 1)
    d = torch.where(hard[:, None] > 0, d, d - (1 - FOLDS) * (wide - part))
    d = d + dirt * (DIRT[1] + (DIRT[0] - DIRT[1]) * hard[:, None])
    grey = d.mean(1)
    fine = grey - c.blur(grey, 0.003)
    gone = ramp(c.blur(grey, 0.02) - grey, 0.45, 0.85) * hard
    bare = gone * ramp(c.edge(0.0018, 26.0, 170.0), 0.25, 0.7)
    c.height += RELIEF * fine.clamp(-1, 0.4) - 0.0002 * gone
    c.base *= torch.exp(d + tint)
    c.base.clamp_(0, 1)
    c.rough = (c.rough - 0.10 * grey * (1 - 0.5 * c.metal) - 0.25 * dirt.mean(1).clamp(-1, 0)).clamp(0.05, 1)
    everywhere = torch.arange(c.n, device=DEV)
    c.mix(everywhere, gone, None, 0.62)
    c.mix(everywhere, 0.8 * bare, np.array(materials.F0["steel"]) * 0.75, 0.40, 1.0)
    for k, old in worn.items():
        s = sure[:, None] if old.ndim == 2 else sure
        setattr(c, k, old * (1 - s) + getattr(c, k) * s)


def show(name: str, path) -> None:
    from render import Mesh, renderer, sheet

    with np.load(BUILD / name / "detail.npz") as z:
        a = z["detail"].astype(np.float32)
    pic = (255 * np.clip(0.45 * np.exp(a), 0, 1) ** (1 / 2.2)).astype(np.uint8)
    m = finished(name, maps.look_of(__import__("parts").load(name), None)["name"])
    m = Mesh(m.v, m.f, m.n, m.uv, (1, 1, 1), texture=pic, plain=True)
    r = renderer()
    sheet([[np.concatenate([r.look([m], *t, size=(1000 // len(PLACES[k]), 1000)) for t in PLACES[k]], 1) for k in ("front_top", "back_top", "sides_top")]], path)


if __name__ == "__main__":
    what, name = sys.argv[1:3]
    if what == "views":
        views(name, sys.argv[3] if len(sys.argv) > 3 else None)
    elif what == "back":
        import parts

        # Without the name of a look it reads the paintings of all looks that have some.
        for one in parts.load(name, more=True)["looks"]:
            if (len(sys.argv) < 4 or one["name"] == sys.argv[3]) and painter_of(name, one):
                back(name, one)
    else:
        show(name, sys.argv[3])
