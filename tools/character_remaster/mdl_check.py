"""Compare a new model with the original, and check the mesh rules.

There are two modes.

`roundtrip` (step 0.3) compares a model that was imported and exported with no
change. It checks:
- the node names, the hierarchy and the node order;
- each node's rest position (to 0.01 mm) and rotation (to 0.01 degrees);
- each skin's bones and bind pose;
- each vertex's position (to 0.1 mm), normal, texture coordinates and bone
  links (each weight to 1/255);
- the faces;
- the period, tightness, displacement and vertex constraints of each dangly mesh;
- the hooks, the supermodel name and the animations.

`replacement` (steps A1 and A2) checks a remade model against the original. It
checks:
- each mesh node has at most 65,535 vertices;
- each skin uses at most 16 bones;
- each vertex has at most 4 bone links;
- the original drawn mesh names stay;
- every drawn mesh names the given texture, or one of the given textures;
- no bone moves, no bind pose changes, and every hook stays.

Both modes fail any skin with more than 16 bones, because KotorBlender's
exporter silently drops the rest.

Usage:
    python mdl_check.py roundtrip ORIGINAL.mdl NEW.mdl [--json report.json]
    python mdl_check.py replacement ORIGINAL.mdl NEW.mdl --texture p_bastilabb01 [--json report.json]

The exit code is 0 when nothing fails, 1 when something fails.
"""

from __future__ import annotations

import argparse
import json
import math
import sys
from dataclasses import dataclass, field
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import mdl  # noqa: E402

NODE_POSITION_M = 0.00001  # 0.01 mm
NODE_ROTATION_DEG = 0.01
VERTEX_POSITION_M = 0.0001  # 0.1 mm
NORMAL_DEG = 0.5
UV_TOLERANCE = 0.0005
WEIGHT_TOLERANCE = 1.0 / 255.0
BIND_POSITION_M = 0.00001
BIND_ROTATION_DEG = 0.01
MAX_VERTS = 65535
MAX_SKIN_BONES = 16
MAX_LINKS = 4


@dataclass
class Report:
    original: str
    new: str
    mode: str
    failures: list[str] = field(default_factory=list)
    notes: list[str] = field(default_factory=list)
    stats: dict = field(default_factory=dict)

    def fail(self, text: str) -> None:
        self.failures.append(text)

    def note(self, text: str) -> None:
        self.notes.append(text)

    @property
    def passed(self) -> bool:
        return not self.failures


def dist(a, b) -> float:
    return math.sqrt(sum((x - y) ** 2 for x, y in zip(a, b)))


def angle_between(a, b) -> float:
    na = math.sqrt(sum(x * x for x in a))
    nb = math.sqrt(sum(x * x for x in b))
    if na < 1e-9 or nb < 1e-9:
        return 0.0 if na < 1e-9 and nb < 1e-9 else 180.0
    cos = sum(x * y for x, y in zip(a, b)) / (na * nb)
    return math.degrees(math.acos(max(-1.0, min(1.0, cos))))


def bind_pose(skin: mdl.Skin, model: mdl.Model) -> dict[str, tuple]:
    """Each node's bind entry (qbone, tbone) in a skin, by node name."""
    out = {}
    for place, node in enumerate(model.nodes):
        if place < len(skin.qbones) and place < len(skin.tbones):
            out[node.name.lower()] = (skin.qbones[place], skin.tbones[place])
    return out


def skin_bone_names(node: mdl.Node) -> list[str]:
    return [b.lower() for b in node.skin.bones]


def used_bones(node: mdl.Node) -> set[str]:
    used = set()
    for v in range(len(node.skin.indices)):
        for name, weight in node.skin.links(v):
            if weight > 0:
                used.add(name.lower())
    return used


def vertex_links(node: mdl.Node, v: int) -> dict[str, float]:
    links: dict[str, float] = {}
    for name, weight in node.skin.links(v):
        links[name.lower()] = links.get(name.lower(), 0.0) + weight
    return links


def check_skin_limits(report: Report, model: mdl.Model, label: str) -> None:
    for node in model.nodes:
        if not node.skin:
            continue
        used = used_bones(node)
        if len(used) > MAX_SKIN_BONES:
            report.fail(f"{label} skin {node.name} uses {len(used)} bones; the limit is {MAX_SKIN_BONES}")
        for v in range(len(node.skin.indices)):
            links = [i for i, w in zip(node.skin.indices[v], node.skin.weights[v]) if i >= 0 and w > 0]
            if len(links) > MAX_LINKS:
                report.fail(f"{label} skin {node.name} vertex {v} has {len(links)} bone links")
                break


