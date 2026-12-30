"""Checks a hairstyle on a head for the faults that hair had before. Run it after every build, before anybody looks at a picture.

    python check.py STYLE_FOLDER [--head HEAD.glb] [--sheet SHEET.png]

Without `--head` the style sits on the plain base head, which takes 5 seconds and needs no packing. `HEAD.glb` is a file that `build_head.py` packs. The check
measures these things and ends with an error when one fails.

1. No hair cuts through a metal band that moves with it.
2. The painted scalp has no holes.
3. No spot of the scalp shows, neither at rest nor when the head bends and turns. The skin of the nape follows the neck, so hair that follows only the head
   sinks into it.
4. The style has no more triangles than its budget.

The sheet shows the worst view of each pose. Scalp that shows is red there.
"""
import argparse
import json
import struct
import sys
from pathlib import Path

import cv2
import numpy as np
from scipy.spatial import cKDTree

KINDS = {5121: '<u1', 5123: '<u2', 5125: '<u4', 5126: '<f4'}
WIDE = {'SCALAR': 1, 'VEC2': 2, 'VEC3': 3, 'VEC4': 4, 'MAT4': 16}
NECK = ['necklwr_g', 'neck_g', 'head_g']  # each takes a third of a turn
# The turns of the head in degrees: down, to her left, and toward her left shoulder.
POSES = {'at rest': (0, 0, 0), 'down': (22, 0, 0), 'up': (-20, 0, 0), 'left': (0, 50, 0), 'right': (0, -50, 0), 'to the shoulder': (0, 0, 16), 'down and left': (18, 35, 0), 'down and right': (18, -35, 0)}
PIXEL, SIZE = .7, 440  # millimetres, and pixels across
INSIDE = 6.  # millimetres from the edge of the painted scalp
MOST_BARE = 12.  # square millimetres of scalp in one view, in spots wider than 3.5 mm
MOST_TRIANGLES = 15000


def load(path):
    """The parts of the head by name, each with its points in millimetres, texture coordinates, triangles, and shares of the bones. The places of the neck's bones come with them."""
    raw = Path(path).read_bytes()
    size = struct.unpack('<I', raw[12:16])[0]
    g, data = json.loads(raw[20:20+size]), raw[28+size:]

    def read(i):
        a = g['accessors'][i]
        view = g['bufferViews'][a['bufferView']]
        kind, k = np.dtype(KINDS[a['componentType']]), WIDE[a['type']]
        at, step = view.get('byteOffset', 0)+a.get('byteOffset', 0), view.get('byteStride') or k*kind.itemsize
        rows = np.lib.stride_tricks.as_strided(np.frombuffer(data, 'u1', offset=at)[:step*(a['count']-1)+k*kind.itemsize], (a['count'], k*kind.itemsize), (step, 1))
        out = np.ascontiguousarray(rows).view(kind).reshape(a['count'], k)
        return out/np.iinfo(kind).max if a.get('normalized') else out

    parents = {kid: i for i, n in enumerate(g['nodes']) for kid in n.get('children', [])}

    def world(i):
        n = g['nodes'][i]
        x, y, z, w = n.get('rotation', [0, 0, 0, 1])
        m = np.eye(4)
        m[:3, :3] = [[1-2*(y*y+z*z), 2*(x*y-z*w), 2*(x*z+y*w)], [2*(x*y+z*w), 1-2*(x*x+z*z), 2*(y*z-x*w)], [2*(x*z-y*w), 2*(y*z+x*w), 1-2*(x*x+y*y)]]
        m[:3, 3] = n.get('translation', [0, 0, 0])
        return world(parents[i])@m if i in parents else m

    names = [n.get('name', '').lower() for n in g['nodes']]
    pivots = np.array([world(names.index(n))[:3, 3] for n in NECK])*1000
    parts = {}
    for n in g['nodes']:
        if 'mesh' not in n or 'skin' not in n:
            continue
        a = g['meshes'][n['mesh']]['primitives'][0]
        joints, w = read(a['attributes']['JOINTS_0']).astype(int), read(a['attributes']['WEIGHTS_0']).astype(float)
        bones = [names[j] for j in g['skins'][n['skin']]['joints']]
        # The bones of the face hang under the head.
        column = np.array([NECK.index(b) if b in NECK else 2 for b in bones])
        share = np.zeros((len(w), 3))
        for k in range(4):
            np.add.at(share, (np.arange(len(w)), column[joints[:, k]]), w[:, k])
        parts[n['name']] = dict(v=read(a['attributes']['POSITION']).astype(float)*1000, uv=read(a['attributes']['TEXCOORD_0']).astype(float), f=read(a['indices']).reshape(-1, 3).astype(int), share=share)
    return parts, pivots


