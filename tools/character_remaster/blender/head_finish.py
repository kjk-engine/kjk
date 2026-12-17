"""H5 finishing pass on the unhung H4 head. All distances here are in mm."""
import json
from pathlib import Path
import bmesh
import bpy
import numpy as np
from mathutils import Vector
from mathutils.bvhtree import BVHTree

import head_bake as bake
import head_game_mesh as game
import head_hair as hair


def ramp(t):
    t = np.clip(t, 0, 1)
    return t*t*(3-2*t)


def project_skin(head, edge, out):
    """Keep triangle corners, not a second copy of the full 4K surface."""
    loops, faces = bake.triangles(head)
    kinds = bake.face_kinds(head)[faces]
    keep = np.isin(kinds, bake.SKIN_KINDS)
    np.savez(out / "surface.npz", edge=edge, kind=kinds[keep],
             uv=bake.loop_uvs(head)[loops[keep]], xyz=bake.world_corners(head)[loops[keep]] * 1000)


def neck_join(head, cap, edge, cap_faces):
    """Continue the rear neck's curvature across the two touching meshes.

    Use the same analytic normals on both sides. Avoid sampling the very
    thin, partly downward facing row of triangles just under the boundary.
    The hair shell and the height of the opening stay fixed.
    """
    back = edge[(abs(edge[:, 0]) < 40) & (edge[:, 1] < -45)]
    back = back[np.argsort(back[:, 0])]
    for obj in (head, cap):
        mesh = obj.data
        xyz = game.world_points(obj)*1000
        x, y, z = xyz.T
        dz = z - np.interp(x, back[:, 0], back[:, 2])
        factor = ramp((32-abs(x))/12) * ramp((19-abs(dz))/10) * (y < -49)
        valid = np.ones(len(mesh.loops), bool)
        index = np.array([l.vertex_index for l in mesh.loops])
        if obj == cap:
            valid[:] = False
            for poly in list(mesh.polygons)[slice(*cap_faces)]:
                valid[list(poly.loop_indices)] = True
            factor[~np.isin(np.arange(len(x)), index[valid])] = 0
        normals = np.empty((len(index), 3), dtype=np.float32)
        mesh.corner_normals.foreach_get("vector", normals.ravel())
        matrix = np.array(obj.matrix_world)
        # Match the neck profile within the arch. Fade into the existing
        # side contours well before either ear or the hanging locks.
        xyz[:, 1] += factor * (-65.15 + .0090*x*x - .075*(z-70) - y)
        inv = np.linalg.inv(matrix)
        local = (xyz/1000) @ inv[:3, :3].T + inv[:3, 3]
        mesh.vertices.foreach_set("co", local.astype(np.float32).ravel())
        mesh.update()
        target = np.column_stack((.018*x, -np.ones(len(x)), np.full(len(x), -.075))) @ matrix[:3, :3]
        target /= np.linalg.norm(target, axis=1, keepdims=True)
        normals += (target[index]-normals)*(factor[index]*valid)[:, None]
        mesh.normals_split_custom_set(normals.tolist())
    # Keep the nape skin rigid to head_g near the cap join so neck pitch
    # cannot kink a 1-2 mm strip right below the boundary in animated poses.
    if "neck_g" in head.vertex_groups and "head_g" in head.vertex_groups:
        xyz = game.world_points(head) * 1000
        neck_vg = head.vertex_groups["neck_g"]
        head_vg = head.vertex_groups["head_g"]
        for v, (x, y, z) in zip(head.data.vertices, xyz):
            if abs(x) >= 36 or y >= -49:
                continue
            dz = z - np.interp(x, back[:, 0], back[:, 2])
            if dz < -15:
                continue
            w = {g.group: g.weight for g in v.groups if g.weight > 0}
            nw = w.get(neck_vg.index, 0.0)
            if nw <= 0.0:
                continue
            keep = ramp((-dz - 4.0) / 10.0) * ramp((abs(x) - 24.0) / 12.0)
            # Inside |x| < 24 and dz > -4, keep == 0 (100% head_g).
            keep = max(ramp((-dz - 4.0) / 10.0), ramp((abs(x) - 24.0) / 12.0))
            new_nw = nw * keep
            shift = nw - new_nw
            if shift > 1e-4:
                if new_nw > 1e-4:
                    neck_vg.add([v.index], new_nw, "REPLACE")
                else:
                    neck_vg.remove([v.index])
                head_vg.add([v.index], w.get(head_vg.index, 0.0) + shift, "REPLACE")


