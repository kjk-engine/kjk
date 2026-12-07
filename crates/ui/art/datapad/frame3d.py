"""The datapad's frame as a 3D model, rendered from straight above.
blender -b -P frame3d.py -- GAME out.png [percent] [samples]"""
import bpy, bmesh, sys, math
from mathutils import Vector
argv = sys.argv[sys.argv.index('--') + 1:]
GAME, OUTPNG = argv[0], argv[1]
PCT = int(argv[2]) if len(argv) > 2 else 100
SPP = int(argv[3]) if len(argv) > 3 else 96

X0, Y0, X1, Y1, R = 110, 64, 1066, 988, 44
SH = X0 - 150                                   # how far the screen and everything right of it moved
W, H = X1 + 60, 1080
RW = W + 36                                     # the picture is wider than the plate, to show the slab's side wall
PAL = {
  'TSL': dict(metal=(0.27, 0.165, 0.062), metal2=(0.58, 0.40, 0.18), floor=(0.13, 0.078, 0.032), dome=(0.62, 0.40, 0.12), cord=(0.014, 0.011, 0.009), slat=(0.040, 0.032, 0.027), dirt=(0.035, 0.022, 0.010), sky=(1.0, 0.93, 0.80), dust=(0.115, 0.085, 0.052)),
  'K1': dict(metal=(0.085, 0.14, 0.23), metal2=(0.22, 0.32, 0.46), floor=(0.036, 0.062, 0.105), dome=(0.24, 0.36, 0.52), cord=(0.010, 0.012, 0.015), slat=(0.030, 0.032, 0.036), dirt=(0.010, 0.014, 0.022), sky=(0.86, 0.93, 1.0), dust=(0.07, 0.078, 0.085)),
}[GAME]

# ---------- outlines (screen pixels, y down) ----------
def arc(cx, cy, r, a0, a1, n=10):
    return [(cx + r*math.cos(math.radians(a0 + (a1-a0)*i/n)), cy + r*math.sin(math.radians(a0 + (a1-a0)*i/n))) for i in range(n+1)]
def rrect(x0, y0, x1, y1, r, n=16):
    return arc(x1-r, y0+r, r, -90, 0, n) + arc(x1-r, y1-r, r, 0, 90, n) + arc(x0+r, y1-r, r, 90, 180, n) + arc(x0+r, y0+r, r, 180, 270, n)
def circle(cx, cy, r, n=48): return arc(cx, cy, r, 0, 360, n)[:-1]
def bez(p0, p1, p2, p3, n=14):
    out = []
    for i in range(1, n+1):
        t = i/n; u = 1-t
        out.append((u**3*p0[0] + 3*u*u*t*p1[0] + 3*u*t*t*p2[0] + t**3*p3[0], u**3*p0[1] + 3*u*u*t*p1[1] + 3*u*t*t*p2[1] + t**3*p3[1]))
    return out
def dedupe(pts, closed=True):
    out = [pts[0]]
    for q in pts[1:]:
        if math.hypot(q[0]-out[-1][0], q[1]-out[-1][1]) > 0.3: out.append(q)
    if closed and math.hypot(out[0][0]-out[-1][0], out[0][1]-out[-1][1]) < 0.3: out.pop()
    return out
def offset(pts, d, closed=True):
    pts = dedupe(pts, closed); n = len(pts); ns = []
    for i in range(n if closed else n-1):
        a, b = pts[i], pts[(i+1) % n]; dx, dy = b[0]-a[0], b[1]-a[1]; l = math.hypot(dx, dy)
        ns.append((dy/l, -dx/l))
    out = []
    for i in range(n):
        n1, n2 = (ns[i-1], ns[i]) if closed else (ns[max(i-1, 0)], ns[min(i, n-2)])
        k = 1 + n1[0]*n2[0] + n1[1]*n2[1]
        out.append((pts[i][0] + d*(n1[0]+n2[0])/k, pts[i][1] + d*(n1[1]+n2[1])/k))
    if closed:
        # where a short edge is swallowed and comes out reversed, its ends move to the
        # point where the edges on either side of it meet
        def rev(i):
            a, b, c, e = pts[i], pts[(i+1) % n], out[i], out[(i+1) % n]
            return (b[0]-a[0])*(e[0]-c[0]) + (b[1]-a[1])*(e[1]-c[1]) < 0
        flags = [rev(i) for i in range(n)]
        if any(flags) and not all(flags):
            i = 0
            while flags[i]: i += 1
            done = 0
            while done < n:
                if flags[i % n]:
                    j = i
                    while flags[(j + 1) % n]: j += 1
                    p1, p2, p3, p4 = out[(i-1) % n], out[i % n], out[(j+1) % n], out[(j+2) % n]
                    den = (p1[0]-p2[0])*(p3[1]-p4[1]) - (p1[1]-p2[1])*(p3[0]-p4[0])
                    if abs(den) > 1e-9:
                        t = ((p1[0]-p3[0])*(p3[1]-p4[1]) - (p1[1]-p3[1])*(p3[0]-p4[0])) / den
                        I = (p1[0] + t*(p2[0]-p1[0]), p1[1] + t*(p2[1]-p1[1]))
                        for m in range(i, j + 2): out[m % n] = I
                    done += j - i + 1; i = j + 1
                else: done += 1; i += 1
    return out
def ring(off): return rrect(X0-off, Y0-off, X1+off, Y1+off, R+off)

bo = 50; bx0, by0, bx1, by1, br = X0-bo, Y0-bo, X1+bo, Y1+bo, R+bo
BAND = (arc(bx1-br, by0+br, br, -90, 0, 16) + arc(bx1-br, by1-br, br, 0, 90, 16) + arc(bx0+br, by1-br, br, 90, 180, 16)
        + [(bx0, 862), (bx0+12, 850), (bx0+12, 334), (bx0, 322)] + arc(bx0+br, by0+br, br, 180, 270, 16))
