"""Step 2.3, part 1: fit a sculpt onto the original model and measure it at the joints.

The script starts from the rough fit of sculpt_views.py, which scales the
sculpt to the height of the original and turns it to face +Y. It then refines
the fit with an iterative closest point search. Each round takes sample points
on the sculpt, finds the nearest point on the original body's surface, drops
the worst 15% of the pairs and every pair more than 4 cm apart, and solves the
best scale, rotation and move for the rest. The head is left out of the fit,
because the original body model has no head and the sculpt's head is replaced
later anyway.

After the fit, the script measures the distance between the two surfaces at
each joint. It spreads 400,000 points evenly over the original's surface and
takes the points within a ring around the bone. The ring starts at the surface
point nearest the bone and is 4 cm deep. The script then finds the distance
from each of these points to the sculpt's surface. A joint passes when the
median distance is under 1 cm, because Track A keeps the original bones and
cannot move one to fit the sculpt.

Each joint also gets a signed median. A positive value means the original's
surface lies outside the sculpt there. A negative value means the sculpt is
thicker than the original there.

The fitted sculpt is saved as a .blend file with its transform applied.

With --part head, the script fits a head sculpt onto the original head (step
H2). It then differs from the body fit in four ways.
- The original head is hung on the body's headhook, as in pose_guides.py, so
  it stands where the head guides show it. --body names the body model.
- The rough fit uses the head guide `head-000.json`.
- Only the sculpt's skin and lips take part in the fit. The colour labels of
  head_labels.py pick them from the sculpt's texture. The hair, the gold and the
  eyes are left out, because the hair is rebuilt and its shape differs from the
  original's low-poly hair.
- The target is the original's skin mesh `head` alone, without its hair meshes.
- The joints are the face bones, in 6 groups, and the chin. Each ring is 1 cm
  deep, and a group passes when its median distance is under 0.5 cm, because
  the face is much smaller than the body. Pairs more than 1.5 cm apart are
  dropped in the fit, instead of 4 cm.
- The jaw bone f_jaw_g sits inside the head, about 4 cm behind the skin. Its
  ring would land on the original's mouth interior, which a closed sculpt does
  not have. The chin is measured instead. The chin point is the most forward
  point of the original's skin on the centre line (less than 3 mm from it),
  between 1.5 cm and 5 cm below the lower lip bones.

Run through run_blender.py:
    python run_blender.py sculpt_align.py -- --model result.glb --original p_bastilabb.mdl \
        --guides <guides folder> --out <folder> --name body-75-1 [--samples 40000]
        [--part head --body p_bastilabb.mdl]
"""

from __future__ import annotations

import argparse
import json
import os
import sys
from pathlib import Path

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import bpy  # noqa: E402
import numpy as np  # noqa: E402
from mathutils import Matrix, Vector  # noqa: E402
from mathutils.bvhtree import BVHTree  # noqa: E402

import head_labels  # noqa: E402
import kb_common  # noqa: E402
import pose_guides  # noqa: E402
import sculpt_views  # noqa: E402

# Each joint is a bone of the original skeleton. The ring around a bone holds
# the vertices whose distance from the bone lies between the nearest surface
# distance and that distance plus RING metres.
JOINTS = {
    "pelvis": ["pelvis_g"],
    "chest": ["torsoUpr_g"],
    "shoulders": ["lbicep_g", "rbicep_g"],
    "elbows": ["lforearm_g", "rforearm_g"],
    "wrists": ["lhand_g", "rhand_g"],
    "hips": ["lthigh_g", "rthigh_g"],
    "knees": ["lshin_g", "rshin_g"],
    "ankles": ["lfoot_g", "rfoot_g"],
}
RING = 0.04
NECK_CUT = 1.44
PASS = 0.01
DROP = 0.04

