"""Makes a hair style that fits below a hat: `python hair_under.py <hat> <style folder or name> ...`.

Hair that the hat covers is pressed against the scalp, so that it stays inside. Hair that starts below the band keeps its
form farther down, and it widens at most as fast as a slope of 40 degrees. A tail that starts below the hat comes out at
the neck. Triangles that lie more than 25 mm inside the opening can never be seen and are left out.

The result is a style folder like any other. `hair_fit.py` and `hair_bank.py` can use it as it is, so the engine only has
to choose another hair file when the character puts the hat on.
"""
from __future__ import annotations

import json
import os
import sys
from pathlib import Path

import numpy as np

import core as c
import headwear
import rays

SLOPE = 0.85       # How fast hair may widen with the distance from the hat's opening.
INSIDE = 0.0030    # Pressed hair stays this far below the hat.
DEEP = 0.025       # Hair this far inside the opening is never seen.
SHOW = 0.13        # A hat farther from the scalp than this does not press the hair.


def style_folder(name: str) -> Path:
    p = Path(name)
    return p if p.is_dir() else c.HERO / "hair" / name


def target(hat_name: str, style: str) -> Path:
    return c.OUTFITS / "hair" / f"{Path(style).name}_{hat_name}"


class Under:
    """The room below a hat on one head."""

    def __init__(self, hat: headwear.Hat, head_v: np.ndarray) -> None:
        head = hat.head
        m = hat.numbers(head_v - head.v)
        self.head_v, self.f = head_v, head.f
        self.hat = hat.v + headwear.ways(hat.v, hat.middle) @ m
        self.hat_f = hat.g.f
        self.n = c.normals(head_v, self.f)
        ids = head.used
        ids = ids[head_v[ids][:, 1] > self.hat[:, 1].min() - 0.03]
        self.room = np.full(len(head_v), np.inf)
        self.room[ids] = rays.first_hit(head_v[ids], self.n[ids], self.hat, self.hat_f, SHOW)[0]
        # The ears are not scalp. Hair behind them is, and the band goes over it.
        self.covered = np.nonzero(np.isfinite(self.room) & (self.room > 0.0005))[0]
        self.open = np.setdiff1d(ids, self.covered)

    def feet(self, p):
        return headwear.signed(p, self.head_v, self.f)

    def cap(self, foot: np.ndarray) -> np.ndarray:
        """How far from the scalp hair may be, for places on the scalp."""
        q, d = self.head_v[self.covered], self.room[self.covered] - INSIDE
        out = np.empty(len(foot))
        for i in range(0, len(foot), 2000):
            far = np.sqrt(np.maximum(((foot[i : i + 2000, None] - q[None]) ** 2).sum(2), 0))
            out[i : i + 2000] = (d + SLOPE * far).min(1)
        return np.maximum(out, 0.0008)

    def depth_in(self, foot: np.ndarray) -> np.ndarray:
        """How far a place on the scalp is inside the hat's opening. Outside it is 0."""
        near = c.B.cKDTree(self.head_v[self.open]).query(foot)[0]
        on = c.B.cKDTree(self.head_v[self.covered]).query(foot)[0]
        return np.where(on < near, near, 0.0)


def pressed(x: np.ndarray) -> np.ndarray:
    """Heights as a share of the room: the lower half stays, and everything above is packed into the upper half."""
    return np.where(x < 0.5, x, 0.5 + 0.5 * np.tanh((x - 0.5) / 0.5))


def press(under: Under, v: np.ndarray, f: np.ndarray):
    """The hair's new points, and which triangles nobody can see."""
    foot, _, _, way, h = under.feet(v)
    cap = under.cap(foot)
    high = np.maximum(h, 0)
    new = np.where(high > 0.5 * cap, pressed(high / cap) * cap, h)
    out = v + way * (new - h)[:, None]
    # Neighbours whose nearest scalp places jump apart would tear a lock, so the way is evened out a little.
    move = out - v
    near = c.adjacency(f, len(v))
    many = np.maximum(np.asarray(near.sum(1)).ravel(), 1)
    for _ in range(3):
        move = 0.5 * move + 0.5 * (near @ move) / many[:, None]
    out = v + move
    # A moved point may have another nearest place on the scalp, so the last step is repeated.
    for _ in range(4):
        foot, _, _, way, h = under.feet(out)
        # The line from the scalp to the hair must not meet the hat, for example where the brim dips.
        meets = rays.first_hit(foot + 3e-4 * way, way, under.hat, under.hat_f, SHOW)[0]
        out = out - way * np.maximum(h - np.minimum(under.cap(foot), np.maximum(meets - INSIDE, 0.0005)), 0)[:, None]
    hide = (under.depth_in(foot) > DEEP)[f].all(1)
    return out, hide


