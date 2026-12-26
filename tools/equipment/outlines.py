"""Outlines on the charts: rounding of corners, and the distance of any place to an outline."""
from __future__ import annotations

import numpy as np


def rounded(points: np.ndarray, radius: float, step: float = 0.002) -> np.ndarray:
    """A closed outline in metres with round corners, as a dense line of points. Inner corners are rounded too."""
    from shapely.geometry import Polygon

    p = Polygon(points)
    if not p.is_valid:
        p = p.buffer(0)
    if p.geom_type != "Polygon":
        p = max(p.geoms, key=lambda q: q.area)
    if radius > 0:
        # A thin strap has no room for a large radius.
        r = min(radius, 0.45 * p.area / max(p.length / 2, 1e-9))
        q = p.buffer(-r, quad_segs=12).buffer(2 * r, quad_segs=12).buffer(-r, quad_segs=12)
        if q.geom_type == "Polygon" and not q.is_empty:
            p = q
    line = p.exterior
    n = max(int(line.length / step), 12)
    return np.array([line.interpolate(k / n, normalized=True).coords[0] for k in range(n)])


def band(line: np.ndarray, width: float) -> np.ndarray:
    """The outline of a strap that runs along a line."""
    from shapely.geometry import LineString

    q = LineString(line).buffer(width / 2, cap_style="flat", join_style="round", quad_segs=8)
    return np.array(q.exterior.coords)[:-1]


def endless(points: np.ndarray, turn: float, middle: float, more: float = 0.10) -> np.ndarray:
    """The outline of a closed ring around a limb, which goes on beyond both of its ends. `turn` is the way around the limb and
    `middle` the middle of the ring. The answer reaches `more` metres further than half a turn to each side."""
    from shapely import affinity
    from shapely.geometry import Polygon, box
    from shapely.ops import unary_union

    p = Polygon(points)
    p = p if p.is_valid else p.buffer(0)
    p = unary_union([affinity.translate(p, k * turn) for k in (-1, 0, 1)])
    p = p.intersection(box(middle - turn / 2 - more, -99, middle + turn / 2 + more, 99))
    if p.geom_type != "Polygon":
        p = max(p.geoms, key=lambda q: q.area)
    return np.array(p.exterior.coords)[:-1]


def along(p: np.ndarray, line: np.ndarray, closed: bool = True, block: int = 60000) -> tuple:
    """For each place the distance to a line, and how far along the line its nearest point lies."""
    import torch

    dev = "cuda" if torch.cuda.is_available() else "cpu"
    q, l = (torch.as_tensor(np.asarray(x), dtype=torch.float32, device=dev) for x in (p, line))
    a, b = (l, torch.roll(l, -1, 0)) if closed else (l[:-1], l[1:])
    ab = b - a
    size = (ab * ab).sum(1)
    run = torch.cat([torch.zeros(1, device=dev), size.sqrt().cumsum(0)])[:-1]
    block = max(1000, min(block, 36_000_000 // len(a)))
    far, where = [torch.zeros(0, device=dev)], [torch.zeros(0, device=dev)]
    for i in range(0, len(q), block):
        x = q[i : i + block, None] - a[None]
        t = ((x * ab).sum(2) / size.clamp_min(1e-18)).clamp(0, 1)
        d, k = ((x - t[..., None] * ab) ** 2).sum(2).min(1)
        far.append(d.sqrt())
        where.append(run[k] + t.gather(1, k[:, None])[:, 0] * size[k].sqrt())
    return tuple(torch.cat(x).cpu().numpy().astype(np.float64) for x in (far, where))


def beside(p: np.ndarray, line: np.ndarray, block: int = 60000) -> tuple:
    """For each place the distance to an open line, below 0 on its right side, and whether it lies beyond an end of the line."""
    import torch

    dev = "cuda" if torch.cuda.is_available() else "cpu"
    q, l = (torch.as_tensor(np.asarray(x), dtype=torch.float32, device=dev) for x in (p, line))
    a, ab = l[:-1], l[1:] - l[:-1]
    size = (ab * ab).sum(1).clamp_min(1e-18)
    block = max(1000, min(block, 36_000_000 // len(a)))
    far, beyond = [torch.zeros(0, device=dev)], [torch.zeros(0, dtype=torch.bool, device=dev)]
    for i in range(0, len(q), block):
        x = q[i : i + block, None] - a[None]
        t = (x * ab).sum(2) / size
        d, k = ((x - t.clamp(0, 1)[..., None] * ab) ** 2).sum(2).min(1)
        t, y = t.gather(1, k[:, None])[:, 0], x[torch.arange(len(k), device=dev), k]
        far.append(d.sqrt() * torch.where(ab[k, 0] * y[:, 1] - ab[k, 1] * y[:, 0] < 0, -1.0, 1.0))
        beyond.append(((k == 0) & (t < 0)) | ((k == len(a) - 1) & (t > 1)))
    return torch.cat(far).cpu().numpy().astype(np.float64), torch.cat(beyond).cpu().numpy()


def distance(p: np.ndarray, line: np.ndarray, closed: bool = True, block: int = 60000) -> np.ndarray:
    """The distance of each place to a line. For a closed outline it is positive inside and negative outside."""
    import torch

    dev = "cuda" if torch.cuda.is_available() else "cpu"
    q = torch.as_tensor(np.asarray(p), dtype=torch.float32, device=dev)
    l = torch.as_tensor(np.asarray(line), dtype=torch.float32, device=dev)
    a, b = (l, torch.roll(l, -1, 0)) if closed else (l[:-1], l[1:])
    ab = b - a
    size = (ab * ab).sum(1).clamp_min(1e-18)
    # A long outline takes the places in smaller steps, so that four garments fit on one graphics card.
    block = max(1000, min(block, 9_000_000 // len(a)))
    out = []
    for i in range(0, len(q), block):
        x = q[i : i + block, None] - a[None]
        t = ((x * ab).sum(2) / size).clamp(0, 1)
        d = ((x - t[..., None] * ab) ** 2).sum(2).amin(1).sqrt()
        if closed:
            y = q[i : i + block, 1, None]
            up = (a[None, :, 1] <= y) != (b[None, :, 1] <= y)
            dy = torch.where(ab[:, 1] == 0, torch.full_like(ab[:, 1], 1e-18), ab[:, 1])
            side = a[:, 0] + (y - a[:, 1]) * ab[:, 0] / dy
            inside = (up & (q[i : i + block, 0, None] < side)).sum(1) % 2 == 1
            d = torch.where(inside, d, -d)
        out.append(d)
    return torch.cat(out).cpu().numpy().astype(np.float64) if out else np.zeros(0)
