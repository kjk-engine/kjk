"""Writes numbers that the character creator of Studio is compared with.

    python tools/creator_reference.py <hero_human folder> <mod folder> <output folder>

The hero_human folder holds the Python tools that make the slider banks, the hair files and the skins. The mod folder holds
the banks and hair files that they made. This script works out 20 random characters with the Python code: the moved points
and bones, the hair on three of the heads, and five skins. Then run the test, which reads the output folder:

    KJK_CREATOR_REFERENCE=<output folder> cargo test -p approved_tests --features rig --test character_creator -- --ignored --nocapture
"""
from __future__ import annotations

import json
import sys
from concurrent.futures import ProcessPoolExecutor
from functools import lru_cache
from pathlib import Path

import numpy as np

TOOLS, MOD, OUT = (Path(p).resolve() for p in sys.argv[1:4])
sys.path.insert(0, str(TOOLS))

import common as c  # noqa: E402
import hair_fit  # noqa: E402
import skin_layers  # noqa: E402
from head_bank import Bank  # noqa: E402

BONE_ORDER = {"body": 0, "head": 1}
# A style that was made on the other gender's head has the longest way to go.
STYLES = {"female": ("bastila", "long_female", "short_male"), "male": ("carth", "afro", "bob_female")}


def weights(bank: Bank, person: dict) -> dict[str, float]:
    w = dict.fromkeys(bank.channels, 0.0)
    for s in bank.extra["sliders"]:
        x = person["sliders"].get(s["id"], s.get("default", 0.0))
        name = s["pos"] if x >= 0 else s["neg"]
        if name in w:
            w[name] += abs(x)
    for s in bank.extra.get("shapes", []):
        w[s["channel"]] += person["shapes"].get(s["id"], 0.0)
    for name, (a, b) in bank.extra.get("corrections", {}).items():
        w[name] = w[a] * w[b]
    for g in bank.extra.get("guards", []):
        rows = [r["base"] + sum(k * w.get(n, 0.0) for n, k in r["of"].items()) for r in g["rows"]]
        strength = max(0.0, -min(rows))
        for n, k in g["add"].items():
            if n in w:
                w[n] += k * strength
    return w


def total(bank: Bank, w: dict[str, float]):
    """The moves of all points, normals and bones for the weights of the channels."""
    first = np.cumsum([0] + [m[2] for m in bank.meshes])
    pos, nrm = np.zeros((first[-1], 3)), np.zeros((first[-1], 3))
    bones = {k: {} for k in ("bones", "bind")}
    for name, x in w.items():
        for key, out in bones.items():
            for side, node, *d in bank.extra.get(key, {}).get(name, []):
                at = (BONE_ORDER[side], node.lower())
                out[at] = out.get(at, 0.0) + x * np.asarray(d)
        if x == 0:
            continue
        for mesh, scale, ids, dp, dn in bank.channels[name]:
            pos[first[mesh] + ids] += dp.astype(np.float64) * scale * x
            nrm[first[mesh] + ids] += dn.astype(np.float64) * 2 / 127 * x
    order = sorted(set(bones["bones"]) | set(bones["bind"]))
    zero = np.zeros(3)
    return pos, nrm, *(np.array([bones[k].get(o, zero) for o in order]) for k in ("bones", "bind")), first


def random_person(bank: Bank, r: np.random.Generator, round_: int) -> dict:
    sliders = bank.extra["sliders"]
    # Half of the characters are likely ones, and half have their sliders anywhere up to 1.5 times the range.
    likely = np.clip(r.normal(0, 0.35, len(sliders)), -0.9, 0.9)
    x = likely if round_ % 2 == 0 else r.uniform(-1.5, 1.5, len(sliders))
    shapes = {s["id"]: round(float(r.uniform(0, 1)), 3) for s in bank.extra.get("shapes", [])[round_ : round_ + 2]}
    return {"sliders": {s["id"]: round(float(v), 3) for s, v in zip(sliders, x)}, "shapes": shapes}


def save(name: str, a: np.ndarray) -> None:
    np.asarray(a, "<f4").tofile(OUT / name)


@lru_cache(None)
def fit_of(style: Path) -> hair_fit.HairFit:
    return hair_fit.HairFit(style)


def bank_part(gender: str) -> dict:
    import build_head

    prefix, r = c.PREFIX[gender], np.random.default_rng(len(gender))
    file = MOD / "mpfb_morphs" / f"{prefix}.mpfbm"
    bank = Bank.read(file)
    head = build_head.Head(gender)
    n = len(c.gnm().template)
    at = bank.extra["skin_points"]
    recipes = []
    for k in range(10):
        person, name = random_person(bank, r, k), f"{prefix}_{k}"
        pos, nrm, bones, binds, first = total(bank, weights(bank, person))
        for kind, a in (("pos", pos), ("nrm", nrm), ("bones", bones), ("binds", binds)):
            save(f"{name}_{kind}.f32", a)
        row = {"name": name, "person": person | {"gender": gender}, "hair": []}
        if k in (0, 1, 3):
            # The bank's points have X to the character's right, and Y and Z change places.
            full = head.full[:n].copy()
            d = pos[first[np.array(at["mesh"])] + np.array(at["vertex"])]
            full[at["ids"]] += np.c_[-d[:, 0], d[:, 2], d[:, 1]]
            save(f"{name}_head.f32", full)
            for style in (MOD / "mpfb_hair" / f"{s}.kjkhair" for s in STYLES[gender]):
                moved = f"{name}_{style.stem}.f32"
                save(moved, fit_of(c.HERO / "hair" / style.stem).moved(full))
                row["hair"].append({"file": str(style), "head": f"{name}_head.f32", "moved": moved})
        recipes.append(row)
    return {"file": str(file), "recipes": recipes}


SKINS = {
    "plain": ("female", {}),
    "evening": ("female", {"tone": [1.0, 0.96, 0.93], "layers": {
        "lipstick": {"color": [0.55, 0.12, 0.14], "amount": 0.85}, "eyeshadow": 0.7, "eyeliner": 1.0, "blush": 0.5}}),
    "old": ("male", {"tone": [0.95, 0.9, 0.85], "layers": {
        "wrinkles_forehead": 1.0, "wrinkles_eyes": 1.0, "wrinkles_mouth": 1.2, "eye_socket_dark": 0.5, "stubble": 0.8, "moles": 0.6}}),
    "dark": ("male", {"tone": [0.45, 0.32, 0.25], "layers": {"redness": 0.4, "scar_brow": 0.8, "scalp_hair": 0.9}}),
    "freckles": ("female", {"tone": [1.05, 0.98, 0.95], "layers": {"freckles": 1.0, "redness": 0.6, "lipstick": 0.2}}),
}


def skin_part() -> list[dict]:
    rows = []
    for name, (gender, recipe) in SKINS.items():
        face = c.HERO / "textures" / {"female": "mpfbf", "male": "mpfbm"}[gender]
        size = 4096 if name == "evening" else 1024
        maps = skin_layers.compose(face, recipe, size)
        for kind, a in maps.items():
            (a * 255 + 0.5).astype(np.uint8).tofile(OUT / f"{name}_{kind}.u8")
        rows.append({"name": name, "face": str(face), "recipe": recipe, "size": size})
    return rows


def main() -> None:
    OUT.mkdir(parents=True, exist_ok=True)
    with ProcessPoolExecutor(3) as pool:
        skins = pool.submit(skin_part)
        banks = list(pool.map(bank_part, c.GENDERS))
        (OUT / "reference.json").write_text(json.dumps({"banks": banks, "skins": skins.result()}), encoding="utf8")


if __name__ == "__main__":
    main()
