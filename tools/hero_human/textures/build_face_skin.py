"""End-to-end driver for building photoreal hero face skin maps and customization layers.

Usage:
  python build_face_skin.py <gender> <guides_dir> <photos_dir> <out_dir>
      [--closeups-guides <dir>] [--closeups-photos <dir>]
      [--diag-dir <dir>] [--checks-dir <dir>] [--render-checks] [--seed N]

Produces into <out_dir>:
  face_color.png   (4096x4096 sRGB 8-bit)
  face_height.png  (4096x4096 16-bit grayscale, mm scale in notes.json)
  face_normal.png  (4096x4096 8-bit OpenGL tangent space)
  face_rough.png   (4096x4096 8-bit roughness)
  face_cavity.png  (4096x4096 8-bit cavity)
  face_thin.png    (4096x4096 8-bit thinness/SSS)
  notes.json
  layers/<14 masks>.png (2048x2048 8-bit)
"""
from __future__ import annotations

import argparse
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import align_and_project  # noqa: E402
import build_layers  # noqa: E402
import synthesize_microdetail  # noqa: E402

BLENDER = r"C:\Program Files\Blender Foundation\Blender 5.2\blender.exe"


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("gender", choices=("female", "male"))
    ap.add_argument("guides_dir", type=Path)
    ap.add_argument("photos_dir", type=Path)
    ap.add_argument("out_dir", type=Path)
    ap.add_argument("--closeups-guides", type=Path, default=None)
    ap.add_argument("--closeups-photos", type=Path, default=None)
    ap.add_argument("--diag-dir", type=Path, default=None)
    ap.add_argument("--checks-dir", type=Path, default=None)
    ap.add_argument("--render-checks", action="store_true")
    ap.add_argument("--check-size", type=int, default=1024)
    ap.add_argument("--seed", type=int, default=None)
    ap.add_argument("--skip-layers", action="store_true")
    ap.add_argument("--hf-donor", type=Path, default=None)
    ap.add_argument("--hf-donor-scale", type=float, default=1.15)
    ap.add_argument("--save-hf-cache", type=Path, default=None)
    ap.add_argument("--keep-neck-color", action="store_true")
    args = ap.parse_args()

    out_dir = args.out_dir.resolve()
    out_dir.mkdir(parents=True, exist_ok=True)

    print(f"=== Step 1/3: Align, delight & project ({args.gender}) ===", flush=True)
    align_and_project.run_projection(
        args.gender,
        args.guides_dir.resolve(),
        args.photos_dir.resolve(),
        out_dir,
        args.closeups_guides.resolve() if args.closeups_guides else None,
        args.closeups_photos.resolve() if args.closeups_photos else None,
        args.diag_dir.resolve() if args.diag_dir else None,
        args.hf_donor.resolve() if args.hf_donor else None,
        args.hf_donor_scale,
        args.keep_neck_color,
    )
    if args.save_hf_cache is not None and (out_dir / "_photo_hf.npy").is_file():
        import shutil
        args.save_hf_cache.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(out_dir / "_photo_hf.npy", args.save_hf_cache)

    print(f"=== Step 2/3: Synthesize height, normal, rough, cavity, thin ({args.gender}) ===", flush=True)
    synthesize_microdetail.synthesize_maps(args.gender, args.guides_dir.resolve(), out_dir)

    if not args.skip_layers:
        print(f"=== Step 3/3: Build 14 customization layers ({args.gender}) ===", flush=True)
        build_layers.build_all_layers(args.gender, args.guides_dir.resolve(), out_dir / "layers", args.seed)

    # Clean up temporary intermediate npy files from final delivery directory.
    for tmp in ("_photo_hf.npy", "_geom_ao.npy", "_proj_meta.json"):
        p = out_dir / tmp
        if p.is_file():
            p.unlink()

    if args.render_checks:
        checks = (args.checks_dir or (out_dir.parent / "_skin" / "checks" / out_dir.name)).resolve()
        checks.mkdir(parents=True, exist_ok=True)
        print(f"=== Rendering Blender inspection checks -> {checks} ===", flush=True)
        subprocess.run(
            [
                BLENDER, "-b", "--factory-startup", "-P",
                str(Path(__file__).with_name("render_skin_checks.py")),
                "--", args.gender, str(args.guides_dir.resolve()), str(out_dir), str(checks), str(args.check_size),
            ],
            check=True,
        )

    print(f"DONE: {out_dir}", flush=True)


if __name__ == "__main__":
    main()
