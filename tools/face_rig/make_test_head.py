"""Makes a head with a face file out of a stock head, to try the face engine (docs/FACE.md).

  python make_test_head.py <unpacked stock head folder> <stock head .mdl> <kjk.exe> <mod folder>

The first folder is what `kjk mdl unpack` writes for a head such as `p_bastilah`. The script moves
the skin of the face and the eyelids from the head's own face bones to 48 new ones (`fx_00` to
`fx_47`). It works out a face file by which the new bones move the skin the way the old ones did,
adds simple face controls and mouth shapes, and packs the head into a mod. The head looks like the
stock one. It is made to test the engine, not to be played with. It needs numpy.
"""

import json
import struct
import subprocess
import sys
from pathlib import Path

import numpy as np

DRIVERS = [
    "f_jaw_g", "f_um_g", "f_lmc_g", "f_rmc_g", "f_llm_g", "f_rlm_g", "f_tonguetip_g",
    "f_lbrw_g", "f_rbrw_g", "f_mdbrw_g", "f_llweye_g", "f_rlweye_g", "f_lns_g", "f_rns_g",
    "eyela", "eyera", "eyellid", "eyerlid", "neck_g", "head_g", "necklwr_g",
]
NOT_FACE = {"head_g", "neck_g", "necklwr_g"}
# The two last face bones carry the eyelids.
SKIN_BONES = 46
BONES = SKIN_BONES + 2


def read_glb(path):
    data = path.read_bytes()
    size = struct.unpack("<I", data[12:16])[0]
    return json.loads(data[20 : 20 + size]), data[20 + size + 8 :]


def write_glb(path, gltf, blob):
    blob = bytes(blob) + b"\0" * (-len(blob) % 4)
    gltf["buffers"] = [{"byteLength": len(blob)}]
    text = json.dumps(gltf, separators=(",", ":")).encode()
    text += b" " * (-len(text) % 4)
    with path.open("wb") as out:
        out.write(struct.pack("<4sII", b"glTF", 2, 28 + len(text) + len(blob)))
        out.write(struct.pack("<II", len(text), 0x4E4F534A) + text)
        out.write(struct.pack("<II", len(blob), 0x004E4942) + blob)


def accessor(gltf, blob, index):
    kinds = {5121: "u1", 5123: "<u2", 5125: "<u4", 5126: "<f4"}
    widths = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4, "MAT4": 16}
    of = gltf["accessors"][index]
    view = gltf["bufferViews"][of["bufferView"]]
    start = view.get("byteOffset", 0) + of.get("byteOffset", 0)
    kind, width = np.dtype(kinds[of["componentType"]]), widths[of["type"]]
    step = view.get("byteStride", kind.itemsize * width)
    rows = [
        np.frombuffer(blob, kind, width, start + row * step) for row in range(of["count"])
    ]
    return np.array(rows)


def turn(xyzw):
    x, y, z, w = xyzw
    return np.array([
        [1 - 2 * (y * y + z * z), 2 * (x * y - z * w), 2 * (x * z + y * w)],
        [2 * (x * y + z * w), 1 - 2 * (x * x + z * z), 2 * (y * z - x * w)],
        [2 * (x * z - y * w), 2 * (y * z + x * w), 1 - 2 * (x * x + y * y)],
    ])


def worlds(nodes):
    parents = {child: at for at, node in enumerate(nodes) for child in node.get("children", [])}
    done = {}

    def world(at):
        if at not in done:
            node, local = nodes[at], np.eye(4)
            local[:3, :3] = turn(node.get("rotation", [0, 0, 0, 1]))
            local[:3, 3] = node.get("translation", [0, 0, 0])
            done[at] = world(parents[at]) @ local if at in parents else local
        return done[at]

    return [world(at) for at in range(len(nodes))]


def kotor(points):
    """glTF's axes to the game's: X stays, the face looks along +Y, and Z is up."""
    points = np.asarray(points, float)
    return np.stack([points[..., 0], -points[..., 2], points[..., 1]], -1)


