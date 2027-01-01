"""Paints the skin of the bodies: `python body_skin.py [female male]`. The results are `body_color.png`, `body_rm.png` and `body_normal.png`.

The approved relief of the bodies stays as it is, except around the neck. This script replaces the flat colour with skin that has pigment and blood in it.
All fields are functions of the place on the body in metres, so they run across the seams of the texture without a break.
"""
from __future__ import annotations

import sys
from pathlib import Path

import cv2
import numpy as np
from PIL import Image
from scipy.ndimage import distance_transform_edt, map_coordinates
from scipy.spatial import cKDTree

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import common as c  # noqa: E402

sys.path.append(str(c.REPO / "tools/mpfb_mannequin"))
import skin_green  # noqa: E402

SIZE = 4096
Image.MAX_IMAGE_PIXELS = None
SOURCE = {"female": ("female_v3_low_back", "female"), "male": ("male_v3", "male")}
# The colour between the neck and the forehead of the painted faces.
TONE = {"female": (204, 160, 141), "male": (194, 148, 128)}
# How strongly pigment, blood and the blue of veins take away red, green and blue light.
PIGMENT, BLOOD, VEIN = np.array([0.34, 0.62, 0.95]), np.array([0.10, 0.92, 0.72]), np.array([0.62, 0.30, 0.12])


def linear(a):
    a = np.asarray(a, np.float32) / 255
    return np.where(a <= 0.04045, a / 12.92, ((a + 0.055) / 1.055) ** 2.4).astype(np.float32)


def screen(a):
    a = np.clip(a, 0, 1)
    return np.where(a <= 0.0031308, a * 12.92, 1.055 * a ** (1 / 2.4) - 0.055) * 255


class Canvas:
    """Every texel of the body's texture with its place and its direction on the body."""

    def __init__(self, gender: str) -> None:
        b = c.body(gender)
        lod = np.load(c.WORK / "mhr_v122/lod1.npz")
        self.uv = lod["texcoords"][lod["texcoord_faces"]].astype(np.float64)
        self.body, f = b, b["f"]
        xy = self.uv * SIZE - 0.5
        tri = np.full((SIZE, SIZE), -1, np.int32)
        for k, poly in enumerate(np.int32(np.rint(xy * 16))):
            cv2.fillConvexPoly(tri, poly, k, shift=4)
        self.on = tri >= 0
        yy, xx = np.nonzero(self.on)
        k = tri[self.on]
        e = xy[:, 1:] - xy[:, :1]
        det = e[:, 0, 0] * e[:, 1, 1] - e[:, 0, 1] * e[:, 1, 0]
        det = np.where(np.abs(det) < 1e-9, 1e-9, det)
        dx, dy = xx - xy[k, 0, 0], yy - xy[k, 0, 1]
        s = np.clip((dx * e[k, 1, 1] - dy * e[k, 1, 0]) / det[k], 0, 1).astype(np.float32)
        t = np.clip((dy * e[k, 0, 0] - dx * e[k, 0, 1]) / det[k], 0, 1).astype(np.float32)
        r = 1 - s - t

        def put(a):
            a = a.astype(np.float32)[f]
            return np.stack([a[k, 0, i] * r + a[k, 1, i] * s + a[k, 2, i] * t for i in range(3)], 1)

        self.p = put(b["v"])
        self.n = put(b["n"])
        self.n /= np.maximum(np.linalg.norm(self.n, axis=1, keepdims=True), 1e-6)
        self.head = b["head_faces"][k]

    def picture(self, flat: np.ndarray) -> np.ndarray:
        """A picture from one value or colour for each texel. The empty space gets the colour of the nearest skin."""
        out = np.zeros((SIZE, SIZE) + flat.shape[1:], np.float32)
        out[self.on] = flat
        if not hasattr(self, "near"):
            self.near = distance_transform_edt(~self.on, return_distances=False, return_indices=True)
        return out[tuple(self.near)]