def speaking_skin(head):
    """Carry the corners partway into the cheeks while preserving lip contact."""
    xyz = game.world_points(head)*1000
    moved = 0
    for v, (x, y, z) in zip(head.data.vertices, xyz):
        if not (20 < abs(x) < 47 and 77 < z < 110 and y > 58):
            continue
        w = {head.vertex_groups[g.group].name: g.weight for g in v.groups if g.weight > 0}
        corner = "f_lmc_g" if x < 0 else "f_rmc_g"
        if "head_g" not in w or (corner not in w and len(w) >= 4):
            continue
        lift = .19 * np.exp(-((abs(x)-29)/8)**2 - ((z-90)/10)**2)
        lift *= ramp((abs(x)-20)/5) * ramp((z-77)/6)
        shift = min(lift, .55*w["head_g"])
        if shift > .002:
            head.vertex_groups["head_g"].add([v.index], w["head_g"]-shift, "REPLACE")
            head.vertex_groups[corner].add([v.index], w.get(corner, 0.)+shift, "REPLACE")
            moved += 1
    # Lower the exposed incisal edge, without moving the gum or changing
    # either rigid node's rest frame. The lower arch keeps its H3 clearance.
    teeth = bpy.data.objects["teethU"]
    inv = teeth.matrix_world.inverted().to_3x3()
    for v, (x, y, z) in zip(teeth.data.vertices, game.world_points(teeth)*1000):
        weight = ramp((85-z)/6) * ramp((y-68)/10)
        v.co += inv @ Vector((0, .00065*weight, -.0017*weight))
    print("Cheek vertices:", moved)


