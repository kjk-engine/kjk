"""Builds the game model of a head: `python build_head.py <female|male> <mod folder> [--shape character.npz]`.

It joins the head to the body, makes all parts, gives them bones, writes the face file, and packs the `.mdl`.
"""
from __future__ import annotations

import argparse
import json
from itertools import combinations
from pathlib import Path

import numpy as np

import common as c
import drivers as dr
import expressions as ex
import lash_bones
import lids_meet
import lip_tuck
import settle
from rig_fit import RIG, rig as shared_rig
from head_parts import HeadParts, Part
from lid_normals import lid_normals
from neck import NeckJoin
from stage import LOOSE_FROM

mhr = c.exporter()

# The loose strands and the metal of a hair style have pictures of their own (`stage.hair_textures`).
HAIR_TEXTURE = {"hair": "", "loose": "l", "gold": "g"}
STEM = {"female": "p_bastilah", "male": "p_carthh"}


class Head:
    """One head on one body: every point, bone and matrix that the game needs."""

    def __init__(self, gender: str, identity=None, placed=None, joints=None) -> None:
        self.gender = gender
        self.prefix = c.PREFIX[gender]
        base = np.load(c.HERO / f"base_{gender}.npz")
        self.scale, self.turn, self.move = float(base["scale"]), base["turn"], base["move"]
        self.join = NeckJoin(gender, base["placed"])
        self.parts = HeadParts(self.join, self.join.blend(base["placed"], self.join.body["v"]))
        self.rig = shared_rig(gender)
        g = c.gnm()
        z = base["identity"] if identity is None else identity
        self.placed = self.place(g.shape(z)) if placed is None else placed
        self.joints = self.place(g.joint_places(z)) if joints is None else joints
        self.eyes = self.joints[2:4]
        # The rig is fitted in the head model's own space, so that the lids of this face close.
        rest = self.unplace(self.placed)
        self.rig, rest, self.matrices, self.meet, self.teeth_back, _ = settle.settle(self.rig, rest, self.unplace(self.eyes))
        self.placed = self.place(rest)
        self.full = self.join.blend(self.placed, self.join.body["v"])
        self.pivots = self.place(self.rig.pivots(rest, self.unplace(self.eyes)))
        key = (*c.code("lid_normals", "lid_fold", "expressions", "rig_fit"), RIG, self.rig.w, rest, self.eyes, self.matrices)
        ids, turn = c.kept("lid_normals", key, lambda: lid_normals(self.rig, rest, self.unplace(self.eyes), self.matrices))
        self.parts.lid_turn = ids, self.turn @ turn @ self.turn.T
        body = self.join.body
        self.ring, self.ring_n = body["v"][self.join.loop], body["n"][self.join.loop]

    def place(self, p: np.ndarray) -> np.ndarray:
        return self.scale * p @ self.turn.T + self.move

    def unplace(self, p: np.ndarray) -> np.ndarray:
        return (p - self.move) @ self.turn / self.scale

    def neck_shares(self) -> np.ndarray:
        """How much of each head point follows the lower neck bone, the neck bone and the head bone.

        The turn of the head spreads evenly over the skin between the still neck and the head. With a narrower or an uneven
        change, the skin under the chin folds into itself when the head turns far, as it does in many of the game's fights.
        """
        g = c.gnm()
        rows = self.join.rows
        head = np.clip(g.weights[1:].sum(0), 0, 1).astype(np.float64)
        height = self.placed[:, 1] - self.join.ring_height(np.arctan2(self.placed[:, 0] - self.join.centre[0], self.placed[:, 2] - self.join.centre[2]))
        low = 1.0 - c.smoothstep(0.016, 0.050, height)
        from neck import LOWEST, spread_evenly

        low[rows[: LOWEST[self.gender] + 3]] = 1.0
        low[head > 0.97] = 0.0
        head = c.smoothstep(0.02, 0.98, head) * (1 - low)
        known = (low > 0.999) | (head > 0.999)
        q = self.join.quads
        head = np.clip(spread_evenly(self.placed, np.concatenate([q[:, [0, 1, 2]], q[:, [0, 2, 3]]]), known, np.where(head > 0.999, 1.0, 0.0)), 0, 1)
        return np.stack([1 - head, np.zeros(len(head)), head], 1)


