"""Run one of the Blender scripts in blender/ without a window.

The runner finds Blender, points BLENDER_USER_SCRIPTS at the folder that
holds KotorBlender, and runs:
    blender --background --factory-startup --python blender/<script> -- <arguments>

Usage:
    python run_blender.py roundtrip.py -- --out out/ a.mdl b.mdl
    python run_blender.py --blender "C:/Program Files/Blender Foundation/Blender 5.2/blender.exe" ...

The add-on folder comes from --addons, else from the KJK_KOTORBLENDER_SCRIPTS
environment variable, else from context/bastila-next-gen/vendor/blender_scripts
in the repository.
"""

from __future__ import annotations

import argparse
import os
import shutil
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO = HERE.parent.parent

BLENDER_CANDIDATES = [
    Path("C:/Program Files/Blender Foundation/Blender 5.2/blender.exe"),
    Path("/Applications/Blender.app/Contents/MacOS/Blender"),
    Path("/content/blender/blender"),
]


def find_blender(given: str | None) -> str:
    if given:
        return given
    if os.environ.get("BLENDER"):
        return os.environ["BLENDER"]
    for candidate in BLENDER_CANDIDATES:
        if candidate.exists():
            return str(candidate)
    found = shutil.which("blender")
    if found:
        return found
    raise SystemExit("Blender was not found. Pass --blender or set BLENDER.")


def main() -> int:
    argv = sys.argv[1:]
    rest: list[str] = []
    if "--" in argv:
        cut = argv.index("--")
        argv, rest = argv[:cut], argv[cut + 1 :]
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("script", help="a script in blender/, such as roundtrip.py")
    parser.add_argument("--blender")
    parser.add_argument("--addons", help="the folder that holds addons/io_scene_kotor")
    parser.add_argument("--log", help="write Blender's output to this file as well")
    args = parser.parse_args(argv)

    blender = find_blender(args.blender)
    addons = args.addons or os.environ.get("KJK_KOTORBLENDER_SCRIPTS") or str(
        REPO / "context" / "bastila-next-gen" / "vendor" / "blender_scripts"
    )
    script = HERE / "blender" / args.script
    env = dict(os.environ)
    env["BLENDER_USER_SCRIPTS"] = addons
    command = [blender, "--background", "--factory-startup", "--python-exit-code", "1", "--python", str(script), "--", *rest]
    process = subprocess.run(command, env=env, capture_output=True, text=True, encoding="utf-8", errors="replace")
    output = process.stdout + process.stderr
    if args.log:
        Path(args.log).write_text(output, encoding="utf-8")
    sys.stdout.write(output)
    return process.returncode


if __name__ == "__main__":
    sys.exit(main())