def roots(head, edge, swatch):
    """Paired tapered ribbons sweep back from the scalp, over painted roots."""
    skin = BVHTree.FromPolygons(game.world_points(head)*1000, [list(p.vertices) for p in head.data.polygons])
    bm = bmesh.new()
    bm.from_mesh(head.data)
    uv = bm.loops.layers.uv.active
    deform = bm.verts.layers.deform.active
    group = head.vertex_groups["head_g"].index
    inverse = head.matrix_world.inverted()
    rng = np.random.default_rng(719)
    guide = edge[(edge[:, 1] > 28) & (edge[:, 2] > 155)]
    angle = np.arctan2(guide[:, 0], guide[:, 2]-157)
    order = np.argsort(angle)
    guide, angle = guide[order], angle[order]
    radius = np.hypot(guide[:, 0], guide[:, 2]-157)
    count = 0

    def ribbon(rows, value):
        nonlocal count
        count += 1
        for back in (False, True):
            prev = []
            for j, (centre, width) in enumerate(rows):
                vs = []
                for point in (centre-width, centre+width):
                    v = bm.verts.new(inverse @ Vector(point/1000))
                    v[deform][group] = 1.0
                    vs.append(v)
                if prev:
                    face = bm.faces.new([*prev, *vs[::-1]][::(-1 if back else 1)])
                    for loop in face.loops:
                        u = (j if loop.vert in vs else j-1)/(len(rows)-1)
                        loop[uv].uv = swatch + np.array([value*(1-u)-15, 23 + 3*(loop.vert in [vs[0],prev[0]])])/4096
                prev = vs

    for a in np.linspace(-1.43, 1.50, 365):
        a += rng.normal(0, .003)
        start = rng.uniform(2.6, 6.7) + 1.4*np.sin(a*8)**2
        if a < -.79:
            start += 8.5*ramp((-a-.79)/.45)
        if a > 1.20:
            start += 3.8*ramp((a-1.20)/.25)
        length = start + rng.uniform(.1, 1.4)
        width = rng.uniform(.039, .107)
        sweep = rng.uniform(-.015, .048) - .075*np.sin(a*1.4)
        rows = []
        for t in (0., .24, .52, .78, 1.):
            phi = a + sweep*(1-t)**1.5
            r = np.interp(phi, angle, radius)-start+length*t
            x, z = r*np.sin(phi), 157+r*np.cos(phi)
            hit, normal, _, _ = skin.ray_cast((x, 120, z), (0,-1,0))
            if hit is None or hit.y < 21:
                break
            point = np.array(hit) + np.array(normal)*(.04+.29*np.sin(t*np.pi))
            across = np.array([np.cos(phi), 0, -np.sin(phi)])
            across -= np.array(normal)*np.dot(across, normal)
            rows.append((point, across*width*(.06 + .94*ramp(t*2.7))))
        if len(rows) >= 3:
            ribbon(rows, rng.uniform(20, 32))
    # A narrow fan leaves the right lock and lies over the open fork.
    for j in range(16):
        u = j/15
        rows = []
        for t in np.linspace(0, 1, 8):
            z = 154 + 34*t + 1.8*u
            x = 61.5 + 6.8*u - 8.8*t
            y = 40 + 14.5*t - 8*u + 1.2*np.sin(t*np.pi)
            width = (.06+.58*np.sin(t*np.pi)**.65)
            rows.append((np.array([x,y,z]), np.array([width, -width*.78, .12*width])))
        ribbon(rows, rng.uniform(3, 9))

    # Fill the left-temple opening between the front hanging lock and the
    # swept-back left temple hair with a dense, curved fan of tapered strands.
    for j in range(32):
        u = j / 31
        rows = []
        for t in np.linspace(0, 1, 8):
            z = 210.0 - 46.0 * t - 3.0 * u
            y = 60.0 - 22.0 * u - 10.0 * t
            hit, normal, _, _ = skin.ray_cast((-120.0, y, z), (1.0, 0.0, 0.0))
            if hit is None:
                continue
            loft = 0.8 + 2.8 * np.sin(t * np.pi) ** 0.7 + 0.7 * np.sin(u * np.pi)
            point = np.array(hit) + np.array(normal) * loft
            across = np.array([0.0, 1.0, 0.0])
            across -= np.array(normal) * np.dot(across, normal)
            nrm = np.linalg.norm(across)
            if nrm > 1e-4:
                across /= nrm
            width = 0.45 + 1.15 * np.sin(t * np.pi) ** 0.55
            rows.append((point, across * width))
        if len(rows) >= 4:
            ribbon(rows, rng.uniform(2, 9))

    # Build a combined head+HAIR BVH so strands above the ears bridge cleanly
    # from the temple hair across the head-skin edge into the main hair mass
    # without stopping short at the skin mesh boundary.
    hobj = bpy.data.objects["HAIR"]
    head_pts = game.world_points(head) * 1000
    hair_pts = game.world_points(hobj) * 1000
    comb_pts = np.vstack((head_pts, hair_pts))
    offset_v = len(head_pts)
    comb_polys = [list(p.vertices) for p in head.data.polygons] + [
        [v + offset_v for v in p.vertices] for p in hobj.data.polygons
    ]
    combined = BVHTree.FromPolygons(comb_pts, comb_polys)

    # Seamlessly connect the hair above/in front of both ears: sweep tapered
    # strands backward parallel to the natural hair flow, bridging from inside
    # the hanging lock across the upper-ear arch and overlapping up into the
    # main hair shell above, with a feathered lower sideburn edge.
    for side in (-1.0, 1.0):
        for j in range(28):
            u = j / 27
            # Spread vertically from the feathered sideburn edge (z~139) up
            # well into the overlapping main hair shell (z~166).
            z0 = 139.0 + 27.0 * u + rng.uniform(-0.8, 0.8)
            z1 = 135.0 + 25.0 * u + rng.uniform(-0.8, 0.8)
            y0 = 26.0 - 4.0 * (1.0 - u) + rng.uniform(-1.5, 1.5)
            y1 = -16.0 + 6.0 * (1.0 - u) + rng.uniform(-1.5, 1.5)
            rows = []
            for t in np.linspace(0, 1, 9):
                y = y0 + (y1 - y0) * t
                # Gentle upward arch over the ear root before dipping behind.
                z = z0 + (z1 - z0) * t + 3.2 * np.sin(t * np.pi)
                # Keep the hair bridge on the scalp behind/above the ear helix;
                # HAIR carries the protruding ears (|x| > 73.5 near y < 8, z < 149).
                hit, normal, _, _ = combined.ray_cast((120.0 * side, y, z), (-side, 0.0, 0.0))
                if hit is None or (abs(hit.x) > 73.5 and y < 10.0 and z < 150.0):
                    hit, normal, _, _ = skin.ray_cast((120.0 * side, y, z), (-side, 0.0, 0.0))
                    if hit is None:
                        continue
                # Stay snug to the scalp/hair surface so strands flow seamlessly.
                loft = 0.25 + 1.25 * np.sin(t * np.pi) ** 0.75
                point = np.array(hit) + np.array(normal) * loft
                across = np.array([0.0, 0.15, 1.0])
                across -= np.array(normal) * np.dot(across, normal)
                nrm = np.linalg.norm(across)
                if nrm > 1e-4:
                    across /= nrm
                # Lower edge strands are finer/tapered; upper bridging strands fuller.
                base_w = 0.30 + 0.55 * ramp(u * 2.5)
                width = base_w * (0.25 + 0.75 * np.sin(t * np.pi) ** 0.55)
                rows.append((point, across * width))
            if len(rows) >= 4:
                ribbon(rows, rng.uniform(2, 8))

        # Subtle feathered sideburn baby hairs strictly in front of the ear
        # (y in +12..+22 mm) so they never graze the pale ear helix cartilage.
        for j in range(9):
            u = j / 8
            y0 = 22.0 - 9.5 * u + rng.uniform(-0.6, 0.6)
            z0 = 143.0 - 2.0 * u
            length = rng.uniform(4.0, 7.5)
            rows = []
            for t in (0.0, 0.35, 0.7, 1.0):
                y = y0 - 1.5 * t
                z = z0 - length * t
                hit, normal, _, _ = skin.ray_cast((120.0 * side, y, z), (-side, 0.0, 0.0))
                if hit is None:
                    continue
                point = np.array(hit) + np.array(normal) * (0.08 + 0.22 * np.sin(t * np.pi))
                across = np.array([0.0, 1.0, 0.0])
                across -= np.array(normal) * np.dot(across, normal)
                nrm = np.linalg.norm(across)
                if nrm > 1e-4:
                    across /= nrm
                width = 0.13 * (1.0 - 0.85 * t)
                rows.append((point, across * width))
            if len(rows) >= 3:
                ribbon(rows, rng.uniform(14, 26))

    bm.to_mesh(head.data)
    bm.free()
    head.data.update()
    print("Root ribbons:", count)


