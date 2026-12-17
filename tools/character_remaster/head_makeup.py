"""Apply lid makeup to the H4 colour and H3 material maps using H5 eye projections."""
import argparse
import json
from pathlib import Path

import numpy as np
from PIL import Image


def ramp(x, start, end):
    u = np.clip((x - start) / (end - start), 0, 1)
    return u*u*(3 - 2*u)


def mix(a, b, weight):
    return a + (np.asarray(b, float) - a) * weight[:, None]


def smoke(x):
    centre = np.exp(-((x - 31) / 8.5)**2)
    return mix(np.array([73., 37., 46.]), [107, 71, 84], centre)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--colour", required=True, type=Path)
    parser.add_argument("--bake", required=True, type=Path)
    parser.add_argument("--eyes", required=True, type=Path)
    args = parser.parse_args()
    data = np.load(args.eyes / "eye-texels.npz")
    paths = [args.colour, args.bake / "p_bastilah04_n.png", args.bake / "p_bastilah04_rm.png"]
    maps = [np.array(Image.open(p).convert("RGBA"))[::-1] for p in paths]
    counts = {}
    rim_pixels = []
    rng = np.random.default_rng(815)

    def apply(name, y, x, rgb, mask, rough=.54, cavity=.93):
        y, x = y.astype(int), x.astype(int)
        counts[name] = int((mask > 0).sum())
        rgb = rgb + rng.normal(0, 1.65, (len(x), 1))
        for image, target in zip(maps, (rgb, [128, 128, 255], [rough*255, 0, cavity*255])):
            val = mix(image[y, x, :3].astype(float), target, mask)
            image[y, x, :3] = np.rint(val.clip(0, 255))
            # The sculpt bake misses part of each sheet. Its transparent
            # texels become black on the opaque DXT1 skin in the viewer.
            image[y[mask > 0], x[mask > 0], 3] = 255

    for side, sign in (("L", -1), ("R", 1)):
        rim = data["rim" + side]
        y, x, outward, depth, z = data["skin"].T
        outward = outward * sign
        # The old bake includes partial lashes, bright streaks and a gap in
        # the shadow. Rebuild the mobile fold and feather into its own crease.
        h = z - np.interp(outward, rim[:, 0], rim[:, 2])
        outside = ramp(outward, 38, 45)
        mask = ramp(outward, 17, 22) * ramp(outward, 56, 52)
        mask *= ramp(h, -1.2 - outside*3, -.1 - outside*1.6) * ramp(h, 5.4 + outside*5, 2.5 + outside*4)
        rgb = smoke(outward)
        rgb = mix(rgb, [72, 39, 49], .8 * ramp(h, 1, 4))
        rgb = mix(rgb, [95, 57, 69], .40 * np.exp(-(h / 1.2)**2))
        clean_skin = ramp(outward, 43, 55) + .47 * ramp(h, 1.7, 8) + .79 * ramp(h, .05, -2.6)
        fade = outside * clean_skin.clip(0, 1)
        rgb = mix(rgb, [199, 134, 101], fade)
        rgb += (rng.normal(0, 2.5, len(x)) * fade)[:, None]
        rim_pixels.append((y, x, mask * (h < 1)))
        # Sweep the wing up from the temporal corner, tapering to a fine point.
        u = np.clip((outward - 40) / 12, 0, 1)
        mid = 144.85 - 8.82*u + 8.45*u*u
        width = (.035 + 1.05 * np.sin(u*np.pi)**1.15 + .54 * np.exp(-((u-.22)/.18)**2)) * ramp(outward, 41, 43)
        wing = ramp(np.abs(z - mid), width + .20, width - .10) * ramp(outward, 41.1, 43.4) * ramp(outward, 52.3, 51)
        rgb = mix(rgb, [20, 10, 16], wing)
        # Continue the mobile margin onto the upper skin where the fold
        # can occlude it from the far side. Taper around the tear duct.
        upper = ramp(abs(h - .24), .98, .43) * ramp(outward, 20.6, 24) * ramp(outward, 44, 41)
        rgb = mix(rgb, [28, 12, 21], upper)
        apply("skin" + side, y, x, rgb, np.maximum.reduce((mask, wing, upper)))

        # The lower rim follows the skinned opening, including in squints.
        # Compute true 2D curve distance to the real lower eyelid polyline
        # extended smoothly into the outer corner wing so mascara stays 100%
        # uniform around the steep upward outer-bottom curve (no pale gap).
        lower = data["lower" + side]
        lo_x = np.concatenate([lower[:, 0], [43.85, 44.55]])
        lo_z = np.concatenate([lower[:, 2], [141.65, 142.30]])
        # Dense uniform polyline sampling for exact perpendicular distance.
        seg_x = np.linspace(lo_x[0], lo_x[-1], 96)
        seg_z = np.interp(seg_x, lo_x, lo_z)
        # Filter to the eye box before broadcasting for speed.
        box = (outward > 19.0) & (outward < 48.0) & (z > 132.0) & (z < 146.5)
        alpha = np.zeros(len(outward), dtype=np.float64)
        colour = np.broadcast_to(np.array([91., 47., 51.]), (len(outward), 3)).copy()
        if box.any():
            bx, bz = outward[box], z[box]
            dx_c = bx[:, None] - seg_x[None, :]
            dz_c = bz[:, None] - seg_z[None, :]
            d2 = dx_c * dx_c + dz_c * dz_c
            nearest = np.argmin(d2, axis=1)
            dist = np.sqrt(d2[np.arange(len(bx)), nearest])
            # Signed outward-normal distance: positive away from eyeball (down & out).
            nx_seg = np.gradient(seg_z)
            nz_seg = -np.gradient(seg_x)
            nlen = np.hypot(nx_seg, nz_seg)
            nx_seg /= np.maximum(nlen, 1e-6)
            nz_seg /= np.maximum(nlen, 1e-6)
            signed = (bx - seg_x[nearest]) * nx_seg[nearest] + (bz - seg_z[nearest]) * nz_seg[nearest]
            near_x = seg_x[nearest]
            lateral = ramp(near_x, 29.0, 42.5)
            corner_wrap = ramp(near_x, 38.0, 43.8)
            edge = ramp(near_x, 21.0, 27.5) * ramp(near_x, 45.4, 44.0)
            # Thick uniform dark mascara hugging right up to the sclera rim (-0.35 mm)
            # and wrapping generously around the outer bottom curve into the upper wing.
            width = 0.42 + 0.46 * lateral + 0.42 * corner_wrap
            line = ramp(signed, -0.55, -0.10) * ramp(signed, width + 0.36, width - 0.12)
            # Extra crisp fill on the outer corner curve (near_x in 38..44.5)
            outer_fill = corner_wrap * ramp(dist, 1.35, 0.55)
            line = np.maximum(line, outer_fill)
            haze = (0.50 + 0.14 * corner_wrap) * np.exp(-((signed - 0.65) / (1.35 + 0.55 * lateral)) ** 2)
            b_alpha = edge * np.maximum(0.98 * line, haze)
            b_colour = mix(np.array([86., 43., 49.]), [22, 9, 16], line)
            # Fine lower lash clusters fanning smoothly perpendicular to the curved lid,
            # all the way around the outer bottom corner to outward = 43.7.
            for centre in np.linspace(28.5, 43.7, 26):
                centre += rng.uniform(-0.15, 0.15)
                u_l = np.clip((centre - 28.5) / 15.2, 0.0, 1.0)
                idx_c = int(np.argmin(np.abs(seg_x - centre)))
                cx, cz = seg_x[idx_c], seg_z[idx_c]
                # Lash direction tilts outward along the curve normal.
                dir_x = nx_seg[idx_c] + (0.28 + 0.35 * u_l)
                dir_z = nz_seg[idx_c] - 0.25 * (1.0 - u_l)
                dlen = np.hypot(dir_x, dir_z)
                dir_x /= dlen
                dir_z /= dlen
                length = rng.uniform(1.25, 2.25) * (0.85 + 0.25 * np.sin(u_l * np.pi))
                rel_x, rel_z = bx - cx, bz - cz
                proj = rel_x * dir_x + rel_z * dir_z
                perp = np.abs(rel_x * (-dir_z) + rel_z * dir_x)
                along = np.clip(proj / length, 0.0, 1.0)
                tip = ramp(perp, 0.24 - 0.15 * along, 0.02) * ramp(proj, length, 0.18) * ramp(proj, -0.15, 0.25)
                b_alpha = np.maximum(b_alpha, 0.90 * tip)
                b_colour = mix(b_colour, [24, 10, 17], tip)
            alpha[box] = b_alpha
            colour[box] = b_colour
        apply("lower" + side, y, x, colour, alpha, rough=0.46, cavity=0.82)
        rim_pixels.append((y, x, alpha))

        y, x, outward, height = data["sheet" + side].T
        rgb = smoke(outward)
        rgb = mix(rgb, [87, 47, 58], .27 * ramp(height, 2, 6))
        rgb = mix(rgb, [37, 15, 26], ramp(height, 1.5, .28))
        rim_pixels.append((y, x, np.ones_like(x)))
        apply("sheet" + side, y, x, rgb, np.ones_like(x))

        # Ease the abrupt white of the sclera into the pink corners.
        # Leave the iris and its reflection untouched.
        y, x, radius = data["ball" + side].T
        y, x = y.astype(int), x.astype(int)
        # The H3 UV projection clamps the sides of the sphere to the
        # edge of the square. Reach the final shade before that clamp.
        soft = ramp(radius, 6.5, 7.3)
        tone = np.array([185., 167., 159.]) - ramp(radius, 7, 10.6)[:, None] * [34, 39, 38]
        maps[0][y, x, :3] = np.rint(mix(maps[0][y, x, :3].astype(float), tone, soft))
        rim_pixels.append((y, x, soft))
        counts["sclera" + side] = int((soft > 0).sum())

    y, x, outward, depth, z = data["lining"].T
    # Keep the inner medial tear duct softly warm, and wrap uniform dark
    # charcoal-plum mascara cleanly across the lower waterline and outer corner
    # so no pale pink strip interrupts the lower-outer lash line.
    rgb = mix(np.array([105., 55., 54.]), smoke(abs(outward)) * .90, ramp(z, 139.8, 142.5))
    rgb = mix(rgb, [68, 34, 40], ramp(abs(outward), 24.5, 20.0))
    lower_outer_lin = ramp(abs(outward), 26.0, 36.5) * ramp(z, 143.0, 141.0)
    rgb = mix(rgb, [24, 10, 17], lower_outer_lin)
    rgb = mix(rgb, [20, 9, 15], ramp(abs(outward), 37.5, 42.2))
    rgb = mix(rgb, [26, 11, 19], ramp(z, 142.0, 144.3) * ramp(abs(outward), 21.0, 24.0))
    apply("lining", y, x, rgb, np.ones_like(x), .44, .82)

    # Extend the new colour across the UV seam into the existing bake gutter.
    # Otherwise bilinear sampling pulls in the old pink margin.
    rim_pixels.append((y, x, np.ones_like(x)))
    filled = np.zeros(maps[0].shape[:2], bool)
    y, x = data["skin"][:, :2].astype(int).T
    filled[y, x] = True
    for side in "LR":
        y, x = data["ball" + side][:, :2].astype(int).T
        filled[y, x] = True
    pairs = np.concatenate([np.column_stack((y[m > .5], x[m > .5])) for y, x, m in rim_pixels]).astype(int)
    for _ in range(5):
        y, x = pairs.T
        filled[y, x] = True
        new = []
        for dy, dx in ((1, 0), (-1, 0), (0, 1), (0, -1)):
            a, b = y+dy, x+dx
            valid = ~filled[a, b]
            a, b = a[valid], b[valid]
            for image in maps:
                image[a, b] = image[y[valid], x[valid]]
            filled[a, b] = True
            new.append(np.column_stack((a, b)))
        pairs = np.concatenate(new)
    x, y = np.rint(data["swatch"] * 4096).astype(int)
    for image, value in zip(maps, ([21, 12, 17], [128, 128, 255], [170, 0, 190])):
        image[y-20:y+20, x-20:x+20] = (*value, 255)
    # Each fibre's UV runs up the swatch from black plum to a softer brown.
    fade = ramp(np.arange(-20, 20), -7, 14)
    maps[0][y-20:y+20, x-20:x+20, :3] = mix(np.array([18., 10., 15.]), [58, 31, 38], fade)[:, None]
    # Another part of the unused 64 px square holds the root strand gradient.
    maps[0][y+20:y+30, x-20:x+20, :3] = mix(np.array([42., 24., 16.]), [132, 84, 57], ramp(np.arange(40), 2, 38))
    maps[0][y+20:y+30, x-20:x+20, 3] = 255
    maps[1][y+20:y+30, x-20:x+20] = [128, 128, 255, 255]
    maps[2][y+20:y+30, x-20:x+20] = [147, 0, 209, 255]
    counts["swatch"] = 2000
    for p, image in zip(paths, maps):
        original = np.asarray(Image.open(p).convert("RGBA"))
        counts[p.name] = int(np.any(image[::-1] != original, axis=2).sum())
        Image.fromarray(image[::-1]).save(args.eyes / p.name, compress_level=2)
    print(counts)
    (args.eyes / "makeup.json").write_text(json.dumps(counts, indent=2))


if __name__ == "__main__":
    main()