def model_axes(p: np.ndarray) -> np.ndarray:
    return p * np.array([-1.0, 1.0, -1.0])


def point_weights(h: Head) -> np.ndarray:
    """How much every point of the head model follows each bone. The last row is for the body's ring.

    The columns are the lower neck, the neck, the head, the left eye, the right eye, and then the face bones from `fx_01` on.
    """
    rig, shares = h.rig, h.neck_shares()
    w = np.zeros((len(h.full) + 1, 5 + len(rig.kind) - 1))
    w[:-1, 0], w[:-1, 1] = shares[:, 0], shares[:, 1]
    w[:-1, 2] = shares[:, 2] * rig.w[:, 0]
    w[:-1, 5:] = shares[:, 2:] * rig.w[:, 1:]
    w[-1, 0] = 1.0
    g = c.gnm()
    eye = g.group("eye_exteriors") | g.group("eye_interiors")
    for col, s in ((3, "left_eye"), (4, "right_eye")):
        k = np.nonzero(eye & g.group(s))[0]
        w[k] = 0
        w[k, col] = 1.0
    fit_four(h, w)
    return w


def fit_four(h: Head, w: np.ndarray) -> None:
    """Leaves at most four bones for each point where the neck and the face meet, because the game allows no more.

    The share of the neck stays exact. The other three bones get the shares with which the point moves most like before in
    all controls of the face. Leaving out the weakest bone would put small dents along the jaw when the mouth opens.
    """
    rest, eyes = h.unplace(h.placed), h.unplace(h.eyes)
    pivots = h.rig.pivots(rest, eyes)
    m = np.moveaxis(h.matrices, 2, 0)
    turns = np.stack([ex.rotation(x[:, 3:]) for x in m])
    for i in np.nonzero((w[:-1] > 1e-4).sum(1) > 4)[0]:
        bones = 2 + np.nonzero(w[i, 2:] > 1e-4)[0]
        # How far each bone alone would move this point in each control. The head bone and the eyes stand still.
        move = np.zeros((len(bones), len(m), 3))
        for k, b in enumerate(bones):
            if b >= 5:
                arm = rest[i] - pivots[b - 4]
                move[k] = turns[:, b - 4] @ arm - arm + m[:, b - 4, :3]
        move = move.reshape(len(bones), -1)
        share, whole = w[i, bones], w[i, bones].sum()
        gram, best = move @ move.T, None
        for size in (3, 2, 1):
            for pick in map(list, combinations(range(len(bones)), size)):
                # The least squares with a fixed sum. Its last unknown is the multiplier of that sum.
                a = np.zeros((size + 1, size + 1))
                a[:size, :size] = gram[np.ix_(pick, pick)] + 1e-12 * np.eye(size)
                a[size, :size] = a[:size, size] = 1.0
                x = np.linalg.lstsq(a, np.r_[gram[pick] @ share, whole], rcond=None)[0][:size]
                if x.min() < 0:
                    continue
                off = -share
                off[pick] += x
                error = off @ gram @ off
                if best is None or error < best[0]:
                    best = error, bones[pick], x
        w[i, bones] = 0.0
        w[i, best[1]] = best[2]