def forehead_cards(head, hobj, edge):
    """Add real alpha-textured 4K hair cards on HAIR for Bastila's swept
    forehead hairline, slender separated diagonal forehead strand, and delicate
    curved right-temple wisp (1:1 with the approved Nano Banana concept).

    Called BEFORE neck_join() so HAIR's cap polygon range and custom split
    normals remain completely untouched. All added vertices get constraints=0.0
    so they stay locked to the scalp.
    """
    skin = BVHTree.FromPolygons(
        game.world_points(head) * 1000.0,
        [list(p.vertices) for p in head.data.polygons],
    )
    head_pts = game.world_points(head) * 1000.0
    hair_pts = game.world_points(hobj) * 1000.0
    comb_pts = np.vstack((head_pts, hair_pts))
    offset_v = len(head_pts)
    comb_polys = [list(p.vertices) for p in head.data.polygons] + [
        [v + offset_v for v in p.vertices] for p in hobj.data.polygons
    ]
    combined = BVHTree.FromPolygons(comb_pts, comb_polys)

    guide = edge[(edge[:, 1] > 28) & (edge[:, 2] > 155)]
    g_theta = np.arctan2(guide[:, 0], guide[:, 1] - 30.0)
    g_order = np.argsort(g_theta)
    g_theta_s = g_theta[g_order]
    g_z_s = guide[g_order, 2]

    def z_guide_at(th):
        return np.interp(th, g_theta_s, g_z_s)

    def surface_hit(theta, z, prefer_combined=False):
        origin = (140.0 * np.sin(theta), 30.0 + 140.0 * np.cos(theta), z)
        direction = (-np.sin(theta), -np.cos(theta), 0.0)
        if prefer_combined:
            hit, normal, _, _ = combined.ray_cast(origin, direction)
            if hit is None:
                hit, normal, _, _ = skin.ray_cast(origin, direction)
        else:
            hit, normal, _, _ = skin.ray_cast(origin, direction)
            if hit is None:
                hit, normal, _, _ = combined.ray_cast(origin, direction)
        if hit is None:
            return None, None
        return np.array(hit, dtype=np.float64), np.array(normal, dtype=np.float64)

    bm = bmesh.new()
    bm.from_mesh(hobj.data)
    uv = bm.loops.layers.uv.active
    deform = bm.verts.layers.deform.active
    c_group = hobj.vertex_groups["constraints"].index if "constraints" in hobj.vertex_groups else None
    inverse = hobj.matrix_world.inverted()
    cards_added = 0

    def add_hair_card(thetas, zs, half_widths, lofts, arches, strip, v_start, v_end,
                      tuck_comb_fn=None, double_sided=False, flip_u=False):
        nonlocal cards_added
        pts, nrms = [], []
        for idx, (th, z, loft) in enumerate(zip(thetas, zs, lofts)):
            use_comb = tuck_comb_fn(idx, th, z) if tuck_comb_fn else False
            hit, nrm = surface_hit(th, z, prefer_combined=use_comb)
            if hit is None:
                continue
            pts.append(hit + nrm * loft)
            nrms.append(nrm)
        m = len(pts)
        if m < 4:
            return
        samples = []
        for j in range(m):
            tang = pts[min(m - 1, j + 1)] - pts[max(0, j - 1)]
            tn = np.linalg.norm(tang)
            if tn < 1e-4:
                continue
            tang /= tn
            across = np.cross(nrms[j], tang)
            an = np.linalg.norm(across)
            if an < 1e-4:
                continue
            across /= an
            samples.append((pts[j], nrms[j], across, half_widths[j], arches[j]))
        n = len(samples)
        if n < 4:
            return
        cards_added += 1
        margin = 0.025
        u0 = (strip + margin) / 8.0
        u1 = (strip + 1.0 - margin) / 8.0
        if flip_u:
            u0, u1 = u1, u0
        u_mid = 0.5 * (u0 + u1)
        us = (u0, u_mid, u1)

        # Front 3-vertex arched surface with exact outward (+nrm) winding:
        # e1 = (vs - prev) along +tang, e2 = (next_k - k) along +across => e1 x e2 = +nrm.
        prev = None
        for j, (pt, nrm, across, hw, arch) in enumerate(samples):
            edge_pt = pt - nrm * (0.25 * arch)
            ring = (edge_pt - across * hw, pt + nrm * arch, edge_pt + across * hw)
            vs = []
            for p in ring:
                v = bm.verts.new(inverse @ Vector(p / 1000.0))
                if c_group is not None:
                    v[deform][c_group] = 0.0
                vs.append(v)
            if prev is not None:
                v0_uv = v_start + (v_end - v_start) * ((j - 1) / (n - 1))
                v1_uv = v_start + (v_end - v_start) * (j / (n - 1))
                for k in (0, 1):
                    face = bm.faces.new([prev[k], vs[k], vs[k + 1], prev[k + 1]])
                    face.smooth = True
                    uvs = [(us[k], v0_uv), (us[k], v1_uv), (us[k + 1], v1_uv), (us[k + 1], v0_uv)]
                    for loop, coord in zip(face.loops, uvs):
                        loop[uv].uv = coord
            prev = vs

        if double_sided:
            prev_b = None
            for j, (pt, nrm, across, hw, arch) in enumerate(samples):
                back_pt = pt - nrm * (0.25 * arch + 0.08)
                ring = (back_pt - across * hw, back_pt + across * hw)
                vs = []
                for p in ring:
                    v = bm.verts.new(inverse @ Vector(p / 1000.0))
                    if c_group is not None:
                        v[deform][c_group] = 0.0
                    vs.append(v)
                if prev_b is not None:
                    v0_uv = v_start + (v_end - v_start) * ((j - 1) / (n - 1))
                    v1_uv = v_start + (v_end - v_start) * (j / (n - 1))
                    face = bm.faces.new([prev_b[0], prev_b[1], vs[1], vs[0]])
                    face.smooth = True
                    uvs = [(u0, v0_uv), (u1, v0_uv), (u1, v1_uv), (u0, v1_uv)]
                    for loop, coord in zip(face.loops, uvs):
                        loop[uv].uv = coord
                prev_b = vs

    # Lower combed edge of the swept upper forehead bang (pure C-infinity smooth
    # diagonal sweep matching the approved Nano Banana concept 1:1 — zero dome hump):
    # th=-0.80 -> 210.5 (left hairline) | th=0.0 -> 201.5 | th=+0.80 -> 186.2 | th=+1.36 -> 172.7
    def z_sweep_bot(th):
        return 201.5 - 15.6 * th - 4.9 * (th ** 2) + 0.6 * (th ** 3)

    # Iconic slender diagonal strand just below the swept bang:
    # opens into a sleek ~3.2 mm crescent sliver across the center/right forehead,
    # then tapers cleanly CLOSED into the right temple hair by th~1.22 (1:1 parity).
    def z_slender(th):
        s = np.clip((th + 0.72) / 1.98, 0.0, 1.0)
        # Skew slightly toward center-right forehead, closing cleanly before the lock.
        gap = 3.2 * (np.sin(s * np.pi) ** 0.92)
        base_off = 1.8 * (np.sin(s * np.pi) ** 0.55)
        return z_sweep_bot(th) - base_off - gap

    # 1. SWEPT UPPER FOREHEAD HAIRLINE CUSHION (8 layered dense/wispy 4K cards on HAIR)
    # Rolls smoothly from the front face of the HAIR crown roll (z_guide + 11.5 mm)
    # continuously down to z_sweep_bot(th) so it catches overhead key light cleanly
    # with the exact lush combed sheen of the approved concept.
    sweep_specs = [
        # (u_frac, half_w_mid, loft_mid, arch, strip, v0, v1, flip)
        (0.95, 6.8, 0.85, 0.45, 0, 0.45, 0.14, False),  # high crown-roll seamless blend
        (0.76, 6.8, 1.40, 0.55, 2, 0.45, 0.12, True),   # upper curved cushion
        (0.56, 6.6, 1.90, 0.65, 1, 0.45, 0.12, False),  # mid-upper sheen sweep
        (0.36, 6.2, 2.15, 0.72, 3, 0.44, 0.11, True),   # main lustrous combed sweep
        (0.16, 5.2, 1.75, 0.60, 0, 0.44, 0.10, False),  # lower combed bang edge
        (0.46, 6.0, 2.45, 0.78, 2, 0.46, 0.14, False),  # volumetric glossy crest layer
        (0.04, 3.0, 1.15, 0.32, 6, 0.44, 0.08, False),  # fine alpha-feathered lower edge
        (0.28, 4.8, 2.60, 0.62, 7, 0.45, 0.10, True),   # silky flyaway highlight strands
    ]
    for u_frac, hw_mid, loft_mid, arch_mid, strip, v0, v1, flip in sweep_specs:
        ts = np.linspace(0.0, 1.0, 22)
        thetas = -0.82 + (1.44 - (-0.82)) * ts
        z_bot = z_sweep_bot(thetas)
        roll_reach = 11.5 * (0.45 + 0.55 * np.cos(np.clip(thetas / 1.45, -1.0, 1.0) * np.pi * 0.5))
        z_top = np.maximum(z_guide_at(thetas) + roll_reach, z_bot + 10.0)
        u_eff = np.clip(u_frac + 0.05 * (0.5 - ts), 0.0, 1.02)
        zs = z_bot + (z_top - z_bot) * u_eff
        env = np.sin(ts * np.pi) ** 0.45
        half_ws = hw_mid * (0.46 + 0.54 * env)
        on_roll = np.clip((zs - (z_guide_at(thetas) - 1.5)) / 5.0, 0.0, 1.0)
        skin_loft = 0.25 + loft_mid * (np.sin(ts * np.pi) ** 0.6)
        roll_loft = 0.25 + 0.55 * np.sin(ts * np.pi)
        lofts = skin_loft * (1.0 - on_roll) + roll_loft * on_roll
        arches = arch_mid * (0.35 + 0.65 * np.sin(ts * np.pi))
        tuck = lambda idx, th, z: (z > z_guide_at(th) - 1.2) or (th > 1.28) or (th < -0.68)
        add_hair_card(thetas, zs, half_ws, lofts, arches, strip, v0, v1,
                      tuck_comb_fn=tuck, double_sided=False, flip_u=flip)

    # 2. ICONIC SLENDER SEPARATED DIAGONAL FOREHEAD STRAND (3 sleek layered cards)
    # Strip 5 gossamer core + Strip 7 fine wispy highlight companion — silky &
    # slender like the Nano Banana concept, tapering cleanly closed into right temple.
    slender_specs = [
        # (dz_off, hw_mid, loft_mid, arch, strip, v0, v1, flip, th0, th1)
        (0.0,  1.95, 0.95, 0.42, 5, 0.44, 0.14, False, -0.74, 1.36),
        (-0.3, 1.85, 1.10, 0.32, 7, 0.44, 0.08, True,  -0.62, 1.34),
        (-0.2, 1.65, 0.80, 0.28, 4, 0.42, 0.16, False, -0.45, 1.26),
    ]
    for dz_off, hw_mid, loft_mid, arch_mid, strip, v0, v1, flip, th0, th1 in slender_specs:
        ts = np.linspace(0.0, 1.0, 22)
        thetas = th0 + (th1 - th0) * ts
        zs = z_slender(thetas) + dz_off
        env = np.sin(ts * np.pi) ** 0.55
        half_ws = hw_mid * (0.35 + 0.65 * env)
        lofts = 0.15 + loft_mid * (np.sin(ts * np.pi) ** 0.65)
        arches = arch_mid * (0.30 + 0.70 * np.sin(ts * np.pi))
        tuck = lambda idx, th, z: (th > 1.26) or (th < -0.64)
        add_hair_card(thetas, zs, half_ws, lofts, arches, strip, v0, v1,
                      tuck_comb_fn=tuck, double_sided=True, flip_u=flip)

    # 3. SEAMLESS RIGHT-TEMPLE TRANSITION & DELICATE COMMA-CURVED WISP (4 cards)
    # Upper bridge overlaps cleanly behind the hanging lock edge (th~1.26..1.32, zero
    # vertical gap), while the delicate gossamer Strip 5/7 C-wisp emerges cleanly along
    # the front edge (th~1.21 -> 1.14 -> 1.09) curving gently forward just below outer
    # eye level (z~136) — 1:1 with the approved Nano Banana concept.
    temple_specs = [
        # Seamless upper-temple bridge overlapping right into hanging lock (Strip 1 dense)
        ([1.34, 1.29, 1.26, 1.25, 1.26, 1.28, 1.31],
         [186.0, 179.0, 172.0, 165.0, 159.0, 153.5, 148.5],
         [4.8, 4.4, 3.8, 3.2, 2.5, 1.9, 1.3],
         [0.50, 0.85, 0.90, 0.75, 0.52, 0.32, 0.16],
         0.30, 1, 0.45, 0.04, False),
        # Main delicate C-curved temple wisp skimming cleanly in front of hanging lock
        # and curving gracefully forward at its gossamer tapered tip (Strip 5, v->0.0)
        ([1.31, 1.26, 1.22, 1.20, 1.19, 1.17, 1.15, 1.12, 1.08],
         [180.0, 173.0, 165.5, 158.0, 151.0, 145.0, 140.0, 136.5, 134.0],
         [3.2, 2.8, 2.4, 2.1, 1.85, 1.60, 1.35, 1.15, 0.95],
         [0.45, 0.65, 0.70, 0.62, 0.50, 0.38, 0.26, 0.16, 0.10],
         0.24, 5, 0.46, 0.00, False),
        # Ultra-fine gossamer companion hair fibres hugging the temple curve (Strip 7)
        ([1.29, 1.24, 1.20, 1.18, 1.17, 1.15, 1.13, 1.10],
         [180.0, 172.5, 165.0, 157.5, 150.5, 144.5, 139.5, 135.5],
         [2.6, 2.3, 2.0, 1.8, 1.55, 1.30, 1.10, 0.90],
         [0.32, 0.45, 0.48, 0.42, 0.34, 0.25, 0.17, 0.10],
         0.16, 7, 0.44, 0.00, True),
        # Soft upper-temple baby-hair feathering softening the temple hollow (Strip 6)
        ([1.26, 1.23, 1.21, 1.20, 1.20, 1.21],
         [177.0, 171.5, 166.0, 161.0, 156.5, 152.5],
         [2.3, 2.0, 1.7, 1.4, 1.1, 0.85],
         [0.25, 0.36, 0.35, 0.28, 0.20, 0.10],
         0.12, 6, 0.42, 0.00, False),
    ]
    for th_ctrl, z_ctrl, hw_ctrl, loft_ctrl, arch_max, strip, v0, v1, flip in temple_specs:
        t_src = np.linspace(0.0, 1.0, len(th_ctrl))
        t_dst = np.linspace(0.0, 1.0, 16)
        thetas = np.interp(t_dst, t_src, th_ctrl)
        zs = np.interp(t_dst, t_src, z_ctrl)
        half_ws = np.interp(t_dst, t_src, hw_ctrl)
        lofts = np.interp(t_dst, t_src, loft_ctrl)
        arches = arch_max * (1.0 - 0.65 * t_dst)
        tuck = lambda idx, th, z: idx <= 1
        add_hair_card(thetas, zs, half_ws, lofts, arches, strip, v0, v1,
                      tuck_comb_fn=tuck, double_sided=True, flip_u=flip)

    bm.to_mesh(hobj.data)
    bm.free()
    hobj.data.update()
    print("Forehead/temple HAIR cards added:", cards_added)


