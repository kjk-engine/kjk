"""Bakes how closed in each place of the skin is: `python occlusion.py [female male | mouth]`. The results are `face_open.png`, `body_open.png` and one `teeth_open.png` for everybody.

Without it, the inside of the nostrils and the corners of the eyes would shine like open skin.
"""
from __future__ import annotations

import subprocess
import sys
import tempfile
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw
from scipy import ndimage

import common as c
import expressions as ex

BLENDER = Path("C:/Program Files/Blender Foundation/Blender 5.2/blender.exe")


def run(out: Path, size: int, reach: float, **shape) -> Path:
    with tempfile.TemporaryDirectory() as t:
        t = Path(t)
        np.savez(t / "in.npz", **shape)
        r = subprocess.run([str(BLENDER), "-b", "--factory-startup", "-P", str(Path(__file__).with_name("occlusion_blender.py")), "--",
                            str(t / "in.npz"), str(t / "out.npy"), str(size), str(reach)], capture_output=True, text=True, errors="replace")
        if not (t / "out.npy").is_file():
            raise RuntimeError(r.stdout[-2000:] + r.stderr[-2000:])
        a = np.load(t / "out.npy")
    Image.fromarray((np.clip(a, 0, 1) * 255 + 0.5).astype(np.uint8)).save(out)
    return out


def face(gender: str) -> Path:
    g = c.gnm()
    b = np.load(c.HERO / f"base_{gender}.npz")
    rest = g.shape(b["identity"])
    # The mouth is a little open, so the red of the lips does not get dark where the closed lips touch.
    f = ex.Face(rest, g.joint_places(b["identity"])[2:4])
    part = np.all(g.group("skin")[g.quads], axis=1)
    out = c.HERO / "textures" / c.PREFIX[gender] / "face_open.png"
    bake = lambda p, v: run(p, 2048, 0.022, v=v, skin=g.quads[part], rest=g.quads[~part], uv=g.quad_uvs[part])  # noqa: E731
    bake(out, f.pose({"jaw_drop": 0.3}))
    # The lips also get the light of a laugh. Otherwise a black band shows on the upper lip above the teeth.
    laugh = bake(out.with_name("face_open_laugh.png"), f.pose(ex.both_sides(MOUTHS[1], f.names)))
    a, b_ = (np.asarray(Image.open(p)).astype(np.float32) for p in (out, laugh))
    laugh.unlink()
    lips = g.group("upper_lip") | g.group("lower_lip")
    red = Image.new("L", (2048, 2048))
    pen = ImageDraw.Draw(red)
    for uv in g.quad_uvs[np.all(lips[g.quads], axis=1)]:
        pen.polygon([(float(x) * 2048, (1 - float(y)) * 2048) for x, y in uv], fill=255)
    k = ndimage.gaussian_filter(np.asarray(red).astype(np.float32) / 255, 4)
    c.save_picture(out, (a + (np.maximum(a, b_) - a) * k + 0.5).astype(np.uint8))
    lids(out)
    return out


def lids(picture: Path) -> None:
    """Lets some light onto the rims of the eyelids. The rays say that the rim is dark, because it touches the eyeball.

    But a real eyeball is white and wet and throws light on the rim. Without it, a black line runs along the lower lid.
    """
    g, level = c.gnm(), ex.lid_levels()
    least = np.interp(level, (0, 1, 2, 3, 4), (0.62, 0.72, 0.78, 0.6, 0.0))
    seen = Image.open(picture)
    size = seen.size[0]
    floor = Image.new("L", (size, size))
    pen = ImageDraw.Draw(floor)
    near = np.all(level[g.quads] < 5, axis=1)
    for uv, a in zip(g.quad_uvs[near], least[g.quads[near]].mean(1)):
        pen.polygon([(float(x) * size, (1 - float(y)) * size) for x, y in uv], fill=int(255 * a))
    floor = ndimage.gaussian_filter(np.asarray(ndimage.grey_dilation(np.asarray(floor), 5)).astype(np.float32), 1.5 * size / 2048)
    c.save_picture(picture, np.maximum(np.asarray(seen).astype(np.float32), floor).astype(np.uint8))


MOUTHS = ({"jaw_drop": 0.6}, {"jaw_drop": 0.35, "lip_corner_puller": 0.9, "upper_lip_raiser": 0.9, "lower_lip_depressor": 0.9})


def mouth() -> Path:
    """The teeth, the gums and the tongue. Each place gets the lightest value of a wide open mouth and of a laugh, since a place that the lips cover isn't seen.

    Without it, the back of the tongue shines grey.
    """
    from head_parts import teeth_quads

    g = c.gnm()
    b = np.load(c.HERO / "base_female.npz")
    f = ex.Face(g.shape(b["identity"]), g.joint_places(b["identity"])[2:4])
    keep, uv = teeth_quads()
    out = c.HERO / "textures/shared/teeth_open.png"
    seen = []
    for i, k in enumerate(MOUTHS):
        p = run(out.with_name(f"teeth_open_{i}.png"), 1024, 0.06, v=f.pose(ex.both_sides(k, f.names)), skin=g.quads[keep], rest=g.quads[~keep], uv=uv)
        seen.append(np.asarray(Image.open(p)))
        p.unlink()
    c.save_picture(out, np.max(seen, 0))
    return out


def body(gender: str) -> Path:
    b = c.body(gender)
    lod = np.load(c.WORK / "mhr_v122/lod1.npz")
    uv = lod["texcoords"][lod["texcoord_faces"]] * [1, -1] + [0, 1]
    return run(c.HERO / "textures" / c.PREFIX[gender] / "body_open.png", 2048, 0.04, v=b["v"], skin=b["f"], rest=np.zeros((0, 3), np.int32), uv=uv)


if __name__ == "__main__":
    if "mouth" in sys.argv:
        sys.exit(print(mouth()))
    print(mouth())
    for gender in sys.argv[1:] or c.GENDERS:
        print(face(gender), body(gender))
