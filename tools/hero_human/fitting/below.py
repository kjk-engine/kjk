"""The outfits that are worn below another one, for example shoes below trousers. They are fitted first and stay as they are."""
from __future__ import annotations

import numpy as np

import core as c
import motion as mo


class Below:
    """Several fitted outfits as one mesh."""

    def __init__(self, outfits: list) -> None:
        self.outfits = outfits
        at = np.cumsum([0] + [len(o.v) for o in outfits])
        parts = np.cumsum([0] + [int(o.part.max()) + 1 for o in outfits])
        self.v = np.concatenate([o.v for o in outfits])
        self.f = np.concatenate([o.f + a for o, a in zip(outfits, at)])
        self.out = np.concatenate([o.out for o in outfits])
        self.part = np.concatenate([o.part + p for o, p in zip(outfits, parts)])
        self.w = np.concatenate([o.w for o in outfits])
        self.faces = np.cumsum([0] + [len(o.f) for o in outfits])

    def on(self, parts) -> np.ndarray:
        """The lower outfits on the body of a list of (channel, weight)."""
        return np.concatenate([o.on([(n, w) for n, w in parts if n in o.at]) for o in self.outfits])

    def posed(self, v: np.ndarray, bones: np.ndarray):
        """The lower outfits in a pose, and the way outward there."""
        go = lambda x: mo.skin(x, self.w, bones[None])[0].cpu().numpy().astype(float)  # noqa: E731
        y = go(v)
        return y, c.unit(go(v + 1e-3 * self.out) - y)

    def split(self, faces: np.ndarray) -> dict:
        """A value for each triangle, sorted by outfit."""
        return {o.name: faces[a:b] for o, a, b in zip(self.outfits, self.faces[:-1], self.faces[1:])}