def compare_structure(report: Report, a: mdl.Model, b: mdl.Model) -> None:
    order_a = [n.name.lower() for n in a.nodes]
    order_b = [n.name.lower() for n in b.nodes]
    if order_a != order_b:
        missing = sorted(set(order_a) - set(order_b))
        added = sorted(set(order_b) - set(order_a))
        if missing:
            report.fail(f"nodes missing from the new model: {', '.join(missing)}")
        if added:
            report.note(f"nodes added in the new model: {', '.join(added)}")
        if not missing and not added:
            first = next(i for i, (x, y) in enumerate(zip(order_a, order_b)) if x != y)
            report.fail(f"node order differs from place {first}: {order_a[first]} became {order_b[first]}")
    by_b = b.by_name()
    for node in a.nodes:
        other = by_b.get(node.name.lower())
        if other is None:
            continue
        pa = (node.parent or "").lower()
        pb = (other.parent or "").lower()
        if pa != pb:
            report.fail(f"node {node.name}: parent {node.parent} became {other.parent}")
        if [c.lower() for c in node.children] != [c.lower() for c in other.children]:
            if sorted(c.lower() for c in node.children) == sorted(c.lower() for c in other.children):
                report.fail(f"node {node.name}: children are in a different order")
            else:
                report.fail(f"node {node.name}: children {node.children} became {other.children}")
        if node.kind != other.kind:
            report.fail(f"node {node.name}: kind {node.kind} became {other.kind}")


def compare_transforms(report: Report, a: mdl.Model, b: mdl.Model, names: set[str] | None, what: str) -> None:
    by_b = b.by_name()
    worst_p = worst_r = 0.0
    worst_p_name = worst_r_name = ""
    for node in a.nodes:
        key = node.name.lower()
        if names is not None and key not in names:
            continue
        other = by_b.get(key)
        if other is None:
            continue
        dp = dist(node.rest_position, other.rest_position)
        dr = mdl.quat_angle_deg(node.rest_orientation, other.rest_orientation)
        if dp > worst_p:
            worst_p, worst_p_name = dp, node.name
        if dr > worst_r:
            worst_r, worst_r_name = dr, node.name
        if dp > NODE_POSITION_M:
            report.fail(f"{what} {node.name} moved {dp * 1000:.4f} mm")
        if dr > NODE_ROTATION_DEG:
            report.fail(f"{what} {node.name} turned {dr:.4f} degrees")
    report.stats[f"{what}_worst_position_mm"] = [round(worst_p * 1000, 6), worst_p_name]
    report.stats[f"{what}_worst_rotation_deg"] = [round(worst_r, 6), worst_r_name]


def kjk_normals(mesh: mdl.Mesh) -> list:
    """The vertex normals as kjk uses them after loading.

    kjk replaces a zero or broken normal with the area-weighted average of the
    normals of the faces around the vertex, or +Z when all of them have no
    area (`repair_zero_normals` in crates/asset_odyssey/src/model.rs).
    """
    def bad(n):
        length = sum(c * c for c in n)
        return not math.isfinite(length) or length < 1e-6

    normals = [tuple(n) for n in mesh.normals]
    if not any(bad(n) for n in normals):
        return normals
    accum = [[0.0, 0.0, 0.0] for _ in normals]
    for face in mesh.faces:
        a, b, c = face.verts
        if not (bad(normals[a]) or bad(normals[b]) or bad(normals[c])):
            continue
        pa, pb, pc = mesh.positions[a], mesh.positions[b], mesh.positions[c]
        e1 = [pb[i] - pa[i] for i in range(3)]
        e2 = [pc[i] - pa[i] for i in range(3)]
        cross = [e1[1] * e2[2] - e1[2] * e2[1], e1[2] * e2[0] - e1[0] * e2[2], e1[0] * e2[1] - e1[1] * e2[0]]
        for v in (a, b, c):
            if bad(normals[v]):
                for i in range(3):
                    accum[v][i] += cross[i]
    fixed = []
    for n, add in zip(normals, accum):
        if not bad(n):
            fixed.append(n)
            continue
        length = math.sqrt(sum(c * c for c in add))
        fixed.append(tuple(c / length for c in add) if length > 1e-12 else (0.0, 0.0, 1.0))
    return fixed


