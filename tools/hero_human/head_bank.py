"""Adds the new head to a slider bank: `python head_bank.py <female|male> <mod folder> <body mod folder>`.

The body mod holds a version 2 bank with the sliders of the body. This script keeps its body meshes, replaces the old
head's meshes with the new ones, lets the new head follow the body sliders, and adds the sliders and faces of the head.
"""
from __future__ import annotations

import argparse
import json
import os
import struct
from pathlib import Path

import numpy as np

import build_head as bh
import common as c
import drivers as dr
import face_sliders as sl
import guards
import lids_meet

mhr = c.exporter()


class Bank:
    """A slider bank file in memory. `channels` holds, per name, a list of (mesh, points, moves, normals)."""

    def __init__(self) -> None:
        self.meshes, self.channels, self.extra = [], {}, {}

    @classmethod
    def read(cls, path: Path) -> "Bank":
        d = path.read_bytes()
        at = 0

        def take(fmt):
            nonlocal at
            x = struct.unpack_from("<" + fmt, d, at)
            at += struct.calcsize("<" + fmt)
            return x if len(x) > 1 else x[0]

        def text():
            nonlocal at
            n = take("H")
            at += n
            return d[at - n : at].decode("utf-8")

        def array(kind, n):
            nonlocal at
            a = np.frombuffer(d, kind, n, at)
            at += a.nbytes
            return a

        b = cls()
        if d[:8] != b"MPFBM002":
            raise ValueError(f"{path} is not a version 2 bank")
        at = 8
        b.prefix = text()
        b.macro, b.race = take("8f"), take("3f")
        b.offsets = [(text(), take("f")) for _ in range(take("H"))]
        b.meshes = [(take("B"), text(), take("I")) for _ in range(take("H"))]
        for _ in range(take("H")):
            name = text()
            rows = []
            for _ in range(take("H")):
                mesh, scale, n = take("HfI")
                rows.append((mesh, scale, array("<u4", n), array("<i2", n * 3).reshape(-1, 3), array("<i1", n * 3).reshape(-1, 3)))
            b.channels[name] = rows
        n = take("I")
        b.extra = json.loads(d[at : at + n])
        return b

    def write(self, path: Path) -> None:
        out = [b"MPFBM002"]

        def text(s):
            t = s.encode("utf-8")
            out.append(struct.pack("<H", len(t)) + t)

        text(self.prefix)
        out.append(struct.pack("<8f3f", *self.macro, *self.race))
        out.append(struct.pack("<H", len(self.offsets)))
        for n, x in self.offsets:
            text(n)
            out.append(struct.pack("<f", x))
        out.append(struct.pack("<H", len(self.meshes)))
        for head, n, count in self.meshes:
            out.append(struct.pack("<B", head))
            text(n)
            out.append(struct.pack("<I", count))
        out.append(struct.pack("<H", len(self.channels)))
        for name, rows in self.channels.items():
            text(name)
            out.append(struct.pack("<H", len(rows)))
            for mesh, scale, ids, p, n in rows:
                out += [struct.pack("<HfI", mesh, scale, len(ids)), ids.tobytes(), p.tobytes(), n.tobytes()]
        t = json.dumps(self.extra, separators=(",", ":")).encode("utf-8")
        out += [struct.pack("<I", len(t)), t]
        path.parent.mkdir(parents=True, exist_ok=True)
        tmp = path.with_suffix(".tmp")
        tmp.write_bytes(b"".join(out))
        os.replace(tmp, path)


def pack_rows(mesh: int, dp: np.ndarray, dn: np.ndarray):
    """One mesh's part of a channel, or None when nothing moves. The limits are finer than for the body."""
    on = np.nonzero((np.linalg.norm(dp, axis=1) > 2e-5) | (np.linalg.norm(dn, axis=1) > 0.012))[0]
    if not len(on):
        return None
    scale = max(float(np.abs(dp[on]).max()) / 32767.0, 1e-9)
    p = np.clip(np.rint(dp[on] / scale), -32767, 32767).astype("<i2")
    n = np.clip(np.rint(dn[on] * 127 / 2), -127, 127).astype("<i1")
    return mesh, scale, on.astype("<u4"), p, n


