"""The head of a character that was made with the sliders of kjk Studio's character creator.

Studio saves `sliders` (a number for each slider that is not at rest) and `shapes` (how much of each complete face the
character has). `character.py` calls `head` when a character file has no `face`.
"""
from __future__ import annotations

import numpy as np

import build_head
import common as c
import guards
from head_bank import Bank


def weights(bank: Bank, spec: dict) -> dict[str, float]:
    """How much of each channel of the slider bank a character has. Studio works out the same numbers."""
    w = dict.fromkeys(bank.channels, 0.0)
    sliders, shapes = spec.get("sliders", {}), spec.get("shapes", {})
    for s in bank.extra["sliders"]:
        x = sliders.get(s["id"], s.get("default", 0.0))
        name = s["pos"] if x >= 0 else s["neg"]
        if name in w:
            w[name] += abs(x)
    for s in bank.extra.get("shapes", []):
        w[s["channel"]] += shapes.get(s["id"], 0.0)
    for name, (a, b) in bank.extra.get("corrections", {}).items():
        w[name] = w[a] * w[b]
    for g in bank.extra.get("guards", []):
        rows = [r["base"] + sum(k * w.get(n, 0.0) for n, k in r["of"].items()) for r in g["rows"]]
        strength = max(0.0, -min(rows))
        for n, k in g["add"].items():
            if n in w:
                w[n] += k * strength
    return w


def newest_bank(gender: str) -> Bank:
    """The slider bank that was written last. Older ones lack the complete faces."""
    found = list(c.HERO.glob(f"stage*/mpfb_morphs/{c.PREFIX[gender]}.mpfbm"))
    return Bank.read(max(found, key=lambda path: path.stat().st_mtime))


def head(spec: dict, bank: Bank | None = None) -> build_head.Head:
    gender = spec["gender"]
    bank = bank or newest_bank(gender)
    body = {s["id"] for s in bank.extra["sliders"] if s.get("tab") != "face"}
    left_out = sorted(body & set(spec.get("sliders", {}))) + ["regions"] * bool(spec.get("regions"))
    if left_out:
        print("These settings of Studio are not built here:", ", ".join(left_out), flush=True)
    w = weights(bank, {**spec, "sliders": {k: x for k, x in spec.get("sliders", {}).items() if k not in body}})
    plain = build_head.Head(gender)
    move, eyes = np.zeros_like(plain.placed), np.zeros((2, 3))
    for file, key in ((f"face_sliders_{gender}.npz", "names"), (f"shapes_{gender}.npz", "ids")):
        path = c.HERO / file
        if not path.is_file():
            continue
        d = np.load(path)
        names = [n if key == "names" else f"shape:{n}" for n in map(str, d[key])]
        on = [(i, w[n]) for i, n in enumerate(names) if w.get(n)]
        if on:
            i, x = map(np.array, zip(*on))
            move += np.tensordot(x, d["moves"][i].astype(np.float64), 1)
            eyes += np.tensordot(x, d["eyes"][i].astype(np.float64), 1)
    if w.get(guards.Teeth.channel):
        move += w[guards.Teeth.channel] * guards.Teeth(plain.placed).lift
    joints = plain.joints.copy()
    joints[2:4] += eyes
    h = build_head.Head(gender, placed=plain.placed + move, joints=joints)
    # The eyeballs, the teeth and the tongue grow with the head.
    h.scale *= 1 + sum(k * w.get(n, 0.0) for n, k in bank.extra.get("face_scale", {}).items())
    return h