def corners(node: mdl.Node, face: mdl.Face) -> list[dict]:
    """The three corners of a face, each with every attribute the check compares."""
    mesh = node.mesh
    repaired = node.extra.get("kjk_normals")
    if repaired is None and mesh.normals:
        repaired = node.extra["kjk_normals"] = kjk_normals(mesh)
    out = []
    for v in face.verts:
        corner = {"v": v, "p": mesh.positions[v] if v < len(mesh.positions) else (0.0, 0.0, 0.0)}
        corner["n"] = mesh.normals[v] if mesh.normals else None
        corner["kjk_n"] = repaired[v] if repaired else None
        corner["uv1"] = mesh.uv[1][v] if 1 in mesh.uv else None
        corner["uv2"] = mesh.uv[2][v] if 2 in mesh.uv else None
        corner["links"] = vertex_links(node, v) if node.skin else None
        if node.dangly and v < len(node.dangly.constraints):
            corner["constraint"] = node.dangly.constraints[v]
        out.append(corner)
    return out


def face_key(points, step: float) -> tuple:
    return tuple(sorted(tuple(round(c / step) for c in p) for p in points))


def _pair_cost(na: mdl.Node, nb: mdl.Node, fa: mdl.Face, fb: mdl.Face) -> float:
    """How badly two faces at the same place agree: winding first, then texture coordinates and normals."""
    ca, cb = corners(na, fa), corners(nb, fb)
    order = [min(range(3), key=lambda k: dist(x["p"], cb[k]["p"])) for x in ca]
    cost = 0.0 if order in ([0, 1, 2], [1, 2, 0], [2, 0, 1]) else 100.0
    for x, k in zip(ca, order):
        y = cb[k]
        if x["uv1"] is not None and y["uv1"] is not None:
            cost += dist(x["uv1"], y["uv1"])
        if x["n"] is not None and y["n"] is not None:
            cost += angle_between(x["n"], y["n"]) / 180.0
    return cost


def match_faces(na: mdl.Node, nb: mdl.Node) -> list[tuple[int, int]]:
    """Pairs of (original face, new face) whose corners lie at the same places.

    A two-sided mesh has a front face and a back face at the same corners. Of
    the faces at one place, each original face takes the one with the same
    winding and the closest texture coordinates and normals.
    """
    ma, mb = na.mesh, nb.mesh
    step = VERTEX_POSITION_M
    table: dict[tuple, list[int]] = {}
    for j, face in enumerate(mb.faces):
        table.setdefault(face_key([mb.positions[v] for v in face.verts], step), []).append(j)
    groups: dict[tuple, list[int]] = {}
    left = []
    for i, face in enumerate(ma.faces):
        key = face_key([ma.positions[v] for v in face.verts], step)
        if key in table:
            groups.setdefault(key, []).append(i)
        else:
            left.append(i)
    pairs = []
    for key, originals in groups.items():
        candidates = list(table[key])
        scored = sorted(
            (_pair_cost(na, nb, ma.faces[i], mb.faces[j]), i, j) for i in originals for j in candidates
        )
        taken_i, taken_j = set(), set()
        for _cost, i, j in scored:
            if i in taken_i or j in taken_j:
                continue
            pairs.append((i, j))
            taken_i.add(i)
            taken_j.add(j)
        for i in originals:
            if i not in taken_i:
                left.append(i)
        table[key] = [j for j in candidates if j not in taken_j]
    if left:
        # Rounding can put a corner in the next cell: match the rest by nearest centroid.
        rest = [j for bucket in table.values() for j in bucket]

        def centroid(mesh, face):
            pts = [mesh.positions[v] for v in face.verts]
            return tuple(sum(c) / 3 for c in zip(*pts))

        for i in left:
            ca = centroid(ma, ma.faces[i])
            best, best_d = None, float("inf")
            for j in rest:
                d = dist(ca, centroid(mb, mb.faces[j]))
                if d < best_d:
                    best, best_d = j, d
            if best is not None and best_d <= VERTEX_POSITION_M * 2:
                pairs.append((i, best))
                rest.remove(best)
            else:
                pairs.append((i, -1))
    return sorted(pairs)


