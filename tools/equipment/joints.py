"""Helper joints for stiff plates that lie over a bent joint of the body, such as a knee guard.

A plate on one bone stands off when the knee bends far. On a normal mix of two bones it would shrink, because the mix of two
turned bones is smaller than each of them. A helper joint is the pure rotation that lies nearest to such a mix. It turns half as
far as the knee, and it goes where the skin below the middle of the plate goes, so the plate keeps its size and its place.

With `M` as the mix of what the bones do, `R` as the rotation nearest to it and `c` as the middle of the plate, a helper joint
moves a point `x` to `R (x - c) + M(c)`.

In the files of a garment a helper joint is one more bone. Its name holds all that is needed to work it out:

    joint:knee_frame_l|lthigh_g 0.52|lshin_g 0.48|0.1021 0.4873 0.0644

The last part is `c` on the base body in metres. X goes to the character's left, Y up and Z to the front.
"""
from __future__ import annotations

import numpy as np

START = "joint:"


def name(part: str, shares: dict, centre) -> str:
    return START + "|".join([part, *(f"{b} {s:.4f}" for b, s in shares.items()), " ".join(f"{x:.4f}" for x in centre)])


def read(text: str) -> tuple[str, dict, np.ndarray]:
    """The part, the shares of the bones and the middle of a helper joint."""
    part, *shares, centre = text[len(START) :].split("|")
    shares = {b: float(s) for b, s in (x.split() for x in shares)}
    total = sum(shares.values())
    return part, {b: s / total for b, s in shares.items()}, np.array(centre.split(), float)


def is_joint(text: str) -> bool:
    return str(text).startswith(START)


def one(moves, shares, centre) -> np.ndarray:
    """What one helper joint does: ... x 3 x 4. `moves` is ... x bones x 3 x 4, and `shares` has one number for each bone."""
    m = np.einsum("...bij,b->...ij", moves, shares)
    u, _, v = np.linalg.svd(m[..., :3])
    u = u * np.stack([np.ones(u.shape[:-2]), np.ones(u.shape[:-2]), np.linalg.det(u @ v)], -1)[..., None, :]
    turn = u @ v
    return np.concatenate([turn, (np.einsum("...ij,j->...i", m[..., :3] - turn, centre) + m[..., 3])[..., None]], -1)


def place(moves, have: list, want: list) -> np.ndarray:
    """What the bones and the helper joints in `want` do: ... x wanted x 3 x 4. `moves` holds the ordinary bones, which `have` names."""
    moves = np.asarray(moves, float)
    at = {b: i for i, b in enumerate(have)}
    out = np.empty((*moves.shape[:-3], len(want), 3, 4))
    for k, n in enumerate(want):
        if not is_joint(n):
            out[..., k, :, :] = moves[..., at[n], :, :]
            continue
        _, shares, centre = read(n)
        s = np.zeros(len(have))
        for b, x in shares.items():
            s[at[b]] = x
        out[..., k, :, :] = one(moves, s, centre)
    return out