def lower_lashes(head, data):
    """Add a sleek lower-outer mascara liner rim and fine 3D lower eyelashes
    along both lower eyelids (especially wrapping cleanly around the steep
    outer-bottom curve into the upper wing). Each vertex copies the nearest
    lower-eyelid skin vertex weights so lower lashes stay locked in expressions.
    """
    swatch = data["swatch"]
    pts_all = game.world_points(head) * 1000.0
    # Pre-cache vertex group weights of skin vertices in the eye band so nearest
    # lookup is instantaneous and preserves up to 4 bone weights per vertex.
    eye_idx = np.nonzero((np.abs(pts_all[:, 0]) > 18.0) & (pts_all[:, 1] > 55.0)
                         & (pts_all[:, 2] > 132.0) & (pts_all[:, 2] < 147.0))[0]
    eye_pts = pts_all[eye_idx]
    eye_weights = []
    for vi in eye_idx:
        v = head.data.vertices[int(vi)]
        ws = [(g.group, g.weight) for g in v.groups if g.weight > 1e-4]
        if not ws:
            ws = [(head.vertex_groups["head_g"].index, 1.0)]
        eye_weights.append(ws)

    def nearest_weights(pt_mm):
        d2 = np.sum((eye_pts - pt_mm[None, :]) ** 2, axis=1)
        return eye_weights[int(np.argmin(d2))]

    bm = bmesh.new()
    bm.from_mesh(head.data)
    uv = bm.loops.layers.uv.active
    deform = bm.verts.layers.deform.active
    inverse = head.matrix_world.inverted()
    added = 0

    def add_strip(rows, weights, tone_range=(-12.0, 6.0)):
        nonlocal added
        added += 1
        n = len(rows)
        for back in (False, True):
            prev = []
            for j, row in enumerate(rows):
                t = j / max(1, n - 1)
                tone = tone_range[0] + (tone_range[1] - tone_range[0]) * t
                vs = []
                for p in row:
                    v = bm.verts.new(inverse @ Vector(p / 1000.0))
                    for gi, gw in weights:
                        v[deform][gi] = gw
                    vs.append(v)
                if prev:
                    poly = ([*prev, *vs[::-1]] if len(vs) == 2 else [*prev, vs[0]])
                    face = bm.faces.new(poly[::-1] if back else poly)
                    face.smooth = True
                    for loop in face.loops:
                        is_curr = loop.vert in vs
                        lj = j if is_curr else j - 1
                        lt = lj / max(1, n - 1)
                        ltone = tone_range[0] + (tone_range[1] - tone_range[0]) * lt
                        side_i = 1 if (loop.vert in (vs[0], prev[0])) else -1
                        loop[uv].uv = swatch + np.array([side_i * 3.0, ltone]) / 4096.0
                prev = vs

    for side, sign in (("L", -1.0), ("R", 1.0)):
        rng = np.random.default_rng(404 if side == "L" else 405)
        lower = data["lower" + side]
        order = np.argsort(lower[:, 0])
        lo = lower[order]
        # Extend smoothly into the outer corner wing join.
        xs = np.concatenate([lo[:, 0], [43.82]])
        ys = np.concatenate([lo[:, 1], [lo[-1, 1] - 0.55]])
        zs = np.concatenate([lo[:, 2], [141.68]])

        def sample_rim(x_val):
            return np.array([
                x_val * sign,
                float(np.interp(x_val, xs, ys)),
                float(np.interp(x_val, xs, zs)),
            ], dtype=np.float64)

        # 1. Sleek thin dark mascara rim hugging the outer-bottom lid curve
        #    (outward 32.0..43.80) so the bottom-outer edge is 100% uniform.
        rim_xs = np.linspace(32.0, 43.80, 18)
        rim_rows = []
        for x_val in rim_xs:
            u = np.clip((x_val - 32.0) / 11.8, 0.0, 1.0)
            env = np.sin(u * np.pi) ** 0.45
            p = sample_rim(x_val)
            # Push slightly forward (+Y) onto the outer lid lip & wrap down-outward.
            p_in = p + np.array([0.0, 0.22, 0.14 * u])
            thick = 0.24 + 0.34 * env + 0.14 * ramp((x_val - 38.5) / 4.5)
            p_out = p + np.array([0.28 * sign * u, 0.36, -thick * (1.0 - 0.35 * u)])
            rim_rows.append((p_in, p_out))
        mid_w = nearest_weights(sample_rim(40.0))
        add_strip(rim_rows, mid_w, tone_range=(-14.0, -8.0))

        # 2. 26 fine delicate 3D lower eyelashes wrapping all the way around
        #    the outer-bottom corner (outward 27.5..43.65).
        for cx in np.linspace(27.5, 43.65, 26):
            cx += rng.uniform(-0.14, 0.14)
            cx = float(np.clip(cx, 27.2, 43.72))
            u = np.clip((cx - 27.2) / 16.5, 0.0, 1.0)
            root = sample_rim(cx)
            weights = nearest_weights(root)
            # Tangent along lid so lashes fan naturally perpendicular & outward.
            p0 = sample_rim(max(26.5, cx - 0.4))
            p1 = sample_rim(min(43.8, cx + 0.4))
            tang = p1 - p0
            tang /= max(np.linalg.norm(tang), 1e-6)
            # Forward (+Y), downward (-Z), and curving gently outward at the outer corner.
            length = rng.uniform(1.10, 1.85) * (0.72 + 0.42 * ramp((u - 0.15) / 0.65))
            fan_x = sign * (0.35 + 0.95 * (u ** 1.35)) * length
            drop_z = -(0.85 - 0.32 * (u ** 1.4)) * length
            fwd_y = (0.78 + 0.28 * u) * length
            w0 = rng.uniform(0.055, 0.085)
            rows = []
            for t in (0.0, 0.42, 0.78, 1.0):
                # Slight delicate downward-then-outward lash curl.
                pt = root + np.array([
                    fan_x * (t ** 1.15),
                    0.22 + fwd_y * (t ** 0.85),
                    drop_z * (t ** 1.10) - 0.18 * (t ** 2.0),
                ])
                hw = w0 * (1.0 - 0.88 * t)
                if t >= 0.99:
                    rows.append([pt])
                else:
                    rows.append([pt - tang * hw, pt + tang * hw])
            add_strip(rows, weights, tone_range=(-14.0, 4.0))

    bm.to_mesh(head.data)
    bm.free()
    head.data.update()
    print("Lower lash strips added:", added)


def finish(head, data, out):
    edge = hair.opening_edge(head)*1000
    report = bpy.data.filepath
    info = Path(report.replace("-head-hair.blend", "-hair.json"))
    cap = json.loads(info.read_text())["face_ranges"]["cap"]
    forehead_cards(head, bpy.data.objects["HAIR"], edge)
    neck_join(head, bpy.data.objects["HAIR"], edge, cap)
    speaking_skin(head)
    project_skin(head, edge, out)
    roots(head, edge, data["swatch"])
    lower_lashes(head, data)