def noise(p: np.ndarray, size: float, seed: int, stretch=(1, 1, 1)) -> np.ndarray:
    """Soft noise in space. `size` is the size of its spots in metres."""
    rng = np.random.default_rng(seed)
    g = rng.normal(size=(64, 64, 64)).astype(np.float32)
    q = (p / size * np.asarray(stretch, np.float32) + rng.uniform(0, 64, 3)).T
    a = map_coordinates(g, q, order=1, mode="grid-wrap")
    b = map_coordinates(g, q[[1, 2, 0]] * 1.93 + 11.3, order=1, mode="grid-wrap")
    return (a + 0.5 * b) * 0.95


class Body:
    def __init__(self, canvas: Canvas, gender: str) -> None:
        self.c, self.gender = canvas, gender
        self.p, self.n = canvas.p, canvas.n
        self.j = canvas.body["bones"]

    def near(self, place, size) -> np.ndarray:
        d = np.linalg.norm(self.p - np.asarray(place, np.float32), axis=1)
        return np.exp(-0.5 * (d / size) ** 2)

    def facing(self, way, soft=0.35, start=0.0) -> np.ndarray:
        way = np.asarray(way, np.float32)
        return c.smoothstep(start - soft, start + soft, self.n @ (way / np.linalg.norm(way))).astype(np.float32)

    def fields(self):
        """Pigment, blood and veins, in optical density around the middle tone, and how rough the skin is compared with the middle."""
        p, n, j = self.p, self.n, self.j
        x = np.abs(p[:, 0])
        m = 0.034 * noise(p, 0.070, 1) + 0.026 * noise(p, 0.013, 2) + 0.020 * noise(p, 0.0030, 3)
        h = 0.030 * noise(p, 0.045, 4) + 0.040 * noise(p, 0.012, 5) + 0.040 * noise(p, 0.0042, 6)
        rough = 0.03 * noise(p, 0.02, 7)
        vein = np.zeros(len(p), np.float32)
        for side in "lr":
            here = (p[:, 0] > 0) == (side == "l")
            a = {k[1:-2]: j[k] for k in j if k.startswith(side) and k.endswith("_g")}
            sgn = 1 if side == "l" else -1
            hand, elbow, arm = a["hand"], a["forearm"], a["bicep"]
            # The back of the hand looks up and out while the arms hang at an angle.
            back = np.cross(a["index_b"] - hand, a["pinky_b"] - hand)
            back *= np.sign(back[1]) / np.linalg.norm(back)
            along = (hand - elbow) / np.linalg.norm(hand - elbow)
            reach = (p - hand) @ along.astype(np.float32)
            in_hand = c.smoothstep(-0.015, 0.02, reach) * here * (x > 0.45)
            up = c.smoothstep(-0.35, 0.45, n @ back.astype(np.float32))
            palm = in_hand * c.smoothstep(0.15, 0.6, -(n @ back.astype(np.float32)))
            m += -0.07 * palm + 0.05 * in_hand * up
            h += 0.10 * palm + 0.05 * in_hand * up
            for finger in ("thumb", "index", "middle", "ring", "pinky"):
                for part, size, much in (("b", 0.0095, 0.20), ("d", 0.0065, 0.17), ("t", 0.0065, 0.17)):
                    if f"{finger}_{part}" in a:
                        k = self.near(a[f"{finger}_{part}"], size) * up
                        h += much * k
                        m += 0.10 * k
                ends = [a[f"{finger}_{q}"] for q in ("t", "d") if f"{finger}_{q}" in a]
                tip = max(ends, key=lambda q: np.linalg.norm(q - hand))
                h += 0.16 * self.near(tip + (tip - hand) / np.linalg.norm(tip - hand) * 0.016, 0.011)
            bony = self.near(elbow - along * 0.004 + np.array([0, -0.01, -0.035]), 0.026) * self.facing([0, -0.3, -1])
            h += 0.20 * bony
            m += 0.13 * bony
            rough += 0.10 * bony
            fold = self.near(elbow + np.array([0, 0, 0.04]), 0.030) * self.facing([0, 0.2, 1])
            h += 0.05 * fold
            # The outer side of the arm and the shoulder see more sun than the inner side.
            on_arm = here * c.smoothstep(0.15, 0.24, x) * (p[:, 1] > 0.95)
            outer = self.facing([sgn * 0.7, 0.7, -0.35], 0.7)
            m += on_arm * (0.085 * outer - 0.055 * (1 - outer))
            knee, foot, toe = a["shin"], a["foot"], a["toe"]
            # The kneecap sits above the joint, in the middle of the leg. The joint itself lies nearer to the outer side.
            level = here & (np.abs(p[:, 1] - knee[1] - 0.038) < 0.004)
            middle = (p[level, 0].min() + p[level, 0].max()) / 2
            cap = self.near([middle, knee[1] + 0.034, p[level, 2].max()], 0.031) * self.facing([0, 0, 1])
            h += 0.12 * cap
            m += 0.09 * cap
            rough += 0.07 * cap
            h += 0.05 * self.near(knee + np.array([0, 0, -0.05]), 0.04) * self.facing([0, 0, -1])
            down = here * (p[:, 1] < 0.10)
            sole = down * c.smoothstep(0.35, 0.8, -n[:, 1]) * c.smoothstep(0.035, 0.015, p[:, 1])
            m += -0.08 * sole
            h += 0.12 * sole
            for q, size, much in ((foot + [0, -0.045, -0.045], 0.028, 0.16), (toe + [0, 0.0, 0.055], 0.030, 0.13), (foot + [sgn * 0.035, 0.0, 0.0], 0.016, 0.08), (foot + [-sgn * 0.035, 0.005, 0.0], 0.016, 0.08)):
                h += much * self.near(q, size) * (1 - sole)
            # Thin skin with veins under it: the inner side of the forearm, the back of the hand and the top of the foot.
            thin = here * (0.8 * on_arm * (1 - outer) * c.smoothstep(-0.26, -0.05, reach) * (1 - in_hand) + 0.7 * in_hand * up * c.smoothstep(0.085, 0.05, reach) + 0.6 * down * c.smoothstep(0.1, 0.6, n[:, 1]))
            line = np.abs(noise(p, 0.022, 21 if side == "l" else 22))
            vein += thin * np.exp(-((line / 0.10) ** 2))
            pit = self.near(arm + np.array([0, -0.07, 0.0]), 0.035) * self.facing([sgn * 0.2, -1, 0], 0.5)
            m += 0.09 * pit
            ball = self.near(arm + np.array([sgn * 0.02, 0.05, 0]), 0.055) * self.facing([sgn * 0.5, 1, 0], 0.5)
            m += 0.05 * ball
            h += 0.05 * ball
        chest = self.near(j["neck_g"] + np.array([0, -0.11, 0.08]), 0.065) * self.facing([0, 0.2, 1])
        h += 0.09 * chest
        m += 0.03 * chest
        belly = c.smoothstep(0.98, 1.05, p[:, 1]) * c.smoothstep(1.30, 1.18, p[:, 1]) * (x < 0.2)
        seat = self.near(j["pelvis_g"] + np.array([0, -0.06, -0.10]), 0.11) * self.facing([0, 0, -1])
        m += -0.045 * belly - 0.03 * seat
        h += 0.05 * seat
        between = c.smoothstep(0.045, 0.015, x) * c.smoothstep(0.62, 0.74, p[:, 1]) * (p[:, 1] < 0.92)
        m += 0.10 * between
        # Goose flesh and dry shins make the legs and the arms a little less smooth than the chest.
        rough += 0.03 * c.smoothstep(0.45, 0.35, p[:, 1])
        return m, h, vein, rough

    def spots(self):
        """Freckles on the shoulders and the arms, and a few moles anywhere."""
        rng = np.random.default_rng(17 if self.gender == "female" else 18)
        v, f = self.c.body["v"], self.c.body["f"][~self.c.body["head_faces"]]
        w = np.linalg.norm(np.cross(v[f[:, 1]] - v[f[:, 0]], v[f[:, 2]] - v[f[:, 0]]), axis=1)
        mid, way = v[f].mean(1), self.c.body["n"][f].mean(1)
        sun = c.smoothstep(1.15, 1.42, mid[:, 1]) * (0.25 + 0.75 * c.smoothstep(-0.2, 0.7, way[:, 1])) + 0.25 * (np.abs(mid[:, 0]) > 0.25)
        places, sizes, much = [], [], []
        for count, weight, lo, hi, a, b in ((1500, w * sun, 0.0005, 0.0013, 0.08, 0.26), (55, w, 0.0006, 0.0017, 0.55, 1.15)):
            k = rng.choice(len(f), count, p=weight / weight.sum())
            u = rng.dirichlet([1, 1, 1], count)
            places.append((v[f[k]] * u[..., None]).sum(1))
            sizes.append(rng.uniform(lo, hi, count))
            much.append(rng.uniform(a, b, count))
        places, sizes, much = np.concatenate(places), np.concatenate(sizes), np.concatenate(much)
        d, i = cKDTree(places).query(self.p, distance_upper_bound=0.0035, workers=4)
        hit = np.isfinite(d)
        out = np.zeros(len(self.p), np.float32)
        s = sizes[i[hit]]
        wobble = 1 + 0.25 * noise(self.p[hit], 0.0012, 31)
        out[hit] = much[i[hit]] * c.smoothstep(1.25, 0.55, d[hit] / s * wobble)
        return out