# The face bones of a KOTOR head, in groups, for --part head.
HEAD_JOINTS = {
    "lower eyelids": ["f_llweye_g", "f_rlweye_g"],
    "brows": ["f_lbrw_g", "f_rbrw_g", "f_mdbrw_g"],
    "nose": ["f_lns_g", "f_rns_g"],
    "upper lip": ["f_um_g"],
    "mouth corners": ["f_lmc_g", "f_rmc_g"],
    "lower lip": ["f_llm_g", "f_rlm_g"],
    "chin": "chin",
}
HEAD_RING = 0.01
HEAD_PASS = 0.005
HEAD_DROP = 0.015


def world_vertices(obj: bpy.types.Object) -> np.ndarray:
    mesh = obj.data
    co = np.empty(len(mesh.vertices) * 3)
    mesh.vertices.foreach_get("co", co)
    co = co.reshape(-1, 3)
    m = np.array(obj.matrix_world)
    return co @ m[:3, :3].T + m[:3, 3]


def original_tree(objects: list[bpy.types.Object], samples: int) -> tuple[BVHTree, np.ndarray]:
    """A search tree of the original surface, and points spread evenly over it.

    The original model is low-poly, so its vertices are too few to measure a
    joint by. The points are drawn at random over the triangles, in proportion
    to each triangle's area.
    """
    depsgraph = bpy.context.evaluated_depsgraph_get()
    verts: list[Vector] = []
    tris: list[list[int]] = []
    for obj in objects:
        evaluated = obj.evaluated_get(depsgraph)
        mesh = evaluated.to_mesh()
        mesh.calc_loop_triangles()
        base = len(verts)
        verts.extend(evaluated.matrix_world @ v.co for v in mesh.vertices)
        tris.extend([base + i for i in t.vertices] for t in mesh.loop_triangles)
        evaluated.to_mesh_clear()
    v = np.array([tuple(x) for x in verts])
    t = np.array(tris)
    a, b, c = v[t[:, 0]], v[t[:, 1]], v[t[:, 2]]
    area = np.linalg.norm(np.cross(b - a, c - a), axis=1) / 2
    rng = np.random.default_rng(2)
    pick = rng.choice(len(t), size=samples, p=area / area.sum())
    r1, r2 = rng.random(samples), rng.random(samples)
    flip = r1 + r2 > 1
    r1[flip], r2[flip] = 1 - r1[flip], 1 - r2[flip]
    points = a[pick] + r1[:, None] * (b[pick] - a[pick]) + r2[:, None] * (c[pick] - a[pick])
    return BVHTree.FromPolygons(verts, tris), points


def similarity(p: np.ndarray, q: np.ndarray) -> tuple[float, np.ndarray, np.ndarray]:
    """The scale, rotation and move that best map the points p onto q (Umeyama's method)."""
    mp, mq = p.mean(0), q.mean(0)
    x, y = p - mp, q - mq
    u, s, vt = np.linalg.svd(y.T @ x / len(p))
    d = np.diag([1.0, 1.0, np.sign(np.linalg.det(u @ vt))])
    r = u @ d @ vt
    scale = float(np.trace(np.diag(s) @ d) / (x ** 2).sum(1).mean())
    return scale, r, mq - scale * r @ mp


def nearest(tree: BVHTree, points: np.ndarray) -> tuple[np.ndarray, np.ndarray]:
    hits = np.empty_like(points)
    dist = np.empty(len(points))
    for i, p in enumerate(points):
        loc, _normal, _index, d = tree.find_nearest(Vector(p))
        if loc is None:
            hits[i] = p
            dist[i] = np.inf
        else:
            hits[i] = loc
            dist[i] = d
    return hits, dist


def chin_point(points: np.ndarray, names: dict) -> np.ndarray:
    """The most forward skin point on the centre line, 1.5 to 5 cm below the lower lip bones."""
    lips = [names[b].matrix_world.translation.z for b in ("f_llm_g", "f_rlm_g") if b in names]
    if not lips:
        raise RuntimeError("the original head has no lower lip bones")
    lip = float(np.mean(lips))
    line = points[(np.abs(points[:, 0]) < 0.003) & (points[:, 2] < lip - 0.015) & (points[:, 2] > lip - 0.05)]
    return line[np.argmax(line[:, 1])]