class HeadBank:
    def __init__(self, gender: str, mod: Path, body_mod: Path) -> None:
        self.gender, self.mod = gender, mod
        self.h = h = bh.Head(gender)
        self.stem = bh.STEM[gender]
        self.bank = Bank.read(body_mod / "mpfb_morphs" / f"{h.prefix}.mpfbm")
        self.base_parts = {p.name: p for p in self.parts(None, None, None)}
        self.body_v, self.body_f = h.join.body["v"], h.join.body["f"]
        self._read_model()
        self._drop_old_head()
        face = np.load(c.HERO / f"face_sliders_{gender}.npz")
        at = {str(n): k for k, n in enumerate(face["names"])}
        lift = sum(k * face["moves"][at[n]].astype(np.float64) for n, k in guards.LIFT.items())
        self.brow, self.brow_rows = guards.Brow(h.placed, lift), {}
        self.teeth, self.teeth_rows = guards.Teeth(h.placed), {}

    def parts(self, head_move, eye_move, body_move, size=1.0):
        """All parts of the head after a change of the head's points and the body's points."""
        h = self.h
        full, eyes, ring, ring_n = h.full, h.eyes, h.ring, h.ring_n
        if head_move is not None:
            full = full + h.join.blend_move(head_move, body_move)
            eyes = eyes + eye_move
        if body_move is not None:
            loop = h.join.loop
            ring = ring + body_move[loop]
            ring_n = c.smooth_normals(self.body_v + body_move, self.body_f)[loop]
        self.last_full = full
        return h.parts.build(full, eyes, h.scale * size, ring, ring_n, h.prefix)

    def _read_model(self) -> None:
        """The packed model splits and reorders points. This finds the part's point for each of the model's points."""
        out = c.HERO / "build" / self.stem / "packed"
        mhr.run_kjk(["mdl", "unpack", str(self.mod / "override" / f"{self.stem}.mdl"), "--out", str(out)], capture=True)
        g, _, nodes, _, world, at, acc = mhr.load_glb(out / f"{self.stem}.glb")
        self.nodes, self.world, self.at = nodes, world, at
        self.packed = []
        hook = bh.model_axes(self.h.join.body["bones"]["necklwr_g"])
        for i, nd in enumerate(nodes):
            if "mesh" not in nd:
                continue
            name = nd["name"]
            part = self.base_parts[max((p for p in self.base_parts if name.lower().startswith(p)), key=len)]
            a = g["meshes"][nd["mesh"]]["primitives"][0]["attributes"]
            v, uv = acc(a["POSITION"]).astype(np.float64), acc(a["TEXCOORD_0"]).astype(np.float64)
            m = world[i]
            if np.abs(m - np.eye(4)).max() > 1e-4:
                raise ValueError(f"{name} is not in the model's own space")
            pre = bh.model_axes(part.v) - hook
            pick = mhr._match_packed_to_prepack(v, uv, pre, np.c_[part.uv[:, 0], 1 - part.uv[:, 1]], name)
            self.packed.append((name, part.name, pick))

    def _drop_old_head(self) -> None:
        b = self.bank
        keep = {i: k for k, i in enumerate(i for i, m in enumerate(b.meshes) if not m[0])}
        b.channels = {n: [(keep[r[0]], *r[1:]) for r in rows if r[0] in keep] for n, rows in b.channels.items()}
        b.meshes = [m for m in b.meshes if not m[0]]
        self.first = len(b.meshes)
        b.meshes += [(1, name, len(pick)) for name, _, pick in self.packed]
        for key in ("bones", "bind"):
            b.extra[key] = {n: [r for r in rows if r[0] != "head"] for n, rows in b.extra.get(key, {}).items()}

    def add(self, name: str, head_move, eye_move, body_move=None, joints: dict | None = None, size=1.0, lids=False) -> None:
        """Adds the head's part of a channel. `joints` are moves of the skeleton's own bones."""
        b, h = self.bank, self.h
        if head_move is not None:
            self.brow_rows[name] = self.brow.of(head_move, whole_face=name.startswith("shape:"))
            self.teeth_rows[name] = self.teeth.of(head_move)
        parts = {p.name: p for p in self.parts(head_move, eye_move, body_move, size)}
        rows = b.channels.setdefault(name, [])
        for k, (_, part, pick) in enumerate(self.packed):
            new, old = parts[part], self.base_parts[part]
            dp, dn = (mhr._gltf_local_to_mesh_space(bh.model_axes(x)) for x in (new.v - old.v, new.n - old.n))
            r = pack_rows(self.first + k, dp[pick], dn[pick])
            if r:
                rows.append(r)
        # The face bones turn around places on the face, so they move along with it.
        rest, eyes = h.unplace(self.last_full), h.unplace(h.eyes + eye_move)
        moved = h.place(h.rig.pivots(rest, eyes)) - h.pivots
        own = {k: np.asarray(v, np.float64) for k, v in (joints or {}).items()}
        own.update({f"fx_{i:02d}": moved[i] for i in range(1, len(moved))})
        own.update({"eyela": eye_move[0], "eyera": eye_move[1], "eyellid": eye_move[0], "eyerlid": eye_move[1]})
        nose = self._hook_move(self.last_full - h.full)
        own.update({"gogglehook": nose, "maskhook": nose})
        local, bind = mhr.bone_moves({name: own}, (("head", self.nodes, self.world),))
        for key, x in (("bones", local), ("bind", bind)):
            b.extra.setdefault(key, {}).setdefault(name, []).extend(x.get(name, []))
        if lids:
            m = np.concatenate(lids_meet.fit(h.rig, rest, eyes, h.rig.fit(rest, eyes, toward=h.matrices)), 2)
            d = bh.bone_rows(h, m, self.world[self.at["head_g"]]) - self.base_rows()
            i, j = np.nonzero(np.abs(d) > 2e-5)
            b.extra.setdefault("face", {})[name] = [[int(a), int(e), round(float(d[a, e]), 6)] for a, e in zip(i, j)]

    def base_rows(self):
        if not hasattr(self, "_rows"):
            self._rows = bh.bone_rows(self.h, np.concatenate([self.h.matrices, self.h.meet], 2), self.world[self.at["head_g"]])
        return self._rows

    def _hook_move(self, d):
        """Masks and goggles sit on the bridge of the nose and the cheekbones."""
        import face_measures as ms

        names, _, _ = ms.places()
        p = ms.place_matrix(d)
        return np.mean([p[names.index(n)] for n in ("nasion", "rhinion", "cheekbone_f_l", "cheekbone_f_r")], axis=0) * [0, 1, 1]

    def body_channels(self) -> None:
        """Lets the head follow every body slider that moves the neck or the head."""
        h = self.h
        d = np.load(c.HERO / f"body_ring_{self.gender}.npz")
        base = d["base"].astype(np.float64)
        if np.abs(base - self.body_v).max() > 1e-4:
            raise ValueError("the body sliders were made for another body")
        joints = [str(j) for j in d["joints"]]
        # The upper skull of the old head shows how a slider moves and scales the whole head.
        old = np.unique(self.body_f[h.join.body["head_faces"]])
        old = old[base[old][:, 1] > h.eyes[0, 1] + 0.02]
        fat = np.load(c.HERO / f"face_sliders_{self.gender}.npz")
        at = {str(n): k for k, n in enumerate(fat["names"])}
        for name, move, joint_move in zip(d["channels"], d["move"].astype(np.float64), d["joint_move"]):
            name = str(name)
            if np.abs(move[h.join.loop]).max() < 2e-5 and np.abs(joint_move).max() < 2e-5 and "weight" not in name:
                continue
            if name.startswith("corr:") or np.abs(move[old]).max() < 2e-5:
                k, r, t = 1.0, np.eye(3), np.zeros(3)
            else:
                k, r, t = c.similarity(base[old], base[old] + move[old])
                r = np.eye(3)
                t = (base[old] + move[old]).mean(0) - k * base[old].mean(0)
                t[0] = 0
            head = (k - 1) * h.placed + t
            eyes = (k - 1) * h.eyes + t
            if name in ("macro:weight:max", "macro:weight:min"):
                # A heavier body has a fuller face.
                i = at["face:face_fat:pos" if name.endswith("max") else "face:face_fat:neg"]
                head, eyes = head + 0.6 * fat["moves"][i], eyes + 0.6 * fat["eyes"][i]
            own = {j: m for j, m in zip(joints, joint_move)}
            self.add(name, head, eyes, move, own, size=k)
            if abs(k - 1) > 1e-4:
                self.bank.extra.setdefault("face_scale", {})[name] = round(k - 1, 6)

    def face_channels(self) -> None:
        d = np.load(c.HERO / f"face_sliders_{self.gender}.npz")
        wide = {s.id for s in sl.SLIDERS if s.group == "Eyes" or s.id in ("face_gender", "brow_height", "brow_ridge")}
        for name, move, eyes in zip(d["names"], d["moves"].astype(np.float64), d["eyes"]):
            name = str(name)
            sid = name.split(":")[1]
            size = 1 + (sl.HEAD_SIZE * (1 if name.endswith("pos") else -1) if sid == "head_size" else 0)
            self.add(name, move, eyes, size=size, lids=sid in wide)
            if sid == "head_size":
                self.bank.extra.setdefault("face_scale", {})[name] = round(size - 1, 6)
        self.add(self.teeth.channel, self.teeth.lift, np.zeros((2, 3)))

    def shape_channels(self) -> None:
        """Complete faces that a character can start from. Their channels are mixed, and the sliders come on top."""
        path = c.HERO / f"shapes_{self.gender}.npz"
        rows, presets = [], []
        self.bank.extra |= {"shapes": rows, "presets": presets}
        if not path.is_file():
            return
        d = np.load(path)
        for i, label, group, look, move, eyes in zip(d["ids"], d["labels"], d["groups"], d["looks"], d["moves"].astype(np.float64), d["eyes"].astype(np.float64)):
            self.add(f"shape:{i}", move, eyes, lids=True)
            rows.append({"id": str(i), "label": str(label), "channel": f"shape:{i}", "group": str(group)})
            presets.append({"id": str(i), "label": str(label), "group": str(group), "values": {}, "shapes": {str(i): 1.0}, **json.loads(str(look))})

    def _random_weights(self, count=4000) -> np.ndarray:
        """Weights of the head's channels for random characters: half of them likely ones, half with every slider anywhere."""
        names = list(self.brow_rows)
        at = {n: i for i, n in enumerate(names)}
        r = np.random.default_rng(5)
        out = np.zeros((count, len(names)))
        for s in sl.SLIDERS:
            x = np.r_[np.clip(r.normal(0, 0.35, count // 2), -0.9, 0.9), r.uniform(-1, 1, count - count // 2)]
            out[:, at[f"face:{s.id}:neg"]], out[:, at[f"face:{s.id}:pos"]] = np.maximum(-x, 0), np.maximum(x, 0)
        shapes = [i for n, i in at.items() if n.startswith("shape:")]
        if shapes:
            out[np.arange(count), r.choice(shapes, count)] = r.uniform(0, 1, count)
        return out

    def finish(self) -> None:
        b = self.bank
        have = set(b.channels)
        b.extra["sliders"] = [s for s in b.extra["sliders"] if s.get("tab") != "face"] + [s for s in sl.table() if s["neg"] in have]
        # The engine's face file holds the product of this table with the control matrix.
        import expressions as ex

        mix = dr.control_mix(self.gender, ex.mean_face())
        i, j = np.nonzero(np.abs(mix) > 1e-7)
        # Hair and other things that lie on the head name points of the head model. This says where those are in the packed model.
        # The packer cuts the face into parts, so a point may be there more than once. The first one is enough.
        n = len(c.gnm().template)
        source = self.base_parts["hd_face"].source
        ids, mesh, vertex = [], [], []
        for k, (_, part, pick) in enumerate(self.packed):
            if part == "hd_face":
                src = source[pick]
                at = np.nonzero((src >= 0) & (src < n))[0]
                ids.append(src[at])
                mesh.append(np.full(len(at), self.first + k))
                vertex.append(at)
        ids, one = np.unique(np.concatenate(ids), return_index=True)
        b.extra["skin_points"] = {"ids": ids.tolist(), "mesh": np.concatenate(mesh)[one].tolist(), "vertex": np.concatenate(vertex)[one].tolist()}
        # A place in the head model's file is `(-x, y, -z)` of a place on the body in metres, minus the hook, in the file's axes.
        hook = self.h.join.body["bones"]["necklwr_g"]
        b.extra["head_space"] = {"hook": [round(float(x), 7) for x in hook]}
        weights = self._random_weights()
        b.extra["guards"] = [guards.table(self.brow, self.brow_rows, weights), guards.table(self.teeth, self.teeth_rows, weights)]
        b.extra["driver_mix"] = [[int(a), int(e), round(float(mix[a, e]), 6)] for a, e in zip(i, j)]
        b.write(self.mod / "mpfb_morphs" / f"{self.h.prefix}.mpfbm")
        size = (self.mod / "mpfb_morphs" / f"{self.h.prefix}.mpfbm").stat().st_size / 1e6
        print(f"{self.gender}: {len(b.channels)} channels, {len(b.extra['sliders'])} sliders, {size:.1f} MB")


def build(gender: str, mod: Path, body_mod: Path) -> None:
    b = HeadBank(gender, mod, body_mod)
    b.body_channels()
    b.face_channels()
    b.shape_channels()
    b.finish()


def looks_only(gender: str, mod: Path) -> None:
    """Writes new hair, colours and skins of the ready-made people into a finished bank. Their faces must be the same as before."""
    path = mod / "mpfb_morphs" / f"{c.PREFIX[gender]}.mpfbm"
    b, d = Bank.read(path), np.load(c.HERO / f"shapes_{gender}.npz")
    have = [r["id"] for r in b.extra["shapes"]]
    if have != [str(i) for i in d["ids"]]:
        raise ValueError(f"the bank has other people than shapes_{gender}.npz, so it must be built again")
    for i, label, look, row in zip(d["ids"], d["labels"], d["looks"], b.extra["presets"]):
        row |= {"label": str(label), **json.loads(str(look))}
    b.write(path)
    print(f"{gender}: new looks for {len(have)} people")


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("gender", choices=c.GENDERS)
    p.add_argument("mod", type=Path)
    p.add_argument("body_mod", type=Path, nargs="?", help="needed for a new bank")
    p.add_argument("--looks", action="store_true", help="change only the hair, colours and skins of the ready-made people")
    a = p.parse_args()
    if a.looks:
        looks_only(a.gender, a.mod.resolve())
    else:
        build(a.gender, a.mod.resolve(), a.body_mod.resolve())