def fitted(style):
    """The same as `load` for a style on the plain base head of its gender. Nothing is packed and nothing is written."""
    sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
    import build_head as b

    b.c.KEEP = False
    h = b.Head(json.loads((style/'hair.json').read_text(encoding='utf8'))['gender'])
    weights = b.point_weights(h)
    face = [(p, weights[p.source]) for p in h.parts.build(h.full, h.eyes, h.scale, h.ring, h.ring_n, h.prefix) if p.name in ('hd_face', 'hd_eyes')]
    hook = b.model_axes(h.join.body['bones']['necklwr_g'])
    top = b.model_axes(h.join.body['bones']['head_g'])-hook
    parts = {}
    for p, w in face+b.hair_parts(h, style, h.prefix, weights=weights):
        parts[p.name] = dict(v=(b.model_axes(p.v)-hook)*1000, uv=np.c_[p.uv[:, 0], 1-p.uv[:, 1]], f=np.asarray(p.f), share=np.c_[w[:, :2], w[:, 2:].sum(1)])
    return parts, np.array([0*top, .45*top, top])*1000


def crossing(p0, p1, t):
    """Which of the lines from `p0` to `p1` go through the triangles `t`, one by one."""
    d, a, e1, e2 = p1-p0, t[:, 0], t[:, 1]-t[:, 0], t[:, 2]-t[:, 0]
    h = np.cross(d, e2)
    det = (e1*h).sum(1)
    ok = abs(det) > 1e-9
    inv = np.where(ok, 1/np.where(ok, det, 1), 0)
    s = p0-a
    u, q = (s*h).sum(1)*inv, np.cross(s, e1)
    v, k = (d*q).sum(1)*inv, (e2*q).sum(1)*inv
    return ok & (u >= 0) & (v >= 0) & (u+v <= 1) & (k >= 0) & (k <= 1)


def cuts(hair, metal):
    """How many of the triangles `hair` cut one of the triangles `metal`."""
    if not len(metal) or not len(hair):
        return 0
    mm, hm = metal.mean(1), hair.mean(1)
    reach = np.linalg.norm(hair-hm[:, None], axis=2).max(1)+np.linalg.norm(metal-mm[:, None], axis=2).max()
    near = cKDTree(mm).query_ball_point(hm, reach)
    i = np.repeat(np.arange(len(hair)), [len(n) for n in near])
    j = np.concatenate([np.array(n, int) for n in near])
    bad = np.zeros(len(i), bool)
    for k in range(3):
        bad |= crossing(hair[i, k], hair[i, (k+1) % 3], metal[j]) | crossing(metal[j, k], metal[j, (k+1) % 3], hair[i])
    return len(np.unique(i[bad]))


def sockets(p, parts):
    """Which of the points `p` lie in or around an eye."""
    v = parts['hd_eyes']['v']
    return np.min([np.linalg.norm(p-v[v[:, 0]*side > 0].mean(0), axis=1) for side in (-1, 1)], axis=0) < 24


