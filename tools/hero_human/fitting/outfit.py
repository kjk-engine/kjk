"""Fits one outfit from start to end and keeps the result on disk.

An outfit is a small JSON file. The README explains its fields.
"""
from __future__ import annotations

import json
import re
import time
from pathlib import Path
from types import SimpleNamespace

import numpy as np

import core as c
import cover
import motion as mo
import rays
import zones
from base_fit import Fitted
from contact import tensor
from follow import Follow
from hollows import Hollows
from place import ANKLE, Skin, bring_in
from pose_fit import lift_for_poses
from weights import garment_weights

FOLDER = c.HERE / "outfits"
FREE = ("CC0", "CC BY", "own", "private")
SLOTS = ("torso", "legs", "feet", "hands", "head", "belt", "back", "whole body")
CHESTS = ("natural", "supported", "compressed")


def load(name: str) -> dict:
    """The outfit file with its usual values filled in, after a check of its fields."""
    path = Path(name) if name.endswith(".json") else FOLDER / f"{name}.json"
    o = json.loads(path.read_text(encoding="utf-8"))
    o = {"layer": "middle", "slot": "whole body", "chest_fit": "supported", "tints": [], "label": o.get("name", path.stem), **o}
    o.setdefault("name", path.stem)
    from base_fit import CLEAR

    wrong = []
    for key, allowed in (("gender", c.GENDERS), ("layer", CLEAR), ("slot", SLOTS), ("chest_fit", CHESTS)):
        if o.get(key) not in allowed:
            wrong.append(f'"{key}" is "{o.get(key)}", but it has to be one of: {", ".join(allowed)}')
    for key in ("hide", "show"):
        if unknown := set(o.get(key, [])) - set(zones.NAMES):
            wrong.append(f'"{key}" names unknown zones: {", ".join(sorted(unknown))}. The zones are: {", ".join(zones.NAMES)}')
    if not str(o.get("licence", "")).startswith(FREE):
        wrong.append('"licence" has to be CC0, CC BY, own or private')
    for key in ("source", "author"):
        if not o.get(key) or str(o[key]).startswith("WRITE"):
            wrong.append(f'"{key}" is missing')
    if not re.fullmatch(r"[a-z0-9_]{1,24}", o["name"]) or re.search("bare|clothed|underwear|undw", o["name"]):
        wrong.append('"name" may only have up to 24 small letters, digits and _, and no "bare", "clothed", "underwear" or "undw"')
    if wrong:
        raise SystemExit(f"{path.name}: " + ". ".join(wrong) + ".")
    return o


def source_path(o: dict) -> Path:
    p = Path(o["source"])
    return p if p.is_absolute() else c.WORK / p


def result(name: str) -> Path:
    return c.OUTFITS / name / "fit.npz"


class Result:
    """A fitted outfit from disk."""

    def __init__(self, name: str) -> None:
        self.settings = load(name)
        self.name = self.settings["name"]
        self.gender = self.settings["gender"]
        with np.load(result(self.name)) as z:
            for k in ("v", "f", "uv", "fuv", "mat", "w", "moves", "hide_body", "hide_own", "hide_under", "lining", "part", "hard", "gap", "out", "first"):
                setattr(self, k, z[k])
            self.hide_lower = {k[5:]: z[k] for k in z.files if k.startswith("over_")}
            self.channels = [str(x) for x in z["channels"]]
            self.bones = [str(x) for x in z["bones"]]
        self.v, self.w, self.moves = self.v.astype(float), self.w.astype(float), self.moves.astype(float)
        self.at = {n: i for i, n in enumerate(self.channels)}

    def on(self, parts) -> np.ndarray:
        """The garment for a list of (channel, weight)."""
        i = [self.at[n] for n, _ in parts]
        return self.v + np.tensordot(np.array([w for _, w in parts]), self.moves[i], 1) if i else self.v.copy()