# The grille is half a teardrop, as in KOTOR's frame. Its belly is a circle centred on
# the frame's left edge. Its point is on that edge, three radii above the centre, and
# two straight sides run from the point to the circle. The picture shows the right half.
GR, GY = bx0 - 10, 678                          # the belly's radius, and its centre's y
GA = math.asin(1 / 3)                           # the angle between a straight side and the edge
GS = 1 / math.tan(GA)                           # how far a straight side falls for each pixel across
POCKET_EDGE = [(-30, GY - 3 * GR - 30 * GS)] + arc(0, GY, GR, -math.degrees(GA), 126.87, 28)
POCKET = POCKET_EDGE + [(-60, POCKET_EDGE[-1][1]), (-60, POCKET_EDGE[0][1])]
BODY = [(-200, -200), (W-46, -200), (W-46, 0), (W, 46), (W, H-46), (W-46, H), (W-46, H+200), (-200, H+200)]
DOMES = [(bx0 / 2, 778, bx0 / 2 - 8), (462 + SH, 1061, 11), (776 + SH, 1061, 11)]
# Upper left: a blade that fills the corner. Its top right is a long arc round the band's
# corner, its right side steps out at 45 degrees with the band, and it ends in a point
# whose edge runs beside the grille's straight side, UG away. Its top left corner is cut.
UG = 28; UB = GY - 3 * GR - (UG - 14 * math.cos(GA)) / math.sin(GA)
UP = ([(28, 8), (bx0 - 14, 8)] + arc(bx0 + br, by0 + br, br + 12, 222, 180, 10)
      + [(bx0 - 12, 322), (bx0, 334), (bx0, UB + (bx0 - 14) * GS), (14, UB), (14, 22)])
# Lower left: two sunken fields with a bridge between them. The bridge flares where it
# meets the walls. The upper field's top corners are cut. The lower field's right side
# sweeps round the band's corner.
def sweep(y): return bx0 + br - math.sqrt((br + 16)**2 - (y - (by1 - br))**2)
a0 = 180 - math.degrees(math.asin((966 - (by1 - br)) / (br + 16))); a1 = 180 - math.degrees(math.asin((1040 - (by1 - br)) / (br + 16)))
LR = bx0 - 16                                   # the upper field's right side
LOW = [[(23, 868), (LR - 9, 868), (LR, 877)] + arc(LR - 8, 930, 8, 0, 90, 4) + arc(22, 930, 8, 90, 180, 4) + [(14, 877)],
       arc(22, 966, 8, 180, 270, 4) + arc(sweep(966) - 8, 966, 8, 270, 360, 4) + arc(bx0 + br, by1 - br, br + 16, a0, a1, 12) + [(28, 1040), (14, 1026)]]
# Along the bottom: two long panels. Each has one end cut at 45 degrees and one end
# rounded in a quarter circle as tall as the panel.
FOOT = [[(16, 1062), (30, 1048)] + arc(412 + SH, 1078, 30, 270, 360, 10) + [(16, 1078)],
        arc(826 + SH, 1078, 30, 180, 270, 10) + [(1090 + SH, 1048), (1106 + SH, 1064), (1106 + SH, 1078)]]
KEYS = (484 + SH, 1049, 270, 26)

# ---------- scene ----------
bpy.ops.wm.read_factory_settings(use_empty=True)
scene = bpy.context.scene
col = scene.collection
def link(ob): col.objects.link(ob); return ob

def solid(name, loops, top, bevel, mat, depth=6.0, hb=None):
    """A plate cut to the loops (the first is its outline, the rest are holes), with a
    45 degree chamfer of `bevel` round every edge and mitred corners. Its flat top is at
    z = top. The mesh is built here, face by face, so that every corner is exact."""
    bm = bmesh.new(); z1 = top - bevel; z0 = z1 - depth
    tops, bots = [], []
    for n, pts in enumerate(loops):
        pts = dedupe(pts)
        area = sum(a[0]*b[1] - b[0]*a[1] for a, b in zip(pts, pts[1:] + pts[:1]))
        if area < 0: pts.reverse()                       # clockwise on screen, so offset() moves outwards
        inset = offset(pts, -bevel if n == 0 else (hb or bevel))
        T = [bm.verts.new((x, -y, top)) for x, y in inset]
        Mid = [bm.verts.new((x, -y, z1)) for x, y in pts]
        Bot = [bm.verts.new((x, -y, z0)) for x, y in pts]
        k = len(pts)
        for i in range(k):
            j = (i + 1) % k
            bm.faces.new((T[i], T[j], Mid[j], Mid[i])); bm.faces.new((Mid[i], Mid[j], Bot[j], Bot[i]))
    bmesh.ops.remove_doubles(bm, verts=bm.verts, dist=0.01)
    for z in (top, z0):
        rim = [e for e in bm.edges if e.is_boundary and abs(e.verts[0].co.z - z) < 1e-4 and abs(e.verts[1].co.z - z) < 1e-4]
        bmesh.ops.triangle_fill(bm, use_beauty=True, use_dissolve=False, edges=rim)
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    me = bpy.data.meshes.new(name); bm.to_mesh(me); bm.free()
    shade(me)
    ob = link(bpy.data.objects.new(name, me)); me.materials.append(mat); return ob

def shade(me):
    for poly in me.polygons: poly.use_smooth = True
    me.set_sharp_from_angle(angle=math.radians(22))