def compare_mesh(report: Report, a: mdl.Model, b: mdl.Model, na: mdl.Node, nb: mdl.Node) -> None:
    ma, mb = na.mesh, nb.mesh
    label = f"mesh {na.name}"
    for attr in ("texture1", "texture2"):
        va, vb = getattr(ma, attr).lower(), getattr(mb, attr).lower()
        if va != vb and not ({va, vb} <= {"", "null"}):
            report.fail(f"{label}: {attr} {getattr(ma, attr)!r} became {getattr(mb, attr)!r}")
    for attr in ("render", "shadow", "beaming", "transparency_hint", "lightmapped", "rotate_texture", "background", "animate_uv"):
        if getattr(ma, attr) != getattr(mb, attr):
            report.fail(f"{label}: {attr} {getattr(ma, attr)} became {getattr(mb, attr)}")
    for attr in ("diffuse", "ambient"):
        if dist(getattr(ma, attr), getattr(mb, attr)) > 1e-4:
            report.note(f"{label}: {attr} {tuple(round(x, 4) for x in getattr(ma, attr))} became {tuple(round(x, 4) for x in getattr(mb, attr))}")
    if ma.mdx_bitmap != mb.mdx_bitmap:
        report.note(f"{label}: the vertex data flags 0x{ma.mdx_bitmap:04x} became 0x{mb.mdx_bitmap:04x}")
    if len(ma.positions) != len(mb.positions):
        report.note(f"{label}: {len(ma.positions)} vertices became {len(mb.positions)}")
    if len(ma.faces) != len(mb.faces):
        report.fail(f"{label}: {len(ma.faces)} faces became {len(mb.faces)}")
    pairs = match_faces(na, nb)
    lost = sum(1 for _, j in pairs if j < 0)
    if lost:
        report.fail(f"{label}: {lost} of {len(pairs)} faces have no face at the same place in the new mesh")
    worst = {"position_mm": 0.0, "normal_deg": 0.0, "repaired_normal_deg": 0.0, "uv1": 0.0, "uv2": 0.0, "weight": 0.0, "constraint": 0.0}
    worst_normal_at = None
    flipped = 0
    zero_normals = 0
    for i, j in pairs:
        if j < 0:
            continue
        ca, cb = corners(na, ma.faces[i]), corners(nb, mb.faces[j])
        # Pair each corner with the nearest corner of the matched face.
        order = []
        for x in ca:
            k = min(range(3), key=lambda k: dist(x["p"], cb[k]["p"]))
            order.append(k)
        if sorted(order) != [0, 1, 2]:
            order = [0, 1, 2]
        elif order not in ([0, 1, 2], [1, 2, 0], [2, 0, 1]):
            flipped += 1
        for x, k in zip(ca, order):
            y = cb[k]
            worst["position_mm"] = max(worst["position_mm"], dist(x["p"], y["p"]) * 1000)
            if x["n"] is not None and y["n"] is not None:
                if sum(c * c for c in y["n"]) < 1e-12 and sum(c * c for c in x["n"]) > 1e-12:
                    zero_normals += 1
                    worst["repaired_normal_deg"] = max(worst["repaired_normal_deg"], angle_between(x["kjk_n"], y["kjk_n"]))
                else:
                    turned = angle_between(x["n"], y["n"])
                    if turned > worst["normal_deg"]:
                        worst["normal_deg"], worst_normal_at = turned, (i, x["v"], tuple(round(c, 3) for c in x["n"]), tuple(round(c, 3) for c in y["n"]))
            for n in ("uv1", "uv2"):
                if x[n] is not None and y[n] is not None:
                    worst[n] = max(worst[n], dist(x[n], y[n]))
                elif x[n] is not None:
                    worst[n] = float("inf")
            if x["links"] is not None and y["links"] is not None:
                for bone in set(x["links"]) | set(y["links"]):
                    worst["weight"] = max(worst["weight"], abs(x["links"].get(bone, 0.0) - y["links"].get(bone, 0.0)))
            if "constraint" in x and "constraint" in y:
                worst["constraint"] = max(worst["constraint"], abs(x["constraint"] - y["constraint"]))
    report.stats[label] = {k: (round(v, 6) if v != float("inf") else "missing") for k, v in worst.items()}
    if worst_normal_at:
        report.stats[label]["worst_normal"] = {"face": worst_normal_at[0], "vertex": worst_normal_at[1], "was": worst_normal_at[2], "now": worst_normal_at[3]}
    if worst["position_mm"] > VERTEX_POSITION_M * 1000:
        report.fail(f"{label}: a corner moved {worst['position_mm']:.4f} mm")
    if zero_normals:
        report.fail(
            f"{label}: {zero_normals} corners lost their normal (exported as zero). "
            f"kjk repairs them when it loads the model, to within {worst['repaired_normal_deg']:.2f} degrees of the original"
        )
    if worst["normal_deg"] > NORMAL_DEG:
        report.fail(f"{label}: a corner's normal turned {worst['normal_deg']:.3f} degrees")
    for n in ("uv1", "uv2"):
        if worst[n] > UV_TOLERANCE:
            report.fail(f"{label}: texture coordinates {n[-1]} differ by up to {worst[n]}")
    if worst["weight"] > WEIGHT_TOLERANCE + 1e-6:
        report.fail(f"{label}: a bone link's weight differs by {worst['weight']:.5f}, more than 1/255")
    if worst["constraint"] > 0.5:
        report.fail(f"{label}: a dangly constraint differs by {worst['constraint']:.3f} (stored from 0 to 255)")
    if flipped:
        report.fail(f"{label}: {flipped} faces have the opposite winding")
    mats_a = sorted(f.material for f in ma.faces)
    mats_b = sorted(f.material for f in mb.faces)
    if mats_a != mats_b:
        report.note(f"{label}: face material numbers differ")
    if na.skin and nb.skin:
        compare_skin(report, a, b, na, nb)
    if na.dangly and nb.dangly:
        compare_dangly(report, na, nb)