def paint(gender: str) -> None:
    folder, name = SOURCE[gender]
    src = c.V2 / "skin_4k" / folder
    old = np.asarray(Image.open(src / f"{name}_albedo_4k.png").convert("RGB")).astype(np.float32)
    rm = np.asarray(Image.open(src / f"{name}_rm_rgba_4k.png").convert("RGBA")).copy()
    nail = np.asarray(Image.open(c.V2 / "skin_4k" / f"{gender}_v2" / f"{gender}_nail_coat_4k.png").convert("L")).astype(np.float32) / 255
    canvas = Canvas(gender)
    b = Body(canvas, gender)
    m, h, vein, rough = b.fields()
    m += b.spots()
    # The fine grain of the old picture stays, and so do small drawn things such as the navel and the lines of the nails.
    fine = np.log(np.maximum(linear(old), 1e-4))
    fine -= cv2.GaussianBlur(fine, (0, 0), 14)
    fine = np.clip(fine[canvas.on], -0.35, 0.2)
    k = nail[canvas.on]
    m = m * (1 - 0.8 * k) - 0.10 * k
    h = h * (1 - 0.7 * k) + 0.10 * k
    open_ = c.HERO / "textures" / c.PREFIX[gender] / "body_open.png"
    seen = np.asarray(Image.open(open_).resize((SIZE, SIZE), Image.BILINEAR)).astype(np.float32)[canvas.on] / 255 if open_.is_file() else np.ones(len(m), np.float32)
    # Skin that lies on skin is a little redder.
    h += 0.10 * (1 - seen)
    body = ~canvas.head
    m -= np.average(m[body])
    h -= np.average(h[body])
    lin = linear(TONE[gender])[None] * np.exp(-(m[:, None] * PIGMENT + h[:, None] * BLOOD + 0.055 * vein[:, None] * VEIN).astype(np.float32) + fine)
    out = c.HERO / "textures" / c.PREFIX[gender]
    Image.fromarray((np.clip(canvas.picture(screen(lin)), 0, 255) + 0.5).astype(np.uint8)).save(out / "body_color.png", compress_level=3)
    r = rm[..., 0][canvas.on].astype(np.float32) + 255 * rough * (1 - k)
    rm[..., 0] = np.clip(canvas.picture(r), 0, 255)
    rm[..., 2] = np.clip(canvas.picture(rm[..., 2][canvas.on] * (0.35 + 0.65 * seen)), 0, 255)
    Image.fromarray(rm).save(out / "body_rm.png", compress_level=3)
    print(gender, "mean colour", screen(lin[body]).mean(0, dtype=np.float64).round(1), "spread", screen(lin[body]).std(0, dtype=np.float64).round(1), flush=True)