def groove(targets, pts, z, r, closed=True):
    """Carves a round-bottomed channel of radius r along pts into each target."""
    cutter = tube('cutter', pts, z, r, M_TRENCH, closed)
    dg = bpy.context.evaluated_depsgraph_get()
    cm = bpy.data.meshes.new_from_object(cutter.evaluated_get(dg)); bpy.data.objects.remove(cutter)
    cob = link(bpy.data.objects.new('cutter_m', cm)); cm.materials.append(M_TRENCH)
    for ob in targets:
        if M_TRENCH.name not in [m.name for m in ob.data.materials]: ob.data.materials.append(M_TRENCH)
        mod = ob.modifiers.new('cut', 'BOOLEAN'); mod.operation = 'DIFFERENCE'; mod.object = cob; mod.solver = 'EXACT'
        try: mod.material_mode = 'TRANSFER'
        except Exception: pass
        dg = bpy.context.evaluated_depsgraph_get()
        me = bpy.data.meshes.new_from_object(ob.evaluated_get(dg)); ob.modifiers.clear(); ob.data = me; shade(me)
    bpy.data.objects.remove(cob)

def tube(name, pts, z, r, mat, closed=True):
    cu = bpy.data.curves.new(name, 'CURVE'); cu.dimensions = '3D'; cu.fill_mode = 'FULL'
    pts = dedupe(pts, closed)
    sp = cu.splines.new('POLY'); sp.points.add(len(pts) - 1)
    for p, q in zip(sp.points, pts): p.co = (q[0], -q[1], z + (q[2] if len(q) > 2 else 0), 1)
    sp.use_cyclic_u = closed
    cu.bevel_depth = r; cu.bevel_resolution = 5; cu.use_fill_caps = True
    ob = link(bpy.data.objects.new(name, cu)); cu.materials.append(mat)
    return ob

def flat(name, pts, z, mat):
    pts = dedupe(pts); me = bpy.data.meshes.new(name)
    me.from_pydata([(x, -y, z) for x, y in pts], [], [list(reversed(range(len(pts))))])
    ob = link(bpy.data.objects.new(name, me)); me.materials.append(mat); return ob

def plane(name, x0, y0, x1, y1, z, mat):
    me = bpy.data.meshes.new(name)
    me.from_pydata([(x0, -y0, z), (x1, -y0, z), (x1, -y1, z), (x0, -y1, z)], [], [(3, 2, 1, 0)])
    ob = link(bpy.data.objects.new(name, me)); me.materials.append(mat); return ob

# ---------- materials ----------
def nodes_of(mat):
    nt = mat.node_tree; nt.nodes.clear(); return nt, nt.nodes, nt.links
def N(nodes, kind, **kw):
    n = nodes.new(kind)
    for k, v in kw.items():
        if k in ('operation', 'blend_type', 'data_type', 'noise_dimensions', 'interpolation'): setattr(n, k, v)
        else: n.inputs[k].default_value = v
    return n

