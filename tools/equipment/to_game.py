"""Writes finished outfits into a mod folder, so that Studio and the game can put them on.

    python to_game.py <mod folder> h_m h_f ... [--no-textures]

For the outfit h_m and its look k1_01, the command writes these files. `docs/EQUIPMENT-BUILD.md` describes them.

    override/kotorhm.mdl, kotorhm_lod1.mdl, kotorhm_lod2.mdl     the three detail levels, with the skeleton of the body
    override/khm_k101_0.tpc, _0_n.tpc, _0_rm.tpc, _0_e.tpc       the pictures of the look at detail level 0
    mpfb_gear/kotor_h_m.kjkgear                                  the facts, the looks, and the skin that the outfit hides
    mpfb_gear/kotor_h_m.mpfbm                                    how each slider moves the outfit
    mpfb_gear/equipment.json                                     which item of the games is which outfit and look

A stiff plate over a joint of the body can hang on a helper joint (joints.py). The three models then have one more node for it, and the
.kjkgear file has the list "joints" with the bones that it follows. An outfit without helper joints has neither.

The long triangles of moving cloth are cut into shorter ones on the way (shorter.py), so the full model has more points than light.npz.

The mod folder has to hold the bodies already. The rows of other outfits in equipment.json stay as they are.
"""
from __future__ import annotations

import argparse
import json
import zlib
from pathlib import Path
from types import SimpleNamespace

import numpy as np
from PIL import Image
from scipy.spatial.transform import Rotation

import joints as jt
import maps
import outfit_file
import parts as pt
from common import BUILD, EQ, GENDER, clothes_tools, core, read_json, run, say
from only_one import only_one

fitting, wardrobe = clothes_tools("export", "wardrobe")

from bank_file import BankFile, pack_row  # noqa: E402
from model_space import BANK, BODIES, mhr, places, to_body, to_mesh  # noqa: E402

LEVELS = 3
ENDINGS = ("", "_lod1", "_lod2")
NONE = 0xFFFFFFFF


def names(o: dict) -> SimpleNamespace:
    """The names of the files of an outfit. A texture's name may have 16 letters at most."""
    letter, side = o["name"], o["side"]
    model = f"kotor{letter}{side}"
    return SimpleNamespace(outfit=f"kotor_{letter}_{side}", model=model, mesh=f"of_{model}", stuff=lambda level: f"{model}{level}",
                           picture=lambda look, level: f"k{letter}{side}_{look.replace('_', '')}_{level}")


def helpers(bones: list, n: SimpleNamespace) -> list:
    """The helper joints among the bones of an outfit, as the .kjkgear file lists them. `bone` is the whole name in light.npz."""
    out = []
    for bone in filter(jt.is_joint, bones):
        part, shares, centre = jt.read(bone)
        shares = sorted(shares.items(), key=lambda x: -x[1])
        out.append({"bone": bone, "node": f"joint_{n.model}_{len(out) + 1}", "part": part, "bones": [[b, round(s, 6)] for b, s in shares], "at": [float(x) for x in centre]})
    return out


# ------------------------------------------------ the models


def bare(gender: str, used: set):
    """The body model without its meshes. An outfit has the same skeleton. A bone of `used` that the skin of the body does not
    have, such as the neck, is added to the skin."""
    stem, prefix = core.BODY_MODEL[gender], core.PREFIX[gender]
    tmp = BODIES / "mod2_tmp" / gender / prefix
    g, buf, nodes, parents, world, _, acc = mhr.load_glb(tmp / f"{stem}_mhr.glb")
    skin = next(nd["skin"] for nd in nodes if "mesh" in nd)
    gone = {nd["name"] for nd in nodes if "mesh" in nd}
    g = json.loads(json.dumps(g))
    keep = [i for i, nd in enumerate(g["nodes"]) if nd.get("name") not in gone]
    new = {old: k for k, old in enumerate(keep)}
    g["nodes"] = [g["nodes"][i] for i in keep]
    for nd in g["nodes"]:
        if "children" in nd:
            nd["children"] = [new[i] for i in nd["children"] if i in new]
    for s in g["scenes"]:
        s["nodes"] = [new[i] for i in s["nodes"] if i in new]
    for s in g["skins"]:
        s["joints"] = [new[i] for i in s["joints"]]
        if "skeleton" in s:
            s["skeleton"] = new[s["skeleton"]]
    g["meshes"], g["materials"] = [], []
    reference = mhr.REF_TMP / prefix / f"{stem}.mdl"
    gb = mhr.GlbBuilder(g, buf)
    up = {new[i]: new[parents[i]] for i in keep if i in parents}
    joints = fitting.add_bones(gb, skin, gb.g["nodes"], up, {new[i]: world[i] for i in keep}, acc, used, gender)
    return gb, skin, joints, tmp / f"{stem}_mhr.kjkmdl.toml", reference, stem


