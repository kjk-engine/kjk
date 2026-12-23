"""Smooths the bones' shares where the skin of practice faces turns over: `python untwist.py 76 [CHARACTER.json ...] [--rounds 12]`.

The shares of the bones are solved on the average head, and every other head uses the same shares. On some heads a wide eye or a
pulled mouth corner then folds a few triangles of the skin onto their backs. This tool shows every emotion of the engine, and a blink
in it, on 28 random faces and on the characters that it is given. Where a triangle shows its back, the points around it take
shares that lie between their own and those of their neighbours. It repeats that until nothing turns over or the rounds are used up.

Run it after `face_bones.py`. It writes `face_bones_N.npz` and `face_rig.npz` again. A round needs about two and a half minutes.
"""
from __future__ import annotations

import argparse
import json
import multiprocessing
from pathlib import Path

import check_emotions  # First, because it limits the threads of each process.
import numpy as np

import check_smile
import common as c
import expressions as ex
import face_bones as fb
import lids_meet
import rig_fit
import turned
from face_sliders import SLIDERS
from settle import Smoother


def _poses(face) -> tuple[np.ndarray, np.ndarray]:
    """A face, and the turn (9 numbers) and slide (3 numbers) of its bones in every emotion and in the blink on it."""
    rig = rig_fit.rig()
    v, eyes, m, meet = face
    p, out = rig.pivots(v, eyes), []
    for w in check_smile.emotions().values():
        w = ex.both_sides(w, rig.names)
        for mm, ww in ((m, w), (np.concatenate([m, meet], 2), np.concatenate(lids_meet.closing(rig.names, m, w)))):
            x = mm @ ww
            r = ex.rotation(x[:, 3:])
            out.append(np.concatenate([r.reshape(-1, 9), p + x[:, :3] - np.einsum("bij,bj->bi", r, p)], 1))
    return v, np.stack(out)


def _random(job: tuple[str, int]):
    gender, seed = job
    ids = [s.id for s in SLIDERS]
    x = np.clip(np.random.default_rng(seed).normal(0, 0.35, len(ids)), -0.9, 0.9)
    return _poses(check_emotions.Faces(gender).face(dict(zip(ids, x))))


def _character(file: str):
    import character

    h = character.head(json.loads(Path(file).read_text(encoding="utf-8")), Path(file).parent)
    return _poses((h.unplace(h.placed), h.unplace(h.eyes), h.matrices, h.meet))


_shares: np.ndarray | None = None


def _begin(w: np.ndarray) -> None:
    global _shares
    _shares = w


def _look(face) -> tuple[np.ndarray, int]:
    """How often a turned triangle touches each point of the head, and how many triangles turn over in all."""
    v0, poses = face
    f, hit, n = turned.triangles()[1], np.zeros(len(v0)), 0
    for t in poses:
        x = _shares @ t
        k = turned.turned(np.einsum("nij,nj->ni", x[:, :9].reshape(-1, 3, 3), v0) + x[:, 9:], v0)
        np.add.at(hit, f[k].ravel(), 1)
        n += int(k.sum())
    return hit, n


def smooth(b: fb.Bones, faces: list, rounds: int, jobs: int = 3) -> None:
    step = Smoother(b.ids, b.rest * 1000).step
    w, start = b.w.astype(np.float64), b.w.astype(np.float64)
    all_ = rig_fit.rig().w.copy()
    for r in range(rounds + 1):
        all_[b.ids] = 0
        all_[b.ids, : w.shape[1]] = w
        with multiprocessing.Pool(jobs, _begin, (all_,)) as pool:
            found = pool.map(_look, faces, 1)
        hit = sum(h for h, _ in found)[b.ids] > 0
        print(f"round {r}: {sum(n for _, n in found)} triangles turn over on {sum(n > 0 for _, n in found)} of {len(faces)} faces,"
              f" largest change of a share {np.abs(w - start).max():.2f}", flush=True)
        if r == rounds or not hit.any():
            break
        step(w, hit)
    b.w = w.astype(b.w.dtype)


def main() -> None:
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("bones", type=int)
    p.add_argument("characters", nargs="*")
    p.add_argument("--rounds", type=int, default=12)
    p.add_argument("--faces", type=int, default=14, help="how many random faces of each gender")
    a = p.parse_args()
    b, file = fb.load(a.bones), c.HERO / f"face_bones_{a.bones}.npz"
    with multiprocessing.Pool(3) as pool:
        faces = pool.map(_random, [(g, 1000 + k) for g in c.GENDERS for k in range(a.faces)], 1) + pool.map(_character, a.characters, 1)
    smooth(b, faces, a.rounds)
    np.savez(file, **(dict(np.load(file)) | {"w": b.w}))
    fb.write_rig(b, c.HERO / "face_rig.npz")


if __name__ == "__main__":
    main()