def compare_skin(report: Report, a: mdl.Model, b: mdl.Model, na: mdl.Node, nb: mdl.Node) -> None:
    label = f"skin {na.name}"
    bones_a, bones_b = used_bones(na), used_bones(nb)
    if bones_a != bones_b:
        report.fail(f"{label}: bones {sorted(bones_a)} became {sorted(bones_b)}")
    slots_a, slots_b = skin_bone_names(na), skin_bone_names(nb)
    if slots_a != slots_b:
        report.note(f"{label}: the bone slots are numbered differently ({len(slots_a)} slots became {len(slots_b)})")
    pose_a, pose_b = bind_pose(na.skin, a), bind_pose(nb.skin, b)
    worst_p = worst_r = 0.0
    worst_p_bone = worst_r_bone = ""
    for bone in bones_a & bones_b:
        if bone not in pose_a or bone not in pose_b:
            report.fail(f"{label}: no bind pose for bone {bone}")
            continue
        (qa, ta), (qb, tb) = pose_a[bone], pose_b[bone]
        dp = dist(ta, tb)
        dr = mdl.quat_angle_deg(qa, qb)
        if dp > worst_p:
            worst_p, worst_p_bone = dp, bone
        if dr > worst_r:
            worst_r, worst_r_bone = dr, bone
    report.stats[f"{label} bind pose"] = {
        "worst_position_mm": [round(worst_p * 1000, 6), worst_p_bone],
        "worst_rotation_deg": [round(worst_r, 6), worst_r_bone],
    }
    if worst_p > BIND_POSITION_M:
        report.fail(f"{label}: the bind pose of {worst_p_bone} moved {worst_p * 1000:.4f} mm")
    if worst_r > BIND_ROTATION_DEG:
        report.fail(f"{label}: the bind pose of {worst_r_bone} turned {worst_r:.4f} degrees")


def compare_dangly(report: Report, na: mdl.Node, nb: mdl.Node) -> None:
    label = f"dangly {na.name}"
    da, db = na.dangly, nb.dangly
    for attr in ("period", "tightness", "displacement"):
        if abs(getattr(da, attr) - getattr(db, attr)) > 1e-5:
            report.fail(f"{label}: {attr} {getattr(da, attr)} became {getattr(db, attr)}")
    if len(da.constraints) != len(na.mesh.positions) or len(db.constraints) != len(nb.mesh.positions):
        report.note(f"{label}: {len(da.constraints)} constraints for {len(na.mesh.positions)} vertices became {len(db.constraints)} for {len(nb.mesh.positions)}")