def add_helpers(gb, skin_id: int, joints: dict, extra: list) -> None:
    """Adds a node for each helper joint and puts it into the skin. The node hangs on the bone with the largest share. At rest it stands at
    the fixed place of the joint and is not turned."""
    skin = gb.g["skins"][skin_id]
    where = gb.g["accessors"][skin["inverseBindMatrices"]]
    start = gb.g["bufferViews"][where["bufferView"]].get("byteOffset", 0) + where.get("byteOffset", 0)
    binds = list(np.frombuffer(bytes(gb.buf[start : start + 64 * where["count"]]), "<f4").reshape(-1, 4, 4).transpose(0, 2, 1).astype(np.float64))
    for one in extra:
        main = joints[one["bones"][0][0]]
        rest = np.eye(4)
        rest[:3, 3] = to_body(np.array(one["at"]))
        local = binds[main] @ rest
        k = len(gb.g["nodes"])
        gb.g["nodes"].append({"name": one["node"], "translation": local[:3, 3].tolist(), "rotation": Rotation.from_matrix(local[:3, :3]).as_quat().tolist()})
        gb.g["nodes"][skin["joints"][main]].setdefault("children", []).append(k)
        joints[one["bone"]] = len(skin["joints"])
        skin["joints"] = skin["joints"] + [k]
        binds.append(np.linalg.inv(rest))
    gb.set_skin_binds(skin_id, np.stack(binds))


def four(w: np.ndarray, bones: list, joints: dict, name: str):
    """The four strongest bones of each point."""
    order = np.argsort(-w, axis=1)[:, :4]
    w4 = np.take_along_axis(w, order, 1)
    lost = float((1 - w4.sum(1) / w.sum(1)).max())
    if lost > 0.02:
        raise SystemExit(f"{name}: a point hangs on more than four bones, and the others have {100 * lost:.1f} % of it")
    j4 = np.array([joints.get(b, -1) for b in bones])[order]
    if (j4[w4 > 0] < 0).any():
        missing = sorted({bones[i] for i in order[(j4 < 0) & (w4 > 0)]})
        raise SystemExit(f"{name}: the body model has no bone {', '.join(missing)}")
    j4[w4 <= 0] = 0
    return j4, w4 / w4.sum(1, keepdims=True)


def found(glb: Path, v, uv, n, label: str) -> dict:
    """For each mesh of a packed model the numbers of its points before the packing. A point at a sharp edge has a copy for each side of the
    edge, and only the direction tells the copies apart."""
    g, _, nodes, _, world, _, acc = mhr.load_glb(glb)
    tree, out = core.B.cKDTree(np.c_[v, 0.002 * uv, 0.0002 * n]), {}
    for i, nd in enumerate(nodes):
        if "mesh" in nd and nd["name"] in (here := places(glb)):
            x, t = here[nd["name"]]
            way = to_body(acc(g["meshes"][nd["mesh"]]["primitives"][0]["attributes"]["NORMAL"]).astype(np.float64) @ world[i][:3, :3].T)
            far, k = tree.query(np.c_[x, 0.002 * t, 0.0002 * way])
            if far.max() > 3e-4:
                raise SystemExit(f"{label} {nd['name']}: points were not found again ({1000 * far.max():.2f} mm)")
            out[nd["name"]] = k
    return out


