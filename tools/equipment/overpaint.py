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

import maps
import materials
import onto_body
from canvas import DEV, Canvas, T, ramp
from common import BUILD, core, say, save

SIZE = 1024
BROAD = 0.045            # Changes that are wider than this are light and not paint, in metres.
SHIFT = 14               # A painter may move an edge by this many dots at most. The tool moves it back. A larger move is a mistake.
STRONG = np.log(6.0)     # The strongest change of the brightness, which is white paint that came off down to the dark ground coat.
SOFT = np.log(2.6)       # The strongest change on cloth and other soft things.
TINT = 0.9, 0.85, 0.35   # How much of the painted average hue of a part is taken over, and of its brightness when it gets darker or lighter.
DIRT = 0.9, 0.35         # How much of broad darkening is taken over on plates and on cloth. A painter lightens shade, but only dirt darkens.
FOLDS = 0.45             # How much stays of changes on cloth that are wider than a seam. They are mostly painted light on folds.
FADE = 0.22              # A picture counts less and less this close to its border, in metres. There the next picture takes over.
# How steeply a picture may see a place, as the cosine of the angle, and how much all pictures together must show of it. In the first look
# of a garment the painting only adds detail, so a badly seen place keeps our own wear. In the other looks the painting carries the pattern.
STEEP = {False: (0.25, 0.75), True: (0.15, 0.5)}
ENOUGH = {False: (0.02, 0.25), True: (0.0008, 0.008)}
GOES_ON = 0.16           # So far the pattern of a plate goes on where no picture shows it, in metres.
SHARP = 4                # How strongly the picture with the better view of a place wins over the others.
RELIEF = 0.0003          # The depth of a thin painted line that is almost black, in metres.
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
         skin=onto_body.skin(c.side).v.astype(np.float32))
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
        if not path.is_file():
            raise SystemExit(f"{path} is missing. Draw the pictures with `overpaint.py views` first.")
        with np.load(path) as z:
            self.pos, self.nor, self.part, self.names, self.skin = T(z["pos"]), T(z["nor"]), z["part"], [str(x) for x in z["names"]], z["skin"].astype(float)
        self.n = len(self.pos)

    def carry(self, c: Canvas, values: torch.Tensor, sure: torch.Tensor) -> tuple[torch.Tensor, torch.Tensor]:
        """Brings values from the dots of then to the dots of now. The dots move along when the body has another shape now."""
        near, w, close = self.matches(c)
        return (values[near] * w[..., None]).sum(1), (sure[near] * w).sum(1) * close

    def matches(self, c: Canvas) -> tuple[torch.Tensor, torch.Tensor, torch.Tensor]:
        """For each dot of now the four nearest dots of then, how much each of them counts, and whether they are close enough.

        All looks of a garment have the same dots, and the search takes minutes for a woman's garment, so the last answer is kept."""
        import warp

        to = [x.cpu().numpy() for x in (c.pos, c.nor)]
        mark = hashlib.blake2b(" ".join([self.side, c.side, *self.names, "|", *c.names]).encode())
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
            pos, reach = onto_parts(pos, part, c.pos.cpu().numpy().astype(float), c.part.cpu().numpy()), 0.024
        key = lambda x, n, k: np.c_[x, 0.004 * n, 0.5 * k]  # noqa: E731
        tree = core.B.cKDTree(key(pos, self.nor.cpu().numpy(), part))
        far, near = tree.query(key(*to, c.part.cpu().numpy()), k=4, workers=-1, distance_upper_bound=reach)
        # A place without a dot inside of the reach has an endless distance, and it counts nothing.
        near, w = T(near.clip(0, len(pos) - 1), torch.long), 1 / (T(np.minimum(far, 1e6)) + 1e-5) ** 2
        w = w / w.sum(1, keepdim=True)
        KEPT.update(mark=mark.digest(), found=(near, w, ramp(T(np.minimum(far[:, 0], 1.0)), reach, reach / 2)))
        return KEPT["found"]


