"""Writes hair styles and beards for Studio: `python hair_bank.py <mod folder> [style ...]`.

Each style becomes `mpfb_hair/<style>.kjkhair` and its pictures in `override`. The file holds the numbers of `hair_fit.py`, so
Studio can put the hair on any head and move it with every slider. `docs/HERO-CHARACTERS-PLAN.md` describes the format.

A beard follows the bones of the face. Its file names those bones, and it holds four of them with their shares for each point.
A mesh of the game follows 16 bones at most, so a beard has more than one part of the same name when it needs more bones.
"""
from __future__ import annotations

import argparse
import json
import os
import struct
from concurrent.futures import ProcessPoolExecutor
from functools import lru_cache
from pathlib import Path

import numpy as np

import common as c
import hair_fit
import stage

MOST_BONES = 16


def name_of(style: str) -> str:
    """The texture name of a style. A texture name has at most 16 characters, and `_rm` needs three of them."""
    return f"hr_{style.replace('_', '')}"[:13]


def folder_of(style: str) -> Path:
    beard = c.HERO / "beards" / style
    return beard if (beard / "hair.json").is_file() else c.HERO / "hair" / style


@lru_cache(2)
def skin_weights(gender: str) -> np.ndarray:
    import build_head

    return build_head.point_weights(build_head.Head(gender))


@lru_cache(2)
def face_bones(gender: str) -> tuple[list[str], np.ndarray, np.ndarray]:
    """The names of the head's bones, and for every point of the head model its four strongest bones and their shares."""
    import build_head

    w = skin_weights(gender)
    names = ["necklwr_g", "neck_g", "head_g", "eyela", "eyera"] + [f"fx_{b:02d}" for b in range(1, w.shape[1] - 4)]
    return names, *build_head.four(w)


def by_bones(f: np.ndarray, joint: np.ndarray, weight: np.ndarray) -> list[tuple[np.ndarray, list[int]]]:
    """Sorts triangles into groups that follow at most 16 bones each. A strip of hair stays in one group."""
    used = np.zeros((len(joint), int(joint.max()) + 1), bool)
    np.put_along_axis(used, joint, weight > 0, 1)
    mine = used[f].any(1)
    kinds, which = np.unique(mine, axis=0, return_inverse=True)
    which = which.ravel()
    count = np.bincount(which)
    best = None
    # A group starts at one triangle and takes in those that need the fewest new bones, until no other one fits. The start
    # decides how well this goes, so several orders are tried and the one with the fewest groups wins.
    for seed in range(24):
        rng = np.random.default_rng(seed)
        left, groups = set(range(len(kinds))), []
        while left:
            ids = np.array(sorted(left))
            # A triangle at the edge shares the fewest bones with the others.
            lonely = (kinds[ids].astype(int) @ kinds[ids].T.astype(int) @ count[ids]) * rng.uniform(0.5, 1.5, len(ids))
            first = int(ids[lonely.argmin()])
            bones, mine = kinds[first].copy(), [first]
            left.discard(first)
            while left:
                ids = np.array(sorted(left))
                new = (kinds[ids] & ~bones).sum(1)
                ok = bones.sum() + new <= MOST_BONES
                if not ok.any():
                    break
                # Among those with the fewest new bones, the one that shares the most comes first.
                k = int(ids[np.lexsort((-(kinds[ids] & bones).sum(1), np.where(ok, new, 99)))[0]])
                bones |= kinds[k]
                mine.append(k)
                left.discard(k)
            groups.append((bones, mine))
        if best is None or len(groups) < len(best):
            best = groups
    return [(np.nonzero(np.isin(which, ks))[0], [int(b) for b in np.nonzero(bones)[0]]) for bones, ks in best]