def models(name: str, m: dict, n: SimpleNamespace, mod: Path) -> list:
    """Packs the three detail levels. Gives for each level the meshes as the game has them: name, points, triangles, and the
    number of each point in light.npz."""
    gender = GENDER[name[-1]]
    out = []
    bones = [str(x) for x in m["bones"]]
    extra = helpers(bones, n)
    used = {b for b, on in zip(bones, (m["weight"] > 0).any(0)) if on and not jt.is_joint(b)} | {b for one in extra for b, _ in one["bones"]}
    work = BUILD / name / "game"
    for level, end in enumerate(ENDINGS):
        gb, skin, joints, meta0, reference, stem = bare(gender, used)
        if extra:
            add_helpers(gb, skin, joints, extra)
        at, f, uv = m[f"k{level}"], m[f"f{level}"], m[f"uv{level}"] * [1, -1] + [0, 1]
        v, nn = m["v"][at].astype(float), m["n"][at].astype(float)
        if level == 2:
            v, nn = v - nn * m["low2"][:, None], m["n2"].astype(float)
        j4, w4 = four(m["weight"][at].astype(float), bones, joints, name)
        mi = gb.add_mesh(n.mesh, n.stuff(level), to_body(v), to_body(nn), uv, f, j4, w4)
        gb.g["nodes"].append({"name": n.mesh, "mesh": mi, "skin": skin})
        gb.g["nodes"][0].setdefault("children", []).append(len(gb.g["nodes"]) - 1)
        file = n.model + end
        folder = work / f"level{level}"
        folder.mkdir(parents=True, exist_ok=True)
        glb, meta = folder / f"{file}.glb", folder / f"{file}.kjkmdl.toml"
        gb.write(glb)
        mhr.write_custom_sidecar(meta0, meta, [{"node": n.mesh, "kind": "skin", "bitmap": n.stuff(level)}])
        meta.write_text(meta.read_text(encoding="utf-8").replace(f'name = "{stem}"', f'name = "{file}"', 1), encoding="utf-8")
        run("mdl", "pack", glb, "--meta", meta, "--reference", reference, "--auto-split-skin", "--optimize-cache", "--allow-bone-drift", "--out", folder / "packed")
        run("mdl", "unpack", folder / "packed" / f"{file}.mdl", "--out", folder / "unpacked")
        back = folder / "unpacked" / f"{file}.glb"
        now, tri = places(back), wardrobe.faces(back)
        old = found(back, v, uv, nn, file)
        rows, count = [], 0
        for mesh, (x, t) in now.items():
            if not mesh.startswith(n.mesh):
                continue
            rows.append((mesh, len(x), tri[mesh], at[old[mesh]]))
            count += len(tri[mesh])
        if count != len(f):
            raise SystemExit(f"{file}: {len(f)} triangles went in and {count} came out")
        for p in (folder / "packed").glob(f"{file}.md?"):
            fitting.replace(p, mod / "override" / p.name)
        out.append(rows)
    return out


# ------------------------------------------------ the sliders


def bank(name: str, m: dict, rows: list, path: Path) -> int:
    """How the points and the directions of the full model change with each slider."""
    base = BankFile.read(BODIES / "mod2/mpfb_morphs" / f"{BANK[GENDER[name[-1]]]}.mpfbm")
    b = BankFile()
    b.version, b.prefix, b.head, b.offsets, b.extra = 2, base.prefix, base.head, [], {}
    b.meshes = [(0, mesh, count) for mesh, count, _, _ in rows]
    b.channels = {}
    for k, channel in enumerate(m["channels"]):
        move, turn = m["move"][k].astype(float), m["turn"][k].astype(float)
        got = [pack_row(i, to_mesh(move[at]), to_mesh(turn[at])) for i, (_, _, _, at) in enumerate(rows)]
        if got := [x for x in got if x is not None]:
            b.channels[str(channel)] = got
    b.write(path)
    return len(b.channels)


# ------------------------------------------------ the pictures


def compiled(png, out: Path, *more) -> None:
    """Compiles a picture when it is newer than its texture. The texture file is replaced as a whole."""
    new = out.with_name(out.stem + ".new.tpc")
    open(png, "rb").close()            # `rebuild.py` only knows the files that this program opens itself
    run("mdl", "tex", png, "--out", new, *more)
    new.replace(out)