def brushed(name, colour, light, rough=(0.24, 0.6), streak=0.46, bump=0.5, grime=0.8, scratch=1.0):
    """Brushed metal that has seen use. The brush runs left to right on a flat face and
    along the edge on a sloped one, and the reflection is stretched across the brush.
    Over it lie blotches of grime, dark specks, and scratches at a few angles."""
    mat = bpy.data.materials.new(name); mat.use_nodes = True
    nt, nodes, L = nodes_of(mat)
    def sock(v, node_input):
        if hasattr(v, 'is_linked') or hasattr(v, 'links'): L.new(v, node_input)
        else: node_input.default_value = v
    def M(op, a, b=0.0, c=0.0):
        n = nodes.new('ShaderNodeMath'); n.operation = op; sock(a, n.inputs[0]); sock(b, n.inputs[1]); sock(c, n.inputs[2]); return n.outputs[0]
    def V(op, a, b=None):
        n = nodes.new('ShaderNodeVectorMath'); n.operation = op; sock(a, n.inputs[0])
        if b is not None: sock(b, n.inputs[1])
        return n.outputs['Value'] if op == 'DOT_PRODUCT' else n.outputs[0]
    def MR(v, f0, f1, t0=0.0, t1=1.0):
        n = nodes.new('ShaderNodeMapRange'); sock(v, n.inputs['Value'])
        for k, x in (('From Min', f0), ('From Max', f1), ('To Min', t0), ('To Max', t1)): n.inputs[k].default_value = x
        return n.outputs['Result']
    def noise(vec, scale, detail, rgh=0.6):
        n = nodes.new('ShaderNodeTexNoise'); L.new(vec, n.inputs['Vector'])
        n.inputs['Scale'].default_value = scale; n.inputs['Detail'].default_value = detail; n.inputs['Roughness'].default_value = rgh
        return n.outputs['Fac']
    def xyz(a, b, c):
        n = nodes.new('ShaderNodeCombineXYZ'); sock(a, n.inputs[0]); sock(b, n.inputs[1]); sock(c, n.inputs[2]); return n.outputs[0]
    def mixc(fac, a, b, blend='MIX'):
        n = nodes.new('ShaderNodeMix'); n.data_type = 'RGBA'; n.blend_type = blend
        sock(fac, n.inputs['Factor']); sock(a, n.inputs['A']); sock(b, n.inputs['B']); return n.outputs['Result']
    def grey(v):
        n = nodes.new('ShaderNodeCombineColor')
        for i in range(3): L.new(v, n.inputs[i])
        return n.outputs[0]
    out = nodes.new('ShaderNodeOutputMaterial'); bsdf = nodes.new('ShaderNodeBsdfPrincipled')
    L.new(bsdf.outputs['BSDF'], out.inputs['Surface'])
    geo = nodes.new('ShaderNodeNewGeometry'); P = geo.outputs['Position']; Ng = geo.outputs['True Normal']
    T = V('NORMALIZE', V('ADD', V('CROSS_PRODUCT', Ng, (0, 0, 1)), (0.03, 0, 0)))      # along the brush
    B = V('NORMALIZE', V('CROSS_PRODUCT', Ng, T))                                       # across the brush
    s_, v_, n_ = V('DOT_PRODUCT', P, T), V('DOT_PRODUCT', P, B), V('DOT_PRODUCT', P, Ng)
    def streaks(along, across, detail, seed):
        return noise(xyz(M('MULTIPLY', s_, along), M('MULTIPLY', v_, across), M('ADD', n_, seed)), 1.0, detail, 0.62)
    fine = streaks(0.007, 0.6, 2.5, 3.0)
    wide = streaks(0.003, 0.2, 2, 11.0)
    brush = M('ADD', M('MULTIPLY', fine, 0.5), M('MULTIPLY', wide, 0.5))
    fade = MR(noise(P, 0.007, 3, 0.55), 0.46, 0.68, 0.0, 0.8)
    k = MR(brush, 0.3, 0.7)
    k = M('ADD', M('MULTIPLY', k, M('SUBTRACT', 1.0, fade)), M('MULTIPLY', fade, 0.5))
    brush = M('ADD', M('MULTIPLY', brush, M('SUBTRACT', 1.0, fade)), M('MULTIPLY', fade, 0.5))
    # grime: blotches, heavier in corners where faces meet
    ao = nodes.new('ShaderNodeAmbientOcclusion'); ao.inputs['Distance'].default_value = 19; ao.samples = 8
    corner = M('SUBTRACT', 1.0, M('POWER', ao.outputs['AO'], 1.4))
    blot = MR(noise(P, 0.011, 9, 0.72), 0.40, 0.66)
    blot2 = MR(noise(xyz(M('MULTIPLY', s_, 0.004), M('MULTIPLY', v_, 0.03), M('ADD', n_, 40.0)), 1.0, 6, 0.7), 0.44, 0.7)   # smears along the brush
    dirt = M('MINIMUM', M('ADD', M('MULTIPLY', M('MAXIMUM', blot, blot2), grime), M('MULTIPLY', corner, 1.45)), 1.0)
    # specks: small dark pits
    speck = MR(noise(P, 0.5, 2, 0.5), 0.66, 0.70)
    # scratches: thin contour lines of stretched noise, at a few angles, only in patches
    def scratches(angle, seed, length, width):
        ca, sa = math.cos(math.radians(angle)), math.sin(math.radians(angle))
        u = V('DOT_PRODUCT', P, (ca, sa, 0)); w = V('DOT_PRODUCT', P, (-sa, ca, 0))
        line = noise(xyz(M('MULTIPLY', u, length), M('MULTIPLY', w, 0.09), seed), 1.0, 1.5, 0.5)
        thin = MR(M('ABSOLUTE', M('SUBTRACT', line, 0.5)), 0.0, width, 1.0, 0.0)
        where = MR(noise(xyz(M('MULTIPLY', u, 0.004), M('MULTIPLY', w, 0.012), seed + 7.0), 1.0, 2, 0.5), 0.61, 0.69)
        return M('MULTIPLY', thin, where)
    scr = M('MAXIMUM', M('MAXIMUM', scratches(4, 1.0, 0.003, 0.0045), scratches(-9, 5.0, 0.004, 0.004)),
            M('MAXIMUM', scratches(24, 9.0, 0.006, 0.0035), scratches(-52, 13.0, 0.008, 0.003)))
    scr = M('MULTIPLY', scr, scratch)
    # colour
    lo = tuple(c*(1-streak) for c in colour); hi = tuple(c + (l-c)*streak*2.2 for c, l in zip(colour, light))
    col = mixc(k, (*lo, 1), (*hi, 1))
    col = mixc(1.0, col, grey(MR(noise(P, 0.006, 4), 0.3, 0.7, 0.74, 1.08)), 'MULTIPLY')        # slow tarnish
    col = mixc(M('MULTIPLY', dirt, 0.82), col, (*PAL['dirt'], 1))
    col = mixc(M('MULTIPLY', speck, 0.7), col, (*[c*0.5 for c in PAL['dirt']], 1))
    col = mixc(M('MULTIPLY', scr, 0.5), col, (*light, 1))
    L.new(col, bsdf.inputs['Base Color'])
    r = MR(k, 0.0, 1.0, rough[1], rough[0])
    r = M('ADD', r, M('MULTIPLY', dirt, 0.32)); r = M('SUBTRACT', r, M('MULTIPLY', scr, 0.1))
    L.new(M('MINIMUM', M('MAXIMUM', r, 0.12), 0.95), bsdf.inputs['Roughness'])
    L.new(MR(dirt, 0.0, 1.0, 1.0, 0.35), bsdf.inputs['Metallic'])
    bsdf.inputs['Anisotropic'].default_value = 0.82
    L.new(B, bsdf.inputs['Tangent'])
    height = M('SUBTRACT', M('SUBTRACT', brush, M('MULTIPLY', scr, 0.9)), M('MULTIPLY', speck, 0.6))
    bp = nodes.new('ShaderNodeBump'); bp.inputs['Strength'].default_value = bump; bp.inputs['Distance'].default_value = 0.6
    L.new(height, bp.inputs['Height'])
    bv = nodes.new('ShaderNodeBevel'); bv.samples = 6; bv.inputs['Radius'].default_value = 1.3
    L.new(bv.outputs['Normal'], bp.inputs['Normal']); L.new(bp.outputs['Normal'], bsdf.inputs['Normal'])
    return mat

