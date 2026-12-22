"""Writes which points of a body and of its clothes swing softly, so that the chest moves in the same way with and without clothes.

    python soft.py <mod folder> [--only name ...]

The command writes `mpfb_gear/soft_<gender>.kjkphys` for the body and its sports underwear, and `mpfb_gear/<outfit>.kjkphys` for every outfit
in the mod. The format is the engine's own (`KJKP0001` in `crates/character_gen/src/soft_body.rs`): for each mesh the points that move, with
four weights for the left and right breast and the left and right buttock.

The weights of the body come from the file of the earlier bodies in `mod_mhr_character`. Each point takes them from the closest place there.
A point of a garment takes the weights of the closest place on the skin, so skin and cloth swing together.
"""
from __future__ import annotations

import argparse
import functools
import struct
from pathlib import Path

import numpy as np

import core as c
from model_space import BANK, places, to_body
from outfit import Result
from wardrobe import CACHE, unpacked, replace_bytes

OLD = c.HERO.parent / "mod_mhr_character"
MAGIC = b"KJKP0001"


def read(path: Path) -> dict:
    """The weights of every mesh as {name: (number of points, points, weights)}."""
    raw, at = path.read_bytes(), 8
    if raw[:8] != MAGIC:
        raise SystemExit(f"{path} has another format")

    def take(kind: str):
        nonlocal at
        got = struct.unpack_from("<" + kind, raw, at)
        at += struct.calcsize("<" + kind)
        return got[0]

    def text() -> str:
        nonlocal at
        n = take("H")
        at += n
        return raw[at - n : at].decode()

    text()
    out = {}
    for _ in range(take("H")):
        take("B")
        name, points, n = text(), take("I"), take("I")
        i = np.frombuffer(raw, "<u4", n, at)
        w = np.frombuffer(raw, "u1", 4 * n, at + 4 * n).reshape(n, 4)
        at += 8 * n
        out[name] = (points, i, w)
    return out


def write(path: Path, prefix: str, meshes: dict) -> int:
    """Writes the weights between 0 and 1 of every mesh. Returns how many points move."""
    word = lambda s: struct.pack("<H", len(s)) + s.encode()  # noqa: E731
    out, count = [MAGIC, word(prefix), struct.pack("<H", len(meshes))], 0
    for name, w in meshes.items():
        w = np.clip(np.rint(255 * w), 0, 255).astype("u1")
        i = np.nonzero(w.any(1))[0].astype("<u4")
        out += [b"\0", word(name), struct.pack("<II", len(w), len(i)), i.tobytes(), w[i].tobytes()]
        count += len(i)
    replace_bytes(path, b"".join(out))
    return count


def step(low: float, high: float, x):
    t = np.clip((x - low) / (high - low), 0, 1)
    return t * t * (3 - 2 * t)


@functools.lru_cache
def of_skin(gender: str) -> np.ndarray:
    """The four weights of every point of our body."""
    stem = c.BODY_MODEL[gender]
    at = places(unpacked(OLD / "override" / f"{stem}.mdl", CACHE / "soft" / gender))
    table = read(OLD / "mpfb_morphs" / f"{BANK[gender]}.kjkphys")
    v, w = [], []
    for name, (p, _) in at.items():
        if name not in table or "underwear" in name:
            continue
        points, i, own = table[name]
        if points != len(p):
            raise SystemExit(f"{name}: the weights belong to another model")
        full = np.zeros((points, 4))
        full[i] = own / 255
        v.append(p)
        w.append(full)
    v, w = np.concatenate(v), np.concatenate(w)
    b = c.body(gender)
    # The old models rest in one of the two forms of the chest. The closer one is the right one.
    forms = [b["v"], b["v"] + b["held"]]
    tree = c.B.cKDTree(v)
    found = [tree.query(x, k=4) for x in forms]
    d, i = min(found, key=lambda t: np.percentile(t[0][:, 0], 95))
    c.say(f"{gender}: {100 * np.mean(d[:, 0] < 0.01):.0f}% of the body's points lie within 1 cm of the old model. The others are mostly the head, which the old model does not have.")
    near = 1 / (d + 1e-4) ** 2
    # The head is not in the old models. Points that far away do not swing.
    return (w[i] * near[..., None]).sum(1) / near.sum(1)[:, None] * (d[:, :1] < 0.01)


@functools.lru_cache
def surface(gender: str):
    b = c.body(gender)
    return c.B.Surface(b["v"] + b["held"], b["f"], 16), b["f"]


def at_skin(gender: str, v: np.ndarray) -> np.ndarray:
    """The weights at the places of the skin that are closest to `v`."""
    shape, f = surface(gender)
    p, t = shape.closest(v)[:2]
    b = c.body(gender)
    x = (b["v"] + b["held"])[f[t]]
    # The shares of the triangle's corners at the closest place.
    e0, e1, e2 = x[:, 1] - x[:, 0], x[:, 2] - x[:, 0], p - x[:, 0]
    d00, d01, d11 = (e0 * e0).sum(1), (e0 * e1).sum(1), (e1 * e1).sum(1)
    d20, d21 = (e2 * e0).sum(1), (e2 * e1).sum(1)
    whole = np.maximum(d00 * d11 - d01 * d01, 1e-18)
    s1, s2 = (d11 * d20 - d01 * d21) / whole, (d00 * d21 - d01 * d20) / whole
    share = np.clip(np.stack([1 - s1 - s2, s1, s2], 1), 0, 1)
    return (of_skin(gender)[f[t]] * (share / share.sum(1)[:, None])[..., None]).sum(1)


def body(gender: str, mod: Path) -> str:
    at = places(unpacked(mod / "override" / f"{c.BODY_MODEL[gender]}.mdl", CACHE / "soft" / f"{gender}_now"))
    meshes = {}
    for name, (v, _) in at.items():
        w = at_skin(gender, v)
        if "underwear" in name:
            # The band below the chest and the waistband hold on to the body.
            y, z = 1000 * v[:, 1], 1000 * v[:, 2]
            w[:, :2] *= (step(1198, 1218, y) * (1 - step(1292, 1318, y)) * step(45, 75, z))[:, None]
            w[:, 2:] *= (1 - step(948, 968, y))[:, None]
        meshes[name] = w
    return f"{write(mod / 'mpfb_gear' / f'soft_{gender}.kjkphys', BANK[gender], meshes)} points swing"


def outfit(r: Result, model: str, mod: Path) -> str:
    at = places(unpacked(mod / "override" / f"{model}.mdl", CACHE / "soft" / model))
    meshes = {name: at_skin(r.gender, v) for name, (v, _) in at.items()}
    return f"{write(mod / 'mpfb_gear' / f'{r.name}.kjkphys', BANK[r.gender], meshes)} points swing"


def main() -> None:
    import json

    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("mod", type=Path)
    p.add_argument("--only", nargs="*", help="female, male or the name of an outfit")
    a = p.parse_args()
    gear = a.mod / "mpfb_gear"
    for g in c.GENDERS:
        if (not a.only or g in a.only) and (gear / f"body_{g}.kjkgear").is_file():
            c.say(f"{g} body: {body(g, a.mod)}")
    for f in sorted(gear.glob("*.kjkgear")):
        raw = f.read_bytes()
        head = json.loads(raw[12 : 12 + struct.unpack_from("<I", raw, 8)[0]])
        if head["kind"] == "outfit" and (not a.only or f.stem in a.only):
            c.say(f"{f.stem}: {outfit(Result(f.stem), head['model'], a.mod)}")


if __name__ == "__main__":
    main()