def spread(points, count):
    """The places in the list of `count` points, each as far as can be from those before it."""
    chosen = [0]
    near = np.linalg.norm(points - points[chosen[0]], axis=1)
    while len(chosen) < count:
        chosen.append(int(np.argmax(near)))
        near = np.minimum(near, np.linalg.norm(points - points[chosen[-1]], axis=1))
    return np.array(chosen)


def motion(at, origin, part):
    """How points move when the bone at `origin` moves by one unit of its number `part`."""
    axis = np.eye(3)[part % 3]
    if part < 3:
        return np.broadcast_to(axis, at.shape)
    return np.cross(axis, at - origin)


def main():
    source, stock_mdl, kjk, mod = map(Path, sys.argv[1:5])
    name = source.name.removeprefix("unp_")
    gltf, blob = read_glb(source / f"{name}.glb")
    nodes = gltf["nodes"]
    place = {node["name"]: at for at, node in enumerate(nodes)}
    world = worlds(nodes)
    head = world[place["head_g"]]

    def in_head(node, points):
        moved = points @ world[node][:3, :3].T + world[node][:3, 3]
        return (moved - head[:3, 3]) @ head[:3, :3]

    def shape(node):
        parts = gltf["meshes"][nodes[node]["mesh"]]["primitives"][0]
        get = lambda key: accessor(gltf, blob, parts["attributes"][key])  # noqa: E731
        normals = get("NORMAL") @ world[node][:3, :3].T @ head[:3, :3]
        faces = accessor(gltf, blob, parts["indices"]).reshape(-1, 3).astype(int)
        return in_head(node, get("POSITION")), normals, get("TEXCOORD_0"), faces, get, parts

    face_node = place["head"]
    points, normals, uvs, faces, get, parts = shape(face_node)
    joints = [nodes[at]["name"] for at in gltf["skins"][nodes[face_node]["skin"]]["joints"]]
    raw_joints, raw_weights = get("JOINTS_0").astype(int), get("WEIGHTS_0")
    old = {joint: np.zeros(len(points)) for joint in joints}
    for corner in range(4):
        for at, joint in enumerate(joints):
            on = raw_joints[:, corner] == at
            old[joint][on] += raw_weights[on, corner]
    at_k = kotor(points)
    origin = {bone: kotor(in_head(place[bone], np.zeros((1, 3))))[0] for bone in DRIVERS}

    # The skin that the old face bones move, and the new bones on it.
    moving = sum(old[joint] for joint in joints if joint not in NOT_FACE)
    # Two points far apart in what moves them count as far apart. The lips touch, and a bone of the
    # upper lip must not carry the lower one.
    carried = np.stack([old[joint] for joint in joints], 1)
    sorted_apart = np.concatenate([at_k, carried * 0.02], 1)
    on_face = np.flatnonzero(moving > 0.05)
    chosen = on_face[spread(sorted_apart[on_face], SKIN_BONES)]
    centers = at_k[chosen]
    share = np.clip(moving * 3, 0, 1)
    neck = old.get("neck_g", 0) + old.get("necklwr_g", 0)
    share = np.minimum(share, 1 - neck)
    far = np.linalg.norm(sorted_apart[:, None] - sorted_apart[chosen][None], axis=2)
    spots = np.exp(-((far / 0.009) ** 2)) + 1e-9
    keep = np.argsort(-spots, axis=1)[:, :3]
    fine = np.zeros_like(spots)
    np.put_along_axis(fine, keep, np.take_along_axis(spots, keep, 1), 1)
    fine *= (share / fine.sum(1))[:, None]

    names = [f"fx_{at:02}" for at in range(BONES)] + ["head_g", "neck_g", "necklwr_g"]
    weights = np.zeros((len(points), len(names)))
    weights[:, :SKIN_BONES] = fine
    weights[:, BONES] = 1 - share - neck
    weights[:, BONES + 1] = old.get("neck_g", 0)
    weights[:, BONES + 2] = old.get("necklwr_g", 0)

    # How the new bones have to move to give the skin the old bones' movement.
    lhs = np.zeros((3 * len(points), 6 * SKIN_BONES))
    for bone in range(SKIN_BONES):
        for part in range(6):
            by = weights[:, bone, None] * motion(at_k, centers[bone], part)
            lhs[:, 6 * bone + part] = by.reshape(-1)
    under_jaw = ("f_llm_g", "f_rlm_g", "f_tonguetip_g")
    rhs = np.zeros((3 * len(points), 6 * len(DRIVERS)))
    for at, driver in enumerate(DRIVERS):
        if driver in NOT_FACE:
            continue
        on = old.get(driver, np.zeros(len(points)))
        if driver == "f_jaw_g":
            on = on + sum(old.get(child, 0) for child in under_jaw)
        for part in range(6):
            rhs[:, 6 * at + part] = (on[:, None] * motion(at_k, origin[driver], part)).reshape(-1)
    # A turn of the small bones is worth less than a move, which keeps the turns small.
    ridge = np.tile([1e-3] * 3 + [3e-5] * 3, SKIN_BONES)
    solved = np.linalg.solve(lhs.T @ lhs + np.diag(ridge), lhs.T @ rhs)
    missed = np.linalg.norm((lhs @ solved - rhs).reshape(-1, 3, rhs.shape[1]), axis=1)
    moves = [6 * at + part for at in range(len(DRIVERS)) for part in range(3)]
    print("when an old bone moves by 5 mm, the skin misses its old place by",
          f"{missed[:, moves].max() * 5:.2f} mm at most and by",
          f"{np.sqrt((missed[:, moves] ** 2).mean()) * 5:.3f} mm in the mean")
    follow = np.zeros((6 * BONES, 6 * len(DRIVERS)))
    follow[: 6 * SKIN_BONES] = solved

    # The eyelids are meshes of their own on the stock head. They join the face, each on a bone
    # that does what the lid's own bone does and follows the eyeball up and down by a third.
    places = list(centers)
    for side, (lid, ball) in enumerate([("eyellid", "eyela"), ("eyerlid", "eyera")]):
        lid_points, lid_normals, lid_uvs, lid_faces, *_ = shape(place[lid])
        faces = np.concatenate([faces, lid_faces + len(points)])
        points = np.concatenate([points, lid_points])
        normals = np.concatenate([normals, lid_normals])
        uvs = np.concatenate([uvs, lid_uvs])
        more = np.zeros((len(lid_points), len(names)))
        more[:, SKIN_BONES + side] = 1
        weights = np.concatenate([weights, more])
        places.append(origin[lid])
        row = 6 * (SKIN_BONES + side)
        for part in range(6):
            follow[row + part, 6 * DRIVERS.index(lid) + part] = 1
        follow[row + 3, 6 * DRIVERS.index(ball) + 3] = 0.35
        del nodes[place[lid]]["mesh"]

    controls, control = make_controls(follow)
    visemes = make_visemes(controls)
    face = {
        "version": 1,
        "drivers": DRIVERS,
        "bones": names[:BONES],
        "follow": np.round(follow, 6).tolist(),
        "controls": controls,
        "control": np.round(control, 6).tolist(),
        "visemes": visemes,
        "blink": {"left": "eyes_closed_l", "right": "eyes_closed_r"},
    }

    # The new bones and the new skin go into the glTF file.
    blob = bytearray(blob)

    def add(array, component, kind, bounds=False):
        blob.extend(b"\0" * (-len(blob) % 4))
        view = {"buffer": 0, "byteOffset": len(blob), "byteLength": array.nbytes}
        blob.extend(array.tobytes())
        gltf["bufferViews"].append(view)
        of = {"bufferView": len(gltf["bufferViews"]) - 1, "componentType": component,
              "count": len(array), "type": kind}
        if bounds:
            of |= {"min": array.min(0).tolist(), "max": array.max(0).tolist()}
        gltf["accessors"].append(of)
        return len(gltf["accessors"]) - 1

    first = len(nodes)
    for bone, at in enumerate(places):
        nodes.append({"name": names[bone],
                      "translation": [float(at[0]), float(at[2]), float(-at[1])]})
        nodes[place["head_g"]]["children"].append(first + bone)
    order = np.argsort(-weights, axis=1)[:, :4]
    top = np.take_along_axis(weights, order, 1)
    top = np.where(top > 1e-4, top, 0)
    top /= top.sum(1, keepdims=True)
    # The points go back into the space of the face's own node.
    back = np.linalg.inv(world[face_node]) @ head
    local = points @ back[:3, :3].T + back[:3, 3]
    local_normals = normals @ back[:3, :3].T
    parts["attributes"] = {
        "POSITION": add(local.astype("<f4"), 5126, "VEC3", True),
        "NORMAL": add(local_normals.astype("<f4"), 5126, "VEC3"),
        "TEXCOORD_0": add(uvs.astype("<f4"), 5126, "VEC2"),
        "JOINTS_0": add(order.astype("<u2"), 5123, "VEC4"),
        "WEIGHTS_0": add(top.astype("<f4"), 5126, "VEC4"),
    }
    parts["indices"] = add(faces.reshape(-1, 1).astype("<u2"), 5123, "SCALAR")
    skin_joints = list(range(first, first + BONES))
    skin_joints += [place[bone] for bone in ("head_g", "neck_g", "necklwr_g")]
    all_worlds = worlds(nodes)
    binds = np.array([np.linalg.inv(all_worlds[at]) @ all_worlds[face_node] for at in skin_joints])
    gltf["skins"].append({
        "name": "face",
        "joints": skin_joints,
        "inverseBindMatrices": add(
            binds.transpose(0, 2, 1).reshape(-1, 16).astype("<f4"), 5126, "MAT4"
        ),
    })
    nodes[face_node]["skin"] = len(gltf["skins"]) - 1

    work, override, models = mod / "work", mod / "override", mod / "models"
    for folder in (work, override, models):
        folder.mkdir(parents=True, exist_ok=True)
    write_glb(work / f"{name}.glb", gltf, blob)
    meta = (source / f"{name}.kjkmdl.toml").read_text(encoding="utf-8")
    # The lids' meshes are gone, and their settings with them.
    blocks = meta.split("\n[[")
    blocks = [block for block in blocks
              if not (block.startswith("meshes]]")
                      and any(f'node = "{lid}"\n' in block for lid in ("eyellid", "eyerlid")))]
    (work / f"{name}.kjkmdl.toml").write_text("\n[[".join(blocks), encoding="utf-8")
    (models / f"{name}.kjkface").write_text(json.dumps(face), encoding="utf-8")
    (models / f"{name}.toml").write_text(
        "[speech]\ncoarticulation = true\n\n[face]\nblink = 1.0\nsaccades = 1.0\nlid_follow = 1.0\n",
        encoding="utf-8",
    )
    subprocess.run(
        [kjk, "mdl", "pack", work / f"{name}.glb", "--meta", work / f"{name}.kjkmdl.toml",
         "--reference", stock_mdl, "--preserve-skeleton", "--auto-split-skin", "--optimize-cache",
         "--lods", "--out", override],
        check=True,
    )


