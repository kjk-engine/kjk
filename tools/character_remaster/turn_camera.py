"""Extra guide cameras made by turning one guide camera around its target (step H2).

The head guides of step H1 have cameras only for the front, the three-quarter
view and the left side. A sculpt must also be checked from behind and from the
right side. This script copies one camera record and turns it around the
vertical axis through its target, so the new camera keeps the same distance,
height, field of view and framing.

The output folder gets a copy of the source record as well, because
`sculpt_views.py` fits the sculpt with the record of the first angle it is given.

Usage:
    python -I turn_camera.py --guides guides --out work/head-cameras --set head --source 0 --angles 180 270
"""

from __future__ import annotations

import argparse
import json
import math
from pathlib import Path

import numpy as np

VIEWS = {0: "front", 45: "three-quarter", 90: "left", 135: "back left", 180: "back",
         225: "back right", 270: "right", 315: "front right"}


def turn(record: dict, angle: int, source: int) -> dict:
    radians = math.radians(angle - source)
    rotate = np.eye(4)
    rotate[:2, :2] = [[math.cos(radians), -math.sin(radians)], [math.sin(radians), math.cos(radians)]]
    to_target = np.eye(4)
    to_target[:3, 3] = record["target"]
    from_target = np.eye(4)
    from_target[:3, 3] = -np.array(record["target"])
    move = to_target @ rotate @ from_target
    out = dict(record)
    out["azimuth_deg"] = angle
    out["view"] = VIEWS.get(angle % 360, f"{angle} degrees")
    out["camera_to_world_blender"] = (move @ np.array(record["camera_to_world_blender"])).tolist()
    out["position"] = (move @ np.append(np.array(record["position"]), 1.0))[:3].tolist()
    out["turned_from"] = f"{source:03d}"
    return out


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--guides", required=True, help="folder with the guide camera records")
    parser.add_argument("--out", required=True)
    parser.add_argument("--set", default="head", help="the record name prefix, such as head or body")
    parser.add_argument("--source", type=int, default=0, help="the angle of the record to turn")
    parser.add_argument("--angles", type=int, nargs="+", required=True)
    args = parser.parse_args()
    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    source = json.loads((Path(args.guides) / f"{args.set}-{args.source:03d}.json").read_text())
    (out / f"{args.set}-{args.source:03d}.json").write_text(json.dumps(source, indent=2))
    for angle in args.angles:
        record = turn(source, angle, args.source)
        (out / f"{args.set}-{angle:03d}.json").write_text(json.dumps(record, indent=2))
        print(f"[turn_camera] {args.set}-{angle:03d} at {[round(v, 4) for v in record['position']]}")


if __name__ == "__main__":
    main()