def write(style: Path, out: Path) -> int:
    meta = json.loads((style / "hair.json").read_text(encoding="utf8"))
    beard = meta.get("kind") == "beard"
    arrays, levels = [], []
    at = 0

    def add(a: np.ndarray, kind: str) -> dict:
        nonlocal at
        a = np.ascontiguousarray(a, dtype=kind)
        entry = {"at": at, "type": kind[1:], "shape": list(a.shape)}
        raw = a.tobytes()
        raw += b"\0" * (-len(raw) % 4)
        arrays.append(raw)
        at += len(raw)
        return entry

    for level in (0, 1):
        fit = hair_fit.HairFit(style, level)
        used, tri = np.unique(fit.tri, return_inverse=True)
        d = fit.d
        uv = d["uv"].astype(np.float64)
        loose = np.unique(d["f"][d["part"] == hair_fit.PARTS.index("loose")])
        uv[loose, 0] = (uv[loose, 0] - stage.LOOSE_FROM) / (1 - stage.LOOSE_FROM)
        if beard:
            names, joint, weight = face_bones(meta["gender"])
            joint, weight = joint[d["source"]], weight[d["source"]]
            # Very small shares move nothing that can be seen, and every bone may cost another mesh.
            weight = np.where(weight < 0.03, 0, weight)
            weight = weight / weight.sum(1, keepdims=True)
            bones = {"joint": add(joint, "<u2"), "weight": add(weight, "<f4")}
        else:
            bones = {"bones": add(hair_fit.bone_shares(fit, skin_weights(meta["gender"])), "<f4")}
        parts, order = [], []
        for k, n in enumerate(hair_fit.PARTS):
            tris = np.nonzero(d["part"] == k)[0]
            groups = by_bones(d["f"][tris], joint, weight) if beard and len(tris) else [(np.arange(len(tris)), None)]
            for ids, joints in groups:
                if len(ids):
                    parts.append({"name": n, "first": sum(len(o) for o in order), "triangles": len(ids), **({"joints": joints} if joints else {})})
                    order.append(tris[ids])
        order = np.concatenate(order)
        levels.append({
            "points": len(fit.v),
            "parts": parts,
            "v": add(fit.v, "<f4"), "n": add(d["n"], "<f4"), "uv": add(np.c_[uv[:, 0], 1 - uv[:, 1]], "<f4"),
            "f": add(d["f"][order], "<u2" if len(fit.v) < 65536 else "<u4"),
            "swing": add(d["swing"], "<f4"), **bones,
            "controls": add(fit.controls, "<u2"), "control_rest": add(fit.rest[fit.controls], "<f4"), "share": add(fit.share, "<f2"),
            "skin": add(used, "<u2"), "skin_rest": add(fit.rest[used], "<f4"),
            "tri": add(tri.reshape(fit.tri.shape), "<u2"), "bary": add(fit.bary, "<f4"), "near": add(fit.near, "<f4"),
        })
    head = {"version": 1, "id": style.name, "label": meta["label"], "gender": meta["gender"], "texture": name_of(style.name),
            "keys": stage.hair_keys(style), "sources": meta.get("sources", []), "levels": levels}
    if beard:
        head |= {"kind": "beard", "bone_names": face_bones(meta["gender"])[0]}
    text = json.dumps(head, separators=(",", ":")).encode("utf-8")
    text += b" " * (-(len(text) + 12) % 16)
    out.parent.mkdir(parents=True, exist_ok=True)
    tmp = out.with_suffix(".tmp")
    tmp.write_bytes(b"KJKHAIR1" + struct.pack("<I", len(text)) + text + b"".join(arrays))
    os.replace(tmp, out)
    return out.stat().st_size


def one(style: str, mod: Path) -> str:
    """The file and the pictures of one style."""
    size = write(folder_of(style), mod / "mpfb_hair" / f"{style}.kjkhair")
    for args, more in stage.hair_textures(folder_of(style), name_of(style), mod / "override"):
        stage.compile_texture(*args, **more)
    return f"{style}: {size / 1e6:.1f} MB"


def main() -> None:
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("mod", type=Path)
    p.add_argument("styles", nargs="*")
    p.add_argument("--jobs", type=int, default=3)
    a = p.parse_args()
    made = [f.parent.name for root in ("hair", "beards") for f in sorted((c.HERO / root).glob("*/hair_rm.txi"))]
    styles = a.styles or [s for s in made if s[0] != "_" and not s.endswith("_v1")]
    with ProcessPoolExecutor(a.jobs) as pool:
        for line in pool.map(one, styles, [a.mod.resolve()] * len(styles)):
            print(line, flush=True)


if __name__ == "__main__":
    main()