def hair_parts(h: Head, style: Path, texture: str, level: int = 0, weights: np.ndarray | None = None) -> list[tuple[Part, np.ndarray]]:
    """The parts of a hair style or a beard with the share of each bone for each point.

    The style may come from another head. `hair_fit.py` moves it onto this one. Hair follows the lower neck, neck and head bones.
    A beard follows the bones of the skin that it grows on, which `weights` holds for each point of the head model.
    """
    import hair_fit

    fit = hair_fit.HairFit(style, level)
    d = fit.d
    beard = "source" in d
    share = weights[d["source"]] if beard else hair_fit.bone_shares(fit)
    kind, start = ("beard", "br") if beard else ("", "hr")
    v = fit.moved(h.full)
    out = []
    for k, name in enumerate(hair_fit.PARTS):
        f = d["f"][d["part"] == k]
        if not len(f):
            continue
        ids, f = np.unique(f, return_inverse=True)
        f = f.reshape(-1, 3)
        n = d["n"][ids].astype(np.float64)
        n /= np.maximum(np.linalg.norm(n, axis=1, keepdims=True), 1e-9)
        uv = d["uv"][ids].astype(np.float64)
        if name == "loose":
            uv[:, 0] = (uv[:, 0] - LOOSE_FROM) / (1 - LOOSE_FROM)
        mesh = f"hd_{name}" if not kind else f"hd_{kind}{HAIR_TEXTURE[name]}"
        p = Part(mesh, f"{texture}_{start}{HAIR_TEXTURE[name]}", v[ids], uv, f, ids, n, shadow=name != "loose", clear=name == "loose")
        out.append((p, share[ids]))
    return out


