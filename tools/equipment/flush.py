"""Raised plates that another look of the same garment does not have.

All looks of a garment share one mesh. The first look of an armor can have a raised square on its back, and in the other looks the paint of
the original runs over that place without any edge. The square would then show through as a frame: its slope catches the light, its edges are
worn, it has a plain colour of its own, and the painting is taken apart there. The outfit file says in its first look which plates lie flush:

    "flush": {"k1_04": {"back": ["back_panel", "back_wing"]}}

In the look `k1_04` these two plates then belong to the plate `back`. They take its material and its colour. Their slopes get the light, the
shade and the wear of the plate around them (`Canvas.flush`). The painting counts there as a colour and not as a change of the colour below it,
because the picture below still had the raised plates with colours of their own (`overpaint.py`).

A painter sometimes leaves such a plate as it was in the picture below, because it is not in the original. Then `fill` brings the same place of
the original into the painting. It moves the original until the lines around the plate fit, and gives it the colours of the painting."""
from __future__ import annotations

import cv2
import numpy as np

from common import core, say

COVER, GONE = 0.012, -99   # A dot of the plate with a raised one straight above it, at most this far away in metres, is covered.
SLOPE = 0.007            # A dot at least this close to a dot of another plate lies on the slope between them, in metres. A wide round edge reaches further.
AROUND = 0.03            # The slopes take their light and shade from dots that lie no further away than this, in metres.
ACROSS = 30.0            # A step away from an edge counts as this many steps along it, when dots at the same place of an edge are compared.
RIM = 0.8                # A dot that is turned further than this cosine from the raised plates beside it lies on a rim or on a slope.
LEFT = 0.12              # A plate on which nine of ten dots differ by less than this share from the picture below was not painted.
RING = 34                # So many dots around such a plate of a picture tell how the original has to be moved and coloured.


def of(look: dict) -> dict:
    """The plates of this look that lie flush, and the plate that each of them belongs to: `{"back_panel": "back"}`."""
    groups = look.get("flush", {}).get(look["name"].removesuffix("_clean"), {})
    return {p: whole for whole, parts in groups.items() for p in parts}


def pairs(names: list, plates: dict) -> dict:
    """The numbers of the plates and of those that they belong to. `back_wing` stands for the left and for the right one."""
    out, at = {}, {n: k for k, n in enumerate(names)}
    for p, whole in plates.items():
        mine = [n for n in (p, p + "_l", p + "_r") if n in at]
        if not mine:
            raise SystemExit(f"`flush` names {p}, but there is no part with this name")
        for n in mine:
            goal = next((g for g in (whole, whole + n[-2:]) if g in at), None)
            if goal is None:
                raise SystemExit(f"`flush` puts {p} into {whole}, but there is no part with this name")
            out[at[n]] = at[goal]
    return out


def merged(part: np.ndarray, to: dict) -> np.ndarray:
    out = part.copy()
    for k, whole in to.items():
        out[part == k] = whole
    return out


def edges(names: list, parts: dict, to: dict) -> dict:
    """How far the slope of each of these plates goes in from its edge, in metres. `parts` are those of the canvas."""
    return {k: max(SLOPE, parts[names[k]][1].p["round"] / 1000 + 0.003) if names[k] in parts else SLOPE for k in {*to, *to.values()}}


def facing(pos: np.ndarray, nor: np.ndarray, of_: np.ndarray):
    """Gives for any place the way that most of the nearest dots of the raised plates look, without their slopes."""
    of_ = of_[np.unique(np.floor(pos[of_] / 0.003).astype(np.int64) @ np.array([1, 4096, 4096**2]), return_index=True)[1]]
    tree, there = core.B.cKDTree(pos[of_]), nor[of_]
    near = there[tree.query(pos[of_], k=min(150, len(of_)), workers=-1)[1]]
    most = near.mean(1)
    for least in (0.6, 0.75, 0.85):               # Step by step only those count that look the same way as most of them.
        most /= np.linalg.norm(most, axis=1, keepdims=True).clip(1e-6)
        most = np.einsum("nk,nkc->nc", (np.einsum("nkc,nc->nk", near, most) > least).astype(float), near)
    most /= np.linalg.norm(most, axis=1, keepdims=True).clip(1e-6)
    return lambda at: most[tree.query(at, workers=-1)[1]]