def fine(name: str, look: dict, level: int) -> str:
    """The keys of the fine surface for the `_rm` map: how many metres of the garment lie across the texture, and what the look adds
    under "fine", such as {"fine_weave_mm": 0.8}."""
    with np.load(BUILD / name / "light.npz") as z:
        v, f, uv = z["v"][z[f"k{level}"]].astype(float), z[f"f{level}"], z[f"uv{level}"].astype(float)
    a, b = v[f[:, 1:]] - v[f[:, :1]], uv[f[:, 1:]] - uv[f[:, :1]]
    real = np.linalg.norm(np.cross(a[:, 0], a[:, 1]), axis=1).sum()
    flat = np.abs(b[:, 0, 0] * b[:, 1, 1] - b[:, 0, 1] * b[:, 1, 0]).sum()
    keys = {"fine_metres": round(float((real / flat) ** 0.5), 4), **look.get("fine", {})}
    if level == 0:
        keys["fine_gaps"] = 1000 * maps.GAPS
    return "; ".join(f"{k} {x}" for k, x in keys.items())


def textures(name: str, looks: list, n: SimpleNamespace, mod: Path) -> None:
    work = BUILD / name / "game"
    work.mkdir(parents=True, exist_ok=True)
    for look in looks:
        folder = BUILD / name / "maps" / look["name"]
        for level in range(LEVELS):
            out = mod / "override" / f"{n.picture(look['name'], level)}.tpc"
            source = folder / f"{level}_colour.png"
            if not source.is_file():
                raise SystemExit(f"{name}: the look {look['name']} has no pictures for detail level {level}. Run maps.py first.")
            compiled(source, out, "--format", "bc7")
            for kind, end in (("normal", "_n"), ("rm", "_rm"), ("glow", "_e")):
                source, to = folder / f"{level}_{kind}.png", out.with_name(out.stem + end + ".tpc")
                if not source.is_file():
                    to.unlink(missing_ok=True)
                    if kind == "glow" and (BUILD / name / "maps" / looks[0]["name"] / f"{level}_glow.png").is_file():
                        # The game takes the glow of the first look when a look has none. This look has no lamps, so it gets a black picture.
                        Image.new("RGB", (4, 4)).save(work / "dark.png")
                        compiled(work / "dark.png", to, "--format", "bc7")
                    continue
                # Green points up the picture in our normal maps and in the game, so nothing is turned round here. The game keeps the bottom
                # row of a texture first, and its shader reads green along growing v (`relief_test.py`).
                form = ["--format", "bc5"] if kind == "normal" else ["--format", "bc7", *(["--txi", fine(name, look, level)] if kind == "rm" else [])]
                compiled(source, to, *form)


def usual(name: str, looks: list, n: SimpleNamespace, mod: Path) -> None:
    """The model names one texture for each detail level. Small files give these names to the textures of the first look. Such a file
    has its own keys, so the keys of the fine surface are written once more."""
    for level in range(LEVELS):
        for end in ("", "_n", "_rm", "_e"):
            own, of = f"{n.stuff(level)}{end}", f"{n.picture(looks[0]['name'], level)}{end}"
            to = mod / "override" / f"{own}.tpc"
            if (mod / "override" / f"{of}.tpc").is_file():
                new = to.with_name(f"{own}.new.tpc")
                run("mdl", "tex", "--share", of, "--out", new, *(["--txi", fine(name, looks[0], level)] if end == "_rm" else []))
                new.replace(to)
            else:
                to.unlink(missing_ok=True)


# ------------------------------------------------ the facts


def hidden(name: str) -> dict:
    """The skin and the underwear that the outfit always covers."""
    from check import Check
    from underwear import underwear

    ch = Check(name, 0)
    skin, under = ch.b.skin, underwear(GENDER[name[-1]])
    near = core.B.Surface(skin.v, skin.f, 16).closest(under.v[under.f].mean(1))[1]
    return {"skin": ch.hidden, "underwear": ch.hidden[near]}


def lift(name: str) -> dict:
    """How far the outfit stands above the places for things on the belt, the thighs and the back, in metres."""
    import slots
    from bound import Bound

    b = Bound(name, 0)
    r = SimpleNamespace(gender=GENDER[name[-1]], settings={"chest_fit": "supported"}, at=b.at_channel, on=lambda p: b.shape(p)[0])
    return slots.lift(r)