def make(hat: headwear.Hat, style: str) -> Path:
    """Writes the style folder for the hair below the hat."""
    import hair_fit

    src = style_folder(style)
    meta = json.loads((src / "hair.json").read_text(encoding="utf8"))
    under = Under(hat, headed(hair_fit.rest_head(src), hat.head))
    out = target(hat.settings["name"], src.name)
    out.mkdir(parents=True, exist_ok=True)
    for file in ("hair.npz", "hair_lod1.npz"):
        d = dict(np.load(src / file))
        v, hide = press(under, d["v"].astype(np.float64), d["f"])
        moved = np.linalg.norm(v - d["v"], axis=1)
        if file == "hair.npz":
            c.say(f"  {src.name}: {100 * (moved > 0.001).mean():.0f} % of the points were pressed, by up to {1000 * moved.max():.0f} mm. "
                  f"{hide.sum()} of {len(hide)} triangles are left out")
        d["v"], d["f"], d["part"] = v.astype(np.float32), d["f"][~hide], d["part"][~hide]
        new = out / (file[:-4] + ".new.npz")
        np.savez(new, **d)
        os.replace(new, out / file)
    meta |= {"name": out.name, "label": f'{meta["label"]}, below {hat.settings["label"]}', "head": str(src.parent / "_fit" / meta["head"]),
             "below": hat.settings["name"], "style": src.name}
    (out / "hair.json").write_text(json.dumps(meta, indent=2), encoding="utf8")
    for f in src.iterdir():
        if f.suffix in (".png", ".txi", ".txt") and f.name != "sheet.png":
            # The pictures are the same files on disk, so they need no room of their own.
            (out / f.name).unlink(missing_ok=True)
            os.link(f, out / f.name)
    return out


def headed(v: np.ndarray, head: headwear.Head) -> np.ndarray:
    """The style's own head. Points that its file does not hold stay where the base head has them."""
    return np.where((np.abs(v).sum(1) > 0)[:, None], v, head.v)


def check(hat: headwear.Hat, folder: Path, count: int = 30, seed: int = 3) -> dict:
    """How many hair points come out through the hat on the base head and on random heads."""
    import hair_fit

    fit = hair_fit.HairFit(folder)
    used = np.unique(fit.d["f"])
    moves = hat.head.face
    names = sorted({n.rsplit(":", 1)[0] for n in moves})
    r = np.random.default_rng(seed)
    worst, deep = 0.0, 0.0
    first = None
    for k in range(count + 1):
        x = np.zeros(len(names)) if k == 0 else np.clip(r.normal(0, 0.45, len(names)), -1, 1)
        parts = [(f"{n}:{'pos' if q > 0 else 'neg'}", abs(q)) for n, q in zip(names, x)]
        head = hat.head.v + sum((w * moves[n] for n, w in parts), np.zeros_like(hat.head.v))
        v = fit.moved(head)[used]
        foot, _, _, way, h = headwear.signed(v, head, hat.head.f)
        ok = h > 0.0005
        hit = rays.first_hit(foot[ok], way[ok], hat.on(parts), hat.g.f, SHOW)[0]
        out = np.maximum(h[ok] - hit, 0)
        out[~np.isfinite(hit)] = 0
        share = float((out > 0.0003).mean())
        first = share if first is None else first
        worst, deep = max(worst, share), max(deep, float(out.max()))
    got = {"hair through the hat, base head %": 100 * first, f"worst of {count} random heads %": 100 * worst, "farthest mm": 1000 * deep}
    c.say("    " + ", ".join(f"{k} {x:.2f}" for k, x in got.items()))
    return got


if __name__ == "__main__":
    the_hat = headwear.fit(sys.argv[1])
    for s in sys.argv[2:]:
        check(the_hat, make(the_hat, s))