def plain(name, colour, rough, metallic=0.0, bump=0.0, scale=2.2, mottle=0.0, spec=0.5, dust=0.0):
    mat = bpy.data.materials.new(name); mat.use_nodes = True
    nt, nodes, L = nodes_of(mat)
    out = nodes.new('ShaderNodeOutputMaterial'); bsdf = nodes.new('ShaderNodeBsdfPrincipled')
    L.new(bsdf.outputs['BSDF'], out.inputs['Surface'])
    bsdf.inputs['Base Color'].default_value = (*colour, 1); bsdf.inputs['Roughness'].default_value = rough; bsdf.inputs['Metallic'].default_value = metallic
    if 'Specular IOR Level' in bsdf.inputs: bsdf.inputs['Specular IOR Level'].default_value = spec
    if bump or mottle:
        geo = nodes.new('ShaderNodeNewGeometry')
        nz = nodes.new('ShaderNodeTexNoise'); nz.inputs['Scale'].default_value = scale; nz.inputs['Detail'].default_value = 6; nz.inputs['Roughness'].default_value = 0.7
        L.new(geo.outputs['Position'], nz.inputs['Vector'])
        if bump:
            bp = nodes.new('ShaderNodeBump'); bp.inputs['Strength'].default_value = bump; bp.inputs['Distance'].default_value = 0.8
            L.new(nz.outputs['Fac'], bp.inputs['Height']); L.new(bp.outputs['Normal'], bsdf.inputs['Normal'])
        if mottle:
            nz2 = nodes.new('ShaderNodeTexNoise'); nz2.inputs['Scale'].default_value = 0.09; nz2.inputs['Detail'].default_value = 5
            L.new(geo.outputs['Position'], nz2.inputs['Vector'])
            mr = nodes.new('ShaderNodeMapRange'); L.new(nz2.outputs['Fac'], mr.inputs['Value']); mr.inputs['From Min'].default_value = 0.3; mr.inputs['From Max'].default_value = 0.7
            mr.inputs['To Min'].default_value = 1 - mottle; mr.inputs['To Max'].default_value = 1 + mottle
            mx = nodes.new('ShaderNodeMix'); mx.data_type = 'RGBA'; mx.blend_type = 'MULTIPLY'; mx.inputs['Factor'].default_value = 1.0
            mx.inputs['A'].default_value = (*colour, 1); g = nodes.new('ShaderNodeCombineColor')
            for i in range(3): L.new(mr.outputs['Result'], g.inputs[i])
            L.new(g.outputs[0], mx.inputs['B']); L.new(mx.outputs['Result'], bsdf.inputs['Base Color'])
            if dust:
                # grime: patches of pale dust caked on the surface, which also dull it
                nz3 = nodes.new('ShaderNodeTexNoise'); nz3.inputs['Scale'].default_value = 0.05; nz3.inputs['Detail'].default_value = 8; nz3.inputs['Roughness'].default_value = 0.75
                L.new(geo.outputs['Position'], nz3.inputs['Vector'])
                dm = nodes.new('ShaderNodeMapRange'); L.new(nz3.outputs['Fac'], dm.inputs['Value']); dm.inputs['From Min'].default_value = 0.42; dm.inputs['From Max'].default_value = 0.62
                dm.inputs['To Max'].default_value = dust
                dx_ = nodes.new('ShaderNodeMix'); dx_.data_type = 'RGBA'; L.new(dm.outputs['Result'], dx_.inputs['Factor'])
                L.new(mx.outputs['Result'], dx_.inputs['A']); dx_.inputs['B'].default_value = (*PAL['dust'], 1)
                L.new(dx_.outputs['Result'], bsdf.inputs['Base Color'])
                rr_ = nodes.new('ShaderNodeMapRange'); L.new(dm.outputs['Result'], rr_.inputs['Value']); rr_.inputs['To Min'].default_value = rough; rr_.inputs['To Max'].default_value = 0.95
                L.new(rr_.outputs['Result'], bsdf.inputs['Roughness'])
    return mat

M_PLATE = brushed('plate', PAL['metal'], PAL['metal2'])
M_FLOOR = brushed('floor', PAL['floor'], PAL['metal'], rough=(0.45, 0.7), streak=0.42, bump=0.6)
M_CORD = plain('cord', PAL['cord'], 0.5, bump=1.0, scale=0.9, mottle=0.6, spec=0.6, dust=0.75)        # rubber
M_SLAT = plain('slat', PAL['slat'], 0.5, metallic=0.55, bump=0.12, scale=0.9, mottle=0.2)
M_DOME = plain('dome', PAL['dome'], 0.5, metallic=1.0, bump=0.08, scale=0.35, mottle=0.16)
M_SHELL = brushed('shell', tuple(c * 0.5 for c in PAL['floor']), PAL['floor'], rough=(0.5, 0.78), streak=0.3, bump=0.4, grime=1.0)
M_KEY = plain('key', PAL['slat'], 0.55, metallic=0.2, bump=0.1, scale=1.2)
M_DARK = plain('dark', (0.004, 0.004, 0.004), 0.9)
M_TRENCH = plain('trench', PAL['dirt'], 0.85, bump=0.6, scale=1.4, mottle=0.4, dust=0.6)
M_GLASS = plain('glass', (0, 0, 0), 1.0, spec=0.0)