def build(gender: str, mod: Path, head: Head | None = None, stem: str | None = None, texture: str | None = None, lods=True,
          hair: Path | None = None, beard: Path | None = None, own_lashes=True) -> dict:
    """`own_lashes` gives the upper lashes bones of their own. The heads that the sliders of the creator change do without them."""
    h = head or Head(gender)
    prefix, stem, ref = h.prefix, stem or STEM[gender], STEM[gender]
    texture = texture or prefix
    parts = h.parts.build(h.full, h.eyes, h.scale, h.ring, h.ring_n, texture)
    folder = mhr.REF_TMP / prefix
    glb = folder / f"unp_{ref}" / f"{ref}.glb"
    g, buf, nodes, parents, world, at, _ = mhr.load_glb(glb)
    gb = mhr.GlbBuilder(g, buf)
    for nd in gb.g["nodes"]:
        nd.pop("mesh", None)
        nd.pop("skin", None)
    for nd in gb.g["nodes"]:
        nd["children"] = [i for i in nd.get("children", []) if not is_old(gb.g["nodes"][i]["name"])]
        if not nd["children"]:
            nd.pop("children")
    bones = h.join.body["bones"]
    hook = model_axes(bones["necklwr_g"])
    local = lambda p: model_axes(p) - hook  # noqa: E731
    head_at = local(bones["head_g"])
    targets = {"neck_g": 0.45 * head_at, "hturn_g": head_at, "head_g": head_at, "eyela": local(h.eyes[0]), "eyera": local(h.eyes[1]),
               "eyellid": local(h.eyes[0]), "eyerlid": local(h.eyes[1])}
    # The other face bones and the hooks for masks and goggles keep their place in relation to the eyes.
    old_eyes = 0.5 * (world[at["eyela"]][:3, 3] + world[at["eyera"]][:3, 3])
    shift = 0.5 * (targets["eyela"] + targets["eyera"]) - old_eyes
    moved = [n for n in (*dr.DRIVERS, "gogglehook", "maskhook", "talkdummy") if n in at and n not in targets]
    for n in moved:
        targets[n] = world[at[n]][:3, 3] + shift
    new_world = mhr.refit_glb_skeleton_translations(gb, parents, at, targets)
    rig = h.rig
    if own_lashes:
        lip_tuck.fit_smile(h)
    lashes = lash_bones.add(h, next(p for p in parts if p.name == "hd_lash")) if own_lashes else None
    pivots = np.concatenate([h.pivots, lashes["pivots"]]) if lashes else h.pivots
    head_m = new_world[at["head_g"]]
    names = [f"fx_{b:02d}" for b in range(1, len(pivots))]
    joints = [at["necklwr_g"], at["neck_g"], at["head_g"], at["eyela"], at["eyera"]]
    to_head = np.linalg.inv(head_m)
    for b, n in enumerate(names, 1):
        p = to_head[:3, :3] @ local(pivots[b]) + to_head[:3, 3]
        i = len(gb.g["nodes"])
        gb.g["nodes"].append({"name": n, "translation": [float(x) for x in p]})
        gb.g["nodes"][at["head_g"]].setdefault("children", []).append(i)
        m = np.eye(4)
        m[:3, 3] = p
        new_world.append(head_m @ m)
        joints.append(i)
    skin = gb.add_skin(f"skin_{stem}", joints)
    full_w = point_weights(h)
    entries, report = [], {}
    strands = [x for style in (hair, beard) if style for x in hair_parts(h, style, texture, weights=full_w)]
    for p, share in [(p, None) for p in parts] + strands:
        if share is None:
            w = np.zeros((len(p.v), len(joints)))
            w[:, : full_w.shape[1]] = full_w[p.source]
            if lashes and p.name == "hd_lash":
                w *= lashes["edge"][:, None]
                w[:, full_w.shape[1] :] = lashes["w"]
        else:
            w = np.zeros((len(p.v), len(joints)))
            w[:, : share.shape[1]] = share
        j4, w4 = four(w)
        v, n = local(p.v), model_axes(p.n)
        # glTF counts texture rows from the top.
        uv = np.c_[p.uv[:, 0], 1 - p.uv[:, 1]]
        mi = gb.add_mesh(p.name, p.texture, v, n, uv, p.f, j4, w4)
        i = len(gb.g["nodes"])
        gb.g["nodes"].append({"name": p.name, "mesh": mi, "skin": skin})
        gb.g["nodes"][0].setdefault("children", []).append(i)
        entries.append({"node": p.name, "kind": "skin", "bitmap": p.texture, "shadow": p.shadow, "transparency_hint": 3 * int(p.clear)})
        report[p.name] = (len(p.v), len(p.f))
    work = c.HERO / "build" / stem
    work.mkdir(parents=True, exist_ok=True)
    out = mod / "override"
    out.mkdir(parents=True, exist_ok=True)
    (mod / "models").mkdir(exist_ok=True)
    # The packer copies the clips of the stock head when the glTF has none.
    gb.g.pop("animations", None)
    gb.g["nodes"][0]["name"] = stem
    gb.write(work / f"{stem}.glb")
    write_sidecar(folder / f"unp_{ref}" / f"{ref}.kjkmdl.toml", work / f"{stem}.kjkmdl.toml", ref, stem, entries)
    args = ["mdl", "pack", str(work / f"{stem}.glb"), "--meta", str(work / f"{stem}.kjkmdl.toml"), "--reference", str(folder / f"{ref}.mdl"),
            "--allow-bone-drift", "--auto-split-skin", "--optimize-cache", "--out", str(out), "--json"]
    if lods:
        args.insert(-3, "--lods")
    text = mhr.run_kjk(args, capture=True)
    write_face_file(h, mod / "models" / f"{stem}.kjkface", names, at, new_world, lashes)
    (mod / "models" / f"{stem}.toml").write_text("[speech]\ncoarticulation = true\n", encoding="utf-8")
    return {"parts": report, "pack": json.loads(text) if text and text.lstrip().startswith("{") else text, "bones": len(names)}


OLD_PARTS = ("head", "hair", "hairbangs", "tongue", "teeth")


def is_old(name: str) -> bool:
    return name in OLD_PARTS or name.startswith("teeth")


def write_sidecar(ref_path: Path, out: Path, ref: str, stem: str, meshes: list[dict]) -> None:
    """The stock head's node list without its old meshes, and the new meshes. The packer adds the new face bones itself."""
    text = ref_path.read_text(encoding="utf-8").replace(f'"{ref}"', f'"{stem}"')
    blocks = ["[[" + b for b in text.split("\n[[")]
    lines = [blocks[0][2:].rstrip(), ""]
    for b in blocks[1:]:
        name = next((x.split('"')[1] for x in b.splitlines() if x.startswith("name =")), "")
        if b.startswith("[[nodes]]") and not is_old(name):
            lines += [b.rstrip(), ""]
    for m in meshes:
        lines += ["[[meshes]]", f'node = "{m["node"]}"', f'kind = "{m["kind"]}"', f'bitmap = "{m["bitmap"]}"',
                  f'shadow = {"true" if m["shadow"] else "false"}', f'transparency_hint = {m["transparency_hint"]}',
                  "diffuse = [1.0, 1.0, 1.0]", "ambient = [1.0, 1.0, 1.0]", ""]
    out.write_text("\n".join(lines), encoding="utf-8")


