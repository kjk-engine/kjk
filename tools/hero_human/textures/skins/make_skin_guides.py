"""Prepares head guides (standard + close-up) for a skin library entry from shapes_<gender>.npz.

Copy/adaptation of tools/hero_human/textures/make_guides.py that writes into a custom output folder
without modifying hero/guides or any existing scripts.

Usage:
  python make_skin_guides.py <gender> <shape_id> <out_guides_dir> [--closeups-dir <dir>]
"""
from __future__ import annotations

import argparse
import subprocess
import sys
from pathlib import Path

import numpy as np

HERO_HUMAN = Path(__file__).resolve().parents[2]
TEX_DIR = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(HERO_HUMAN))
import common as c  # noqa: E402
from neck import NeckJoin  # noqa: E402

BLENDER = r"C:\Program Files\Blender Foundation\Blender 5.2\blender.exe"


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("gender", choices=("female", "male"))
    ap.add_argument("shape_id", help="ID in shapes_<gender>.npz (or 'base' for base_<gender>.npz)")
    ap.add_argument("out_dir", type=Path)
    ap.add_argument("--closeups-dir", type=Path, default=None)
    ap.add_argument("--size", type=int, default=1024)
    ap.add_argument("--closeup-size", type=int, default=1024)
    ap.add_argument("--samples", type=int, default=16)
    ap.add_argument("--std-views", default="front,left45,right45,left90,right90,below,back")
    ap.add_argument("--cu-views", default="closeup_face")
    args = ap.parse_args()

    g = c.gnm()
    base_v = np.load(c.HERO / f"base_{args.gender}.npz")["placed"]
    join = NeckJoin(args.gender, base_v)

    if args.shape_id == "base":
        v = base_v.copy()
    else:
        shapes = np.load(c.HERO / f"shapes_{args.gender}.npz")
        ids = [str(x) for x in shapes["ids"]]
        if args.shape_id not in ids:
            raise SystemExit(f"Shape ID {args.shape_id!r} not found in shapes_{args.gender}.npz")
        idx = ids.index(args.shape_id)
        v = base_v + shapes["moves"][idx]

    v = join.blend(v, join.body["v"])
    other = ~np.any(g.group("eye_exteriors")[g.quads], axis=1) & ~np.any(g.group("skin")[g.quads], axis=1)
    quads = np.concatenate([join.quads, g.quads[other]])
    part = np.zeros(len(quads), np.int32)
    part[np.all(g.group("eye_interiors")[quads], axis=1)] = 1
    part[np.all((g.group("irises") | g.group("pupils"))[quads], axis=1)] = 3
    part[np.all((g.group("teeth") | g.group("gums") | g.group("tongue") | g.group("mouth_sock"))[quads], axis=1)] = 2

    out = args.out_dir.resolve()
    out.mkdir(parents=True, exist_ok=True)
    shape_npz = out / "shape.npz"
    np.savez(shape_npz, v=v, quads=quads, part=part, uvs=np.concatenate([join.uvs, g.quad_uvs[other]]))

    here = Path(__file__).resolve().parent
    print(f"Rendering standard guides -> {out}", flush=True)
    subprocess.run(
        [
            BLENDER, "-b", "--factory-startup", "-P",
            str(here / "render_guides_fast.py"),
            "--", str(shape_npz), str(out), str(args.size), str(args.samples), args.std_views,
        ],
        check=True,
        stdout=subprocess.DEVNULL,
    )

    if args.closeups_dir is not None:
        cu_out = args.closeups_dir.resolve()
        cu_out.mkdir(parents=True, exist_ok=True)
        print(f"Rendering closeup guides -> {cu_out}", flush=True)
        subprocess.run(
            [
                BLENDER, "-b", "--factory-startup", "-P",
                str(here / "render_closeups_fast.py"),
                "--", str(shape_npz), str(cu_out), str(args.closeup_size), str(args.samples), args.cu_views,
            ],
            check=True,
            stdout=subprocess.DEVNULL,
        )

    print("DONE guides:", out, flush=True)


if __name__ == "__main__":
    main()