def slopes(pos: np.ndarray, nor: np.ndarray, part: np.ndarray, to: dict, wide: dict) -> list:
    """For each plate with flush ones on it: the dots on the slopes between them, the flat dots around, how much each of these counts, and for
    each dot on a slope how far the other plate is, which plate that is, and how much the dot belongs to the edge."""
    out, part = [], part.copy()
    for whole in sorted(set(to.values())):
        # The plate can go on below a raised one. Nobody sees it there, and it is as close to the middle of the raised plate as to its edge.
        above = pos[np.isin(part, [k for k, g in to.items() if g == whole])]
        mine = np.nonzero(part == whole)[0]
        if not len(above) or not len(mine):
            continue
        above = above[:: len(above) // 300000 + 1]
        d, i = core.B.cKDTree(above).query(pos[mine], distance_upper_bound=COVER, workers=-1)
        on = np.isfinite(d)
        away = above[i[on]] - pos[mine[on]]
        up = (away * nor[mine[on]]).sum(1)
        part[mine[on][up > 0.8 * d[on]]] = GONE
    for whole in sorted(set(to.values())):
        ids = [whole, *(k for k, g in to.items() if g == whole)]
        mine = np.nonzero(np.isin(part, ids))[0]
        far, beside = np.full(len(mine), np.inf), np.full(len(mine), -1)
        for k in ids:
            there = pos[mine[part[mine] == k]]
            if not len(there):
                continue
            other = part[mine] != k
            d = core.B.cKDTree(there[:: len(there) // 200000 + 1]).query(pos[mine[other]], distance_upper_bound=max(wide.values()), workers=-1)[0]
            d[d > np.array([wide.get(x, 0.0) for x in part[mine[other]]])] = np.inf
            closer = np.nonzero(other)[0][d < far[other]]
            far[other] = np.minimum(far[other], d)
            beside[closer] = k
        slope = np.isfinite(far)
        flat = mine[~slope]
        if not slope.any() or len(flat) < 100:
            continue
        near = core.B.cKDTree(pos[mine[slope]][:: int(slope.sum()) // 50000 + 1]).query(pos[flat], distance_upper_bound=AROUND, workers=-1)[0]
        flat = flat[np.isfinite(near)]
        # One dot in each small cube is enough. So the dots on the far side of a groove count too, and no crease stays in its middle.
        flat = flat[np.unique(np.floor(pos[flat] / 0.003).astype(np.int64) @ np.array([1, 4096, 4096**2]), return_index=True)[1]]
        # The rim and the inner side of the plate look another way. They keep their own light and give none to the slopes.
        up = facing(pos, nor, mine[(part[mine] != whole) & ~slope])
        flat = flat[(nor[flat] * up(pos[flat])).sum(1) > RIM]
        slope[slope] = (part[mine[slope]] != whole) | ((nor[mine[slope]] * up(pos[mine[slope]])).sum(1) > 0.5)
        d, i = core.B.cKDTree(pos[flat]).query(pos[mine[slope]], k=min(48, len(flat)), workers=-1)
        w = np.exp(-0.5 * (d**2 - d[:, :1] ** 2) / (0.5 * d[:, :1] + 0.003) ** 2)
        reach = np.array([wide[k] for k in part[mine[slope]]])
        edge = far[slope], beside[slope], ((reach - far[slope]) / (0.5 * reach)).clip(0, 1)
        out.append((mine[slope], flat[i], w / w.sum(1, keepdims=True), edge))
    return out


def along(pos: np.ndarray, part: np.ndarray, edge: tuple, count: int = 96) -> tuple[np.ndarray, np.ndarray]:
    """For each dot on a slope the dots that lie as far from the same edge of the same plate, within a few centimetres along it.
    Gives the numbers of a share of the dots, and for each dot its places in this list."""
    some = np.random.default_rng(5).permutation(len(pos))[: max(count, len(pos) // 4)]
    key = np.c_[pos, ACROSS * edge[0], 0.5 * part, 0.3 * edge[1]]
    return some, core.B.cKDTree(key[some]).query(key, k=count, workers=-1)[1]


def left_out(now: np.ndarray, was: np.ndarray, plate: np.ndarray) -> bool:
    """Whether the painter has left a plate as it was in the picture below. `plate` is its mask in the picture."""
    light = lambda a: cv2.GaussianBlur(a.astype(np.float32), (0, 0), 1.0)  # noqa: E731
    inner = cv2.erode(plate, np.ones((5, 5), np.uint8)) > 0
    if inner.sum() < 60:
        return False
    a, b = light(was)[inner] + 8, light(now)[inner] + 8
    return float(np.quantile(np.abs(np.log(b.mean(1) / a.mean(1))), 0.9)) < LEFT


def fill(now: np.ndarray, was: np.ndarray, plate: np.ndarray, original: np.ndarray, others: np.ndarray) -> np.ndarray:
    """The painting with the original at the place of one plate. `plate` is its mask in the picture, and `others` that of all plates that were
    left out. The ground of both pictures is grey."""
    light = lambda a: cv2.GaussianBlur(a.astype(np.float32), (0, 0), 1.0)  # noqa: E731
    hole = cv2.dilate(plate, np.ones((9, 9), np.uint8))
    y, x = np.nonzero(hole)
    pad = RING + 24
    box = np.s_[max(y.min() - pad, 0) : y.max() + pad, max(x.min() - pad, 0) : x.max() + pad]
    hole, new, old = hole[box], now[box], original[box]
    # The plate of the original can end earlier than ours. There its colours go on.
    ground = (np.abs(old.astype(int) - 128).max(2) <= 2).astype(np.uint8)
    old = cv2.inpaint(old, cv2.dilate(ground, np.ones((7, 7), np.uint8)), 5, cv2.INPAINT_TELEA) if ground.any() else old
    # The empty places of a picture are grey, and they tell nothing.
    thing = (np.abs(was[box].astype(int) - 128).max(2) > 2).astype(np.uint8)
    ring = ((cv2.dilate(hole, np.ones((2 * RING + 1,) * 2, np.uint8)) > 0) & (cv2.dilate(others[box], np.ones((9, 9), np.uint8)) == 0) & (cv2.erode(thing, np.ones((9, 9), np.uint8)) > 0)).astype(np.uint8)
    grey = lambda a: cv2.createCLAHE(3.0, (4, 4)).apply(cv2.cvtColor(a, cv2.COLOR_RGB2GRAY)).astype(np.float32)  # noqa: E731
    p, q = grey(new), grey(old)
    size = p.shape[::-1]

    def fits(m: np.ndarray) -> float:
        r = cv2.warpAffine(q, m, size, flags=cv2.INTER_LINEAR | cv2.WARP_INVERSE_MAP, borderMode=cv2.BORDER_REPLICATE)[ring > 0]
        return float(np.corrcoef(r, p[ring > 0])[0, 1])

    # The best shift first, then a small turn and stretch.
    tries = [(fits(np.float32([[1, 0, dx], [0, 1, dy]])), dx, dy) for dx in range(-20, 21, 2) for dy in range(-20, 21, 2)]
    good, dx, dy = max(tries)
    m = np.float32([[1, 0, dx], [0, 1, dy]])
    try:
        # The mask belongs to the picture that is moved, so the painting is the one that moves here.
        shifted = cv2.warpAffine(q, m, size, flags=cv2.INTER_LINEAR | cv2.WARP_INVERSE_MAP, borderMode=cv2.BORDER_REPLICATE)
        e = cv2.findTransformECC(shifted, p, np.float32([[1, 0, 0], [0, 1, 0]]), cv2.MOTION_AFFINE, (3, 80, 1e-5), ring, 5)[1]
        e = cv2.invertAffineTransform(e)
        finer = (np.vstack([m, [0, 0, 1]]) @ np.vstack([e, [0, 0, 1]]))[:2].astype(np.float32)
        if fits(finer) > good and np.abs(finer[:, :2] - np.eye(2)).max() < 0.2:
            good, m = fits(finer), finer
    except cv2.error:
        pass
    there = cv2.warpAffine(old, m, size, flags=cv2.INTER_CUBIC | cv2.WARP_INVERSE_MAP, borderMode=cv2.BORDER_REPLICATE).astype(np.float32)
    # The colours of the painting for those of the original, as the ring shows them.
    on = ring > 0
    x, y = np.c_[light(there)[on], 255 * np.ones(int(on.sum()))], light(new)[on]
    keep = np.ones(len(x), bool)
    for _ in range(4):
        firm = 0.02 * len(x) * 255.0**2 * np.eye(4) * np.array([1, 1, 1, 0.2])
        k = np.linalg.solve(x[keep].T @ x[keep] + firm, x[keep].T @ y[keep] + firm @ np.r_[np.eye(3), np.zeros((1, 3))])
        off = np.abs(x @ k - y).mean(1)
        keep = off <= np.quantile(off, 0.8)
    there = np.clip(np.c_[there.reshape(-1, 3), 255 * np.ones(there.shape[0] * there.shape[1])] @ k, 0, 255).reshape(there.shape)
    soft = cv2.GaussianBlur(hole.astype(np.float32), (0, 0), 1.5)[..., None]
    soft = np.maximum(soft, (cv2.dilate(plate, np.ones((5, 5), np.uint8))[box] > 0)[..., None])
    out = now.copy()
    out[box] = np.clip(new * (1 - soft) + there * soft + 0.5, 0, 255).astype(np.uint8)
    say(f"    the original fills a plate that was not painted: moved by {m[0, 2]:.0f}, {m[1, 2]:.0f} dots, the lines around it fit by {good:.2f}")
    return out
