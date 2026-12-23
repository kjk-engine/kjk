"""Work on whole pictures on the graphics card: `from gpu import xp, blur, nearest`.

A skin has 11 million texels. On the processor, one skin took 5 to 10 minutes and 6 GB of memory. `xp` has the functions of NumPy, but
its arrays lie on the graphics card. NumPy's own functions, such as `np.exp`, also take these arrays and leave them there. An array
of NumPy and one of the graphics card cannot be mixed, so `row` and `up` bring numbers over, and `down` brings them back.

`uv pip install cupy-cuda13x` brings the library. It needs CUDA 13, which is installed on this computer.
"""
from __future__ import annotations

import os
from concurrent.futures import ThreadPoolExecutor
from functools import lru_cache
from pathlib import Path

import cupy as xp
import cv2
import numpy as np
from cupyx.scipy import ndimage
from cupyx.scipy.spatial import KDTree
from PIL import Image

Image.MAX_IMAGE_PIXELS = None
# The library keeps memory that is free again, up to this much. Other programs use the graphics card at the same time.
# With less than it needs, a tool stops with an error. A finished skin needs up to 4.4 GB (`KJK_GPU_GB=4.4`).
MOST = float(os.environ.get("KJK_GPU_GB", "5.5"))
xp.get_default_memory_pool().set_limit(size=int(MOST * 2**30))
_writer = ThreadPoolExecutor(4)
_open: list = []


def up(a, kind="f4") -> xp.ndarray:
    return xp.asarray(a, dtype=kind)


def row(*x) -> xp.ndarray:
    """A few numbers side by side, for example one for each colour."""
    return xp.asarray(x, dtype="f4")


def down(a) -> np.ndarray:
    return xp.asnumpy(a)


def blur(a: xp.ndarray, size: float) -> xp.ndarray:
    """The same as OpenCV's `GaussianBlur`. The third axis, such as the colours, is not blurred."""
    if a.ndim == 3:
        out = xp.empty(a.shape, "f4")
        for k in range(a.shape[2]):
            out[..., k] = blur(a[..., k], size)
        return out
    out = a.astype(xp.float32, copy=False)
    for axis in (0, 1):
        out = ndimage.gaussian_filter1d(out, size, axis=axis, mode="mirror", truncate=4.0)
    return out


def average(a: xp.ndarray, n: int) -> xp.ndarray:
    """The mean of the `n` by `n` texels around each texel."""
    return ndimage.uniform_filter(a, (n, n) + (1,) * (a.ndim - 2), mode="mirror")


def grown(mask: xp.ndarray, radius: float) -> xp.ndarray:
    """1 wherever a texel of the mask is at most `radius` texels away, and 0 elsewhere."""
    far = cv2.distanceTransform((~down(mask)).astype(np.uint8), cv2.DIST_L2, cv2.DIST_MASK_PRECISE)
    return up(far <= radius + 0.25)


def half(a: xp.ndarray) -> xp.ndarray:
    """The picture at half its size."""
    return 0.25 * (a[::2, ::2] + a[1::2, ::2] + a[::2, 1::2] + a[1::2, 1::2])


def nearest(points: xp.ndarray, p: xp.ndarray, k: int, most: float = np.inf) -> tuple[xp.ndarray, xp.ndarray]:
    """The distances from `p` to its `k` nearest `points`, and their numbers. The search is exact."""
    tree = KDTree(up(points))
    d, i = xp.empty((len(p), k), xp.float32), xp.empty((len(p), k), xp.int32)
    for s in range(0, len(p), 4_000_000):
        a, b = tree.query(p[s : s + 4_000_000], k=k, distance_upper_bound=most)
        d[s : s + 4_000_000], i[s : s + 4_000_000] = a.reshape(-1, k), b.reshape(-1, k)
    return d, i


@lru_cache(maxsize=16)
def _read(f: Path, when: int, mode: str) -> np.ndarray:
    return np.asarray(Image.open(f).convert(mode))


def read(f: Path, mode: str = "RGB", size: int | None = None) -> xp.ndarray:
    """A picture with values from 0 to 255. Pictures that were read before come from memory, unless they changed."""
    a = _read(f, f.stat().st_mtime_ns, mode).astype(np.float32)
    if size and a.shape[0] != size:
        a = cv2.resize(a, (size, size), interpolation=cv2.INTER_LINEAR)
    return up(a)


def save(f: Path, a: xp.ndarray) -> None:
    """Writes a picture with values from 0 to 255 while the work goes on. `finish` waits for all of them.

    A new file takes the place of the old one, because another folder may hold a link to the old file.
    """
    b = down(xp.clip(a + 0.5, 0, 255).astype(xp.uint8))
    if b.ndim == 3:
        b = b[..., [2, 1, 0, 3][: b.shape[2]]]

    def write() -> None:
        ok, data = cv2.imencode(".png", b, [cv2.IMWRITE_PNG_COMPRESSION, 2])
        if not ok:
            raise OSError(f"{f} could not be written")
        part = f.with_name(f.name + ".new")
        part.write_bytes(data.tobytes())
        os.replace(part, f)

    _open.append(_writer.submit(write))


def finish() -> None:
    while _open:
        _open.pop(0).result()