def outfit(name: str, mod: Path, with_textures: bool = True) -> dict:
    o = outfit_file.ready(name)
    n = names(o)
    with np.load(BUILD / name / "light.npz") as z:
        m = {k: z[k] for k in z.files}
    if "unseen" in o.get("layers", {}).get("skirt", {}):
        import coat_extra

        m = coat_extra.seen(m, o["layers"]["skirt"])
    cloth = []
    if (BUILD / name / "cloth.npz").is_file():
        import guides
        import shorter

        if not (sheets := guides.sheets(name)):
            raise SystemExit(f"{name}: it has moving cloth, but no guide came for it. Write its files with the step `game` of rebuild.py.")
        m, cloth = shorter.fit(m, sheets)
    rows = models(name, m, n, mod)
    channels = bank(name, m, rows[0], mod / "mpfb_gear" / f"{n.outfit}.mpfbm")
    gear = wardrobe.GearFile()
    levels = []
    for one in rows:
        # The outfit is never cut, so its triangles have no number of their own.
        levels.append([{"mesh": mesh, "surface": "own", "triangles": len(f), "points": count, "check": zlib.crc32(f.astype("<u4").tobytes()),
                        "start": gear.add(np.arange(len(f) + 1), "<u4"), "of": gear.add(np.full(len(f), NONE), "<u4")} for mesh, count, f, _ in one])
    gone = hidden(name)
    looks = [{"name": k["name"], "label": k["label"], "textures": {n.stuff(i): n.picture(k["name"], i) for i in range(LEVELS)}} for k in o["looks"]]
    head = {
        "version": wardrobe.VERSION, "kind": "outfit", "name": n.outfit, "label": o["label"], "gender": GENDER[o["side"]], "layer": "outer", "place": o.get("place", "whole body"),
        "chest_fit": "supported", "model": n.model, "bank": f"{n.outfit}.mpfbm", "tints": [], "meshes": [], "triangles": len(m["f0"]),
        "hide": {k: gear.add(np.nonzero(x)[0], "<u4") for k, x in gone.items()} | {"outfits": {}},
        "lift": lift(name), "author": "kjk", "licence": "CC0", "levels": levels, "looks": looks,
    }
    if extra := helpers([str(x) for x in m["bones"]], n):
        head["joints"] = [{k: x for k, x in one.items() if k != "bone"} for one in extra]
    if o.get("arms_out"):
        head["arms_out"] = float(o["arms_out"])
    if cloth:
        joints = bare(GENDER[o["side"]], set())[2]
        head["cloth"] = [guides.entry(name, c, rows[0], joints, gear) for c in cloth]
        if bad := guides.lost(head, gear, cloth, rows[0]):
            raise SystemExit("\n".join([f"{name}: the file of the game would have fewer marks of the cloth than the build.", *bad]))
    gear.write(mod / "mpfb_gear" / f"{n.outfit}.kjkgear", head)
    if with_textures:
        textures(name, o["looks"], n, mod)
        usual(name, o["looks"], n, mod)
    return {"triangles": [sum(len(f) for _, _, f, _ in one) for one in rows], "meshes": [len(one) for one in rows], "channels": channels, "hidden skin": int(gone["skin"].sum()),
            "hidden underwear": f"{gone['underwear'].sum()} of {len(gone['underwear'])}", "lift": head["lift"]}


def table(done: list[str], mod: Path) -> int:
    """Puts the items of these outfits into equipment.json. `items` of a look names the games and the numbers of the textures."""
    path = mod / "mpfb_gear" / "equipment.json"
    with only_one(path):
        return _table(done, path)


def _table(done: list[str], path: Path) -> int:
    old = read_json(path)["outfits"] if path.is_file() else []
    mine = {names(pt.load(x)).outfit for x in done}
    rows = [r for r in old if r["outfit"] not in mine]
    for x in done:
        o = outfit_file.ready(x)
        n = names(o)
        for look in o["looks"]:
            for game, texture in look["items"]:
                rows.append({"game": game, "letter": o["name"], "gender": GENDER[o["side"]], "texture": texture, "outfit": n.outfit, "look": look["name"]})
    wardrobe.replace_bytes(path, json.dumps({"version": 1, "outfits": rows}, indent=1).encode("utf-8"))
    return len(rows)


def main() -> None:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("mod", type=Path)
    p.add_argument("outfits", nargs="+")
    p.add_argument("--no-textures", action="store_true")
    a = p.parse_args()
    mod = a.mod.resolve()
    if EQ.resolve() not in mod.parents:
        raise SystemExit(f"Choose a folder inside {EQ}. Other folders belong to other tools.")
    for x in a.outfits:
        say(f"{x}: {outfit(x, mod, not a.no_textures)}")
    say(f"equipment.json has {table(a.outfits, mod)} rows")


if __name__ == "__main__":
    main()