# ---------- the frame ----------
kx, ky, kw, kh = KEYS
def box(x0, y0, x1, y1): return [(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
def slot(x0, y0, x1, y1):
    r = (y1 - y0) / 2
    return arc(x1 - r, y0 + r, r, -90, 90, 6) + arc(x0 + r, y0 + r, r, 90, 270, 6)
holes = [POCKET] + [offset(q, -4) for q in LOW] + [circle(x, y, r + 5) for x, y, r in DOMES] + [box(kx, ky, kx+kw, ky+kh)]
plate = solid('plate', [BODY] + holes, 0.0, 4.0, M_PLATE, depth=22)
# thickness: the datapad is one slab, and the picture shows its right side wall as if
# the slab were seen a little from the right. A point of the wall is placed by how far
# back it is from the front face (t) and how far down the picture (y). The wall falls
# SLOPE for each unit back, and its back edge rolls off over the last EDGE. The slab is
# TB thick, and TH thick at two housings, which step out at 45 degrees. Each housing
# has a vent, a small copy of the grille. Between them the wall has a port and two
# studs, and a groove links each vent to the stud nearest to it.
SLOPE, EDGE, ROLL = 0.8, 3.0, -4.6
TB, TH = 24.0, 34.0
def wall_x(y): return W - 46 if y < 0 or y > H else W - max(0.0, 46 - y, y - (H - 46))
def wz(t): return -4.0 - SLOPE * t
def on_wall(t, y, dz=0.0): return (W + t, y, wz(t) + dz)
BACK = [(TB, 46), (TB, 112), (TH, 122), (TH, 418), (TB, 428), (TB, 612), (TH, 622), (TH, 948), (TB, 958), (TB, H - 46)]
def vent_outline(y0, y1): return [(11, y0 + 12), (23, y0), (23, y1 - 6)] + arc(17, y1 - 6, 6, 0, 180, 8)
def trench(pts, r=1.9): return offset(pts, r, closed=False) + offset(pts, -r, closed=False)[::-1]
VENTS = [(150, 390), (650, 920)]
PORT = [(8, 482), (16, 474), (16, 562)] + arc(12, 562, 4, 0, 180, 6)
STUDS = [456, 584]
LINKS = [[(17, 396), (17, 424), (12, 429), (12, 443)], [(12, 597), (12, 611), (17, 616), (17, 646)]]
def wall():
    bm = bmesh.new()
    def vert(t, y, dz=0.0): return bm.verts.new((wall_x(y) + t, -y, wz(t) + dz))
    for ya, yb in ((-20, 0), (0, 46), (H - 46, H), (H, H + 20)):
        bm.faces.new([vert(t, y) for y, t in ((ya, 0), (ya, TB - EDGE), (yb, TB - EDGE), (yb, 0))])
        bm.faces.new([vert(TB - EDGE, ya), vert(TB, ya, ROLL), vert(TB, yb, ROLL), vert(TB - EDGE, yb)])
    inner = [vert(t - EDGE, y) for t, y in BACK]; outer = [vert(t, y, ROLL) for t, y in BACK]
    for i in range(len(BACK) - 1): bm.faces.new((inner[i], outer[i], outer[i + 1], inner[i + 1]))
    loop = [vert(0, 46)] + inner + [vert(0, H - 46)]
    rim = [bm.edges.get((a, b)) or bm.edges.new((a, b)) for a, b in zip(loop, loop[1:] + loop[:1])]
    for pts in [vent_outline(*v) for v in VENTS] + [PORT] + [circle(12, y, 6.2, 20) for y in STUDS] + [trench(q) for q in LINKS]:
        pts = dedupe(pts)
        if sum(a[0]*b[1] - b[0]*a[1] for a, b in zip(pts, pts[1:] + pts[:1])) < 0: pts.reverse()
        T = [vert(t, y) for t, y in offset(pts, 1.2)]
        Mid = [vert(t, y, -1.2) for t, y in pts]
        Bot = [vert(t, y, -8.0) for t, y in pts]
        for i in range(len(pts)):
            j = (i + 1) % len(pts)
            bm.faces.new((T[i], T[j], Mid[j], Mid[i])); bm.faces.new((Mid[i], Mid[j], Bot[j], Bot[i]))
            rim.append(bm.edges.get((T[i], T[j])))
    bmesh.ops.triangle_fill(bm, use_beauty=True, use_dissolve=False, edges=rim)
    bmesh.ops.remove_doubles(bm, verts=bm.verts, dist=0.01)
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    if sum(face.normal.z * face.calc_area() for face in bm.faces) < 0: bmesh.ops.reverse_faces(bm, faces=bm.faces)
    me = bpy.data.meshes.new('wall'); bm.to_mesh(me); bm.free()
    shade(me)
    ob = link(bpy.data.objects.new('wall', me)); me.materials.append(M_PLATE); return ob
def ball(name, t, y, dz, r, mat, squash=1.0):
    me = bpy.data.meshes.new(name); ob = link(bpy.data.objects.new(name, me))
    bm = bmesh.new(); bmesh.ops.create_uvsphere(bm, u_segments=20, v_segments=10, radius=r); bm.to_mesh(me); bm.free()
    for poly in me.polygons: poly.use_smooth = True
    x, y, z = on_wall(t, y, dz); ob.location = (x, -y, z); ob.scale = (1, 1, squash); ob.rotation_euler = (0, math.atan(SLOPE), 0)
    me.materials.append(mat)
wall()
for n, (ta, tb, ya, yb) in enumerate(((4, 28, 134, 404), (2, 20, 404, 636), (4, 28, 636, 936))):
    me = bpy.data.meshes.new(f'wallfloor{n}')
    me.from_pydata([(x, -y, z) for x, y, z in (on_wall(t, y, -5.5) for t, y in ((ta, ya), (tb, ya), (tb, yb), (ta, yb)))], [], [(3, 2, 1, 0)])
    link(bpy.data.objects.new(f'wallfloor{n}', me)); me.materials.append(M_DARK)
for n, (y0, y1) in enumerate(VENTS):
    tube(f'cordvent{n}', [on_wall(t, y, -1.6) for t, y in offset(vent_outline(y0, y1), -0.6)], 0.0, 1.3, M_CORD)
    vy = y0 + 8
    while vy < y1 - 2:
        t0 = 13.6 + max(0.0, y0 + 12 - vy - 1.6); t1 = 20.4
        if vy > y1 - 8: t0 += 1.2; t1 -= 1.2
        tube(f'ventrib{n}_{int(vy)}', [on_wall(t, vy, -3.0) for t in (t0, t1)], 0.0, 1.9, M_SLAT, closed=False)
        for t in (t0, t1): ball('ventcap', t, vy, -3.0, 1.9, M_SLAT)
        vy += 6.2
tube('cordport', [on_wall(t, y, -1.6) for t, y in offset(PORT, -0.5)], 0.0, 1.1, M_CORD)
for n, y in enumerate((489, 505, 521, 537)): tube(f'pin{n}', [on_wall(12, y, -3.2), on_wall(12, y + 10, -3.2)], 0.0, 1.5, M_KEY, closed=False)
for n, y in enumerate(STUDS):
    tube(f'cordstud{n}', [on_wall(t, yy, -1.5) for t, yy in circle(12, y, 5.4, 20)], 0.0, 0.9, M_CORD)
    ball(f'stud{n}', 12, y, -2.6, 4.3, M_DOME, 0.5)
for n, q in enumerate(LINKS): tube(f'cordlink_w{n}', [on_wall(t, y, -2.2) for t, y in q], 0.0, 1.3, M_CORD, closed=False)
band = solid('band', [BAND, ring(0)], 6.5, 6.5, M_PLATE, depth=10)
# upper left: the blade, a sunken field cut in it, and in the field a lower blade with three slots
solid('up', [UP, offset(UP, -8)], 3.5, 3.5, M_PLATE)
flat('upfloor', offset(UP, -5), 0.06, M_FLOOR)
solid('upbar', [offset(UP, -11.5)] + [slot(28, y, 34, y + 4.4) for y in (246, 262, 278)], 2.4, 2.2, M_PLATE, hb=1.2)
# lower left: a pad in the upper field, and in the lower field three ribs that lengthen with the sweep
for i, q in enumerate(LOW): plane(f'low{i}', min(p[0] for p in q) - 8, min(p[1] for p in q) - 8, max(p[0] for p in q) + 8, max(p[1] for p in q) + 8, -4.0, M_FLOOR)
solid('lowpad', [[(27.7, 876), (LR - 13.7, 876), (LR - 8, 881.7), (LR - 8, 928)] + arc((LR + 14) / 2, 933.25, 8.75, 323.13, 216.87, 8) + [(22, 928), (22, 881.7)]], -1.4, 2.6, M_PLATE)
for i, y in enumerate((972, 992, 1012)): solid(f'rib{i}', [slot(23, y, sweep(y + 6) - 11, y + 12)], -1.2, 2.4, M_PLATE)
# along the bottom: each panel has a long slot, cut at one end and round at the other
SLOTS = [[(52, 1060.5)] + arc(398 + SH, 1063.5, 3, -90, 90, 6) + [(46, 1066.5)], arc(840 + SH, 1063.5, 3, 90, 270, 6) + [(1072 + SH, 1060.5), (1078 + SH, 1066.5)]]
for i, q in enumerate(FOOT):
    solid(f'foot{i}', [q, SLOTS[i]], 3.2, 3.0, M_PLATE)
    plane(f'footfloor{i}', (40, 834 + SH)[i], 1053, (406 + SH, 1084 + SH)[i], 1075, 0.06, M_FLOOR)
# floors under the holes
plane('pocketfloor', -60, 300, 120, 740, -10.0, M_DARK)
plane('keyfloor', kx-6, ky-6, kx+kw+6, ky+kh+6, -4.0, M_DARK)
for i, (x, y, r) in enumerate(DOMES): plane(f'socket{i}', x-r-9, y-r-9, x+r+9, y+r+9, -4.0, M_DARK)
plane('glass', X0-4, Y0-4, X1+4, Y1+4, 0.4, M_GLASS)
# grooves: channels carved into the metal, each with a thin cord lying at its bottom.
# The two long ones run round the band and round the screen. The others follow the
# sub-panels' outlines and link the panels, the boss and the band to one another.
groove([plate, band], offset(BAND, 4.4), -1.2, 4.7)
tube('cordband', offset(BAND, 4.4), -3.4, 2.4, M_CORD)
groove([band], ring(15.5), 5.4, 4.1)
tube('cordscreen', ring(15.5), 3.4, 2.0, M_CORD)
gx = bx0 - 4.4                                   # the band groove's x on the straight left side
dx, dy, dr = DOMES[0]; dq = dr + 16             # how far over and under the boss its two grooves run
SMALL = [
  ([(8, -8), (8, UB + 3), (gx + 12, UB + 3 + (gx + 4) * GS)], False),                   # down the blade's left side, along its point, into the band
  ([(-8, dy - dq), (dx + 18, dy - dq), (gx + 12, dy - dq + gx + 12 - dx - 18)], False),   # over the boss, then at 45 degrees into the band
  ([(-8, dy + dq), (dx + 18, dy + dq), (gx + 12, dy + dq - (gx + 12 - dx - 18))], False), # under the boss, the same
  ([(dx, dy + dq), (dx, 872)], False),                                               # from under the boss into the upper sunken field
]
for i, (pts, closed) in enumerate(SMALL):
    groove([plate], pts, -1.0, 3.9, closed)
    tube(f'cordsmall{i}', pts, -2.9, 2.0, M_CORD, closed)
# two short grooves cross the band at its right corners, from the screen's groove down to the band's
k = math.sqrt(0.5)
for i, cy in enumerate((Y0 + R, Y1 - R)):
    sgn = -1 if i == 0 else 1; cx = X1 - R
    link3 = [(cx + rad*k, cy + sgn*rad*k, z) for rad, z in ((R + 15.5, 5.4), (R + 41, 5.2), (R + 54, -1.2))]
    groove([plate, band], link3, 0.0, 3.9, False)
    tube(f'cordlink{i}', link3, -1.9, 2.0, M_CORD, False)
tube('cordpocket', offset(POCKET_EDGE, -1.0, closed=False), -3.4, 3.2, M_CORD, closed=False)
for i, (x, y, r) in enumerate(DOMES): tube(f'corddome{i}', circle(x, y, r + 2.6), -3.0, 2.2 if r > 20 else 1.5, M_CORD)
# grille ribs: each stops short of the grille's cord and ends in a round cap
def pocket_x(y):
    xs = [x1 + (y - y1) / (y2 - y1) * (x2 - x1) for (x1, y1), (x2, y2) in zip(POCKET_EDGE, POCKET_EDGE[1:]) if y1 != y2 and (y1 - y) * (y2 - y) <= 0]
    return max(xs) if xs else -100
y = GY - 3 * GR + 14; i = 0
while y < GY + GR - 12:
    end = min(pocket_x(y), pocket_x(y + 3.5), pocket_x(y + 7)) - 7
    if end > 3:
        tube(f'slat{i}', [(-30, y + 3.5), (end, y + 3.5)], -6.2, 3.4, M_SLAT, closed=False)
        me = bpy.data.meshes.new(f'slatcap{i}'); cap = link(bpy.data.objects.new(f'slatcap{i}', me))
        bm = bmesh.new(); bmesh.ops.create_uvsphere(bm, u_segments=24, v_segments=12, radius=3.4); bm.to_mesh(me); bm.free()
        for poly in me.polygons: poly.use_smooth = True
        cap.location = (end, -(y + 3.5), -6.2); me.materials.append(M_SLAT)
    y += 11; i += 1
# keys
n = 11; gw = (kw - 6) / n
for i in range(n):
    x = kx + 4 + i*gw; solid(f'key{i}', [[(x, ky+4), (x+gw-4, ky+4), (x+gw-4, ky+kh-4), (x, ky+kh-4)]], -0.8, 1.6, M_KEY, depth=3)
# bosses
for i, (x, y, r) in enumerate(DOMES):
    me = bpy.data.meshes.new(f'dome{i}'); ob = link(bpy.data.objects.new(f'dome{i}', me))
    import bmesh
    bm = bmesh.new(); bmesh.ops.create_uvsphere(bm, u_segments=64, v_segments=32, radius=r); bm.to_mesh(me); bm.free()
    for poly in me.polygons: poly.use_smooth = True
    ob.scale = (1, 1, 0.5); ob.location = (x, -y, -4.0); me.materials.append(M_DOME)

# ---------- light, camera, render ----------
world = bpy.data.worlds.new('w'); scene.world = world; world.use_nodes = True
nt = world.node_tree; nt.nodes.clear()
o = nt.nodes.new('ShaderNodeOutputWorld'); bg = nt.nodes.new('ShaderNodeBackground'); nt.links.new(bg.outputs[0], o.inputs[0])
tc = nt.nodes.new('ShaderNodeTexCoord')
KEY = Vector((-0.55, 0.62, 0.56)).normalized()
d = nt.nodes.new('ShaderNodeVectorMath'); d.operation = 'DOT_PRODUCT'; nt.links.new(tc.outputs['Generated'], d.inputs[0]); d.inputs[1].default_value = KEY
ramp = nt.nodes.new('ShaderNodeValToRGB'); nt.links.new(d.outputs['Value'], ramp.inputs[0])
e = ramp.color_ramp.elements; e[0].position = 0.0; e[0].color = (0.012, 0.012, 0.014, 1); e[1].position = 1.0; e[1].color = (*[c*3.2 for c in PAL['sky']], 1)
mid = ramp.color_ramp.elements.new(0.45); mid.color = (0.15, 0.145, 0.14, 1)
lo = ramp.color_ramp.elements.new(0.15); lo.color = (0.03, 0.03, 0.035, 1)
nt.links.new(ramp.outputs['Color'], bg.inputs['Color']); bg.inputs['Strength'].default_value = 1.0
sun = bpy.data.lights.new('sun', 'SUN'); sun.energy = 2.4; sun.angle = math.radians(14); sun.color = PAL['sky']
so = link(bpy.data.objects.new('sun', sun)); so.rotation_euler = KEY.to_track_quat('Z', 'Y').to_euler()
cam = bpy.data.cameras.new('cam'); cam.type = 'ORTHO'; cam.ortho_scale = max(RW, H); cam.clip_end = 2000
co = link(bpy.data.objects.new('cam', cam)); co.location = (RW/2, -H/2, 600); scene.camera = co
scene.render.engine = 'CYCLES'; scene.cycles.samples = SPP; scene.cycles.use_denoising = False
try:
    prefs = bpy.context.preferences.addons['cycles'].preferences; prefs.compute_device_type = 'METAL'; prefs.get_devices()
    for dv in prefs.devices: dv.use = True
    scene.cycles.device = 'GPU'
except Exception as ex: print('cpu render', ex)
scene.render.resolution_x = RW; scene.render.resolution_y = H; scene.render.resolution_percentage = PCT
scene.render.film_transparent = True
scene.view_settings.view_transform = 'Standard'; scene.view_settings.look = 'None'
scene.render.image_settings.file_format = 'PNG'; scene.render.image_settings.color_mode = 'RGBA'
scene.render.filepath = OUTPNG
if '--save' in argv: bpy.ops.wm.save_as_mainfile(filepath=OUTPNG.replace('.png', '.blend'))
bpy.ops.render.render(write_still=True)