def joint_report(all_points: np.ndarray, sculpt: bpy.types.Object, joints: dict = JOINTS,
                 ring_depth: float = RING, pass_level: float = PASS) -> dict:
    depsgraph = bpy.context.evaluated_depsgraph_get()
    tree = BVHTree.FromObject(sculpt, depsgraph)
    inverse = sculpt.matrix_world.inverted()
    scale = sculpt.matrix_world.to_scale().x
    names = {o.name.lower(): o for o in bpy.data.objects}
    report = {}
    for joint, bones in joints.items():
        values = []
        if bones == "chin":
            centres = [chin_point(all_points, names)]
        else:
            centres = [np.array(names[b.lower()].matrix_world.translation) for b in bones if b.lower() in names]
        for centre in centres:
            gap = np.linalg.norm(all_points - centre, axis=1)
            inner = float(gap.min())
            ring = all_points[(gap >= inner) & (gap <= inner + ring_depth)]
            for p in ring:
                local = inverse @ Vector(p)
                loc, normal, _i, d = tree.find_nearest(local)
                if loc is None:
                    continue
                sign = 1.0 if (local - loc).dot(normal) >= 0 else -1.0
                values.append(sign * d * scale)
        if values:
            a = np.array(values)
            report[joint] = {
                "points": int(len(a)),
                "median_cm": round(float(np.median(np.abs(a))) * 100, 2),
                "p90_cm": round(float(np.percentile(np.abs(a), 90)) * 100, 2),
                "median_signed_cm": round(float(np.median(a)) * 100, 2),
                "passes": bool(np.median(np.abs(a)) < pass_level),
            }
    return report


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--model", required=True)
    parser.add_argument("--original", required=True)
    parser.add_argument("--guides", required=True)
    parser.add_argument("--out", required=True)
    parser.add_argument("--name", required=True)
    parser.add_argument("--samples", type=int, default=40000)
    parser.add_argument("--rounds", type=int, default=60)
    parser.add_argument("--part", default="body", choices=["body", "head"])
    parser.add_argument("--body", help="the body model, whose headhook carries the head (--part head)")
    args = parser.parse_args(kb_common.script_args())
    out = Path(args.out).resolve()
    out.mkdir(parents=True, exist_ok=True)
    kb_common.empty_scene()

    original_objects = pose_guides.import_model(Path(args.original).resolve())
    drawn = [o for o in original_objects if pose_guides.drawn(o)]
    head = args.part == "head"
    head_root_world = None
    if head:
        if not args.body:
            raise RuntimeError("--part head needs --body")
        body_objects = pose_guides.import_model(Path(args.body).resolve())
        hooks = [o for o in body_objects if o.name.lower().split(".")[0] == "headhook"]
        if not hooks:
            raise RuntimeError("the body has no headhook")
        head_root = pose_guides.root_of(original_objects)
        head_root.parent = hooks[0]
        head_root.matrix_parent_inverse = Matrix.Identity(4)
        head_root.matrix_basis = Matrix.Identity(4)
        bpy.context.view_layer.update()
        head_root_world = [list(row) for row in head_root.matrix_world]
        drawn = [o for o in drawn if o.name.lower() == "head"]
        if not drawn:
            raise RuntimeError("the original model has no skin mesh named head")
    bpy.context.view_layer.update()
    orig_tree, orig_points = original_tree(drawn, 400000)

    sculpt_objects = sculpt_views.import_sculpt(Path(args.model).resolve())
    if len(sculpt_objects) != 1:
        raise RuntimeError(f"expected one sculpt mesh, found {len(sculpt_objects)}")
    sculpt = sculpt_objects[0]
    guide = json.loads((Path(args.guides).resolve() / f"{args.part}-000.json").read_text())
    rough = sculpt_views.fit(sculpt_objects, guide, True)
    holder = sculpt.parent

    rng = np.random.default_rng(1)
    verts = world_vertices(sculpt)
    if head:
        labels = head_labels.vertex_labels(sculpt)
        body = np.nonzero((labels == head_labels.SKIN) | (labels == head_labels.LIPS))[0]
        print(f"[align] {len(body)} of {len(verts)} vertices are skin or lips", flush=True)
    else:
        body = np.nonzero(verts[:, 2] < NECK_CUT)[0]
    drop = HEAD_DROP if head else DROP
    pick = rng.choice(body, size=min(args.samples, len(body)), replace=False)
    points = verts[pick]

    total = np.eye(4)
    history = []
    for round_ in range(args.rounds):
        hits, dist = nearest(orig_tree, points)
        keep = (dist < np.percentile(dist, 85)) & (dist < drop)
        scale, r, t = similarity(points[keep], hits[keep])
        step = np.eye(4)
        step[:3, :3] = scale * r
        step[:3, 3] = t
        points = points @ step[:3, :3].T + step[:3, 3]
        total = step @ total
        moved = float(np.abs(scale - 1) + np.abs(r - np.eye(3)).max() + np.linalg.norm(t))
        history.append({"round": round_, "median_cm": round(float(np.median(dist)) * 100, 3), "kept": int(keep.sum())})
        print(f"[align] round {round_}: median distance {np.median(dist) * 100:.3f} cm, change {moved:.2e}", flush=True)
        if moved < 1e-6:
            break
    _hits, final_dist = nearest(orig_tree, points)

    holder.matrix_world = Matrix(total.tolist()) @ holder.matrix_world
    bpy.context.view_layer.update()
    if head:
        joints = joint_report(orig_points, sculpt, HEAD_JOINTS, HEAD_RING, HEAD_PASS)
    else:
        joints = joint_report(orig_points, sculpt)
    for joint, row in joints.items():
        print(f"[align] {joint}: median {row['median_cm']} cm, 90% {row['p90_cm']} cm, signed {row['median_signed_cm']} cm", flush=True)

    total_scale = float(np.cbrt(np.linalg.det(total[:3, :3])))
    record = {
        "model": str(Path(args.model).resolve()),
        "part": args.part,
        "head_root_matrix_world": head_root_world,
        "original": str(Path(args.original).resolve()),
        "rough_fit": rough,
        "refine_matrix": total.tolist(),
        "refine_scale": total_scale,
        "rounds": history,
        "final_median_cm": round(float(np.median(final_dist)) * 100, 3),
        "final_p90_cm": round(float(np.percentile(final_dist, 90)) * 100, 3),
        "joints": joints,
        "all_joints_pass": all(row["passes"] for row in joints.values()),
    }
    (out / f"{args.name}-align.json").write_text(json.dumps(record, indent=2), encoding="utf-8")

    # Keep only the fitted sculpt, with its transform applied, in the .blend file.
    world = sculpt.matrix_world.copy()
    sculpt.parent = None
    sculpt.matrix_world = world
    for obj in list(bpy.data.objects):
        if obj is not sculpt:
            bpy.data.objects.remove(obj, do_unlink=True)
    sculpt.data.transform(sculpt.matrix_world)
    sculpt.matrix_world = Matrix.Identity(4)
    sculpt.name = f"{args.name}-aligned"
    for image in bpy.data.images:
        if image.source == "FILE" and not image.packed_file and image.filepath:
            image.pack()
    bpy.ops.wm.save_as_mainfile(filepath=str(out / f"{args.name}-aligned.blend"), compress=True)
    print(f"[align] saved {args.name}-aligned.blend, all joints pass: {record['all_joints_pass']}")


if __name__ == "__main__":
    main()