def compare_animations(report: Report, a: mdl.Model, b: mdl.Model) -> None:
    names_a = [x.name.lower() for x in a.animations]
    names_b = [x.name.lower() for x in b.animations]
    if names_a != names_b:
        report.fail(f"animations {names_a} became {names_b}")
        return
    for xa, xb in zip(a.animations, b.animations):
        label = f"animation {xa.name}"
        if abs(xa.length - xb.length) > 1e-4:
            report.fail(f"{label}: length {xa.length} became {xb.length}")
        if abs(xa.transition - xb.transition) > 1e-4:
            report.fail(f"{label}: transition {xa.transition} became {xb.transition}")
        if xa.root.lower() != xb.root.lower():
            report.fail(f"{label}: root {xa.root} became {xb.root}")
        if [(round(t, 4), n.lower()) for t, n in xa.events] != [(round(t, 4), n.lower()) for t, n in xb.events]:
            report.fail(f"{label}: events {xa.events} became {xb.events}")
        nodes_b = {n.name.lower(): n for n in xb.nodes}
        worst_p = worst_r = 0.0
        for node in xa.nodes:
            other = nodes_b.get(node.name.lower())
            if other is None:
                if node.controllers:
                    report.fail(f"{label}: node {node.name} lost its keys")
                continue
            for ctype in set(node.controllers) | set(other.controllers):
                ra, rb = node.controllers.get(ctype, []), other.controllers.get(ctype, [])
                if len(ra) != len(rb):
                    report.fail(f"{label}: node {node.name} controller {ctype} has {len(ra)} keys, then {len(rb)}")
                    continue
                for row_a, row_b in zip(ra, rb):
                    if abs(row_a[0] - row_b[0]) > 1e-4:
                        report.fail(f"{label}: node {node.name} controller {ctype} key time {row_a[0]} became {row_b[0]}")
                        break
                    if ctype == mdl.CTRL_ORIENTATION:
                        qa = (row_a[4], row_a[1], row_a[2], row_a[3])
                        qb = (row_b[4], row_b[1], row_b[2], row_b[3])
                        worst_r = max(worst_r, mdl.quat_angle_deg(qa, qb))
                    elif ctype == mdl.CTRL_POSITION:
                        worst_p = max(worst_p, dist(row_a[1:4], row_b[1:4]))
        report.stats[label] = {"worst_key_position_mm": round(worst_p * 1000, 5), "worst_key_rotation_deg": round(worst_r, 5)}
        if worst_p > NODE_POSITION_M:
            report.fail(f"{label}: a position key moved {worst_p * 1000:.4f} mm")
        if worst_r > NODE_ROTATION_DEG:
            report.fail(f"{label}: an orientation key turned {worst_r:.4f} degrees")


def roundtrip(a: mdl.Model, b: mdl.Model, report: Report) -> None:
    if a.supermodel.lower() != b.supermodel.lower():
        report.fail(f"supermodel {a.supermodel} became {b.supermodel}")
    if a.classification != b.classification:
        report.fail(f"classification {a.classification} became {b.classification}")
    if (a.anim_root or "").lower() != (b.anim_root or "").lower():
        report.fail(f"animation root {a.anim_root} became {b.anim_root}")
    if abs(a.animation_scale - b.animation_scale) > 1e-6:
        report.fail(f"animation scale {a.animation_scale} became {b.animation_scale}")
    compare_structure(report, a, b)
    compare_transforms(report, a, b, None, "node")
    by_b = b.by_name()
    hooks_a = {n.name.lower() for n in a.nodes if n.kind == "dummy"}
    hooks_b = {n.name.lower() for n in b.nodes if n.kind == "dummy"}
    if hooks_a != hooks_b:
        report.fail(f"dummy nodes (hooks) {sorted(hooks_a - hooks_b)} were lost, {sorted(hooks_b - hooks_a)} were added")
    for na in a.nodes:
        nb = by_b.get(na.name.lower())
        if nb is None or not na.mesh or not nb.mesh:
            continue
        compare_mesh(report, a, b, na, nb)
        if na.controllers.keys() != nb.controllers.keys():
            report.note(f"node {na.name}: controller types {sorted(na.controllers)} became {sorted(nb.controllers)}")
    compare_animations(report, a, b)
    check_skin_limits(report, a, "original")
    check_skin_limits(report, b, "new")


