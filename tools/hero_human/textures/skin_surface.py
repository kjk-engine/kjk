"""Sample the GNM skin and the body's neck ring in millimetres."""
import sys
from pathlib import Path

import cv2
import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import common as c
from neck import NeckJoin

SIZE = 4096


def pixels(uv):
    return uv * [SIZE, -SIZE] + [-0.5, SIZE - 0.5]


def neck_colour(gender, body, painted=True):
    # The body exporter keeps glTF texture coordinates, with the origin at the top.
    lod = np.load(c.WORK / "mhr_v122/lod1.npz")
    uv = lod["texcoords"][lod["texcoord_faces"]]
    folder = gender + ("_v3_low_back" if gender == "female" else "_v3")
    path = c.V2 / "skin_4k" / folder / f"{gender}_albedo_4k.png"
    new = c.HERO / "textures" / c.PREFIX[gender] / "body_color.png"
    if painted and new.is_file():
        path = new
    img = cv2.imread(str(path))
    edges = {}
    loop = body["loop"]
    for f, t in zip(body["f"][~body["head_faces"]], uv[~body["head_faces"]]):
        for i in range(3):
            edges[f[i], f[i-1]] = (t[i], t[i-1])
    points = []
    for a, b in zip(loop, np.roll(loop, -1)):
        lo, hi = edges[a, b] if (a, b) in edges else edges[b, a][::-1]
        points.append(np.linspace(lo, hi, 40, endpoint=False))
    points = np.float32(points) * SIZE - .5
    rgb = cv2.remap(img, points, None, cv2.INTER_LINEAR)[:, :, ::-1].copy().reshape(-1, 3)
    print("Neck source", path, rgb.mean(0), rgb.std(0), flush=True)
    return rgb.astype("f")


class Surface:
    def __init__(self, gender, guides):
        shape = np.load(guides / "shape.npz")
        join = NeckJoin(gender, np.load(c.HERO / f"base_{gender}.npz")["placed"])
        g = c.gnm()
        q = join.quads
        if not np.array_equal(q, shape["quads"][:len(q)]):
            raise ValueError("The guide needs the GNM v4 topology for this body.")
        uv = shape["uvs"][:len(q)]
        if not np.allclose(uv, join.uvs):
            raise ValueError("The guide needs the original GNM v4 UV layout.")
        v = shape["v"] * 1000
        ring = join.body["v"][join.loop] * 1000
        self.body = join.body
        self.rgb = neck_colour(gender, join.body)
        self.eye = v[g.group("eyes"), 1].mean()
        self.mouth = v[12280, 1]
        idx = np.r_[join.cut, len(v) + np.arange(len(ring))]
        strip = idx[join.strip]
        f = np.concatenate([q[:, [0,1,2]], q[:, [0,2,3]], strip])
        xy = pixels(np.concatenate([uv[:, [0,1,2]], uv[:, [0,2,3]], join.strip_uv]))
        # Invert the local UV basis once per triangle. The tangent lengths set the scale of the normals.
        inv = np.linalg.inv(xy[:, 1:] - xy[:, :1])
        self.origin = xy[:, 0].astype("f")
        self.inv = inv.astype("f")
        pos = np.concatenate([v, ring])
        delta = inv @ (pos[f[:, 1:]] - pos[f[:, :1]])
        tu, tv = delta[:, 0], delta[:, 1]
        length = np.linalg.norm(tu, axis=1)
        shear = (tu*tv).sum(1) / length**2
        height = np.linalg.norm(tv - tu*shear[:, None], axis=1)
        self.metric = np.float32([1/length, 1/height, shear]).T
        cent = pos[f].mean(1)
        cheek = (abs(abs(cent[:, 0])-36)<15) & (abs(cent[:, 1]-self.eye+28)<15) & (cent[:, 2]>88)
        density = 10 / np.sqrt(length[cheek]*height[cheek])
        self.density = np.percentile(density, [10, 50, 90])
        print("Cheek pixels/cm, p10, median and p90", self.density, flush=True)
        tri = np.full((SIZE, SIZE), -1, np.int32)
        # Re-evaluate the shared pixels at the edges with barycentric coordinates.
        for k, poly in enumerate(np.int32(np.rint(xy * 16))):
            cv2.fillConvexPoly(tri, poly, k, shift=4)
        self.tri = tri
        flags = [np.r_[g.group(n), np.zeros(len(ring))] for n in
                 ("ears", "upper_lip", "lower_lip", "skin_exterior", "eye_sockets", "mouth_sock")]
        self.data = np.column_stack([pos, *flags])[f].astype("f")
        self.ring_xyz = ring
        self.ring_uv = np.vstack([xy[-len(strip):][strip == i][0] for i in idx[len(join.cut):]])
        self.centre = ring.mean(0)
        self.angles = np.arctan2(ring[:,0]-self.centre[0], ring[:,2]-self.centre[2])
        self.lash = np.array([pixels(uv[q==i][0]) for i in
                              [566,605,1274,1275,1276,1156,1157,1158,1159,1160,1168,1171,1167,1293,1294,1297]])

    def sample(self, rows):
        k = self.tri[rows]
        y, x = np.mgrid[rows, :SIZE].astype("f")
        delta = np.stack([x,y], -1) - self.origin[k]
        bc = np.einsum("...i,...ij->...j", delta, self.inv[k])
        a = self.data[k]
        return (a[:,:,0] + np.einsum("...i,...ij->...j", bc, a[:,:,1:]-a[:,:,:1])).transpose(2,0,1)

    def collar(self, x, y, z):
        angle = np.arctan2(x-self.centre[0], z-self.centre[2])
        heights = np.interp(angle, self.angles, self.ring_xyz[:,1], period=2*np.pi)
        # Follow the same direction around the two neck rings, including the cut at the back.
        turns = np.unwrap(np.r_[self.angles, self.angles[0]])
        phase = np.linspace(0, len(self.rgb), len(turns))
        if turns[-1] < turns[0]:
            turns, phase = turns[::-1], phase[::-1]
        t = np.interp((angle-turns[0])%(2*np.pi)+turns[0], turns, phase).astype("f")
        dist = (y-heights).astype("f")
        return dist, t

    def audit(self, image):
        p = np.linspace(self.ring_uv, np.roll(self.ring_uv, -1, axis=0), 40, endpoint=False, axis=1)
        valid = np.linalg.norm(p[:,0]-p[:,-1], axis=1)<SIZE/4
        got = cv2.remap(image, np.float32(p), None, cv2.INTER_LINEAR)[valid].reshape(-1, 3)
        ref = self.rgb.reshape(len(p), -1, 3)[valid].reshape(-1,3)
        return {"body_mean":ref.mean(0).tolist(), "head_mean":got.mean(0).tolist(),
                "body_std":ref.std(0).tolist(), "head_std":got.std(0).tolist(),
                "mean_absolute_difference":np.abs(got-ref).mean(0).tolist(),
                "cheek_px_per_cm_p10_median_p90":self.density.tolist()}