def fit(name: str, again: bool = True) -> Result:
    o = load(name)
    out = result(o["name"])
    if out.is_file() and not again:
        return Result(name)
    t = time.time()
    c.say(f"{o['name']}: {o['label']}, for the {o['gender']} body, layer {o['layer']}")
    skin = Skin(o["gender"], o["chest_fit"])
    g, x, src = bring_in(source_path(o), skin, o)
    g = outward(g, x, skin)
    g, x = left_out(g, x, o)
    if src.v is None:
        g, x = tucked_in(g, x, skin, c.has_shoes(o))
    lower = [fit(n, again=False) for n in o.get("over", [])]
    f = Fitted(g, x, skin, o, lower=lower)
    motion = mo.motion(o["gender"])
    start = f.x.copy()
    hollows = Hollows(f)
    hollows.on_base()
    if hollows.much:
        c.say(f"  hollows of the body are spanned by up to {1000 * hollows.base.max():.1f} mm")
    w = garment_weights(f, motion)
    before = f.x.copy()
    lift_for_poses(f, w, motion)
    start = start + f.x - before
    follow = Follow(f, hollows if hollows.much else None, start, w, motion)
    inner = lining(f)
    keep = slice(0, len(f.x))
    out.parent.mkdir(parents=True, exist_ok=True)
    new = out.with_name("fit.new.npz")
    np.savez(new, v=f.x, f=g.f, uv=g.uv, fuv=g.fuv, mat=g.mat, w=w.astype(np.float32), moves=follow.d.astype(np.float32), channels=np.array(follow.names),
             bones=np.array(motion.names), lining=inner, part=f.part, hard=f.hard,
             gap=f.gap[keep], out=f.out, first=f.first, **hidden_parts(f, follow, w, motion))
    new.replace(out)
    c.say(f"  done in {time.time() - t:.0f} s: {len(f.x)} points, {len(g.f)} triangles, {inner.sum()} triangles with a lining")
    r = Result(name)
    write_info(r, src.note)
    r.fitted, r.follow, r.garment = f, follow, g
    return r


def hidden_parts(f, follow, w, motion) -> dict:
    """The triangles that are never seen, under the names that they have in the file of the fit."""
    hidden = cover.find(f, follow, w, motion)
    body = zones.apply(f.skin.gender, hidden["body"], f.settings)
    return {"hide_body": body, "hide_own": hidden["garment"], "hide_under": hidden["underwear"], **{f"over_{n}": x for n, x in hidden["lower"].items()}}


def hide(name: str) -> Result:
    """Looks for the hidden triangles of a finished fit again, for example after a change of its zones. The fit itself stays."""
    from proof import Proof

    r = Result(name)
    p = Proof(r)
    c.say(f"{r.name}: what is always covered")
    f = SimpleNamespace(x=r.v, skin=p.skin, below=p.below, part=r.part, hard=r.hard, g=SimpleNamespace(f=r.f), settings=r.settings)

    def state(parts):
        x, b, _ = p.shape(parts)
        return x, tensor(b)

    path = result(r.name)
    with np.load(path) as z:
        kept = {k: z[k] for k in z.files if not k.startswith("over_")}
    new = path.with_name("fit.new.npz")
    np.savez(new, **{**kept, **hidden_parts(f, SimpleNamespace(state=state), r.w, p.motion)})
    new.replace(path)
    r = Result(name)
    write_info(r)
    return r


def write_info(r: Result, note: str = "") -> dict:
    """Keeps the facts about a fitted outfit in `info.json`: its size, the skin that is left out and its thickness on the slots."""
    import slots

    path = result(r.name).with_name("info.json")
    old = json.loads(path.read_text(encoding="utf-8")) if path.is_file() else {}
    info = {"name": r.name, "points": len(r.v), "triangles": len(r.f), "source body": note or old.get("source body", ""),
            "hidden zones": zones.shares(r.gender, r.hide_body), "slot lift": slots.lift(r)}
    path.write_text(json.dumps(info, indent=1), encoding="utf-8")
    c.say("  skin left out: " + (", ".join(f"{k} {100 * x:.0f} %" for k, x in info["hidden zones"].items()) or "none"))
    return info