def replacement(a: mdl.Model, b: mdl.Model, report: Report, texture: str) -> None:
    if a.supermodel.lower() != b.supermodel.lower():
        report.fail(f"supermodel {a.supermodel} became {b.supermodel}")
    by_b = b.by_name()
    # Bones and hooks: every node that is not a drawn mesh stays where it is.
    fixed = {n.name.lower() for n in a.nodes if not (n.mesh and n.mesh.drawn)}
    missing = sorted(name for name in fixed if name not in by_b)
    if missing:
        report.fail(f"bones or hooks missing: {', '.join(missing)}")
    compare_transforms(report, a, b, fixed, "bone")
    world_a, world_b = a.world_rest(), b.world_rest()
    worst = 0.0
    for name in fixed:
        if name in world_a and name in world_b:
            worst = max(worst, dist(world_a[name][0], world_b[name][0]))
    report.stats["bone_worst_world_position_mm"] = round(worst * 1000, 6)
    for na in a.nodes:
        if na.mesh and not na.mesh.drawn and na.name.lower() in by_b:
            nb = by_b[na.name.lower()]
            if nb.mesh is None or len(nb.mesh.faces) != len(na.mesh.faces):
                report.fail(f"bone shape {na.name} changed")
    drawn_a = [n.name.lower() for n in a.nodes if n.mesh and n.mesh.drawn]
    for name in drawn_a:
        if name not in by_b:
            report.fail(f"the original drawn mesh {name} is gone")
    # Bind poses of the bones each new skin uses must equal the original's world rest.
    for nb in b.nodes:
        if not nb.mesh:
            continue
        if nb.mesh.num_verts > MAX_VERTS:
            report.fail(f"mesh {nb.name} has {nb.mesh.num_verts} vertices; the limit is {MAX_VERTS}")
        allowed = {t.strip().lower() for t in texture.split(",") if t.strip()}
        if nb.mesh.drawn and nb.mesh.texture1.lower() not in allowed:
            report.fail(f"mesh {nb.name} names the texture {nb.mesh.texture1}, not {texture}")
    for na in a.nodes:
        nb = by_b.get(na.name.lower())
        if na.skin and nb is not None and nb.skin:
            pose_a, pose_b = bind_pose(na.skin, a), bind_pose(nb.skin, b)
            for bone in used_bones(na) & used_bones(nb):
                if bone in pose_a and bone in pose_b:
                    (qa, ta), (qb, tb) = pose_a[bone], pose_b[bone]
                    if dist(ta, tb) > BIND_POSITION_M or mdl.quat_angle_deg(qa, qb) > BIND_ROTATION_DEG:
                        report.fail(f"skin {na.name}: the bind pose of {bone} changed")
    check_skin_limits(report, b, "new")
    report.stats["triangles"] = {
        "original_drawn": sum(len(n.mesh.faces) for n in a.nodes if n.mesh and n.mesh.drawn),
        "new_drawn": sum(len(n.mesh.faces) for n in b.nodes if n.mesh and n.mesh.drawn),
    }


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("mode", choices=["roundtrip", "replacement"])
    parser.add_argument("original")
    parser.add_argument("new")
    parser.add_argument("--texture", help="replacement mode: the texture every drawn mesh must name, or several "
                        "separated by commas, such as p_bastilah04,p_bastilah_hr for a head with its hair")
    parser.add_argument("--json", help="write the report as JSON")
    args = parser.parse_args()
    a, b = mdl.load(args.original), mdl.load(args.new)
    report = Report(args.original, args.new, args.mode)
    if args.mode == "roundtrip":
        roundtrip(a, b, report)
    else:
        if not args.texture:
            parser.error("replacement mode needs --texture")
        replacement(a, b, report, args.texture)
    verdict = "PASS" if report.passed else "FAIL"
    print(f"{verdict}  {Path(args.new).name} against {Path(args.original).name} ({args.mode})")
    for text in report.failures:
        print(f"  fail: {text}")
    for text in report.notes:
        print(f"  note: {text}")
    if args.json:
        Path(args.json).write_text(
            json.dumps(
                {
                    "verdict": verdict,
                    "original": report.original,
                    "new": report.new,
                    "mode": report.mode,
                    "failures": report.failures,
                    "notes": report.notes,
                    "stats": report.stats,
                },
                indent=2,
            ),
            encoding="utf-8",
        )
    return 0 if report.passed else 1


if __name__ == "__main__":
    sys.exit(main())
