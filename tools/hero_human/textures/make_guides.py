"""Prepares the head shapes for `render_guides.py`: `python textures/make_guides.py <gender> [character shape.npz]`."""
import subprocess
import sys
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import common as c  # noqa: E402
from neck import NeckJoin  # noqa: E402

BLENDER = r"C:\Program Files\Blender Foundation\Blender 5.2\blender.exe"


def main() -> None:
    gender = sys.argv[1]
    g = c.gnm()
    join = NeckJoin(gender, np.load(c.HERO / f"base_{gender}.npz")["placed"])
    name, v = gender, join.placed
    if len(sys.argv) > 2:
        name, v = Path(sys.argv[2]).stem, np.load(sys.argv[2])["placed"]
    v = join.blend(v, join.body["v"])
    other = ~np.any(g.group("eye_exteriors")[g.quads], axis=1) & ~np.any(g.group("skin")[g.quads], axis=1)
    quads = np.concatenate([join.quads, g.quads[other]])
    part = np.zeros(len(quads), np.int32)
    part[np.all(g.group("eye_interiors")[quads], axis=1)] = 1
    part[np.all((g.group("irises") | g.group("pupils"))[quads], axis=1)] = 3
    part[np.all((g.group("teeth") | g.group("gums") | g.group("tongue") | g.group("mouth_sock"))[quads], axis=1)] = 2
    out = c.HERO / "guides" / name
    out.mkdir(parents=True, exist_ok=True)
    np.savez(out / "shape.npz", v=v, quads=quads, part=part, uvs=np.concatenate([join.uvs, g.quad_uvs[other]]))
    subprocess.run([BLENDER, "-b", "--factory-startup", "-P", str(Path(__file__).with_name("render_guides.py")), "--",
                    str(out / "shape.npz"), str(out)], check=True, stdout=subprocess.DEVNULL)
    print(out)


if __name__ == "__main__":
    main()