def left_out(g, x, settings):
    """Takes away the parts that the outfit file lists in "leave_out", such as the bare neck of a stock body."""
    import rigid
    from read_files import without

    part = c.pieces(g.f, len(x))
    drop = np.zeros(len(g.f), bool)
    for rule in settings.get("leave_out", []):
        drop |= rigid.chosen(g, x, part, rule)[g.f].all(1)
    if not drop.any():
        return g, x
    c.say(f"  {drop.sum()} triangles are left out")
    return without(g, drop), x[np.unique(g.f[~drop])]


def tucked_in(g, x, skin, shoes=False):
    """Stock bodies end inside the neck of the head and inside the hands. Those ends are cut off, or they would be pushed out.

    A shoe that is narrower than the foot also lies inside the body. It has no such ends, so nothing is cut below the ankle.
    """
    from read_files import without

    q, t, _, d = c.B.Surface(skin.v, skin.f, 16).closest(x)
    n = np.cross(skin.v[skin.f[t, 1]] - skin.v[skin.f[t, 0]], skin.v[skin.f[t, 2]] - skin.v[skin.f[t, 0]])
    side = (c.unit(n) * c.normals(x, g.f)).sum(1)
    # Cloth that is only a little too tight faces the same way as the skin above it. The lid of a neck does not.
    inside = rays.inside(x, skin.v, skin.f) & (np.abs(d) > 0.002) & (side < 0.45)
    if shoes:
        inside &= x[:, 1] > ANKLE
    on = inside & (np.abs(d) > 0.007)
    near = c.adjacency(g.f, len(x))
    for _ in range(40):
        on = (near @ on.astype(float) > 0) & inside | on
    drop = on[g.f].any(1)
    if not drop.any() or drop.mean() > 0.15:
        return g, x
    c.say(f"  {drop.sum()} triangles at the ends lie inside the body and were cut off")
    return without(g, drop), x[np.unique(g.f[~drop])]


def outward(g, x, skin):
    """Turns the triangles of pieces that were made inside out."""
    part = c.pieces(g.f, len(x))[g.f[:, 0]]
    n = np.cross(x[g.f[:, 1]] - x[g.f[:, 0]], x[g.f[:, 2]] - x[g.f[:, 0]])
    near = c.B.cKDTree(skin.v).query(x[g.f].mean(1))[1]
    side = (n * skin.n[near]).sum(1)
    turn = np.bincount(part, side)[part] < 0
    if not turn.any():
        return g
    f, fuv = g.f.copy(), g.fuv.copy()
    f[turn], fuv[turn] = f[turn][:, ::-1], fuv[turn][:, ::-1]
    c.say(f"  {turn.sum()} triangles faced inward and were turned")
    return g.copy(f=f, fuv=fuv)


def lining(fit) -> np.ndarray:
    """The triangles whose inner side can be seen at a hem, a cuff or a collar. The wider the opening, the deeper the view."""
    f = fit.g.f
    rim = np.unique(c.open_edges(f))
    if not len(rim):
        return np.zeros(len(f), bool)
    d, i = c.B.cKDTree(fit.x[rim]).query(fit.x)
    room = np.abs(fit.gap[: len(fit.x)])[rim[i]]
    # A strip of cloth that hangs free can be seen from behind everywhere.
    strip = np.ones(fit.part.max() + 1, bool)
    np.logical_and.at(strip, fit.part, (d < 0.10) | (fit.hard >= 0))
    strip[np.setdiff1d(np.arange(len(strip)), fit.part[rim])] = False
    return ((d < np.clip(cover.DEEP * room, 0.02, cover.MOST) + 0.01) | strip[fit.part])[f].all(1)
