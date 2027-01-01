"""Rebuilds all H5b detail textures (eyes, eyebrows, eyelashes, teeth and tongue).

Run:
  python tools/hero_human/textures/details/build_all.py
"""
from __future__ import annotations

import build_brows
import build_eyes
import build_lashes
import build_teeth


def main() -> None:
    print("=== [1/4] Building eyes ===")
    build_eyes.build_all_eyes()
    print("=== [2/4] Building eyebrows ===")
    build_brows.build_all_brows()
    print("=== [3/4] Building eyelashes ===")
    build_lashes.build_all_lashes()
    print("=== [4/4] Building teeth, gums and tongue ===")
    build_teeth.build_teeth_textures()
    print("All H5b textures built cleanly.")


if __name__ == "__main__":
    main()