def make_controls(follow):
    """Simple controls, each made of movements of the stock head's own bones."""
    made = {}

    def add(name, **moves):
        state = np.zeros(6 * len(DRIVERS))
        for driver, by in moves.items():
            at = 6 * DRIVERS.index(driver)
            state[at : at + 6] += by
        made[name] = follow @ state

    # The character's left is -X, the face looks along +Y, and Z is up.
    for side, letter, out in (("l", "l", -1), ("r", "r", 1)):
        mouth, brow = f"f_{side}mc_g", f"f_{side}brw_g"
        lower, cheek, nose = f"f_{side}lm_g", f"f_{side}lweye_g", f"f_{side}ns_g"
        lid = {"l": "eyellid", "r": "eyerlid"}[side]
        add(f"eyes_closed_{letter}", **{lid: [0, 0, 0, -0.62, 0, 0]})
        add(f"upper_lid_raiser_{letter}", **{lid: [0, 0, 0, 0.16, 0, 0]})
        add(f"lid_tightener_{letter}", **{lid: [0, 0, 0, -0.1, 0, 0], cheek: [0, 0, 0.002, 0, 0, 0]})
        add(f"brow_lowerer_{letter}", **{brow: [-0.002 * out, 0.001, -0.005, 0, 0, 0],
                                         "f_mdbrw_g": [0, 0.0005, -0.002, 0, 0, 0]})
        add(f"inner_brow_raiser_{letter}", f_mdbrw_g=[0, 0, 0.003, 0, 0, 0])
        add(f"outer_brow_raiser_{letter}", **{brow: [0, 0, 0.006, 0, 0, 0]})
        add(f"cheek_raiser_{letter}", **{cheek: [0, 0.001, 0.004, 0, 0, 0],
                                         nose: [0, 0.001, 0.003, 0, 0, 0]})
        add(f"nose_wrinkler_{letter}", **{nose: [0, 0.001, 0.004, 0, 0, 0]})
        add(f"lip_corner_puller_{letter}", **{mouth: [0.007 * out, -0.004, 0.007, 0, 0, 0],
                                              nose: [0.001 * out, 0.001, 0.002, 0, 0, 0]})
        add(f"lip_corner_depressor_{letter}", **{mouth: [0.002 * out, -0.001, -0.006, 0, 0, 0]})
        add(f"lip_stretcher_{letter}", **{mouth: [0.007 * out, -0.003, -0.001, 0, 0, 0]})
        add(f"lip_pucker_{letter}", **{mouth: [-0.006 * out, 0.003, 0, 0, 0, 0],
                                       "f_um_g": [0, 0.002, 0, 0, 0, 0],
                                       lower: [0, 0.003, 0, 0, 0, 0]})
        add(f"lower_lip_depressor_{letter}", **{lower: [0, 0, -0.005, 0, 0, 0]})
        add(f"upper_lip_raiser_{letter}", f_um_g=[0, 0, 0.002, 0, 0, 0])
        add(f"lip_pressor_{letter}", **{lower: [0, -0.001, 0.001, 0, 0, 0]})
    add("jaw_drop", f_jaw_g=[0, 0, 0, -0.32, 0, 0])
    add("chin_raiser_b", f_jaw_g=[0, 0, 0.001, 0.02, 0, 0])
    return list(made), np.stack(list(made.values()), 1)