def holes(parts, paint):
    """The area of bare skin with painted scalp on all sides, in square millimetres."""
    face = parts['hd_face']
    t = face['v'][face['f']]
    area = .5*np.linalg.norm(np.cross(t[:, 1]-t[:, 0], t[:, 2]-t[:, 0]), axis=1)
    i = np.repeat(np.arange(len(t)), np.maximum(np.ceil(area/1.5).astype(int), 1))
    rng = np.random.default_rng(0)
    w = rng.dirichlet([1, 1, 1], len(i))
    p, uv = (t[i]*w[..., None]).sum(1), (face['uv'][face['f']][i]*w[..., None]).sum(1)
    dark = np.where(sockets(t.mean(1), parts)[i], 1, paint(uv))
    size = (area/np.bincount(i, minlength=len(t)))[i]
    close = cKDTree(p[dark > .7])
    out = np.zeros(len(p), bool)
    ids = np.flatnonzero((dark < .35) & (abs(p[:, 0]) < 70))  # The skin behind an ear is bare.
    for k, near in zip(ids, close.query_ball_point(p[ids], 11)):
        if len(near) < 12:
            continue
        d = p[dark > .7][near]-p[k]
        # The painted places around it leave no wide gap when their directions are sorted by angle.
        _, _, axes = np.linalg.svd(d-d.mean(0), full_matrices=False)
        a = np.sort(np.arctan2(d@axes[1], d@axes[0]))
        out[k] = np.diff(np.r_[a, a[0]+2*np.pi]).max() < np.radians(130)
    # Single places on a seam of the picture or on the edge of an ear are no hole.
    if out.any():
        around = cKDTree(p).query_ball_point(p[out], 4)
        out[np.flatnonzero(out)[[out[n].mean() < .45 for n in around]]] = False
    return size[out].sum()


def turned(part, pivots, angles, hair):
    """The points of a part when the neck and the head turn by `angles`."""
    down, left, side = np.radians(angles)/3
    # The head looks along -z in the file.
    cx, sx, cy, sy, cz, sz = np.cos(-down), np.sin(-down), np.cos(left), np.sin(left), np.cos(side), np.sin(side)
    r = np.array([[cy, 0, sy], [0, 1, 0], [-sy, 0, cy]])@np.array([[1, 0, 0], [0, cx, -sx], [0, sx, cx]])@np.array([[cz, -sz, 0], [sz, cz, 0], [0, 0, 1]])
    share, move, out = part['share'].copy(), np.eye(4), np.zeros_like(part['v'])
    if hair:
        # The strands carry this share in the game. Here they hang as at rest, so the bones of the head carry them.
        share[:, 1] = 0
        share /= np.maximum(share.sum(1, keepdims=True), 1e-9)
        share[share.sum(1) < .5] = [0, 0, 1]
    for k in range(3):
        m = np.eye(4)
        m[:3, :3], m[:3, 3] = r, pivots[k]-r@pivots[k]
        move = move@m
        out += share[:, k:k+1]*(part['v']@move[:3, :3].T+move[:3, 3])
    return out


def bare(parts, pivots, hair_picture, paint):
    """For each pose the largest area of scalp that shows in one view, that view's direction, and its picture."""
    import torch
    import torch.nn.functional as F

    from fewer import looks

    dev = 'cuda' if torch.cuda.is_available() else 'cpu'
    rng = np.random.default_rng(0)
    points = []
    for name, p in parts.items():
        kind = 3 if name in ('hd_face', 'hd_eyes') else 2 if 'metal' in name or 'gold' in name else 1
        if not name.startswith(('hd_face', 'hd_eyes', 'hd_hair', 'hd_loose', 'hd_gold', 'hd_tress')) or name == 'hd_loose':
            continue
        t = p['v'][p['f']]
        area = .5*np.linalg.norm(np.cross(t[:, 1]-t[:, 0], t[:, 2]-t[:, 0]), axis=1)
        i = np.repeat(np.arange(len(t)), np.maximum(np.ceil(area/.1).astype(int), 3))
        w = rng.dirichlet([1, 1, 1], len(i))
        uv = (p['uv'][p['f']][i]*w[..., None]).sum(1)
        if kind == 1:
            ok = hair_picture(uv) > .43
            i, w = i[ok], w[ok]
        shade = np.full(len(i), kind if kind < 3 else 0)
        if name == 'hd_face':
            # The edge of the hairline may show, so only scalp with dark scalp around it counts.
            p3, dark = (t[i]*w[..., None]).sum(1), paint(uv)
            shade[(dark > .8) & (cKDTree(p3[dark < .5]).query(p3, workers=4)[0] > INSIDE)] = 3
        points.append((p, kind, *(torch.tensor(x, device=dev) for x in (p['f'][i], w.astype(np.float32), shade))))
    ways = looks(26, -25.)
    ways = ways*[1, 1, -1]
    out = {}
    for pose, angles in POSES.items():
        placed = [turned(p, pivots, angles, kind < 3) for p, kind, *_ in points]
        q = torch.cat([(torch.tensor(v, device=dev, dtype=torch.float32)[f]*w[..., None]).sum(1) for v, (_, _, f, w, _) in zip(placed, points)])
        kinds = torch.cat([s for *_, s in points])
        middle = torch.tensor(placed[0].mean(0)+[0, 40, 0], device=dev, dtype=torch.float32)
        worst = (-1., None, None)
        for d in ways:
            r = np.cross([0, 1, 0], d)
            r /= np.linalg.norm(r)
            s = (q-middle)@torch.tensor(np.stack([r, np.cross(d, r), d]), device=dev, dtype=torch.float32).T
            x, y = (s[:, 0]/PIXEL+SIZE/2).long(), (SIZE/2-s[:, 1]/PIXEL).long()
            ok = (x >= 0) & (x < SIZE) & (y >= 0) & (y < SIZE)
            front = torch.full((SIZE*SIZE,), -1, device=dev, dtype=torch.int64).scatter_reduce_(0, (y*SIZE+x)[ok], (((s[:, 2]+800)*20).long()*4+kinds)[ok], 'amax')
            seen = torch.where(front < 0, -1, front % 4).reshape(SIZE, SIZE)
            skin = (seen == 3).float()[None, None]
            area = float((F.avg_pool2d(skin, 5, 1, 2) > .75).sum())*PIXEL**2
            if area > worst[0]:
                worst = (area, np.degrees([np.arctan2(d[0], -d[2]), np.arcsin(d[1])]).round(), seen.cpu().numpy())
        out[pose] = worst
    return out


