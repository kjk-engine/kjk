"""Composites the Blender 5.2 test renders into a single labeled overview check sheet.

Run:
  python tools/hero_human/textures/details/compose_render_sheet.py
"""
from __future__ import annotations

from PIL import Image

from detail_utils import CHECKS_DIR, make_contact_sheet


def main() -> None:
    items = [
        ("Eye blue_grey 0 deg macro", "render_eye_front.png"),
        ("Eye blue_grey 40 deg macro", "render_eye_40deg.png"),
        ("Eye portrait scale", "render_eye_portrait_scale.png"),
        ("Brow straight_dark + lash long_dark", "render_brow_lash_bastila_macro.png"),
        ("Brow natural + lash natural", "render_brow_lash_natural_macro.png"),
        ("Brow male_heavy + lash short", "render_brow_lash_male_macro.png"),
        ("Brow + lash portrait scale", "render_brow_lash_portrait.png"),
        ("GNM teeth front macro", "render_teeth_front_macro.png"),
        ("GNM teeth 3/4 angle macro", "render_teeth_angle_macro.png"),
        ("GNM open mouth + tongue macro", "render_teeth_open_tongue.png"),
        ("GNM teeth portrait scale", "render_teeth_portrait_scale.png"),
    ]
    tiles = []
    for label, fname in items:
        p = CHECKS_DIR / fname
        if p.is_file():
            tiles.append((label, Image.open(p).convert("RGB")))
    if tiles:
        sheet = make_contact_sheet(tiles, cols=4, tile_w=512, tile_h=512)
        out_p = CHECKS_DIR / "check_renders_all.png"
        sheet.save(out_p, optimize=True)
        print(f"Wrote {out_p}")


if __name__ == "__main__":
    main()