def make_visemes(controls):
    """The 16 mouth shapes of a `.lip` file, made of the controls."""
    both = lambda name, by: {f"{name}_l": by, f"{name}_r": by}  # noqa: E731
    spread_, round_ = lambda by: both("lip_stretcher", by), lambda by: both("lip_pucker", by)  # noqa: E731
    shapes = [
        {},
        {"jaw_drop": 0.22, **spread_(0.6)},
        {"jaw_drop": 0.35, **spread_(0.5)},
        {"jaw_drop": 0.75, **spread_(0.2)},
        {"jaw_drop": 0.5, **round_(0.6)},
        {"jaw_drop": 0.2, **round_(1.0)},
        {"jaw_drop": 0.12, **spread_(0.4), **both("lower_lip_depressor", 0.2)},
        {"jaw_drop": 0.15, **round_(0.7), **both("lower_lip_depressor", 0.2)},
        {"jaw_drop": 0.05, **both("upper_lip_raiser", 0.5), **both("lip_pressor", 0.6)},
        {"jaw_drop": 0.3, **spread_(0.2)},
        {"jaw_drop": 0.18, **spread_(0.2)},
        {**both("lip_pressor", 1.0)},
        {"jaw_drop": 0.25, **spread_(0.2)},
        {"jaw_drop": 0.2, **round_(0.5)},
        {"jaw_drop": 0.65, **spread_(0.3)},
        {"jaw_drop": 0.6, **round_(0.3)},
    ]
    return [[shape.get(name, 0.0) for name in controls] for shape in shapes]


if __name__ == "__main__":
    main()