def four(w: np.ndarray):
    """The four most important bones of each point.

    The two neck bones come first, because the turn of the head moves the skin much further than the face does. They keep
    their exact share. A point that loses it jumps out of the skin around it when the head turns.
    """
    w = np.where(w < 1e-4, 0, w)
    w = w / w.sum(1, keepdims=True)
    rank = w.copy()
    rank[:, :2] *= 8
    j = np.argsort(-rank, axis=1)[:, :4]
    x = np.take_along_axis(w, j, 1)
    neck = j < 2
    still, rest = (x * neck).sum(1, keepdims=True), (x * ~neck).sum(1, keepdims=True)
    x = np.where(neck & (rest > 0), x, x * (1 - still * (rest > 0)) / np.where(rest > 0, rest, still))
    j[x == 0] = 0
    return j.astype(np.int32), x.astype(np.float32)


def bone_rows(h: Head, m: np.ndarray, head_world: np.ndarray, scale: float | None = None) -> np.ndarray:
    """The matrices of all face bones in the axes of the model file: six rows for each bone, one column for each control."""
    # From the head model's own space to the head bone's glTF space, then to the axes of the model file.
    turn = head_world[:3, :3].T @ np.diag([-1.0, 1.0, -1.0]) @ h.turn
    turn = dr.TO_FILE @ turn
    m = m[1:]
    out = np.concatenate([(scale or h.scale) * np.einsum("ij,bjc->bic", turn, m[:, :3]), np.einsum("ij,bjc->bic", turn, m[:, 3:])], 1)
    return out.reshape(-1, m.shape[2])


def write_face_file(h: Head, path: Path, names, at, world, lashes: dict | None = None) -> None:
    """The matrices that the engine uses to move the face bones."""
    rig = h.rig
    face = ex.mean_face()
    m = np.concatenate([h.matrices, h.meet], 2)
    ctrl = bone_rows(h, np.concatenate([m, lashes["m"]]) if lashes else m, world[at["head_g"]])
    mix = dr.control_mix(h.gender, face)
    follow = ctrl[:, : len(rig.names)] @ mix
    apart = np.r_[lip_tuck.opens(h), np.zeros(ctrl.shape[1] - len(rig.names))]
    data = {
        "version": 1,
        "drivers": dr.DRIVERS,
        "limits": dr.limits(),
        "bones": names,
        "follow": short(follow),
        "controls": rig.names + lids_meet.NAMES,
        "control": short(ctrl),
        "visemes": short(np.stack([np.r_[ex.both_sides(v, rig.names), np.zeros(len(lids_meet.NAMES))] for _, v in ex.VISEMES]), 3),
        "blink": {"left": "eyes_closed_l", "right": "eyes_closed_r"},
        "meet": lids_meet.entry(),
        "tuck": lip_tuck.tuck(h),
        "opens": {"control": short([apart], 5)[0], "follow": short([apart[: len(rig.names)] @ mix], 5)[0]},
    }
    path.write_text(json.dumps(data, separators=(",", ":")), encoding="utf-8")


def short(a: np.ndarray, digits=6) -> list:
    return [[0 if abs(x) < 1e-7 else round(float(x), digits) for x in row] for row in a]


def main() -> None:
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("gender", choices=c.GENDERS)
    p.add_argument("mod", type=Path)
    p.add_argument("--no-lods", action="store_true")
    a = p.parse_args()
    r = build(a.gender, a.mod.resolve(), lods=not a.no_lods)
    print(json.dumps(r, indent=1)[:3000])


if __name__ == "__main__":
    main()