def relief(gender: str) -> None:
    """The body's relief without the hard edges that the old head left around the neck. The fine grain of the skin stays there."""
    folder, name = SOURCE[gender]
    # The engine wants green to point up the picture.
    a = np.asarray(skin_green.turned(gender, c.V2 / "skin_4k" / folder / f"{name}_normal_dx_rgba_4k.png")).copy()
    canvas = Canvas(gender)
    ring = canvas.body["v"][canvas.body["loop"]]
    ring = np.concatenate([ring + (np.roll(ring, -1, 0) - ring) * t for t in np.linspace(0, 1, 8, endpoint=False)])
    far = cKDTree(ring).query(canvas.p, distance_upper_bound=0.12, workers=4)[0]
    keep = c.smoothstep(0.018, 0.065, np.minimum(far, 1.0)).astype(np.float32)
    keep[canvas.head] = 0
    n = a[..., :2].astype(np.float32) / 127.5 - 1
    n = np.stack([canvas.picture(n[..., i][canvas.on]) for i in (0, 1)], -1)
    grain = n - cv2.GaussianBlur(n, (0, 0), 5)
    k = canvas.picture(keep)[..., None]
    n = np.clip(grain, -0.25, 0.25) * (1 - k) + n * k
    a[..., :2] = np.clip(n * 127.5 + 127.5 + 0.5, 0, 255)
    a[..., 2] = np.clip(np.sqrt(np.maximum(1 - (n**2).sum(-1), 0)) * 127.5 + 127.5 + 0.5, 0, 255)
    Image.fromarray(a).save(c.HERO / "textures" / c.PREFIX[gender] / "body_normal.png", compress_level=3)
    print(gender, "relief smoothed on", int((keep < 0.99).sum()), "texels", flush=True)