def onto_parts(x: np.ndarray, part: np.ndarray, goal: np.ndarray, goal_part: np.ndarray, count: int = 4000) -> np.ndarray:
    """Moves, turns and stretches the dots of each part until they lie on the same part of the other garment.

    The plates of the man and of the woman have the same outline, but not exactly the same size and place. After this step their edges
    lie on each other, and so do the painted lines beside them."""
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
            use1, use2 = far1 <= np.quantile(far1, 0.95), far2 <= np.quantile(far2, 0.95)
            q, to = np.r_[p[use1], p[j[use2]]], np.r_[b[i[use1]], b[use2]]
            m = np.linalg.solve(q.T @ q + firm, q.T @ to + firm @ np.r_[np.eye(3), middle[None]])
        out[mine] = np.c_[x[mine] - middle, np.ones(len(mine))] @ m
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
    look also how much more light comes from each place. The factor alone is wrong on dark paint, because most of the light there is shine."""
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
    d += 0.85 * line[..., None] * (around - d)
    more *= 1 - 0.85 * line[..., None]
    soft = lambda a: cv2.GaussianBlur(a, (0, 0), BROAD / wide * was.shape[1] / 2.5)  # noqa: E731
    whole = np.clip(d, -2 * STRONG, 2 * STRONG) if whole_look else np.clip(d, -STRONG, STRONG)
    d = d - soft(d * seen[..., None]) / np.maximum(soft(seen), 1e-3)[..., None]
    # Colours change less than the brightness. A painter likes to change the hue of the light.
    grey = d.mean(2, keepdims=True)
    return np.clip(grey + 0.5 * (d - grey), -STRONG, STRONG), whole, seen, more


def gather(name: str, look: dict | None, auto: bool) -> tuple:
    """Reads the painted pictures: the garment as the painter saw it, and for its dots the fine change, the whole change and how sure it is.

    For a whole look the whole change has six numbers. The first three are the factor, and the others are added to the colour of the paint."""
    from render import camera

    c, at_home = Seen(name, look), folder(name, look)
    total, broad, light, sharp, weight = (torch.zeros(c.n, *k, device=DEV) for k in ((3,), (3,), (3,), (), ()))
    done = []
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
        for i, (yaw, pitch, middle, wide) in enumerate(tiles):
            cut = np.s_[:, i * part : (i + 1) * part]
            d, whole, seen, more = change(was[cut], now[cut], wide, auto)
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
            grid = torch.stack([x / part * 2 - 1, y / big * 2 - 1], 1)[None, None]
            take = lambda a, grid=grid: torch.nn.functional.grid_sample(T(a).permute(2, 0, 1)[None], grid, mode="bicubic", align_corners=False)[0, :, 0].T  # noqa: E731
            # A picture that looks straight at the surface counts more.
            border = torch.minimum(torch.minimum(x, part - x), torch.minimum(y, big - y)) * wide / part
            w = inside * free * ramp(face, *STEEP[auto]) * face**3 * take(seen[..., None])[:, 0].clamp(0, 1) * (border / FADE).clamp(0, 1)
            # Two paintings never agree on a scratch. Almost everywhere only one of them counts, so nothing gets blurred.
            total += take(d) * w[:, None] ** SHARP
            broad += take(whole) * w[:, None] ** SHARP
            light += take(more) * w[:, None] ** SHARP
            sharp += w**SHARP
            weight += w
        done.append(k)
    if not done:
        raise SystemExit(f"There are no painted pictures in {at_home}.")
    sharp = sharp.clamp_min(1e-12)[:, None]
    broad = torch.cat([broad / sharp, light / sharp / diffuse(c.nor).clamp_min(0.25)], 1) if auto else broad / sharp
    return c, total / sharp, broad, ramp(weight, *ENOUGH[auto]), done


def go_on(c: Seen, whole: torch.Tensor, sure: torch.Tensor) -> tuple[torch.Tensor, torch.Tensor]:
    """Continues the painting of each plate into the places that no picture shows, such as the inner side of a shin.

    The plain colour of the look would leave a hard border there. So the pattern goes on behind the last place that is known, turned
    around like a cloth that is folded back. That keeps its lines, its dirt and its colour without a step."""
    pos, part = c.pos.cpu().numpy().astype(float), c.part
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
        mine = sure[i, None]
        whole[i] = whole[i] * mine + whole[there] * (1 - mine)
        sure[i] = torch.maximum(sure[i], s)
    return whole, sure


def plain(name: str, look: dict, c: Seen) -> torch.Tensor:
    """The colour that each dot of the pictures had before anybody painted on it.

    The two bodies can have different fields of colour on the same plate. The man's chest plate has a stripe in the middle and the woman's has
    none. A factor that belongs to the dark stripe would make her plate glare there."""
    d = canvas_of(name)
    maps.paint(d, maps.clean(maps.look_of(d.o, look["name"])))
    same = {n: k for k, n in enumerate(d.names)}
    part = np.array([same.get(n, -9) for n in c.names] + [-1])[c.part]
    tree = core.B.cKDTree(np.c_[d.pos.cpu().numpy(), 0.5 * d.part.cpu().numpy()])
    return d.base[T(tree.query(np.c_[c.pos.cpu().numpy(), 0.5 * part], workers=-1)[1], torch.long)]


def back(name: str, look: dict | None = None) -> None:
    auto = bool(look and look.get("auto"))
    who = painter_of(name, look) or name
    c, detail, broad, sure, done = gather(who, look, auto)
    now = canvas_of(name)
    if auto:
        shown = 100 * float((sure > 0.5).float().mean())
        broad, sure = go_on(c, broad, sure)
        if who != name:
            broad = torch.cat([broad, plain(who, look, c)], 1)
        broad, sure = c.carry(now, broad, sure)
        save(detail_file(name, look), whole=maps.spread(now.image(broad).cpu().numpy(), now.seen).astype(np.float16), sure=maps.spread(now.image(sure[:, None]).cpu().numpy(), now.seen).astype(np.float16))
        say(f"{name}, {look['name']}: {len(done)} paintings of {who} show {shown:.0f} % of the texture, and {100 * float((sure > 0.5).float().mean()):.0f} % take their colour from them")
        return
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
    d, sure, more, lent = a[:, :3], a[:, 3].clamp(0, 1), a[:, 4:7], a[:, 7:]
    worn = c.base.clone()
    keep = c.rough.clone(), c.metal.clone(), c.height.clone(), c.glow.clone(), c.coat.clone()
    maps.paint(c.fresh(), maps.clean(look))
    new = c.base.clone()
    c.rough, c.metal, c.height, c.glow, c.coat = keep
    hard = ((c.family == materials.HARD) & (c.metal < 0.5)).float()[:, None]
    around = torch.stack([c.blur(d[:, k], 0.05) for k in range(3)], 1)
    mark = ramp((d - around).mean(1), 0.5, 1.1)[:, None]        # A line or a sign on cloth is much lighter than a painted fold.
    d = torch.where(hard > 0, d, (d - 0.7 * around).clamp(-SOFT, SOFT) * 0.6)
    grey = d.mean(1)
    c.height += RELIEF * (grey - c.blur(grey, 0.003)).clamp(-1, 0.4)
    under = new
    if lent.shape[1]:
        # The painting belongs to the other body, so its changes count from the plain colours over there. The usual colour of each plate
        # stays the one of this body.
        under = new.clone()
        for k in c.part[hard[:, 0] > 0].unique():
            mine = (c.part == k) & (hard[:, 0] > 0) & (sure > 0.5)
            if int(mine.sum()) > 400:
                ratio = (new[mine].median(0).values / lent[mine].median(0).values.clamp_min(1e-3)).clamp(0.5, 2)
                under[mine] = lent[mine] * ratio
    painted_on = under * torch.exp(d)
    if more.shape[1]:
        # On dark paint a line of gold is much lighter than the factor says, and a black line on red paint is darker.
        own = under + more
        lighter = torch.where(hard > 0, own, new + mark * more)
        painted_on = torch.where(more > 0, torch.maximum(painted_on, lighter), torch.where(hard > 0, torch.maximum(torch.minimum(painted_on, own), 0.5 * painted_on), painted_on))
    painted_on = painted_on.clamp(0, 0.85) * (worn / new.clamp_min(1e-3)).clamp(0.2, 1.4) ** 0.5
    c.base = (worn * (1 - sure[:, None]) + painted_on * sure[:, None]).clamp(0, 1)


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