def main(style, head=None, sheet=None):
    style = Path(style)
    parts, pivots = load(head) if head else fitted(style)
    picture = cv2.imread(str(style/'hair.png'), cv2.IMREAD_UNCHANGED)[..., 3]
    scalp = cv2.imread(str(style/'scalp_hair.png'), cv2.IMREAD_GRAYSCALE)
    look = lambda image: lambda uv: image[(uv[:, 1]*len(image)).astype(int) % len(image), (uv[:, 0]*len(image)).astype(int) % len(image)]/255.  # noqa: E731
    hair = {n: p for n, p in parts.items() if n.startswith(('hd_hair', 'hd_loose', 'hd_gold', 'hd_tress'))}
    faults = []

    def say(text, bad):
        print(('FAULT  ' if bad else 'ok     ')+text)
        if bad:
            faults.append(text)

    count = sum(len(p['f']) for p in hair.values())
    say(f'{count} triangles, at most {MOST_TRIANGLES}', count > MOST_TRIANGLES)
    metal = [p['v'][p['f']] for n, p in hair.items() if n == 'hd_tress_metal']
    strands = [p['v'][p['f']] for n, p in hair.items() if n not in ('hd_tress_metal', 'hd_gold')]
    cut = cuts(np.concatenate(strands), np.concatenate(metal)) if metal else 0
    say(f'{cut} hair triangles cut a metal band', cut > 0)
    hole = holes(parts, look(scalp))
    say(f'{hole:.0f} mm2 of holes in the painted scalp', hole > 40)
    shown = bare(parts, pivots, look(picture), look(scalp))
    for pose, (area, way, _) in shown.items():
        say(f'{area:.0f} mm2 of scalp show with the head {pose}, seen from {way[0]:.0f} degrees around her and {way[1]:.0f} degrees above', area > MOST_BARE)
    if sheet:
        colours = np.array([[60, 60, 60], [150, 175, 205], [70, 100, 130], [0, 200, 230], [40, 40, 255]], np.uint8)
        rows = [colours[seen+1] for *_, seen in shown.values()]
        rows += [np.zeros_like(rows[0])]*(-len(rows) % 4)
        cv2.imwrite(str(sheet), np.vstack([np.hstack(rows[k:k+4]) for k in range(0, len(rows), 4)]))
    return faults


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument('style')
    parser.add_argument('--head')
    parser.add_argument('--sheet')
    args = parser.parse_args()
    sys.exit(1 if main(args.style, args.head, args.sheet) else 0)