def match_face(gender: str) -> None:
    """The painted face ends in the body's old colour at the neck. This carries the new colour up the neck and fades it out there."""
    from skin_surface import Surface, neck_colour

    out = c.HERO / "textures" / c.PREFIX[gender]
    first = out / "face_color_before_body.png"
    if not first.is_file():
        (out / "face_color.png").rename(first)
    s = Surface(gender, c.HERO / "guides" / gender)
    new, old = (cv2.GaussianBlur(neck_colour(gender, s.body, painted=q)[None], (0, 0), 12, borderType=cv2.BORDER_REPLICATE)[0] for q in (True, False))
    ratio = new / old
    a = np.asarray(Image.open(first).convert("RGB")).astype(np.float32)
    for y in range(0, SIZE, 256):
        r = slice(y, y + 256)
        q = s.sample(r)
        on = s.tri[r] >= 0
        up, t = s.collar(q[0], q[1], q[2])
        w = np.where(on & (q[3] < 0.5), 1 - c.smoothstep(10.0, 75.0, up), 0.0)[..., None]
        k = ratio[np.clip(np.nan_to_num(t), 0, len(ratio) - 1).astype(int) % len(ratio)]
        a[r] *= 1 + (k - 1) * w
    # The empty space beside the neck gets the colour of the nearest skin, so no old colour bleeds in from there.
    near = distance_transform_edt(s.tri < 0, return_distances=False, return_indices=True)
    Image.fromarray((np.clip(a[tuple(near)], 0, 255) + 0.5).astype(np.uint8)).save(out / "face_color.png", compress_level=3)


if __name__ == "__main__":
    for gender in sys.argv[1:] or c.GENDERS:
        paint(gender)
        relief(gender)
        match_face(gender)
